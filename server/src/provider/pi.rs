use super::*;
use base64::Engine as _;
use std::{
    collections::{HashMap, HashSet},
    io::Write as _,
    path::Path,
};
use tokio::io::AsyncReadExt;

const MAX_IMAGE_BYTES: u64 = 10 * 1024 * 1024;
const PROBE_STDOUT_LIMIT: u64 = 8 * 1024 * 1024;

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct PiModel {
    id: String,
    #[serde(default)]
    provider: String,
    name: Option<String>,
    #[serde(default)]
    reasoning: bool,
    #[serde(rename = "type")]
    kind: Option<String>,
    thinking_level_map: Option<serde_json::Map<String, Value>>,
}

pub(super) struct ProbeResult {
    pub models: Vec<PiModel>,
    pub default_model: Option<String>,
    pub default_thinking: Option<String>,
}

pub(super) struct Launch {
    pub forgot_session: bool,
    pub _permission_extension: Option<tempfile::NamedTempFile>,
}

fn has_flag(args: &[String], flags: &[&str]) -> bool {
    args.iter()
        .take_while(|arg| arg.as_str() != "--")
        .any(|arg| flags.contains(&arg.as_str()))
}

fn valid_thinking(level: &str) -> bool {
    matches!(
        level,
        "off" | "minimal" | "low" | "medium" | "high" | "xhigh" | "max"
    )
}

fn permission_extension(mode: &str) -> Result<tempfile::NamedTempFile> {
    let mut file = tempfile::Builder::new()
        .prefix("g3-pi-perm-")
        .suffix(".mjs")
        .tempfile()
        .context("Could not create Pi permission extension")?;
    write!(
        file,
        r#"export default function (pi) {{
  const mode = {mode:?};
  const readOnly = new Set(["read", "grep", "find", "ls"]);
  const editTools = new Set(["edit", "write"]);
  pi.on("tool_call", async (event, ctx) => {{
    const name = event.toolName;
    if (readOnly.has(name)) return;
    if (mode === "plan") {{
      return {{ block: true, reason: "Plan mode only allows read-only tools." }};
    }}
    if (mode === "accept_edits" && editTools.has(name)) return;
    const input = event.input && typeof event.input === "object"
      ? (name === "bash" && typeof event.input.command === "string"
          ? event.input.command
          : JSON.stringify(event.input, null, 2))
      : "";
    const title = input ? `${{name}}\n${{input}}` : name;
    const choice = await ctx.ui.select(title, ["Allow once", "Decline"]);
    if (choice !== "Allow once") {{
      return {{ block: true, reason: "Declined by user" }};
    }}
  }});
}}
"#
    )?;
    file.flush()?;
    Ok(file)
}

pub(super) fn configure(
    command: &mut Command,
    thread: &Thread,
    sel: &Selection,
    extra_args: &[String],
) -> Result<Launch> {
    let mut forgot_session = false;
    if !has_flag(
        extra_args,
        &[
            "--no-session",
            "--session",
            "--session-id",
            "--continue",
            "-c",
            "--resume",
            "-r",
            "--fork",
        ],
    ) && let Some(previous) = thread.sessions.get(&sel.provider)
    {
        if (!previous.contains('/') && !previous.contains('\\')) || Path::new(previous).is_file() {
            command.args(["--session", previous]);
        } else {
            forgot_session = true;
        }
    }
    if !sel.model.is_empty()
        && sel.model != "default"
        && !sel.model.starts_with('-')
        && !has_flag(extra_args, &["--model"])
    {
        command.args(["--model", &sel.model]);
    }
    let thinking = if !sel.effort.is_empty() && sel.effort != "default" {
        Some(sel.effort.as_str())
    } else {
        sel.model_options.get("thinking").map(String::as_str)
    };
    if let Some(level) = thinking
        && valid_thinking(level)
        && !has_flag(extra_args, &["--thinking"])
    {
        command.args(["--thinking", level]);
    }
    let mode = if sel.plan {
        if !has_flag(extra_args, &["-t", "--tools", "-nt", "--no-tools"]) {
            command.args(["--tools", "read,grep,find,ls"]);
        }
        Some("plan")
    } else {
        match sel.permission {
            Permission::FullAccess => None,
            Permission::AcceptEdits => Some("accept_edits"),
            Permission::Supervised | Permission::Auto => Some("supervised"),
        }
    };
    let extension = if let Some(mode) = mode {
        let ext = permission_extension(mode)?;
        command.arg("-e").arg(ext.path());
        Some(ext)
    } else {
        None
    };
    Ok(Launch {
        forgot_session,
        _permission_extension: extension,
    })
}

fn probe_child(runtime: &Runtime) -> Option<tokio::process::Child> {
    let mut command = Command::new(&runtime.executable);
    command.args(["--mode", "rpc", "--no-session"]);
    // Forward only safe read-only configuration flags during background discovery.
    let mut args = runtime.arguments.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--agent-dir" | "--models" => {
                let value = args.next()?;
                if value.is_empty() || value.starts_with('-') {
                    return None;
                }
                command.arg(arg).arg(value);
            }
            "--no-extensions" | "-ne" | "--no-mcp" | "--offline" => {
                command.arg(arg);
            }
            _ => {}
        }
    }
    command.envs(&runtime.env);
    if !runtime.env.contains_key("PI_OFFLINE") {
        command.env("PI_OFFLINE", "1");
    }
    command
        .env_remove("G3_TOKEN")
        .env_remove("G3_READ_TOKEN")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .ok()
}

fn model_slug(provider: &str, id: &str) -> Option<String> {
    let id = id.trim();
    let provider = provider.trim();
    if id.is_empty() || id == "unknown" || provider == "unknown" {
        return None;
    }
    if provider.is_empty() {
        Some(id.to_owned())
    } else {
        Some(format!("{provider}/{id}"))
    }
}

pub(super) async fn probe_models(runtime: &Runtime, exit: &mut Option<i32>) -> Option<ProbeResult> {
    tokio::time::timeout(std::time::Duration::from_secs(12), async {
        let mut child = probe_child(runtime)?;
        let mut input = child.stdin.take()?;
        let mut lines = BufReader::new(child.stdout.take()?.take(PROBE_STDOUT_LIMIT)).lines();
        if input
            .write_all(
                concat!(
                    r#"{"id":"1","type":"get_available_models"}"#,
                    "\n",
                    r#"{"id":"2","type":"get_state"}"#,
                    "\n"
                )
                .as_bytes(),
            )
            .await
            .is_err()
            || input.flush().await.is_err()
        {
            drop(input);
            *exit = child.wait().await.ok()?.code().filter(|c| *c != 0);
            return None;
        }
        let mut models: Option<Vec<PiModel>> = None;
        let mut default_model: Option<String> = None;
        let mut default_thinking: Option<String> = None;
        let mut got_state = false;
        while let Some(line) = lines.next_line().await.ok()? {
            let Ok(mut frame) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if frame["type"] != "response" {
                continue;
            }
            match frame["id"].as_str() {
                Some("1") => {
                    if frame["success"] == true {
                        models = serde_json::from_value(frame["data"]["models"].take()).ok();
                    } else {
                        return None;
                    }
                }
                Some("2") => {
                    got_state = true;
                    if frame["success"] == true {
                        let data = &frame["data"];
                        let m = &data["model"];
                        if let Some(id) = m["id"].as_str() {
                            default_model = model_slug(s(&m["provider"]), id);
                        }
                        default_thinking = data["thinkingLevel"]
                            .as_str()
                            .filter(|l| valid_thinking(l))
                            .map(str::to_owned);
                    }
                }
                _ => {}
            }
            if let Some(models) = models.as_mut()
                && got_state
            {
                return Some(ProbeResult {
                    models: std::mem::take(models),
                    default_model,
                    default_thinking,
                });
            }
        }
        drop(input);
        *exit = child.wait().await.ok()?.code().filter(|c| *c != 0);
        models.map(|models| ProbeResult {
            models,
            default_model,
            default_thinking,
        })
    })
    .await
    .ok()
    .flatten()
}

pub(super) fn clear_models(provider: &mut Provider) {
    provider.models.clear();
    provider.controls.clear();
    provider.model_labels.clear();
    provider.default_efforts.clear();
    provider.efforts.clear();
    provider.effort_descriptions.clear();
}

pub(super) fn apply_models(provider: &mut Provider, probe: ProbeResult) {
    let mut seen = HashSet::new();
    let mut entries = Vec::new();
    for model in probe.models {
        if model.kind.as_deref().is_some_and(|k| k != "chat") {
            continue;
        }
        let Some(slug) = model_slug(&model.provider, &model.id) else {
            continue;
        };
        if seen.insert(slug.clone()) {
            entries.push((slug, model));
        }
    }
    if let Some(default) = probe.default_model.as_deref()
        && let Some(pos) = entries.iter().position(|(slug, _)| slug == default)
    {
        let item = entries.remove(pos);
        entries.insert(0, item);
    }
    let mut name_counts: HashMap<String, usize> = HashMap::new();
    for (_, model) in &entries {
        if let Some(name) = model.name.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            *name_counts.entry(name.to_owned()).or_default() += 1;
        }
    }
    clear_models(provider);
    for (slug, model) in entries {
        if let Some(name) = model.name.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            let label = if name_counts.get(name).copied().unwrap_or(0) > 1
                && !model.provider.trim().is_empty()
            {
                format!("{name} ({})", model.provider.trim())
            } else {
                name.to_owned()
            };
            provider.model_labels.insert(slug.clone(), label);
        }
        if model.reasoning {
            let mut levels: Vec<String> = ["off", "minimal", "low", "medium", "high"]
                .into_iter()
                .filter(|level| {
                    !model
                        .thinking_level_map
                        .as_ref()
                        .is_some_and(|map| matches!(map.get(*level), Some(Value::Null)))
                })
                .map(str::to_owned)
                .collect();
            if let Some(map) = &model.thinking_level_map {
                for extra in ["xhigh", "max"] {
                    if map.get(extra).is_some_and(|v| !v.is_null()) {
                        levels.push(extra.to_owned());
                    }
                }
            }
            if !levels.is_empty() {
                let default_effort = probe
                    .default_thinking
                    .as_deref()
                    .filter(|level| {
                        probe.default_model.as_deref() == Some(slug.as_str())
                            && levels.iter().any(|l| l == level)
                    })
                    .or_else(|| levels.iter().find(|l| l.as_str() == "medium").map(String::as_str))
                    .unwrap_or(levels[0].as_str());
                provider
                    .default_efforts
                    .insert(slug.clone(), default_effort.to_owned());
                provider.efforts.insert(slug.clone(), levels);
            }
        }
        provider.models.push(slug);
    }
}

fn image_mime(path: &Path) -> Option<&'static str> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "webp" => Some("image/webp"),
        "gif" => Some("image/gif"),
        _ => None,
    }
}

async fn load_images(files: &[std::path::PathBuf]) -> Vec<Value> {
    let mut images = Vec::new();
    for path in files {
        let Some(mime) = image_mime(path) else {
            continue;
        };
        let Ok(meta) = tokio::fs::metadata(path).await else {
            continue;
        };
        if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_IMAGE_BYTES {
            continue;
        }
        if let Ok(bytes) = tokio::fs::read(path).await {
            let data = base64::engine::general_purpose::STANDARD.encode(bytes);
            images.push(json!({"type": "image", "data": data, "mimeType": mime}));
        }
    }
    images
}

fn extract_text(content: &Value) -> String {
    if let Some(text) = content.as_str() {
        return text.to_owned();
    }
    content
        .as_array()
        .into_iter()
        .flatten()
        .filter(|b| b["type"] == "text")
        .filter_map(|b| b["text"].as_str())
        .collect::<Vec<_>>()
        .join("")
}

async fn handle_extension_ui(session: &mut Session, v: &Value) -> Result<()> {
    let id = s(&v["id"]).to_owned();
    let method = s(&v["method"]);
    match method {
        "select" => {
            let title = s(&v["title"]).to_owned();
            let options: Vec<String> = v["options"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|o| o.as_str().map(str::to_owned))
                .collect();
            match session.ask(title, options).await {
                Ok(value) => {
                    session
                        .send(json!({"type": "extension_ui_response", "id": id, "value": value}))
                        .await?;
                }
                Err(e) => {
                    let _ = session
                        .send(json!({"type": "extension_ui_response", "id": id, "cancelled": true}))
                        .await;
                    return Err(e);
                }
            }
        }
        "confirm" => {
            let title = s(&v["title"]);
            let message = s(&v["message"]);
            let prompt = if message.is_empty() {
                title.to_owned()
            } else if title.is_empty() {
                message.to_owned()
            } else {
                format!("{title}\n{message}")
            };
            match session
                .ask(prompt, vec!["Confirm".into(), "Cancel".into()])
                .await
            {
                Ok(answer) => {
                    session
                        .send(json!({
                            "type": "extension_ui_response",
                            "id": id,
                            "confirmed": answer == "Confirm"
                        }))
                        .await?;
                }
                Err(e) => {
                    let _ = session
                        .send(json!({"type": "extension_ui_response", "id": id, "cancelled": true}))
                        .await;
                    return Err(e);
                }
            }
        }
        "input" | "editor" => {
            let title = s(&v["title"]);
            let extra = s(&v["placeholder"]).if_empty_or(s(&v["prefill"]));
            let prompt = if extra.is_empty() {
                title.to_owned()
            } else if title.is_empty() {
                extra.to_owned()
            } else {
                format!("{title}\n{extra}")
            };
            match session.ask(prompt, Vec::new()).await {
                Ok(value) => {
                    session
                        .send(json!({"type": "extension_ui_response", "id": id, "value": value}))
                        .await?;
                }
                Err(e) => {
                    let _ = session
                        .send(json!({"type": "extension_ui_response", "id": id, "cancelled": true}))
                        .await;
                    return Err(e);
                }
            }
        }
        _ => {}
    }
    Ok(())
}

trait StrExt {
    fn if_empty_or<'a>(&'a self, fallback: &'a str) -> &'a str;
}

impl StrExt for str {
    fn if_empty_or<'a>(&'a self, fallback: &'a str) -> &'a str {
        if self.is_empty() { fallback } else { self }
    }
}

fn format_tool_start(tool: &str, args: &Value) -> String {
    match tool {
        "bash" if args["command"].is_string() => format!("$ {}", s(&args["command"])),
        "read" | "edit" | "write" if args["path"].is_string() => {
            format!("{tool} · {}", s(&args["path"]))
        }
        _ if args.is_object() && !args.as_object().is_some_and(|m| m.is_empty()) => {
            format!("{tool}\n{args}")
        }
        _ => tool.to_owned(),
    }
}

fn truncate_output(text: &str) -> String {
    const LIMIT: usize = 4096;
    if text.len() <= LIMIT {
        return text.to_owned();
    }
    let mut cut = LIMIT;
    while !text.is_char_boundary(cut) {
        cut -= 1;
    }
    format!("{}…", &text[..cut])
}

pub(super) async fn run(session: &mut Session, forgot_session: bool) -> Result<()> {
    if forgot_session {
        if let Some(fallback) = session.fallback.take() {
            session.prompt.text = fallback;
        }
        session.emit(Update::ForgetSession).await?;
    }

    session
        .send(json!({"id": "init-state", "type": "get_state"}))
        .await?;
    let mut session_file: Option<String> = None;
    let mut context_window_max: Option<u64> = None;
    loop {
        let v = session.read_frame().await?;
        if v["type"] == "extension_ui_request" {
            handle_extension_ui(session, &v).await?;
            continue;
        }
        if v["type"] == "response" && v["id"] == "init-state" {
            if v["success"] == true {
                let data = &v["data"];
                session_file = data["sessionFile"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned);
                context_window_max = data["model"]["contextWindow"].as_u64().filter(|&n| n > 0);
            }
            break;
        }
    }

    if session.prompt.text.trim() == "/compact" && session.prompt.files.is_empty() {
        session
            .part("compact", Role::Compaction, "Compacting context", false)
            .await?;
        session
            .send(json!({"id": "compact-1", "type": "compact"}))
            .await?;
        loop {
            let v = session.read_frame().await?;
            if v["type"] == "extension_ui_request" {
                handle_extension_ui(session, &v).await?;
                continue;
            }
            if v["type"] == "response" && v["id"] == "compact-1" {
                if v["success"] != true {
                    bail!(
                        "{}",
                        v["error"]
                            .as_str()
                            .unwrap_or("Context compaction failed")
                    );
                }
                let data = &v["data"];
                let summary = match (
                    data["tokensBefore"].as_u64(),
                    data["estimatedTokensAfter"].as_u64(),
                ) {
                    (Some(before), Some(after)) if before > 0 && after > 0 => {
                        format!("Context compacted {before} → {after} tokens")
                    }
                    _ => "Context compacted".into(),
                };
                session
                    .part("compact", Role::Compaction, &summary, false)
                    .await?;
                return Ok(());
            }
        }
    }

    let text = session.text();
    let images = load_images(&session.prompt.files).await;
    let mut prompt_cmd = json!({"id": "prompt-1", "type": "prompt", "message": text});
    if !images.is_empty() {
        prompt_cmd["images"] = Value::Array(images);
    }
    session.send(prompt_cmd).await?;

    let mut part: u64 = 0;
    let mut streamed_text = false;
    let mut session_emitted = false;
    let mut expects_settled = true;
    let mut awaiting_legacy_settle = false;
    let mut last_error: Option<String> = None;
    let mut aborted = false;
    let mut bash_commands: HashMap<String, String> = HashMap::new();
    let mut pull_requests: HashMap<String, String> = HashMap::new();

    loop {
        let v = session.read_frame().await?;
        match s(&v["type"]) {
            "response" => match v["id"].as_str() {
                Some("prompt-1") => {
                    if v["success"] != true {
                        bail!(
                            "{}",
                            v["error"].as_str().unwrap_or("Pi rejected the prompt")
                        );
                    }
                    // Current Pi reports data.disposition and always emits agent_settled.
                    // Legacy Pi omits data.disposition and completes on agent_end.
                    expects_settled = v["data"]["disposition"].is_string();
                    if v["data"]["disposition"] == "handled" {
                        if !session_emitted
                            && let Some(ref file) = session_file
                            && Path::new(file).is_file()
                        {
                            session.emit(Update::Session(file.clone())).await?;
                        }
                        return Ok(());
                    }
                }
                Some("settle-check") => {
                    if v["success"] == true {
                        let data = &v["data"];
                        if data["isStreaming"] != true
                            && data["isCompacting"] != true
                            && n(&data["pendingMessageCount"]) == 0
                        {
                            if !session_emitted
                                && let Some(ref file) = session_file
                                && Path::new(file).is_file()
                            {
                                session.emit(Update::Session(file.clone())).await?;
                            }
                            if aborted {
                                bail!("Turn interrupted");
                            }
                            if let Some(err) = last_error {
                                bail!("{err}");
                            }
                            return Ok(());
                        }
                    }
                }
                _ => {
                    if v["command"] == "parse" && v["success"] == false {
                        bail!(
                            "{}",
                            v["error"].as_str().unwrap_or("Pi RPC protocol error")
                        );
                    }
                }
            },
            "agent_start" => {
                awaiting_legacy_settle = false;
                last_error = None;
                aborted = false;
            }
            "message_start" => {
                if v["message"]["role"] == "assistant" {
                    streamed_text = false;
                }
            }
            "message_update" => {
                let ae = &v["assistantMessageEvent"];
                match s(&ae["type"]) {
                    "text_delta" => {
                        let delta = s(&ae["delta"]);
                        if !delta.is_empty() {
                            session
                                .part(&format!("text-{part}"), Role::Assistant, delta, true)
                                .await?;
                            streamed_text = true;
                        }
                    }
                    "error" => {
                        let msg = ae["error"]["errorMessage"]
                            .as_str()
                            .or_else(|| ae["reason"].as_str())
                            .filter(|s| !s.is_empty());
                        if let Some(err) = msg {
                            last_error = Some(err.to_owned());
                        }
                    }
                    _ => {}
                }
            }
            "message_end" => {
                let msg = &v["message"];
                if msg["role"] == "assistant" {
                    if !streamed_text {
                        let text = extract_text(&msg["content"]);
                        if !text.is_empty() {
                            session
                                .part(&format!("text-{part}"), Role::Assistant, &text, false)
                                .await?;
                        }
                    }
                    part += 1;
                    if msg["usage"].is_object() {
                        let u = &msg["usage"];
                        let input = n(&u["input"]);
                        let output = n(&u["output"]);
                        let cached = n(&u["cacheRead"]);
                        let cache_write = n(&u["cacheWrite"]);
                        let total = n(&u["totalTokens"]).max(
                            input
                                .saturating_add(output)
                                .saturating_add(cached)
                                .saturating_add(cache_write),
                        );
                        let cost = u["cost"]["total"].as_f64().filter(|c| *c > 0.0);
                        if total > 0 || cost.is_some() {
                            session
                                .emit(Update::Usage {
                                    reasoning: None,
                                    usage: Usage {
                                        input,
                                        output,
                                        cached,
                                        cache_write,
                                    },
                                    cost_usd: cost,
                                    context_window: (total > 0).then_some(ContextWindow {
                                        used_tokens: total,
                                        max_tokens: context_window_max,
                                    }),
                                })
                                .await?;
                        }
                    }
                    match s(&msg["stopReason"]) {
                        "error" => {
                            last_error = Some(
                                msg["errorMessage"]
                                    .as_str()
                                    .filter(|s| !s.is_empty())
                                    .unwrap_or("Pi assistant error")
                                    .to_owned(),
                            );
                        }
                        "aborted" => aborted = true,
                        "stop" | "toolUse" | "length" => {
                            last_error = None;
                            aborted = false;
                        }
                        _ => {}
                    }
                    if !session_emitted
                        && let Some(ref file) = session_file
                    {
                        session.emit(Update::Session(file.clone())).await?;
                        session_emitted = true;
                    }
                }
            }
            "tool_execution_start" => {
                part += 1;
                let call_id = s(&v["toolCallId"]);
                let tool = s(&v["toolName"]);
                let args = &v["args"];
                if tool == "bash"
                    && let Some(cmd) = args["command"].as_str()
                    && !call_id.is_empty()
                {
                    bash_commands.insert(call_id.to_owned(), cmd.to_owned());
                    if pull_creations(cmd) > 0 {
                        pull_requests.insert(call_id.to_owned(), cmd.to_owned());
                    }
                }
                let key = if call_id.is_empty() {
                    format!("tool-{part}")
                } else {
                    call_id.to_owned()
                };
                session
                    .part(&key, Role::Activity, &format_tool_start(tool, args), false)
                    .await?;
            }
            "tool_execution_end" => {
                let call_id = s(&v["toolCallId"]);
                let tool = s(&v["toolName"]);
                let is_error = v["isError"] == true;
                let output = extract_text(&v["result"]["content"]);
                if !is_error
                    && let Some(cmd) = pull_requests.remove(call_id)
                {
                    session.created_pulls(&cmd, &output).await;
                }
                if tool == "bash"
                    && let Some(cmd) = bash_commands.remove(call_id)
                    && !call_id.is_empty()
                {
                    let prefix = if is_error { "Failed · " } else { "" };
                    let text = if output.trim().is_empty() {
                        format!("{prefix}$ {cmd}")
                    } else {
                        format!("{prefix}$ {cmd}\n{}", truncate_output(output.trim_end()))
                    };
                    session.part(call_id, Role::Activity, &text, false).await?;
                }
            }
            "compaction_start" => {
                session
                    .part("compact", Role::Compaction, "Compacting context", false)
                    .await?;
            }
            "compaction_end" => {
                let summary = if v["result"].is_object() {
                    match (
                        v["result"]["tokensBefore"].as_u64(),
                        v["result"]["estimatedTokensAfter"].as_u64(),
                    ) {
                        (Some(before), Some(after)) if before > 0 && after > 0 => {
                            format!("Context compacted {before} → {after} tokens")
                        }
                        _ => "Context compacted".into(),
                    }
                } else if let Some(err) = v["errorMessage"].as_str().filter(|s| !s.is_empty()) {
                    format!("Compaction failed: {err}")
                } else {
                    "Context compaction aborted".into()
                };
                session
                    .part("compact", Role::Compaction, &summary, false)
                    .await?;
                if !expects_settled && awaiting_legacy_settle && v["willRetry"] != true {
                    session
                        .send(json!({"id": "settle-check", "type": "get_state"}))
                        .await?;
                }
            }
            "auto_retry_start" => {
                let attempt = n(&v["attempt"]);
                let max = n(&v["maxAttempts"]);
                let label = if attempt > 0 && max > 0 {
                    format!("{attempt}/{max}")
                } else {
                    attempt.max(1).to_string()
                };
                session
                    .part(
                        "provider-retry",
                        Role::Activity,
                        &format!("Provider retry · {label}"),
                        false,
                    )
                    .await?;
            }
            "auto_retry_end" => {
                if v["success"] == false
                    && let Some(err) = v["finalError"].as_str().filter(|s| !s.is_empty())
                {
                    last_error = Some(err.to_owned());
                }
            }
            "extension_ui_request" => {
                handle_extension_ui(session, &v).await?;
            }
            "agent_end" => {
                if !expects_settled && v["willRetry"] != true {
                    awaiting_legacy_settle = true;
                    session
                        .send(json!({"id": "settle-check", "type": "get_state"}))
                        .await?;
                }
            }
            "agent_settled" => {
                if !session_emitted
                    && let Some(ref file) = session_file
                    && Path::new(file).is_file()
                {
                    session.emit(Update::Session(file.clone())).await?;
                }
                if v["aborted"] == true || aborted {
                    bail!("Turn interrupted");
                }
                if let Some(err) = last_error {
                    bail!("{err}");
                }
                return Ok(());
            }
            _ => {}
        }
    }
}
