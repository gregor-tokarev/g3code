//! Refresh linked GitHub pull requests without holding the engine or a client
//! request queue. Only a confirmed transition may settle a conversation.
use super::*;
use std::sync::Weak;
use std::time::Duration;

impl Engine {
    pub(super) fn refresh_links(&self, owner: &Arc<Mutex<Self>>, id: Id, links: Vec<(Id, String)>) {
        if links.is_empty() {
            return;
        }
        let weak = Arc::downgrade(owner);
        let root = self.root.clone();
        tokio::task::spawn_blocking(move || {
            for (key, url) in links {
                if weak.strong_count() == 0 {
                    break;
                }
                let Ok(WorkspaceResult::Linked(pull)) =
                    workspace::execute(&root, &root, WorkspaceAction::LinkPull(url))
                else {
                    continue;
                };
                let Some(owner) = weak.upgrade() else { break };
                let mut e = owner.lock().unwrap();
                if let Err(err) = e.apply_pull(id, key, None, pull) {
                    e.emit(Event::Error(err.to_string()));
                }
            }
        });
    }

    fn linked_setting(&self, t: &Thread) -> Option<bool> {
        self.state
            .options
            .project_setting(Some(t.project.unwrap_or_else(Id::nil)), "settle-merged")
            .map(|value| value == "true")
    }

    fn watchable(&self, t: &Thread) -> bool {
        self.scheduling
            && t.section == Section::Active
            && !t.never_settle
            && !t.has_live_provider()
            && !t.unsent
            && t.queue.is_empty()
            && t.tasks.is_empty()
            && t.draft.is_empty()
            && t.draft_files.is_empty()
            && t.limit_resume.is_none()
            && !self.busy.contains_key(&t.id)
            && self.terminals.list(t.id).is_empty()
            && self.linked_setting(t).is_some()
    }

    fn apply_pull(
        &mut self,
        id: Id,
        key: Id,
        revision: Option<u64>,
        mut pull: LinkedPull,
    ) -> Result<()> {
        let Ok(t) = self.thread(id) else {
            return Ok(());
        };
        if revision.is_some_and(|rev| t.revision != rev) {
            return Ok(());
        }
        let mut next = t.clone();
        let Some(previous) = next.linked_pulls.iter_mut().find(|p| {
            p.key == key
                && matches!(p.state.as_str(), "OPEN" | "UNKNOWN")
                && p.url.eq_ignore_ascii_case(&pull.url)
        }) else {
            return Ok(());
        };
        let should_settle = previous.state == "OPEN"
            && self.watchable(t)
            && (pull.state == "CLOSED"
                || (pull.state == "MERGED" && self.linked_setting(t) == Some(true)));
        pull.key = key;
        *previous = pull;
        if should_settle
            && next
                .linked_pulls
                .iter()
                .all(|p| matches!(p.state.as_str(), "MERGED" | "CLOSED"))
        {
            next.section = Section::Settled;
            next.wake = None;
        }
        self.save(next, None)
    }
}

pub(super) fn watch(weak: Weak<Mutex<Engine>>) {
    tokio::spawn(async move {
        let mut checked = HashMap::<Id, i64>::new();
        let mut delay = {
            let Some(inner) = weak.upgrade() else { return };
            let e = inner.lock().unwrap();
            let has_open = e.state.threads.iter().any(|t| {
                t.section == Section::Active
                    && t.linked_pulls
                        .iter()
                        .any(|p| matches!(p.state.as_str(), "OPEN" | "UNKNOWN"))
            });
            if has_open {
                Duration::from_secs(15)
            } else {
                Duration::from_secs(60)
            }
        };
        loop {
            tokio::time::sleep(delay).await;
            let (job, next_delay) = {
                let Some(inner) = weak.upgrade() else { return };
                let e = inner.lock().unwrap();
                let time = now();
                checked.retain(|_, ts| *ts > time - 120);
                if !e.scheduling {
                    (None, Duration::from_secs(60))
                } else {
                    let mut best: Option<(&Thread, &LinkedPull)> = None;
                    let mut due_count = 0usize;
                    let mut min_wait: Option<i64> = None;
                    for t in e
                        .state
                        .threads
                        .iter()
                        .filter(|t| t.section == Section::Active && !t.linked_pulls.is_empty())
                    {
                        for p in &t.linked_pulls {
                            if !matches!(p.state.as_str(), "OPEN" | "UNKNOWN") {
                                continue;
                            }
                            let checked_due = checked
                                .get(&p.key)
                                .copied()
                                .map_or(i64::MIN, |ts| ts.saturating_add(120));
                            let due_at = p.synced.saturating_add(120).max(checked_due);
                            if due_at <= time {
                                due_count += 1;
                                if best.is_none_or(|(_, b)| p.synced < b.synced) {
                                    best = Some((t, p));
                                }
                            } else {
                                let wait = due_at - time;
                                min_wait = Some(min_wait.map_or(wait, |m| m.min(wait)));
                            }
                        }
                    }
                    let job = best.map(|(t, p)| {
                        (
                            t.id,
                            t.revision,
                            p.key,
                            t.cwd.clone(),
                            e.root.clone(),
                            p.url.clone(),
                        )
                    });
                    let next = if due_count > 1 {
                        Duration::from_secs(15)
                    } else if let Some(wait) = min_wait {
                        let secs = wait.clamp(1, 60) as u64;
                        Duration::from_secs(if job.is_some() { secs.max(15) } else { secs })
                    } else {
                        Duration::from_secs(60)
                    };
                    (job, next)
                }
            };
            delay = next_delay;
            let Some((id, revision, key, cwd, root, url)) = job else {
                continue;
            };
            checked.insert(key, now());
            let result = tokio::task::spawn_blocking(move || {
                workspace::execute(&cwd, &root, WorkspaceAction::LinkPull(url))
            })
            .await;
            let Ok(Ok(WorkspaceResult::Linked(pull))) = result else {
                continue;
            };
            let Some(inner) = weak.upgrade() else { return };
            let mut e = inner.lock().unwrap();
            if let Err(err) = e.apply_pull(id, key, Some(revision), pull) {
                e.emit(Event::Error(err.to_string()));
            }
        }
    });
}

// Checkout and thread creation are one server operation. Never repurpose
// the thread the user happened to be reading before opening the inbox.
pub(super) fn checkout(
    inner: &Arc<Mutex<Engine>>,
    project: Id,
    url: String,
    head: String,
    separate: bool,
    selection: Selection,
) -> Result<Event> {
    let id = Id::new_v4();
    let (cwd, home) = {
        let mut e = inner.lock().unwrap();
        let path = e.cwd(Some(project), id)?;
        ensure!(
            !e.busy.values().any(|p| p == &path),
            "Checkout operation in progress"
        );
        if !separate {
            ensure!(
                !e.state.threads.iter().any(|t| t.cwd == path
                    && (t.has_live_provider()
                        || !t.queue.is_empty()
                        || t.tasks.iter().any(|job| job.next.is_some()))),
                "A thread is using this checkout"
            );
        }
        e.busy.insert(id, path.clone());
        (path, e.root.clone())
    };
    let result = workspace::pull_requests::checkout(&cwd, &home, &url, &head, separate, id);
    let mut e = inner.lock().unwrap();
    e.busy.remove(&id);
    let (pull, path, branch) = result?;
    if separate
        && let Some(record) =
            worktree_cleanup::Record::capture(id, Some(project), &cwd, branch, &path)
    {
        e.db.remember_worktree(&record)?;
    }
    ensure!(
        e.cwd(Some(project), id)? == cwd,
        "Project changed while checking out the pull request"
    );
    let thread = Thread {
        id,
        project: Some(project),
        cwd: path,
        selection,
        unsent: true,
        checkout_selected: Some(true),
        title: pull.title.clone(),
        linked_pulls: vec![pull],
        updated: now(),
        ..Default::default()
    };
    e.save(thread, None)?;
    Ok(Event::Thread(Box::new(e.thread(id)?.clone())))
}
