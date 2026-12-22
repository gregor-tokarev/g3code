//! The extra selections and forced workspace belong to a single draft.
//! Returning to one model reveals the original checkout, even for a draft
//! that was opened in a linked worktree.
use super::*;
use g3_server::transport::pairing::Scope;

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Choices {
    pub selections: Vec<Selection>,
    pub plan: WorktreePlan,
}

pub(super) fn same_model(a: &Selection, b: &Selection) -> bool {
    a.provider == b.provider && a.model == b.model
}

impl Choices {
    pub(super) fn update(&mut self, active: &Selection) {
        for choice in &mut self.selections {
            if same_model(choice, active) {
                choice.clone_from(active);
            }
            choice.permission.clone_from(&active.permission);
            choice.plan = active.plan;
        }
    }

    pub(super) fn label(&self, ws: &Workspace, full: bool) -> String {
        let mut names = self
            .selections
            .iter()
            .take(if full { usize::MAX } else { 2 })
            .map(|s| ws.composer_model_label(s))
            .collect::<Vec<_>>()
            .join(", ");
        if !full && self.selections.len() > 2 {
            names.push_str(&format!(", {} more", self.selections.len() - 2));
        }
        names
    }
}

impl Workspace {
    pub(super) fn has_multiple_models(&self) -> bool {
        self.selected
            .is_some_and(|id| self.multiple_models.contains_key(&id))
    }

    pub(super) fn draft_worktree_plan<'a>(
        &'a self,
        t: &'a api::Thread,
    ) -> Option<&'a WorktreePlan> {
        self.multiple_models
            .get(&t.id)
            .map(|m| &m.plan)
            .or(t.planned_worktree.as_ref())
    }

    pub(super) fn toggle_draft_model(&mut self, mut choice: Selection) {
        let Some(thread) = self.current().filter(|t| t.unsent && !t.side_chat) else {
            return;
        };
        let id = thread.id;
        if !self.state.multiple_models
            || self
                .state
                .client_scopes
                .as_ref()
                .is_some_and(|s| !s.contains(&Scope::Git) || !s.contains(&Scope::Operate))
        {
            self.toast = Some(
                "Starting multiple models requires an updated server with Git and thread access."
                    .into(),
            );
            return;
        }
        let mut list = self
            .multiple_models
            .get(&id)
            .cloned()
            .unwrap_or_else(|| Choices {
                plan: thread
                    .planned_worktree
                    .clone()
                    .or_else(|| self.parked_worktrees.get(&id).cloned())
                    .unwrap_or_else(|| {
                        // Forcing the view to New worktree keeps Current checkout's
                        // local starting point until the user explicitly changes it.
                        let mut plan = WorktreePlan {
                            start_ref: None,
                            start_remote: None,
                            from_remote: false,
                        };
                        let branch = &self.status.branch;
                        if !branch.is_empty()
                            && !matches!(branch.as_str(), "HEAD" | "HEAD (no branch)")
                        {
                            plan.start_ref = Some(branch.clone());
                        }
                        plan
                    }),
                selections: vec![self.selection.clone()],
            });
        choice.permission.clone_from(&self.selection.permission);
        choice.plan = self.selection.plan;
        if let Some(index) = list.selections.iter().position(|s| same_model(s, &choice)) {
            list.selections.remove(index);
        } else {
            list.selections.push(choice);
        }
        if let Some(first) = list.selections.first()
            && !same_model(first, &self.selection)
        {
            self.apply_selection(
                None,
                Selection {
                    plan: self.selection.plan,
                    permission: self.selection.permission.clone(),
                    ..first.clone()
                },
            );
        }
        if list.selections.len() > 1 {
            self.multiple_models.insert(id, list);
        } else {
            self.multiple_models.remove(&id);
        }
    }

    pub(super) fn prepare_model_batch(
        &mut self,
        choices: &Choices,
        text: &str,
        files: &[PathBuf],
        manual: Option<WorktreeRequest>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Request> {
        let thread = self.current()?;
        let id = thread.id;
        let Some(project) = thread.project.filter(|_| {
            thread.unsent
                && !thread.side_chat
                && !self.status.branch.is_empty()
                && !matches!(self.draft_branch(thread), "" | "HEAD" | "HEAD (no branch)")
        }) else {
            self.toast = Some(
                "Choose a base branch in a new Git thread. Each model starts in its own worktree."
                    .into(),
            );
            return None;
        };
        if !self.state.multiple_models
            || !self.writable_host()
            || self
                .state
                .client_scopes
                .as_ref()
                .is_some_and(|s| !s.contains(&Scope::Git))
        {
            self.toast =
                Some("This machine needs worktree support and permission to use Git.".into());
            return None;
        }
        let group = thread.group.clone();
        let mut selections = choices.selections.clone();
        for selection in &mut selections {
            if !self.provider_enabled(&selection.provider)
                || !self.state.providers.iter().any(|p| {
                    p.name == selection.provider
                        && p.available_for_batch()
                        && (matches!(selection.model.as_str(), "" | "default")
                            || p.models.contains(&selection.model)
                            || self.has_catalog_model(p, &selection.model))
                })
            {
                self.toast = Some(format!(
                    "Provider for {} is unavailable. Review the selected models.",
                    self.composer_model_label(selection)
                ));
                return None;
            }
            selection.permission.clone_from(&self.selection.permission);
            selection.plan = self.selection.plan;
        }
        if !self.guard_document(id, window, cx) {
            return None;
        }
        let worktree = match manual
            .map(Ok)
            .unwrap_or_else(|| self.prepare_draft_worktree(cx))
        {
            Ok(request) => request,
            Err(reason) => {
                self.show_menu(Menu::Field(Field::Worktree), window, cx);
                self.toast = Some(reason);
                return None;
            }
        };
        let batch = ModelBatch {
            readable_threads: self.readable_threads(id, cx),
            project,
            group,
            worktree,
            selections,
            text: text.into(),
            files: files.to_vec(),
            draft_files: self.attachments.get(&id).cloned().unwrap_or_default(),
        };
        Some(Request::SubmitModels(id, Box::new(batch)))
    }

    pub(super) fn finish_model_batch(
        &mut self,
        id: Id,
        submitted: &Choices,
        text: &str,
        files: &[PathBuf],
        event: &mut api::Event,
        cx: &mut Context<Self>,
    ) {
        let (retry, error) = match event {
            api::Event::SubmittedModels { failed } => {
                let count = submitted.selections.len().saturating_sub(failed.len());
                let noun = if count == 1 { "thread" } else { "threads" };
                let label = if count == 0 {
                    "No threads started".to_string()
                } else {
                    format!("Started {count} {noun} in background")
                };
                if failed.is_empty() {
                    self.temporary_notice(label, cx);
                    return;
                }
                let mut retry = submitted.clone();
                retry.selections = failed
                    .iter()
                    .filter_map(|(index, _)| submitted.selections.get(*index).cloned())
                    .collect();
                let model = retry
                    .selections
                    .first()
                    .map(|s| self.composer_model_label(s))
                    .unwrap_or_default();
                let message =
                    if failed.len() > 1 && failed.iter().all(|(_, err)| *err == failed[0].1) {
                        format!("{label}. {}", failed[0].1)
                    } else {
                        format!("{label}. {model} failed. {}", failed[0].1)
                    };
                (retry, message)
            }
            api::Event::Error(error) => (submitted.clone(), error.clone()),
            _ => return,
        };
        // A user may have started typing or changed models while Git ran.
        // Never merge an old prompt into the next message or send it twice.
        if self.multiple_models.get(&id) == Some(submitted)
            && self
                .drafts
                .get(&id)
                .is_none_or(|draft| draft.text.is_empty())
            && self.attachments.get(&id).is_none_or(Vec::is_empty)
            && !self.replies.contains_key(&id)
            && !retry.selections.is_empty()
        {
            if self.selected == Some(id) {
                self.apply_selection(None, retry.selections[0].clone());
            } else {
                self.remember_window_model(Some(id), &retry.selections[0]);
            }
            self.multiple_models.insert(id, retry);
            // Let the normal failed submission handler restore the prompt.
            *event = api::Event::Error(error);
        } else {
            let selection = retry
                .selections
                .first()
                .unwrap_or(&submitted.selections[0])
                .clone();
            let prompt = api::Prompt {
                id: Id::new_v4(),
                readable_threads: Vec::new(),
                agent_origin: false,
                text: text.into(),
                files: files.to_vec(),
                selection,
            };
            match self.client.send(Request::Stash(id, prompt)) {
                Ok(serial) => {
                    self.submissions.insert(
                        serial,
                        (
                            id,
                            text.to_string(),
                            files.to_vec(),
                            actions::AfterSend::Backup(error),
                        ),
                    );
                }
                Err(e) => self.keep_failed_prompt(id, text, files, &e.to_string()),
            }
            *event = api::Event::Ok;
        }
    }

    pub(super) fn keep_failed_prompt(
        &mut self,
        id: Id,
        text: &str,
        files: &[PathBuf],
        error: &str,
    ) {
        self.recovery
            .push(serde_json::json!({"thread":id,"draft":text,"files":files}).to_string());
        self.toast = Some(format!(
            "Could not stash the failed prompt ({error}). Copy unsaved work from the command palette before quitting."
        ));
    }
}
