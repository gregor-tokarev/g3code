//! Authenticated native client transport. Local embedded clients use Server directly.
mod attachments;
pub mod credentials;
#[cfg(unix)]
pub mod local;
pub mod pairing;
use crate::{Event, Request, Server};
use anyhow::{Result, ensure};
use axum::{
    Router,
    extract::{
        State, WebSocketUpgrade,
        ws::{CloseFrame, Message, WebSocket},
    },
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    routing::get,
};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, path::PathBuf};
use subtle::ConstantTimeEq;
use tokio::{
    net::TcpListener,
    sync::{broadcast, mpsc},
};

#[derive(Serialize, Deserialize)]
pub struct Command {
    pub serial: u64,
    pub request: Request,
}

#[derive(Serialize, Deserialize)]
pub struct Reply {
    pub serial: Option<u64>,
    pub event: Event,
}

#[derive(Clone)]
struct Host {
    server: Server,
    token: String,
    read_only: Option<String>,
    pairing: Option<pairing::Pairing>,
}

pub async fn serve(server: Server, listener: TcpListener, token: String) -> Result<()> {
    ensure!(
        token.len() >= 32,
        "Set G3_TOKEN to at least 32 random characters"
    );
    ensure!(
        listener.local_addr()?.ip().is_loopback(),
        "Bind to localhost and use an SSH tunnel for remote access"
    );
    let read_only = std::env::var("G3_READ_TOKEN").ok();
    ensure!(
        read_only
            .as_ref()
            .is_none_or(|v| v.len() >= 32 && v != &token),
        "G3_READ_TOKEN must be distinct and at least 32 characters"
    );
    axum::serve(
        listener,
        router(Host {
            server,
            token,
            read_only,
            pairing: None,
        }),
    )
    .await?;
    Ok(())
}
fn router(host: Host) -> Router {
    Router::new()
        .route("/link", axum::routing::post(pairing::peers::incoming))
        .route(
            "/link/move",
            axum::routing::post(pairing::peers::incoming_move),
        )
        .route("/mcp", axum::routing::post(mcp))
        .route("/health", get(|| async { "ok" }))
        .route("/ws", get(upgrade).delete(revoke_desktop))
        .with_state(host)
}

async fn revoke_desktop(State(host): State<Host>, headers: HeaderMap) -> StatusCode {
    if host
        .pairing
        .is_some_and(|pairing| pairing.remove_desktop(&headers))
    {
        StatusCode::NO_CONTENT
    } else {
        StatusCode::UNAUTHORIZED
    }
}

async fn upgrade(
    State(host): State<Host>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> impl IntoResponse {
    let mut revocation = host.pairing.as_ref().and_then(|p| p.accept(&headers));
    if revocation.is_none() && !authorized(&headers, &host.token) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let reconnect = revocation.as_mut().and_then(|a| a.reconnect.take());
    let mut response =
        ws.max_message_size(16 * 1024 * 1024)
            .on_upgrade(move |mut socket| async move {
                let scopes = revocation.as_ref().map(|a| a.scopes.clone());
                let connection = handle(host.server, &mut socket, scopes);
                if let Some(access) = revocation.as_mut() {
                    tokio::select! {
                        biased;
                        _ = access.revocation.changed() => {
                            let _ = socket.send(Message::Close(Some(CloseFrame {
                                code: 1008,
                                reason: "Access to this environment was revoked.".into(),
                            }))).await;
                        }
                        _ = connection => {}
                    }
                } else {
                    let _ = connection.await;
                }
            });
    if let Some(key) = reconnect
        && let Ok(mut header) = axum::http::HeaderValue::from_str(&key)
    {
        header.set_sensitive(true);
        response.headers_mut().insert("x-g3-session", header);
    }
    response
}

/// Standalone hosts and detached SSH workers both need time to interrupt
/// providers before Tokio shuts down.
pub async fn shutdown_signal() -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut term = signal(SignalKind::terminate())?;
        tokio::select! {
            result = tokio::signal::ctrl_c() => result,
            _ = term.recv() => Ok(()),
        }
    }
    #[cfg(not(unix))]
    tokio::signal::ctrl_c().await
}

/// Keep slow file and Git requests ordered on their own bounded queue. The
/// request loop remains available for agent control and live notifications.
pub struct Connection {
    server: Server,
    events: broadcast::Receiver<Event>,
    terminal: Option<broadcast::Receiver<Event>>,
    work: mpsc::Sender<(Command, std::path::PathBuf)>,
    replies: mpsc::Receiver<Reply>,
    pending: tokio::task::JoinSet<Reply>,
    checkouts: tokio::task::JoinSet<Reply>,
    outstanding: HashMap<u64, (PathBuf, bool)>,
    tails: HashMap<PathBuf, tokio::sync::oneshot::Receiver<()>>,
    git: HashMap<u64, tokio_util::sync::CancellationToken>,
}

impl Connection {
    pub fn new(server: Server) -> Self {
        let (work, mut jobs) = mpsc::channel::<(Command, std::path::PathBuf)>(16);
        let (results, replies) = mpsc::channel(4);
        let worker = server.clone();
        tokio::spawn(async move {
            let mut uploads = attachments::Uploads::default();
            loop {
                let job = if let Some(delay) = uploads.next_expiry() {
                    match tokio::time::timeout(delay, jobs.recv()).await {
                        Ok(job) => job,
                        Err(_) => {
                            uploads.expire();
                            continue;
                        }
                    }
                } else {
                    jobs.recv().await
                };
                let Some((command, path)) = job else {
                    break;
                };
                if results.is_closed() {
                    break;
                }
                let result = match command.request {
                    request @ (Request::PrepareTriage
                    | Request::StageAttachment(_)
                    | Request::CancelUpload(_)
                    | Request::ReadAttachment(..)) => uploads.handle(&worker, request).await,
                    request => worker.request_at(request, Some(path)).await,
                };
                if results
                    .send(Reply::result(command.serial, result))
                    .await
                    .is_err()
                {
                    break;
                }
            }
        });
        Self {
            events: server.subscribe(),
            server,
            terminal: None,
            work,
            replies,
            pending: tokio::task::JoinSet::new(),
            checkouts: Default::default(),
            outstanding: Default::default(),
            tails: Default::default(),
            git: Default::default(),
        }
    }

    pub async fn dispatch(&mut self, command: Command) -> Option<Reply> {
        let serial = command.serial;
        let result = match &command.request {
            Request::Steer(..)
            | Request::SteerQueued(..)
            | Request::SearchMessages(_)
            | Request::ReadUsageHistory
            | Request::HostResources
            | Request::Generator(_)
            | Request::Link(_)
                if self.pending.len() >= 16 =>
            {
                Err(anyhow::anyhow!("Too many pending requests"))
            }
            Request::Interrupt(id) => {
                // Initiate Stop in wire order. Only the wait for process
                // cleanup is asynchronous, independent of the slow RPC cap.
                match self.server.begin_interrupt(*id) {
                    Ok(wait) => {
                        self.pending
                            .spawn(async move { Reply::result(serial, wait.await) });
                        return None;
                    }
                    Err(error) => Err(error),
                }
            }
            Request::CancelGit(key) => match self.git.get(key) {
                Some(stop) => {
                    stop.cancel();
                    Ok(Event::Ok)
                }
                None => Err(anyhow::anyhow!("This Git operation has already finished.")),
            },
            Request::Steer(..)
            | Request::SteerQueued(..)
            | Request::SearchMessages(_)
            | Request::ReadUsageHistory
            | Request::HostResources
            | Request::Generator(_)
            | Request::Link(_) => {
                let server = self.server.clone();
                self.pending.spawn(async move {
                    Reply::result(serial, server.request(command.request).await)
                });
                return None;
            }
            Request::New {
                planned_worktree: Some(_),
                ..
            }
            | Request::CreateProject { .. }
            | Request::ReadTranscript(_)
            | Request::PrepareTriage
            | Request::StageAttachment(_)
            | Request::CancelUpload(_)
            | Request::ReadAttachment(..)
            | Request::AttachTranscript { .. }
            | Request::ListUnusedWorktrees
            | Request::RemoveUnusedWorktree(_)
            | Request::ProjectSources
            | Request::ScanHistory(_)
            | Request::ImportHistory { .. }
            | Request::Import { .. }
            | Request::SourceTools
            | Request::RefreshProjectFile(_)
            | Request::PullDetail(_)
            | Request::CheckoutPull { .. }
            | Request::PullDiff(_)
            | Request::GithubRepository(_)
            | Request::BrowseFolders(_)
            | Request::TrackFolder { .. }
            | Request::ViewProject(..)
            | Request::RecoverWorkspace { .. }
            | Request::Repository(..)
            | Request::OpenProjectFolder { .. }
            | Request::Inbox { .. } => {
                match self.work.try_send((command, std::path::PathBuf::new())) {
                    Ok(()) => return None,
                    Err(_) => Err(anyhow::anyhow!(
                        "Workspace queue full. Retry after the current operation."
                    )),
                }
            }
            Request::Workspace(id, _)
            | Request::DesktopTree(id, ..)
            | Request::DesktopRead(id, ..)
            | Request::ProjectFile(id, ..)
            | Request::SubmitModels(id, ..)
            | Request::SubmitInWorktree(id, ..) => {
                let cwd = self
                    .server
                    .inner
                    .lock()
                    .unwrap()
                    .thread(*id)
                    .map(|t| t.cwd.clone());
                let read = match &command.request {
                    Request::Workspace(_, action) => action.concurrent_read(),
                    Request::DesktopRead(..)
                    | Request::DesktopTree(..)
                    | Request::ProjectFile(..) => true,
                    _ => false,
                };
                match cwd {
                    Err(error) => Err(error),
                    Ok(path)
                        if self.checkouts.len() >= 128
                            || self
                                .outstanding
                                .values()
                                .filter(|(p, plain)| *p == path && *plain == read)
                                .count()
                                >= 16 =>
                    {
                        Err(anyhow::anyhow!(
                            "Workspace queue full. Retry when the current operation finishes."
                        ))
                    }
                    Ok(_) if self.outstanding.contains_key(&serial) => {
                        Err(anyhow::anyhow!("Duplicate workspace request."))
                    }
                    Ok(path) => {
                        // Keep writes ordered. A long hook must not hold up
                        // file browsing or review, even in the same checkout.
                        self.tails.retain(|_, tail| {
                            matches!(
                                tail.try_recv(),
                                Err(tokio::sync::oneshot::error::TryRecvError::Empty)
                            )
                        });
                        let (done, tail) = tokio::sync::oneshot::channel();
                        self.outstanding.insert(serial, (path.clone(), read));
                        let previous = (!read)
                            .then(|| self.tails.insert(path.clone(), tail))
                            .flatten();
                        let mut server = self.server.clone();
                        server.workspace_stop = server.workspace_stop.child_token();
                        let git = matches!(&command.request, Request::Workspace(_, a) if a.writes_git())
                            || matches!(
                                &command.request,
                                Request::SubmitInWorktree(..) | Request::SubmitModels(..)
                            );
                        if git {
                            self.git.insert(serial, server.workspace_stop.clone());
                        }
                        // A connection only owns the reply. In particular,
                        // disconnecting after claim_batch must not abandon
                        // the remaining prompts with an already cleared draft.
                        let job = async move {
                            if let Some(previous) = previous {
                                let _ = previous.await;
                            }
                            let result = if server.workspace_stop.is_cancelled() {
                                Err(anyhow::anyhow!("Workspace operation cancelled."))
                            } else {
                                server.request_at(command.request, Some(path)).await
                            };
                            let _ = done.send(());
                            Reply::result(serial, result)
                        };
                        let job = if git {
                            self.server.git_jobs.spawn(job)
                        } else {
                            tokio::spawn(job)
                        };
                        self.checkouts.spawn(async move {
                            job.await
                                .unwrap_or_else(|error| Reply::result(serial, Err(error.into())))
                        });
                        return None;
                    }
                }
            }
            _ => {
                if self.terminal.is_none()
                    && matches!(
                        command.request,
                        Request::Terminal(..) | Request::Terminals(_) | Request::Scrollback(..)
                    )
                {
                    self.terminal = Some(self.server.output.subscribe());
                }
                self.server.request(command.request).await
            }
        };
        Some(Reply::result(serial, result))
    }

    pub async fn next_reply(&mut self) -> Reply {
        let event = tokio::select! {
            Some(reply) = self.replies.recv() => return reply,
            Some(Ok(reply)) = self.checkouts.join_next() => {
                if let Some(serial) = reply.serial {
                    self.git.remove(&serial);
                    self.outstanding.remove(&serial);
                }
                return reply;
            }
            Some(Ok(reply)) = self.pending.join_next() => return reply,
            event = self.events.recv() => event.unwrap_or_else(|_| self.server.resync(&mut self.events)),
            output = async { self.terminal.as_mut().unwrap().recv().await }, if self.terminal.is_some() => {
                output.unwrap_or_else(|_| {
                    self.terminal = Some(self.server.output.subscribe());
                    Event::RefreshTerminals
                })
            }
        };
        Reply {
            serial: None,
            event,
        }
    }
}

impl Reply {
    fn result(serial: u64, result: Result<Event>) -> Self {
        Self {
            serial: Some(serial),
            event: result.unwrap_or_else(|e| Event::Error(format!("{e:#}"))),
        }
    }
}

async fn handle(
    mut server: Server,
    socket: &mut WebSocket,
    scopes: Option<Vec<pairing::Scope>>,
) -> Result<()> {
    server.restore_worktrees = scopes
        .as_ref()
        .is_none_or(|s| s.contains(&pairing::Scope::Git));
    let mut connection = Connection::new(server);
    loop {
        let mut reply = tokio::select! {
            frame = socket.recv() => {
                let Some(frame) = frame else { break };
                match frame? {
                    Message::Close(_) => break,
                    Message::Text(text) => {
                        let command: Command = serde_json::from_str(&text)?;
                        if scopes.as_ref().is_some_and(|s| !pairing::permits(s, &command.request)) {
                            Reply { serial: Some(command.serial), event: Event::Error("Your pairing permissions do not allow this action.".into()) }
                        } else {
                            let Some(reply) = connection.dispatch(command).await else { continue };
                            reply
                        }
                    }
                    _ => continue,
                }
            }
            reply = connection.next_reply() => reply
        };
        if let Some(scopes) = &scopes {
            let diagnostics = scopes.contains(&pairing::Scope::Diagnostics);
            let hide_usage = |thread: &mut crate::Thread| {
                thread.usage = Default::default();
                thread.usage_by_provider.clear();
                thread.usage_samples.clear();
            };
            match &mut reply.event {
                Event::Snapshot(s) | Event::Resync(s, _) => {
                    s.client_scopes = Some(scopes.clone());
                    s.quota_sources.clear();
                    s.links.clear();
                    if !diagnostics || !scopes.contains(&pairing::Scope::Read) {
                        s.usage_history = None;
                    }
                    if !diagnostics {
                        s.options.preferences.remove("usage.prices");
                        s.threads.iter_mut().for_each(hide_usage);
                    }
                }
                Event::Thread(thread) | Event::ThreadState(thread, _) if !diagnostics => {
                    hide_usage(thread)
                }
                Event::Terminal(..)
                | Event::Terminals(..)
                | Event::TerminalActivity(..)
                | Event::ActionStarted { .. }
                | Event::Closed(..)
                | Event::RefreshTerminals
                    if !scopes.contains(&pairing::Scope::TerminalRead) =>
                {
                    continue;
                }
                _ => {}
            }
        }
        socket
            .send(Message::Text(serde_json::to_string(&reply)?.into()))
            .await?;
    }
    Ok(())
}

fn authorized(headers: &HeaderMap, token: &str) -> bool {
    let value = headers
        .get("authorization")
        .map(|v| v.as_bytes())
        .unwrap_or_default();
    !headers.contains_key("origin") && bool::from(value.ct_eq(format!("Bearer {token}").as_bytes()))
}

async fn mcp(
    State(host): State<Host>,
    headers: HeaderMap,
    axum::Json(msg): axum::Json<serde_json::Value>,
) -> impl IntoResponse {
    let read_only = !authorized(&headers, &host.token);
    if read_only
        && !host.pairing.as_ref().is_some_and(|p| p.can_read(&headers))
        && !host
            .read_only
            .as_deref()
            .is_some_and(|token| authorized(&headers, token))
    {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    if msg["jsonrpc"] != "2.0" || !msg["method"].is_string() {
        return StatusCode::BAD_REQUEST.into_response();
    }
    if msg.get("id").is_none() {
        return StatusCode::ACCEPTED.into_response();
    }
    axum::Json(crate::mcp::handle(host.server, msg, read_only).await).into_response()
}
