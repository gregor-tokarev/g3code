//! Desktop-only drafts for connections without permission to operate threads.
//! Handle draft commands before serialization. A viewer can type, navigate and
//! discard notes without creating a server thread or sending draft contents.
//! Never load these edits into a different route or a writable connection.
use super::*;
use anyhow::ensure;
use g3_server::transport::pairing::{Scope, permits};
use g3_server::{Edit, Id, Selection, Snapshot, Thread, WorkspaceAction, WorkspaceResult, now};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, io::ErrorKind};

#[derive(Serialize, Deserialize, Clone)]
struct Seed {
    project: Option<Id>,
    selection: Selection,
    created: i64,
}

#[derive(Serialize, Deserialize, Clone)]
struct Draft {
    seed: Option<Seed>,
    text: String,
    files: Vec<PathBuf>,
}

impl Draft {
    fn show(&self, thread: &mut Thread) {
        thread.draft.clone_from(&self.text);
        thread.draft_files.clone_from(&self.files);
    }
}

pub(super) struct Viewer {
    profile: Option<PathBuf>,
    scope: Option<Vec<Scope>>,
    drafts: Option<Local>,
}

struct Local {
    environment: Id,
    path: PathBuf,
    failed: bool,
    project_view: bool,
    projects: HashMap<Id, PathBuf>,
    scratch: Option<PathBuf>,
    threads: HashMap<Id, Thread>,
    drafts: HashMap<Id, Draft>,
}

impl Viewer {
    pub(super) fn is_local_writer(&self) -> bool {
        self.drafts.is_some()
    }

    pub(super) async fn offline(
        &mut self,
        requests: Receiver<Command>,
        events: Sender<Reply>,
    ) -> Result<()> {
        while let Ok(mut command) = requests.recv().await {
            let reply = self.handle(&mut command).unwrap_or_else(|| Reply {
                serial: Some(command.serial),
                event: Event::Error("Environment disconnected.".into()),
            });
            events.send(reply).await?;
        }
        Ok(())
    }

    pub(super) fn new(profile: Option<PathBuf>, endpoint: &Endpoint) -> Self {
        let profile = profile.map(|p| {
            p.join("viewer-drafts")
                .join(Endpoint::state_key(Some(endpoint)))
        });
        Self {
            profile,
            scope: None,
            drafts: None,
        }
    }

    pub(super) fn apply(&mut self, event: &mut Event) -> Result<()> {
        let Some(profile) = &self.profile else {
            return Ok(());
        };
        match event {
            Event::Snapshot(state) | Event::Resync(state, _) => {
                if let Some(scope) = &self.scope {
                    ensure!(
                        Some(scope) == state.client_scopes.as_ref(),
                        "Connection permissions changed. Reconnect to continue."
                    );
                }
                self.scope.clone_from(&state.client_scopes);
                if self
                    .scope
                    .as_ref()
                    .is_none_or(|v| v.contains(&Scope::Operate))
                {
                    return Ok(());
                }
                let local = self.drafts.get_or_insert_with(|| {
                    tokio::task::block_in_place(|| {
                        Local::load(
                            profile.join(format!("{}.json", state.environment_id)),
                            state.environment_id,
                        )
                    })
                });
                ensure!(
                    local.environment == state.environment_id,
                    "This environment changed. Reconnect to continue."
                );
                local.overlay(state);
            }
            Event::Thread(thread) => {
                if let Some(local) = &mut self.drafts {
                    local.remember(thread);
                }
            }
            Event::Removed(id) => {
                if let Some(local) = &mut self.drafts {
                    local.threads.remove(id);
                }
            }
            _ => {}
        }
        Ok(())
    }

    pub(super) fn handle(&mut self, command: &mut Command) -> Option<Reply> {
        let scopes = self.scope.as_ref()?;
        let serial = Some(command.serial);
        if let Some(drafts) = &mut self.drafts {
            match drafts.handle(&mut command.request) {
                Ok(Some(event)) => return Some(Reply { serial, event }),
                Err(err) => {
                    return Some(Reply {
                        serial,
                        event: Event::Error(err.to_string()),
                    });
                }
                Ok(None) => {}
            }
        }
        // Do not send any prohibited payload to the host. The server also
        // checks the same permission list for every received command.
        (!permits(scopes, &command.request)).then(|| Reply {
            serial,
            event: Event::Error("Your pairing permissions do not allow this action.".into()),
        })
    }
}

impl Local {
    fn load(path: PathBuf, environment: Id) -> Self {
        let stored = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).ok(),
            Err(e) if e.kind() == ErrorKind::NotFound => Some(HashMap::new()),
            Err(_) => None,
        };
        Self {
            environment,
            path,
            failed: stored.is_none(),
            drafts: stored.unwrap_or_default(),
            project_view: false,
            projects: HashMap::new(),
            scratch: None,
            threads: HashMap::new(),
        }
    }

    fn persist(&self) -> Result<()> {
        // Keep acknowledgement ordered with socket events, but let Tokio
        // run other connections while flushing the private draft file.
        tokio::task::block_in_place(|| self.write_drafts())
    }

    fn write_drafts(&self) -> Result<()> {
        use std::io::Write;
        ensure!(
            !self.failed,
            "Could not load local drafts. Your previous drafts were kept."
        );
        let dir = self
            .path
            .parent()
            .context("Missing local drafts directory.")?;
        let mut opts = std::fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut opts, 0o700);
        opts.recursive(true).create(dir)?;
        let mut temp = tempfile::NamedTempFile::new_in(dir)?;
        let saved = self
            .drafts
            .iter()
            .filter(|(_, entry)| {
                entry.seed.is_none() || !entry.text.is_empty() || !entry.files.is_empty()
            })
            .collect::<HashMap<_, _>>();
        let mut writer = std::io::BufWriter::new(&mut temp);
        serde_json::to_writer(&mut writer, &saved)?;
        writer.flush()?;
        drop(writer);
        temp.as_file().sync_all()?;
        temp.persist(&self.path)?;
        Ok(())
    }

    fn draft_thread(&self, id: Id, seed: &Seed) -> Option<Thread> {
        let cwd = match seed.project {
            Some(id) => self.projects.get(&id)?.clone(),
            None => self.scratch.clone()?,
        };
        Some(Thread {
            id,
            project: seed.project,
            selection: seed.selection.clone(),
            cwd,
            unsent: true,
            title: "New thread".into(),
            created_at_ms: Some(seed.created),
            updated: seed.created / 1000,
            ..Default::default()
        })
    }

    fn remember(&mut self, thread: &mut Thread) {
        if !thread.conversation_locked()
            && let Some(entry) = self.drafts.get(&thread.id).filter(|d| d.seed.is_none())
        {
            entry.show(thread);
        }
        self.threads.insert(thread.id, thread.clone());
    }

    fn overlay(&mut self, state: &mut Snapshot) {
        self.project_view = state.project_view;
        self.scratch.clone_from(&state.scratch_workspace_root);
        self.projects = state
            .projects
            .iter()
            .map(|p| (p.id, p.path.clone()))
            .collect();
        self.threads.clear();
        for thread in &mut state.threads {
            self.remember(thread);
        }
        for (&id, draft) in &self.drafts {
            if let Some(seed) = &draft.seed
                && !self.threads.contains_key(&id)
                && let Some(mut thread) = self.draft_thread(id, seed)
            {
                draft.show(&mut thread);
                self.threads.insert(id, thread.clone());
                state.threads.push(thread);
            }
        }
        state.threads.sort_by_key(|t| std::cmp::Reverse(t.updated));
    }

    fn is_new(&self, id: Id) -> bool {
        self.drafts.get(&id).is_some_and(|d| d.seed.is_some())
    }

    fn handle(&mut self, req: &mut Request) -> Result<Option<Event>> {
        let event = match req {
            Request::New {
                id,
                project,
                selection,
                checkout_from: None,
                group: None,
                ..
            } => {
                ensure!(!self.threads.contains_key(id), "This draft already exists.");
                let seed = Seed {
                    project: *project,
                    selection: selection.clone(),
                    created: chrono::Utc::now().timestamp_millis(),
                };
                let thread = self
                    .draft_thread(*id, &seed)
                    .context("The local draft’s project is no longer available.")?;
                self.drafts.insert(
                    *id,
                    Draft {
                        seed: Some(seed),
                        text: String::new(),
                        files: Vec::new(),
                    },
                );
                self.threads.insert(*id, thread.clone());
                Event::Thread(Box::new(thread))
            }
            Request::History(id) if self.is_new(*id) => Event::History(*id, vec![]),
            Request::Terminals(id) if self.is_new(*id) => Event::Terminals(*id, vec![], vec![]),
            Request::Workspace(id, action) if self.is_new(*id) => {
                let id = *id;
                if self.project_view
                    && let Some(project) = self.threads.get(&id).and_then(|t| t.project)
                {
                    *req = Request::ViewProject(
                        id,
                        project,
                        std::mem::replace(action, WorkspaceAction::Status),
                    );
                    return Ok(None);
                }
                if !matches!(action, WorkspaceAction::Status) {
                    bail!("Open a project on a compatible G3 host to browse files.");
                }
                Event::Workspace(id, WorkspaceResult::Status(Default::default()))
            }
            Request::Edit(id, Edit::Delete) if self.is_new(*id) => {
                if let Some(entry) = self.drafts.remove(id)
                    && let Err(err) = self.persist()
                {
                    self.drafts.insert(*id, entry);
                    return Err(err);
                }
                self.threads.remove(id);
                Event::Removed(*id)
            }
            Request::Edit(id, edit @ (Edit::Compose(..) | Edit::ReplaceUnsent { .. })) => {
                let mut thread = self
                    .threads
                    .get(id)
                    .context("The conversation is no longer available.")?
                    .clone();
                ensure!(
                    !thread.conversation_locked(),
                    "This copy of the thread is read-only."
                );
                let (text, files) = match edit {
                    Edit::Compose(text, files) => (text, files),
                    Edit::ReplaceUnsent {
                        revision,
                        text,
                        files,
                    } => {
                        ensure!(
                            thread.revision == *revision
                                && (text.is_empty() && files.is_empty()
                                    || thread.draft.is_empty() && thread.draft_files.is_empty()),
                            "The draft has changed."
                        );
                        (text, files)
                    }
                    _ => unreachable!(),
                };
                let updated = Draft {
                    seed: self.drafts.get(id).and_then(|d| d.seed.clone()),
                    text: text.clone(),
                    files: files.clone(),
                };
                updated.show(&mut thread);
                if updated.seed.is_some() {
                    thread.updated = now();
                }
                let previous = self.drafts.insert(*id, updated);
                if let Err(err) = self.persist() {
                    if let Some(old) = previous {
                        self.drafts.insert(*id, old);
                    } else {
                        self.drafts.remove(id);
                    }
                    return Err(err.context("Could not save this draft on your device."));
                }
                self.threads.insert(*id, thread.clone());
                Event::Thread(Box::new(thread))
            }
            _ => return Ok(None),
        };
        Ok(Some(event))
    }
}
