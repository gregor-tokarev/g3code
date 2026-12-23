//! Only the server can register a new worktree. Neither manual removal nor
//! opt-in retention policies accept a path from the client.
mod restore;
use crate::{Engine, Event, Id, Request, Section, UnusedWorktree, now, workspace};
use anyhow::{Context, Result, ensure};
pub(super) use restore::{dispatch, launch_target};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, Mutex, Weak},
    time::Duration,
};

static WAKE: LazyLock<tokio::sync::watch::Sender<u64>> =
    LazyLock::new(|| tokio::sync::watch::channel(0).0);

fn has_cleanup_policy(e: &Engine) -> bool {
    e.state.options.preferences.iter().any(|(key, value)| {
        key.starts_with("cleanup-") && (value == "true" || value.parse::<u32>().is_ok())
    })
}

pub(super) fn configure(
    engine: &mut Engine,
    project: Option<Id>,
    key: String,
    value: Option<String>,
) -> Result<()> {
    ensure!(
        project.is_none_or(|id| engine.state.projects.iter().any(|p| p.id == id)),
        "Project no longer available"
    );
    let valid = match key.as_str() {
        "cleanup-mode" => {
            project.is_some()
                && matches!(value.as_deref(), Some("Inherit" | "Custom" | "Off") | None)
        }
        "cleanup-deleted" | "cleanup-merged" | "cleanup-unchanged" => {
            matches!(value.as_deref(), Some("true" | "false") | None)
        }
        "cleanup-inactive" | "cleanup-settled" => value.as_deref().is_none_or(|v| {
            v == "Off"
                || v.parse::<u32>()
                    .is_ok_and(|n| n <= 3650 && (n > 0 || key == "cleanup-settled"))
        }),
        "cleanup-keep" => matches!(
            value.as_deref(),
            Some("Uncommitted changes" | "Any local files" | "Edited tracked files") | None
        ),
        _ => false,
    };
    ensure!(valid, "Invalid worktree cleanup rule.");
    let mut options = engine.state.options.clone();
    if let Some(project) = project {
        if key == "cleanup-mode" && value.as_deref() != Some("Custom") {
            let suffix = format!(".{project}");
            options
                .preferences
                .retain(|k, _| !(k.starts_with("cleanup-") && k.ends_with(&suffix)));
        } else if key != "cleanup-mode" {
            ensure!(
                options.cleanup_setting(Some(project), "cleanup-mode", "Inherit") == "Custom",
                "Select custom cleanup first."
            );
        }
    }
    let key = project.map_or_else(|| key.clone(), |id| format!("{key}.{id}"));
    if let Some(value) = value.filter(|v| v != "Inherit") {
        options.preferences.insert(key, value);
    } else {
        options.preferences.remove(&key);
    }
    engine.db.options(&options)?;
    engine.state.options = options;
    engine.emit(Event::Snapshot(engine.state.clone()));
    WAKE.send_modify(|n| *n = n.wrapping_add(1));
    Ok(())
}

pub(super) fn watch(engine: Weak<Mutex<Engine>>, resources: crate::resources::Sampler) {
    tokio::spawn(async move {
        let mut delay = {
            let Some(inner) = engine.upgrade() else {
                return;
            };
            let e = inner.lock().unwrap();
            if has_cleanup_policy(&e) {
                Duration::from_secs(20)
            } else {
                Duration::from_secs(60)
            }
        };
        let mut rx = WAKE.subscribe();
        loop {
            tokio::select! {
                _ = tokio::time::sleep(delay) => {}
                res = rx.changed() => {
                    if res.is_err() {
                        break;
                    }
                }
            }
            let Some(inner) = engine.upgrade() else { break };
            let (records, next_delay) = {
                let e = inner.lock().unwrap();
                if !has_cleanup_policy(&e) {
                    (Vec::new(), Duration::from_secs(60))
                } else if !e.scheduling {
                    (Vec::new(), Duration::from_secs(20))
                } else {
                    let records =
                        e.db.worktrees()
                            .unwrap_or_default()
                            .into_iter()
                            .filter(|r| r.policy(&e).is_some())
                            .collect::<Vec<_>>();
                    (records, Duration::from_secs(20))
                }
            };
            delay = next_delay;
            if !records.is_empty()
                && let Ok(report) = tokio::task::spawn_blocking(move || {
                    // Retained conversations keep their records after removal.
                    // An absent folder is already clean, not a failed sweep.
                    let records: Vec<_> = records
                        .into_iter()
                        .filter(|r| !matches!(r.candidate.path.try_exists(), Ok(false)))
                        .collect();
                    let mut removed = 0;
                    let count = records.len();
                    for record in records {
                        // A checkout that changed or is in use is kept for a later sweep.
                        removed += usize::from(record.sweep(&inner).is_ok());
                    }
                    crate::CleanupReport {
                        finished: now(),
                        removed,
                        incomplete: count - removed,
                    }
                })
                .await
            {
                resources.record_cleanup(report);
            }
        }
    });
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Record {
    pub candidate: UnusedWorktree,
    pub(super) owner: Id,
    repo: PathBuf,
    directory: (u64, u64),
    gitfile: (u64, u64),
    gitdata: String,
    #[serde(default)]
    repository: Option<(u64, u64)>,
    /// The original branch remains the only one eligible for automatic cleanup.
    #[serde(default)]
    last_branch: Option<String>,
    #[serde(default)]
    pub(super) submodules: crate::Submodules,
    #[serde(default)]
    setup_pending: bool,
}

fn identity(path: &Path) -> Option<(u64, u64)> {
    let meta = fs::symlink_metadata(path).ok()?;
    (!meta.is_symlink()).then_some((meta.dev(), meta.ino()))
}

impl Record {
    pub fn capture(
        owner: Id,
        project: Option<Id>,
        repo: &Path,
        branch: String,
        path: &Path,
    ) -> Option<Self> {
        let git = path.join(".git");
        Some(Self {
            candidate: UnusedWorktree {
                id: Id::new_v4(),
                project,
                path: path.into(),
                branch,
            },
            owner,
            repo: repo.into(),
            directory: identity(path)?,
            gitfile: identity(&git)?,
            gitdata: fs::read_to_string(git).ok()?,
            repository: workspace::git_common_directory(repo).and_then(|root| identity(&root)),
            last_branch: None,
            submodules: crate::Submodules::Skip,
            setup_pending: false,
        })
    }

    fn unused(&self, engine: &Engine) -> bool {
        let root = &self.candidate.path;
        !engine
            .state
            .threads
            .iter()
            .any(|t| t.id == self.owner || t.cwd.starts_with(root))
            && !engine
                .state
                .projects
                .iter()
                .any(|p| p.path.starts_with(root))
            && !engine.busy.values().any(|p| p.starts_with(root))
            && !engine.removing_worktrees.contains(root)
            && !engine.root.starts_with(root)
    }

    fn policy(&self, e: &Engine) -> Option<String> {
        let project = self.candidate.project;
        let opts = &e.state.options;
        let rule = |key| opts.cleanup_setting(project, key, "Off");
        let keep = || {
            opts.cleanup_setting(project, "cleanup-keep", "Uncommitted changes")
                .to_owned()
        };
        let root = &self.candidate.path;
        let Ok(t) = e.thread(self.owner) else {
            return (rule("cleanup-deleted") == "true" && self.unused(e)).then(keep);
        };
        if self.setup_pending
            || t.project != project
            || t.cwd != *root
            || t.unsent
            || t.has_live_provider()
            || !t.queue.is_empty()
            || !t.draft.is_empty()
            || !t.draft_files.is_empty()
            || !t.tasks.is_empty()
            || t.limit_resume.is_some()
            || t.wake.is_some()
            || !e.terminals.list(t.id).is_empty()
            || e.setting_up.contains_key(&t.id)
            || e.removing_worktrees.contains(root)
            || e.busy.values().any(|p| p.starts_with(root))
            || e.root.starts_with(root)
            || e.state.projects.iter().any(|p| p.path.starts_with(root))
            || e.state
                .threads
                .iter()
                .any(|other| other.id != self.owner && other.cwd.starts_with(root))
            || !e
                .state
                .projects
                .iter()
                .any(|p| Some(p.id) == project && p.path == self.repo)
        {
            return None;
        }
        let idle = now().saturating_sub(t.updated.max(t.settled_at.unwrap_or_default()));
        if idle < 60 {
            return None;
        }
        let due = |key| {
            rule(key)
                .parse::<u32>()
                .is_ok_and(|days| idle >= i64::from(days) * 86_400)
        };
        let merged = rule("cleanup-merged") == "true"
            && t.linked_pulls
                .iter()
                .any(|pull| pull.state == "MERGED" && pull.head_ref_name == self.candidate.branch);
        (merged
            || due("cleanup-inactive")
            || (t.section == Section::Settled && due("cleanup-settled"))
            || (rule("cleanup-unchanged") == "true"
                && matches!(t.section, Section::Settled | Section::Archived)))
        .then(keep)
    }

    fn sweep(&self, inner: &Arc<Mutex<Engine>>) -> Result<()> {
        let policy = self
            .policy(&inner.lock().unwrap())
            .context("No longer due")?;
        self.check(&policy)?;
        let path = &self.candidate.path;
        let dest = path.to_str().context("Invalid checkout path")?;
        {
            let mut e = inner.lock().unwrap();
            ensure!(
                self.policy(&e).as_ref() == Some(&policy),
                "Cleanup policy or checkout changed."
            );
            self.verify_checkout()?;
            if let Some(record) = e.db.worktree_at(path)? {
                ensure!(
                    record.candidate.id == self.candidate.id,
                    "Worktree changed."
                );
                record.remember_branch(&e, &self.candidate.branch)?;
            }
            e.removing_worktrees.insert(path.clone());
            e.busy.insert(self.owner, path.clone());
        }
        let remove_args: &[&str] = if policy == "Edited tracked files" {
            &["worktree", "remove", "--force", "--", dest]
        } else {
            &["worktree", "remove", "--", dest]
        };
        let result = self
            .check(&policy)
            .and_then(|()| workspace::run(&self.repo, "git", remove_args));
        if result.is_ok() {
            workspace::evict_worktree_watcher(path);
            workspace::invalidate_repo_cache(&self.repo);
        }
        let mut e = inner.lock().unwrap();
        e.busy.remove(&self.owner);
        e.removing_worktrees.remove(path);
        result?;
        // Keep the branch and worktree binding of a retained conversation. A
        // future send must never silently switch it into the main checkout.
        if !e.state.threads.iter().any(|t| t.cwd == *path) {
            e.db.forget_worktree(self.candidate.id)?;
        }
        Ok(())
    }

    fn check(&self, policy: &str) -> Result<()> {
        let path = &self.candidate.path;
        let git = path.join(".git");
        ensure!(
            path.canonicalize()? == *path
                && self.repo.canonicalize()? == self.repo
                && identity(path) == Some(self.directory)
                && identity(&git) == Some(self.gitfile)
                && fs::read_to_string(&git)? == self.gitdata,
            "The worktree has been moved or replaced."
        );
        let run = |args: &[&str]| workspace::run(path, "git", args);
        let common = |root: &Path| -> Result<PathBuf> {
            let out = workspace::run(
                root,
                "git",
                &["rev-parse", "--path-format=absolute", "--git-common-dir"],
            )?;
            Ok(Path::new(out.trim_end()).canonicalize()?)
        };
        let branch = format!("refs/heads/{}", self.candidate.branch);
        ensure!(
            common(&self.repo)? == common(path)?
                && run(&["symbolic-ref", "HEAD"])?.trim_end() == branch,
            "The worktree or its branch changed."
        );
        let base = run(&["symbolic-ref", "refs/remotes/origin/HEAD"])
            .map(|name| name.trim_end().to_owned())
            .or_else(|_| {
                let refs = run(&[
                    "for-each-ref",
                    "--format=%(refname)",
                    "refs/heads/main",
                    "refs/heads/master",
                ])?;
                ensure!(
                    matches!(refs.trim_end(), "refs/heads/main" | "refs/heads/master"),
                    "No unambiguous default branch."
                );
                Ok::<_, anyhow::Error>(refs.trim_end().to_owned())
            })?;
        ensure!(base != branch, "Keep the default branch.");
        run(&["merge-base", "--is-ancestor", "HEAD", &base])
            .context("This branch has commits outside the default branch.")?;
        // Reject sparse entries, assume-unchanged flags and submodules.
        ensure!(
            run(&["ls-files", "--stage", "-v", "-z"])?
                .split_terminator('\0')
                .all(|line| line.starts_with("H ") && !line.starts_with("H 160000 ")),
            "The checkout has submodules or hidden index changes."
        );
        let (ignored, untracked) = match policy {
            "Any local files" => ("--ignored", "--untracked-files=all"),
            "Edited tracked files" => ("--ignored=no", "--untracked-files=no"),
            _ => ("--ignored=no", "--untracked-files=all"),
        };
        let status = run(&[
            "-c",
            "core.fsmonitor=false",
            "status",
            "--porcelain=v1",
            ignored,
            untracked,
            "--ignore-submodules=none",
            "-z",
        ])?;
        ensure!(
            status.is_empty(),
            "The checkout contains local or ignored files."
        );
        Ok(())
    }
}

pub(super) fn handle(inner: &Arc<Mutex<Engine>>, req: Request) -> Result<Event> {
    let records = {
        let e = inner.lock().unwrap();
        e.db.worktrees()?
            .into_iter()
            .filter(|r| r.unused(&e))
            .collect::<Vec<_>>()
    };
    let Request::RemoveUnusedWorktree(id) = req else {
        return Ok(Event::UnusedWorktrees(
            records
                .into_iter()
                .filter(|r| r.check("Any local files").is_ok())
                .map(|r| r.candidate)
                .collect(),
        ));
    };
    let record = records
        .into_iter()
        .find(|r| r.candidate.id == id)
        .context("This worktree is no longer available for cleanup.")?;
    let path = &record.candidate.path;
    let dest = path.to_str().context("Invalid checkout path")?;
    {
        let mut e = inner.lock().unwrap();
        ensure!(record.unused(&e), "The worktree is in use.");
        e.removing_worktrees.insert(path.clone());
    }
    // Repeat all checks at confirmation and keep Git's own lock and dirty
    // protections. A failed check or command leaves ownership recorded.
    let result = record
        .check("Any local files")
        .and_then(|()| workspace::run(&record.repo, "git", &["worktree", "remove", "--", dest]));
    if result.is_ok() {
        workspace::evict_worktree_watcher(path);
        workspace::invalidate_repo_cache(&record.repo);
    }
    let mut e = inner.lock().unwrap();
    e.removing_worktrees.remove(path);
    result?;
    e.db.forget_worktree(id)?;
    Ok(Event::RemovedWorktree(id))
}
