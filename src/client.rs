use anyhow::{Context, Result, bail};
use async_channel::{Receiver, Sender};
use futures_util::{SinkExt, StreamExt};
use g3_server::{
    Event, Request, Server,
    transport::{Command, Connection, Reply},
};
use std::{path::PathBuf, process::Stdio, time::Duration};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio_tungstenite::{
    WebSocketStream, connect_async_tls_with_config,
    tungstenite::{Message, client::IntoClientRequest},
};

mod endpoint;
mod ssh;
pub use endpoint::{Endpoint, pairing_fields};
pub(crate) mod ssh_hosts;

pub struct PendingDesktopClient {
    rx: std::sync::mpsc::Receiver<Result<Client>>,
}

impl PendingDesktopClient {
    pub fn wait(self) -> Result<Client> {
        self.rx
            .recv()
            .context("Server startup task terminated unexpectedly.")?
    }
}

pub struct Client {
    // Short, explicitly requested text operations stay in this process.
    pub local: Option<Server>,
    info: Option<g3_server::ClientInfo>,
    tx: Sender<Command>,
    pub rx: Receiver<Reply>,
    serial: u64,
    pub remote: bool,
    pub chooser: bool,
    pub sharing: Option<g3_server::transport::pairing::DesktopAccess>,
    pub endpoint: Option<Endpoint>,
    pub recovery_dir: PathBuf,
}
impl Client {
    pub fn local_state_path(&self, name: &str) -> PathBuf {
        use sha2::{Digest, Sha256};
        let dir = self.recovery_dir.parent().unwrap_or(&self.recovery_dir);
        let key = self.endpoint.as_ref().map_or_else(
            || "local".to_owned(),
            |endpoint| {
                let hash = Sha256::digest(serde_json::to_vec(endpoint).unwrap_or_default());
                format!("{hash:x}")
            },
        );
        dir.join(format!("{name}-{key}"))
    }

    /// Use the running host for local commands. Only start a standalone
    /// engine if no host is listening, never after sending a request.
    #[cfg(unix)]
    pub async fn running_host(base: &std::path::Path) -> Result<Option<Self>> {
        use std::io::ErrorKind;
        use tokio_util::codec::{Framed, LinesCodec};
        let socket = match tokio::net::UnixStream::connect(base.join("desktop.sock")).await {
            Ok(socket) => socket,
            Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::ConnectionRefused) => {
                return Ok(None);
            }
            Err(e) => return Err(e.into()),
        };
        anyhow::ensure!(
            socket.peer_cred()?.uid() == g3_server::transport::local::owner(),
            "Unexpected desktop owner."
        );
        let (tx, commands) = async_channel::bounded::<Command>(1024);
        let (events, rx) = async_channel::bounded(1024);
        tokio::spawn(async move {
            let mut stream = Framed::new(socket, LinesCodec::new_with_max_length(64 << 20));
            let result: Result<()> = async {
                loop {
                    tokio::select! {
                        cmd = commands.recv() => {
                            let Ok(cmd) = cmd else { return Ok(()) };
                            stream.send(serde_json::to_string(&cmd)?).await?;
                        }
                        line = stream.next() => {
                            let line = line.context("The desktop closed the connection.")??;
                            events.send(serde_json::from_str(&line)?).await?;
                        }
                    }
                }
            }
            .await;
            if let Err(err) = result {
                let _ = events
                    .send(Reply {
                        serial: None,
                        event: Event::Disconnected(format!("{err:#}")),
                    })
                    .await;
            }
        });
        Ok(Some(Self {
            info: Some(g3_server::ClientInfo::new(false, false, None)),
            local: None,
            tx,
            rx,
            serial: 0,
            remote: false,
            chooser: false,
            sharing: None,
            endpoint: None,
            recovery_dir: base.join("recovery"),
        }))
    }

    /// The connection picker is usable even with the local engine disabled.
    pub fn chooser(base: PathBuf) -> Self {
        Self {
            info: None,
            local: None,
            tx: async_channel::bounded(1).0,
            rx: async_channel::bounded(1).1,
            serial: 0,
            remote: true,
            chooser: true,
            sharing: None,
            endpoint: None,
            recovery_dir: base.join("recovery"),
        }
    }

    pub fn start(base_dir: PathBuf, connect: Option<String>, scheduling: bool) -> Result<Self> {
        if let Some(url) = connect {
            let token =
                std::env::var("G3_TOKEN").context("Set G3_TOKEN to the server's access token")?;
            return Self::initialize(base_dir, Some((Endpoint::Direct(url), token)), scheduling);
        }
        Self::initialize(base_dir, None, scheduling)
    }

    /// Start the embedded desktop server on a background Tokio thread so AppKit
    /// / Metal / UI initialization can run concurrently with opening SQLite.
    pub fn start_desktop_async(base_dir: PathBuf) -> PendingDesktopClient {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        tokio::task::spawn_blocking(move || {
            let _ = tx.send(Self::initialize(base_dir, None, true));
        });
        PendingDesktopClient { rx }
    }

    /// Confirm that the endpoint speaks G3 before opening a new workspace.
    /// Neither the process environment nor the saved route contains the token.
    pub async fn open_environment(
        base_dir: PathBuf,
        endpoint: Endpoint,
        token: String,
    ) -> Result<(Self, String)> {
        let mut client = Self::initialize(base_dir, Some((endpoint, token)), true)?;
        let Event::Snapshot(state) =
            tokio::time::timeout(Duration::from_secs(90), client.call(Request::Snapshot))
                .await
                .context("The environment did not respond in time.")??
        else {
            bail!("The host did not return a G3 workspace.");
        };
        Ok((client, state.machine))
    }

    fn initialize(
        base_dir: PathBuf,
        connect: Option<(Endpoint, String)>,
        scheduling: bool,
    ) -> Result<Self> {
        let (tx, requests) = async_channel::bounded::<Command>(1024);
        let (events, rx) = async_channel::bounded(1024);
        let remote = connect.is_some();
        let mut sharing = None;
        let mut embedded = None;
        let endpoint = connect.as_ref().map(|(endpoint, _)| endpoint.clone());
        let recovery_dir = base_dir.join("recovery");
        if let Some((target, token)) = connect {
            tokio::spawn(async move {
                // Cancelling an in-flight Add environment closes the receiver.
                // Drop the socket (and SSH child) even before authentication.
                let result = tokio::select! {
                    _ = events.closed() => return,
                    result = network(target, token, requests, events.clone()) => result,
                };
                if let Err(e) = result {
                    let _ = events
                        .send(Reply {
                            serial: None,
                            event: Event::Disconnected(format!("Connection closed: {e:#}")),
                        })
                        .await;
                }
            });
        } else {
            let server = Server::open_with_mode(base_dir.clone(), scheduling)?;
            if scheduling {
                server.enable_scheduling();
                sharing = g3_server::transport::pairing::DesktopAccess::start(server.clone()).ok();
            }
            embedded = Some(server.clone());
            #[cfg(unix)]
            let local = scheduling.then(|| (server.clone(), base_dir));
            let mut connection = Connection::new(server);
            tokio::spawn(async move {
                #[cfg(unix)]
                let _local =
                    local.and_then(|(s, dir)| g3_server::transport::local::listen(s, &dir).ok());
                loop {
                    let reply = tokio::select! {
                        req=requests.recv()=>{
                            let Ok(command)=req else{break;};
                            let Some(reply) = connection.dispatch(command).await else { continue };
                            reply
                        }
                        reply = connection.next_reply() => reply
                    };
                    if events.send(reply).await.is_err() {
                        break;
                    }
                }
            });
        }
        Ok(Self {
            info: Some(g3_server::ClientInfo::new(
                scheduling,
                matches!(endpoint, Some(Endpoint::Ssh { .. })),
                recovery_dir.parent(),
            )),
            tx,
            rx,
            serial: 0,
            remote,
            chooser: false,
            local: embedded,
            sharing,
            endpoint,
            recovery_dir,
        })
    }
    pub fn send(&mut self, request: Request) -> Result<u64> {
        self.serial += 1;
        self.tx
            .try_send(Command {
                serial: self.serial,
                client: self.info.take(),
                request,
            })
            .map_err(|e| anyhow::anyhow!("Cannot contact the server. {e}"))?;
        Ok(self.serial)
    }
    // CLI calls are sequential. Only command replies can complete a call,
    // even when other windows emit notifications on the same socket.
    pub async fn call(&mut self, req: Request) -> Result<Event> {
        let serial = self.send(req)?;
        loop {
            let reply = self.rx.recv().await?;
            if let Event::Disconnected(e) = reply.event {
                bail!("{e}");
            }
            if reply.serial == Some(serial) {
                if let Event::Error(e) = reply.event {
                    bail!("{e}");
                }
                return Ok(reply.event);
            }
        }
    }
}

async fn network(
    target: Endpoint,
    token: String,
    requests: Receiver<Command>,
    events: Sender<Reply>,
) -> Result<()> {
    let Endpoint::Direct(url) = target else {
        return ssh::connect(target, requests, events).await;
    };
    let mut req = url.into_client_request()?;
    let host = req.uri().host().unwrap_or_default();
    anyhow::ensure!(
        req.uri().scheme_str() == Some("wss")
            || matches!(host, "localhost" | "127.0.0.1" | "[::1]"),
        "Use wss or a local SSH tunnel"
    );
    let (token, connector) = if let Some(sealed) = token.strip_prefix("lan1.") {
        use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
        anyhow::ensure!(
            req.uri().scheme_str() == Some("wss") && sealed.len() <= 8192,
            "Invalid secure pairing link."
        );
        let (cert, key) = sealed
            .split_once('.')
            .context("Incomplete secure pairing link.")?;
        let mut roots = rustls::RootCertStore::empty();
        roots.add(rustls::pki_types::CertificateDer::from(
            URL_SAFE_NO_PAD.decode(cert)?,
        ))?;
        let cfg = rustls::ClientConfig::builder_with_provider(
            rustls::crypto::aws_lc_rs::default_provider().into(),
        )
        .with_safe_default_protocol_versions()?
        .with_root_certificates(roots)
        .with_no_client_auth();
        (
            key,
            Some(tokio_tungstenite::Connector::Rustls(std::sync::Arc::new(
                cfg,
            ))),
        )
    } else {
        (token.as_str(), None)
    };
    req.headers_mut()
        .insert("Authorization", format!("Bearer {token}").parse()?);
    // The 8 MiB PTY log expands to up to 32 MiB as JSON byte values.
    let config = tokio_tungstenite::tungstenite::protocol::WebSocketConfig::default()
        .max_frame_size(Some(64 * 1024 * 1024));
    let (socket, _) = tokio::time::timeout(
        Duration::from_secs(15),
        connect_async_tls_with_config(req, Some(config), false, connector),
    )
    .await
    .context("Connection timed out")??;
    exchange(socket, requests, events).await
}

async fn exchange<S: AsyncRead + AsyncWrite + Unpin>(
    mut socket: WebSocketStream<S>,
    requests: Receiver<Command>,
    events: Sender<Reply>,
) -> Result<()> {
    loop {
        tokio::select! {
            request=requests.recv()=>{
                let Ok(command)=request else {return Ok(());};
                socket.send(Message::Text(serde_json::to_string(&command)?.into())).await?;
            }
            frame=socket.next()=>match frame.context("Server disconnected")??{
                Message::Text(text)=>events.send(serde_json::from_str(&text)?).await?,
                Message::Close(Some(frame)) if !frame.reason.is_empty() => bail!("{}", frame.reason),
                Message::Close(_)=>bail!("Server disconnected"),
                _=>{}
            }
        }
    }
}
