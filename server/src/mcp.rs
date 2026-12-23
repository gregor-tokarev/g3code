//! Stateless Streamable HTTP endpoint for external MCP clients.
mod groups;
use crate::*;
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};

fn enabled(server: &Server) -> bool {
    server
        .inner
        .lock()
        .unwrap()
        .state
        .options
        .thread_groups_enabled()
}

fn tools(read_only: bool, groups_enabled: bool) -> Vec<Value> {
    let mut tools = vec![];
    let mut tool = |name: &str, description: &str, props: Value, required: &[&str]| {
        tools.push(json!({"name":name,"description":description,"inputSchema":{"type":"object","properties":props,"required":required,"additionalProperties":false}}));
    };
    let string = json!({"type":"string"});
    let boolean = json!({"type":"boolean"});
    let id = json!({"type":"string","format":"uuid"});
    let limit = json!({"type":"integer","minimum":1,"maximum":100});
    tool(
        "orchestrator_capabilities",
        "List installed coding agents and their models.",
        json!({}),
        &[],
    );
    tool("g3_project_list", "List project folders.", json!({}), &[]);
    tool(
        "g3_thread_list",
        "List threads in one project or all projects.",
        json!({"projectId":id,"allProjects":boolean,"titleContains":string,"settled":boolean,"snoozed":boolean,"limit":limit,"cursor":{"type":"integer","minimum":0}}),
        &[],
    );
    tool(
        "g3_thread_read",
        "Read the latest messages or activity in a conversation.",
        json!({"threadId":id,"limit":limit,"afterPosition":{"type":"integer"},"beforePosition":{"type":"integer"},"view":{"enum":["messages","activity"]}}),
        &["threadId"],
    );
    tool(
        "g3_thread_wait",
        "Wait up to 45 seconds for a turn to finish or need input.",
        json!({"threadId":id,"timeoutMs":{"type":"integer","minimum":1,"maximum":45000}}),
        &["threadId"],
    );
    if !read_only {
        if groups_enabled {
            tool(
                "g3_thread_group",
                "Group or ungroup one thread. Use the id, name and icon returned by g3_thread_list to join a group across projects or machines. For a new group choose a UUID and short name. Ungroup before moving a thread between groups.",
                json!({"threadId":id,"action":{"enum":["group","ungroup"]},"group":groups::schema()}),
                &["threadId", "action"],
            );
        }
        tool(
            "g3_thread_launch",
            "Create a supervised thread in a project or scratch folder, optionally sending a prompt.",
            json!({"projectId":id,"scratch":boolean,"title":string,"message":string}),
            &["title"],
        );
        tool(
            "g3_thread_send",
            "Send a prompt or queue it behind a running turn. Uses the thread's current permissions.",
            json!({"threadId":id,"message":string}),
            &["threadId", "message"],
        );
        tool(
            "g3_thread_interrupt",
            "Stop the current turn.",
            json!({"threadId":id}),
            &["threadId"],
        );
        tool(
            "g3_thread_organize",
            "Organize a thread. Use an RFC 3339 timestamp for snoozedUntil.",
            json!({"threadId":id,"action":{"enum":["pin","unpin","settle","unsettle","snooze","unsnooze","archive","unarchive"]},"snoozedUntil":string}),
            &["threadId", "action"],
        );
    }
    for tool in &mut tools {
        tool["inputSchema"]["properties"]["environmentId"] = id.clone();
    }
    tools.push(json!({"name":"g3_environment_links","description":"List the machines directly linked to this environment.","inputSchema":{"type":"object","properties":{},"additionalProperties":false}}));
    tools
}

pub async fn handle(server: Server, msg: Value, read_only: bool) -> Value {
    let id = &msg["id"];
    let params = &msg["params"];
    let result = match msg["method"].as_str().unwrap_or_default() {
        "initialize" => {
            json!({"protocolVersion":"2025-06-18","capabilities":{"tools":{"listChanged":false}},"serverInfo":{"name":"g3code","version":env!("CARGO_PKG_VERSION")}})
        }
        "ping" => json!({}),
        "tools/list" => json!({"tools":tools(read_only,enabled(&server))}),
        "tools/call" => {
            let name = params["name"].as_str().unwrap_or_default();
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            match call(&server, name, args, read_only).await {
                Ok(v) => {
                    json!({"content":[{"type":"text","text":v.to_string()}],"structuredContent":v,"isError":false})
                }
                Err(e) => {
                    json!({"content":[{"type":"text","text":format!("{e:#}")}],"isError":true})
                }
            }
        }
        _ => {
            return json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"Method not found"}});
        }
    };
    json!({"jsonrpc":"2.0","id":id,"result":result})
}

fn meta(t: &Thread, options: &Options) -> Value {
    let status = if t.running {
        "running"
    } else if t.background_only {
        "background"
    } else {
        "idle"
    };
    let mut result = json!({"threadId":t.id,"title":t.title,"projectId":t.project,"section":t.section,"status":status,"updatedAt":t.updated,"provider":t.selection.provider,"model":t.selection.model});
    if options.thread_groups_enabled()
        && let Some(group) = &t.group
    {
        result["group"] = groups::metadata(group);
    }
    result
}

async fn snapshot(server: &Server) -> Result<Snapshot> {
    let Event::Snapshot(state) = server.request(Request::Snapshot).await? else {
        bail!("No snapshot");
    };
    Ok(state)
}

// Advertise G3 names while accepting cached client calls and older peers.
fn tool_name(name: &str) -> std::borrow::Cow<'_, str> {
    match name.strip_prefix("t3_") {
        Some(suffix) => format!("g3_{suffix}").into(),
        None => name.into(),
    }
}

async fn call(server: &Server, name: &str, mut args: Value, read_only: bool) -> Result<Value> {
    let name = &*tool_name(name);
    if name == "g3_environment_links" {
        let state = snapshot(server).await?;
        let enabled = state
            .options
            .preferences
            .get("linked-environments")
            .is_some_and(|v| v == "true");
        let links=state.links.iter().filter(|_|enabled).map(|l|json!({"environmentId":l.id,"name":l.name,"access":if read_only {None}else{l.permission.as_ref()}})).collect::<Vec<_>>();
        return Ok(json!({"enabled":enabled,"links":links}));
    }
    if let Some(id) = args
        .as_object_mut()
        .and_then(|args| args.remove("environmentId"))
    {
        ensure!(
            tools(read_only, enabled(server))
                .iter()
                .any(|t| t["name"] == name),
            "Unknown or unauthorized tool"
        );
        // Use the original wire names so older linked servers can respond.
        let wire_name = name.replacen("g3_", "t3_", 1);
        return server
            .call_link(serde_json::from_value(id)?, &wire_name, args, read_only)
            .await;
    }
    local(server, name, args, read_only, None).await
}

pub(crate) async fn local(
    server: &Server,
    name: &str,
    args: Value,
    read_only: bool,
    access: Option<&crate::transport::pairing::peers::Grant>,
) -> Result<Value> {
    let name = &*tool_name(name);
    ensure!(
        args.get("environmentId").is_none() && name != "g3_environment_links",
        "A machine link cannot forward to another machine"
    );
    let tool = tools(read_only, enabled(server))
        .into_iter()
        .find(|t| t["name"] == name)
        .context("Unknown or unauthorized tool")?;
    let schema = &tool["inputSchema"];
    for (key, value) in args.as_object().context("Arguments must be an object")? {
        let prop = &schema["properties"][key];
        ensure!(!prop.is_null(), "Unsupported argument {key}");
        let valid = match prop["type"].as_str() {
            Some("integer") => value.is_i64(),
            Some("string") => value.is_string(),
            Some("boolean") => value.is_boolean(),
            Some("object") => value.is_object(),
            _ => prop["enum"]
                .as_array()
                .is_some_and(|values| values.contains(value)),
        };
        ensure!(valid, "Invalid {key}");
    }
    for key in schema["required"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        ensure!(!args[key].is_null(), "Missing {key}");
    }
    let mut events = server.subscribe();
    let state = snapshot(server).await?;
    let limit = args["limit"].as_u64().unwrap_or(50).clamp(1, 100) as usize;
    let project = args["projectId"]
        .as_str()
        .map(str::parse::<Id>)
        .transpose()?;
    match name {
        "g3_project_list" => return Ok(json!({"projects":state.projects})),
        "orchestrator_capabilities" => {
            let providers: Vec<_> = state
                .providers
                .iter()
                .map(|p| json!({"name":p.name,"installed":p.installed,"models":p.models}))
                .collect();
            let mut caps = json!({"providers":providers,"readOnly":read_only});
            delegation::add_destinations(&mut caps, &state, access.is_none() && !read_only);
            return Ok(caps);
        }
        "g3_thread_list" => {
            ensure!(
                project.is_some() || args["allProjects"] == true,
                "Select a project or set allProjects to true"
            );
            let title = args["titleContains"].as_str().unwrap_or("").to_lowercase();
            let cursor = args["cursor"].as_u64().unwrap_or(0) as usize;
            let mut threads = state
                .threads
                .iter()
                .filter(|t| project.is_none() || t.project == project)
                .filter(|t| {
                    t.section != Section::Archived && t.title.to_lowercase().contains(&title)
                })
                .filter(|t| {
                    args["settled"]
                        .as_bool()
                        .is_none_or(|v| v == (t.section == Section::Settled))
                })
                .filter(|t| {
                    args["snoozed"]
                        .as_bool()
                        .is_none_or(|v| v == (t.section == Section::Snoozed))
                })
                .skip(cursor)
                .take(limit + 1)
                .map(|thread| meta(thread, &state.options))
                .collect::<Vec<_>>();
            let more = threads.len() > limit;
            threads.truncate(limit);
            return Ok(json!({"threads":threads,"nextCursor":more.then(||cursor+limit)}));
        }
        "g3_thread_launch" => {
            ensure!(
                project.is_some() != (args["scratch"] == true),
                "Select either projectId or scratch"
            );
            let title = args["title"].as_str().context("Missing title")?.trim();
            ensure!(!title.is_empty(), "Title is empty");
            let id = Id::new_v4();
            let selection = Selection {
                permission: access
                    .and_then(|a| a.permission.clone())
                    .unwrap_or(Permission::Supervised),
                ..state.options.selection
            };
            server
                .request(Request::New {
                    title: None,
                    group: None,
                    planned_worktree: None,
                    checkout_from: None,
                    id,
                    project,
                    selection: selection.clone(),
                })
                .await?;
            if let Some(grant) = access {
                grant.remember(id);
            }
            server
                .request(Request::Edit(id, Edit::Rename(title.to_owned())))
                .await?;
            if let Some(text) = args["message"].as_str()
                && let Err(e) = server
                    .request(Request::Send(
                        id,
                        Prompt {
                            readable_threads: Vec::new(),
                            agent_origin: true,
                            id: Id::new_v4(),
                            text: text.to_owned(),
                            selection,
                            files: vec![],
                        },
                    ))
                    .await
            {
                return Err(e.context(format!("Created thread {id}, but the prompt failed")));
            }
            return Ok(json!({"threadId":id}));
        }
        _ => {}
    }
    let id: Id = args["threadId"]
        .as_str()
        .context("Missing threadId")?
        .parse()?;
    let thread = state
        .threads
        .iter()
        .find(|t| t.id == id)
        .context("Unknown thread")?;
    if let Some(grant) = access
        && !matches!(name, "g3_thread_read" | "g3_thread_wait")
    {
        ensure!(
            grant.may_edit(id),
            "This link may only change threads it started."
        );
    }
    match name {
        "g3_thread_read" => {
            let Event::History(_, messages) = server.request(Request::History(id)).await? else {
                bail!("No history")
            };
            let after = args["afterPosition"].as_i64().unwrap_or(-1);
            let before = args["beforePosition"].as_i64().unwrap_or(i64::MAX);
            let mut items=messages.iter().enumerate().rev().filter(|(i,m)|(*i as i64)>after && (*i as i64)<before && (args["view"]=="activity" || !matches!(m.role,Role::Activity)))
                .take(limit).map(|(i,m)|json!({"position":i,"itemId":m.id,"role":m.role,"text":m.text.chars().take(20000).collect::<String>(),"timestamp":m.timestamp})).collect::<Vec<_>>();
            items.reverse();
            Ok(json!({"thread":meta(thread, &state.options),"items":items}))
        }
        "g3_thread_wait" => {
            let timeout = std::time::Duration::from_millis(
                args["timeoutMs"].as_u64().unwrap_or(30000).clamp(1, 45000),
            );
            let wait = async {
                loop {
                    {
                        let e = server.inner.lock().unwrap();
                        let t = e.thread(id)?;
                        if let Some(q) = e.runs.get(&id).and_then(|r| r.pending.as_ref()) {
                            return Ok(json!({"thread":meta(t, &e.state.options),"question":q}));
                        }
                        // A newly queued message can be waiting for the previous
                        // turn's background process to finish saving its reply.
                        let handing_off = e
                            .runs
                            .get(&id)
                            .is_some_and(|r| r.dispatching.is_some() || r.followup(t).is_some());
                        if !t.running && !handing_off {
                            return Ok(json!({"thread":meta(t, &e.state.options)}));
                        }
                    }
                    match events.recv().await {
                        Err(broadcast::error::RecvError::Closed) => bail!("Server closed"),
                        Ok(Event::Thread(t)) if t.id != id => continue,
                        _ => {}
                    }
                }
            };
            tokio::time::timeout(timeout, wait)
                .await
                .unwrap_or_else(|_| Ok(json!({"threadId":id,"timedOut":true})))
        }
        "g3_thread_send" => {
            let text = args["message"].as_str().context("Missing message")?.into();
            server
                .request(Request::Send(
                    id,
                    Prompt {
                        readable_threads: Vec::new(),
                        agent_origin: true,
                        id: Id::new_v4(),
                        text,
                        selection: Selection {
                            permission: access
                                .and_then(|a| a.permission.clone())
                                .filter(|p| *p != Permission::FullAccess)
                                .unwrap_or_else(|| thread.selection.permission.clone()),
                            ..thread.selection.clone()
                        },
                        files: vec![],
                    },
                ))
                .await?;
            Ok(json!({"threadId":id,"accepted":true}))
        }
        "g3_thread_interrupt" => {
            server.request(Request::Interrupt(id)).await?;
            Ok(json!({"threadId":id,"interrupted":true}))
        }
        "g3_thread_group" => {
            let group = groups::change(thread, &args)?;
            server
                .request(Request::SetThreadGroup {
                    threads: vec![(id, thread.group.clone())],
                    group: group.clone(),
                })
                .await?;
            Ok(json!({"threadId":id,"group":group.as_ref().map(groups::metadata)}))
        }
        "g3_thread_organize" => {
            if args["action"] == "unpin" {
                if thread.underlying_section() == Section::Pinned {
                    server.request(Request::Edit(id, Edit::Unpin)).await?;
                }
                let section = if thread.section == Section::Pinned {
                    Section::Active
                } else {
                    thread.section
                };
                return Ok(json!({"threadId":id,"section":section}));
            }
            let (section, wake) = match args["action"].as_str() {
                Some("pin") => (Section::Pinned, None),
                Some("settle") => (Section::Settled, None),
                Some("archive") => (Section::Archived, None),
                Some("snooze") => (
                    Section::Snoozed,
                    Some(
                        chrono::DateTime::parse_from_rfc3339(
                            args["snoozedUntil"]
                                .as_str()
                                .context("Missing snoozedUntil")?,
                        )?
                        .timestamp(),
                    ),
                ),
                Some("unsettle" | "unarchive" | "unsnooze") => (Section::Active, None),
                _ => bail!("Unknown action"),
            };
            server
                .request(Request::Edit(id, Edit::Organize(section, wake)))
                .await?;
            Ok(json!({"threadId":id,"section":section}))
        }
        _ => bail!("Unknown tool"),
    }
}
