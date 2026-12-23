// The app-server multiplexes native agents over the parent's connection.
// Show one activity per child. Never replay its content as a parent message.
use super::*;
use std::collections::{BTreeSet, HashMap};

#[derive(Default)]
pub(super) struct Agents(HashMap<String, Agent>);

#[derive(Default)]
struct Agent {
    name: String,
    turn: Option<String>,
    prompt: String,
    answer: String,
    state: Option<(ActivityStatus, &'static str)>,
    requested_name: bool,
    idle: bool,
}

impl Agent {
    fn working(&self) -> bool {
        matches!(self.state, Some((ActivityStatus::Pending, _)))
    }

    fn name(&self, id: &str) -> String {
        if self.name.is_empty() {
            format!(
                "Agent {}",
                &id[id.ceil_char_boundary(id.len().saturating_sub(8))..]
            )
        } else {
            format!("Agent {}", self.name)
        }
    }

    async fn show(&mut self, session: &mut Session, id: &str, state: &str) -> Result<()> {
        self.idle = false;
        self.state = Some(match state {
            "errored" | "failed" | "notFound" => (ActivityStatus::Failed, "failed"),
            "interrupted" => (ActivityStatus::Failed, "interrupted"),
            "completed" => (ActivityStatus::Completed, "completed"),
            "shutdown" => (ActivityStatus::Completed, "closed"),
            "pendingInit" => (ActivityStatus::Pending, "starting"),
            "started" | "running" => (ActivityStatus::Pending, "working"),
            _ => return Ok(()),
        });
        self.publish(session, id).await?;
        if !self.requested_name && self.name.is_empty() && self.working() {
            self.requested_name = true;
            read_thread(session, id, "name").await?;
        }
        Ok(())
    }

    async fn publish(&self, session: &Session, id: &str) -> Result<()> {
        let Some((status, label)) = self.state else {
            return Ok(());
        };
        let mut text = format!("{} · {label}", self.name(id));
        for line in [&self.prompt, &self.answer]
            .into_iter()
            .filter(|s| !s.is_empty())
        {
            text.push('\n');
            text.push_str(line);
        }
        session
            .tool(&format!("agent:{id}"), status, &text, None)
            .await
    }
}

// Older Codex builds omit the child thread/started event. Query only the
// metadata of a known child, without loading its conversation into the parent.
async fn read_thread(session: &mut Session, id: &str, purpose: &str) -> Result<()> {
    session
        .send(
            json!({"jsonrpc":"2.0", "id":format!("agent/{purpose}/{id}"),
        "method":"thread/read", "params":{"threadId":id,"includeTurns":false}}),
        )
        .await
}

impl Agents {
    pub(super) fn working(&self) -> bool {
        self.0.values().any(Agent::working)
    }

    pub(super) fn interrupt(&self) -> Option<Value> {
        self.0.iter().find_map(|(id, agent)| {
            if !agent.working() {
                return None;
            }
            let turn = agent.turn.as_ref()?;
            Some(json!({"jsonrpc":"2.0","id":91,"method":"turn/interrupt",
                "params":{"threadId":id,"turnId":turn}}))
        })
    }

    pub(super) fn origin(&self, p: &Value) -> Option<String> {
        let id = p["threadId"].as_str()?;
        let agent = self.0.get(id)?;
        if !agent.working()
            || agent
                .turn
                .as_deref()
                .zip(p["turnId"].as_str())
                .is_some_and(|(a, b)| a != b)
        {
            return None;
        }
        Some(format!("{}\n", agent.name(id)))
    }

    pub(super) async fn refresh(&self, session: &mut Session) -> Result<()> {
        for (id, agent) in &self.0 {
            if agent.working() {
                read_thread(session, id, "status").await?;
            }
        }
        Ok(())
    }

    pub(super) async fn metadata(
        &mut self,
        session: &mut Session,
        request: &str,
        thread: &Value,
    ) -> Result<()> {
        let Some((purpose, id)) = request.split_once('/') else {
            return Ok(());
        };
        let Some(agent) = self.0.get_mut(id) else {
            return Ok(());
        };
        // Failure to fetch a nickname is not a failure of the parent turn.
        if thread["id"] != id {
            return Ok(());
        }
        if agent.name.is_empty()
            && let Some(name) = thread["agentNickname"].as_str().filter(|s| !s.is_empty())
        {
            agent.name = name.to_owned();
            agent.publish(session, id).await?;
        }
        if purpose == "status" && agent.working() {
            // An idle notification can precede turn/completed. Only settle a
            // missing terminal event after two quiet metadata reads.
            match s(&thread["status"]["type"]) {
                "idle" if agent.idle => agent.show(session, id, "completed").await?,
                "idle" => agent.idle = true,
                "systemError" | "notLoaded" => agent.show(session, id, "failed").await?,
                _ => agent.idle = false,
            }
        }
        Ok(())
    }

    pub(super) async fn event(
        &mut self,
        session: &mut Session,
        root: &str,
        method: &str,
        p: &Value,
    ) -> Result<()> {
        if method == "thread/started" {
            let thread = &p["thread"];
            let source = &thread["source"]["subAgent"]["thread_spawn"];
            let parent = thread["parentThreadId"]
                .as_str()
                .unwrap_or_else(|| s(&source["parent_thread_id"]));
            let id = s(&thread["id"]);
            if id.is_empty() || id == root || (parent != root && !self.0.contains_key(parent)) {
                return Ok(());
            }
            let agent = self.0.entry(id.to_owned()).or_default();
            if agent.name.is_empty()
                && let Some(name) = thread["agentNickname"]
                    .as_str()
                    .or_else(|| source["agent_nickname"].as_str())
            {
                agent.name = name.to_owned();
            }
            // Loading an old thread (e.g. to send it a note) starts no turn.
            if thread["status"]["type"] == "active" {
                return agent.show(session, id, "running").await;
            }
            return agent.publish(session, id).await;
        }
        let id = s(&p["threadId"]);
        let Some(agent) = self.0.get_mut(id) else {
            return Ok(());
        };
        let turn = p["turn"]["id"].as_str().or_else(|| p["turnId"].as_str());
        if method == "turn/started" {
            agent.turn = turn.map(str::to_owned);
            agent.answer.clear();
            return agent.show(session, id, "running").await;
        }
        if !agent.working() || turn.zip(agent.turn.as_deref()).is_some_and(|(a, b)| a != b) {
            return Ok(());
        }
        match method {
            "thread/closed" => agent.show(session, id, "shutdown").await,
            "thread/status/changed"
                if matches!(s(&p["status"]["type"]), "systemError" | "notLoaded") =>
            {
                agent.show(session, id, "failed").await
            }
            "item/completed" if p["item"]["type"] == "agentMessage" => {
                agent.answer = s(&p["item"]["text"]).chars().take(12000).collect();
                agent.show(session, id, "running").await
            }
            "item/started" | "item/completed"
                if matches!(
                    s(&p["item"]["type"]),
                    "subAgentActivity" | "collabAgentToolCall"
                ) =>
            {
                self.item(session, root, &p["item"]).await
            }
            "turn/completed" => {
                if let Some(message) = p["turn"]["error"]["message"].as_str() {
                    agent.answer = message.chars().take(12000).collect();
                }
                agent.show(session, id, s(&p["turn"]["status"])).await
            }
            _ => Ok(()),
        }
    }

    pub(super) async fn item(
        &mut self,
        session: &mut Session,
        root: &str,
        item: &Value,
    ) -> Result<()> {
        if item["type"] == "subAgentActivity" {
            let id = s(&item["agentThreadId"]);
            if !id.is_empty() && id != root {
                let agent = self.0.entry(id.to_owned()).or_default();
                if let Some(path) = item["agentPath"].as_str().filter(|s| !s.is_empty()) {
                    agent.name = path.to_owned();
                }
                // An interaction can be a note to a finished agent. Only a
                // start or a live turn is evidence that we need to wait.
                if item["kind"] != "interacted" {
                    agent.show(session, id, s(&item["kind"])).await?;
                }
            }
            return Ok(());
        }
        if item["senderThreadId"]
            .as_str()
            .is_some_and(|id| id != root && !self.0.contains_key(id))
        {
            return Ok(());
        }
        let ids = item["receiverThreadIds"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .chain(
                item["agentsStates"]
                    .as_object()
                    .into_iter()
                    .flat_map(|map| map.keys().map(String::as_str)),
            )
            .collect::<BTreeSet<_>>();
        if ids.is_empty() && item["status"] == "failed" {
            session
                .tool(
                    s(&item["id"]),
                    ActivityStatus::Failed,
                    &format!("Agent · {}", s(&item["tool"])),
                    None,
                )
                .await?;
        }
        let tool = s(&item["tool"]);
        for id in ids.into_iter().filter(|id| !id.is_empty() && *id != root) {
            let agent = self.0.entry(id.to_owned()).or_default();
            if tool == "sendMessage" {
                continue;
            }
            if tool == "spawnAgent" {
                agent.prompt = s(&item["prompt"]).chars().take(2000).collect();
            }
            let state = &item["agentsStates"][id];
            if let Some(message) = state["message"].as_str() {
                agent.answer = message.chars().take(12000).collect();
            }
            // Older Codex reports the agent's *previous* state on close.
            // A successful close is final even when that state was running.
            if item["status"] == "completed" && tool == "closeAgent" {
                agent.show(session, id, "shutdown").await?;
            } else if let Some(status) = state["status"].as_str() {
                agent.show(session, id, status).await?;
            } else {
                match (s(&item["status"]), tool) {
                    ("completed", "interruptAgent") => {
                        agent.show(session, id, "interrupted").await?
                    }
                    ("failed" | "interrupted", "spawnAgent") => {
                        agent.show(session, id, "failed").await?
                    }
                    ("completed", "spawnAgent" | "followupTask" | "sendInput")
                        if !agent.working() =>
                    {
                        agent.turn = None;
                        agent.show(session, id, "pendingInit").await?;
                    }
                    _ => (),
                }
            }
        }
        Ok(())
    }
}
