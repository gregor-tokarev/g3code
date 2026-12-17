//! Local-owner MCP management. Neither the registry nor its mutation interface
//! crosses the workspace protocol, pairing links, snapshots or agent tools.
mod probe;
mod relay;
pub use probe::Status;
mod discovery;
mod store;
use crate::Server;
use anyhow::{Context, Result, ensure};
pub use discovery::Found;
use regex::Regex;
pub(crate) use relay::Session;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet},
    path::Path,
    sync::LazyLock,
};
use tokio_util::sync::CancellationToken;

#[derive(Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Variable {
    pub name: String,
    pub value: String,
    pub secret: bool,
    // Only set on the redacted owner view.
    #[serde(skip)]
    pub saved: Option<String>,
}

#[derive(Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Registration {
    pub client_id: String,
    pub client_secret: String,
    pub issuer: String,
    pub token_endpoint: String,
    #[serde(skip)]
    pub saved: bool,
}

#[derive(Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Entry {
    pub name: String,
    pub http: bool,
    pub address: String,
    pub args: Vec<String>,
    pub variables: Vec<Variable>,
    pub registration: Option<Registration>,
}

#[derive(Default, Clone, Serialize, Deserialize)]
struct Config {
    enabled: bool,
    entries: BTreeMap<String, Entry>,
}

pub struct View {
    pub revision: u64,
    pub enabled: bool,
    pub entries: Vec<Entry>,
}
pub enum Change {
    Enable(bool),
    Remove(String),
    Save(Option<String>, Box<Entry>),
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Name,
    Command,
    Url,
    ClientId,
    Issuer,
    Token,
    Variable(usize),
    General,
}
#[derive(Clone, Copy)]
pub struct Problem(pub Field, pub &'static str);

#[derive(Default)]
pub(crate) struct Registry {
    config: Config,
    revision: u64,
    revoke: CancellationToken,
    unavailable: bool,
}

pub(crate) struct Prepared {
    entries: Vec<Entry>,
    revoke: CancellationToken,
}

static REFERENCE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\$\{(?:env:)?([A-Za-z_][A-Za-z0-9_]*)(?::-(.*?))?\}").unwrap());
fn expand(value: &str) -> Result<String> {
    let mut result = String::new();
    let mut last = 0;
    for caps in REFERENCE.captures_iter(value) {
        let hit = caps.get(0).unwrap();
        result.push_str(&value[last..hit.start()]);
        let name = &caps[1];
        ensure!(
            !matches!(name, "G3_TOKEN" | "G3_READ_TOKEN"),
            "Reserved variable."
        );
        let val = std::env::var(name).ok();
        if let Some(fallback) = caps
            .get(2)
            .filter(|_| val.as_deref().unwrap_or_default().is_empty())
        {
            result.push_str(fallback.as_str());
        } else {
            result.push_str(&val.context("Missing environment variable.")?);
        }
        ensure!(result.len() <= 1024 * 1024, "Value too large.");
        last = hit.end();
    }
    result.push_str(&value[last..]);
    ensure!(!result.contains('\0'), "Invalid value.");
    Ok(result)
}

fn destination(value: &str) -> Result<reqwest::Url> {
    let mut url = reqwest::Url::parse(value).ok().context("Invalid URL.")?;
    ensure!(
        url.username().is_empty()
            && url.password().is_none()
            && url.fragment().is_none()
            && url.host_str().is_some(),
        "Invalid address."
    );
    if url.scheme() != "https" {
        // Pin localhost to loopback rather than trusting DNS on an unencrypted request.
        if url.host_str() == Some("localhost") {
            url.set_host(Some("127.0.0.1"))?;
        }
        ensure!(
            url.scheme() == "http"
                && url.host_str().is_some_and(|s| s
                    .trim_matches(['[', ']'])
                    .parse::<std::net::IpAddr>()
                    .is_ok_and(|i| i.is_loopback())),
            "Use HTTPS or a local HTTP address."
        );
    }
    Ok(url)
}

impl Entry {
    fn view(&self) -> Self {
        let mut entry = self.clone();
        for var in &mut entry.variables {
            if var.secret {
                var.saved = Some(var.name.clone());
                var.value = String::new();
            }
        }
        if let Some(o) = &mut entry.registration {
            o.saved = !o.client_secret.is_empty();
            o.client_secret = String::new();
        }
        entry
    }
    pub fn validate(&self, taken: bool) -> Result<(), Problem> {
        use Field::*;
        let name = &self.name;
        if name.is_empty()
            || name.len() > 48
            || !name.as_bytes()[0].is_ascii_lowercase()
            || !name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_'))
            || matches!(
                name.as_str(),
                "g3-code" | "g3-code-direct" | "t3-code" | "t3-code-direct"
            )
        {
            return Err(Problem(
                Name,
                "Use lowercase letters, digits, - and _, starting with a letter.",
            ));
        }
        if taken {
            return Err(Problem(
                Name,
                "G3 Code already has a server with this name.",
            ));
        }
        if self.http {
            if self.address.is_empty() {
                return Err(Problem(Url, "Enter the server's URL."));
            }
            if !REFERENCE.is_match(&self.address) && destination(&self.address).is_err() {
                return Err(Problem(
                    Url,
                    if self.address.starts_with("http://") {
                        "Use HTTPS or a local HTTP address."
                    } else {
                        "Enter an http:// or https:// URL."
                    },
                ));
            }
            if let Some(o) = &self.registration {
                if o.client_id.is_empty() {
                    return Err(Problem(ClientId, "Enter the client ID you registered."));
                }
                for (k, v) in [(Issuer, &o.issuer), (Token, &o.token_endpoint)] {
                    if !v.is_empty() && destination(v).is_err() {
                        return Err(Problem(k, "Enter an http:// or https:// URL."));
                    }
                }
            }
        } else if self.address.is_empty() {
            return Err(Problem(
                Command,
                "Enter the command that starts the server.",
            ));
        }
        let mut names = HashSet::new();
        for (i, v) in self.variables.iter().enumerate() {
            if v.name.is_empty()
                || v.name.contains(['=', ':', '\0'])
                || v.name.contains(char::is_whitespace)
            {
                return Err(Problem(Variable(i), "Give it a name without spaces."));
            }
            let key = if self.http {
                v.name.to_ascii_lowercase()
            } else {
                v.name.clone()
            };
            if self.http
                && (key.parse::<reqwest::header::HeaderName>().is_err()
                    || key.starts_with("mcp-")
                    || matches!(
                        key.as_str(),
                        "origin"
                            | "host"
                            | "content-length"
                            | "connection"
                            | "transfer-encoding"
                            | "proxy-authorization"
                            | "upgrade"
                            | "te"
                            | "trailer"
                            | "accept"
                            | "content-type"
                            | "last-event-id"
                    ))
            {
                return Err(Problem(Variable(i), "Choose a different header name."));
            }
            if !names.insert(key) {
                return Err(Problem(Variable(i), "This name is already used above."));
            }
            if v.secret && v.value.is_empty() && v.saved.is_none() {
                return Err(Problem(Variable(i), "Enter a value, or remove it."));
            }
        }
        Ok(())
    }
    fn restore(&mut self, previous: Option<&Entry>) -> Result<(), Problem> {
        let same = previous
            .filter(|p| p.address == self.address && p.http == self.http && p.args == self.args);
        for (index, v) in self.variables.iter_mut().enumerate() {
            if let Some(name) = v.saved.take().filter(|_| v.value.is_empty()) {
                let old = same
                    .and_then(|p| p.variables.iter().find(|o| o.name == name && o.secret))
                    .ok_or(Problem(
                        Field::Variable(index),
                        "Enter the secret again for this destination.",
                    ))?;
                v.value.clone_from(&old.value);
                v.secret = true;
            }
            if self.http
                && v.name.eq_ignore_ascii_case("authorization")
                && !REFERENCE.is_match(&v.value)
            {
                v.secret = true;
            }
        }
        if let Some(o) = &mut self.registration
            && std::mem::take(&mut o.saved)
            && o.client_secret.is_empty()
        {
            let old = same
                .and_then(|p| p.registration.as_ref())
                .filter(|p| {
                    p.client_id == o.client_id
                        && p.issuer == o.issuer
                        && p.token_endpoint == o.token_endpoint
                })
                .ok_or(Problem(
                    Field::General,
                    "Enter the client secret again for this destination.",
                ))?;
            o.client_secret.clone_from(&old.client_secret);
        }
        Ok(())
    }
    fn resolve(&self) -> Result<Self> {
        let mut entry = self.clone();
        entry.address = expand(&entry.address)?;
        if self.http {
            entry.address = destination(&entry.address)?.to_string();
        }
        for arg in &mut entry.args {
            *arg = expand(arg)?;
        }
        for v in &mut entry.variables {
            v.value = expand(&v.value)?;
            if self.http {
                reqwest::header::HeaderValue::from_str(&v.value)?;
            }
        }
        Ok(entry)
    }
}

impl Registry {
    pub(crate) fn load(root: &Path) -> Self {
        let mut registry = Self::default();
        match store::load(root) {
            Ok(config) => registry.config = config,
            Err(_) => registry.unavailable = true,
        }
        registry
    }
    pub(crate) fn prepare(&self) -> Option<Prepared> {
        let config = &self.config;
        if self.unavailable || !config.enabled || config.entries.is_empty() {
            return None;
        }
        Some(Prepared {
            entries: config.entries.values().cloned().collect(),
            revoke: self.revoke.child_token(),
        })
    }
}

impl Drop for Registry {
    fn drop(&mut self) {
        self.revoke.cancel();
    }
}

impl Server {
    pub fn gateway_enabled(&self) -> bool {
        self.inner.lock().unwrap().gateway.config.enabled
    }
    pub fn gateway_view(&self) -> View {
        let e = self.inner.lock().unwrap();
        let g = &e.gateway;
        View {
            revision: g.revision,
            enabled: g.config.enabled,
            entries: g.config.entries.values().map(Entry::view).collect(),
        }
    }
    pub fn update_gateway(&self, revision: u64, change: Change) -> Result<(), Problem> {
        use Field::*;
        let mut e = self.inner.lock().unwrap();
        let registry = &e.gateway;
        if registry.unavailable {
            return Err(Problem(
                General,
                "Could not open the private MCP configuration. Restore its files before making changes.",
            ));
        }
        let conflict = Problem(
            General,
            "MCP servers changed. Reopen this dialog and try again.",
        );
        if registry.revision != revision {
            return Err(conflict);
        }
        let mut config = registry.config.clone();
        match change {
            Change::Enable(value) => config.enabled = value,
            _ if !config.enabled => return Err(conflict),
            Change::Remove(name) => {
                config.entries.remove(&name).ok_or(conflict)?;
            }
            Change::Save(previous, mut entry) => {
                let old = previous
                    .map(|name| config.entries.remove(&name).ok_or(conflict))
                    .transpose()?;
                entry.validate(config.entries.contains_key(&entry.name))?;
                entry.restore(old.as_ref())?;
                config.entries.insert(entry.name.clone(), *entry);
            }
        }
        store::save(&e.root, &config)
            .map_err(|_| Problem(General, "Could not save private MCP configuration."))?;
        e.gateway.revoke.cancel();
        e.gateway.revoke = CancellationToken::new();
        e.gateway.revision += 1;
        e.gateway.config = config;
        Ok(())
    }
}
