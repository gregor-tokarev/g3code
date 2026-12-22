//! Each link is a single-hop capability. Only the target holds the set of
//! threads launched through a link. A source may narrow the grant, never widen it.
use super::*;
use crate::{Engine, EnvironmentLink, Id, LinkRequest, Permission};
use anyhow::Context;
use axum::Json;
use reqwest::{Client, Url};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
mod saved;
pub(crate) use saved::SavedLink;

const LIFETIME: Duration = Duration::from_secs(30 * 86400);
const ENABLED: &str = "linked-environments";

#[derive(Clone)]
pub(crate) struct Grant {
    key: String,
    pub(crate) source: Id,
    pub(crate) label: String,
    receiving: Arc<tokio::sync::Mutex<()>>,
    pub(crate) permission: Option<Permission>,
    created: Arc<Mutex<HashSet<Id>>>,
    used: Instant,
    revoked: watch::Receiver<()>,
}
impl Grant {
    pub(super) fn deadline(&self) -> Instant {
        self.used + LIFETIME
    }
    pub(crate) fn active(&self) -> bool {
        self.used.elapsed() < LIFETIME && self.revoked.has_changed().is_ok()
    }
    pub(crate) fn remember(&self, id: Id) {
        self.created.lock().unwrap().insert(id);
    }
    pub(crate) fn may_edit(&self, id: Id) -> bool {
        self.permission == Some(Permission::FullAccess)
            || self.created.lock().unwrap().contains(&id)
    }
}

#[derive(Default)]
pub(crate) struct Outgoing {
    targets: HashMap<Id, Target>,
    saved: Vec<SavedLink>,
    restoring: Arc<tokio::sync::Mutex<()>>,
}
#[derive(Clone)]
pub(crate) struct Target {
    http: Client,
    url: Url,
    key: String,
}

fn identity(e: &Engine) -> (Id, String, bool) {
    let node = e.state.environment_id;
    let prefs = &e.state.options.preferences;
    let name = prefs
        .get("environment.name")
        .unwrap_or(&e.state.machine)
        .clone();
    (node, name, prefs.get(ENABLED).is_some_and(|v| v == "true"))
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "action")]
pub(crate) enum Action {
    ReadThread(crate::ThreadRead),
    MoveProjects,
    MoveBase {
        project: Id,
    },
    ResolveMove {
        transfer: Id,
    },
    Establish {
        source: Id,
        name: String,
        permission: Option<Permission>,
    },
    Call {
        tool: String,
        args: Value,
        read_only: bool,
    },
    Delegate {
        input: Box<crate::delegation::Launch>,
        limit: Box<crate::Selection>,
        parent_turn: Id,
    },
    Task {
        id: Id,
        cancel: bool,
        question: Option<Id>,
    },
    Check,
    Forget,
}

impl Keys {
    fn linked(&self, pairing: &Pairing, headers: &HeaderMap) -> Option<usize> {
        self.sessions.iter().position(|s| {
            s.generation == pairing.generation
                && s.peer
                    .as_ref()
                    .is_some_and(|peer| peer.active() && authorized(headers, &peer.key))
        })
    }
}

// Authenticate and limit concurrent uploads before buffering anything. Keep
// the small JSON limit for every other peer request, including agent tools.
pub(in crate::transport) async fn incoming_move(
    State(host): State<Host>,
    headers: HeaderMap,
    body: axum::body::Body,
) -> std::result::Result<Json<Value>, StatusCode> {
    let pairing = host.pairing.as_ref().ok_or(StatusCode::NOT_FOUND)?;
    let grant = {
        let mut keys = pairing.keys.lock().unwrap();
        let index = keys
            .linked(pairing, &headers)
            .ok_or(StatusCode::UNAUTHORIZED)?;
        let grant = keys.sessions[index]
            .peer
            .as_mut()
            .ok_or(StatusCode::UNAUTHORIZED)?;
        if grant.permission.is_none() {
            return Err(StatusCode::FORBIDDEN);
        }
        grant.used = Instant::now();
        grant.clone()
    };
    host.server
        .inner
        .lock()
        .unwrap()
        .require_links()
        .map_err(|_| StatusCode::PRECONDITION_FAILED)?;
    let guard = grant
        .receiving
        .clone()
        .try_lock_owned()
        .map_err(|_| StatusCode::CONFLICT)?;
    let bytes = tokio::time::timeout(
        Duration::from_secs(90),
        axum::body::to_bytes(body, crate::thread_transfer::MAX_BYTES),
    )
    .await
    .map_err(|_| StatusCode::REQUEST_TIMEOUT)?
    .map_err(|_| StatusCode::PAYLOAD_TOO_LARGE)?;
    let result = tokio::task::spawn_blocking(move || {
        let _guard = guard;
        host.server.receive_move(&grant, &bytes)
    })
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(match result {
        Ok(id) => json!({"result":id}),
        Err(error) => json!({"error":format!("{error:#}")}),
    }))
}

pub(in crate::transport) async fn incoming(
    State(host): State<Host>,
    headers: HeaderMap,
    Json(action): Json<Action>,
) -> std::result::Result<Json<Value>, StatusCode> {
    let pairing = host.pairing.ok_or(StatusCode::NOT_FOUND)?;
    let (node, name, enabled) = identity(&host.server.inner.lock().unwrap());
    // Check authorization before returning information about the machine.
    let deny = StatusCode::UNAUTHORIZED;
    if let Action::Establish {
        source,
        name: sender,
        permission,
    } = action
    {
        let mut keys = pairing.keys.lock().unwrap();
        let invite = keys.redeem(pairing.generation, &headers, |invitation| {
            if !enabled {
                return Err(StatusCode::PRECONDITION_FAILED);
            }
            if source == node || source.is_nil() {
                return Err(StatusCode::CONFLICT);
            }
            let required: &[Scope] = if permission.is_some() {
                &Scope::STANDARD
            } else {
                &Scope::READ_ONLY
            };
            if !required.iter().all(|s| invitation.scopes.contains(s)) {
                return Err(StatusCode::FORBIDDEN);
            }
            Ok(())
        })?;
        let key = Id::new_v4().simple().to_string();
        let (revoke, revoked) = watch::channel(());
        let peer = Grant {
            revoked,
            source,
            label: sender
                .chars()
                .filter(|c| !c.is_control())
                .take(96)
                .collect(),
            receiving: Default::default(),
            key: key.clone(),
            permission,
            created: Default::default(),
            used: Instant::now(),
        };
        let label = if invite.label.is_empty() {
            sender
                .chars()
                .filter(|c| !c.is_control())
                .take(96)
                .collect()
        } else {
            invite.label
        };
        keys.sessions.push(Session {
            generation: pairing.generation,
            id: Id::new_v4(),
            label: format!("{label} · Linked environment"),
            connected: Instant::now(),
            // Peer grants authorize a separate set of link operations.
            scopes: None,
            revoke,
            peer: Some(peer),
            reconnect: None,
        });
        return Ok(Json(json!({"environmentId":node,"name":name,"key":key})));
    }
    let grant = {
        let mut keys = pairing.keys.lock().unwrap();
        let i = keys.linked(&pairing, &headers).ok_or(deny)?;
        if matches!(action, Action::Forget) {
            keys.sessions.remove(i);
            return Ok(Json(json!({})));
        }
        if !enabled {
            return Err(StatusCode::PRECONDITION_FAILED);
        }
        let grant = keys.sessions[i].peer.as_mut().ok_or(deny)?;
        if matches!(action, Action::Check) {
            return Ok(Json(json!({"status":"Reachable"})));
        }
        grant.used = Instant::now();
        grant.clone()
    };
    let result = match action {
        Action::ReadThread(query) => {
            // A linked reader cannot forward. The expected recipient is
            // checked again on the destination before accessing SQLite.
            let mut revoked = grant.revoked.clone();
            tokio::select! {
                biased;
                _ = revoked.changed()=>return Err(deny),
                page = crate::thread_read::local(host.server.inner.clone(),query,true)=>page.and_then(|page| Ok(serde_json::to_value(page)?)),
            }
        }
        Action::MoveProjects | Action::MoveBase { .. } | Action::ResolveMove { .. } => {
            if grant.permission.is_none() {
                return Err(StatusCode::FORBIDDEN);
            }
            tokio::task::spawn_blocking(move || host.server.move_query(&grant, action))
                .await
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        }
        Action::Call {
            tool,
            args,
            read_only,
        } => {
            crate::mcp::local(
                &host.server,
                &tool,
                args,
                read_only || grant.permission.is_none(),
                Some(&grant),
            )
            .await
        }
        Action::Delegate {
            input,
            limit,
            parent_turn,
        } => {
            host.server
                .accept_delegation(&grant, *input, *limit, parent_turn)
                .await
        }
        Action::Task {
            id,
            cancel,
            question,
        } => {
            if grant.permission.is_none() || !grant.created.lock().unwrap().contains(&id) {
                return Err(StatusCode::FORBIDDEN);
            }
            let mut revoked = grant.revoked.clone();
            tokio::select! {
                biased;
                _ = revoked.changed() => return Err(deny),
                state = host.server.peer_task(id, cancel, question) => state,
            }
        }
        _ => return Err(deny),
    };
    let data = match result {
        Ok(data) => json!({"result":data}),
        Err(error) => json!({"error":error.to_string()}),
    };
    Ok(Json(data))
}

impl Engine {
    pub(crate) fn require_links(&self) -> Result<()> {
        ensure!(
            self.state
                .options
                .preferences
                .get(ENABLED)
                .is_some_and(|v| v == "true"),
            "Linked environments is off."
        );
        Ok(())
    }
    pub(crate) fn delegation_target(&self, id: Id) -> Result<Target> {
        self.require_links()?;
        self.peers
            .targets
            .get(&id)
            .context("Unknown environment link.")
            .cloned()
    }
}

pub(super) async fn release_desktop(address: &str, token: &str) -> Result<()> {
    let mut target = Target::open(address, token)?;
    ensure!(
        target
            .key
            .strip_prefix("desktop1.")
            .is_some_and(|k| k.len() == 32 && k.bytes().all(|b| b.is_ascii_hexdigit())),
        "Invalid desktop session."
    );
    target.url.set_path("/ws");
    let result = target
        .http
        .delete(target.url)
        .bearer_auth(&target.key)
        .timeout(Duration::from_secs(6))
        .send()
        .await?;
    ensure!(
        matches!(result.status().as_u16(), 204 | 401),
        "The host did not confirm removal."
    );
    Ok(())
}

impl Target {
    pub(crate) fn still_linked(&self, engine: &Engine, id: Id) -> bool {
        engine
            .delegation_target(id)
            .is_ok_and(|t| t.key == self.key)
    }

    pub(crate) async fn delegate<T: serde::de::DeserializeOwned>(
        &self,
        action: Action,
    ) -> Result<T> {
        let mut reply = self.send(action).await?;
        if let Some(error) = reply["error"].as_str() {
            anyhow::bail!("{error}");
        }
        Ok(serde_json::from_value(reply["result"].take())?)
    }

    fn open(address: &str, token: &str) -> Result<Self> {
        use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
        let mut url = Url::parse(address).context("Enter the machine address.")?;
        ensure!(
            url.username().is_empty()
                && url.password().is_none()
                && url.host_str().is_some()
                && url.query().is_none()
                && url.fragment().is_none()
                && matches!(url.path(), "/" | "/ws"),
            "Enter a host and optional port."
        );
        let scheme = match url.scheme() {
            "wss" | "https" => "https",
            "ws" | "http"
                if matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "[::1]")) =>
            {
                "http"
            }
            _ => anyhow::bail!("Use HTTPS or a loopback address."),
        };
        url.set_scheme(scheme)
            .map_err(|_| anyhow::anyhow!("Invalid address."))?;
        url.set_path("/link");
        let mut builder = Client::builder()
            .no_proxy()
            .connect_timeout(Duration::from_secs(6))
            .timeout(Duration::from_secs(55))
            .redirect_policy(reqwest::redirect::Policy::none());
        ensure!(token.len() <= 8192, "Invalid pairing code.");
        let key = if let Some(sealed) = token.strip_prefix("lan1.") {
            ensure!(scheme == "https", "Use HTTPS for a private network link.");
            let (cert, key) = sealed.split_once('.').context("Incomplete pairing link.")?;
            let cert = reqwest::Certificate::from_der(&URL_SAFE_NO_PAD.decode(cert)?)?;
            builder = builder
                .tls_built_in_root_certs(false)
                .add_root_certificate(cert);
            key
        } else {
            token
        };
        ensure!(
            !key.is_empty() && !key.chars().any(char::is_whitespace),
            "Enter a pairing code."
        );
        Ok(Self {
            http: builder.build()?,
            url,
            key: key.into(),
        })
    }
    pub(crate) async fn upload_move(&self, bytes: Vec<u8>) -> Result<Id> {
        let mut url = self.url.clone();
        url.set_path("/link/move");
        let res = self
            .http
            .post(url)
            .bearer_auth(&self.key)
            .body(bytes)
            .timeout(Duration::from_secs(150))
            .send()
            .await
            .map_err(|_| anyhow::anyhow!("Lost contact while moving this thread."))?;
        if res.status().as_u16() == 409 {
            anyhow::bail!("Another thread is moving over this link.");
        }
        let reply = Self::read_reply(res, false).await?;
        if let Some(error) = reply["error"].as_str() {
            anyhow::bail!("{error}");
        }
        Ok(serde_json::from_value(reply["result"].clone())?)
    }
    async fn send(&self, action: Action) -> Result<Value> {
        let res = self
            .http
            .post(self.url.clone())
            .bearer_auth(&self.key)
            .json(&action)
            .send()
            .await
            .map_err(|_| anyhow::anyhow!("Could not reach this environment. Try again."))?;
        if res.status().as_u16() == 422
            && matches!(
                action,
                Action::MoveProjects | Action::MoveBase { .. } | Action::ResolveMove { .. }
            )
        {
            anyhow::bail!("Update G3 Code on this machine to move threads.");
        }
        Self::read_reply(res, matches!(action, Action::Check)).await
    }
    async fn read_reply(mut res: reqwest::Response, checking: bool) -> Result<Value> {
        match res.status().as_u16() {
            200 => {}
            401 => anyhow::bail!(
                "The code has expired or access was revoked. Create a new pairing link."
            ),
            403 => anyhow::bail!(
                "The pairing link allows read-only access. Choose Read only or create a standard link."
            ),
            // Older linked servers can serve tools but do not recognize the Check action.
            422 if checking => return Ok(json!({"status":"Unknown"})),
            409 => anyhow::bail!("Choose another machine to link."),
            412 => anyhow::bail!("Turn on Linked environments in Labs on the other machine first."),
            _ => anyhow::bail!("This machine does not accept environment links."),
        }
        let mut data = Vec::new();
        while let Some(bytes) = res.chunk().await? {
            ensure!(
                data.len() + bytes.len() <= 8 * 1024 * 1024,
                "The linked machine sent a response larger than 8 MiB."
            );
            data.extend_from_slice(&bytes);
        }
        Ok(serde_json::from_slice(&data)?)
    }
}

impl Server {
    pub(crate) async fn link_request(&self, action: LinkRequest) -> Result<Event> {
        match action {
            LinkRequest::Access(_) => anyhow::bail!("Manage access from the local machine."),
            LinkRequest::ReadThread(query) => {
                return crate::thread_read::read(self.inner.clone(), query)
                    .await
                    .map(Event::ThreadPage);
            }
            LinkRequest::Name(name) => {
                let mut e = self.inner.lock().unwrap();
                let mut options = e.state.options.clone();
                match name {
                    Some(name) => {
                        let name = name.trim();
                        ensure!(
                            !name.is_empty()
                                && name.encode_utf16().count() <= 64
                                && !name.contains(char::is_control),
                            "Use a name of 1 to 64 characters."
                        );
                        options
                            .preferences
                            .insert("environment.name".into(), name.to_owned());
                    }
                    None => {
                        options.preferences.remove("environment.name");
                    }
                }
                e.db.options(&options)?;
                e.state.options = options;
                e.emit(Event::Snapshot(e.state.clone()));
            }
            LinkRequest::MoveOptions(thread) => return self.move_options(thread).await,
            LinkRequest::MoveThread {
                thread,
                revision,
                environment,
                project,
            } => {
                // Keep resolving delivery even if the initiating window closes.
                let server = self.clone();
                return tokio::spawn(async move {
                    server
                        .move_thread(thread, revision, environment, project)
                        .await
                })
                .await?;
            }
            LinkRequest::ResolveMove(thread) => return self.resolve_move(thread).await,
            LinkRequest::Refresh => {
                self.restore_links().await;
                let targets = {
                    let e = self.inner.lock().unwrap();
                    if !identity(&e).2 {
                        return Ok(Event::Ok);
                    }
                    e.peers.targets.clone()
                };
                use futures_util::{StreamExt, stream};
                stream::iter(targets)
                    .for_each_concurrent(4, |(id, t)| async move {
                        let result =
                            tokio::time::timeout(Duration::from_secs(6), t.send(Action::Check))
                                .await;
                        let status = match result {
                            Ok(Ok(r)) if r["status"] == "Reachable" => "Reachable".to_owned(),
                            Ok(Ok(r)) if r["status"] == "Unknown" => {
                                "Status check unavailable".to_owned()
                            }
                            Ok(Err(e)) => e.to_string(),
                            _ => "Not answering right now.".to_owned(),
                        };
                        self.link_status(id, &t.key, status, false);
                    })
                    .await;
            }
            LinkRequest::Enable(on) => {
                {
                    let mut e = self.inner.lock().unwrap();
                    let mut options = e.state.options.clone();
                    options.preferences.insert(ENABLED.into(), on.to_string());
                    e.db.options(&options)?;
                    e.state.options = options;
                    e.emit(Event::Snapshot(e.state.clone()));
                }
                if on {
                    self.reconnect_links();
                }
            }
            LinkRequest::Forget(id) => {
                self.forget_link(id).await?;
            }
            LinkRequest::Connect {
                address,
                code,
                permission,
                remember,
            } => {
                let (source, name, enabled) = identity(&self.inner.lock().unwrap());
                ensure!(enabled, "Turn on Linked environments in Labs.");
                let mut target = Target::open(&address, &code)?;
                let response = target
                    .send(Action::Establish {
                        source,
                        name,
                        permission: permission.clone(),
                    })
                    .await?;
                let id = serde_json::from_value(response["environmentId"].clone())?;
                ensure!(source != id, "Choose another machine to link.");
                let key = response["key"]
                    .as_str()
                    .filter(|key| {
                        key.len() == 32
                            && key.bytes().all(|b| b.is_ascii_hexdigit())
                            && *key != target.key
                    })
                    .context("Missing link credentials")?;
                target.key = key.to_owned();
                let name = response["name"]
                    .as_str()
                    .context("Missing environment name")?
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(96)
                    .collect();
                let link = EnvironmentLink {
                    id,
                    name,
                    address: target.url.origin().ascii_serialization(),
                    status: "Reachable".into(),
                    linked: crate::now(),
                    reached: crate::now(),
                    permission,
                };
                let pin = code
                    .strip_prefix("lan1.")
                    .and_then(|s| s.split_once('.'))
                    .map(|(pin, _)| pin);
                self.install_link(link, target, pin, remember).await?;
            }
        }
        Ok(Event::Ok)
    }

    fn link_status(&self, id: Id, key: &str, status: String, used: bool) {
        let mut e = self.inner.lock().unwrap();
        if !e.peers.targets.get(&id).is_some_and(|t| t.key == key) {
            return;
        }
        if let Some(link) = e.state.links.iter_mut().find(|l| l.id == id) {
            if link.status == status && !used {
                return;
            }
            link.status = status;
            if used {
                link.reached = crate::now();
            }
            e.emit(Event::Snapshot(e.state.clone()));
        }
    }
    pub(crate) async fn call_link(
        &self,
        id: Id,
        tool: &str,
        args: Value,
        read_only: bool,
    ) -> Result<Value> {
        let target = {
            let e = self.inner.lock().unwrap();
            ensure!(identity(&e).2, "Linked environments is off.");
            e.peers
                .targets
                .get(&id)
                .context("Unknown environment link.")?
                .clone()
        };
        let mut reply = target
            .send(Action::Call {
                tool: tool.to_owned(),
                args,
                read_only,
            })
            .await
            .inspect_err(|e| self.link_status(id, &target.key, e.to_string(), false))?;
        self.link_status(id, &target.key, "Reachable".into(), true);
        if let Some(message) = reply["error"].as_str() {
            anyhow::bail!("{message}");
        }
        Ok(reply
            .get_mut("result")
            .context("Invalid linked response")?
            .take())
    }
}
