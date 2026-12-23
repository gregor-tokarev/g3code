//! A result can finish the foreground reply while Claude still owns a
//! background command or agent. Keep reading the same stream until it settles.
use super::*;
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub(in crate::provider) struct Tasks {
    pub(in crate::provider) handoff: bool,
    pending: HashMap<String, String>,
    listed: HashSet<String>,
    commands: HashSet<String>,
    finished: bool,
}

impl Tasks {
    pub(in crate::provider) fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    pub(super) fn drain(&self) -> bool {
        !self.is_empty() || self.finished
    }

    pub(super) fn can_settle(&self, interactive: bool) -> bool {
        self.is_empty() || !interactive && !self.has_agents()
    }

    pub(super) fn has_agents(&self) -> bool {
        self.pending.keys().any(|id| !self.commands.contains(id))
    }

    async fn start(&mut self, session: &Session, task: &Value) -> Result<()> {
        let id = s(&task["task_id"]);
        if id.is_empty() {
            return Ok(());
        }
        if matches!(s(&task["task_type"]), "local_bash" | "local_monitor") {
            self.commands.insert(id.to_owned());
        }
        if self.pending.contains_key(id) {
            return Ok(());
        }
        let description = s(&task["description"]).trim();
        let label = if description.is_empty() {
            "Background task".to_owned()
        } else {
            format!(
                "Background · {}",
                description.chars().take(240).collect::<String>()
            )
        };
        self.pending.insert(id.to_owned(), label.clone());
        session
            .tool(
                &format!("background:{id}"),
                ActivityStatus::Pending,
                &label,
                None,
            )
            .await
    }

    async fn finish(&mut self, session: &Session, id: &str, event: &Value) -> Result<()> {
        let Some(mut label) = self.pending.remove(id) else {
            return Ok(());
        };
        let status = match s(&event["status"]) {
            "failed" | "stopped" | "cancelled" => ActivityStatus::Failed,
            _ => ActivityStatus::Completed,
        };
        let summary = s(&event["summary"]).trim();
        if !summary.is_empty() {
            label.push('\n');
            label.extend(summary.chars().take(4096));
        }
        self.commands.remove(id);
        self.finished = true;
        session
            .tool(&format!("background:{id}"), status, &label, None)
            .await
    }

    pub(super) async fn update(&mut self, session: &Session, event: &Value) -> Result<()> {
        let id = s(&event["task_id"]);
        match s(&event["subtype"]) {
            "task_started" if event["is_backgrounded"] != false => {
                self.start(session, event).await?
            }
            "task_notification" => {
                self.listed.remove(id);
                self.finish(session, id, event).await?;
            }
            "background_tasks_changed" => {
                let Some(tasks) = event["tasks"].as_array() else {
                    return Ok(());
                };
                let mut previous = std::mem::take(&mut self.listed);
                for task in tasks {
                    let id = s(&task["task_id"]);
                    previous.remove(id);
                    self.listed.insert(id.to_owned());
                    self.start(session, task).await?;
                }
                // This roster can omit agents reported only by task_started.
                for id in previous {
                    self.finish(session, &id, &Value::Null).await?;
                }
            }
            _ => {}
        }
        Ok(())
    }
}
