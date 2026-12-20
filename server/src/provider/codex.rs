use super::*;
mod goals;
mod html;

// Only Codex owns session approvals. Do not cache them here or opt into a
// persistent execpolicy or network amendment offered alongside a decision.
const APPROVAL_DECISIONS: [(&str, &str); 4] = [
    ("Allow once", "accept"),
    ("Decline", "decline"),
    ("Cancel", "cancel"),
    ("Always allow this session", "acceptForSession"),
];

async fn approval(session: &mut Session, params: &Value, detail: String) -> Result<Value> {
    // Older command requests and file-change requests omit this optional list.
    let allowed = |decision: &str| match &params["availableDecisions"] {
        Value::Null => true,
        // T3 also lets the user refuse an individual command when Codex
        // lists only Accept and Cancel. Cancel would abandon the entire turn.
        Value::Array(choices) => {
            decision == "decline" || choices.iter().any(|v| v.as_str() == Some(decision))
        }
        _ => false,
    };
    let choices: Vec<_> = APPROVAL_DECISIONS
        .iter()
        .filter(|(_, decision)| allowed(decision))
        .map(|(label, _)| (*label).to_owned())
        .collect();
    if choices.is_empty() {
        bail!("Codex offered no supported approval decisions");
    }
    let answer = session.ask(detail, choices).await?;
    let (_, decision) = APPROVAL_DECISIONS
        .iter()
        .find(|(label, decision)| answer == *label && allowed(decision))
        .context("Unsupported approval response")?;
    Ok(json!({"decision":decision}))
}

// A tool invocation can require a separate MCP confirmation even when the
// provider has already decided to call it. Never grant a persistent choice.
fn one_time_content(p: &Value) -> Option<Value> {
    if p["mode"] != "form" {
        return None;
    }
    let schema = p["requestedSchema"].as_object()?;
    let mut content = json!({});
    if let Some(fields) = schema.get("properties") {
        for (key, field) in fields.as_object()? {
            let options = field["oneOf"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|option| &option["const"])
                .chain(field["enum"].as_array().into_iter().flatten());
            if let Some(choice) = options.filter_map(Value::as_str).find(|value| {
                matches!(
                    value
                        .to_ascii_lowercase()
                        .replace(['_', '-', ' '], "")
                        .as_str(),
                    "once"
                        | "accept"
                        | "allow"
                        | "approve"
                        | "allowonce"
                        | "acceptonce"
                        | "approveonce"
                        | "allowthistime"
                        | "allowonceonly"
                )
            }) {
                content[key] = json!(choice);
            } else if field["type"] == "boolean"
                && ["persist", "remember", "always", "session"]
                    .iter()
                    .any(|word| key.to_ascii_lowercase().contains(word))
            {
                content[key] = json!(false);
            }
        }
    }
    if let Some(required) = schema.get("required").filter(|v| !v.is_null()) {
        for key in required.as_array()? {
            content.get(key.as_str()?)?;
        }
    }
    Some(content)
}

async fn mcp_approval(session: &mut Session, p: &Value) -> Result<Value> {
    let Some(content) = one_time_content(p) else {
        // An unsupported form is not a refusal by the user.
        return Ok(json!({"action":"cancel"}));
    };
    let selection = &session.prompt.selection;
    if selection.permission != Permission::FullAccess || selection.plan {
        let detail = format!("{}\n{}", s(&p["serverName"]), s(&p["message"]));
        let answer = session
            .ask(
                detail,
                vec!["Allow once".into(), "Decline".into(), "Cancel".into()],
            )
            .await?;
        match answer.as_str() {
            "Allow once" => (),
            "Decline" => return Ok(json!({"action":"decline"})),
            _ => return Ok(json!({"action":"cancel"})),
        }
    }
    Ok(json!({"action":"accept","content":content}))
}

async fn respond(session: &mut Session, id: &Value, method: &str, p: &Value) -> Result<bool> {
    let result = match method {
        "item/tool/call" => html::call(session, p).await,
        "item/commandExecution/requestApproval" | "item/fileChange/requestApproval" => {
            let action = p["command"]
                .as_str()
                .or(p["grantRoot"].as_str())
                .unwrap_or("Apply file changes");
            let mut detail = format!("{}\n{}", s(&p["reason"]), action);
            if let Some(cwd) = p["cwd"].as_str() {
                detail.push_str(&format!("\n{cwd}"));
            }
            approval(session, p, detail).await?
        }
        "item/tool/requestUserInput" => {
            let mut answers = json!({});
            for q in p["questions"].as_array().context("No questions")? {
                let options = q["options"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|o| o["label"].as_str().map(String::from))
                    .collect();
                let answer = session.ask(s(&q["question"]).into(), options).await?;
                answers[s(&q["id"])] = json!({"answers":[answer]});
            }
            json!({"answers":answers})
        }
        "item/permissions/requestApproval" => json!({"permissions":{},"scope":"turn"}),
        "mcpServer/elicitation/request"
            if session
                .tools
                .orchestration_name()
                .is_some_and(|name| p["serverName"] == name) =>
        {
            mcp_approval(session, p).await?
        }
        "mcpServer/elicitation/request" => json!({"action":"decline","content":null}),
        _ => {
            session
                .send(json!({"id":id,"error":{"code":-32601,"message":"Unsupported request"}}))
                .await?;
            return Ok(false);
        }
    };
    let accepted = matches!(
        result["decision"].as_str(),
        Some("accept" | "acceptForSession")
    );
    session.send(json!({"id":id,"result":result})).await?;
    Ok(accepted)
}

pub(super) async fn run(
    session: &mut Session,
    mut steering: mpsc::Receiver<String>,
    controls: Option<&ModelControls>,
) -> Result<()> {
    session.call(1,"initialize",json!({"clientInfo":{"name":"g3code","title":"G3 Code","version":env!("CARGO_PKG_VERSION")},"capabilities":{"experimentalApi":true}})).await?;
    let sel = session.prompt.selection.clone();
    let (approval, reviewer, sandbox) = match if sel.plan {
        Permission::Supervised
    } else {
        sel.permission.clone()
    } {
        Permission::Supervised => (json!("untrusted"), "user", "readOnly"),
        Permission::AcceptEdits => (json!("on-request"), "user", "workspaceWrite"),
        Permission::Auto => (json!("on-request"), "auto_review", "workspaceWrite"),
        Permission::FullAccess => (
            json!({"granular":{"mcp_elicitations":true,"request_permissions":false,"rules":false,"sandbox_approval":false,"skill_approval":false}}),
            "user",
            "dangerFullAccess",
        ),
    };
    let mut active_turn = None;
    let mut pending_tasks: Option<(String, Vec<AgentTask>)> = None;
    let mut command_requests = std::collections::HashMap::new();
    let mut thread_id = String::new();
    let mut previous_total = Value::Null;
    let mut error = None;
    let mut quota_error = false;
    let mut retry = 0_u32;
    let mut activate = false;
    let mut activating = false;
    let mut compact_start = None;
    let mut continuation = None;
    loop {
        if continuation.is_some()
            && !activating
            && session.goal_status() != Some(GoalStatus::Active)
        {
            return Ok(());
        }
        let value = tokio::select! {
            _ = async { tokio::time::sleep_until(compact_start.unwrap()).await }, if compact_start.is_some() => {
                bail!("Codex did not start context compaction");
            }
            // Codex starts subsequent goal turns itself. Give it the same
            // five-second grace period as the upstream adapter.
            _ = async { tokio::time::sleep_until(continuation.unwrap()).await }, if continuation.is_some() => {
                if activating {
                    bail!("Codex did not confirm goal activation");
                }
                return Ok(());
            }
            frame = session.read_frame() => frame?,
            Some(text) = steering.recv(), if active_turn.is_some() => {
                match ProviderCommand::parse(&text, &[]) {
                    Some(ProviderCommand::Clear) => session.call(4,"thread/goal/clear",
                        json!({"threadId":thread_id, "origin":"user"})).await?,
                    Some(ProviderCommand::Pause) => session.call(4,"thread/goal/set",
                        json!({"threadId":thread_id, "status":"paused", "origin":"user"})).await?,
                    _ => session.call(4, "turn/steer", json!({
                        "threadId": thread_id,
                        "expectedTurnId": active_turn,
                        "input": [{"type":"text","text":text,"text_elements":[]}]
                    })).await?,
                }
                continue;
            }
        };
        if value["id"] == 4 && value["method"].is_null() {
            if value["result"].get("goal").is_some() || value["result"].get("cleared").is_some() {
                session.record_goal(&value["result"]["goal"]).await?;
            }
            session
                .emit(Update::Steered(Session::check_frame(value).map(|_| ())))
                .await?;
            continue;
        }
        let value = Session::check_frame(value)?;
        let method = s(&value["method"]);
        let p = &value["params"];
        let result = &value["result"];
        if !method.is_empty() && !value["id"].is_null() {
            let accepted = respond(session, &value["id"], method, p).await?;
            if method == "item/commandExecution/requestApproval"
                && let (Some(key), Some(command)) = (p["itemId"].as_str(), p["command"].as_str())
            {
                let mut caption = command.to_owned();
                if let Some(cwd) = p["cwd"].as_str().filter(|s| !s.is_empty()) {
                    caption.push_str(" cwd ");
                    caption.push_str(cwd);
                }
                // Keep the approved command and working directory visible while
                // the command runs, including commands that take minutes to finish.
                let caption = caption.into_boxed_str();
                if accepted {
                    session
                        .emit(Update::Part(
                            key.to_owned(),
                            Role::Activity,
                            format!("Pending · $ {command}"),
                            false,
                            Some(caption.clone()),
                        ))
                        .await?;
                }
                command_requests.insert(key.to_owned(), caption);
            }
            continue;
        }
        match value["id"].as_u64() {
            Some(1) => {
                session.send(json!({"method":"initialized"})).await?;
                match session.command() {
                    Some(ProviderCommand::Feedback(_)) => return session.feedback().await,
                    Some(
                        ProviderCommand::Clear
                        | ProviderCommand::Pause
                        | ProviderCommand::Show
                        | ProviderCommand::Resume,
                    ) if session.previous().is_none() => {
                        return session
                            .part("goal", Role::Assistant, "No goal is set.", false)
                            .await;
                    }
                    _ => {}
                }
                let mut params = json!({"cwd":session.thread.cwd,"approvalPolicy":approval,"approvalsReviewer":reviewer,"sandbox":if sandbox=="dangerFullAccess" {"danger-full-access"}else{"read-only"}});
                session.tools.codex(&mut params);
                if !sel.model.is_empty() {
                    params["model"] = json!(sel.model);
                }
                let method = if let Some(id) = session.previous() {
                    params["threadId"] = json!(id);
                    "thread/resume"
                } else {
                    params["dynamicTools"] = html::tools();
                    "thread/start"
                };
                session.call(2, method, params).await?;
            }
            Some(2) => {
                let id = result["thread"]["id"]
                    .as_str()
                    .context("Missing Codex thread ID")?;
                session.codex_open = true;
                thread_id = id.to_owned();
                // Stop can race the session event. Don't send the prompt until
                // the server has recorded that this session exists.
                let (ready, recorded) = tokio::sync::oneshot::channel();
                session.emit(Update::CodexSession(id.into(), ready)).await?;
                recorded.await.context("Codex session was not recorded")?;
                if session.command() == Some(ProviderCommand::Compact) {
                    // The compact RPC returns an empty object. The turn ID
                    // arrives in turn/started and can precede the RPC reply.
                    compact_start =
                        Some(tokio::time::Instant::now() + std::time::Duration::from_secs(60));
                    session
                        .call(6, "thread/compact/start", json!({"threadId":id}))
                        .await?;
                    continue;
                }
                let content = match session.prepare_goal(id).await? {
                    goals::Start::Finished => return Ok(()),
                    goals::Start::Normal => Some(session.text()),
                    goals::Start::Goal(objective) => {
                        activate = true;
                        objective.map(|objective|format!("This thread's goal is already set. Do not call create_goal. Start working on it now: {objective}"))
                    }
                };
                let mut input = content
                    .into_iter()
                    .map(|text| {
                        json!({
                            "type":"text","text":text,"text_elements":[]
                        })
                    })
                    .collect::<Vec<_>>();
                for path in &session.prompt.files {
                    if matches!(
                        path.extension()
                            .and_then(|e| e.to_str())
                            .map(str::to_ascii_lowercase)
                            .as_deref(),
                        Some("png" | "jpg" | "jpeg" | "webp" | "gif")
                    ) && path.is_file()
                    {
                        input.push(json!({"type":"localImage","path":path}));
                    }
                }
                let mut params = json!({"threadId":id,"input":input,"approvalPolicy":approval,"approvalsReviewer":reviewer,"sandboxPolicy":{"type":sandbox}});
                if let Some(instructions) =
                    orchestration::instructions(&session.tools, &session.thread)
                {
                    params["additionalContext"]["g3_subagents"] =
                        json!({"kind":"application","value":instructions});
                }
                if !sel.model.is_empty() {
                    params["model"] = json!(sel.model);
                }
                if !sel.effort.is_empty() {
                    params["effort"] = json!(sel.effort);
                }
                let model = if sel.model.is_empty() {
                    result["model"].as_str().context("Missing Codex model")?
                } else {
                    &sel.model
                };
                let mut settings = json!({"model": model});
                if !sel.effort.is_empty() {
                    settings["reasoning_effort"] = json!(sel.effort);
                }
                params["collaborationMode"] = json!({
                    "mode": if sel.plan { "plan" } else { "default" },
                    "settings": settings
                });
                if controls.is_some_and(|c| c.standard_access) {
                    params["cyberAccessProgram"] = json!("standard");
                }
                if sel.ultrafast && controls.is_none_or(|c| c.ultrafast) {
                    params["serviceTier"] = json!("ultrafast");
                } else if sel.fast && controls.is_none_or(|c| c.fast) {
                    params["serviceTier"] = json!(if controls.is_some_and(|c| c.priority) {
                        "priority"
                    } else {
                        "fast"
                    });
                } else if controls.is_some_and(|c| c.fast_default) {
                    params["serviceTier"] = json!("default");
                }
                session.call(3, "turn/start", params).await?;
            }
            Some(3) => {
                let id = result["turn"]["id"]
                    .as_str()
                    .context("Missing Codex turn ID")?;
                active_turn = Some(id.to_owned());
                if activate {
                    activating = true;
                    session
                        .call(
                            5,
                            "thread/goal/set",
                            json!({
                                "threadId":thread_id,"status":"active","origin":"user"
                            }),
                        )
                        .await?;
                }
                // Notifications may reach us before the turn/start response.
                if let Some((turn, tasks)) = pending_tasks.take()
                    && turn == id
                {
                    session.emit(Update::AgentTasks(tasks)).await?;
                }
            }
            Some(5) => {
                activating = false;
                if activate {
                    session.record_goal(&result["goal"]).await?;
                    activate = false;
                }
            }
            _ => {}
        }
        match method {
            "thread/goal/updated" | "thread/goal/cleared" if p["threadId"] == thread_id => {
                session.record_goal(&p["goal"]).await?;
                // A quick first turn can finish before either startup reply.
                // Never reactivate a goal the agent just completed or cleared.
                if !matches!(
                    session.goal_status(),
                    Some(GoalStatus::Paused | GoalStatus::Active)
                ) {
                    activate = false;
                }
            }
            "turn/started"
                if (continuation.is_some() || compact_start.is_some())
                    && p["threadId"] == thread_id =>
            {
                active_turn = Some(
                    p["turn"]["id"]
                        .as_str()
                        .context("Missing Codex turn ID")?
                        .to_owned(),
                );
                if continuation.is_some() {
                    session.emit(Update::GoalContinuation).await?;
                }
                compact_start = None;
                continuation = None;
                error = None;
                quota_error = false;
                retry = 0;
            }
            "account/rateLimits/updated" => {
                let limits = &p["rateLimits"];
                // Keep model-specific add-ons separate from the main Codex quota.
                if limits["limitId"].as_str().is_none_or(|s| s == "codex") {
                    let windows = [&limits["primary"], &limits["secondary"]];
                    if windows.iter().any(|v| v["usedPercent"].is_number()) {
                        let reset = windows
                            .into_iter()
                            .filter(|v| v["usedPercent"].as_f64().is_some_and(|n| n >= 100.))
                            .filter_map(|v| v["resetsAt"].as_i64())
                            .max();
                        session.emit(Update::UsageLimit(reset)).await?;
                    }
                }
            }
            "turn/plan/updated" => {
                // A todo list is a complete turn snapshot, separate from the
                // user-facing Markdown proposal streamed by item/plan/delta.
                let turn = s(&p["turnId"]);
                if turn.is_empty()
                    || thread_id.is_empty()
                    || p["threadId"].as_str() != Some(thread_id.as_str())
                    || active_turn.as_deref().is_some_and(|active| active != turn)
                {
                    continue;
                }
                if let Ok(mut tasks) = serde_json::from_value::<Vec<AgentTask>>(p["plan"].clone()) {
                    for (i, task) in tasks.iter_mut().enumerate() {
                        task.step = match task.step.trim() {
                            "" => format!("Step {}", i + 1),
                            step => step.to_owned(),
                        };
                    }
                    if active_turn.is_some() {
                        session.emit(Update::AgentTasks(tasks)).await?;
                    } else {
                        pending_tasks = Some((turn.to_owned(), tasks));
                    }
                }
            }
            "item/agentMessage/delta" | "item/plan/delta" => {
                let role = if method == "item/plan/delta" {
                    Role::Plan
                } else {
                    Role::Assistant
                };
                session
                    .part(s(&p["itemId"]), role, s(&p["delta"]), true)
                    .await?;
            }
            "item/started" | "item/completed" => {
                let item = &p["item"];
                let key = s(&item["id"]);
                // Started items are visible before the approval is resolved. An
                // interrupted turn may never produce a corresponding completion.
                let status = match s(&item["status"]) {
                    "declined" => "Declined · ",
                    "failed" => "Failed · ",
                    "inProgress" => "Pending · ",
                    _ if method == "item/started" => "Pending · ",
                    _ => "",
                };
                match s(&item["type"]) {
                    "contextCompaction" => {
                        let message = if method == "item/started" {
                            "Compacting context"
                        } else {
                            "Context compacted"
                        };
                        session.part(key, Role::Compaction, message, false).await?;
                    }
                    "agentMessage" | "plan" if method == "item/completed" => {
                        let role = if item["type"] == "plan" {
                            Role::Plan
                        } else {
                            Role::Assistant
                        };
                        session.part(key, role, s(&item["text"]), false).await?;
                    }
                    "commandExecution" => {
                        if method == "item/completed"
                            && item["status"] == "completed"
                            && item["exitCode"] == 0
                        {
                            session
                                .created_pulls(s(&item["command"]), s(&item["aggregatedOutput"]))
                                .await;
                        }
                        let summary = if method == "item/completed" {
                            command_requests.remove(key)
                        } else {
                            None
                        };
                        let output = s(&item["aggregatedOutput"])
                            .chars()
                            .take(12000)
                            .collect::<String>();
                        session
                            .emit(Update::Part(
                                key.to_owned(),
                                Role::Activity,
                                format!("{status}$ {}\n{output}", s(&item["command"])),
                                false,
                                summary,
                            ))
                            .await?;
                    }
                    "fileChange" => {
                        let paths = item["changes"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .map(|c| s(&c["path"]))
                            .collect::<Vec<_>>();
                        session
                            .part(
                                key,
                                Role::Activity,
                                &format!("{status}Changes · {}", paths.join(", ")),
                                false,
                            )
                            .await?;
                    }
                    "mcpToolCall" => {
                        session
                            .part(
                                key,
                                Role::Activity,
                                &format!("{} · {}", s(&item["server"]), s(&item["tool"])),
                                false,
                            )
                            .await?
                    }
                    "webSearch" => {
                        session
                            .part(
                                key,
                                Role::Activity,
                                &format!("Search · {}", s(&item["query"])),
                                false,
                            )
                            .await?
                    }
                    _ => {}
                }
            }
            "thread/tokenUsage/updated" => {
                let total = &p["tokenUsage"]["total"];
                if active_turn.is_none()
                    || p["turnId"].as_str() != active_turn.as_deref()
                    || (!total.is_null() && total == &previous_total)
                {
                    continue;
                }
                previous_total = total.clone();
                let u = &p["tokenUsage"]["last"];
                session
                    .emit(Update::Usage {
                        reasoning: u["reasoningOutputTokens"].as_u64(),
                        usage: Usage {
                            input: n(&u["inputTokens"]),
                            output: n(&u["outputTokens"]),
                            cached: n(&u["cachedInputTokens"]),
                            cache_write: 0,
                        },
                        cost_usd: None,
                        context_window: u["totalTokens"].as_u64().map(|used_tokens| {
                            ContextWindow {
                                used_tokens,
                                max_tokens: p["tokenUsage"]["modelContextWindow"]
                                    .as_u64()
                                    .filter(|&n| n > 0),
                            }
                        }),
                    })
                    .await?;
            }
            "error"
                if p["willRetry"] == true
                    && p["threadId"] == thread_id
                    && active_turn.as_deref() == p["turnId"].as_str()
                    && active_turn.is_some() =>
            {
                static PROGRESS: std::sync::LazyLock<regex::Regex> =
                    std::sync::LazyLock::new(|| {
                        regex::Regex::new(r"\b(\d+)\s*/\s*(\d+)\b").unwrap()
                    });
                let error = &p["error"];
                let message = s(&error["message"]);
                let progress = PROGRESS
                    .captures(message)
                    .and_then(|c| Some((c[1].parse::<u32>().ok()?, c[2].parse::<u32>().ok()?)));
                let label =
                    if let Some((attempt, total)) = progress.filter(|(a, b)| *a > 0 && *b > 0) {
                        retry = attempt;
                        format!("{attempt}/{total}")
                    } else {
                        retry = retry.saturating_add(1);
                        retry.to_string()
                    };
                // Update a single activity for the current turn instead of
                // adding a new history item for every reconnect attempt.
                session
                    .part(
                        &format!("provider-retry-{}", s(&p["turnId"])),
                        Role::Activity,
                        &format!("Provider retry · {label}"),
                        false,
                    )
                    .await?;
            }
            "error" if p["willRetry"] != true => {
                quota_error = p["error"]["codexErrorInfo"] == "usageLimitExceeded";
                error = Some(s(&p["error"]["message"]).to_owned());
            }
            "turn/completed"
                if active_turn.as_deref() == p["turn"]["id"].as_str() && active_turn.is_some() =>
            {
                let turn = &p["turn"];
                if turn["status"] != "completed" {
                    if turn["status"] == "failed"
                        && (quota_error || turn["error"]["codexErrorInfo"] == "usageLimitExceeded")
                    {
                        session.emit(Update::UsageBlocked).await?;
                    }
                    bail!(
                        "{}",
                        turn["error"]["message"]
                            .as_str()
                            .or(error.as_deref())
                            .unwrap_or("Turn interrupted")
                    );
                }
                if activating || session.goal_status() == Some(GoalStatus::Active) {
                    session.emit(Update::GoalTurnFinished).await?;
                    active_turn = None;
                    continuation =
                        Some(tokio::time::Instant::now() + std::time::Duration::from_secs(5));
                } else {
                    session.completed_turn = Some((thread_id, s(&turn["id"]).to_owned()));
                    return Ok(());
                }
            }
            _ => {}
        }
    }
}
