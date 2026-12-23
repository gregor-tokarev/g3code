//! Moving a conversation is an explicit desktop action. Only its text and
//! checkout travel. No provider sessions, pending work, credentials or tools.
use super::*;
use crate::transport::pairing::peers::{Action, Grant, Target};
use anyhow::bail;
use futures_util::{StreamExt, stream};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::Path;

mod git;
mod scratch;

const CODE_LIMIT: usize = 50 * 1024 * 1024;
const TEXT_LIMIT: usize = 4 * 1024 * 1024;
pub(crate) const MAX_BYTES: usize = CODE_LIMIT + TEXT_LIMIT + 2 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
struct Line {
    user: bool,
    text: String,
    timestamp: i64,
}

#[derive(Serialize, Deserialize)]
enum Folder {
    Git { project: Id, trees: git::Trees },
    Scratch(Vec<scratch::Entry>),
}

#[derive(Serialize, Deserialize)]
struct Transfer {
    id: Id,
    title: String,
    selection: Selection,
    group: Option<ThreadGroup>,
    conversation: Vec<Line>,
    folder: Folder,
}

#[derive(Serialize, Deserialize)]
struct Projects {
    projects: Vec<MoveProject>,
    scratch: bool,
}

impl Engine {
    fn movable(&self, id: Id, revision: u64) -> Result<&Thread> {
        self.require_links()?;
        let t = self.thread(id)?;
        ensure!(
            t.revision == revision,
            "The conversation changed. Review it before moving."
        );
        ensure!(!t.conversation_locked(), "This conversation is read-only.");
        ensure!(
            !t.unsent && !t.side_chat && t.delegation.is_none(),
            "Choose a main conversation with messages."
        );
        ensure!(
            t.section != Section::Archived,
            "Unarchive the thread to move it."
        );
        self.ensure_delegations_done(id)?;
        ensure!(
            !t.has_live_provider()
                && !self
                    .state
                    .threads
                    .iter()
                    .any(|other| other.cwd == t.cwd && other.has_live_provider()),
            "Stop running turns in this checkout before moving the thread."
        );
        ensure!(
            t.draft.is_empty() && t.draft_files.is_empty(),
            "Stash or send the draft before moving this thread."
        );
        ensure!(
            t.queue.is_empty() && t.tasks.is_empty() && t.limit_resume.is_none(),
            "Finish queued work and remove scheduled tasks before moving this thread."
        );
        ensure!(
            self.terminals.list(id).is_empty(),
            "Close this thread's terminals before moving it."
        );
        ensure!(
            !self.busy.values().any(|p| p == &t.cwd) && !self.removing_worktrees.contains(&t.cwd),
            "Wait for checkout operations to finish."
        );
        if t.project.is_none() {
            ensure!(
                self.state.can_promote_thread(t),
                "Only a private No project folder can move."
            );
        }
        Ok(t)
    }

    fn move_target(&self, environment: Id) -> Result<(Target, String)> {
        let target = self.delegation_target(environment)?;
        let link = self
            .state
            .links
            .iter()
            .find(|l| l.id == environment)
            .context("Link no longer available.")?;
        ensure!(
            link.permission.is_some(),
            "A read-only link cannot receive a thread."
        );
        Ok((target, link.name.clone()))
    }

    fn record_delivery(&mut self, thread: Id, transfer: Id, outcome: Option<Id>) -> Result<Event> {
        let mut t = self.thread(thread)?.clone();
        // A manual check can finish before the upload response reaches us.
        // Return the settled state unchanged to either caller.
        let Some(ThreadTransfer::Sending {
            id,
            environment,
            label,
        }) = t.transfer.as_ref()
        else {
            return Ok(Event::Thread(Box::new(t)));
        };
        ensure!(*id == transfer, "This move has already been resolved.");
        t.transfer = outcome.map(|thread| ThreadTransfer::Moved {
            environment: *environment,
            label: label.clone(),
            thread,
        });
        self.save(t, None)?;
        Ok(Event::Thread(Box::new(self.thread(thread)?.clone())))
    }
}

fn source_kind(thread: &Thread) -> Result<(bool, Option<String>)> {
    let cwd = &thread.cwd;
    ensure!(
        cwd.canonicalize()? == *cwd && cwd.is_dir(),
        "The checkout was moved or replaced."
    );
    if thread.project.is_none() && !cwd.join(".git").try_exists()? {
        return Ok((true, None));
    }
    git::head(cwd)?;
    Ok((false, repositories::identity(cwd).map(|r| r.key)))
}

impl Server {
    pub(crate) async fn move_options(&self, id: Id) -> Result<Event> {
        let (thread, links) = {
            let e = self.inner.lock().unwrap();
            e.require_links()?;
            (e.thread(id)?.clone(), e.state.links.clone())
        };
        let repository = tokio::task::spawn_blocking(move || source_kind(&thread)).await?;
        let destinations = stream::iter(links)
            .map(|link| {
                let kind = repository.as_ref();
                async move {
                    let mut choice = MoveDestination {
                        environment: link.id,
                        label: link.name,
                        unavailable: None,
                        projects: Vec::new(),
                        matched: None,
                    };
                    let available = async {
                        let target = self.inner.lock().unwrap().move_target(link.id)?.0;
                        let (scratch, key) = kind.map_err(|e| anyhow::anyhow!("{e:#}"))?;
                        let peer: Projects = tokio::time::timeout(
                            std::time::Duration::from_secs(10),
                            target.delegate(Action::MoveProjects),
                        )
                        .await
                        .context("Not answering right now.")??;
                        if *scratch {
                            ensure!(peer.scratch, "No project folders are unavailable there.");
                        } else {
                            ensure!(!peer.projects.is_empty(), "Add a Git project there first.");
                            choice.projects = peer.projects;
                            if let Some(key) = key {
                                let mut same = choice
                                    .projects
                                    .iter()
                                    .filter(|p| p.repository.as_ref() == Some(key));
                                if let Some(project) = same.next()
                                    && same.next().is_none()
                                {
                                    choice.matched = Some(project.id);
                                }
                            }
                        }
                        Ok::<(), anyhow::Error>(())
                    }
                    .await;
                    choice.unavailable = available.err().map(|e| e.to_string());
                    choice
                }
            })
            .buffered(4)
            .collect()
            .await;
        Ok(Event::MoveOptions {
            thread: id,
            scratch: repository.is_ok_and(|v| v.0),
            destinations,
        })
    }

    pub(crate) async fn move_thread(
        &self,
        thread: Id,
        revision: u64,
        environment: Id,
        project: Option<Id>,
    ) -> Result<Event> {
        let (target, label, source, messages) = {
            let e = self.inner.lock().unwrap();
            let t = e.movable(thread, revision)?;
            let (target, label) = e.move_target(environment)?;
            (target, label, t.clone(), e.db.history(thread)?)
        };
        let base = match project {
            Some(project) => Some(
                target
                    .delegate::<String>(Action::MoveBase { project })
                    .await?,
            ),
            None => None,
        };
        let transfer = Id::new_v4();
        let bytes = tokio::task::spawn_blocking(move || {
            let conversation = messages
                .into_iter()
                .filter_map(|m| {
                    (matches!(m.role, Role::User | Role::Assistant) && !m.text.trim().is_empty())
                        .then_some(Line {
                            user: matches!(m.role, Role::User),
                            text: m.text,
                            timestamp: m.timestamp,
                        })
                })
                .collect::<Vec<_>>();
            ensure!(
                !conversation.is_empty(),
                "This thread has no conversation text to move."
            );
            ensure!(
                conversation.len() <= 2000
                    && serde_json::to_vec(&conversation)?.len() <= TEXT_LIMIT,
                "The conversation exceeds 2,000 messages or 4 MiB. The original stays here."
            );
            let (scratch, _) = source_kind(&source)?;
            let (folder, code) = match (scratch, project, base) {
                (true, None, None) => {
                    let (files, bytes) = scratch::pack(&source.cwd)?;
                    (Folder::Scratch(files), bytes)
                }
                (false, Some(project), Some(base)) => {
                    let (trees, bytes) = git::pack(&source.cwd, &base)?;
                    (Folder::Git { project, trees }, bytes)
                }
                _ => bail!("The folder changed. Choose the destination again."),
            };
            let mut bytes = serde_json::to_vec(&Transfer {
                id: transfer,
                title: source.title,
                selection: source.selection,
                group: source.group,
                conversation,
                folder,
            })?;
            bytes.push(b'\n');
            ensure!(
                bytes.len() <= MAX_BYTES - CODE_LIMIT,
                "The file list or conversation is too large to move."
            );
            ensure!(
                code.len() <= CODE_LIMIT,
                "The move exceeds 50 MiB. Push your branch or reduce the files first."
            );
            bytes.extend(code);
            Ok::<_, anyhow::Error>(bytes)
        })
        .await??;
        {
            let mut e = self.inner.lock().unwrap();
            ensure!(
                target.still_linked(&e, environment),
                "This link changed. Choose the destination again."
            );
            let mut t = e.movable(thread, revision)?.clone();
            t.transfer = Some(ThreadTransfer::Sending {
                id: transfer,
                environment,
                label: label.clone(),
            });
            e.cancel_suggestion(thread);
            e.save(t, None)?;
        }
        match target.upload_move(bytes).await {
            Ok(id) => self
                .inner
                .lock()
                .unwrap()
                .record_delivery(thread, transfer, Some(id)),
            Err(error) => {
                // The response could have been lost after import. A durable
                // negative receipt also prevents an in-flight late arrival.
                let id=target.delegate::<Option<Id>>(Action::ResolveMove{transfer}).await
                    .with_context(||format!("Could not confirm delivery to {label}. Reconnect and check the move. {error}"))?;
                let event = self
                    .inner
                    .lock()
                    .unwrap()
                    .record_delivery(thread, transfer, id)?;
                if id.is_none() {
                    return Err(error);
                }
                Ok(event)
            }
        }
    }

    pub(crate) async fn resolve_move(&self, thread: Id) -> Result<Event> {
        let (transfer, target) = {
            let e = self.inner.lock().unwrap();
            let Some(ThreadTransfer::Sending {
                id, environment, ..
            }) = e.thread(thread)?.transfer
            else {
                bail!("This move has already finished.");
            };
            (id, e.move_target(environment)?.0)
        };
        let outcome = target
            .delegate::<Option<Id>>(Action::ResolveMove { transfer })
            .await?;
        self.inner
            .lock()
            .unwrap()
            .record_delivery(thread, transfer, outcome)
    }

    pub(crate) fn move_query(&self, grant: &Grant, action: Action) -> Result<Value> {
        let e = self.inner.lock().unwrap();
        e.require_links()?;
        ensure!(
            grant.active() && grant.permission.is_some(),
            "This link cannot move threads."
        );
        match action {
            Action::MoveProjects => {
                let projects = e
                    .state
                    .projects
                    .iter()
                    .map(|p| MoveProject {
                        id: p.id,
                        name: p.name.clone(),
                        root: p.path.clone(),
                        repository: p.repository.as_ref().map(|r| r.key.clone()),
                    })
                    .collect();
                Ok(json!(Projects {
                    projects,
                    scratch: e.scratch_root().is_ok()
                }))
            }
            Action::MoveBase { project } => {
                let root = project_root(&e, project)?.to_owned();
                drop(e);
                Ok(json!(git::head(&root)?))
            }
            Action::ResolveMove { transfer } => {
                Ok(json!(e.db.finish_move(grant.source, transfer, None)?))
            }
            _ => bail!("Unknown thread move request."),
        }
    }
}

fn project_root(e: &Engine, id: Id) -> Result<&Path> {
    e.state
        .projects
        .iter()
        .find(|p| p.id == id)
        .map(|p| p.path.as_path())
        .context("The destination project is no longer available.")
}

impl Server {
    pub(crate) fn receive_move(&self, grant: &Grant, bytes: &[u8]) -> Result<Id> {
        let permission = grant.permission.as_ref().context("Read-only link.")?;
        let (meta, code) = bytes.split_at(
            bytes
                .iter()
                .position(|b| *b == b'\n')
                .context("Missing move metadata.")?,
        );
        ensure!(
            meta.len() <= MAX_BYTES - CODE_LIMIT && code.len() <= CODE_LIMIT + 1,
            "This move is too large."
        );
        let Transfer {
            id: transfer,
            title,
            mut selection,
            group,
            conversation,
            folder,
        } = serde_json::from_slice(meta)?;
        let code = &code[1..];
        ensure!(
            !transfer.is_nil()
                && !conversation.is_empty()
                && conversation.len() <= 2000
                && serde_json::to_vec(&conversation)?.len() <= TEXT_LIMIT,
            "Invalid conversation."
        );
        ensure!(
            !title.trim().is_empty() && title.len() <= 4096 && !title.contains(char::is_control),
            "Invalid title."
        );
        for value in [&selection.provider, &selection.model, &selection.effort] {
            ensure!(
                value.len() <= 512 && !value.contains(char::is_control) && !value.starts_with('-'),
                "Invalid model selection."
            );
        }
        selection.model_options.clear();
        if delegation::rank(&selection.permission) > delegation::rank(permission) {
            selection.permission = permission.clone();
        }
        let id = Id::new_v4();
        let mut messages = Vec::with_capacity(conversation.len() + 1);
        for line in conversation {
            let mut m = Message::new(
                id,
                if line.user {
                    Role::User
                } else {
                    Role::Assistant
                },
                line.text,
            );
            m.timestamp = line.timestamp.clamp(0, now());
            m.imported = true;
            messages.push(m);
        }
        let label = grant.label.clone();
        messages.push(Message::new(
            id,
            Role::Notice,
            format!("Thread moved from {label}"),
        ));
        let (mut checkout, scratch, project, cwd) = {
            let e = self.inner.lock().unwrap();
            e.require_links()?;
            ensure!(grant.active(), "The link was revoked.");
            match folder {
                Folder::Git { project, trees } => {
                    let root = project_root(&e, project)?.to_owned();
                    let pref = e
                        .state
                        .options
                        .preferences
                        .get("worktree-directory")
                        .map_or("", String::as_str);
                    let base = workspace::worktree_directory(&e.root, pref)?;
                    drop(e);
                    let tree = git::unpack(&root, &base, trees, code)?;
                    let path = tree.path.clone();
                    (Some(tree), None, Some(project), path)
                }
                Folder::Scratch(files) => {
                    let root = e.scratch_root()?.to_owned();
                    drop(e);
                    let tmp = scratch::unpack(&root, files, code)?;
                    let path = tmp.path().to_owned();
                    (None, Some(tmp), None, path)
                }
            }
        };
        let mut e = self.inner.lock().unwrap();
        e.require_links()?;
        ensure!(grant.active(), "The link was revoked during the move.");
        if let (Some(project), Some(tree)) = (project, &checkout) {
            ensure!(
                project_root(&e, project)? == tree.repo,
                "The project moved during import."
            );
        }
        let group = group.filter(|g| {
            g.validate().is_ok()
                && !e.state.threads.iter().any(|t| {
                    t.group
                        .as_ref()
                        .is_some_and(|other| g.id == other.id && g != other)
                })
        });
        let needs_review = *permission != Permission::FullAccess;
        let thread = Thread {
            id,
            title,
            selection,
            project,
            cwd,
            group,
            transfer: Some(ThreadTransfer::Received {
                label,
                needs_review,
            }),
            updated: now(),
            created_at_ms: Some(chrono::Utc::now().timestamp_millis()),
            has_completed_run: Some(false),
            checkout_selected: Some(true),
            latest_user_at: messages.iter().rev().find_map(Message::user_timestamp),
            ..Default::default()
        };
        let recorded =
            e.db.finish_move(grant.source, transfer, Some((&thread, &messages)))?
                .context("The source cancelled this move.")?;
        if recorded != id {
            return Ok(recorded);
        }
        if let Some(dir) = scratch {
            let _ = dir.keep();
        }
        if let Some(tree) = &mut checkout {
            tree.accepted = true;
            if let Some(branch) = tree.branch.take()
                && let Some(record) =
                    worktree_cleanup::Record::capture(id, project, &tree.repo, branch, &tree.path)
            {
                let _ = e.db.remember_worktree(&record);
            }
        }
        e.publish(thread, None);
        Ok(id)
    }
}
