use super::*;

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

pub(super) async fn run(session: &mut Session, ask_resume: bool) -> Result<()> {
    let prompt = &session.prompt;
    let content = match ProviderCommand::for_driver("Claude", &prompt.text, &prompt.files) {
        Some(ProviderCommand::Compact) => "/compact".to_owned(),
        Some(ProviderCommand::Show) => "/goal".to_owned(),
        Some(_) => prompt.text.trim().to_owned(),
        None => session.text(),
    };
    session.send(json!({"type":"user","message":{"role":"user","content":content},"parent_tool_use_id":null,"session_id":""})).await?;
    let mut part = 0;
    let mut emitted = false;
    let mut blocked = false;
    let mut compacting = false;
    let mut used_tokens = 0;
    let mut cache_expires = None;
    let mut evaluated_goal = false;
    let mut background = std::collections::HashSet::new();
    let mut pull_requests = std::collections::HashMap::<String, String>::new();
    loop {
        let v = session.next().await?;
        match s(&v["type"]) {
            "rate_limit_event" => {
                let limit = &v["rate_limit_info"];
                match s(&limit["status"]) {
                    "rejected" if limit["resetsAt"].is_i64() => {
                        session
                            .emit(Update::UsageLimit(limit["resetsAt"].as_i64()))
                            .await?;
                    }
                    "allowed" => session.emit(Update::UsageLimit(None)).await?,
                    _ => {}
                }
            }
            "system" if v["subtype"] == "init" => {
                if let Some(id) = v["session_id"].as_str() {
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
            "system" if v["subtype"] == "task_started" => {
                if let Some(id) = v["task_id"].as_str() {
                    background.insert(id.to_owned());
                }
            }
            "system" if v["subtype"] == "task_notification" => {
                if let Some(id) = v["task_id"].as_str() {
                    background.remove(id);
                }
            }
            "control_request" => {
                let req = &v["request"];
                let response = if req["dialogKind"] == "resume_return"
                    || req["dialog_kind"] == "resume_return"
                {
                    resume_dialog(session, &req["payload"], ask_resume).await?
                } else if req["subtype"] == "can_use_tool" && req["tool_name"] == "AskUserQuestion"
                {
                    let mut input = req["input"].clone();
                    let mut answers = json!({});
                    for question in input["questions"]
                        .as_array()
                        .context("Missing Claude questions")?
                    {
                        let text = question["question"]
                            .as_str()
                            .context("Invalid Claude question")?;
                        let mut prompt = text.to_string();
                        let mut options = Vec::new();
                        for option in question["options"].as_array().into_iter().flatten() {
                            if let Some(label) = option["label"].as_str() {
                                options.push(label.to_string());
                                if let Some(detail) = option["description"].as_str() {
                                    prompt.push_str(&format!("\n{label} — {detail}"));
                                }
                            }
                        }
                        if question["multiSelect"] == true {
                            prompt
                                .push_str("\nUse Reply for multiple answers separated by commas.");
                        }
                        answers[text] = json!(session.ask(prompt, options).await?);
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
                        json!({"behavior":"deny","message":"Declined by user"})
                    }
                } else {
                    json!({})
                };
                session.send(json!({"type":"control_response","response":{"subtype":"success","request_id":v["request_id"],"response":response}})).await?;
            }
            "stream_event" => {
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
                    if block["type"] == "tool_result"
                        && let Some(command) = pull_requests.remove(s(&block["tool_use_id"]))
                        && block["is_error"] != true
                    {
                        session.created_pulls(&command, s(&block["content"])).await;
                    }
                }
            }
            "assistant" => {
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
                blocked = v["error"] == "rate_limit";
                let mut text = String::new();
                for block in v["message"]["content"].as_array().into_iter().flatten() {
                    match s(&block["type"]) {
                        "text" => text.push_str(s(&block["text"])),
                        "tool_use" => {
                            if block["name"] == "Bash"
                                && pull_creations(s(&block["input"]["command"])) > 0
                                && let Some(id) = block["id"].as_str()
                            {
                                pull_requests.insert(
                                    id.to_owned(),
                                    s(&block["input"]["command"]).to_owned(),
                                );
                            }
                            session
                                .activity(&format!("{}\n{}", s(&block["name"]), block["input"]))
                                .await?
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
                    session
                        .part(&format!("text-{part}"), Role::Assistant, &text, false)
                        .await?;
                    emitted = true;
                }
                part += 1;
            }
            "result" => {
                if v["is_error"] == true {
                    if blocked || v["error"] == "rate_limit" {
                        session.emit(Update::UsageBlocked).await?;
                    }
                    bail!("{}", v["result"].as_str().unwrap_or("Claude turn failed"));
                }
                if evaluated_goal
                    && background.is_empty()
                    && matches!(v["terminal_reason"].as_str(), None | Some("completed"))
                    && let Some(mut goal) = session.thread.goal.clone()
                    && goal.status == GoalStatus::Active
                {
                    goal.status = GoalStatus::Complete;
                    session.set_goal(Some(goal)).await?;
                }
                if !emitted {
                    session
                        .part("result", Role::Assistant, s(&v["result"]), false)
                        .await?;
                }
                let u = &v["usage"];
                session
                    .emit(Update::Usage {
                        reasoning: u["output_tokens_details"]["thinking_tokens"].as_u64(),
                        usage: Usage {
                            input: n(&u["input_tokens"]),
                            output: n(&u["output_tokens"]),
                            cached: n(&u["cache_read_input_tokens"]),
                            cache_write: n(&u["cache_creation_input_tokens"]),
                        },
                        cost_usd: v["total_cost_usd"].as_f64(),
                        context_window: (used_tokens > 0).then_some(ContextWindow {
                            used_tokens,
                            max_tokens: None,
                        }),
                    })
                    .await?;
                if used_tokens >= 200_000
                    && content.trim() != "/compact"
                    && background.is_empty()
                    && let Some(expiry) = cache_expires
                {
                    session.emit(Update::PromptCacheExpiry(expiry)).await?;
                }
                return Ok(());
            }
            _ => {}
        }
    }
}
