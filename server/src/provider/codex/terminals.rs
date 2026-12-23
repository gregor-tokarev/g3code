//! Keep the app-server while Codex owns live PTYs. A missing item/completed
//! alone is not evidence of a running command. Query the owning thread.
use super::*;
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    time::Duration,
};

#[derive(Default)]
pub(in crate::provider) struct Terminals {
    pub(in crate::provider) handoff: bool,
    pub(super) agents: agents::Agents,
    pending: HashMap<String, Command>,
}

struct Command {
    thread: String,
    turn: String,
    process: Option<String>,
    summary: Option<Box<str>>,
    command: String,
    agent: String,
    shown: bool,
}

impl Command {
    fn new(params: &Value, origin: &str) -> Self {
        Self {
            thread: s(&params["threadId"]).to_owned(),
            turn: s(&params["turnId"]).to_owned(),
            process: None,
            summary: None,
            command: String::new(),
            agent: origin.trim().to_owned(),
            shown: origin.is_empty(),
        }
    }

    async fn show(
        &self,
        session: &Session,
        key: &str,
        status: ActivityStatus,
        output: &str,
    ) -> Result<()> {
        if !self.shown {
            return Ok(());
        }
        let mut text = if self.agent.is_empty() {
            format!("$ {}", self.command)
        } else {
            format!("{} · $ {}", self.agent, self.command)
        };
        if !output.is_empty() {
            text.push('\n');
            text.extend(output.chars().take(12000));
        }
        session.tool(key, status, &text, self.summary.clone()).await
    }
}

fn key(thread: &str, id: &str) -> String {
    format!("command:{thread}:{id}")
}

impl Terminals {
    pub(super) fn tracked(&self, p: &Value) -> bool {
        let k = key(s(&p["threadId"]), s(&p["item"]["id"]));
        self.pending
            .get(&k)
            .is_some_and(|cmd| p["turnId"] == cmd.turn)
    }

    pub(super) async fn approved(
        &mut self,
        session: &Session,
        p: &Value,
        origin: &str,
        accepted: bool,
    ) -> Result<()> {
        let (Some(id), Some(action)) = (p["itemId"].as_str(), p["command"].as_str()) else {
            return Ok(());
        };
        let k = key(s(&p["threadId"]), id);
        let mut cmd = self
            .pending
            .remove(&k)
            .unwrap_or_else(|| Command::new(p, origin));
        cmd.command = action.to_owned();
        let mut caption = cmd.command.clone();
        if let Some(cwd) = p["cwd"].as_str().filter(|s| !s.is_empty()) {
            caption.push_str(" cwd ");
            caption.push_str(cwd);
        }
        cmd.summary = Some(caption.into_boxed_str());
        if accepted {
            cmd.show(session, &k, ActivityStatus::Pending, "").await?;
            self.pending.insert(k, cmd);
        } else {
            cmd.show(session, &k, ActivityStatus::Declined, "").await?;
        }
        Ok(())
    }

    pub(super) async fn item(
        &mut self,
        session: &Session,
        p: &Value,
        method: &str,
        origin: &str,
    ) -> Result<()> {
        let item = &p["item"];
        let k = key(s(&p["threadId"]), s(&item["id"]));
        let mut cmd = self
            .pending
            .remove(&k)
            .unwrap_or_else(|| Command::new(p, origin));
        if let Some(action) = item["command"].as_str().filter(|s| !s.is_empty()) {
            cmd.command = action.to_owned();
        }
        let output = s(&item["aggregatedOutput"]);
        let status = item_status(item, method);
        cmd.show(session, &k, status, output).await?;
        if status == ActivityStatus::Pending {
            if let Some(process) = item["processId"].as_str() {
                cmd.process = Some(process.to_owned());
            }
            self.pending.insert(k, cmd);
        } else if status == ActivityStatus::Completed
            && item["exitCode"] == 0
            && cmd.agent.is_empty()
        {
            session.created_pulls(&cmd.command, output).await;
        }
        Ok(())
    }

    // A timeout must not let the previous list response masquerade as a
    // fresh one, or turn a late RPC error into a failure of a new prompt.
    pub(super) fn late_status(&self, frame: &Value) -> bool {
        frame["method"].is_null()
            && frame["id"]
                .as_str()
                .is_some_and(|id| id.starts_with("terminals/"))
    }

    pub(super) async fn event(&mut self, session: &mut Session, frame: &Value) -> Result<()> {
        let method = s(&frame["method"]);
        let p = &frame["params"];
        if !method.is_empty() && !frame["id"].is_null() {
            cancel_request(session, &frame["id"], method).await?;
        } else if method == "item/completed"
            && p["item"]["type"] == "commandExecution"
            && self.tracked(p)
        {
            self.item(session, p, method, "").await?;
        }
        Ok(())
    }

    async fn reconcile(&mut self, session: &mut Session, thread: &str) -> Result<()> {
        let mut params = json!({"threadId":thread});
        let mut live = HashSet::new();
        let mut processes = HashSet::new();
        loop {
            let id = format!("terminals/{}", Id::new_v4());
            session.send(json!({"jsonrpc":"2.0","id":id,"method":"thread/backgroundTerminals/list","params":params})).await?;
            let page = loop {
                let frame = session.read_frame().await?;
                if frame["id"] == id && frame["method"].is_null() {
                    break Session::check_frame(frame)?;
                }
                self.event(session, &frame).await?;
            };
            let result = &page["result"];
            for terminal in result["data"].as_array().context("No terminal list")? {
                live.insert(key(thread, s(&terminal["itemId"])));
                if let Some(process) = terminal["processId"].as_str() {
                    processes.insert(process.to_owned());
                }
            }
            let Some(cursor) = result["nextCursor"].as_str() else {
                break;
            };
            params["cursor"] = json!(cursor);
        }
        let mut missing = Vec::new();
        for (k, cmd) in &mut self.pending {
            if cmd.thread != thread {
                continue;
            }
            // A helper normally has just its agent card. Surface a separate
            // row only when a command survives that helper's final reply.
            let already_shown = cmd.shown;
            cmd.shown = true;
            if !live.contains(k)
                && !cmd
                    .process
                    .as_ref()
                    .is_some_and(|id| processes.contains(id))
            {
                cmd.show(
                    session,
                    k,
                    ActivityStatus::Failed,
                    "Codex no longer lists this command and did not report its exit status.",
                )
                .await?;
                missing.push(k.clone());
            } else if !already_shown {
                cmd.show(session, k, ActivityStatus::Pending, "").await?;
            }
        }
        for k in missing {
            self.pending.remove(&k);
        }
        Ok(())
    }

    async fn refresh(&mut self, session: &mut Session) -> Result<()> {
        let threads: BTreeSet<_> = self
            .pending
            .values()
            .map(|cmd| cmd.thread.clone())
            .collect();
        for thread in threads {
            self.reconcile(session, &thread).await?;
        }
        Ok(())
    }

    pub(in crate::provider) async fn finish(
        &mut self,
        session: &mut Session,
        unattended: bool,
        before: Option<&Arc<crate::checkpoints::Snapshot>>,
        queued: &tokio::sync::Notify,
    ) -> Result<()> {
        let mut replied = false;
        let mut failures = 0;
        while let Some(cmd) = self.pending.values().next() {
            session.allow_suggestion = false;
            session.interrupt = Some(json!({"jsonrpc":"2.0","id":91,
                "method":"thread/backgroundTerminals/clean", "params":{"threadId":cmd.thread}}));
            let check = tokio::time::timeout(Duration::from_secs(10), self.refresh(session)).await;
            if matches!(check, Ok(Ok(()))) {
                failures = 0;
            } else {
                failures += 1;
                if failures >= 3 {
                    session.stop().await;
                    session.notice("G3 couldn't check Codex background commands after three attempts. The session was stopped. Check the command output before retrying.").await?;
                    return Ok(());
                }
            }
            if self.pending.is_empty() {
                break;
            }
            if unattended {
                session.stop().await;
                session
                    .notice("Background commands stopped when this automated run finished.")
                    .await?;
                break;
            }
            if !replied && failures == 0 {
                if let Some(snapshot) = before.cloned()
                    && let Some(patch) = snapshot.finish().await
                {
                    session.emit(Update::Checkpoint(patch)).await?;
                }
                if !session.thread.background_edits {
                    session.notice("A Codex command continued after the reply. File review can include other edits. Rewind is available for messages only.").await?;
                }
                session.emit(Update::Background(true)).await?;
                replied = true;
            }
            let refresh =
                tokio::time::sleep(Duration::from_secs(if failures == 0 { 10 } else { 2 }));
            tokio::pin!(refresh);
            while !self.pending.is_empty() {
                tokio::select! {
                    biased;
                    _ = queued.notified(), if replied => {
                        if !session.claim_followup().await? {
                            continue;
                        }
                        self.handoff = true;
                        return Ok(());
                    }
                    _ = &mut refresh => break,
                    frame = session.read_frame() => self.event(session, &frame?).await?,
                }
            }
        }
        Ok(())
    }
}
