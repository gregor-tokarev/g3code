//! A removed checkout is still part of the conversation. Only an explicit
//! launch may recreate it, using the original server-owned worktree record.
use super::*;
use crate::{Edit, GitStatus, TerminalAction};

pub(crate) fn launch_target(request: &Request) -> Option<Id> {
    match request {
        Request::Send(id, _)
        | Request::SubmitDraft(id, _)
        | Request::PostMessage { thread: id, .. }
        | Request::Terminal(id, _, TerminalAction::Open { .. })
        | Request::Edit(
            id,
            Edit::ResumeQueue | Edit::ResumeQueued(_) | Edit::ContinueInterrupted(..),
        ) => Some(*id),
        _ => None,
    }
}

impl Engine {
    // Reject stale commands before recreating a directory or executing the
    // setup hook. Normal dispatch revalidates everything after setup.
    fn validate_recovery(&self, t: &crate::Thread, request: &Request) -> Result<()> {
        if let Request::Terminal(_, key, TerminalAction::Open { .. }) = request {
            ensure!(
                !self.terminals.list(t.id).contains(key),
                "Terminal already exists"
            );
            return Ok(());
        }
        ensure!(
            t.planned_worktree.is_none(),
            "Create the selected worktree before sending."
        );
        if matches!(
            request,
            Request::Send(..) | Request::SubmitDraft(..) | Request::PostMessage { .. }
        ) {
            ensure!(
                t.queue.is_empty(),
                "Resume or remove the paused messages first"
            );
        }
        let prepared;
        let prompt = match request {
            Request::Send(_, prompt) | Request::SubmitDraft(_, prompt) => prompt,
            Request::PostMessage {
                selection, text, ..
            } => {
                self.check_post(t, selection)?;
                prepared = crate::Prompt {
                    selection: selection.clone(),
                    text: text.clone(),
                    agent_origin: true,
                    ..Default::default()
                };
                &prepared
            }
            Request::Edit(_, Edit::ResumeQueue) => t.queue.first().context("No queued message")?,
            Request::Edit(_, Edit::ResumeQueued(key)) => t
                .queue
                .iter()
                .find(|p| p.id == *key)
                .context("No queued message")?,
            Request::Edit(_, Edit::ContinueInterrupted(notice, selection)) => {
                prepared = self.interrupted_prompt(t, *notice, selection)?;
                &prepared
            }
            _ => anyhow::bail!("This command cannot restore a worktree."),
        };
        self.validate_prompt(t, prompt)
    }

    pub(crate) fn check_worktree(&self, path: &Path) -> Result<()> {
        if let Some(record) = self.db.worktree_at(path)? {
            let branch = record.verify_checkout()?;
            ensure!(
                !record.setup_pending,
                "Finish restoring this worktree before starting other work."
            );
            record.remember_branch(self, &branch)?;
        }
        Ok(())
    }
}

impl Record {
    fn branch(&self) -> &str {
        self.last_branch
            .as_deref()
            .unwrap_or(&self.candidate.branch)
    }

    pub(crate) fn remember_branch(mut self, e: &Engine, branch: &str) -> Result<()> {
        if !self.setup_pending && self.branch() != branch {
            self.last_branch = Some(branch.to_owned());
            e.db.remember_worktree(&self)?;
        }
        Ok(())
    }

    pub(crate) fn missing_status(&self, allowed: bool) -> GitStatus {
        GitStatus {
            missing: true,
            restore_worktree: allowed && !self.branch().is_empty(),
            branch: self.branch().to_owned(),
            ..Default::default()
        }
    }

    // Older records contain only the original gitfile. Its target is
    // <common>/worktrees/<name>. New records also pin the directory identity.
    fn verify_repo(&self) -> Result<PathBuf> {
        let common = workspace::git_common_directory(&self.repo)
            .context("The original project repository is missing.")?;
        let matches = if let Some(saved) = self.repository {
            identity(&common) == Some(saved)
        } else {
            let raw = self
                .gitdata
                .trim()
                .strip_prefix("gitdir:")
                .context("Invalid worktree record")?
                .trim();
            Path::new(raw).parent() == Some(common.join("worktrees").as_path())
        };
        ensure!(
            matches && self.repo.canonicalize()? == self.repo,
            "The original project repository has moved or been replaced."
        );
        Ok(common)
    }

    pub(crate) fn verify_checkout(&self) -> Result<String> {
        let path = &self.candidate.path;
        let git = path.join(".git");
        // Never follow a replacement symlink to the project or let Git walk
        // up to an unrelated enclosing repository when this gitfile is gone.
        ensure!(
            path.canonicalize()? == *path
                && fs::symlink_metadata(&git)
                    .is_ok_and(|m| m.is_file() && m.len() == self.gitdata.len() as u64)
                && fs::read_to_string(&git)? == self.gitdata,
            "The managed worktree at {} was moved or replaced. Check the folder before continuing.",
            path.display()
        );
        let (common, branch) = workspace::linked_checkout(path)
            .context("The worktree registration no longer points to this folder.")?;
        let matches = match self.repository {
            Some(saved) => identity(&common) == Some(saved),
            None => self.verify_repo()? == common,
        };
        ensure!(matches, "The worktree repository has changed.");
        ensure!(
            !self.setup_pending || self.branch() == branch,
            "Switch back to the saved branch before completing worktree setup."
        );
        Ok(branch)
    }

    fn recreate(&mut self) -> Result<()> {
        let path = &self.candidate.path;
        let parent = path.parent().context("Invalid worktree path")?;
        let branch = self.branch();
        let common = self.verify_repo()?;
        ensure!(
            !branch.is_empty(),
            "The removed checkout had no branch. Choose a workspace folder."
        );
        let git = |args: &[&str]| workspace::run(&self.repo, "git", args);
        ensure!(
            git(&["check-ref-format", "--branch", branch])?.trim_end() == branch,
            "Cannot restore an invalid branch name."
        );
        git(&[
            "show-ref",
            "--verify",
            "--quiet",
            &format!("refs/heads/{branch}"),
        ])
        .with_context(|| {
            format!(
                "The saved branch {branch} is missing. Restore it or choose a workspace folder."
            )
        })?;
        ensure!(
            parent.canonicalize()? == parent,
            "The worktree parent folder has changed."
        );
        let dest = path.to_str().context("Invalid worktree path")?;
        // Reserve only the recorded path, never adopt an existing directory.
        // No force, prune or reset: Git must refuse a branch in use elsewhere.
        fs::create_dir(path).context("The original worktree path is occupied.")?;
        if let Err(error) = git(&["worktree", "add", "--no-guess-remote", "--", dest, branch]) {
            let _ = fs::remove_dir(path);
            return Err(error.context(format!("Could not restore the worktree for {branch}.")));
        }
        workspace::invalidate_repo_cache(&self.repo);
        workspace::evict_worktree_watcher(path);
        workspace::invalidate_repo_cache(path);
        ensure!(
            workspace::git_common_directory(path).as_ref() == Some(&common)
                && workspace::run(path, "git", &["symbolic-ref", "HEAD"])?.trim_end()
                    == format!("refs/heads/{branch}"),
            "The restored worktree does not match its repository and branch."
        );
        let gitfile = path.join(".git");
        self.directory = identity(path).context("Restored worktree unavailable")?;
        self.gitfile = identity(&gitfile).context("Restored worktree metadata missing")?;
        self.gitdata = fs::read_to_string(&gitfile)?;
        self.repository = identity(&common);
        self.verify_checkout().map(|_| ())
    }
}

// Keep the checkout busy from the first filesystem check until dispatch.
// Git and setup actions run off the engine lock. A failed setup must be
// retried on the next send, even after a restart or a terminal-only restore.
pub(crate) fn dispatch(
    inner: &Arc<Mutex<Engine>>,
    id: Id,
    request: Request,
    allowed: bool,
) -> Result<Event> {
    let terminal = matches!(request, Request::Terminal(..));
    let (mut record, missing) = {
        let mut e = inner.lock().unwrap();
        let t = e.thread(id)?;
        let Some(mut record) = e.db.worktree_at(&t.cwd)? else {
            return e.handle(request);
        };
        let missing = workspace::missing_folder(&t.cwd)?;
        if !missing {
            let branch = record.verify_checkout()?;
            if !record.setup_pending || terminal {
                record.remember_branch(&e, &branch)?;
                return e.handle(request);
            }
        }
        ensure!(
            allowed,
            "Restoring this worktree requires source-control write access."
        );
        ensure!(
            t.project == record.candidate.project
                && e.state.projects.iter().any(|p| Some(p.id) == t.project)
                && !t.conversation_locked()
                && t.section != Section::Archived,
            "This conversation cannot restore the worktree."
        );
        let path = t.cwd.clone();
        ensure!(
            !e.busy.contains_key(&id)
                && !e.busy.values().any(|p| p == &path)
                && !e.removing_worktrees.contains(&path)
                && !e
                    .state
                    .threads
                    .iter()
                    .any(|t| t.cwd == path && t.has_live_provider()),
            "Workspace in use"
        );
        e.validate_recovery(t, &request)?;
        record.setup_pending = true;
        e.busy.insert(id, path);
        (record, missing)
    };
    let restore = (|| -> Result<()> {
        if missing {
            record.recreate()?;
            let mut e = inner.lock().unwrap();
            e.db.remember_worktree(&record)?;
            // Old file snapshots refer to a different checkout. Retain chat and
            // provider context, without allowing rewind to overwrite new files.
            let mut related: Vec<_> = e
                .state
                .threads
                .iter()
                .filter(|t| t.cwd == record.candidate.path)
                .cloned()
                .collect();
            for t in &mut related {
                t.checkpoints.clear();
            }
            e.db.save_workspace(&related, None)?;
            for t in related {
                e.publish(t, None);
            }
        }
        if !terminal {
            workspace::init_submodules(&record.repo, &record.candidate.path, record.submodules)?;
            let setup = {
                let mut e = inner.lock().unwrap();
                ensure!(
                    e.thread(id)?.cwd == record.candidate.path
                        && e.thread(id)?.project == record.candidate.project,
                    "Workspace changed during recovery."
                );
                e.validate_recovery(e.thread(id)?, &request)?;
                record.verify_checkout()?;
                e.run_project_action(id, false)?
            };
            if let Some(setup) = setup
                && let Err(err) = setup.wait(None)
            {
                inner.lock().unwrap().terminals.close(id, setup.terminal);
                return Err(err);
            }
        }
        Ok(())
    })();
    let mut e = inner.lock().unwrap();
    e.busy.remove(&id);
    restore?;
    ensure!(
        e.thread(id)?.cwd == record.candidate.path
            && e.thread(id)?.project == record.candidate.project,
        "Workspace changed during recovery."
    );
    record.verify_checkout()?;
    if !terminal {
        record.setup_pending = false;
        e.db.remember_worktree(&record)?;
    }
    e.handle(request)
}
