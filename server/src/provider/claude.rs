use super::*;
use std::time::Duration;
use tokio::time::Instant;

mod background;
pub(super) use background::Tasks;

// Keep the original configured command available if this installation no
// longer has the selected message. Both processes use the same private MCP
// configuration and the same environment removals.
pub(super) fn fork_command(base: &Command, point: crate::handoff::Point) -> Command {
    let base = base.as_std();
    let mut cmd = Command::new(base.get_program());
    cmd.args(base.get_args())
        .arg("--resume")
        .arg(point.session.to_string())
        .arg("--fork-session")
        .arg("--resume-session-at")
        .arg(point.through.to_string())
        .kill_on_drop(true);
    copy_environment(base, &mut cmd);
    cmd
}

pub(super) enum Outcome {
    Finished,
    MissingFork,
}

pub(super) fn configure(
    command: &mut Command,
    thread: &Thread,
    sel: &Selection,
    compact: Option<u32>,
) {
    command.args([
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--include-partial-messages",
        "--permission-prompt-tool",
        "stdio",
    ]);
    if let Some(id) = thread.sessions.get(&sel.provider) {
        command.args(["--resume", id]);
    }
    if !sel.model.is_empty() {
        command.args(["--model", &sel.model]);
    }
    if !sel.effort.is_empty() {
        command.args(["--effort", &sel.effort]);
    }
    let mut settings = json!({});
    if let Some(window) = compact {
        settings["autoCompactWindow"] = json!(window);
    }
    if sel.supports_fast("Claude") {
        settings["fastMode"] = json!(sel.fast);
    }
    if let Some(value) = sel.model_options.get("thinking")
        && let Ok(enabled) = value.parse::<bool>()
    {
        settings["alwaysThinkingEnabled"] = json!(enabled);
    }
    if sel.supports_ultracode("Claude") {
        settings["ultracode"] = json!(sel.ultracode);
    }
    if settings != json!({}) {
        command.args(["--settings", &settings.to_string()]);
    }
    let mode = if sel.plan {
        "plan"
    } else {
        match sel.permission {
            Permission::Supervised => "default",
            Permission::AcceptEdits => "acceptEdits",
            Permission::Auto => "auto",
            Permission::FullAccess => "bypassPermissions",
        }
    };
    command.args(["--permission-mode", mode]);
}

// Claude reports native command state in synthetic root messages. Never
// interpret ordinary agent text, subagent output or tool results as state.
fn active_goal(objective: &str, checks: u64) -> Option<Box<ThreadGoal>> {
    let objective = objective.trim();
    (!objective.is_empty()).then(|| {
        Box::new(ThreadGoal {
            objective: objective.to_owned(),
            status: GoalStatus::Active,
            tokens_used: 0,
            token_budget: None,
            time_used_seconds: 0,
            checks: Some(checks),
        })
    })
}

fn goal_report(text: &str) -> Option<Box<ThreadGoal>> {
    let report = text.strip_prefix("Goal active: ")?;
    let (objective, suffix) = report.rsplit_once(" (")?;
    let (summary, _) = suffix.split_once(')')?;
    let checks = match summary {
        "not yet evaluated" => 0,
        _ => summary
            .strip_suffix(" turns")
            .or_else(|| summary.strip_suffix(" turn"))?
            .parse()
            .ok()?,
    };
    active_goal(objective, checks)
}

async fn track_check(session: &mut Session, v: &Value) -> Result<()> {
    if v.get("parent_tool_use_id") != Some(&Value::Null) || v["isSynthetic"] != true {
        return Ok(());
    }
    let Some(mut goal) = session.thread.goal.clone() else {
        return Ok(());
    };
    let content = &v["message"]["content"];
    let text = content.as_str().map(str::to_owned).unwrap_or_else(|| {
        content
            .as_array()
            .into_iter()
            .flatten()
            .filter(|block| block["type"] == "text")
            .filter_map(|block| block["text"].as_str())
            .collect()
    });
    if text.starts_with(&format!("Stop hook feedback:\n[{}]: ", goal.objective)) {
        goal.checks = Some(goal.checks.unwrap_or(0).saturating_add(1));
        goal.status = GoalStatus::Active;
        session.set_goal(Some(goal)).await?;
    }
    Ok(())
}

async fn resume_dialog(session: &mut Session, payload: &Value, ask: bool) -> Result<Value> {
    let tokens = n(&payload["estimatedTokens"]);
    if !ask || tokens < 200_000 {
        return Ok(json!({"behavior":"completed","result":"continue"}));
    }
    let age = n(&payload["sessionAgeMinutes"]);
    let elapsed = if age < 60 {
        format!("{age}m")
    } else {
        format!("{}h {}m", age / 60, age % 60)
    };
    let digits = tokens.to_string();
    let count = digits
        .as_bytes()
        .rchunks(3)
        .rev()
        .map(|s| std::str::from_utf8(s).unwrap())
        .collect::<Vec<_>>()
        .join(",");
    let response = session.ask(
        format!("This session is {elapsed} old and uses {count} tokens. Compact it before continuing?"),
        vec!["Compact and continue".into(),"Keep full history".into(),"Don't ask again".into()]
    ).await?;
    Ok(
        json!({"behavior":"completed", "result":match response.as_str() {
            "Compact and continue"=>"compact", "Don't ask again"=>"never", _=>"continue"
        }}),
    )
}

// Claude's stream is not JSON-RPC. A top-level error may describe a retry
// or an assistant message, long before the terminal result arrives.
async fn rate_limit(session: &Session, limit: &Value) -> Result<()> {
    if matches!(s(&limit["overageStatus"]), "allowed" | "allowed_warning")
        || limit["isUsingOverage"] == true
        || limit["overageInUse"] == true
        || limit["status"] == "allowed"
    {
        session.emit(Update::UsageLimit(None)).await?;
    } else if limit["status"] == "rejected" {
        let reset = limit["resetsAt"]
            .as_f64()
            .filter(|n| n.is_finite())
            .map(|n| {
                // Older proxies returned milliseconds in this seconds field.
                if n > 100_000_000_000. {
                    (n / 1000.).ceil() as i64
                } else {
                    n.ceil() as i64
                }
            });
        session.emit(Update::UsageLimit(reset)).await?;
    }
    Ok(())
}

fn error_text(v: &Value) -> Option<&str> {
    [
        v["result"].as_str(),
        v["errors"]
            .as_array()
            .and_then(|a| a.iter().find_map(Value::as_str)),
        v["error"]["message"].as_str(),
        v["error"].as_str(),
    ]
    .into_iter()
    .flatten()
    .find(|s| !s.trim().is_empty())
}

fn proposed_plan(input: &Value) -> Option<&str> {
    let input = if input["type"] == "record" {
        &input["value"]
    } else {
        input
    };
    input["plan"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

// Claude can stream the proposal as text and call ExitPlanMode with no
// arguments when it cannot write its plan file. Both blocks then have the
// same native message ID. Reuse the text row when turning it into a plan.
struct ReplyText {
    message: String,
    key: String,
    markdown: String,
}

// Each result carries the tokens for that reply, even when the same
// process wakes up to handle a background task. Cost is session-wide.
async fn usage(session: &Session, v: &Value, used_tokens: u64) -> Result<()> {
    if !v["usage"].is_object() && !v["total_cost_usd"].is_number() {
        return Ok(());
    }
    let u = &v["usage"];
    session
        .emit(Update::Usage {
            usage: Usage {
                input: n(&u["input_tokens"]),
                output: n(&u["output_tokens"]),
                reasoning: n(&u["output_tokens_details"]["thinking_tokens"])
                    .min(n(&u["output_tokens"])),
                cached: n(&u["cache_read_input_tokens"]),
                cache_write: n(&u["cache_creation_input_tokens"]),
                cache_write_hour: n(&u["cache_creation"]["ephemeral_1h_input_tokens"])
                    .min(n(&u["cache_creation_input_tokens"])),
            },
            cost_usd: v["total_cost_usd"].as_f64(),
            context_window: (used_tokens > 0).then_some(ContextWindow {
                used_tokens,
                max_tokens: None,
            }),
        })
        .await
}

pub(super) async fn run(
    session: &mut Session,
    runtime: &Runtime,
    background: &mut Tasks,
    queued: Arc<tokio::sync::Notify>,
    reused: bool,
    before: Option<&Arc<crate::checkpoints::Snapshot>>,
) -> Result<Outcome> {
    background.handoff = false;
    let reconfigure = Id::new_v4().to_string();
    if reused {
        // The old orchestration grant was revoked before this hand-off.
        // Send the next turn's configuration only over the private pipe.
        session
            .send(json!({
                "type":"control_request", "request_id":reconfigure,
                "request":{"subtype":"mcp_set_servers","servers":session.tools.claude_servers()}
            }))
            .await?;
    }
    let prompt = &session.prompt;
    let content = match ProviderCommand::for_driver("Claude", &prompt.text, &prompt.files) {
        Some(ProviderCommand::Compact) => "/compact".to_owned(),
        Some(ProviderCommand::Show) => "/goal".to_owned(),
        Some(_) => prompt.text.trim().to_owned(),
        None => session.text(),
    };
    session.send(json!({"type":"user","message":{"role":"user","content":content},"parent_tool_use_id":null,"session_id":""})).await?;
    let mut part = 0;
    let mut cursor = None;
    let mut emitted = false;
    let mut assistant_error = None;
    let mut plan = None;
    let mut reply: Option<ReplyText> = None;
    let mut exit_tool = None;
    let mut plan_deadline = None;
    let mut compacting = false;
    let mut used_tokens = 0;
    let mut cache_expires = None;
    let mut evaluated_goal = false;
    let interactive = !runtime.unattended;
    let mut replied = false;
    let mut result = None;
    let mut retry_deadline = None;
    let mut tools = activity::ToolCalls::default();
    let final_result = loop {
        let waiting_since = Instant::now();
        let v = tokio::select! {
            biased;
            _ = async { tokio::time::sleep_until(plan_deadline.unwrap()).await }, if plan_deadline.is_some() => {
                // The proposal is saved, even if Claude never acknowledges it.
                return Ok(Outcome::Finished);
            }
            _ = async { tokio::time::sleep_until(retry_deadline.unwrap()).await }, if retry_deadline.is_some() => {
                bail!("Claude stopped responding during an API retry. Try the turn again.");
            }
            frame = session.read_frame() => match frame {
                Ok(frame) => frame,
                Err(e) if e.downcast_ref::<std::io::Error>().is_some_and(|e| e.kind() == std::io::ErrorKind::UnexpectedEof) => {
                    if !background.is_empty() {
                        bail!("Claude exited with unfinished background work.");
                    }
                    if let Some(done) = result { break done; }
                    return Err(e);
                }
                Err(e) => return Err(e),
            },
            _ = queued.notified(), if result.is_some() && interactive => {
                if !session.claim_followup().await? {
                    continue;
                }
                background.handoff = true;
                break result.unwrap();
            }
            // A short task can finish before the foreground result. In
            // either order, drain buffered frames before treating silence as
            // completion. A stalled runtime isn't evidence of a quiet CLI.
            _ = tokio::time::sleep(Duration::from_secs(5)), if result.is_some() && background.can_settle(interactive) => {
                if waiting_since.elapsed() > Duration::from_secs(6) { continue; }
                break result.unwrap();
            }
        };
        // Activity from a nested agent also means the retry is making progress.
        if matches!(
            s(&v["type"]),
            "assistant" | "stream_event" | "control_request" | "result"
        ) || v["type"] == "system"
            && matches!(s(&v["subtype"]), "init" | "status" | "task_progress")
        {
            retry_deadline = None;
        }
        if v["parent_tool_use_id"].is_null()
            && (matches!(s(&v["type"]), "assistant" | "stream_event")
                || v["type"] == "system" && v["subtype"] == "status" && v["status"] == "requesting")
        {
            // A task notification can wake a new reply. An approval alone
            // may never produce a new result and must not discard the old one.
            if result.take().is_some() && interactive {
                session.emit(Update::Background(false)).await?;
            }
        }
        match s(&v["type"]) {
            "control_response" if v["response"]["request_id"] == reconfigure => {
                if v["response"]["subtype"] == "error"
                    || v["response"]["response"]["errors"]
                        .as_object()
                        .is_some_and(|e| !e.is_empty())
                {
                    session.notice("Could not refresh tools for this reply. Stop background work to reconnect the tools.").await?;
                }
            }
            "rate_limit_event" => rate_limit(session, &v["rate_limit_info"]).await?,
            "system" if v["subtype"] == "api_retry" => {
                let attempt = n(&v["attempt"]).max(1);
                let total = n(&v["max_retries"]).max(attempt);
                let delay = n(&v["retry_delay_ms"]);
                retry_deadline = Some(
                    Instant::now()
                        + Duration::from_secs(300)
                        + Duration::from_millis(delay.min(3_600_000)),
                );
                let mut text = format!("Provider retry · {attempt}/{total}");
                if delay > 0 {
                    text.push_str(&format!(" in {}s", delay.div_ceil(1000)));
                }
                session
                    .part("provider-retry", Role::Activity, &text, false)
                    .await?;
            }
            "system" if v["subtype"] == "init" => {
                if let Some(id) = v["session_id"].as_str() {
                    if session
                        .fork
                        .is_some_and(|point| point.session.to_string() == id)
                    {
                        bail!("Claude did not create an independent session.");
                    }
                    session.fork = None;
                    session.emit(Update::Session(id.into())).await?;
                }
            }
            "system" if v["subtype"] == "status" && v["status"] == "compacting" => {
                compacting = true;
                session
                    .part("compact", Role::Compaction, "Compacting context", false)
                    .await?;
            }
            "system"
                if v["subtype"] == "compact_boundary"
                    || (v["subtype"] == "status" && v["compact_result"] == "success") =>
            {
                let metadata = &v["compact_metadata"];
                let summary = match (
                    metadata["pre_tokens"].as_u64(),
                    metadata["post_tokens"].as_u64(),
                ) {
                    (Some(before), Some(after)) if before > 0 && after > 0 => {
                        format!("Context compacted {before} → {after} tokens")
                    }
                    _ => "Context compacted".into(),
                };
                if compacting || v["subtype"] == "compact_boundary" {
                    session
                        .part("compact", Role::Compaction, &summary, false)
                        .await?;
                }
                compacting = false;
                emitted = true;
            }
            "system" if v["subtype"] == "status" && v["compact_result"] == "failed" => {
                bail!(
                    "{}",
                    v["compact_error"]
                        .as_str()
                        .unwrap_or("Context compaction failed")
                );
            }
            "system"
                if v["subtype"] == "informational"
                    && s(&v["content"])
                        .starts_with("Goal cleared after an unrecoverable error (") =>
            {
                session.set_goal(None).await?;
            }
            "system"
                if matches!(
                    s(&v["subtype"]),
                    "task_started" | "task_notification" | "background_tasks_changed"
                ) =>
            {
                let had_agents = background.has_agents();
                background.update(session, &v).await?;
                if replied
                    && had_agents
                    && !background.has_agents()
                    && let Some(snapshot) = before.cloned()
                    && let Some(patch) = snapshot.finish().await
                {
                    // A separate long-lived shell may keep this session open.
                    // Show the agent's edits as soon as it finishes.
                    session.emit(Update::Checkpoint(patch)).await?;
                }
            }
            "control_request" => {
                let req = &v["request"];
                let response = if plan_deadline.is_some() && req["subtype"] == "can_use_tool" {
                    json!({"behavior":"deny","message":"The proposal has been saved. Wait for the user before using more tools."})
                } else if req["dialogKind"] == "resume_return"
                    || req["dialog_kind"] == "resume_return"
                {
                    resume_dialog(session, &req["payload"], runtime.ask_resume).await?
                } else if req["subtype"] == "can_use_tool" && req["tool_name"] == "ExitPlanMode" {
                    let inline = reply.as_ref().filter(|_| {
                        exit_tool
                            .as_deref()
                            .is_some_and(|id| req["tool_use_id"] == id)
                    });
                    if let Some(markdown) = proposed_plan(&req["input"])
                        .or(plan.as_deref())
                        .or_else(|| inline.map(|row| row.markdown.trim()))
                    {
                        let key = inline
                            .filter(|row| row.markdown.trim() == markdown)
                            .map_or("proposed-plan", |row| &row.key);
                        session.part(key, Role::Plan, markdown, false).await?;
                        emitted = true;
                        // An interrupt would record a user rejection in Claude's
                        // history and omit the result carrying the final usage.
                        session.allow_suggestion = false;
                        plan_deadline = Some(Instant::now() + Duration::from_secs(30));
                        json!({"behavior":"deny","message":"G3 saved the proposed plan. Stop here and wait for feedback or an implementation request in a later turn."})
                    } else {
                        json!({"behavior":"deny","message":"No plan was supplied. Return the plan as Markdown and wait for the user."})
                    }
                } else if req["subtype"] == "can_use_tool" && req["tool_name"] == "AskUserQuestion"
                {
                    let mut input = req["input"].clone();
                    let mut answers = json!({});
                    let mut remaining = 100;
                    for question in input["questions"]
                        .as_array()
                        .context("Missing Claude questions")?
                    {
                        let text = question["question"]
                            .as_str()
                            .context("Invalid Claude question")?;
                        answers[text] = json!(session.ask_options(question, &mut remaining).await?);
                    }
                    input["answers"] = answers;
                    json!({"behavior":"allow", "updatedInput": input})
                } else if req["subtype"] == "can_use_tool" {
                    let prompt = format!(
                        "{}\n{}",
                        s(&req["tool_name"]),
                        serde_json::to_string_pretty(&req["input"])?
                    );
                    let choice = session
                        .ask(prompt, vec!["Allow once".into(), "Decline".into()])
                        .await?;
                    if choice == "Allow once" {
                        json!({"behavior":"allow","updatedInput":req["input"]})
                    } else {
                        tools
                            .finish(
                                session,
                                s(&req["tool_use_id"]),
                                ActivityStatus::Declined,
                                &Value::Null,
                            )
                            .await?;
                        json!({"behavior":"deny","message":"Declined by user"})
                    }
                } else {
                    json!({})
                };
                session.send(json!({"type":"control_response","response":{"subtype":"success","request_id":v["request_id"],"response":response}})).await?;
            }
            "stream_event" if v["parent_tool_use_id"].is_null() => {
                let e = &v["event"];
                if e["type"] == "content_block_delta" && e["delta"]["type"] == "text_delta" {
                    session
                        .part(
                            &format!("text-{part}"),
                            Role::Assistant,
                            s(&e["delta"]["text"]),
                            true,
                        )
                        .await?;
                    emitted = true;
                }
            }
            "user" => {
                track_check(session, &v).await?;
                for block in v["message"]["content"].as_array().into_iter().flatten() {
                    if block["type"] == "tool_result" {
                        let status = if block["is_error"] == true {
                            ActivityStatus::Failed
                        } else {
                            ActivityStatus::Completed
                        };
                        tools
                            .finish(session, s(&block["tool_use_id"]), status, &block["content"])
                            .await?;
                    }
                }
            }
            "assistant" => {
                if !v["parent_tool_use_id"].is_null() {
                    continue;
                }
                cursor = v["uuid"].as_str().map(str::to_owned);
                if v["parent_tool_use_id"].is_null()
                    && let Some(usage) = v["message"]["usage"].as_object()
                {
                    // Per-message usage describes this context. The result's cumulative
                    // input counts include repeated tool calls and can be much larger.
                    let count = |key: &str| usage.get(key).and_then(Value::as_u64).unwrap_or(0);
                    used_tokens = count("input_tokens")
                        .saturating_add(count("cache_creation_input_tokens"))
                        .saturating_add(count("cache_read_input_tokens"))
                        .saturating_add(count("output_tokens"));
                    let cache = &v["message"]["usage"]["cache_creation"];
                    cache_expires = if n(&cache["ephemeral_5m_input_tokens"]) > 0 {
                        Some(now() + 300)
                    } else if n(&cache["ephemeral_1h_input_tokens"]) > 0 {
                        Some(now() + 3600)
                    } else {
                        None
                    };
                }
                assistant_error = error_text(&v).map(str::to_owned);
                let message = s(&v["message"]["id"]);
                if reply.as_ref().is_some_and(|row| row.message != message) {
                    reply = None;
                }
                exit_tool = None;
                plan = None;
                if v["error"] == "rate_limit" {
                    rate_limit(session, &v["api_error_params"]["rate_limit_info"]).await?;
                }
                let mut text = String::new();
                for block in v["message"]["content"].as_array().into_iter().flatten() {
                    match s(&block["type"]) {
                        "text" => text.push_str(s(&block["text"])),
                        "tool_use" if block["name"] == "ExitPlanMode" => {
                            plan = proposed_plan(&block["input"]).map(str::to_owned);
                            exit_tool = block["id"].as_str().map(str::to_owned);
                        }
                        "tool_use" => {
                            tools
                                .start(session, s(&block["id"]), s(&block["name"]), &block["input"])
                                .await?;
                        }
                        _ => {}
                    }
                }
                if v.get("parent_tool_use_id") == Some(&Value::Null) {
                    if v["message"]["model"] == "<synthetic>" {
                        let reply = text.trim();
                        if let Some(goal) = reply
                            .strip_prefix("Goal set: ")
                            .and_then(|objective| active_goal(objective, 0))
                        {
                            session.set_goal(Some(goal)).await?;
                            evaluated_goal = false;
                            emitted = true;
                            continue;
                        }
                        if reply.starts_with("Goal cleared: ") {
                            session.set_goal(None).await?;
                            emitted = true;
                            continue;
                        }
                        if reply.starts_with("No goal set") {
                            session.set_goal(None).await?;
                        } else if let Some(goal) = goal_report(reply) {
                            session.set_goal(Some(goal)).await?;
                        }
                    } else if session
                        .thread
                        .goal
                        .as_ref()
                        .is_some_and(|g| g.status == GoalStatus::Active)
                    {
                        evaluated_goal = true;
                    }
                }
                if !text.is_empty() {
                    let key = format!("text-{part}");
                    session.part(&key, Role::Assistant, &text, false).await?;
                    if !message.is_empty() && !text.trim().is_empty() && assistant_error.is_none() {
                        reply = Some(ReplyText {
                            message: message.to_owned(),
                            key,
                            markdown: text,
                        });
                    }
                    emitted = true;
                }
                part += 1;
            }
            "result" => {
                // A missing cursor is reported before init and before any
                // model call. A later failure must never replay a prompt.
                if session.fork.is_some()
                    && cursor.is_none()
                    && !emitted
                    && v["is_error"] == true
                    && v["num_turns"] == 0
                    && v["duration_api_ms"] == 0
                    && v["errors"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .any(|s| {
                            s.starts_with("No message found with message.uuid")
                                || s.starts_with("No conversation found")
                        })
                {
                    return Ok(Outcome::MissingFork);
                }
                let notification = v["origin"]["kind"] == "task-notification";
                // On resume a lost task can yield a zero-turn result before
                // Claude has even started processing the new user input.
                if !(notification && v["num_turns"] == 0 && s(&v["result"]).is_empty()) {
                    usage(session, &v, used_tokens).await?;
                }
                if notification && !replied {
                    emitted = false;
                    assistant_error = None;
                    continue;
                }
                plan_deadline = None;
                if v["is_error"] == true || !v["error"].is_null() || assistant_error.is_some() {
                    if assistant_error.as_deref() == Some("rate_limit")
                        || v["error"] == "rate_limit"
                    {
                        session.emit(Update::UsageBlocked).await?;
                    }
                    bail!(
                        "{}",
                        error_text(&v)
                            .or(assistant_error.as_deref())
                            .unwrap_or("Claude turn failed")
                    );
                }
                if !emitted && !s(&v["result"]).is_empty() {
                    session
                        .part(
                            &format!("result-{part}"),
                            Role::Assistant,
                            s(&v["result"]),
                            false,
                        )
                        .await?;
                    part += 1;
                }
                if let Some(message) = cursor.take() {
                    session
                        .record_point("Claude", s(&v["session_id"]), &message)
                        .await?;
                }
                if background.drain() {
                    if interactive {
                        if !replied {
                            session.notice("File review can include background work and your edits. Rewind is available for messages only.").await?;
                        }
                        // Claude can wake after a command or agent finishes,
                        // edit files and produce another result. Preserve the
                        // dispatch baseline until the final drain or handoff.
                        if let Some(snapshot) = before.cloned()
                            && let Some(patch) = snapshot.finish().await
                        {
                            session.emit(Update::Checkpoint(patch)).await?;
                        }
                    }
                    replied = true;
                    result = Some(v);
                    emitted = false;
                    if interactive {
                        session.emit(Update::Background(true)).await?;
                    }
                    continue;
                }
                break v;
            }
            "error" => bail!("{}", error_text(&v).unwrap_or("Claude request failed")),
            _ => {}
        }
    };
    let v = final_result;
    if evaluated_goal
        && matches!(v["terminal_reason"].as_str(), None | Some("completed"))
        && let Some(mut goal) = session.thread.goal.clone()
        && goal.status == GoalStatus::Active
    {
        goal.status = GoalStatus::Complete;
        session.set_goal(Some(goal)).await?;
    }
    if used_tokens >= 200_000
        && content.trim() != "/compact"
        && let Some(expiry) = cache_expires
    {
        session.emit(Update::PromptCacheExpiry(expiry)).await?;
    }
    Ok(Outcome::Finished)
}
