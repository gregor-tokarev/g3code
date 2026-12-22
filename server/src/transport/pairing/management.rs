//! Owner-only management of invitations and active clients. The local socket
//! shares the same in-memory grants as Sharing & access, including LAN grants.
use super::*;
use crate::{AccessRecord, AccessRequest};
use chrono::{SecondsFormat, Utc};

fn expires(deadline: Instant) -> String {
    let time = Utc::now() + deadline.saturating_duration_since(Instant::now());
    time.to_rfc3339_opts(SecondsFormat::Secs, true)
}

impl Invitation {
    pub(super) fn record(&self) -> AccessRecord {
        AccessRecord {
            id: self.id,
            label: self.label.clone(),
            kind: if self.allow_reconnect {
                "Pairing with reconnect"
            } else {
                "Pairing"
            }
            .into(),
            scopes: self.scopes.iter().map(Scope::name).collect(),
            connected: None,
            expires_at: Some(expires(self.deadline)),
        }
    }
}

impl LocalInvites {
    pub(in crate::transport) fn manage(
        &mut self,
        server: &Server,
        action: AccessRequest,
    ) -> Result<Event> {
        use AccessRequest::*;
        if let Pair {
            label,
            seconds,
            scopes,
            allow_reconnect,
        } = action
        {
            return self.issue(server, label, seconds, scopes, allow_reconnect);
        }
        let Some((_, pairing)) = &self.endpoint else {
            ensure!(
                matches!(action, ListSessions | ListPairings),
                "No active pairing or session with that ID."
            );
            return Ok(Event::AccessList(Vec::new()));
        };
        let mut keys = pairing.keys.lock().unwrap();
        let now = Instant::now();
        keys.local_invites.retain(|i| i.deadline > now);
        keys.invite.take_if(|i| i.deadline <= now);
        keys.sessions.retain(Session::active);
        match action {
            Pair { .. } => unreachable!(),
            ListPairings => {
                let rows = keys
                    .invite
                    .iter()
                    .chain(&keys.local_invites)
                    .map(Invitation::record)
                    .collect();
                Ok(Event::AccessList(rows))
            }
            ListSessions => {
                let rows = keys
                    .sessions
                    .iter()
                    .map(|s| {
                        let (kind, connected, expires_at) = if let Some(peer) = &s.peer {
                            let access = peer
                                .permission
                                .as_ref()
                                .map_or("Read only", crate::Permission::label);
                            (
                                format!("Link · {access}"),
                                None,
                                Some(expires(peer.deadline())),
                            )
                        } else {
                            (
                                "Desktop".into(),
                                Some(!s.revoke.is_closed()),
                                s.reconnect.as_ref().map(|(_, deadline)| expires(*deadline)),
                            )
                        };
                        AccessRecord {
                            id: s.id,
                            label: s.label.clone(),
                            kind,
                            connected,
                            expires_at,
                            scopes: s.scopes.iter().flatten().map(Scope::name).collect(),
                        }
                    })
                    .collect();
                Ok(Event::AccessList(rows))
            }
            RevokePairing(id) => {
                let previous = keys.local_invites.len();
                keys.local_invites.retain(|i| i.id != id);
                ensure!(
                    keys.invite.take_if(|i| i.id == id).is_some()
                        || keys.local_invites.len() < previous,
                    "No active pairing with that ID."
                );
                Ok(Event::Ok)
            }
            RevokeSession(id) => {
                let previous = keys.sessions.len();
                keys.sessions.retain(|s| s.id != id);
                ensure!(
                    keys.sessions.len() < previous,
                    "No active session with that ID."
                );
                Ok(Event::Ok)
            }
        }
    }
}
