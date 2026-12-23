use super::*;

pub(super) fn status(t: &Thread) -> &'static str {
    if t.running {
        "running"
    } else if t.background_only {
        "background"
    } else if t.last_error == Some(true) {
        "failed"
    } else if t.has_completed_run == Some(false) && t.latest_turn.is_some() {
        "interrupted"
    } else if t.has_completed_run == Some(true) {
        "completed"
    } else if t.unsent {
        "draft"
    } else {
        "idle"
    }
}

fn time(seconds: i64) -> Option<String> {
    chrono::DateTime::from_timestamp(seconds, 0)
        .map(|t| t.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
}

pub(super) fn info(state: &Snapshot, t: &Thread) -> Value {
    let worktree = state
        .projects
        .iter()
        .any(|p| Some(p.id) == t.project && p.path != t.cwd);
    let runtime = match t.selection.permission {
        Permission::Supervised => "approval-required",
        Permission::AcceptEdits => "auto-accept-edits",
        Permission::Auto => "auto",
        Permission::FullAccess => "full-access",
    };
    let relationship = if t.delegation.is_some() {
        Some("subagent")
    } else if t.side_chat {
        Some("side-chat")
    } else if t.parent.is_some() {
        Some("fork")
    } else {
        None
    };
    let created = t
        .created_at_ms
        .and_then(chrono::DateTime::from_timestamp_millis)
        .map(|stamp| stamp.to_rfc3339_opts(chrono::SecondsFormat::Millis, true));
    json!({
        "threadId":t.id,"projectId":t.project,"title":t.title,
        "link":format!("g3code://threads/{}/{}",state.environment_id,t.id),
        "status":status(t),"activeRunId":t.active_turn,"latestRunId":t.active_turn.or(t.latest_turn),
        "providerInstanceId":t.selection.provider,"model":t.selection.model,
        "runtimeMode":runtime,"interactionMode":if t.selection.plan {"plan"}else{"default"},
        "parentThreadId":t.parent,"relationshipToParent":relationship,
        "pinned":t.section==Section::Pinned,
        "linkedPullRequest":t.linked_pulls.first(),"pullRequests":t.linked_pulls,
        "pullRequestCount":t.linked_pulls.len(),
        "openPullRequestCount":t.linked_pulls.iter().filter(|p|p.state.eq_ignore_ascii_case("open")).count(),
        "worktreePath":worktree.then_some(&t.cwd),
        "archived":t.section==Section::Archived,"settled":t.section==Section::Settled,
        "settledAt":t.settled_at.and_then(time),"snoozed":t.section==Section::Snoozed,
        "snoozedUntil":t.wake.and_then(time),"createdAt":created,"updatedAt":time(t.updated),
    })
}

pub(super) async fn history(client: &mut Client, id: Id) -> Result<Vec<Message>> {
    let Event::History(_, messages) = client.call(Request::History(id)).await? else {
        bail!("The host did not return the thread's messages.");
    };
    Ok(messages)
}

pub(super) async fn show(client: &mut Client, id: Id, limit: usize, as_json: bool) -> Result<()> {
    let state = environments::status(client).await?;
    let (t, question) = inspect(client, id).await?;
    let messages = history(client, id).await?;
    let mut details = info(&state, &t);
    let can_read = state
        .client_scopes
        .as_ref()
        .is_none_or(|scopes| scopes.contains(&g3_server::transport::pairing::Scope::Read));
    let branch = if can_read
        && t.project.is_some()
        && t.checkout_selected != Some(false)
        && let Ok(Event::Workspace(_, WorkspaceResult::Status(status))) = client
            .call(Request::Workspace(id, WorkspaceAction::Status))
            .await
        && !status.branch.is_empty()
    {
        Some(status.branch)
    } else {
        None
    };
    details["branch"] = json!(branch);
    details["createdBy"] = json!(if messages
        .iter()
        .find(|m| matches!(m.role, Role::User))
        .is_some_and(|m| m.agent_origin)
    {
        "agent"
    } else {
        "user"
    });
    let pending = usize::from(question.is_some());
    details["pendingRequestCount"] = json!(pending);
    details["itemCount"] = json!(messages.len());
    let mut run = None;
    let mut runs = 0;
    let mut error = None;
    // Retain only references until the last N messages are known. A
    // metadata-only query should never format any message bodies.
    let mut visible = std::collections::VecDeque::new();
    for m in &messages {
        match m.role {
            Role::User => {
                if m.steered_turn.is_none() {
                    run = Some(m.id);
                    runs += 1;
                    error = None;
                }
            }
            Role::Assistant | Role::Plan => {}
            Role::Notice if m.question.is_some() => {}
            Role::Error => {
                error = Some(&m.text);
                continue;
            }
            _ => continue,
        };
        if limit > 0 {
            if visible.len() == limit {
                visible.pop_front();
            }
            visible.push_back((m, run));
        }
    }
    details["runCount"] = json!(runs);
    if details["latestRunId"].is_null() {
        details["latestRunId"] = json!(run);
    }
    let visible = visible.into_iter().map(|(m, run)| match m.role {
        Role::User => ("user", prompt_label(&m.text), run),
        Role::Notice => (
            "user",
            format!("{}\n{}", m.question.as_deref().unwrap_or_default(), m.text),
            run,
        ),
        _ => ("assistant", m.text.clone(), run),
    });
    if as_json {
        let messages = visible
            .map(|(role, text, run)| json!({"role":role,"text":text,"runId":run}))
            .collect::<Vec<_>>();
        println!(
            "{}",
            json!({"thread":details,"messages":messages,"error":error})
        );
    } else {
        println!(
            "{}\n{}  {}  {}/{}",
            t.title,
            id,
            status(&t),
            t.selection.provider,
            t.selection.model
        );
        if let Some(path) = details["worktreePath"].as_str() {
            println!("{}  {path}", branch.as_deref().unwrap_or("(no branch)"));
        }
        if pending > 0 {
            println!("Waiting for {pending} answer(s).");
        }
        if let Some(error) = error {
            println!("Error: {error}");
        }
        for (role, text, _) in visible {
            println!("\n[{role}]\n{text}");
        }
    }
    Ok(())
}

pub(super) fn configuration(s: &Selection, as_json: bool) {
    let mut options = s.model_options.clone();
    if !s.effort.is_empty() && s.effort != "default" {
        options.insert("reasoningEffort".into(), s.effort.clone());
    }
    for (key, on) in [
        ("fast", s.fast),
        ("ultrafast", s.ultrafast),
        ("ultracode", s.ultracode),
    ] {
        if on {
            options.insert(key.into(), "true".into());
        }
    }
    if as_json {
        let mut result = json!({"instanceId":s.provider,"model":s.model});
        if !options.is_empty() {
            result["options"] = Value::Array(
                options
                    .iter()
                    .map(|(k, v)| json!({"id":k,"value":v}))
                    .collect(),
            );
        }
        println!("{result}");
    } else {
        println!("{}/{}", s.provider, s.model);
        for (k, v) in options {
            println!("{k}={v}");
        }
    }
}
