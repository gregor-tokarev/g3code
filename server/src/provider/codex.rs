use super::*;
mod agents;
mod approvals;
mod goals;
mod html;
mod terminals;
pub(super) use terminals::Terminals;

async fn cancel_request(session: &mut Session, id: &Value, method: &str) -> Result<()> {
    let reply = match method {
        "mcpServer/elicitation/request" => json!({"id":id,"result":{"action":"cancel"}}),
        "item/permissions/requestApproval" => {
            json!({"id":id,"result":{"permissions":{},"scope":"turn"}})
        }
        "item/commandExecution/requestApproval" | "item/fileChange/requestApproval" => {
            json!({"id":id,"result":{"decision":"cancel"}})
        }
        _ => json!({"id":id,"error":{"code":-32602,"message":"No matching active Codex turn"}}),
    };
    session.send(reply).await
}

async fn respond(
    session: &mut Session,
    id: &Value,
    method: &str,
    p: &Value,
    origin: &str,
) -> Result<bool> {
    let result = match method {
        "item/tool/call" => html::call(session, p).await,
        "item/commandExecution/requestApproval" | "item/fileChange/requestApproval" => {
            let action = p["command"]
                .as_str()
                .or(p["grantRoot"].as_str())
                .unwrap_or("Apply file changes");
            let mut detail = format!("{origin}{}\n{}", s(&p["reason"]), action);
            if !p["additionalPermissions"].is_null() {
                detail.push_str(&format!(
                    "\nExtra permissions\n{}",
                    p["additionalPermissions"]
                ));
            }
            if let Some(host) = p["networkApprovalContext"]["host"].as_str() {
                detail.push_str(&format!("\nNetwork access · {host}"));
            }
            if let Some(cwd) = p["cwd"].as_str() {
                detail.push_str(&format!("\n{cwd}"));
            }
            approvals::approval(session, p, detail).await?
        }
        "item/tool/requestUserInput" => {
            let mut answers = json!({});
            let mut remaining = 100;
            for q in p["questions"].as_array().context("No questions")? {
                let mut question = q.clone();
                question["question"] = json!(format!("{origin}{}", s(&q["question"])));
                let answer = session.ask_options(&question, &mut remaining).await?;
                answers[s(&q["id"])] = json!({"answers":[answer]});
            }
            json!({"answers":answers})
        }
        "item/permissions/requestApproval" => approvals::permissions(session, p, origin).await?,
        "mcpServer/elicitation/request" => approvals::mcp(session, p, origin).await?,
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

fn item_status(item: &Value, method: &str) -> ActivityStatus {
    match s(&item["status"]) {
        "declined" => ActivityStatus::Declined,
        "failed" | "cancelled" => ActivityStatus::Failed,
        "inProgress" => ActivityStatus::Pending,
        _ if method == "item/started" => ActivityStatus::Pending,
        _ if item["exitCode"].as_i64().is_some_and(|code| code != 0)
            || item["result"]["isError"] == true
            || !item["error"].is_null() =>
        {
            ActivityStatus::Failed
        }
        _ => ActivityStatus::Completed,
    }
}

pub(super) async fn run(
    session: &mut Session,
    mut steering: mpsc::Receiver<String>,
    controls: Option<&ModelControls>,
    terminals: &mut Terminals,
) -> Result<()> {
    if terminals.handoff {
        terminals.handoff = false;
        session.codex_open = true;
        if matches!(session.command(), Some(ProviderCommand::Feedback(_))) {
            return session.feedback(terminals).await;
        }
        let thread = session.previous().context("Missing active Codex session")?;
        session
            .call(
                2,
                "thread/resume",
                json!({"threadId":thread, "excludeTurns":true}),
            )
            .await?;
    } else {
        session.call(1,"initialize",json!({"clientInfo":{"name":"g3code","title":"G3 Code","version":env!("CARGO_PKG_VERSION")},"capabilities":{"experimentalApi":true}})).await?;
    }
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
    let mut awaiting_start = false;
    let mut thread_id = String::new();
    let mut fresh_start = None;
    let mut previous_total = Value::Null;
    let mut error = None;
    let mut quota_error = false;
    let mut retry = 0_u32;
    let mut activate = false;
    let mut activating = false;
    let mut compact_start = None;
    let mut continuation = None;
    let mut waiting_for_children = false;
    loop {
        if continuation.is_some()
            && !activating
            && session.goal_status() != Some(GoalStatus::Active)
        {
            continuation = None;
            waiting_for_children = true;
        }
        if waiting_for_children && !terminals.agents.working() {
            return Ok(());
        }
        session.interrupt = active_turn
            .as_ref()
            .map(|turn| {
                json!({
                    "jsonrpc":"2.0", "id":91, "method":"turn/interrupt",
                    "params":{"threadId":thread_id,"turnId":turn}
                })
            })
            .or_else(|| terminals.agents.interrupt());
        let value = tokio::select! {
            _ = tokio::time::sleep(std::time::Duration::from_secs(10)), if waiting_for_children => {
                terminals.agents.refresh(session).await?;
                continue;
            }
            _ = async { tokio::time::sleep_until(compact_start.unwrap()).await }, if compact_start.is_some() => {
                bail!("Codex did not start context compaction");
            }
            // Codex starts subsequent goal turns itself. Give it the same
            // five-second grace period as the upstream adapter.
            _ = async { tokio::time::sleep_until(continuation.unwrap()).await }, if continuation.is_some() => {
                if activating {
                    bail!("Codex did not confirm goal activation");
                }
                continuation = None;
                waiting_for_children = true;
                continue;
            }
            frame = session.read_frame() => frame?,
            Some(text) = steering.recv(), if active_turn.is_some() || waiting_for_children => {
                if waiting_for_children {
                    session.emit(Update::Steered(Err(anyhow::anyhow!("Codex is waiting for its agents. Queue the next message to send when they finish.")))).await?;
                    continue;
                }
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
        if value["method"].is_null()
            && let Some(request) = value["id"].as_str().and_then(|s| s.strip_prefix("agent/"))
        {
            terminals
                .agents
                .metadata(session, request, &value["result"]["thread"])
                .await?;
            continue;
        }
        if value["id"] == 4 && value["method"].is_null() {
            if value["result"].get("goal").is_some() || value["result"].get("cleared").is_some() {
                session.record_goal(&value["result"]["goal"]).await?;
            }
            session
                .emit(Update::Steered(Session::check_frame(value).map(|_| ())))
                .await?;
            continue;
        }
        if value["id"] == 2
            && value["method"].is_null()
            && let Some(point) = session.fork
        {
            // Older app-servers may silently ignore lastTurnId. Verify the
            // returned history *before* disclosing the new prompt or allowing
            // the fork to continue a goal inherited from a later turn.
            let fork = &value["result"]["thread"];
            let tip = fork["turns"].as_array().and_then(|turns| turns.last());
            let exact = value["error"].is_null()
                && fork["id"].is_string()
                && fork["id"] != point.session.to_string()
                && tip.is_some_and(|turn| {
                    turn["id"] == point.through.to_string() && turn["status"] == "completed"
                });
            if !exact {
                session.use_transcript().await?;
                session
                    .call(
                        2,
                        "thread/start",
                        fresh_start
                            .take()
                            .context("Missing fresh session settings")?,
                    )
                    .await?;
                continue;
            }
            // A fork copies the source's *current* goal, even for a cut in
            // the past. The new conversation must start without that goal.
            session.clear_goal(s(&fork["id"]), terminals).await?;
            session.fork = None;
        }
        if terminals.late_status(&value) {
            continue;
        }
        let value = Session::check_frame(value)?;
        let method = s(&value["method"]);
        let p = &value["params"];
        let result = &value["result"];
        let root = !thread_id.is_empty() && p["threadId"] == thread_id;
        let turn = p["turnId"].as_str().or_else(|| p["turn"]["id"].as_str());
        let current = root && active_turn.is_some() && turn == active_turn.as_deref();
        if !method.is_empty() && !value["id"].is_null() {
            let standalone = method == "mcpServer/elicitation/request" && turn.is_none();
            let child = terminals.agents.origin(p);
            let origin = if current || (root && active_turn.is_some() && standalone) {
                ""
            } else if !root
                && (turn.is_some() || standalone)
                && method != "item/tool/call"
                && let Some(label) = child.as_deref()
            {
                label
            } else {
                cancel_request(session, &value["id"], method).await?;
                continue;
            };
            let accepted = respond(session, &value["id"], method, p, origin).await?;
            if method == "item/commandExecution/requestApproval" {
                terminals.approved(session, p, origin, accepted).await?;
            }
            continue;
        }
        if !method.is_empty() && method != "account/rateLimits/updated" {
            if matches!(method, "item/started" | "item/completed")
                && p["item"]["type"] == "commandExecution"
            {
                let child = if root {
                    None
                } else {
                    terminals.agents.origin(p)
                };
                if current || child.is_some() || terminals.tracked(p) {
                    terminals
                        .item(session, p, method, child.as_deref().unwrap_or(""))
                        .await?;
                }
                continue;
            }
            if !root {
                if !thread_id.is_empty() && (active_turn.is_some() || terminals.agents.working()) {
                    terminals
                        .agents
                        .event(session, &thread_id, method, p)
                        .await?;
                }
                continue;
            }
            // The start notification may precede the RPC reply. Only that
            // notification can establish a turn before the reply is known.
            if method != "turn/started"
                && !current
                && !(turn.is_none()
                    && matches!(method, "thread/goal/updated" | "thread/goal/cleared"))
            {
                continue;
            }
        }
        match value["id"].as_u64() {
            Some(1) => {
                session.send(json!({"method":"initialized"})).await?;
                match session.command() {
                    Some(ProviderCommand::Feedback(_)) => return session.feedback(terminals).await,
                    Some(
                        ProviderCommand::Clear
                        | ProviderCommand::Pause
                        | ProviderCommand::Show
                        | ProviderCommand::Resume,
                    ) if session.previous().is_none() && session.fork.is_none() => {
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
                } else if let Some(point) = session.fork {
                    let mut fresh = params.clone();
                    fresh["dynamicTools"] = html::tools();
                    fresh_start = Some(fresh);
                    params["threadId"] = json!(point.session);
                    params["lastTurnId"] = json!(point.through);
                    params["deferGoalContinuation"] = json!(true);
                    "thread/fork"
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
                let content = match session.prepare_goal(id, terminals).await? {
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
                awaiting_start = true;
                session.call(3, "turn/start", params).await?;
            }
            Some(3) => {
                let id = result["turn"]["id"]
                    .as_str()
                    .context("Missing Codex turn ID")?;
                if awaiting_start {
                    active_turn = Some(id.to_owned());
                    awaiting_start = false;
                } else if active_turn.as_deref() != Some(id) {
                    continue;
                }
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
                if awaiting_start || continuation.is_some() || compact_start.is_some() =>
            {
                active_turn = Some(
                    p["turn"]["id"]
                        .as_str()
                        .context("Missing Codex turn ID")?
                        .to_owned(),
                );
                compact_start = None;
                awaiting_start = false;
                continuation = None;
                session.completed_turn = None;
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
                if let Ok(mut tasks) = serde_json::from_value::<Vec<AgentTask>>(p["plan"].clone()) {
                    for (i, task) in tasks.iter_mut().enumerate() {
                        task.step = match task.step.trim() {
                            "" => format!("Step {}", i + 1),
                            step => step.to_owned(),
                        };
                    }
                    session.emit(Update::AgentTasks(tasks)).await?;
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
                let status = item_status(item, method);
                match s(&item["type"]) {
                    "collabAgentToolCall" | "subAgentActivity" => {
                        terminals.agents.item(session, &thread_id, item).await?;
                    }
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
                    "fileChange" => {
                        let paths = item["changes"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .map(|c| s(&c["path"]))
                            .collect::<Vec<_>>();
                        session
                            .tool(
                                key,
                                status,
                                &format!("Changes · {}", paths.join(", ")),
                                None,
                            )
                            .await?;
                    }
                    "mcpToolCall" => {
                        session
                            .tool(
                                key,
                                status,
                                &format!("{} · {}", s(&item["server"]), s(&item["tool"])),
                                None,
                            )
                            .await?;
                    }
                    "webSearch" => {
                        session
                            .tool(
                                key,
                                status,
                                &format!("Search · {}", s(&item["query"])),
                                None,
                            )
                            .await?;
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
                        usage: Usage {
                            input: n(&u["inputTokens"]),
                            output: n(&u["outputTokens"]),
                            reasoning: n(&u["reasoningOutputTokens"]).min(n(&u["outputTokens"])),
                            cached: n(&u["cachedInputTokens"]),
                            cache_write: n(&u["cacheWriteInputTokens"]),
                            cache_write_hour: 0,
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
                session
                    .record_point("Codex", &thread_id, s(&turn["id"]))
                    .await?;
                session.completed_turn = Some((thread_id.clone(), s(&turn["id"]).to_owned()));
                active_turn = None;
                if activating || session.goal_status() == Some(GoalStatus::Active) {
                    continuation =
                        Some(tokio::time::Instant::now() + std::time::Duration::from_secs(5));
                } else {
                    // Codex may complete the root while native agents are
                    // still editing files or waiting on a user decision.
                    waiting_for_children = true;
                }
            }
            _ => {}
        }
    }
}
