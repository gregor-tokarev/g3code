//! Reconnect can recover a draft, but cannot infer from a broken socket
//! whether the provider already started working on a submitted message.
use super::*;

impl Workspace {
    pub(super) fn resume_ssh_drafts(&mut self) {
        for id in self.drafts.keys().copied().collect::<Vec<_>>() {
            self.save_draft_for(id);
        }
        for id in self.uncertain.keys().copied().collect::<Vec<_>>() {
            self.recover_local_work(
                id,
                serde_json::json!({
                    "thread": id, "unacknowledged": self.uncertain[&id]
                }),
            );
            // apply_snapshot already requested the selected history.
            if Some(id) != self.selected && self.state.threads.iter().any(|t| t.id == id) {
                self.request(Request::History(id));
            }
        }
    }

    pub(super) fn reconcile_ssh_sends(&mut self, id: Id, messages: &[api::Message]) {
        let Some(pending) = self.uncertain.remove(&id) else {
            return;
        };
        for entry in pending {
            let edit = entry.get("queuedEdit");
            let Ok(mut prompt) =
                serde_json::from_value::<api::Prompt>(edit.unwrap_or(&entry).clone())
            else {
                continue;
            };
            let Some(thread) = self.state.threads.iter().find(|t| t.id == id) else {
                continue;
            };
            // Only a new matching user message could confirm this submission.
            // An older "continue" is not a receipt for a later one.
            let start = if edit.is_some() {
                0
            } else if let Some(previous) = entry["previousTurn"]
                .as_str()
                .and_then(|s| s.parse::<Id>().ok())
            {
                messages
                    .iter()
                    .position(|m| m.id == previous)
                    .map_or(messages.len(), |i| i + 1)
            } else {
                0
            };
            let same = |p: &api::Prompt| p.text == prompt.text && p.files == prompt.files;
            if messages[start..].iter().any(|m| {
                matches!(m.role, api::Role::User)
                    && m.text == prompt.text
                    && m.files == prompt.files
                    && (edit.is_none() || m.id == prompt.id)
            }) || thread.queue.iter().any(same)
                || self.state.stash.iter().any(|p| same(&p.prompt))
                || thread.draft == prompt.text && thread.draft_files == prompt.files
            {
                continue;
            }
            if edit.is_none() {
                prompt.selection = thread.selection.clone();
            }
            // Stash is never executed automatically. A later send must
            // independently resolve any references and their permissions.
            prompt.readable_threads.clear();
            let text = prompt.text.clone();
            let files = prompt.files.clone();
            match self.client.send(Request::Stash(id, prompt)) {
                Ok(serial) => {
                    self.submissions.insert(
                        serial,
                        (
                            id,
                            text,
                            files,
                            actions::AfterSend::Backup(
                                "SSH disconnected. This message may already have been sent.".into(),
                            ),
                        ),
                    );
                }
                Err(error) => self.keep_failed_prompt(id, &text, &files, &error.to_string()),
            }
        }
    }
}
