//! Desktop-only, short-lived invitations. Redeem a link once in the WebSocket
//! handshake. Never let a link double as the standalone server or MCP token.
use super::*;
mod lan;
pub(crate) mod peers;
mod permissions;
pub use permissions::Scope;
pub(super) use permissions::permits;

use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::{sync::watch, task::JoinSet};
use uuid::Uuid;

struct Invitation {
    generation: Option<Uuid>,
    key: String,
    deadline: Instant,
    label: String,
    scopes: Vec<Scope>,
}

struct Session {
    generation: Option<Uuid>,
    id: Uuid,
    label: String,
    connected: Instant,
    scopes: Option<Vec<Scope>>,
    revoke: watch::Sender<()>,
    peer: Option<peers::Grant>,
}

/// The desktop can list active grants without exposing the invitation
/// secret or the linked environment's reconnect key.
pub struct ConnectedClient {
    pub id: Uuid,
    pub label: String,
    pub connected: Instant,
    pub scopes: Option<Vec<Scope>>,
}

#[derive(Default)]
struct Keys {
    invite: Option<Invitation>,
    sessions: Vec<Session>,
    mcp: Option<String>,
}
#[derive(Clone)]
pub(super) struct Pairing {
    generation: Option<Uuid>,
    keys: Arc<Mutex<Keys>>,
}

impl Pairing {
    pub(super) fn accept(&self, headers: &HeaderMap) -> Option<(watch::Receiver<()>, Vec<Scope>)> {
        let mut keys = self.keys.lock().unwrap();
        let invite = keys.invite.as_ref()?;
        if invite.generation != self.generation
            || invite.deadline <= Instant::now()
            || !authorized(headers, &invite.key)
        {
            return None;
        }
        let invite = keys.invite.take()?;
        let (revoke, rx) = watch::channel(());
        keys.sessions.retain(|s| {
            s.peer
                .as_ref()
                .map_or_else(|| !s.revoke.is_closed(), peers::Grant::active)
        });
        keys.sessions.push(Session {
            generation: self.generation,
            id: Uuid::new_v4(),
            label: invite.label,
            connected: Instant::now(),
            scopes: Some(invite.scopes.clone()),
            revoke,
            peer: None,
        });
        Some((rx, invite.scopes))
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

pub struct DesktopAccess {
    pub started: Instant,
    host: Host,
    network: Option<lan::Network>,
    port: u16,
    pairing: Pairing,
    _service: JoinSet<()>,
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
    pub fn create_link(&self, label: String, mut scopes: Vec<Scope>) -> String {
        if !scopes.contains(&Scope::View) {
            scopes.push(Scope::View);
        }
        let key = Uuid::new_v4().simple().to_string();
        self.pairing.keys.lock().unwrap().invite = Some(Invitation {
            generation: self.network.as_ref().map(|n| n.generation),
            key: key.clone(),
            deadline: Instant::now() + Duration::from_secs(300),
            label,
            scopes,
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
        keys.sessions.retain(|s| {
            s.peer
                .as_ref()
                .map_or_else(|| !s.revoke.is_closed(), peers::Grant::active)
        });
        keys.sessions
            .iter()
            .map(|s| ConnectedClient {
                id: s.id,
                label: s.label.clone(),
                connected: s.connected,
                scopes: s.scopes.clone(),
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
                .invite
                .as_ref()
                .is_some_and(|i| i.deadline > Instant::now())
            || keys.sessions.iter().any(|s| {
                s.peer
                    .as_ref()
                    .map_or_else(|| !s.revoke.is_closed(), peers::Grant::active)
            })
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
