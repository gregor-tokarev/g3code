//! Desktop-only, short-lived invitations. Redeem a link once in the WebSocket
//! handshake. Never let a link double as the standalone server or MCP token.
use super::*;
mod lan;
pub(crate) mod peers;
mod permissions;
pub use permissions::Scope;
pub use permissions::permits;

use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::{sync::watch, task::JoinSet};
use uuid::Uuid;
const RECONNECT_LIFETIME: Duration = Duration::from_secs(30 * 86400);
#[cfg(unix)]
mod management;

struct Invitation {
    id: Uuid,
    generation: Option<Uuid>,
    key: String,
    deadline: Instant,
    label: String,
    scopes: Vec<Scope>,
    allow_reconnect: bool,
}

struct Session {
    generation: Option<Uuid>,
    id: Uuid,
    label: String,
    connected: Instant,
    scopes: Option<Vec<Scope>>,
    revoke: watch::Sender<()>,
    peer: Option<peers::Grant>,
    reconnect: Option<(String, Instant)>,
}

impl Session {
    fn active(&self) -> bool {
        if let Some(peer) = &self.peer {
            return peer.active();
        }
        !self.revoke.is_closed()
            || self
                .reconnect
                .as_ref()
                .is_some_and(|(_, until)| *until > Instant::now())
    }
}

pub(super) struct Access {
    pub(super) revocation: watch::Receiver<()>,
    pub(super) scopes: Vec<Scope>,
    pub(super) reconnect: Option<String>,
}

/// The desktop can list active grants without exposing the invitation
/// secret or the linked environment's reconnect key.
pub struct ConnectedClient {
    pub id: Uuid,
    pub label: String,
    pub connected: Instant,
    pub scopes: Option<Vec<Scope>>,
    pub online: bool,
    pub remembered: bool,
}

#[derive(Default)]
struct Keys {
    invite: Option<Invitation>,
    local_invites: Vec<Invitation>,
    sessions: Vec<Session>,
    mcp: Option<String>,
}

impl Keys {
    fn redeem(
        &mut self,
        generation: Option<Uuid>,
        headers: &HeaderMap,
        check: impl FnOnce(&Invitation) -> std::result::Result<(), StatusCode>,
    ) -> std::result::Result<Invitation, StatusCode> {
        let now = Instant::now();
        let valid = |i: &Invitation| {
            i.generation == generation && i.deadline > now && authorized(headers, &i.key)
        };
        if let Some(invite) = self.invite.as_ref().filter(|i| valid(i)) {
            check(invite)?;
            return self.invite.take().ok_or(StatusCode::UNAUTHORIZED);
        }
        let i = self
            .local_invites
            .iter()
            .position(valid)
            .ok_or(StatusCode::UNAUTHORIZED)?;
        check(&self.local_invites[i])?;
        Ok(self.local_invites.swap_remove(i))
    }
}
#[derive(Clone)]
pub(super) struct Pairing {
    generation: Option<Uuid>,
    keys: Arc<Mutex<Keys>>,
}

impl Pairing {
    pub(super) fn remove_desktop(&self, headers: &HeaderMap) -> bool {
        let mut keys = self.keys.lock().unwrap();
        let count = keys.sessions.len();
        keys.sessions.retain(|s| {
            s.generation != self.generation
                || !s
                    .reconnect
                    .as_ref()
                    .is_some_and(|(key, _)| authorized(headers, key))
        });
        count != keys.sessions.len()
    }

    pub(super) fn accept(&self, headers: &HeaderMap) -> Option<Access> {
        let mut keys = self.keys.lock().unwrap();
        keys.sessions.retain(Session::active);
        // A reconnect key is valid only on this listener and for this
        // grant. Replace a half-open socket instead of duplicating access.
        if let Some(session) = keys.sessions.iter_mut().find(|s| {
            s.generation == self.generation
                && s.reconnect
                    .as_ref()
                    .is_some_and(|(key, until)| *until > Instant::now() && authorized(headers, key))
        }) {
            let scopes = session.scopes.clone()?;
            let (revoke, revocation) = watch::channel(());
            session.revoke = revoke;
            session.connected = Instant::now();
            if let Some((_, until)) = &mut session.reconnect {
                *until = session.connected + RECONNECT_LIFETIME;
            }
            return Some(Access {
                revocation,
                scopes,
                reconnect: None,
            });
        }
        let invite = keys.redeem(self.generation, headers, |_| Ok(())).ok()?;
        let (revoke, rx) = watch::channel(());
        let reconnect = (invite.allow_reconnect
            && headers.get("x-g3-remember").is_some_and(|v| v == "1")
            && keys
                .sessions
                .iter()
                .filter(|s| s.reconnect.is_some())
                .count()
                < 128)
            .then(|| format!("desktop1.{}", Uuid::new_v4().simple()));
        keys.sessions.push(Session {
            generation: self.generation,
            id: Uuid::new_v4(),
            label: invite.label,
            connected: Instant::now(),
            scopes: Some(invite.scopes.clone()),
            revoke,
            peer: None,
            reconnect: reconnect
                .clone()
                .map(|key| (key, Instant::now() + RECONNECT_LIFETIME)),
        });
        Some(Access {
            revocation: rx,
            scopes: invite.scopes,
            reconnect,
        })
    }

    pub(super) fn can_read(&self, headers: &HeaderMap) -> bool {
        self.keys
            .lock()
            .unwrap()
            .mcp
            .as_deref()
            .is_some_and(|key| authorized(headers, key))
    }
}

/// Release a desktop grant without sending a pairing code to the server
/// again. The URL, certificate pin and redirect policy match the handshake.
pub async fn release_desktop(address: &str, key: &str) -> Result<()> {
    peers::release_desktop(address, key).await
}

pub struct DesktopAccess {
    pub started: Instant,
    host: Host,
    network: Option<lan::Network>,
    port: u16,
    pairing: Pairing,
    _service: JoinSet<()>,
}

/// The local owner can mint a new loopback-only invitation without restarting
/// the server. Reuse the desktop's session list and revocation controls. On
/// a headless server bind a listener only when the owner requests one.
#[cfg(unix)]
#[derive(Default)]
pub(super) struct LocalInvites {
    endpoint: Option<(u16, Pairing)>,
    service: Option<DesktopAccess>,
}

#[cfg(unix)]
impl LocalInvites {
    pub(super) fn active(&self) -> bool {
        self.endpoint.as_ref().is_some_and(|(_, pairing)| {
            let keys = pairing.keys.lock().unwrap();
            let now = Instant::now();
            keys.local_invites
                .iter()
                .chain(&keys.invite)
                .any(|i| i.deadline > now)
                || keys.sessions.iter().any(Session::active)
        })
    }

    pub(super) fn new(desktop: Option<&DesktopAccess>) -> Self {
        Self {
            endpoint: desktop.map(|s| (s.port, s.pairing.clone())),
            service: None,
        }
    }
    fn issue(
        &mut self,
        server: &Server,
        label: String,
        seconds: u64,
        scopes: Vec<Scope>,
        allow_reconnect: bool,
    ) -> Result<Event> {
        ensure!(
            (1..=3600).contains(&seconds),
            "Pairing links can last from 1 second to 1 hour."
        );
        ensure!(
            label.chars().count() <= 96 && !label.contains(char::is_control),
            "Invalid client label."
        );
        ensure!(
            scopes.contains(&Scope::View),
            "Desktop connections require orchestration:read."
        );
        ensure!(
            !scopes.contains(&Scope::TerminalUse) || scopes.contains(&Scope::TerminalRead),
            "Operating a terminal requires terminal:read."
        );
        let scopes = Scope::STANDARD
            .into_iter()
            .filter(|v| scopes.contains(v))
            .collect();
        if self.endpoint.is_none() {
            let local = DesktopAccess::start(server.clone())?;
            self.endpoint = Some((local.port, local.pairing.clone()));
            self.service = Some(local);
        }
        let (port, pairing) = self.endpoint.as_ref().unwrap();
        let mut keys = pairing.keys.lock().unwrap();
        keys.local_invites.retain(|i| i.deadline > Instant::now());
        ensure!(
            keys.local_invites.len() < 32,
            "Too many pending invitations. Use one, revoke access or let them expire."
        );
        let key = Uuid::new_v4().simple().to_string();
        let invitation = Invitation {
            id: Uuid::new_v4(),
            generation: None,
            key: key.clone(),
            deadline: Instant::now() + Duration::from_secs(seconds),
            label,
            allow_reconnect,
            scopes,
        };
        let record = invitation.record();
        keys.local_invites.push(invitation);
        Ok(Event::PairingUrl(
            format!("http://127.0.0.1:{port}/#token={key}"),
            record,
        ))
    }
}
impl DesktopAccess {
    pub fn start(server: Server) -> Result<Self> {
        let socket = std::net::TcpListener::bind(("127.0.0.1", 0))?;
        socket.set_nonblocking(true)?;
        let port = socket.local_addr()?.port();
        let listener = TcpListener::from_std(socket)?;
        let pairing = Pairing {
            generation: None,
            keys: Default::default(),
        };
        let host = Host {
            server,
            token: Uuid::new_v4().simple().to_string(),
            read_only: None,
            pairing: Some(pairing.clone()),
        };
        let mut tasks = JoinSet::new();
        let local = host.clone();
        tasks.spawn(async move {
            let _ = axum::serve(listener, router(local)).await;
        });
        Ok(Self {
            started: Instant::now(),
            host,
            network: None,
            port,
            pairing,
            _service: tasks,
        })
    }
    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}/", self.port)
    }
    pub fn create_link(
        &self,
        label: String,
        mut scopes: Vec<Scope>,
        allow_reconnect: bool,
    ) -> String {
        if !scopes.contains(&Scope::View) {
            scopes.push(Scope::View);
        }
        let key = Uuid::new_v4().simple().to_string();
        self.pairing.keys.lock().unwrap().invite = Some(Invitation {
            id: Uuid::new_v4(),
            generation: self.network.as_ref().map(|n| n.generation),
            key: key.clone(),
            deadline: Instant::now() + Duration::from_secs(300),
            label,
            scopes,
            allow_reconnect,
        });
        if let Some(n) = &self.network {
            format!("{}#token=lan1.{}.{key}", n.url, n.cert)
        } else {
            format!("{}#token={key}", self.url())
        }
    }

    pub fn mcp_config(&self) -> String {
        let mut keys = self.pairing.keys.lock().unwrap();
        let token = keys
            .mcp
            .get_or_insert_with(|| Uuid::new_v4().simple().to_string());
        serde_json::json!({"mcpServers":{"g3code":{"url":format!("{}mcp",self.url()),"headers":{"Authorization":format!("Bearer {token}")}}}}).to_string()
    }
    pub fn sessions(&self) -> Vec<ConnectedClient> {
        let mut keys = self.pairing.keys.lock().unwrap();
        keys.sessions.retain(Session::active);
        keys.sessions
            .iter()
            .map(|s| ConnectedClient {
                id: s.id,
                label: s.label.clone(),
                connected: s.connected,
                scopes: s.scopes.clone(),
                online: s.peer.is_some() || !s.revoke.is_closed(),
                remembered: s.reconnect.is_some(),
            })
            .collect()
    }
    pub fn revoke_session(&self, id: Uuid) {
        self.pairing
            .keys
            .lock()
            .unwrap()
            .sessions
            .retain(|s| s.id != id);
    }
    pub fn has_invitation(&self) -> bool {
        self.pairing
            .keys
            .lock()
            .unwrap()
            .invite
            .as_ref()
            .is_some_and(|i| i.deadline > Instant::now())
    }
    pub fn can_revoke(&self) -> bool {
        let keys = self.pairing.keys.lock().unwrap();
        keys.mcp.is_some()
            || keys
                .local_invites
                .iter()
                .any(|i| i.deadline > Instant::now())
            || keys
                .invite
                .as_ref()
                .is_some_and(|i| i.deadline > Instant::now())
            || keys.sessions.iter().any(Session::active)
    }
    pub fn revoke(&self) {
        let mut keys = self.pairing.keys.lock().unwrap();
        *keys = Keys::default();
    }
}
impl Drop for DesktopAccess {
    fn drop(&mut self) {
        self.revoke();
    }
}
