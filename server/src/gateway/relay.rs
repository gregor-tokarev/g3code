//! Per-process loopback relay. Each upstream gets a different bearer. A changed
//! configuration or a completed provider run cancels requests and open SSE.
use super::*;
use axum::{
    Router,
    body::{Body, to_bytes},
    extract::{Path as Route, Request, State},
    http::{HeaderMap, HeaderValue, Method, StatusCode, header},
    response::Response,
    routing::any,
};
use serde_json::{Value, json};
use std::{
    io::Write,
    sync::{Arc, Mutex},
    time::Duration,
};
use subtle::ConstantTimeEq;
use tokio::{net::TcpListener, process::Command};

const LIMIT: usize = 8 * 1024 * 1024;
const SESSION: &str = "mcp-session-id";

struct Target {
    token: String,
    url: reqwest::Url,
    headers: HeaderMap,
    sessions: Mutex<HashSet<HeaderValue>>,
}
struct RouterState {
    revoke: CancellationToken,
    targets: BTreeMap<String, Target>,
    client: reqwest::Client,
}
pub(super) fn client() -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .redirect_policy(reqwest::redirect::Policy::none())
        .no_proxy()
        .connect_timeout(Duration::from_secs(10))
        .build()?)
}

async fn handle(
    State(app): State<Arc<RouterState>>,
    Route(name): Route<String>,
    req: Request,
) -> Result<Response, StatusCode> {
    let (parts, body) = req.into_parts();
    let headers = parts.headers;
    if headers.contains_key(header::ORIGIN) {
        return Err(StatusCode::FORBIDDEN);
    }
    if !matches!(parts.method, Method::POST | Method::DELETE | Method::GET) {
        return Err(StatusCode::METHOD_NOT_ALLOWED);
    }
    let Some(target) = app.targets.get(&name) else {
        return Err(StatusCode::NOT_FOUND);
    };
    let token = headers
        .get(header::AUTHORIZATION)
        .ok_or(StatusCode::UNAUTHORIZED)?;
    if headers.get_all(header::AUTHORIZATION).iter().count() != 1
        || !bool::from(target.token.as_bytes().ct_eq(token.as_bytes()))
    {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let id = headers.get(SESSION);
    if id.is_some_and(|id| !target.sessions.lock().unwrap().contains(id))
        || headers.get_all(SESSION).iter().count() > 1
    {
        return Err(StatusCode::NOT_FOUND);
    }
    let mut outgoing = target.headers.clone();
    for (name, value) in &headers {
        if matches!(name.as_str(), "accept" | "content-type" | "last-event-id")
            || name.as_str().starts_with("mcp-")
        {
            outgoing.insert(name, value.clone());
        }
    }
    let mut request = app
        .client
        .request(parts.method.clone(), target.url.clone())
        .headers(outgoing);
    if parts.method == Method::POST {
        let data = tokio::select! {
            biased;
            _=app.revoke.cancelled()=>return Err(StatusCode::NOT_FOUND),
            data=to_bytes(body,LIMIT)=>data.map_err(|_|StatusCode::PAYLOAD_TOO_LARGE)?,
        };
        request = request.body(data);
    }
    let response = tokio::select! {
        biased;
        _=app.revoke.cancelled()=>return Err(StatusCode::NOT_FOUND),
        response=request.send()=>response.map_err(|_| StatusCode::BAD_GATEWAY)?,
    };
    let status = response.status();
    if status.is_redirection() {
        return Err(StatusCode::BAD_GATEWAY);
    }
    if status.is_success() {
        let mut sessions = target.sessions.lock().unwrap();
        if let Some(issued) = response.headers().get(SESSION) {
            if sessions.len() >= 256 && !sessions.contains(issued) {
                return Err(StatusCode::TOO_MANY_REQUESTS);
            }
            sessions.insert(issued.clone());
        }
        if parts.method == Method::DELETE
            && let Some(id) = id
        {
            sessions.remove(id);
        }
    }
    let mut reply = Response::builder()
        .status(status)
        .header(header::CACHE_CONTROL, "no-store, no-transform");
    for (k, v) in response.headers() {
        if k == header::CONTENT_TYPE || k.as_str().starts_with("mcp-") {
            reply = reply.header(k, v);
        }
    }
    let stream = futures_util::stream::unfold(
        (response, app.revoke.clone()),
        |(mut response, revoke)| async move {
            let bytes = tokio::select! {
                biased;
                _=revoke.cancelled()=>None,
                bytes=response.chunk()=>bytes.transpose().map(|r|r.map_err(|_|std::io::Error::other("MCP response failed"))),
            };
            bytes.map(|b| (b, (response, revoke)))
        },
    );
    reply
        .body(Body::from_stream(stream))
        .map_err(|_| StatusCode::BAD_GATEWAY)
}

#[derive(Default)]
pub(crate) struct Session {
    pub(super) entries: Vec<Entry>,
    configured: bool,
    // Owned by this provider turn. Keep it out of the user's MCP registry,
    // discovery, probes, and the user's gateway revocation domain.
    orchestration: Option<Entry>,
    revoke: CancellationToken,
    claude_config: Option<tempfile::NamedTempFile>,
}

impl Drop for Session {
    fn drop(&mut self) {
        self.revoke.cancel();
    }
}

impl Session {
    // A running Codex process retains its initial MCP configuration. A
    // registry change cancels the original relay, even when edits are later
    // undone. Never reuse it for a new turn after that cancellation.
    pub(crate) fn current(&self, prepared: &Option<Prepared>) -> bool {
        self.configured == prepared.is_some() && !self.revoke.is_cancelled()
    }

    pub(crate) async fn open(prepared: Option<Prepared>) -> Result<Self> {
        let Some(Prepared { entries, revoke }) = prepared else {
            return Ok(Self::default());
        };
        let mut targets = BTreeMap::new();
        let mut result = Self::default();
        result.configured = true;
        result.revoke = revoke.clone();
        let mut listener = None;
        for config in entries {
            let Ok(mut entry) = config.resolve() else {
                continue;
            };
            if entry.http {
                if listener.is_none() {
                    listener = Some(TcpListener::bind("127.0.0.1:0").await?);
                }
                let addr = listener.as_ref().unwrap().local_addr()?;
                let mut headers = HeaderMap::new();
                for var in &entry.variables {
                    let mut value = HeaderValue::from_str(&var.value)?;
                    value.set_sensitive(true);
                    headers.insert(var.name.parse::<header::HeaderName>()?, value);
                }
                let token = format!(
                    "Bearer {}{}",
                    crate::Id::new_v4().simple(),
                    crate::Id::new_v4().simple()
                );
                targets.insert(
                    entry.name.clone(),
                    Target {
                        url: destination(&entry.address)?,
                        token: token.clone(),
                        headers,
                        sessions: Default::default(),
                    },
                );
                entry.address = format!("http://{addr}/mcp/up/{}", entry.name);
                entry.registration = None;
                entry.variables = vec![Variable {
                    name: "Authorization".into(),
                    value: token,
                    secret: true,
                    saved: None,
                }];
            }
            result.entries.push(entry);
        }
        if let Some(socket) = listener {
            let state = Arc::new(RouterState {
                revoke: revoke.clone(),
                targets,
                client: client()?,
            });
            let router = Router::new()
                .route("/mcp/up/{name}", any(handle))
                .with_state(state);
            tokio::spawn(async move {
                tokio::select! {
                    biased;
                    _=revoke.cancelled()=>(),
                    _=axum::serve(socket,router)=>(),
                }
            });
        }
        Ok(result)
    }
    fn visible(&self) -> impl Iterator<Item = &Entry> {
        self.entries
            .iter()
            .filter(|_| !self.revoke.is_cancelled())
            .chain(&self.orchestration)
    }
    pub(crate) fn set_orchestration(&mut self, address: String, token: String) {
        let mut name = "g3-subagents".to_owned();
        while self.entries.iter().any(|e| e.name == name) {
            name.push('_');
        }
        self.orchestration = Some(Entry {
            name,
            address,
            http: true,
            variables: vec![Variable {
                name: "Authorization".into(),
                value: token,
                secret: true,
                saved: None,
            }],
            ..Entry::default()
        });
    }
    pub(crate) fn orchestration_name(&self) -> Option<&str> {
        self.orchestration.as_ref().map(|e| e.name.as_str())
    }
    fn agent(entry: &Entry, claude: bool) -> Value {
        let vars = entry
            .variables
            .iter()
            .map(|v| (&v.name, &v.value))
            .collect::<BTreeMap<_, _>>();
        if !entry.http {
            json!({"command":entry.address,"args":entry.args,"env":vars})
        } else if claude {
            json!({"type":"http","url":entry.address,"headers":vars})
        } else {
            json!({"url":entry.address,"http_headers":vars})
        }
    }
    pub(crate) fn codex(&self, params: &mut Value) {
        for e in self.visible() {
            let mut server = Self::agent(e, false);
            if self.orchestration_name() == Some(e.name.as_str()) {
                // A waiting delegate should run as a direct call. This also
                // registers the tools on thread/resume, unlike dynamicTools.
                server["omit_tools_from"] = json!(["code_mode", "deferred"]);
                server["tool_timeout_sec"] = json!(60);
            }
            params["config"][format!("mcp_servers.{}", e.name)] = server;
        }
    }
    pub(crate) fn claude_servers(&self) -> BTreeMap<&String, Value> {
        self.visible()
            .map(|e| (&e.name, Self::agent(e, true)))
            .collect()
    }
    #[cfg(unix)]
    pub(crate) fn claude_config_path(&self) -> Option<std::path::PathBuf> {
        self.claude_config
            .as_ref()
            .map(|file| file.path().to_owned())
    }
    pub(crate) fn claude(&mut self, cmd: &mut Command) -> Result<()> {
        let servers = self.claude_servers();
        if servers.is_empty() {
            return Ok(());
        }
        // Never put credential values on argv. Keep this 0600 file alive with
        // the process, including when Claude needs to reopen it.
        let mut file = tempfile::Builder::new()
            .prefix("g3-claude-")
            .suffix(".json")
            .tempfile()?;
        serde_json::to_writer(&mut file, &json!({"mcpServers":servers}))?;
        file.flush()?;
        cmd.arg("--mcp-config").arg(file.path());
        self.claude_config = Some(file);
        Ok(())
    }
    pub(crate) fn acp(&self, http: bool) -> Vec<Value> {
        self.visible()
            .filter(|e| http || !e.http)
            .map(|e| {
                let vars = e
                    .variables
                    .iter()
                    .map(|v| json!({"name":v.name,"value":v.value}))
                    .collect::<Vec<_>>();
                if e.http {
                    json!({"name":e.name,"type":"http","url":e.address,"headers":vars})
                } else {
                    json!({"name":e.name,"command":e.address,"args":e.args,"env":vars})
                }
            })
            .collect()
    }
}
