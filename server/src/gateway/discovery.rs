//! Read-only import suggestions. Only plain references are carried over
//! from the provider's environment variables and HTTP headers.
use super::*;
use serde_json::Value;
use std::path::PathBuf;

#[derive(Clone)]
pub struct Found {
    pub entry: Entry,
    pub sources: Vec<&'static str>,
    pub unsupported: bool,
    pub reenter_args: bool,
}

static SIMPLE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:(?:Bearer|Basic|Token) )?\$\{(?:env:)?[A-Za-z_][A-Za-z0-9_]*\}$").unwrap()
});
static ENV: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Za-z_][A-Za-z0-9_]*$").unwrap());
static ARG: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(auth|secret|key|token|password|bearer|credential|://|[a-zA-Z0-9_\-]{36,})")
        .unwrap()
});

fn is_safe_path_segment(segment: &str) -> bool {
    if segment.is_empty()
        || segment.len() > 256
        || !(segment.starts_with('/')
            || segment.starts_with("~/")
            || segment.starts_with("./")
            || segment.starts_with("../"))
    {
        return false;
    }
    if segment.contains("://")
        || segment.contains('@')
        || segment.bytes().any(|b| b < 0x20 || b == 0x7f)
    {
        return false;
    }
    let lower = segment.to_ascii_lowercase();
    !lower.ends_with(".pem")
        && !lower.ends_with(".key")
        && !lower.ends_with(".p12")
        && !lower.ends_with(".pfx")
        && !lower.ends_with(".env")
        && !lower.contains("id_rsa")
        && !lower.contains("id_ed25519")
        && !lower.contains("netrc")
        && !lower.contains("secret")
        && !lower.contains("credential")
        && !lower.contains("password")
        && !lower.contains("token")
}

// Allowlist-only literal import: keep unknown values masked as secrets so
// unrecognized credentials (e.g. PGPASSWORD) are never exposed as plain text.
fn is_safe_literal(key: &str, value: &str, http: bool) -> bool {
    if SIMPLE.is_match(value) {
        return true;
    }
    if value.is_empty() || value.len() > 256 || value.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return false;
    }
    let lower_key = key.to_ascii_lowercase();
    if http {
        return matches!(
            lower_key.as_str(),
            "accept" | "accept-language" | "content-type" | "user-agent"
        ) && !ARG.is_match(value);
    }
    const SECRET_NAME_PARTS: &[&str] = &[
        "pass", "pwd", "secret", "token", "key", "auth", "cred", "cookie", "session", "sign",
        "priv", "cert", "jwt", "bearer", "oauth", "dsn", "conn", "salt", "hash", "webhook",
        "license",
    ];
    if SECRET_NAME_PARTS.iter().any(|part| lower_key.contains(part)) {
        return false;
    }
    if value.contains("://") || value.contains('@') {
        return false;
    }
    let lower_val = value.to_ascii_lowercase();
    if matches!(
        lower_val.as_str(),
        "true"
            | "false"
            | "1"
            | "0"
            | "yes"
            | "no"
            | "on"
            | "off"
            | "debug"
            | "info"
            | "warn"
            | "warning"
            | "error"
            | "trace"
            | "fatal"
            | "silent"
            | "verbose"
            | "dev"
            | "development"
            | "prod"
            | "production"
            | "staging"
            | "test"
            | "local"
            | "auto"
            | "always"
            | "never"
            | "json"
            | "text"
            | "plain"
            | "pretty"
            | "stdio"
            | "utf-8"
            | "utf8"
    ) {
        return true;
    }
    // Plain short numeric settings (ports, timeouts, retry counts).
    if value.len() <= 8 {
        let digits = value.strip_prefix('-').unwrap_or(value);
        if !digits.is_empty()
            && digits.chars().all(|c| c.is_ascii_digit() || c == '.')
            && digits.matches('.').count() <= 1
            && digits.chars().any(|c| c.is_ascii_digit())
        {
            return true;
        }
    }
    // Safe local paths and PATH-like colon-separated lists of local paths.
    if is_safe_path_segment(value)
        || (value.contains(':')
            && matches!(
                key,
                "PATH" | "NODE_PATH" | "PYTHONPATH" | "LD_LIBRARY_PATH" | "DYLD_LIBRARY_PATH"
            )
            && value
                .split(':')
                .all(|seg| seg.is_empty() || is_safe_path_segment(seg)))
    {
        return true;
    }
    matches!(
        key,
        "LANG"
            | "LC_ALL"
            | "LC_CTYPE"
            | "TZ"
            | "TERM"
            | "COLORTERM"
            | "NO_COLOR"
            | "FORCE_COLOR"
            | "NODE_ENV"
            | "RUST_LOG"
            | "RUST_BACKTRACE"
            | "LOG_LEVEL"
            | "DEBUG"
            | "PORT"
            | "HOST"
            | "TMPDIR"
            | "HOME"
            | "SHELL"
            | "EDITOR"
            | "VISUAL"
            | "PAGER"
            | "XDG_CONFIG_HOME"
            | "XDG_DATA_HOME"
            | "XDG_CACHE_HOME"
            | "NODE_OPTIONS"
    ) && !ARG.is_match(value)
}

fn file(path: PathBuf, codex: bool) -> Option<Value> {
    let info = path.symlink_metadata().ok()?;
    if !info.is_file() || info.len() > 4 * 1024 * 1024 {
        return None;
    }
    let text = std::fs::read_to_string(path).ok()?;
    if codex {
        let data: toml::Value = toml::from_str(&text).ok()?;
        serde_json::to_value(data).ok()
    } else {
        serde_json::from_str(&text).ok()
    }
}
fn parse(name: &str, agent: &'static str, def: &Value) -> Option<Found> {
    if matches!(
        name,
        "g3-code" | "g3-code-direct" | "t3-code" | "t3-code-direct"
    ) {
        return None;
    }
    let codex = agent == "Codex";
    let mut entry = Entry {
        name: name.to_owned(),
        ..Default::default()
    };
    let mut reenter_args = false;
    if let Some(cmd) = def["command"].as_str() {
        entry.address = cmd.to_owned();
        let args = def["args"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str);
        for arg in args {
            if ARG.is_match(arg) && !SIMPLE.is_match(arg) {
                entry.args.clear();
                reenter_args = true;
                break;
            }
            entry.args.push(arg.to_owned());
        }
    } else {
        entry.http = true;
        let url = ["url", "serverUrl", "httpUrl"]
            .iter()
            .find_map(|key| def[*key].as_str())?;
        if (SIMPLE.is_match(url) || destination(url).is_ok_and(|u| u.query().is_none()))
            && !ARG.is_match(url.split_once("://").map_or("", |p| p.1))
        {
            entry.address = url.into();
        }
    }
    let mut names = HashSet::new();
    let http = entry.http;
    let mut add = |name: &str, value: String, secret: bool| {
        let key = if http {
            name.to_ascii_lowercase()
        } else {
            name.into()
        };
        if names.insert(key) {
            entry.variables.push(Variable {
                name: name.into(),
                value,
                secret,
                saved: None,
            });
        }
    };
    let field = match (http, codex) {
        (true, true) => "http_headers",
        (true, false) => "headers",
        _ => "env",
    };
    for (key, val) in def[field].as_object().into_iter().flatten() {
        if let Some(value) = val.as_str() {
            let safe = is_safe_literal(key, value, http);
            add(key, if safe { value.into() } else { String::new() }, !safe);
        }
    }
    if codex && http {
        if let Some(key) = def["bearer_token_env_var"]
            .as_str()
            .filter(|s| ENV.is_match(s))
        {
            add("Authorization", format!("Bearer ${{{key}}}"), false);
        }
        for (key, val) in def["env_http_headers"].as_object().into_iter().flatten() {
            if let Some(s) = val.as_str().filter(|s| ENV.is_match(s)) {
                add(key, format!("${{{s}:-}}"), false);
            }
        }
    } else if codex {
        for key in def["env_vars"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter(|s| ENV.is_match(s))
        {
            add(key, format!("${{{key}:-}}"), false);
        }
    }
    Some(Found {
        entry,
        sources: vec![agent],
        unsupported: def["type"] == "sse",
        reenter_args,
    })
}

impl Server {
    pub fn agent_mcp_servers(&self) -> Vec<Found> {
        let mut found: Vec<Found> = vec![];
        let Some(home) = dirs::home_dir().filter(|_| self.gateway_enabled()) else {
            return found;
        };
        let dir = |key: &str, default: &str| {
            std::env::var_os(key)
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .unwrap_or_else(|| home.join(default))
        };
        for (agent, path) in [
            ("Claude", dir("CLAUDE_CONFIG_DIR", "").join(".claude.json")),
            ("Codex", dir("CODEX_HOME", ".codex").join("config.toml")),
            (
                "Cursor",
                dir("CURSOR_CONFIG_DIR", ".cursor").join("mcp.json"),
            ),
            ("Kiro", home.join(".kiro/settings/mcp.json")),
            (
                "Antigravity",
                home.join(".gemini/antigravity/mcp_config.json"),
            ),
            ("fx", dir("FX_HOME", ".fx").join("mcp.json")),
        ] {
            let Some(data) = file(path, agent == "Codex") else {
                continue;
            };
            let field = if agent == "Codex" {
                "mcp_servers"
            } else {
                "mcpServers"
            };
            let mut scopes = vec![&data];
            if agent == "Claude"
                && let Some(projects) = data["projects"].as_object()
            {
                scopes.extend(projects.values());
            }
            for scope in scopes {
                for (name, def) in scope[field].as_object().into_iter().flatten() {
                    let Some(item) = parse(name, agent, def) else {
                        continue;
                    };
                    if let Some(other) = found
                        .iter_mut()
                        .find(|o| o.entry == item.entry && o.unsupported == item.unsupported)
                    {
                        if !other.sources.contains(&agent) {
                            other.sources.push(agent);
                        }
                    } else {
                        found.push(item);
                    }
                }
            }
        }
        found
    }
}
