//! A workflow step uses the same thread, turn and interruption paths as chat.
//! Store the intended turn id before submitting so a restart can reconcile it.
use super::*;

fn ids(step: &WorkflowStep) -> Option<(Id, Id)> {
    if step.kind != "agent" || step.done {
        return None;
    }
    Some((
        step.info["threadId"].as_str()?.parse().ok()?,
        step.info["turnId"].as_str()?.parse().ok()?,
    ))
}

impl Engine {
    pub(crate) fn workflow_turn(&self, turn: Id) -> bool {
        self.workflows.durable.runs.iter().any(|r| {
            r.status == "waiting"
                && r.steps
                    .last()
                    .and_then(ids)
                    .is_some_and(|(_, id)| id == turn)
        })
    }

    fn workflow_thread(&mut self, id: Id, step: &str, info: &Value) -> Result<Thread> {
        ensure!(
            info["environment"].is_null(),
            "Select the current environment for this agent step."
        );
        ensure!(
            info["workspace"].is_null() || info["workspace"]["type"] == "root",
            "This workflow agent needs a project checkout. Worktree creation for workflow agents is unavailable."
        );
        let run = self
            .workflows
            .durable
            .runs
            .iter()
            .find(|r| r.id == id)
            .context("Unknown workflow run")?;
        if let Some(value) = info.get("thread") {
            ensure!(
                info["workspace"].is_null()
                    && info["runtimeMode"].is_null()
                    && info["interactionMode"].is_null(),
                "A continued thread keeps its original workspace, runtime and interaction mode."
            );
            let thread = value
                .as_str()
                .or_else(|| value["threadId"].as_str())
                .context("Invalid agent thread")?;
            let thread: Id = thread.parse()?;
            ensure!(
                run.steps
                    .iter()
                    .any(|s| s.kind == "agent" && s.info["threadId"] == thread.to_string()),
                "Continue a thread created by an earlier step of this workflow."
            );
            let thread = self.thread(thread)?.clone();
            ensure!(
                !thread.has_live_provider() && thread.queue.is_empty(),
                "This agent thread is busy."
            );
            return Ok(thread);
        }
        let title = info["title"]
            .as_str()
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| format!("{}: {step}", run.workflow));
        let target = info["project"]
            .as_str()
            .context("Choose a project for this agent.")?;
        let project = if let Some(project) = self
            .state
            .projects
            .iter()
            .find(|p| p.id.to_string() == target || p.path == Path::new(target))
        {
            project.clone()
        } else {
            ensure!(
                Path::new(target).is_absolute(),
                "Choose a project id or an absolute folder path."
            );
            self.add_project(PathBuf::from(target), None)?
        };
        let mut selection = Selection::default();
        if let Some(model) = info.get("model") {
            let provider = model["instanceId"]
                .as_str()
                .context("Choose an instanceId for the agent model.")?;
            selection.provider = self
                .state
                .providers
                .iter()
                .find(|p| p.name.eq_ignore_ascii_case(provider))
                .context("The requested agent is not installed.")?
                .name
                .clone();
            selection.model = model["model"]
                .as_str()
                .context("Choose an agent model.")?
                .into();
            if let Some(options) = model["options"].as_array() {
                for item in options {
                    let key = item["id"].as_str().context("Expected a model option id.")?;
                    let value = item["value"]
                        .as_str()
                        .context("Expected a model option value.")?;
                    if key == "reasoningEffort" {
                        selection.effort = value.into();
                    } else {
                        selection.model_options.insert(key.into(), value.into());
                    }
                }
            }
        } else {
            let settings = &self.state.options;
            selection = settings
                .project_setting(Some(project.id), "thread.model")
                .and_then(|value| serde_json::from_str::<Selection>(value).ok())
                .filter(|choice| !choice.model.trim().is_empty())
                .with_context(|| {
                    format!("Project {target} has no default model. Give the agent step a `model`.")
                })?;
            if self
                .state
                .exhausted_until
                .get(&selection.provider)
                .is_some_and(|until| *until > now())
                && let Some(fallback) = settings
                    .project_setting(None, "thread.fallback")
                    .and_then(|value| serde_json::from_str::<Selection>(value).ok())
                && !fallback.model.trim().is_empty()
                && self
                    .state
                    .exhausted_until
                    .get(&fallback.provider)
                    .is_none_or(|until| *until <= now())
            {
                selection = fallback;
            }
        }
        selection.permission = match info["runtimeMode"].as_str().unwrap_or("approval-required") {
            "approval-required" => Permission::Supervised,
            "auto-accept-edits" => Permission::AcceptEdits,
            "auto" => Permission::Auto,
            "full-access" => Permission::FullAccess,
            _ => bail!("Unknown agent runtime mode."),
        };
        selection.plan = info["interactionMode"] == "plan";
        selection.resolve_model(&self.state.providers);
        Ok(Thread {
            id: Id::new_v4(),
            project: Some(project.id),
            cwd: project.path,
            title,
            selection,
            side_chat: true,
            updated: now(),
            ..Default::default()
        })
    }

    pub(super) fn workflow_agent(
        &mut self,
        id: Id,
        name: &str,
        msg: &Value,
    ) -> Result<Option<Value>> {
        if let Some(step) = self
            .workflows
            .durable
            .run(id)?
            .steps
            .iter()
            .find(|s| s.name == name)
        {
            ensure!(step.kind == "agent", "Step {name} changed its kind.");
            if step.done {
                return Ok(Some(json!(step)));
            }
        }
        let mut info = msg["info"].clone();
        info["startedMs"] = json!(chrono::Utc::now().timestamp_millis());
        info["attempt"] = json!(
            self.workflows
                .durable
                .run(id)?
                .steps
                .iter()
                .find(|s| s.name == name)
                .map_or(1, |s| s.info["attempt"]
                    .as_u64()
                    .unwrap_or(1)
                    .saturating_add(1))
        );
        let thread = match self.workflow_thread(id, name, &info) {
            Ok(thread) => thread,
            Err(error) => {
                info["endedMs"] = json!(chrono::Utc::now().timestamp_millis());
                // Keep the failed launch in the run feed. No thread or turn has
                // been allocated yet, and Resume must retry this same step.
                self.workflows.change(|data| {
                    let run = data.run(id)?;
                    run.steps.retain(|step| step.name != name);
                    run.steps.push(WorkflowStep {
                        name: name.into(),
                        kind: "agent".into(),
                        started: now(),
                        ended: now(),
                        info,
                        ..Default::default()
                    });
                    Ok(())
                })?;
                return Err(error);
            }
        };
        let mut text = info["brief"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .context("Give this agent a brief.")?
            .to_string();
        if info["structured"] == true {
            text.push_str("\n\nReturn only JSON matching the following output schema.\n");
            text.push_str(&info["schema"].to_string());
        }
        let turn = Id::new_v4();
        info["threadId"] = json!(thread.id);
        info["turnId"] = json!(turn);
        let prompt = Prompt {
            readable_threads: Vec::new(),
            agent_origin: true,
            id: turn,
            text,
            files: vec![],
            selection: thread.selection.clone(),
        };
        self.validate(&thread, &prompt)?;
        self.workflows.change(|data| {
            let run = data.run(id)?;
            run.status = "waiting".into();
            run.wake = msg["timeout"].as_i64().map(|d| now().saturating_add(d));
            run.steps.retain(|step| step.name != name);
            run.steps.push(WorkflowStep {
                name: name.into(),
                kind: "agent".into(),
                started: now(),
                info,
                ..Default::default()
            });
            Ok(())
        })?;
        self.launch_turn(thread, prompt)?;
        Ok(None)
    }

    pub(super) fn stop_workflow_agents(&mut self, run_id: Option<Id>) {
        let turns = self
            .workflows
            .durable
            .runs
            .iter()
            .filter(|r| run_id.map_or(r.open(), |id| id == r.id))
            .filter_map(|r| r.steps.last().and_then(ids))
            .collect::<Vec<_>>();
        for (thread, turn) in turns {
            if self
                .runs
                .get(&thread)
                .is_some_and(|running| running.id == turn)
            {
                let _ = self.handle(Request::Interrupt(thread));
            }
        }
    }

    fn workflow_agent_result(&self, thread: Id, turn: Id, structured: bool) -> Result<Value> {
        let history = self.db.history(thread)?;
        let start = history
            .iter()
            .position(|m| m.id == turn)
            .context("This agent step did not start. Resume to retry.")?;
        let mut reply = None;
        for message in &history[start + 1..] {
            match message.role {
                Role::User if message.steered_turn != Some(turn) => break,
                Role::Error => bail!("{}", message.text),
                Role::Notice if message.text.contains("interrupt") => bail!("{}", message.text),
                Role::Assistant | Role::Plan => reply = Some(message.text.trim()),
                _ => {}
            }
        }
        let reply = reply
            .filter(|s| !s.is_empty())
            .context("Agent ended without a reply. Resume to retry.")?;
        let value = if structured {
            serde_json::from_str(
                reply
                    .trim_start_matches("```json")
                    .trim_end_matches("```")
                    .trim(),
            )
            .context("Agent returned invalid JSON.")?
        } else {
            json!(reply)
        };
        Ok(json!({"thread":thread,"value":value}))
    }

    pub(super) fn workflow_agent_updates(&mut self) -> Result<bool> {
        let jobs = self
            .workflows
            .durable
            .runs
            .iter()
            .filter(|r| r.status == "waiting")
            .filter_map(|r| {
                let step = r.steps.last()?;
                let (thread, turn) = ids(step)?;
                Some((
                    r.id,
                    thread,
                    turn,
                    step.info["structured"] == true,
                    r.wake.is_some_and(|t| t <= now()),
                ))
            })
            .collect::<Vec<_>>();
        let mut changed = false;
        for (id, thread, turn, structured, timed_out) in jobs {
            if self.runs.get(&thread).is_some_and(|r| r.id == turn) {
                if !timed_out {
                    continue;
                }
                self.handle(Request::Interrupt(thread))?;
                // The provider is still stopping. Its notice and checkpoint
                // must be durable before examining the workflow result.
                continue;
            }
            let result = self.workflow_agent_result(thread, turn, structured);
            self.workflows.change(|data| {
                let run = data.run(id)?;
                run.wake = None;
                run.updated = now();
                let step = run.steps.last_mut().context("Missing agent step")?;
                step.ended = now();
                step.info["endedMs"] = json!(chrono::Utc::now().timestamp_millis());
                match result {
                    Ok(value) => {
                        step.done = true;
                        step.value = value;
                        run.status = "queued".into();
                    }
                    Err(e) => {
                        run.reason = if timed_out {
                            "Agent step timed out.".into()
                        } else {
                            e.to_string()
                        };
                        run.status = "paused".into();
                    }
                }
                Ok(())
            })?;
            changed = true;
        }
        Ok(changed)
    }
}
