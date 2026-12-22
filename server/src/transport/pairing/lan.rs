//! An opt-in desktop listener for one private address. A new certificate is
//! created in memory on each enable. Only the invitation carries its trust root.
use super::*;
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use std::{
    io,
    net::{Ipv4Addr, SocketAddr},
};
use tokio::net::TcpStream;
use tokio_rustls::{
    TlsAcceptor,
    rustls::{self, pki_types::PrivatePkcs8KeyDer},
};

struct Encrypted(TcpListener, TlsAcceptor);

impl axum::serve::Listener for Encrypted {
    type Io = tokio_rustls::server::TlsStream<TcpStream>;
    type Addr = SocketAddr;
    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        loop {
            let (stream, addr) = axum::serve::Listener::accept(&mut self.0).await;
            if !matches!(addr.ip(),std::net::IpAddr::V4(ip) if private(ip)) {
                continue;
            }
            if let Ok(Ok(stream)) =
                tokio::time::timeout(Duration::from_secs(4), self.1.accept(stream)).await
            {
                return (stream, addr);
            }
        }
    }
    fn local_addr(&self) -> io::Result<Self::Addr> {
        self.0.local_addr()
    }
}

fn private(ip: Ipv4Addr) -> bool {
    ip.is_private() || ip.is_loopback() || matches!(ip.octets(), [100, 64..=127, _, _])
}

fn address() -> Result<Ipv4Addr> {
    if let Ok(raw) = std::env::var("G3_LAN_ADDRESS") {
        let ip = raw.parse()?;
        ensure!(private(ip), "Choose a private IPv4 or loopback address.");
        return Ok(ip);
    }
    #[cfg(unix)]
    for iface in nix::ifaddrs::getifaddrs()? {
        if !iface.flags.contains(nix::net::if_::InterfaceFlags::IFF_UP) {
            continue;
        }
        if let Some(ip) = iface
            .address
            .as_ref()
            .and_then(|a| a.as_sockaddr_in())
            .map(|s| s.ip())
            && private(ip)
            && !ip.is_loopback()
        {
            return Ok(ip);
        }
    }
    anyhow::bail!("No private network address available. Connect to a local network or VPN first.")
}

pub(super) struct Network {
    pub(super) url: String,
    pub(super) cert: String,
    pub(super) generation: Uuid,
    tasks: JoinSet<()>,
}

impl Network {
    fn start(mut host: Host) -> Result<Self> {
        let ip = address()?;
        let identity = rcgen::generate_simple_self_signed(vec![ip.to_string()])?;
        let cert = URL_SAFE_NO_PAD.encode(identity.cert.der());
        let tls = rustls::ServerConfig::builder_with_provider(
            rustls::crypto::aws_lc_rs::default_provider().into(),
        )
        .with_safe_default_protocol_versions()?
        .with_no_client_auth()
        .with_single_cert(
            vec![identity.cert.der().clone()],
            PrivatePkcs8KeyDer::from(identity.signing_key.serialize_der()).into(),
        )?;
        let listener = std::net::TcpListener::bind((ip, 0))?;
        listener.set_nonblocking(true)?;
        let url = format!("https://{}/", listener.local_addr()?);
        let listener = Encrypted(
            TcpListener::from_std(listener)?,
            TlsAcceptor::from(Arc::new(tls)),
        );
        let generation = Uuid::new_v4();
        let pairing = host.pairing.as_mut().expect("desktop host");
        pairing.generation = Some(generation);
        // No MCP, health or long-lived standalone credentials on this socket.
        host.token = Uuid::new_v4().simple().to_string();
        let app = Router::new()
            .route("/ws", get(upgrade))
            .route("/link", axum::routing::post(peers::incoming))
            .route("/link/move", axum::routing::post(peers::incoming_move))
            .with_state(host);
        let mut tasks = JoinSet::new();
        tasks.spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        Ok(Self {
            url,
            cert,
            generation,
            tasks,
        })
    }
}

impl DesktopAccess {
    /// A local hint for discovery. A working interface does not imply a
    /// reachable service. Neither a socket nor a DNS lookup is needed here.
    pub fn looks_offline() -> bool {
        #[cfg(unix)]
        {
            use nix::net::if_::InterfaceFlags as Flags;
            let Ok(mut interfaces) = nix::ifaddrs::getifaddrs() else {
                // An interface query failure tells us nothing about reachability.
                return false;
            };
            !interfaces.any(|interface| {
                if !interface.flags.contains(Flags::IFF_UP | Flags::IFF_RUNNING)
                    || interface.flags.contains(Flags::IFF_LOOPBACK)
                {
                    return false;
                }
                interface.address.is_some_and(|address| {
                    address.as_sockaddr_in().is_some_and(|a| {
                        let ip = a.ip();
                        !ip.is_unspecified() && !ip.is_loopback() && !ip.is_link_local()
                    }) || address.as_sockaddr_in6().is_some_and(|a| {
                        let ip = a.ip();
                        !ip.is_unspecified() && !ip.is_loopback() && !ip.is_unicast_link_local()
                    })
                })
            })
        }
        #[cfg(not(unix))]
        false
    }

    pub fn network_url(&self) -> Option<&str> {
        self.network.as_ref().map(|n| n.url.as_str())
    }
    pub fn set_network(&mut self, enabled: bool) -> Result<()> {
        if enabled == self.network.is_some() {
            return Ok(());
        }
        if enabled {
            self.network = Some(Network::start(self.host.clone())?);
        } else if let Some(mut network) = self.network.take() {
            network.tasks.abort_all();
            let mut keys = self.pairing.keys.lock().unwrap();
            if keys
                .invite
                .as_ref()
                .is_some_and(|i| i.generation == Some(network.generation))
            {
                keys.invite = None;
            }
            keys.sessions
                .retain(|s| s.generation != Some(network.generation));
        }
        Ok(())
    }
}
