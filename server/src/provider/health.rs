use super::*;
use std::time::Duration;
use tokio::io::AsyncReadExt;

mod login;

enum AccountStatus {
    SignedIn,
    SignedOut,
    NotRequired,
}

// The status command may print account details. Only its exit status is used.
async fn login_status(runtime: &Runtime, claude: bool) -> Option<AccountStatus> {
    let args = if claude {
        ["auth", "status"]
    } else {
        ["login", "status"]
    };
    let status = tokio::time::timeout(
        Duration::from_secs(8),
        Command::new(&runtime.executable)
            .envs(&runtime.env)
            .args(args)
            .env_remove("G3_TOKEN")
            .env_remove("G3_READ_TOKEN")
            .env_remove("CLAUDECODE")
            .env_remove("CLAUDE_CODE_ENTRYPOINT")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .status(),
    )
    .await
    .ok()?
    .ok()?;
    match status.code()? {
        0 => Some(AccountStatus::SignedIn),
        1 => Some(AccountStatus::SignedOut),
        _ => None,
    }
}

async fn auth(
    provider: &Provider,
    runtime: &Runtime,
    claude: bool,
    exit: &mut Option<i32>,
    models: &mut Option<Vec<CodexModel>>,
) -> Option<AccountStatus> {
    if claude {
        return login_status(runtime, true).await;
    }
    let extra = provider.arguments.get(2..)?;
    // Probe the effective configuration even when the login command would
    // have succeeded. Different homes can expose different model catalogs.
    let available = tokio::time::timeout(
        Duration::from_secs(20),
        codex_available(runtime, extra, exit, models),
    )
    .await
    .ok()
    .flatten();
    if available.is_none() && exit.is_none() && extra.is_empty() && runtime.arguments.is_empty() {
        login_status(runtime, false).await
    } else {
        available
    }
}

fn codex_child(runtime: &Runtime, extra: &[String]) -> Option<tokio::process::Child> {
    // Forward configuration overrides, never life-cycle flags such as
    // --startup-sign-out, subcommands or listening addresses during discovery.
    let mut command = Command::new(&runtime.executable);
    command.args(["app-server", "--stdio"]);
    let mut args = extra.iter().chain(&runtime.arguments);
    while let Some(arg) = args.next() {
        let (key, inline) = arg.split_once('=').unwrap_or((arg, ""));
        if !matches!(key, "-c" | "--config" | "--enable" | "--disable") {
            return None;
        }
        let value = if arg.contains('=') {
            inline
        } else {
            args.next()?
        };
        if value.is_empty() || value.starts_with('-') {
            return None;
        }
        command.arg(key).arg(value);
    }
    command
        .envs(&runtime.env)
        .env_remove("G3_TOKEN")
        .env_remove("G3_READ_TOKEN")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .ok()
}

// Ask the configured CLI for the same per-workspace catalog that it uses
// when running a turn. The filesystem alone includes disabled and internal
// skills, and misses additional roots selected by the provider.
pub(crate) async fn codex_skills(
    runtime: &Runtime,
    extra: &[String],
    cwd: &std::path::Path,
) -> Option<Vec<SkillInfo>> {
    tokio::time::timeout(Duration::from_secs(4), async {
        let mut child = codex_child(runtime, extra)?;
        let mut input = child.stdin.take()?;
        let mut lines = BufReader::new(child.stdout.take()?.take(4 * 1024 * 1024)).lines();
        let init = json!({"id":1, "method":"initialize", "params":{
            "capabilities":{"experimentalApi":true},
            "clientInfo":{"name":"g3code","version":env!("CARGO_PKG_VERSION")}
        }});
        input.write_all(format!("{init}\n").as_bytes()).await.ok()?;
        let mut ready = false;
        while let Some(line) = lines.next_line().await.ok()? {
            let mut frame: Value = serde_json::from_str(&line).ok()?;
            if frame.get("method").is_some() {
                continue;
            }
            match frame.get("id")?.as_u64()? {
                1 if !ready && frame.get("result").is_some() => {
                    ready = true;
                    let request = json!({"id":2,"method":"skills/list","params":{"cwds":[cwd]}});
                    input
                        .write_all(
                            format!("{{\"method\":\"initialized\"}}\n{request}\n").as_bytes(),
                        )
                        .await
                        .ok()?;
                }
                2 if ready => {
                    let data = frame["result"]["data"].as_array_mut()?;
                    let entry = data
                        .iter()
                        .find(|e| e["cwd"].as_str().map(std::path::Path::new) == Some(cwd))?;
                    let mut seen = std::collections::HashSet::new();
                    let mut skills = Vec::new();
                    for item in entry["skills"].as_array()?.iter().take(512) {
                        if item["enabled"] != true {
                            continue;
                        }
                        let Some(name) = item["name"].as_str().map(str::trim) else {
                            continue;
                        };
                        if name.is_empty()
                            || name.len() > 128
                            || name.contains(char::is_control)
                            || !seen.insert(name.to_lowercase())
                        {
                            continue;
                        }
                        let interface = &item["interface"];
                        let label = interface["displayName"]
                            .as_str()
                            .filter(|s| !s.is_empty())
                            .unwrap_or(name);
                        let details = item["description"].as_str().unwrap_or_default();
                        let short = item["shortDescription"]
                            .as_str()
                            .or_else(|| interface["shortDescription"].as_str())
                            .unwrap_or(details);
                        let path = std::path::Path::new(item["path"].as_str().unwrap_or_default());
                        let scope = item["scope"].as_str().unwrap_or_default();
                        let source = match scope {
                            _ if path.components().any(|p| p.as_os_str() == "plugins") => "App",
                            "system" => "System",
                            "repo" => "Repo",
                            "user" => "Personal",
                            "project" => "Project",
                            _ => "Provider",
                        };
                        let instructions = path
                            .strip_prefix(cwd)
                            .ok()
                            .filter(|path| {
                                path.components()
                                    .all(|p| matches!(p, std::path::Component::Normal(_)))
                            })
                            .map(std::path::Path::to_owned)
                            .or_else(|| path.is_absolute().then(|| path.to_owned()));
                        skills.push(SkillInfo {
                            name: name.to_owned(),
                            label: label.chars().take(128).collect(),
                            description: short.chars().take(400).collect(),
                            details: if details == short {
                                String::new()
                            } else {
                                details.chars().take(2048).collect()
                            },
                            source: source.to_owned(),
                            instructions,
                        });
                    }
                    return Some(skills);
                }
                _ => return None,
            }
        }
        None
    })
    .await
    .ok()
    .flatten()
}

async fn codex_available(
    runtime: &Runtime,
    extra: &[String],
    exit: &mut Option<i32>,
    models: &mut Option<Vec<CodexModel>>,
) -> Option<AccountStatus> {
    let mut child = codex_child(runtime, extra)?;
    let mut input = child.stdin.take()?;
    let mut lines = BufReader::new(child.stdout.take()?.take(4 * 1024 * 1024)).lines();
    let initialize = json!({
        "id": 1,
        "method": "initialize",
        "params": {"capabilities": {"experimentalApi": true}, "clientInfo": {"name": "g3code", "version": env!("CARGO_PKG_VERSION")}}
    });
    if input
        .write_all(format!("{initialize}\n").as_bytes())
        .await
        .is_err()
    {
        drop(input);
        *exit = child.wait().await.ok()?.code().filter(|c| *c != 0);
        return None;
    }
    let mut initialized = false;
    while let Some(line) = lines.next_line().await.ok()? {
        let frame: Value = serde_json::from_str(&line).ok()?;
        if frame.get("method").is_some() {
            continue;
        }
        let result = frame.get("result")?.as_object()?;
        match frame.get("id")?.as_u64()? {
            1 if !initialized => {
                initialized = true;
                input
                    .write_all(
                        concat!(
                            r#"{"method":"initialized"}"#,
                            "\n",
                            r#"{"id":2,"method":"account/read","params":{"refreshToken":false}}"#,
                            "\n"
                        )
                        .as_bytes(),
                    )
                    .await
                    .ok()?;
            }
            2 if initialized => {
                // Discard all account details. No token refresh, usage query
                // or thread creation is needed to decide availability.
                let account = match result.get("account").unwrap_or(&Value::Null) {
                    Value::Null => Some(if result.get("requiresOpenaiAuth")?.as_bool()? {
                        AccountStatus::SignedOut
                    } else {
                        AccountStatus::NotRequired
                    }),
                    Value::Object(account) if account.get("type")?.is_string() => {
                        Some(AccountStatus::SignedIn)
                    }
                    _ => None,
                };
                // Availability is already known. Older CLIs may not support
                // model/list, so never let a missing page clear the catalog
                // or revoke a successful sign-in.
                *models = tokio::time::timeout(
                    Duration::from_secs(5),
                    read_models(&mut input, &mut lines),
                )
                .await
                .ok()
                .flatten();
                return account;
            }
            _ => return None,
        }
    }
    drop(input);
    *exit = child.wait().await.ok()?.code().filter(|c| *c != 0);
    None
}

async fn read_models(
    input: &mut ChildStdin,
    lines: &mut Lines<BufReader<tokio::io::Take<ChildStdout>>>,
) -> Option<Vec<CodexModel>> {
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Page {
        data: Vec<CodexModel>,
        next_cursor: Option<String>,
    }
    let mut params = json!({});
    let mut models = Vec::new();
    // Also bounded by the stdout byte budget and the probe deadline.
    for id in 3..=66_u64 {
        let request = json!({"id":id, "method":"model/list", "params": params});
        input
            .write_all(format!("{request}\n").as_bytes())
            .await
            .ok()?;
        let page: Page = loop {
            let line = lines.next_line().await.ok()??;
            let mut frame: Value = serde_json::from_str(&line).ok()?;
            if frame.get("method").is_some() {
                continue;
            }
            if frame.get("id")?.as_u64()? != id {
                return None;
            }
            break serde_json::from_value(frame.get_mut("result")?.take()).ok()?;
        };
        models.extend(page.data);
        let Some(cursor) = page.next_cursor.filter(|s| !s.is_empty()) else {
            return Some(models);
        };
        params = json!({"cursor":cursor});
    }
    None
}

fn custom_endpoint(runtime: &Runtime) -> bool {
    // Extract only whether Claude uses a proxy. Its origin can contain
    // private hostnames and is intentionally not stored or sent to clients.
    let configured = runtime
        .env
        .get("CLAUDE_CONFIG_DIR")
        .map(std::ffi::OsString::from)
        .or_else(|| std::env::var_os("CLAUDE_CONFIG_DIR"))
        .map(std::path::PathBuf::from)
        .or_else(|| dirs::home_dir().map(|d| d.join(".claude")))
        .and_then(|d| std::fs::File::open(d.join("settings.json")).ok())
        .filter(|f| {
            f.metadata()
                .is_ok_and(|m| m.is_file() && m.len() < 2_000_000)
        })
        .and_then(|file| serde_json::from_reader::<_, Value>(file).ok())
        .and_then(|v| v["env"]["ANTHROPIC_BASE_URL"].as_str().map(str::to_owned))
        .or_else(|| runtime.env.get("ANTHROPIC_BASE_URL").cloned())
        .or_else(|| std::env::var("ANTHROPIC_BASE_URL").ok());
    configured
        .and_then(|value| value.trim().parse::<axum::http::Uri>().ok())
        .is_some_and(|url| {
            matches!(url.scheme_str(), Some("https" | "http"))
                && url
                    .host()
                    .is_some_and(|host| !host.eq_ignore_ascii_case("api.anthropic.com"))
        })
}

fn release(value: &str) -> Option<[u32; 3]> {
    let mut pieces = value.split('.');
    let result = [
        pieces.next()?.parse().ok()?,
        pieces.next()?.parse().ok()?,
        pieces.next()?.parse().ok()?,
    ];
    pieces.next().is_none().then_some(result)
}

async fn latest(claude: bool) -> Option<String> {
    // Query only fixed public registry URLs, without credentials, tokens or
    // project data. No installer runs during discovery or background checks.
    let url = if claude {
        "https://registry.npmjs.org/@anthropic-ai%2fclaude-code/latest"
    } else {
        "https://registry.npmjs.org/@openai%2fcodex/latest"
    };
    let response = tokio::time::timeout(
        Duration::from_secs(6),
        Command::new("curl")
            .args([
                "-q",
                "--silent",
                "--fail",
                "--max-time",
                "5",
                "--max-filesize",
                "262144",
                url,
            ])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .env_remove("G3_TOKEN")
            .env_remove("G3_READ_TOKEN")
            .kill_on_drop(true)
            .output(),
    )
    .await
    .ok()?
    .ok()?;
    if !response.status.success() {
        return None;
    }
    let data: Value = serde_json::from_slice(&response.stdout).ok()?;
    let version = data["version"].as_str()?;
    release(version)?;
    Some(version.to_owned())
}

pub(crate) async fn check_provider(p: &mut Provider, releases: bool, runtime: Runtime) {
    if p.driver_name() == "Pi" {
        let mut exit = None;
        let (catalog, version) = tokio::join!(
            pi::probe_models(&runtime, &mut exit),
            installed_version(&runtime),
        );
        if let Some(probe) = catalog {
            pi::apply_models(p, probe);
            p.ready = !p.models.is_empty();
            p.health.auth_unknown = false;
            p.health.probe_exit = None;
        } else {
            pi::clear_models(p);
            p.ready = false;
            p.health.probe_exit = exit;
            p.health.auth_unknown = exit.is_none();
        }
        if version.is_some() {
            p.version = version;
        }
        p.health.checked_at = now();
        p.health.checking = false;
        return;
    }
    let claude = p.driver_name() == "Claude";
    p.health.overrides_codex_home = runtime.env.contains_key("CODEX_HOME");
    p.health.overrides_claude_home = runtime.env.contains_key("CLAUDE_CONFIG_DIR");
    let mut exit = None;
    let mut models = None;
    let releases = releases && !p.custom && runtime.executable == p.executable;
    let (account, version, latest) = tokio::join!(
        auth(p, &runtime, claude, &mut exit, &mut models),
        installed_version(&runtime),
        async { if releases { latest(claude).await } else { None } },
    );
    if let Some(catalog) = models {
        apply_codex_models(p, catalog);
    }
    p.health.auth_unknown = account.is_none();
    p.health.probe_exit = exit;
    let home = runtime
        .env
        .get("CODEX_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("CODEX_HOME").map(std::path::PathBuf::from));
    p.health.missing_codex_home = match home {
        Some(path) if exit.is_some() && path.is_absolute() => {
            matches!(tokio::fs::try_exists(path).await, Ok(false))
        }
        _ => false,
    };
    if claude {
        p.health.custom_endpoint = tokio::task::spawn_blocking(move || custom_endpoint(&runtime))
            .await
            .unwrap_or(false);
    }
    if let Some(account) = account {
        p.ready = !matches!(account, AccountStatus::SignedOut);
        p.health.ready_without_account = matches!(account, AccountStatus::NotRequired);
    } else if exit.is_some() {
        p.ready = false;
        p.health.ready_without_account = false;
    }
    p.health.latest = latest.filter(|l| {
        version
            .as_deref()
            .and_then(release)
            .is_some_and(|v| Some(v) < release(l))
    });
    if version.is_some() {
        p.version = version;
    }
    p.health.checked_at = now();
    p.health.checking = false;
}
