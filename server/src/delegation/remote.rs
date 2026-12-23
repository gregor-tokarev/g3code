//! The linked host owns the provider run. Its source keeps a read-only side
//! thread and watches the original delegation, never a later user turn.
use super::*;
use crate::transport::pairing::peers::{self, Action, Grant};
use std::sync::Weak;

pub(super) struct Destination {
    target: peers::Target,
    environment: Id,
    name: String,
    pub(super) limit: Selection,
}

#[derive(Serialize, Deserialize)]
struct Started {
    id: Id,
    turn: Id,
    selection: Selection,
    worktree_path: Option<PathBuf>,
    branch: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct State {
    status: DelegationStatus,
    result: Option<String>,
    question: Option<Question>,
}

impl Destination {
    pub(super) fn resolve(
        engine: &Engine,
        source: &Thread,
        input: &mut Launch,
    ) -> Result<Option<Self>> {
        let nested = input.target.environment_id.take();
        let top = input.environment_id.take();
        ensure!(
            top.is_none() || nested.is_none() || top == nested,
            "Conflicting environmentId values."
        );
        if let Some(path) = input.target.project_path.take() {
            ensure!(
                input.project_path.as_ref().is_none_or(|p| *p == path),
                "Conflicting project paths."
            );
            input.project_path = Some(path);
        }
        let Some(environment) = top.or(nested) else {
            ensure!(
                input.project_path.is_none(),
                "projectPath requires a linked environmentId."
            );
            return Ok(None);
        };
        let target = engine.delegation_target(environment)?;
        let link = engine
            .state
            .links
            .iter()
            .find(|l| l.id == environment)
            .context("Unknown environment link.")?;
        let grant = link
            .permission
            .as_ref()
            .context("Cannot delegate through a read-only link.")?;
        let mut limit = source.selection.clone();
        input.apply_access(&source.selection, &mut limit)?;
        if rank(&limit.permission) > rank(grant) {
            ensure!(
                input.runtime_mode.as_deref().unwrap_or("inherit") == "inherit",
                "Requested permission exceeds this link's access."
            );
            limit.permission = grant.clone();
        }
        Ok(Some(Self {
            target,
            environment,
            name: link.name.clone(),
            limit,
        }))
    }

    pub(super) async fn launch(
        self,
        input: Launch,
        parent_turn: Id,
        child: &mut Thread,
    ) -> Result<Peer> {
        let started: Started = self
            .target
            .delegate(Action::Delegate {
                input: Box::new(input),
                limit: Box::new(self.limit.clone()),
                parent_turn,
            })
            .await?;
        let peer = Peer {
            target: self.target,
            environment: self.environment,
            id: started.id,
            attached: false,
        };
        validate_access(&self.limit, &started.selection)?;
        let task = child.delegation.as_mut().unwrap();
        task.selection = started.selection.clone();
        child.selection = started.selection;
        task.branch = started.branch;
        task.worktree_path = started.worktree_path;
        task.remote = Some(RemoteTask {
            environment_id: self.environment,
            name: self.name,
            child_thread_id: started.id,
            child_run_id: Some(started.turn),
            question: None,
        });
        Ok(peer)
    }
}

impl Server {
    pub(crate) async fn accept_delegation(
        &self,
        grant: &Grant,
        input: Launch,
        limit: Selection,
        parent_turn: Id,
    ) -> Result<Value> {
        ensure!(
            input.environment_id.is_none() && input.target.environment_id.is_none(),
            "A machine link cannot forward to another machine."
        );
        let permission = grant.permission.as_ref().context("Read-only link.")?;
        ensure!(
            rank(&limit.permission) <= rank(permission),
            "Requested permission exceeds this link's access."
        );
        let path = if let Some(path) = &input.project_path {
            ensure!(
                path.is_absolute() && path.is_dir(),
                "Choose an existing absolute project path on the linked machine."
            );
            Some(path.canonicalize()?)
        } else {
            ensure!(
                input.isolation == Isolation::Shared,
                "Supply a projectPath on the linked machine for worktree delegation."
            );
            None
        };
        let (mut child, prompt, home) = {
            let e = self.inner.lock().unwrap();
            let selection = e.delegated_selection(&limit, &input)?;
            let prompt = input.prompt(selection)?;
            let project = e
                .state
                .projects
                .iter()
                .find(|p| Some(&p.path) == path.as_ref())
                .map(|p| p.id);
            let cwd = match path {
                Some(path) => path,
                None => e.scratch_folder(prompt.id, &prompt.text)?,
            };
            (
                input.child(parent_turn, &prompt, project, cwd),
                prompt,
                e.root.clone(),
            )
        };
        let mut tree = checkout(&mut child, home).await?;
        let id = child.id;
        let task = child.delegation.as_ref().unwrap();
        let started = Started {
            id,
            turn: prompt.id,
            selection: prompt.selection.clone(),
            branch: task.branch.clone(),
            worktree_path: task.worktree_path.clone(),
        };
        let mut engine = self.inner.lock().unwrap();
        engine.require_links()?;
        ensure!(grant.active(), "The link was revoked during launch.");
        engine.launch_turn(child, prompt)?;
        if let Some(tree) = &mut tree {
            tree.launched = true;
        }
        grant.remember(id);
        Ok(json!(started))
    }

    // Subscribe before reading state so even a very short run cannot lose
    // its completion between the initial response and the first wait.
    pub(crate) async fn peer_task(
        &self,
        id: Id,
        cancel: bool,
        question: Option<Id>,
    ) -> Result<Value> {
        let mut events = self.subscribe();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(25);
        let mut request_stop = cancel;
        loop {
            let state = {
                let mut e = self.inner.lock().unwrap();
                let t = e.thread(id)?;
                let task = t
                    .delegation
                    .as_ref()
                    .filter(|_| t.parent.is_none())
                    .context("Unknown linked task.")?;
                if request_stop
                    && task.status == DelegationStatus::Running
                    && t.active_turn == Some(task.turn)
                {
                    e.handle(Request::Interrupt(id))?;
                    request_stop = false;
                }
                let task = e.thread(id)?.delegation.as_ref().unwrap();
                State {
                    status: task.status,
                    result: task.result.clone(),
                    question: e
                        .runs
                        .get(&id)
                        .filter(|r| r.id == task.turn)
                        .and_then(|r| r.pending.clone()),
                }
            };
            if state.status != DelegationStatus::Running
                || !cancel && state.question.as_ref().map(|q| q.id) != question
            {
                return Ok(json!(state));
            }
            match tokio::time::timeout_at(deadline, events.recv()).await {
                Err(_) => return Ok(json!(state)),
                Ok(Err(broadcast::error::RecvError::Closed)) => bail!("Linked server stopped."),
                _ => {}
            }
        }
    }
}

pub(crate) struct Control(
    mpsc::Sender<Option<Reply>>,
    tokio_util::sync::CancellationToken,
);

impl Control {
    pub(crate) fn stopping(&self) -> bool {
        self.1.is_cancelled()
    }

    pub(crate) fn cancel(&self, reply: Option<Reply>) -> Result<()> {
        if let Err(error) = self.0.try_send(reply) {
            if let Some(reply) = error.into_inner() {
                let _ = reply.send(Err("Cancellation already in progress.".into()));
            }
            bail!("Cancellation already in progress.");
        }
        self.1.cancel();
        Ok(())
    }
}

pub(super) struct Peer {
    target: peers::Target,
    environment: Id,
    id: Id,
    attached: bool,
}

// If the parent was interrupted during launch, or the local save failed,
// stop the accepted child rather than leaving an untracked provider running.
impl Drop for Peer {
    fn drop(&mut self) {
        if !self.attached {
            let target = self.target.clone();
            let id = self.id;
            tokio::spawn(async move {
                let _ = target
                    .delegate::<State>(Action::Task {
                        id,
                        cancel: true,
                        question: None,
                    })
                    .await;
            });
        }
    }
}

impl Peer {
    pub(super) fn attach(
        mut self,
        owner: &Arc<Mutex<Engine>>,
        e: &mut Engine,
        mut child: Thread,
        prompt: Prompt,
    ) -> Result<()> {
        ensure!(
            self.target.still_linked(e, self.environment),
            "The link changed during launch."
        );
        let id = child.id;
        let turn = child.delegation.as_ref().unwrap().turn;
        child.running = true;
        child.active_turn = Some(turn);
        child.latest_turn = Some(turn);
        child.updated = now();
        let mut message = Message::new(id, Role::User, prompt.text);
        message.id = turn;
        message.agent_origin = true;
        message.selection = Some(Box::new(child.selection.clone()));
        e.save(child, Some(message))?;
        let (tx, rx) = mpsc::channel(1);
        e.remote_delegations
            .insert(id, Control(tx, Default::default()));
        self.attached = true;
        tokio::spawn(self.watch(Arc::downgrade(owner), id, rx));
        Ok(())
    }

    async fn watch(
        self,
        owner: Weak<Mutex<Engine>>,
        id: Id,
        mut stop: mpsc::Receiver<Option<Reply>>,
    ) {
        let mut question = None;
        loop {
            let request = |cancel| {
                self.target.delegate::<State>(Action::Task {
                    id: self.id,
                    cancel,
                    question,
                })
            };
            let (state, reply, stopping) = tokio::select! {
                biased;
                cancel = stop.recv() => {
                    let Some(reply) = cancel else {return};
                    (request(true).await, reply, true)
                }
                update = request(false) => (update, None, false),
            };
            let Some(owner) = owner.upgrade() else { return };
            let mut engine = owner.lock().unwrap();
            let state = match state {
                Ok(state) if self.target.still_linked(&engine, self.environment) => state,
                other => State {
                    status: DelegationStatus::Failed,
                    result: Some(format!(
                        "Lost contact with the linked task. It may still be running. {}",
                        other.err().map(|e| e.to_string()).unwrap_or_default()
                    )),
                    question: None,
                },
            };
            let done = state.status != DelegationStatus::Running;
            let pending = state.question.as_ref().map(|q| q.id);
            if done || pending != question {
                if let Err(error) = engine.sync_remote(id, state, stopping) {
                    engine.emit(Event::Error(format!(
                        "Could not update linked task. {error:#}"
                    )));
                }
                question = pending;
            }
            if let Some(reply) = reply {
                let _ = reply.send(
                    engine
                        .delegation_status(id, false)
                        .map_err(|e| e.to_string()),
                );
            }
            if done {
                return;
            }
        }
    }
}

impl Engine {
    fn sync_remote(&mut self, id: Id, state: State, stopping: bool) -> Result<()> {
        let mut child = self.thread(id)?.clone();
        let task = child.delegation.as_mut().context("Missing linked task")?;
        let remote = task.remote.as_mut().context("Missing remote host")?;
        remote.question = state.question;
        if state.status == DelegationStatus::Running {
            let pending = remote.question.is_some();
            self.save(child, None)?;
            if pending {
                self.answer_delegation_wait(id, false);
            }
            return Ok(());
        }
        self.remote_delegations.remove(&id);
        task.status = state.status;
        task.result = state.result;
        task.completed_at = Some(now());
        child.running = false;
        child.active_turn = None;
        child.updated = now();
        child.has_completed_run = Some(state.status != DelegationStatus::Cancelled);
        let role = match state.status {
            DelegationStatus::Completed => Role::Assistant,
            DelegationStatus::Cancelled => Role::Notice,
            _ => Role::Error,
        };
        let message = task.result.as_ref().map(|s| Message::new(id, role, s));
        let turn = task.turn;
        let error = (state.status != DelegationStatus::Completed)
            .then(|| task.result.clone())
            .flatten();
        self.save(child, message)?;
        self.emit(Event::TurnEnded(turn, error));
        if stopping {
            self.answer_delegation_wait(id, false);
            Ok(())
        } else {
            self.deliver_delegation(id)
        }
    }
}
