use super::*;
use anyhow::ensure;
use g3_server::transport::pairing::Scope;
use std::io::{self, Read, Write};

#[derive(clap::Args)]
pub struct Pair {
    /// How long the invitation is valid, for example 60s or 5m (up to 1h).
    #[arg(long, default_value="5m", value_parser=duration)]
    ttl: u64,
    #[arg(long, default_value = "G3 Code CLI")]
    label: String,
    /// Allow viewing, file reads, diagnostics and terminal reads only.
    #[arg(long)]
    read_only: bool,
    /// Grant only these scopes. Repeat the flag and include orchestration:read.
    #[arg(long, value_enum, conflicts_with = "read_only")]
    scope: Vec<Scope>,
    /// Allow desktop reconnection for 30 days from the last connection, until revoked or the host restarts.
    #[arg(long)]
    allow_reconnect: bool,
    /// Emit a JSON object containing the private invitation URL.
    #[arg(long)]
    json: bool,
}

fn duration(value: &str) -> std::result::Result<u64, String> {
    let digits = value
        .trim()
        .trim_start_matches(|c: char| c.is_ascii_digit());
    let factor = match digits.trim() {
        "" | "s" | "second" | "seconds" => 1,
        "m" | "minute" | "minutes" => 60,
        "h" | "hour" | "hours" => 3600,
        _ => return Err("Use seconds, minutes or hours.".into()),
    };
    value
        .trim()
        .trim_end_matches(digits)
        .parse::<u64>()
        .ok()
        .and_then(|n| n.checked_mul(factor))
        .filter(|n| (1..=3600).contains(n))
        .ok_or_else(|| "Use a duration from 1 second to 1 hour.".into())
}

impl Pair {
    pub(super) async fn run(self, client: Client) -> Result<()> {
        self.issue(client, false).await
    }

    async fn issue(self, mut client: Client, details: bool) -> Result<()> {
        ensure!(
            !client.remote,
            "Run pair on the machine accepting the connection."
        );
        let scopes = if self.read_only {
            Scope::READ_ONLY.to_vec()
        } else if self.scope.is_empty() {
            Scope::STANDARD.to_vec()
        } else {
            self.scope
        };
        let Event::PairingUrl(url, row) = client
            .call(Request::Link(LinkRequest::Access(AccessRequest::Pair {
                label: self.label,
                seconds: self.ttl,
                scopes,
                allow_reconnect: self.allow_reconnect,
            })))
            .await?
        else {
            bail!("Update the running host to issue pairing links.");
        };
        let line = if self.json && details {
            let credential = url
                .split_once("#token=")
                .context("Unsupported pairing URL.")?
                .1;
            serde_json::json!({"url":url,"id":row.id,"credential":credential,
                "label":row.label,"scopes":row.scopes,"expiresAt":row.expires_at})
            .to_string()
        } else if self.json {
            serde_json::json!({"url":url}).to_string()
        } else {
            url
        };
        // A rejected pipe should not leave a fresh invitation outstanding.
        let written = {
            let mut output = io::stdout().lock();
            writeln!(output, "{line}").and_then(|_| output.flush())
        };
        if let Err(e) = written {
            let _ = client
                .call(Request::Link(LinkRequest::Access(
                    AccessRequest::RevokePairing(row.id),
                )))
                .await;
            return Err(e).context("Could not print the invitation.");
        }
        Ok(())
    }
}

#[derive(Subcommand)]
pub enum Auth {
    /// Manage single-use invitations.
    #[command(subcommand)]
    Pairing(Pairing),
    /// Manage paired desktops and incoming links.
    #[command(subcommand)]
    Session(Session),
}
#[derive(Subcommand)]
pub enum Pairing {
    /// Create a one-time local pairing URL.
    Create(Pair),
    /// List unredeemed invitations without exposing their secrets.
    List {
        #[arg(long)]
        json: bool,
    },
    /// Cancel just this invitation.
    Revoke { id: Id },
}
#[derive(Subcommand)]
pub enum Session {
    /// List active clients and their permissions without exposing credentials.
    List {
        #[arg(long)]
        json: bool,
    },
    /// Disconnect a client and revoke its reconnect access.
    Revoke { id: Id },
}

impl Auth {
    pub(super) async fn run(self, mut client: Client) -> Result<()> {
        ensure!(
            !client.remote,
            "Manage access on the machine accepting connections."
        );
        let (request, json, kind) = match self {
            Self::Pairing(Pairing::Create(pair)) => return pair.issue(client, true).await,
            Self::Pairing(Pairing::List { json }) => (AccessRequest::ListPairings, json, "pairing"),
            Self::Session(Session::List { json }) => (AccessRequest::ListSessions, json, "session"),
            Self::Pairing(Pairing::Revoke { id }) => {
                (AccessRequest::RevokePairing(id), false, "pairing")
            }
            Self::Session(Session::Revoke { id }) => {
                (AccessRequest::RevokeSession(id), false, "session")
            }
        };
        match client
            .call(Request::Link(LinkRequest::Access(request)))
            .await?
        {
            Event::Ok => println!("Revoked {kind}."),
            Event::AccessList(rows) if json => {
                let mut records = serde_json::to_value(rows)?;
                if kind == "session"
                    && let Some(rows) = records.as_array_mut()
                {
                    for row in rows {
                        row["sessionId"] = row["id"].clone();
                    }
                }
                println!("{records}");
            }
            Event::AccessList(rows) => {
                if rows.is_empty() {
                    println!("No active {kind}s.");
                }
                for row in rows {
                    let label = row.label.replace(char::is_control, " ");
                    println!("{}  {}  {}", row.id, label, row.kind);
                    let mut fields = Vec::new();
                    if let Some(on) = row.connected {
                        fields.push(if on { "Connected" } else { "Offline" }.into());
                    }
                    if let Some(end) = row.expires_at {
                        fields.push(format!("Expires {end}"));
                    }
                    if !row.scopes.is_empty() {
                        fields.push(row.scopes.join(", "));
                    }
                    if !fields.is_empty() {
                        println!("  {}", fields.join(" · "));
                    }
                }
            }
            _ => bail!("Update the running host to manage access."),
        }
        Ok(())
    }
}

#[derive(Clone, Copy, clap::ValueEnum)]
pub enum AccessLevel {
    ReadOnly,
    #[value(alias = "supervised")]
    ApprovalRequired,
    AutoAcceptEdits,
    Auto,
    FullAccess,
}
impl AccessLevel {
    fn permission(self) -> Option<Permission> {
        Some(match self {
            Self::ReadOnly => return None,
            Self::ApprovalRequired => Permission::Supervised,
            Self::AutoAcceptEdits => Permission::AcceptEdits,
            Self::Auto => Permission::Auto,
            Self::FullAccess => Permission::FullAccess,
        })
    }
}

#[derive(Subcommand)]
pub enum Environment {
    /// Display or change the name shown to connected clients.
    Name {
        #[arg(conflicts_with = "name", long)]
        reset: bool,
        name: Option<String>,
    },
    /// Enable linked environments on this machine.
    Enable,
    /// Stop new work over this machine's links.
    Disable,
    /// List linked machines and check their reachability.
    List,
    /// Link machines from a file or stdin. Use one pairing URL or address and code per line.
    Link {
        #[arg(long, default_value = "-")]
        from: PathBuf,
        #[arg(long, value_enum)]
        access: AccessLevel,
        /// Keep the separate link grant in this machine's system credential store.
        #[arg(long)]
        remember: bool,
    },
    /// Remove this link and end the session on the other machine.
    Unlink { id: Id },
}

pub(super) async fn status(client: &mut Client) -> Result<Snapshot> {
    let Event::Snapshot(state) = client.call(Request::Snapshot).await? else {
        bail!("No workspace snapshot.");
    };
    Ok(state)
}

impl Environment {
    pub(super) async fn run(self, mut client: Client) -> Result<()> {
        match self {
            Self::Name { reset, name } => {
                if reset || name.is_some() {
                    client.call(Request::Link(LinkRequest::Name(name))).await?;
                }
                let state = status(&mut client).await?;
                println!(
                    "{}",
                    state
                        .options
                        .preferences
                        .get("environment.name")
                        .unwrap_or(&state.machine)
                );
            }
            Self::Enable | Self::Disable => {
                let on = matches!(self, Self::Enable);
                client.call(Request::Link(LinkRequest::Enable(on))).await?;
                println!(
                    "Linked environments {}",
                    if on { "enabled" } else { "disabled" }
                );
            }
            Self::List => {
                client.call(Request::Link(LinkRequest::Refresh)).await?;
                let state = status(&mut client).await?;
                if !state
                    .options
                    .preferences
                    .get("linked-environments")
                    .is_some_and(|v| v == "true")
                {
                    println!("Linked environments is off.");
                }
                if state.links.is_empty() {
                    println!("No linked environments.");
                }
                for link in state.links {
                    let mode = link
                        .permission
                        .as_ref()
                        .map_or("Read only", Permission::label);
                    println!(
                        "{} ({})\n  {} · {} · {}",
                        link.name, link.id, link.status, mode, link.address
                    );
                }
            }
            Self::Unlink { id } => {
                client.call(Request::Link(LinkRequest::Forget(id))).await?;
                println!("Unlinked {id}");
            }
            Self::Link {
                from,
                access,
                remember,
            } => {
                // Do not expose credentials in argv, shell history or diagnostics.
                let input: Box<dyn Read> = if from.as_os_str() == "-" {
                    Box::new(io::stdin())
                } else {
                    Box::new(std::fs::File::open(&from).context("Open pairing link file")?)
                };
                let mut raw = String::new();
                input.take(1024 * 1024 + 1).read_to_string(&mut raw)?;
                ensure!(
                    raw.len() <= 1024 * 1024,
                    "The pairing file is larger than 1 MiB."
                );
                let mut linked = 0;
                let mut failed = 0;
                for (i, line) in raw.lines().enumerate() {
                    let line = line.trim();
                    if line.is_empty() || line.starts_with('#') {
                        continue;
                    }
                    let pair = match line.split_whitespace().collect::<Vec<_>>().as_slice() {
                        [url] => crate::client::pairing_fields(url),
                        [address, code] => Some((address.to_string(), code.to_string())),
                        _ => None,
                    };
                    let Some((address, code)) = pair else {
                        eprintln!("Line {} needs a pairing URL or address and code.", i + 1);
                        failed += 1;
                        continue;
                    };
                    let request = Request::Link(LinkRequest::Connect {
                        address,
                        code,
                        permission: access.permission(),
                        remember,
                    });
                    match client.call(request).await {
                        Ok(_) => linked += 1,
                        Err(error) => {
                            eprintln!("Line {}: {error}", i + 1);
                            failed += 1;
                        }
                    }
                }
                ensure!(linked + failed > 0, "No pairing links supplied.");
                ensure!(
                    failed == 0,
                    "Linked {linked} of {} environments.",
                    linked + failed
                );
                println!("Linked {linked} of {linked} environments.");
            }
        }
        Ok(())
    }
}
