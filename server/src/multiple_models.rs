//! Start a separate conversation for each selected model. Use the same setup,
//! cancellation, project actions and ownership tracking as single-model sends.
use super::*;
use std::collections::HashSet;

impl Provider {
    pub fn available_for_batch(&self) -> bool {
        // ACP has no independent account probe. It authenticates on startup.
        self.installed
            && self.health.probe_exit.is_none()
            && (!matches!(self.driver_name(), "Claude" | "Codex" | "Pi") || self.ready)
    }
}

impl Engine {
    fn claim_batch(
        &mut self,
        id: Id,
        batch: &ModelBatch,
        expected: Option<PathBuf>,
    ) -> Result<WorktreePlan> {
        let mut draft = self.thread(id)?.clone();
        let WorktreeRequest::Create {
            cwd,
            start_ref,
            start_remote,
            from_remote,
            base_branch,
            ..
        } = &batch.worktree
        else {
            anyhow::bail!("Choose a base branch for these worktrees.");
        };
        ensure!(
            draft.unsent
                && !draft.side_chat
                && draft.delegation.is_none()
                && !draft.has_live_provider()
                && draft.queue.is_empty()
                && draft.project == Some(batch.project)
                && draft.cwd == *cwd
                && expected.as_ref().is_none_or(|path| path == cwd)
                && (!draft.draft.trim().is_empty() || !draft.draft_files.is_empty())
                && draft.group == batch.group
                && draft.draft == batch.text
                && draft.draft_files == batch.draft_files,
            "The draft changed. Check it before starting multiple models."
        );
        ensure!(
            !start_ref.as_ref().unwrap_or(base_branch).is_empty(),
            "Choose a base branch for these worktrees."
        );
        ensure!(
            side_links(&batch.text).next().is_none(),
            "Side chats belong to the current conversation. Remove them before starting new threads."
        );
        if draft.group.is_some() {
            self.check_group(draft.group.as_ref())?;
        }
        let first = batch
            .selections
            .first()
            .context("Select at least one model.")?;
        let mut models = HashSet::new();
        let mut prompt = Prompt {
            text: batch.text.clone(),
            files: batch.files.clone(),
            ..Default::default()
        };
        for selection in &batch.selections {
            ensure!(
                models.insert((&selection.provider, &selection.model)),
                "A model is selected twice."
            );
            ensure!(
                selection.permission == first.permission && selection.plan == first.plan,
                "Review permissions for the new threads."
            );
            ensure!(
                self.state
                    .providers
                    .iter()
                    .any(|p| p.name == selection.provider && p.available_for_batch()),
                "Provider for {} is unavailable.",
                selection.model
            );
            prompt.selection.clone_from(selection);
            self.validate(&draft, &prompt)?;
        }
        // Claim exactly this draft once. A replay cannot start the same batch,
        // and finishing the background work cannot erase a newly typed draft.
        draft.draft.clear();
        draft.draft_files.clear();
        self.save(draft, None)?;
        Ok(WorktreePlan {
            start_ref: start_ref.clone(),
            start_remote: start_remote.clone(),
            from_remote: *from_remote,
        })
    }
}

impl Server {
    pub(super) async fn submit_models(
        &self,
        source: Id,
        batch: ModelBatch,
        expected: Option<PathBuf>,
    ) -> Result<Event> {
        let plan = self
            .inner
            .lock()
            .unwrap()
            .claim_batch(source, &batch, expected)?;
        let base = setup::BatchBase::default();
        let mut failed = Vec::new();
        // Each setup briefly needs exclusive use of the same checkout. Once a
        // turn starts it runs in its own directory while the next is prepared.
        for (index, selection) in batch.selections.into_iter().enumerate() {
            if let Some(Err(error)) = base.get() {
                failed.push((index, error.clone()));
                continue;
            }
            let id = Id::new_v4();
            let mut worktree = batch.worktree.clone();
            let WorktreeRequest::Create {
                ref mut branch,
                ref cwd,
                ..
            } = worktree
            else {
                unreachable!()
            };
            let cwd = cwd.clone();
            branch.push('-');
            branch.push_str(&id.simple().to_string()[..8]);
            let child = Thread {
                id,
                project: Some(batch.project),
                cwd: cwd.clone(),
                group: batch.group.clone(),
                selection: selection.clone(),
                planned_worktree: Some(plan.clone()),
                title: "New thread".into(),
                unsent: true,
                updated: now(),
                ..Default::default()
            };
            let created = {
                let mut engine = self.inner.lock().unwrap();
                if engine.state.projects.iter().any(|p| p.id == batch.project)
                    && engine.thread(source).is_ok_and(|t| {
                        t.unsent
                            && t.project == Some(batch.project)
                            && t.cwd == cwd
                            && t.group == batch.group
                    })
                {
                    engine.save(child, None)
                } else {
                    Err(anyhow::anyhow!(
                        "The project or draft changed during setup."
                    ))
                }
            };
            if let Err(e) = created {
                failed.push((index, format!("{e:#}")));
                continue;
            }
            let prompt = Prompt {
                id: Id::new_v4(),
                readable_threads: batch.readable_threads.clone(),
                agent_origin: false,
                text: batch.text.clone(),
                files: batch.files.clone(),
                selection,
            };
            let request = Request::SubmitInWorktree(id, Box::new(worktree), prompt);
            if let Err(e) = self
                .request_one(request, Some(cwd.clone()), Some(base.clone()))
                .await
            {
                let mut engine = self.inner.lock().unwrap();
                // Only forget the pristine placeholder. Keep a created worktree
                // (including any failed setup output) available for recovery.
                if engine
                    .thread(id)
                    .is_ok_and(|t| t.revision == 1 && t.unsent && t.cwd == cwd)
                    && engine.terminals.list(id).is_empty()
                {
                    let _ = engine.edit(id, Edit::Delete);
                }
                failed.push((index, format!("{e:#}")));
            }
        }
        Ok(Event::SubmittedModels { failed })
    }
}
