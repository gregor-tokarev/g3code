use super::*;
use std::time::Duration;

pub(super) enum Start {
    Finished,
    Normal,
    Goal(Option<String>),
}

impl Session {
    pub(super) fn command(&self) -> Option<ProviderCommand<'_>> {
        ProviderCommand::parse(&self.prompt.text, &self.prompt.files)
    }

    // Only call before issuing turn/start. Once a turn is running, all
    // replies and server requests must pass through the streaming loop.
    async fn idle_rpc(
        &mut self,
        terminals: &mut Terminals,
        method: &str,
        params: Value,
    ) -> Result<Value> {
        self.call(10, method, params).await?;
        tokio::time::timeout(Duration::from_secs(60), async {
            loop {
                let frame = self.read_frame().await?;
                if frame["id"] == 10 && frame["method"].is_null() {
                    return Ok(Session::check_frame(frame)?["result"].clone());
                }
                // A command from a previous turn can finish during this RPC.
                terminals.event(self, &frame).await?;
            }
        })
        .await
        .with_context(|| format!("Codex timed out while waiting for {method}"))?
    }

    pub(super) async fn record_goal(&mut self, goal: &Value) -> Result<()> {
        let next = serde_json::from_value::<Option<Box<ThreadGoal>>>(goal.clone())
            .context("Unexpected goal state from Codex")?;
        self.set_goal(next).await
    }

    pub(super) fn goal_status(&self) -> Option<GoalStatus> {
        self.thread.goal.as_ref().map(|goal| goal.status)
    }

    pub(super) async fn prepare_goal(
        &mut self,
        thread_id: &str,
        terminals: &mut Terminals,
    ) -> Result<Start> {
        if self.command().is_none() && self.thread.goal.is_none() {
            return Ok(Start::Normal);
        }
        let known_paused = self.goal_status() == Some(GoalStatus::Paused);
        let current = self
            .idle_rpc(terminals, "thread/goal/get", json!({"threadId":thread_id}))
            .await?;
        self.record_goal(&current["goal"]).await?;
        let command = self.command();
        if command.is_none() {
            // Stop kills the short-lived app-server process. Reconcile its
            // last saved status before accepting any ordinary follow-up.
            if known_paused && self.goal_status() == Some(GoalStatus::Active) {
                self.pause_goal(thread_id, "automatic", terminals).await?;
            }
            return Ok(Start::Normal);
        }
        if !matches!(command, Some(ProviderCommand::Set(_))) && self.thread.goal.is_none() {
            self.part("goal", Role::Assistant, "No goal is set.", false)
                .await?;
            return Ok(Start::Finished);
        }
        match command {
            Some(ProviderCommand::Show) => {
                if let Some(goal) = self.thread.goal.as_ref() {
                    let status = match goal.status {
                        GoalStatus::Active => "active",
                        GoalStatus::Paused => "paused",
                        GoalStatus::Blocked => "blocked",
                        GoalStatus::Complete => "complete",
                        GoalStatus::UsageLimited => "usage limited",
                        GoalStatus::BudgetLimited => "budget limited",
                    };
                    self.part(
                        "goal",
                        Role::Assistant,
                        &format!("Goal {status}: {}", goal.objective),
                        false,
                    )
                    .await?;
                }
            }
            Some(ProviderCommand::Pause) => self.pause_goal(thread_id, "user", terminals).await?,
            Some(ProviderCommand::Clear) => self.clear_goal(thread_id, terminals).await?,
            Some(ProviderCommand::Resume) => return Ok(Start::Goal(None)),
            Some(ProviderCommand::Set(objective)) => {
                let objective = objective.to_owned();
                if self.thread.goal.is_some() {
                    self.clear_goal(thread_id, terminals).await?;
                }
                // Start the first turn ourselves before letting Codex run
                // autonomously. Otherwise it may race to start a second turn.
                let result = self
                    .idle_rpc(
                        terminals,
                        "thread/goal/set",
                        json!({
                            "threadId":thread_id, "objective":objective,
                            "status":"paused", "origin":"user"
                        }),
                    )
                    .await?;
                self.record_goal(&result["goal"]).await?;
                return Ok(Start::Goal(Some(objective)));
            }
            _ => unreachable!("feedback routes before thread start"),
        }
        Ok(Start::Finished)
    }

    pub(super) async fn clear_goal(
        &mut self,
        thread_id: &str,
        terminals: &mut Terminals,
    ) -> Result<()> {
        self.idle_rpc(
            terminals,
            "thread/goal/clear",
            json!({"threadId":thread_id,"origin":"user"}),
        )
        .await?;
        self.record_goal(&Value::Null).await
    }

    async fn pause_goal(
        &mut self,
        thread_id: &str,
        origin: &str,
        terminals: &mut Terminals,
    ) -> Result<()> {
        let reply = self
            .idle_rpc(
                terminals,
                "thread/goal/set",
                json!({
                    "threadId":thread_id, "status":"paused", "origin":origin
                }),
            )
            .await?;
        self.record_goal(&reply["goal"]).await
    }

    pub(super) async fn feedback(&mut self, terminals: &mut Terminals) -> Result<()> {
        let thread = self
            .previous()
            .context("Start a Codex thread first.")?
            .to_owned();
        let Some(ProviderCommand::Feedback(reason)) = self.command() else {
            bail!("Missing feedback command");
        };
        let mut params = json!({"threadId":thread, "classification":"bug", "includeLogs":true});
        if !reason.is_empty() {
            params["reason"] = json!(reason);
        }
        // A queued prompt, saved draft or scheduled action cannot by itself
        // authorize sending private thread contents and diagnostic logs.
        let answer = self
            .ask(
                "Send this thread and Codex logs to OpenAI?".into(),
                vec!["Cancel".into(), "Send feedback".into()],
            )
            .await?;
        if answer != "Send feedback" {
            return self
                .part("feedback", Role::Notice, "Feedback cancelled", false)
                .await;
        }
        let result = self.idle_rpc(terminals, "feedback/upload", params).await?;
        let id = result["threadId"]
            .as_str()
            .context("Codex returned no feedback ID")?;
        self.part(
            "feedback",
            Role::Assistant,
            &format!("Feedback sent to OpenAI.\n\nThread ID: `{id}`"),
            false,
        )
        .await
    }
}
