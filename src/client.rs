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
mod environments;
mod viewer;
use environments::Remote;
pub use environments::{OpenedEnvironment, PendingGrant};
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
    tx: Sender<Command>,
    ssh_gate: Option<ssh::Gate>,
    pub rx: Receiver<Reply>,
    serial: u64,
    pub remote: bool,
    pub chooser: bool,
    pub sharing: Option<g3_server::transport::pairing::DesktopAccess>,
    pub endpoint: Option<Endpoint>,
    pub recovery_dir: PathBuf,
}
impl Client {
    // The low bits count requests. The high bits identify the window that
    // issued them, including after a closed thread is opened again.
    const REQUEST_BITS: u32 = 40;

    pub(crate) fn window_number(serial: u64) -> u64 {
        serial >> Self::REQUEST_BITS
    }

    pub fn environment_key(&self) -> String {
        Endpoint::state_key(self.endpoint.as_ref())
    }

    pub fn local_state_path(&self, name: &str) -> PathBuf {
        let dir = self.recovery_dir.parent().unwrap_or(&self.recovery_dir);
        dir.join(format!("{name}-{}", self.environment_key()))
    }

    /// Use the running host for local commands. Only start a standalone
    /// engine if no host is listening, never after sending a request.
    #[cfg(unix)]
    pub async fn running_host(base: &std::path::Path) -> Result<Option<Self>> {
        use std::io::ErrorKind;
        use tokio_util::codec::{Framed, LinesCodec};
        let socket = match g3_server::transport::local::connect(base).await {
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
        let mut stream = Framed::new(socket, LinesCodec::new_with_max_length(64 << 20));
        if g3_server::transport::local::has_ssh_worker(base) {
            tokio::time::timeout(Duration::from_secs(10), async {
                stream
                    .send(serde_json::to_string(&Command {
                        serial: 0,
                        request: Request::Snapshot,
                    })?)
                    .await?;
                loop {
                    let line = stream
                        .next()
                        .await
                        .context("The SSH worker closed the connection.")??;
                    let reply: Reply = serde_json::from_str(&line)?;
                    if reply.serial == Some(0) {
                        match reply.event {
                            Event::Snapshot(state) | Event::Resync(state, _) => {
                                return ssh::check_version(&state);
                            }
                            _ => bail!("The SSH worker did not return a workspace."),
                        }
                    }
                }
            })
            .await
            .context("Timed out checking the SSH worker version.")??;
        }
        let (tx, commands) = async_channel::bounded::<Command>(1024);
        let (events, rx) = async_channel::bounded(1024);
        tokio::spawn(async move {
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
            local: None,
            tx,
            ssh_gate: None,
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
            local: None,
            tx: async_channel::bounded(1).0,
            ssh_gate: None,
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
            let mut remote = Remote::new(Endpoint::Direct(url), token);
            if scheduling {
                remote.profile = Some(base_dir.clone());
            }
            return Self::initialize(base_dir, Some(remote), false);
        }
        Self::initialize(base_dir, None, scheduling)
    }

    /// Start the embedded desktop server on a background Tokio thread so AppKit
    /// / Metal / UI initialization can run concurrently with opening SQLite.
    pub fn start_desktop_async(base_dir: PathBuf) -> PendingDesktopClient {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        tokio::task::spawn_blocking(move || {
            #[cfg(unix)]
            if g3_server::transport::local::has_ssh_worker(&base_dir) {
                match tokio::runtime::Handle::current().block_on(Self::running_host(&base_dir)) {
                    Ok(Some(client)) => return drop(tx.send(Ok(client))),
                    Err(error) => return drop(tx.send(Err(error))),
                    Ok(None) => {}
                }
            }
            let _ = tx.send(Self::initialize(base_dir, None, true));
        });
        PendingDesktopClient { rx }
    }

    fn initialize(base_dir: PathBuf, connect: Option<Remote>, scheduling: bool) -> Result<Self> {
        let (tx, requests) = async_channel::bounded::<Command>(1024);
        let (events, rx) = async_channel::bounded(1024);
        let remote = connect.is_some();
        let mut sharing = None;
        let mut embedded = None;
        let endpoint = connect.as_ref().map(|target| target.endpoint.clone());
        let ssh_gate = matches!(endpoint, Some(Endpoint::Ssh { .. })).then(ssh::Gate::default);
        let recovery_dir = base_dir.join("recovery");
        if let Some(target) = connect {
            let gate = ssh_gate.clone();
            tokio::spawn(async move {
                // Cancelling an in-flight Add environment closes the receiver.
                // Drop the socket (and SSH child) even before authentication.
                let result = tokio::select! {
                    _ = events.closed() => return,
                    result = network(target, requests, events.clone(), gate.clone()) => result,
                };
                if let Err(e) = result {
                    if let Some(gate) = gate {
                        gate.close(format!("{e:#}"));
                    }
                    let _ = events
                        .send(Reply {
                            serial: None,
                            event: Event::Disconnected(format!("Connection closed: {e:#}")),
                        })
                        .await;
                }
            });
        } else {
            let server = Server::open(base_dir.clone())?;
            if scheduling {
                server.enable_scheduling();
                sharing = g3_server::transport::pairing::DesktopAccess::start(server.clone()).ok();
            }
            embedded = Some(server.clone());
            #[cfg(unix)]
            let local = scheduling
                .then(|| {
                    g3_server::transport::local::listen_with_sharing(
                        server.clone(),
                        &base_dir,
                        sharing.as_ref(),
                    )
                    .ok()
                })
                .flatten();
            let mut connection = Connection::new(server);
            tokio::spawn(async move {
                #[cfg(unix)]
                let _local = local;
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
            tx,
            ssh_gate,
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
    pub(crate) fn last_serial(&self) -> u64 {
        self.serial
    }

    /// Share the authenticated connection. Each thread window reserves its
    /// own range of serials so a late reply cannot reach a reopened window.
    pub(crate) fn thread_window(&self) -> (Self, Sender<Reply>) {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let (events, rx) = async_channel::bounded(256);
        (
            Self {
                local: self.local.clone(),
                tx: self.tx.clone(),
                ssh_gate: self.ssh_gate.clone(),
                rx,
                serial: NEXT.fetch_add(1, Ordering::Relaxed) << Self::REQUEST_BITS,
                remote: self.remote,
                chooser: false,
                sharing: None,
                endpoint: self.endpoint.clone(),
                recovery_dir: self.recovery_dir.clone(),
            },
            events,
        )
    }
    pub fn send(&mut self, request: Request) -> Result<u64> {
        let serial = self.serial + 1;
        let _online = self.ssh_gate.as_ref().map(ssh::Gate::online).transpose()?;
        self.tx
            .try_send(Command { serial, request })
            .map_err(|e| anyhow::anyhow!("Cannot contact the server. {e}"))?;
        self.serial = serial;
        Ok(serial)
    }
    pub(crate) fn retrying_ssh(&self) -> bool {
        self.ssh_gate.as_ref().is_some_and(ssh::Gate::retrying)
    }
    pub(crate) fn ssh_failure(&self) -> Option<String> {
        self.ssh_gate.as_ref().and_then(ssh::Gate::failure)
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
    remote: Remote,
    requests: Receiver<Command>,
    events: Sender<Reply>,
    gate: Option<ssh::Gate>,
) -> Result<()> {
    let Remote {
        endpoint: target,
        token,
        remember,
        profile,
    } = remote;
    let mut viewer = viewer::Viewer::new(profile, &target);
    let Endpoint::Direct(url) = target else {
        return ssh::connect(
            target,
            requests,
            events,
            gate.context("Missing SSH connection state")?,
        )
        .await;
    };
    let mut req = url.as_str().into_client_request()?;
    let host = req.uri().host().unwrap_or_default();
    anyhow::ensure!(
        req.uri().scheme_str() == Some("wss")
            || matches!(host, "localhost" | "127.0.0.1" | "[::1]"),
        "Use wss or a local SSH tunnel"
    );
    let original = &token;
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
    let mut auth =
        tokio_tungstenite::tungstenite::http::HeaderValue::from_str(&format!("Bearer {token}"))?;
    auth.set_sensitive(true);
    req.headers_mut().insert("Authorization", auth);
    if remember.is_some() {
        req.headers_mut().insert("x-g3-remember", "1".parse()?);
    }
    // The 8 MiB PTY log expands to up to 32 MiB as JSON byte values.
    let config = tokio_tungstenite::tungstenite::protocol::WebSocketConfig::default()
        .max_frame_size(Some(64 * 1024 * 1024));
    let (socket, response) = tokio::time::timeout(
        Duration::from_secs(15),
        connect_async_tls_with_config(req, Some(config), false, connector),
    )
    .await
    .context("Connection timed out")??;
    if let Some(remember) = remember
        && let Some(grant) = response
            .headers()
            .get("x-g3-session")
            .and_then(|v| v.to_str().ok())
        && let Some(key) = environments::grant_key(original, grant)
    {
        let _ = remember.send(PendingGrant::new(url, key));
    }
    let result = exchange(socket, &requests, &events, &mut viewer).await;
    if let Err(error) = &result
        && viewer.is_local_writer()
    {
        events
            .send(Reply {
                serial: None,
                event: Event::Disconnected(format!("Connection closed: {error:#}")),
            })
            .await?;
        // Read-only drafts belong to this device. A revoked or broken
        // connection must not stop their local save queue.
        viewer.offline(requests, events).await?;
        return Ok(());
    }
    result
}

async fn exchange<S: AsyncRead + AsyncWrite + Unpin>(
    mut socket: WebSocketStream<S>,
    requests: &Receiver<Command>,
    events: &Sender<Reply>,
    viewer: &mut viewer::Viewer,
) -> Result<()> {
    loop {
        tokio::select! {
            request=requests.recv()=>{
                let Ok(mut command)=request else {return Ok(());};
                if let Some(reply)=viewer.handle(&mut command) {
                    events.send(reply).await?;
                    continue;
                }
                socket.send(Message::Text(serde_json::to_string(&command)?.into())).await?;
            }
            frame=socket.next()=>match frame.context("Server disconnected")??{
                Message::Text(text)=>{
                    let mut reply:Reply=serde_json::from_str(&text)?;
                    viewer.apply(&mut reply.event)?;
                    events.send(reply).await?;
                }
                Message::Close(Some(frame)) if !frame.reason.is_empty() => bail!("{}", frame.reason),
                Message::Close(_)=>bail!("Server disconnected"),
                _=>{}
            }
        }
    }
}
