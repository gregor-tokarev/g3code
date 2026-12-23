use super::*;

async fn permission(session: &mut Session, v: &Value) -> Result<()> {
    let p = &v["params"];
    let title = s(&p["toolCall"]["title"]);
    let options = p["options"]
        .as_array()
        .context("Invalid permission request")?;
    let choices = options
        .iter()
        .map(|o| s(&o["name"]).to_string())
        .collect::<Vec<_>>();
    // Never silently turn a one-time decision into a persistent grant.
    let once = options.iter().find(|o| o["kind"] == "allow_once");
    let selected = if !session.prompt.selection.plan
        && session.prompt.selection.permission == Permission::FullAccess
        && once.is_some()
    {
        once
    } else {
        let choice = session
            .ask(format!("{title}\n{}", p["toolCall"]["rawInput"]), choices)
            .await?;
        options.iter().find(|o| s(&o["name"]) == choice)
    };
    let outcome = if let Some(o) = selected {
        json!({"outcome":"selected","optionId":o["optionId"]})
    } else {
        json!({"outcome":"cancelled"})
    };
    session
        .send(json!({"jsonrpc":"2.0","id":v["id"],"result":{"outcome":outcome}}))
        .await
}

pub(super) async fn run(session: &mut Session, auth_method: Option<&str>) -> Result<()> {
    session.call(1,"initialize",json!({"protocolVersion":1,"clientCapabilities":{},"clientInfo":{"name":"g3code","version":env!("CARGO_PKG_VERSION")}})).await?;
    let mut id = String::new();
    let mut part = 0;
    let mut loading = false;
    let mut can_load = false;
    let mut can_http = false;
    let mut tools = std::collections::HashMap::<String, String>::new();
    loop {
        let v = session.next().await?;
        let p = &v["params"];
        let r = &v["result"];
        if v["method"] == "session/request_permission" {
            permission(session, &v).await?;
            continue;
        }
        if v["method"] == "session/update" && !loading {
            let u = &p["update"];
            match s(&u["sessionUpdate"]) {
                "agent_message_chunk" => {
                    session
                        .part(
                            &format!("text-{part}"),
                            Role::Assistant,
                            s(&u["content"]["text"]),
                            true,
                        )
                        .await?
                }
                "tool_call" | "tool_call_update" => {
                    let key = s(&u["toolCallId"]);
                    if u["sessionUpdate"] == "tool_call" {
                        part += 1;
                    }
                    let title = u["title"]
                        .as_str()
                        .filter(|s| !s.is_empty())
                        .or_else(|| tools.get(key).map(String::as_str))
                        .unwrap_or("Tool")
                        .to_owned();
                    let status = match s(&u["status"]) {
                        "failed" | "cancelled" => ActivityStatus::Failed,
                        "declined" => ActivityStatus::Declined,
                        "completed" => ActivityStatus::Completed,
                        _ if key.is_empty() => ActivityStatus::Notification,
                        _ if u["sessionUpdate"] == "tool_call_update"
                            && !tools.contains_key(key) =>
                        {
                            continue;
                        }
                        _ => ActivityStatus::Pending,
                    };
                    session.tool(key, status, &title, None).await?;
                    if status == ActivityStatus::Pending {
                        tools.insert(key.to_owned(), title);
                    } else {
                        tools.remove(key);
                    }
                }
                "plan" => {
                    let lines = u["entries"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|e| format!("- {} ({})", s(&e["content"]), s(&e["status"])))
                        .collect::<Vec<_>>();
                    session
                        .part("plan", Role::Plan, &lines.join("\n"), false)
                        .await?;
                }
                _ => {}
            }
            continue;
        }
        if !v["method"].is_null() {
            if !v["id"].is_null() {
                session.send(json!({"jsonrpc":"2.0","id":v["id"],"error":{"code":-32601,"message":"Unsupported request"}})).await?;
            }
            continue;
        }
        match v["id"].as_u64() {
            Some(1) | Some(5) => {
                if v["id"] == 1 {
                    can_load = r["agentCapabilities"]["loadSession"] == true;
                    can_http = r["agentCapabilities"]["mcpCapabilities"]["http"] == true;
                    if let Some(id) = auth_method.filter(|id| !id.is_empty()) {
                        if !r["authMethods"]
                            .as_array()
                            .is_some_and(|methods| methods.iter().any(|m| m["id"] == id))
                        {
                            bail!(
                                "The selected authentication method is unavailable for this agent."
                            );
                        }
                        session
                            .call(5, "authenticate", json!({"methodId":id}))
                            .await?;
                        continue;
                    }
                }
                let mut params =
                    json!({"cwd":session.thread.cwd,"mcpServers":session.tools.acp(can_http)});
                if !can_load && session.previous().is_some() {
                    session.prompt.text = session
                        .fallback
                        .take()
                        .context("Missing conversation context")?;
                    session.emit(Update::ForgetSession).await?;
                } else if let Some(previous) = session.previous() {
                    id = previous.into();
                    params["sessionId"] = json!(id);
                    loading = true;
                }
                session
                    .call(
                        2,
                        if loading {
                            "session/load"
                        } else {
                            "session/new"
                        },
                        params,
                    )
                    .await?;
            }
            Some(2) | Some(3) => {
                if v["id"] == 2 {
                    if !loading {
                        id = r["sessionId"]
                            .as_str()
                            .context("Missing ACP session ID")?
                            .into();
                    }
                    loading = false;
                    session.interrupt = Some(
                        json!({"jsonrpc":"2.0","method":"session/cancel","params":{"sessionId":id}}),
                    );
                    if can_load {
                        session.emit(Update::Session(id.clone())).await?;
                    }
                    if !session.prompt.selection.model.is_empty() {
                        session
                            .call(
                                3,
                                "session/set_model",
                                json!({"sessionId":id,"modelId":session.prompt.selection.model}),
                            )
                            .await?;
                        continue;
                    }
                }
                let mut text = session.text();
                if (can_http || session.thread.delegation.is_some())
                    && !text.trim_start().starts_with('/')
                    && let Some(instructions) =
                        orchestration::instructions(&session.tools, &session.thread)
                {
                    text = format!("{instructions}\n\n{text}");
                }
                session
                    .call(
                        4,
                        "session/prompt",
                        json!({"sessionId":id,"prompt":[{"type":"text","text":text}]}),
                    )
                    .await?;
            }
            Some(4) => {
                if r["stopReason"] != "end_turn" {
                    bail!("Agent stopped: {}", r["stopReason"]);
                }
                return Ok(());
            }
            _ => {}
        }
    }
}
