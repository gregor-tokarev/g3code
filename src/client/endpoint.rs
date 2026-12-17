use anyhow::{Context, Result, ensure};
use tokio_tungstenite::tungstenite::http::Uri;

/// A saved destination only names the route. Authentication is per connection.
#[derive(Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Endpoint {
    Direct(String),
    Ssh {
        host: String,
        username: String,
        port: Option<u16>,
    },
}

impl Endpoint {
    pub fn direct(input: &str) -> Result<Self> {
        let input = input.trim();
        ensure!(!input.is_empty(), "Enter a backend host.");
        ensure!(
            !input.contains(['?', '#', '@']),
            "Enter the host only. Put your pairing code in the separate field."
        );
        let (scheme, rest) = input.split_once("://").unwrap_or(("", input));
        let authority = rest
            .trim_end_matches('/')
            .strip_suffix("/ws")
            .unwrap_or_else(|| rest.trim_end_matches('/'));
        ensure!(!authority.contains('/'), "Enter a backend host.");
        let uri: Uri = format!("ws://{authority}/ws")
            .parse()
            .context("Invalid backend host.")?;
        let host = uri.host().context("Enter a backend host.")?;
        let local = matches!(host, "127.0.0.1" | "localhost" | "[::1]");
        let proto = match scheme {
            "" if local => "ws",
            "wss" | "https" | "" => "wss",
            "http" | "ws" if local => "ws",
            _ => anyhow::bail!("Use wss:// or a loopback address."),
        };
        ensure!(
            !host.is_empty() && (authority == host || uri.port_u16().is_some_and(|p| p > 0)),
            "Invalid backend host or port."
        );
        let port = if local && proto == "ws" && uri.port().is_none() {
            ":3775"
        } else {
            ""
        };
        Ok(Self::Direct(format!("{proto}://{authority}{port}/ws")))
    }

    pub fn ssh(host: &str, username: &str, port: &str) -> Result<Self> {
        let (inline_user, host) = host.trim().rsplit_once('@').unwrap_or(("", host.trim()));
        let username = if username.trim().is_empty() {
            inline_user.trim()
        } else {
            username.trim()
        };
        let host = host.trim();
        let (host, inline_port) = if let Some(rest) = host.strip_prefix('[') {
            let (ip, tail) = rest.split_once(']').context("Invalid SSH host.")?;
            ensure!(
                tail.is_empty() || tail.starts_with(':'),
                "Invalid SSH port."
            );
            (ip, tail.strip_prefix(':').unwrap_or(""))
        } else if host.matches(':').count() == 1 {
            host.split_once(':').unwrap()
        } else {
            (host, "")
        };
        let port = if port.trim().is_empty() {
            inline_port
        } else {
            port.trim()
        };
        let host = host.trim();
        ensure!(!host.is_empty(), "SSH host or alias is required.");
        // Keep user-supplied hostnames safe for OpenSSH config expansion.
        let valid = |s: &str| {
            !s.starts_with('-')
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        };
        ensure!(
            valid(host) || host.parse::<std::net::Ipv6Addr>().is_ok(),
            "Enter a host or SSH config alias."
        );
        ensure!(
            valid(username),
            "Enter a username without spaces or special characters."
        );
        let port = match port.trim() {
            "" => None,
            value => Some(
                value
                    .parse::<u16>()
                    .ok()
                    .filter(|p| *p > 0 && !value.starts_with('+'))
                    .context("SSH port must be between 1 and 65535.")?,
            ),
        };
        Ok(Self::Ssh {
            host: host.into(),
            username: username.into(),
            port,
        })
    }

    pub fn label(&self) -> String {
        match self {
            Self::Direct(url) => url
                .split_once("://")
                .map_or(url.as_str(), |p| p.1)
                .split(['/', '?', '#'])
                .next()
                .unwrap_or_default()
                .rsplit('@')
                .next()
                .unwrap_or_default()
                .to_owned(),
            Self::Ssh {
                host,
                username,
                port,
            } => {
                let user = if username.is_empty() {
                    String::new()
                } else {
                    format!("{username}@")
                };
                let suffix = port.map(|n| format!(":{n}")).unwrap_or_default();
                format!("SSH · {user}{host}{suffix}")
            }
        }
    }
}

pub fn pairing_fields(value: &str) -> Option<(String, String)> {
    let raw = value.trim();
    if !raw.contains(['?', '#']) {
        return None;
    }
    // URL parsers treat "machine:port" as an opaque scheme. Determine
    // whether a scheme was supplied before parsing the host and port.
    let address = raw.split(['?', '#']).next()?;
    let mut url = if address.starts_with("//") {
        url::Url::parse(&format!("https:{raw}"))
    } else if address.contains("://") {
        url::Url::parse(raw)
    } else {
        url::Url::parse(&format!("https://{raw}"))
    }
    .ok()?;
    if url.host_str() == Some("pair") && matches!(url.scheme(), "g3code" | "t3code") {
        let (_, embedded) = url.query_pairs().find(|(k, _)| k == "pairingUrl")?;
        url = url::Url::parse(&embedded).ok()?;
    }
    if !matches!(url.scheme(), "http" | "https" | "ws" | "wss")
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return None;
    }
    let token = |mut pairs: url::form_urlencoded::Parse<'_>| {
        pairs
            .find(|(key, _)| key == "token")
            .map(|(_, value)| value.trim().to_owned())
            .filter(|value| !value.is_empty())
    };
    let code = token(url::form_urlencoded::parse(
        url.fragment().unwrap_or("").as_bytes(),
    ))
    .or_else(|| token(url.query_pairs()))?;
    let host = url
        .query_pairs()
        .find(|(key, _)| key == "host")
        .map(|(_, value)| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| url.origin().ascii_serialization());
    // Both connection forms validate the endpoint before submitting.
    // Split even an unsupported transport so its code replaces the old
    // field and stays out of Host. Never recursively unpack nested links.
    if host.contains(['?', '#', '@']) {
        return None;
    }
    Some((host, code))
}
