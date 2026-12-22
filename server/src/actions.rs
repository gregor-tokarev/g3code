//! Only commands saved from the Actions editor can run on a lifecycle event.
//! Discovered repository scripts and project files never grant permission.
use super::*;
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};

#[derive(serde::Deserialize)]
struct Action {
    id: Id,
    name: String,
    command: String,
    #[serde(default)]
    hooks: ActionHooks,
}

pub(super) struct Running {
    pub terminal: Id,
    name: String,
    finished: Option<Receiver<Result<()>>>,
}

impl Running {
    pub fn wait(&self, job: Option<&setup::Setup>) -> Result<()> {
        let Some(done) = &self.finished else {
            return Ok(());
        };
        loop {
            if let Some(job) = job {
                job.check()?;
            }
            match done.recv_timeout(std::time::Duration::from_millis(100)) {
                Ok(status) => {
                    return status.with_context(|| format!("Setup action ‘{}’ failed", self.name));
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    anyhow::bail!("Setup action ‘{}’ ended unexpectedly", self.name)
                }
            }
        }
    }
}

pub(super) fn action_key(key: &str) -> bool {
    key.starts_with("project-scripts.") || key.starts_with("scratch-scripts.")
}

impl Engine {
    pub(super) fn save_actions(
        &mut self,
        key: String,
        previous: Option<String>,
        actions: String,
    ) -> Result<()> {
        let mut options = self.state.options.clone();
        ensure!(action_key(&key), "Invalid action scope");
        ensure!(
            options.preferences.get(&key) == previous.as_ref(),
            "Actions changed in another window. Reopen the editor."
        );
        let records: Vec<Action> = serde_json::from_str(&actions)?;
        for script in &records {
            ensure!(
                !script.command.trim().is_empty() && !script.command.contains('\0'),
                "Enter a valid action command."
            );
            ensure!(
                !script.hooks.wait_for_setup || script.hooks.on_create,
                "Enable the setup action before waiting for it."
            );
        }
        options.preferences.insert(key, actions);
        self.db.options(&options)?;
        self.state.options = options;
        self.emit(Event::Snapshot(self.state.clone()));
        Ok(())
    }

    pub(super) fn run_project_action(&mut self, id: Id, settling: bool) -> Result<Option<Running>> {
        let thread = self.thread(id)?;
        let Some(project) = self
            .state
            .projects
            .iter()
            .find(|p| Some(p.id) == thread.project)
        else {
            return Ok(None);
        };
        let cwd = &thread.cwd;
        // Settle scripts must never run in the project's main checkout.
        if cwd == &project.path || !cwd.join(".git").is_file() {
            return Ok(None);
        }
        let keys = [
            format!("project-scripts.{}", project.id),
            "project-scripts.all".into(),
        ];
        for key in keys {
            let Some(raw) = self.state.options.preferences.get(&key) else {
                continue;
            };
            let saved: Vec<Action> = serde_json::from_str(raw)?;
            let Some(script) = saved.into_iter().find(|s| {
                if settling {
                    s.hooks.on_settle
                } else {
                    s.hooks.on_create
                }
            }) else {
                continue;
            };
            ensure!(
                cwd.canonicalize()? == *cwd && !self.removing_worktrees.contains(cwd),
                "The worktree is no longer available for actions."
            );
            if let Some(record) = self.db.worktree_at(cwd)? {
                record.verify_checkout()?;
            }
            let (tx, rx) = channel();
            let wait = !settling && script.hooks.wait_for_setup;
            let terminal = Id::new_v4();
            let cwd = cwd.clone();
            self.terminals
                .run_action(
                    id,
                    terminal,
                    &cwd,
                    terminal::Launch {
                        command: &script.command,
                        action: script.id,
                        project: &project.path,
                        stop_on_settle: script.hooks.stop_on_settle,
                        finished: wait.then_some(tx),
                    },
                    (self.events.clone(), self.output.clone()),
                )
                .with_context(|| format!("Could not start action ‘{}’", script.name))?;
            self.loop_wake.notify_one();
            return Ok(Some(Running {
                terminal,
                name: script.name,
                finished: wait.then_some(rx),
            }));
        }
        Ok(None)
    }
}
