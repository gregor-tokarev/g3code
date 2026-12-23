mod actions;
mod auto_pull;
pub mod browser;
mod checkpoints;
mod delegation;
mod env;
pub use env::{hydrate_process_env, hydrate_process_env_with_options, shell_path};
pub mod gateway;
mod generators;
mod handoff;
pub mod html;
mod import;
mod mcp;
mod message_search;
mod multiple_models;
pub mod power;
pub mod protocol;
mod provider;
mod pulls;
mod quota;
mod recovery;
mod repositories;
mod resources;
mod schedule;
mod scratch;
pub mod search_filter;
mod setup;
mod store;
mod terminal;
mod thread_groups;
mod thread_read;
mod thread_transfer;
#[cfg(unix)]
pub use terminal::{PTY_HOLDER_ARG, run_pty_holder};
mod answers;
mod titles;
mod transcript;
pub mod triage;
pub mod usage_rates;
pub use titles::TextWriter;
pub mod transport;
mod workflows;
mod workspace;
mod worktree_cleanup;
pub use protocol::*;
#[cfg(unix)]
pub use provider::host::{PROVIDER_HOST_ARG, run_provider_host};
pub use reqwest as http_client;
pub use workspace::compare_file_names;

use anyhow::{Context, Result, ensure};
use provider::Update;
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex},
};
use tokio::sync::{broadcast, mpsc};

pub fn data_dir() -> Result<PathBuf> {
    if let Some(root) = std::env::var_os("G3_HOME") {
        return Ok(PathBuf::from(root));
    }
    Ok(dirs::home_dir()
        .context("Cannot locate home directory")?
        .join(".g3code"))
}

#[cfg(unix)]
fn short_hostname() -> Option<String> {
    let mut buf = [0u8; 256];
    // SAFETY: gethostname writes at most buf.len() bytes into buf.
    let rc = unsafe { nix::libc::gethostname(buf.as_mut_ptr().cast(), buf.len()) };
    if rc != 0 {
        return None;
    }
    let len = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    let name = std::str::from_utf8(&buf[..len]).ok()?.trim();
    let short = name.split('.').next().unwrap_or(name).trim();
    (!short.is_empty()).then(|| short.to_owned())
}

#[cfg(not(unix))]
fn short_hostname() -> Option<String> {
    std::process::Command::new("hostname")
        .arg("-s")
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
}

#[derive(Clone)]
pub struct Server {
    workspace_stop: tokio_util::sync::CancellationToken,
    git_jobs: tokio_util::task::TaskTracker,
    /// Scoped copies for paired clients retain their Git permission.
    restore_worktrees: bool,
    usage_scan: Arc<tokio::sync::Mutex<()>>,
    resources: resources::Sampler,
    inner: Arc<Mutex<Engine>>,
    events: broadcast::Sender<Event>,
    output: broadcast::Sender<Event>,
}

struct Engine {
    gateway: gateway::Registry,
    workflows: workflows::State,
    _lock: std::fs::File,
    peers: transport::pairing::peers::Outgoing,
    scheduling: bool,
    shutting_down: bool,
    next_wake: Option<i64>,
    loop_wake: Arc<tokio::sync::Notify>,
    root: PathBuf,
    db: store::Store,
    state: Snapshot,
    events: broadcast::Sender<Event>,
    output: broadcast::Sender<Event>,
    runs: HashMap<Id, provider::Run>,
    delegation_waiters: HashMap<Id, delegation::Reply>,
    preparing_delegations: std::collections::HashSet<(Id, String)>,
    remote_delegations: HashMap<Id, delegation::Control>,
    predicting: HashMap<Id, provider::Pending>,
    titles: HashMap<Id, titles::Pending>,
    // Preserve the order of messages that could not yet be written to SQLite.
    partial: indexmap::IndexMap<(Id, String), Message>,
    terminals: terminal::Terminals,
    busy: HashMap<Id, PathBuf>,
    setting_up: HashMap<Id, (Id, tokio_util::sync::CancellationToken)>,
    removing_worktrees: std::collections::HashSet<PathBuf>,
    updates: mpsc::Sender<(Id, Update)>,
    repository_probes: mpsc::UnboundedSender<(Id, PathBuf)>,
}

impl Server {
    pub fn open(root: PathBuf) -> Result<Self> {
        let _ = tokio_rustls::rustls::crypto::aws_lc_rs::default_provider().install_default();
        let mut dir = std::fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut dir, 0o700);
        dir.recursive(true).create(&root)?;
        let root = root.canonicalize()?;
        let lock = std::fs::File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(root.join("server.lock"))?;
        lock.try_lock().context(
            "Workspace is already in use. Connect to its server or use a different G3_HOME.",
        )?;
        let db = store::Store::open(&root)?;
        let mut state = db.load(&root)?;
        let peers = transport::pairing::peers::Outgoing::load(&db, &mut state)?;
        delegation::recover(&mut state, &db)?;
        // An open editor may still hold an undo record for a removed upload.
        // Only reclaim abandoned copies before accepting any connections.
        if let Err(error) = db.reclaim_uploads(&root, &state) {
            eprintln!("Could not check abandoned attachments. {error}");
        }
        let (repository_probes, probes) = mpsc::unbounded_channel();
        let managed_projects = root.join("projects");
        for project in &mut state.projects {
            let _ = repository_probes.send((project.id, project.path.clone()));
            project.file_defaults = workspace::project_defaults(&project.path);
            if project.badge.is_none()
                && project.path.starts_with(&managed_projects)
                && project.path.join("assets/icon.svg").is_file()
            {
                project.badge = Some(workspace::project_badge(&project.name));
            }
        }
        state.machine = std::env::var("HOSTNAME")
            .ok()
            .or_else(short_hostname)
            .unwrap_or_else(|| "Local".into());
        let (events, _) = broadcast::channel(1024);
        let (output, _) = broadcast::channel(256);
        let (updates, mut signals) = mpsc::channel(256);
        let loop_wake = Arc::new(tokio::sync::Notify::new());
        let resources = resources::Sampler::new(root.clone());
        let mut terminal_events = events.subscribe();
        let terminals =
            terminal::Terminals::restore(&root, &state.threads, (events.clone(), output.clone()))?;
        let inner = Arc::new(Mutex::new(Engine {
            gateway: gateway::Registry::load(&root),
            workflows: workflows::State::new(&root),
            _lock: lock,
            peers,
            scheduling: false,
            shutting_down: false,
            next_wake: state.threads.iter().filter_map(|thread| thread.wake).min(),
            loop_wake: loop_wake.clone(),
            root,
            db,
            state,
            events: events.clone(),
            output: output.clone(),
            runs: HashMap::new(),
            delegation_waiters: HashMap::new(),
            preparing_delegations: Default::default(),
            remote_delegations: HashMap::new(),
            predicting: HashMap::new(),
            titles: HashMap::new(),
            partial: Default::default(),
            terminals,
            busy: HashMap::new(),
            setting_up: HashMap::new(),
            removing_worktrees: std::collections::HashSet::new(),
            updates,
            repository_probes,
        }));
        let weak = Arc::downgrade(&inner);
        tokio::spawn(async move {
            let mut next_maintenance =
                tokio::time::Instant::now() + std::time::Duration::from_secs(15);
            let mut next_activity: Option<tokio::time::Instant> = None;
            loop {
                let sleep_until = {
                    let Some(inner) = weak.upgrade() else {
                        break;
                    };
                    let engine = inner.lock().unwrap();
                    let has_terminals = engine
                        .state
                        .threads
                        .iter()
                        .any(|t| !engine.terminals.list(t.id).is_empty());
                    let now_instant = tokio::time::Instant::now();
                    let mut deadline = next_maintenance;
                    if has_terminals {
                        let activity_at = *next_activity.get_or_insert_with(|| {
                            now_instant + std::time::Duration::from_millis(800)
                        });
                        deadline = deadline.min(activity_at);
                    } else {
                        next_activity = None;
                    }
                    if engine.scheduling
                        && let Some(wake_ts) = engine.next_wake
                    {
                        let secs = wake_ts.saturating_sub(now()).max(0) as u64;
                        deadline = deadline.min(now_instant + std::time::Duration::from_secs(secs));
                    }
                    deadline
                };
                tokio::select! {
                    Some((id, update)) = signals.recv() => {
                        let Some(inner) = weak.upgrade() else { break; };
                        let mut engine = inner.lock().unwrap();
                        if let Err(e) = engine.update(&inner, id, update) {
                            engine.emit(Event::Error(format!("{e:#}")));
                        }
                    }
                    r = terminal_events.recv() => match r {
                        Ok(Event::Closed(t, id)) => {
                            let Some(inner) = weak.upgrade() else { break; };
                            let mut engine = inner.lock().unwrap();
                            engine.terminals.reap(t, id);
                        }
                        Err(broadcast::error::RecvError::Lagged(_)) => {
                            let Some(inner) = weak.upgrade() else { break; };
                            let mut engine = inner.lock().unwrap();
                            engine.terminals.reap_closed();
                        }
                        Err(broadcast::error::RecvError::Closed) => break,
                        _ => {}
                    },
                    _ = loop_wake.notified() => {}
                    _ = tokio::time::sleep_until(sleep_until) => {
                        let Some(inner) = weak.upgrade() else { break; };
                        let activity_targets = {
                            let mut engine = inner.lock().unwrap();
                            let now_instant = tokio::time::Instant::now();
                            let targets = if next_activity.is_some_and(|at| now_instant >= at) {
                                next_activity = None;
                                Some(engine.terminals.activity_handles())
                            } else {
                                None
                            };
                            if engine.scheduling
                                && engine.next_wake.is_some_and(|deadline| deadline <= now())
                            {
                                engine.wake_snoozed();
                            }
                            if now_instant >= next_maintenance {
                                next_maintenance = now_instant + std::time::Duration::from_secs(15);
                                if engine.scheduling {
                                    if let Err(err) = engine.check_recovery() {
                                        engine.emit(Event::Error(err.to_string()));
                                    }
                                    if let Err(err) = engine.settle_inactive() {
                                        engine.emit(Event::Error(err.to_string()));
                                    }
                                    if let Err(err) = engine.run_due() {
                                        engine.emit(Event::Error(err.to_string()));
                                    }
                                    engine.compact_idle();
                                }
                            }
                            targets
                        };
                        if let Some(targets) = activity_targets {
                            tokio::task::spawn_blocking(move || {
                                terminal::Terminals::query_activity_handles(targets);
                            });
                        }
                    }
                }
            }
        });
        pulls::watch(Arc::downgrade(&inner));
        auto_pull::watch(Arc::downgrade(&inner));
        worktree_cleanup::watch(Arc::downgrade(&inner), resources.clone());
        workflows::watch(Arc::downgrade(&inner));
        // Mark installed Claude/Codex providers as checking synchronously so
        // early client snapshots show "Checking…" instead of flashing
        // "Not authenticated" during the 250ms startup deferral window.
        let startup_generations: HashMap<String, Id> = {
            let mut e = inner.lock().unwrap();
            let mut gens = HashMap::new();
            for entry in &mut e.state.providers {
                if matches!(entry.driver_name(), "Claude" | "Codex" | "Pi") && entry.installed {
                    let generation = Id::new_v4();
                    entry.health.checking = true;
                    entry.health.generation = generation;
                    gens.insert(entry.name.clone(), generation);
                }
            }
            gens
        };
        let deferred = Arc::downgrade(&inner);
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
            let Some(inner) = deferred.upgrade() else {
                return;
            };
            repositories::start(&inner, probes);
            Self::probe_sign_in_startup(&inner, startup_generations);
        });
        let server = Self {
            workspace_stop: Default::default(),
            git_jobs: tokio_util::task::TaskTracker::new(),
            restore_worktrees: true,
            usage_scan: Default::default(),
            resources,
            inner,
            events,
            output,
        };
        server.reconnect_links();
        Ok(server)
    }

    fn probe_sign_in_startup(
        inner: &Arc<Mutex<Engine>>,
        expected_generations: HashMap<String, Id>,
    ) {
        quota::refresh(inner);
        let installed = {
            let mut e = inner.lock().unwrap();
            let mut installed = Vec::new();
            let mut changed = false;
            let Engine { state, db, .. } = &mut *e;
            for entry in &mut state.providers {
                if matches!(entry.driver_name(), "Claude" | "Codex" | "Pi")
                    && let Ok(runtime) = provider::Runtime::load(db, entry)
                {
                    // Skip providers whose health probe was already superseded
                    // by an explicit refresh or config change during the first 250ms.
                    if let Some(&expected) = expected_generations.get(&entry.name) {
                        if entry.health.generation != expected {
                            continue;
                        }
                    } else if entry.health.checking || entry.health.checked_at != 0 {
                        continue;
                    }
                    let prev_installed = entry.installed;
                    let prev_checking = entry.health.checking;
                    let prev_checked = entry.health.checked_at;
                    entry.installed = which::which(&runtime.executable).is_ok();
                    if !entry.installed {
                        entry.ready = false;
                        entry.health = Default::default();
                        entry.health.checked_at = now();
                        if prev_installed || prev_checking || prev_checked == 0 {
                            changed = true;
                        }
                        continue;
                    }
                    if !prev_installed || !prev_checking {
                        changed = true;
                    }
                    entry.health.checking = true;
                    if entry.health.generation.is_nil() {
                        entry.health.generation = Id::new_v4();
                    }
                    installed.push((entry.clone(), runtime));
                }
            }
            if changed {
                e.emit(Event::Snapshot(e.state.clone()));
            }
            installed
        };
        for (mut p, runtime) in installed {
            let engine = Arc::downgrade(inner);
            tokio::spawn(async move {
                provider::check_provider(&mut p, false, runtime).await;
                if let Some(inner) = engine.upgrade() {
                    let mut e = inner.lock().unwrap();
                    if let Some(entry) = e
                        .state
                        .providers
                        .iter_mut()
                        .find(|v| v.name == p.name && v.installed)
                        && entry.health.generation == p.health.generation
                    {
                        *entry = p;
                        e.emit(Event::Snapshot(e.state.clone()));
                    }
                }
            });
        }
    }

    fn probe_sign_in(inner: &Arc<Mutex<Engine>>, refresh: bool) {
        quota::refresh(inner);
        let (installed, releases) = {
            let mut e = inner.lock().unwrap();
            let releases = refresh
                && e.state
                    .options
                    .preferences
                    .get("provider-checks")
                    .is_none_or(|v| v != "false");
            let mut installed = Vec::new();
            let mut changed = false;
            let Engine { state, db, .. } = &mut *e;
            for entry in &mut state.providers {
                if matches!(entry.driver_name(), "Claude" | "Codex" | "Pi")
                    && let Ok(runtime) = provider::Runtime::load(db, entry)
                {
                    let prev_installed = entry.installed;
                    let prev_checking = entry.health.checking;
                    let prev_checked = entry.health.checked_at;
                    entry.installed = which::which(&runtime.executable).is_ok();
                    if !entry.installed {
                        entry.ready = false;
                        entry.health = Default::default();
                        entry.health.checked_at = now();
                        if prev_installed || prev_checking || prev_checked == 0 {
                            changed = true;
                        }
                        continue;
                    }
                    if !prev_installed || !prev_checking {
                        changed = true;
                    }
                    entry.health.checking = true;
                    entry.health.generation = Id::new_v4();
                    installed.push((entry.clone(), runtime));
                }
            }
            if refresh || changed {
                e.emit(Event::Snapshot(e.state.clone()));
            }
            (installed, releases)
        };
        for (mut p, runtime) in installed {
            let engine = Arc::downgrade(inner);
            tokio::spawn(async move {
                provider::check_provider(&mut p, releases, runtime).await;
                if let Some(inner) = engine.upgrade() {
                    let mut e = inner.lock().unwrap();
                    if let Some(entry) = e
                        .state
                        .providers
                        .iter_mut()
                        .find(|v| v.name == p.name && v.installed)
                        && entry.health.generation == p.health.generation
                    {
                        // The generation ties both the status and model list
                        // to this provider's configuration at probe time.
                        *entry = p;
                        e.emit(Event::Snapshot(e.state.clone()));
                    }
                }
            });
        }
    }
    pub fn enable_scheduling(&self) {
        let mut engine = self.inner.lock().unwrap();
        engine.scheduling = true;
        engine.loop_wake.notify_one();
    }
    pub fn git_in_progress(&self) -> bool {
        !self.git_jobs.is_empty()
    }
    /// Only the owner of an embedded or standalone engine calls this. Losing
    /// a client connection (including an SSH tunnel) must leave agents alive.
    pub async fn shutdown_runs(&self) {
        self.workspace_stop.cancel();
        self.git_jobs.close();
        let finished = {
            let mut engine = self.inner.lock().unwrap();
            engine.shutting_down = true;
            engine.scheduling = false;
            engine.titles.clear();
            engine.predicting.clear();
            engine
                .runs
                .values()
                .map(|run| {
                    run.stop.cancel();
                    run.finished.clone()
                })
                .collect::<Vec<_>>()
        };
        let _ = tokio::time::timeout(std::time::Duration::from_secs(8), async {
            for signal in finished {
                signal.cancelled().await;
            }
            self.git_jobs.wait().await;
        })
        .await;
    }
    /// Direct synchronous snapshot plus optional thread history for
    /// zero-round-trip initial hydration in an embedded desktop window.
    pub fn initial_snapshot_and_history(
        &self,
        target_thread: Option<Id>,
    ) -> (Snapshot, Option<(Id, Vec<Message>)>) {
        let engine = self.inner.lock().unwrap();
        let snapshot = engine.state.clone();
        let history = target_thread
            .filter(|id| {
                engine
                    .state
                    .threads
                    .iter()
                    .any(|t| t.id == *id && !t.unsent)
            })
            .and_then(|id| engine.history_sync(id).ok().map(|messages| (id, messages)));
        (snapshot, history)
    }
    /// Direct synchronous history read for an embedded desktop window.
    pub fn history_sync(&self, id: Id) -> Result<Vec<Message>> {
        self.inner.lock().unwrap().history_sync(id)
    }
    pub fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.events.subscribe()
    }
    /// Capture a new subscription and the matching state under the same
    /// engine lock, so thread changes cannot disappear between the two.
    pub fn resync(&self, receiver: &mut broadcast::Receiver<Event>) -> Event {
        let e = self.inner.lock().unwrap();
        *receiver = self.subscribe();
        let questions = e.runs.values().filter_map(|r| r.pending.clone()).collect();
        Event::Resync(e.state.clone(), questions)
    }
    pub async fn request(&self, req: Request) -> Result<Event> {
        self.request_at(req, None).await
    }
    fn begin_interrupt(
        &self,
        id: Id,
    ) -> Result<impl Future<Output = Result<Event>> + Send + 'static + use<>> {
        let mut engine = self.inner.lock().unwrap();
        engine.handle(Request::Interrupt(id))?;
        let finished = engine.runs.get(&id).map(|run| run.finished.clone());
        Ok(async move {
            if let Some(finished) = finished {
                tokio::time::timeout(std::time::Duration::from_secs(15), finished.cancelled())
                    .await
                    .context(
                        "Stop requested. Waiting for the agent to exit and the turn to be saved.",
                    )?;
            }
            Ok(Event::Ok)
        })
    }
    async fn request_at(&self, req: Request, expected: Option<PathBuf>) -> Result<Event> {
        if let Request::SubmitModels(id, batch) = req {
            return self.submit_models(id, *batch, expected).await;
        }
        self.request_one(req, expected, None).await
    }
    async fn request_one(
        &self,
        req: Request,
        expected: Option<PathBuf>,
        batch_base: Option<setup::BatchBase>,
    ) -> Result<Event> {
        if matches!(
            req,
            Request::ReadTranscript(_) | Request::AttachTranscript { .. }
        ) {
            return self.transcript_request(req).await;
        }
        if let Request::SearchMessages(query) = req {
            return message_search::search(self, query).await;
        }
        if matches!(req, Request::ReadUsageHistory) {
            let guard = self
                .usage_scan
                .clone()
                .try_lock_owned()
                .context("Usage history is already refreshing. Try again shortly.")?;
            let engine = self.inner.clone();
            return tokio::task::spawn_blocking(move || {
                let _guard = guard;
                import::history::read(&engine).map(Event::UsageHistory)
            })
            .await?;
        }
        if let Request::Link(action) = req {
            return self.link_request(action).await;
        }
        if let Request::Interrupt(id) = req {
            return self.begin_interrupt(id)?.await;
        }
        if let Request::Generator(command) = req {
            return self.generator_request(command).await;
        }
        if matches!(req, Request::HostResources) {
            // A timed-out telemetry probe only hides the optional gauges.
            return Ok(Event::HostResources(self.resources.read().await.ok()));
        }
        let pending = match req {
            Request::Steer(id, turn, ref text) => Some(self.inner.lock().unwrap().steer(
                id,
                turn,
                text.clone(),
                None,
            )?),
            Request::SteerQueued(id, turn, key) => {
                let mut engine = self.inner.lock().unwrap();
                engine.check_queued_edit(id, key)?;
                let thread = engine.thread(id)?;
                let prompt = thread
                    .queue
                    .iter()
                    .find(|p| p.id == key)
                    .context("No queued message")?;
                ensure!(
                    prompt.selection == thread.selection
                        && prompt.files.is_empty()
                        && side_links(&prompt.text).next().is_none()
                        && reviews(&prompt.text).next().is_none(),
                    "Send this queued message in its own turn"
                );
                let text = prompt.text.clone();
                Some(engine.steer(id, turn, text, Some(key))?)
            }
            _ => None,
        };
        if let Some(reply) = pending {
            return reply.await.context(
                "Turn ended before steering was confirmed. Check the conversation before retrying.",
            )?;
        }
        let mut progress = if let Request::SubmitInWorktree(id, _, prompt) = &req {
            let mut job = setup::Setup::start(self, *id, prompt.id)?;
            job.batch_base = batch_base;
            Some(job)
        } else {
            None
        };
        let inner = self.inner.clone();
        let restore_worktrees = self.restore_worktrees;
        let stop = progress
            .as_ref()
            .map_or_else(|| self.workspace_stop.clone(), |job| job.cancelled.clone());
        let modifying = match &req {
            Request::Workspace(_, action) => action.writes_git(),
            Request::SubmitInWorktree(..)
            | Request::CheckoutPull { .. }
            | Request::CreateProject { .. }
            | Request::OpenProjectFolder {
                origin: Some(_), ..
            }
            | Request::RecoverWorkspace { .. }
            | Request::RemoveUnusedWorktree(_) => true,
            _ => false,
        };
        let guard = modifying.then(|| self.git_jobs.token());
        tokio::task::spawn_blocking(move || workspace::STOP.sync_scope(stop, || {
            let _guard = guard;
            if let Some(id) = worktree_cleanup::launch_target(&req) {
                return worktree_cleanup::dispatch(&inner, id, req, restore_worktrees);
            }
            if matches!(req, Request::ListUnusedWorktrees | Request::RemoveUnusedWorktree(_)) {
                return worktree_cleanup::handle(&inner, req);
            }
            if let Request::CheckoutPull {project,url,head,separate,selection}=req {
                return pulls::checkout(&inner,project,url,head,separate,selection);
            }
            if let Request::PullDiff(url) = req {
                let root = inner.lock().unwrap().root.clone();
                return Ok(Event::PullDiff(workspace::pull_diff(&root, &url)?));
            }
            if let Request::PullDetail(url) = req {
                let root = inner.lock().unwrap().root.clone();
                return Ok(Event::PullDetail(workspace::pull_detail(&root, &url)?));
            }
            if let Request::Inbox {
                project,
                pull_requests,
            } = req
            {
                let path = inner
                    .lock()
                    .unwrap()
                    .state
                    .projects
                    .iter()
                    .find(|p| p.id == project)
                    .context("Project is no longer available")?
                    .path
                    .clone();
                return Ok(Event::Inbox(
                    project,
                    workspace::inbox(&path, pull_requests)?,
                ));
            }
            if let Request::RefreshProjectFile(id) = req {
                let path = inner.lock().unwrap().state.projects.iter().find(|p| p.id == id)
                    .context("Project is no longer available")?.path.clone();
                let defaults = workspace::project_defaults(&path);
                repositories::refresh(&inner, id, &path);
                inner.lock().unwrap().apply_file_defaults(&path, defaults);
                return Ok(Event::Ok);
            }
            if let Request::SourceTools = req {
                let root = inner.lock().unwrap().root.clone();
                return Ok(workspace::source_tools(&root));
            }
            if let Request::ProjectSources = req {
                let root = inner.lock().unwrap().root.clone();
                let github = workspace::github_login(&root);
                return Ok(Event::ProjectSources {
                    root: root.join("projects"),
                    github_unknown: github.is_none() && workspace::legacy_github_cli(&root),
                    github,
                });
            }
            if let Request::GithubRepository(repository) = req {
                let root = inner.lock().unwrap().root.clone();
                let (name, url) = workspace::lookup_repository(&root, &repository)?;
                return Ok(Event::GithubRepository { name, url });
            }
            if let Request::BrowseFolders(path) = req {
                return Ok(Event::Folders(workspace::browse_folders(&path)?));
            }
            if let Request::TrackFolder { project, path, add } = req {
                return repositories::track(&inner, project, &path, add);
            }
            if let Request::ViewProject(draft,project,action)=req{
                return repositories::view_project(&inner,draft,project,action);
            }
            if let Request::ProjectFile(id, project, action) = req {
                let event =
                    repositories::project_file(&inner, id, project, action, expected.as_deref())?;
                if let Event::Workspace(id, WorkspaceResult::Paths { files, directories }) = event {
                    let root = inner
                        .lock()
                        .unwrap()
                        .state
                        .projects
                        .iter()
                        .find(|p| p.id == project)
                        .map(|p| p.path.clone());
                    let ignored = root
                        .as_deref()
                        .map(|root| workspace::git_ignored(root, &files, &directories))
                        .unwrap_or_default();
                    return Ok(Event::Workspace(
                        id,
                        WorkspaceResult::ExplorerPaths {
                            files,
                            directories,
                            ignored,
                        },
                    ));
                }
                return Ok(event);
            }
            if let Request::DesktopTree(id, ..) | Request::DesktopRead(id, ..) = &req {
                let check = || -> Result<()> {
                    let e = inner.lock().unwrap();
                    let thread = e.thread(*id)?;
                    ensure!(expected.as_ref() == Some(&thread.cwd), "Workspace changed during operation");
                    Ok(())
                };
                check()?;
                let result = workspace::desktop_files(&req)?;
                check()?;
                return Ok(Event::Workspace(*id, result));
            }
            if let Request::Repository(id, path, action) = req {
                return repositories::review(&inner, id, &path, action);
            }
            if let Request::RecoverWorkspace {thread, previous, project, path} = req {
                return repositories::recover(&inner,thread,&previous,project,&path);
            }
            if let Request::OpenProjectFolder {
                path,
                create,
                origin,
            } = req
            {
                let path = workspace::open_project_folder(&path, create, origin.as_deref())?;
                return inner.lock().unwrap().handle(Request::AddProject(path));
            }
            if let Request::CreateProject {
                name,
                origin,
                publish,
            } = req
            {
                let root = inner.lock().unwrap().root.clone();
                if let Some(url) = origin {
                    let path = workspace::create_project(&root, &name, &url)?;
                    return inner.lock().unwrap().handle(Request::AddProject(path));
                }
                let (path, warning) = workspace::new_project(&root, &name, publish.as_deref())?;
                let project = inner.lock().unwrap().add_project(path, Some(name))?;
                return Ok(Event::CreatedProject(project, warning));
            }
            if let Request::Import { id, project, path } = req {
                let imported=import::read(&path, id)?;
                let t = inner.lock().unwrap().import_thread(id, project, imported, None)?;
                return Ok(Event::Thread(Box::new(t)));
            }
            if let Request::ScanHistory(sources) = req {
                return import::scan(&inner, &sources);
            }
            if let Request::ImportHistory { sources, sessions } = req {
                return import::selected(&inner, &sources, sessions);
            }
            let (req,first_prompt)=match req {
                Request::SubmitInWorktree(id,worktree,prompt)=>(Request::Workspace(id, WorkspaceAction::Worktree(*worktree)),Some(prompt)),
                req=>(req,None),
            };
            if let Request::Workspace(id, mut action) = req {
                let changing = matches!(
                    action,
                    WorkspaceAction::Switch(_)
                        | WorkspaceAction::SwitchRemote(_)
                        | WorkspaceAction::UseCheckout(_)
                        | WorkspaceAction::UsePreviousCheckout(_)
                        | WorkspaceAction::Branch(_)
                        | WorkspaceAction::CommitChanges{..}
                        | WorkspaceAction::Worktree(_)
                        | WorkspaceAction::Publish(_)
                        | WorkspaceAction::Pull
                );
                let writing = changing || matches!(action,
                    WorkspaceAction::Save(..) | WorkspaceAction::Stage(_) | WorkspaceAction::Unstage(_)
                        | WorkspaceAction::Commit(_) | WorkspaceAction::Init);
                let (cwd, root, discovery) = {
                    let mut e = inner.lock().unwrap();
                    let t = e.thread(id)?;
                    if let Some(record) = e.db.worktree_at(&t.cwd)? {
                        if matches!(action, WorkspaceAction::Status) && workspace::missing_folder(&t.cwd)? {
                            return Ok(Event::Workspace(id, WorkspaceResult::Status(record.missing_status(restore_worktrees))));
                        }
                        record.verify_checkout()?;
                    }
                    if t.conversation_locked() && (writing || matches!(action, WorkspaceAction::LinkPull(_)
                        | WorkspaceAction::ChangePull { .. } | WorkspaceAction::Push | WorkspaceAction::PushReviewed(_)
                        | WorkspaceAction::NewPullRequest(..))) {
                        anyhow::bail!("This copy of the thread is read-only.");
                    }
                    let path = t.cwd.clone();
                    if e.scratch_draft(t) {
                        use WorkspaceAction as A;
                        match action {
                            A::Files(_) | A::RecentFiles | A::MentionPaths | A::Read(_) | A::Save(..) | A::Find(_)
                            | A::SearchContents(..) | A::Skills | A::SkillCatalog | A::ProviderSkills { .. } | A::LinkPull(_) => {}
                            A::Status => return Ok(Event::Workspace(id, WorkspaceResult::Status(Default::default()))),
                            A::Scripts => return Ok(Event::Workspace(id, WorkspaceResult::Scripts(Default::default()))),
                            _ => anyhow::bail!("Choose a project before using Git."),
                        }
                    }
                    if let WorkspaceAction::UsePreviousCheckout(ref previous) = action {
                        ensure!(t.unsent && t.project.is_some() && e.state.threads.iter().any(|other|
                            other.id!=id && other.project==t.project && !other.unsent && other.cwd==*previous),
                            "That previous worktree is no longer in this project.");
                    }
                    if matches!(action,WorkspaceAction::UseCheckout(_)) {
                        ensure!(t.unsent && t.project.is_some() && t.planned_worktree.is_none(), "Select a checkout in a new draft.");
                    }
                    if let Some(prompt)=&first_prompt {
                        let plan=t.planned_worktree.as_ref().context("Worktree selection changed. Check the draft and try again.")?;
                        ensure!(!t.has_live_provider() && t.queue.is_empty() && t.project.is_some(),"Workspace in use");
                        ensure!(matches!(&action,WorkspaceAction::Worktree(WorktreeRequest::Create{start_ref,start_remote,from_remote,..})
                            if start_ref==&plan.start_ref && start_remote==&plan.start_remote && *from_remote==plan.from_remote),"The selected starting branch changed.");
                        e.validate(t,prompt)?;
                    }
                    ensure!(
                        expected.is_none_or(|cwd| cwd == path),
                        "Workspace changed before operation"
                    );
                    if let WorkspaceAction::TurnDiff(turn, ignore) = action {
                        let result = |patch| Event::Workspace(id, WorkspaceResult::Diff(patch));
                        // A saved reply can still have running commands. Use
                        // the live baseline until the last command finishes.
                        let baseline = e.runs.get(&id).filter(|r| r.id == turn)
                            .and_then(|r| r.baseline.get()).cloned();
                        if baseline.is_none() && t.checkpoints.iter().any(|c| c.turn == turn) {
                            return Ok(result(e.db.turn_diff(id, turn, ignore)?));
                        }
                        ensure!(t.active_turn == Some(turn), "Turn unavailable in this checkout");
                        drop(e);
                        let Some(before) = baseline else { return Ok(result(String::new())) };
                        let patch = tokio::runtime::Handle::current().block_on(before.finish());
                        let e = inner.lock().unwrap();
                        let t = e.thread(id)?;
                        ensure!(t.cwd == path, "Workspace changed during operation");
                        // Completion may have raced the scan. The final saved
                        // patch wins, as does the last good patch if a scan fails.
                        if (t.active_turn != Some(turn) || patch.is_none())
                            && t.checkpoints.iter().any(|c| c.turn == turn) {
                            return Ok(result(e.db.turn_diff(id, turn, ignore)?));
                        }
                        ensure!(t.active_turn == Some(turn), "Turn unavailable in this checkout");
                        let text=patch.map_or_else(String::new,|patch| {
                            if ignore {patch.ignore_space.unwrap_or(patch.full)} else {patch.full}
                        });
                        return Ok(result(checkpoints::review_path_headers(text)));
                    }
                    ensure!(
                        action.concurrent_read() || !e.busy.values().any(|p| p == &path),
                        "Checkout operation in progress"
                    );
                    if let (Some(job), Some(prompt), WorkspaceAction::Worktree(WorktreeRequest::Create {branch, cwd, ..})) =
                        (&mut progress, &first_prompt, &mut action)
                    {
                        ensure!(*cwd == path, "The checkout changed. Reopen New worktree.");
                        job.start_naming(&e, t, prompt, branch)?;
                    }
                    if changing {
                        let safe_while_idle = matches!(action, WorkspaceAction::CommitChanges {feature:false,..} | WorkspaceAction::Publish(_));
                        ensure!(
                            !e.state.threads.iter().any(|t| t.cwd == path
                                && (t.running || t.background_only && !safe_while_idle
                                    || !t.queue.is_empty()
                                    || t.tasks.iter().any(|a| a.next.is_some()))),
                            "A thread is using this checkout"
                        );
                    }
                    let choice = match &action {
                        WorkspaceAction::SkillCatalog => Some(&t.selection.provider),
                        WorkspaceAction::ProviderSkills { provider, .. } => Some(provider),
                        _ => None,
                    };
                    let discovery = choice.map(|name| {
                        if let Some(p) = e.state.providers.iter().find(|p| p.name == *name) {
                            let runtime = provider::Runtime::load(&e.db, p).ok();
                            let extra = if p.installed && p.driver_name() == "Codex" {
                                p.arguments
                                    .get(2..)
                                    .map(<[String]>::to_vec)
                                    .unwrap_or_default()
                            } else {
                                Vec::new()
                            };
                            workspace::skills::Discovery {
                                driver: p.driver_name().to_owned(),
                                installed: p.installed,
                                runtime,
                                extra,
                            }
                        } else {
                            workspace::skills::Discovery {
                                driver: name.clone(),
                                installed: false,
                                runtime: None,
                                extra: Vec::new(),
                            }
                        }
                    });
                    if writing {
                        e.busy.insert(id, path.clone());
                    }
                    (path, e.root.clone(), discovery)
                };
                if matches!(action, WorkspaceAction::SkillCatalog | WorkspaceAction::ProviderSkills { .. }) {
                    let result = workspace::skills::result(&cwd, &action, discovery)?;
                    ensure!(inner.lock().unwrap().thread(id)?.cwd == cwd, "Workspace changed during operation");
                    return Ok(Event::Workspace(id, result));
                }
                let selecting_branch = matches!(action, WorkspaceAction::Switch(_) | WorkspaceAction::SwitchRemote(_) | WorkspaceAction::Branch(_));
                let modules = match &action {
                    WorkspaceAction::Worktree(WorktreeRequest::Create { submodules, .. }) => *submodules,
                    _ => Submodules::Skip,
                };
                let mut new_branch = match &action {
                    WorkspaceAction::Worktree(WorktreeRequest::Create { branch, .. } | WorktreeRequest::Manual(branch)) => Some(branch.clone()),
                    _ => None,
                };
                let value = match (&mut progress,action){
                    (Some(progress),WorkspaceAction::Worktree(request))=>workspace::create_worktree(&cwd,&root,request,Some(progress)),
                    (_,action)=>workspace::execute(&cwd,&root,action),
                };
                let value = match value {
                    Ok(WorkspaceResult::Paths { files, directories }) => {
                        let ignored = workspace::git_ignored(&cwd, &files, &directories);
                        Ok(WorkspaceResult::ExplorerPaths {
                            files,
                            directories,
                            ignored,
                        })
                    }
                    other => other,
                };
                if let (Some(job), Some(branch), Ok(WorkspaceResult::Worktree(path))) =
                    (progress.as_mut(), new_branch.as_mut(), &value)
                {
                    job.finish_naming(path, branch);
                }
                let defaults = match &value {
                    Ok(WorkspaceResult::Saved(path, _))
                        if matches!(
                            path.strip_prefix(&cwd).unwrap_or(path).to_str(),
                            Some("g3.json" | "t3.json")
                        ) =>
                    {
                        Some(workspace::project_defaults(&cwd))
                    }
                    _ => None,
                };
                let mut e = inner.lock().unwrap();
                if let Some(defaults) = defaults {
                    e.apply_file_defaults(&cwd, defaults);
                }
                if writing {
                    e.busy.remove(&id);
                }
                ensure!(
                    e.thread(id)?.cwd == cwd,
                    "Workspace changed during operation"
                );
                let result = value?;
                // Read the live registration, independent of remotes and of
                // any cached status reply from before a concurrent switch.
                if (changing || matches!(&result, WorkspaceResult::Status(_)))
                    && let Some(record) = e.db.worktree_at(&cwd)?
                {
                    let branch = record.verify_checkout()?;
                    record.remember_branch(&e, &branch)?;
                }
                if selecting_branch && !e.thread(id)?.has_checkout_selection() {
                    let mut t = e.thread(id)?.clone();
                    t.checkout_selected = Some(true);
                    e.save(t, None)?;
                }
                if let WorkspaceResult::Linked(pull) = &result {
                    let mut t = e.thread(id)?.clone();
                    pull.clone().update_links(&mut t.linked_pulls);
                    e.save(t, None)?;
                }
                if let WorkspaceResult::SelectedCheckout(path) | WorkspaceResult::Worktree(path) | WorkspaceResult::WorktreeWarning(path, _) =
                    &result
                {
                    ensure!(!e.removing_worktrees.iter().any(|root| path.starts_with(root)) && path.is_dir(), "This checkout is no longer available.");
                    if let Some(branch) = new_branch {
                        // A failure to record ownership must never orphan an already-created checkout.
                        if let Some(mut record) = worktree_cleanup::Record::capture(id, e.thread(id)?.project, &cwd, branch, path) {
                            record.submodules = modules;
                            let _ = e.db.remember_worktree(&record);
                        }
                    }
                    let mut t = e.thread(id)?.clone();
                    if t.cwd != *path { t.checkpoints.clear(); t.latest_turn=None; }
                    t.cwd = path.clone();
                    t.checkout_selected = Some(true);
                    t.planned_worktree=None;
                    t.clear_sessions();
                    e.terminals.close_thread(id);
                    e.save(t, None)?;
                }
                if let WorkspaceResult::Worktree(path) = &result {
                    if let Some(job) = &progress { job.check()?; }
                    let setup = e.run_project_action(id, false)?;
                    if let Some(action) = &setup {
                        // The setup action owns the checkout until its blocking
                        // phase completes. Never wait under the engine lock.
                        e.busy.insert(id, path.clone());
                        drop(e);
                        let result = action.wait(progress.as_ref());
                        e = inner.lock().unwrap();
                        e.busy.remove(&id);
                        if let Err(error) = result {
                            e.terminals.close(id, action.terminal);
                            let detail = format!("{error:#}");
                            anyhow::bail!("Worktree created. {}. Check the worktree before sending again. Setup will not rerun automatically.", detail.trim_end_matches('.'));
                        }
                        ensure!(e.thread(id)?.cwd == *path, "The worktree changed while running setup.");
                    }
                    if let Some(job) = progress.as_mut() {
                        job.complete(setup.is_none().then_some("skipped"));
                    }
                }
                if let Some(prompt)=first_prompt {
                    if let WorkspaceResult::WorktreeWarning(_,warning)=result {anyhow::bail!("Worktree created. {warning}. Check the worktree before sending again. Setup will not rerun automatically.");}
                    ensure!(matches!(result,WorkspaceResult::Worktree(_)),"No worktree created");
                    if let Some(job)=progress.as_ref(){job.check()?;}
                    return e.handle(Request::SubmitDraft(id,prompt));
                }
                return Ok(Event::Workspace(id, result));
            }
            let mut req = req;
            if let Request::New { project: Some(project), planned_worktree, .. } = &mut req
                && planned_worktree.is_some()
            {
                // Probe the default for new drafts outside the engine lock. Never
                // change a user's explicit checkout selection on an existing draft.
                let (path, first_managed_thread) = {
                    let engine = inner.lock().unwrap();
                    let path = &engine.state.projects.iter().find(|p| p.id == *project)
                        .context("Project is no longer available")?.path;
                    let settings = &engine.state.options.preferences;
                    let first = path.parent() == Some(engine.root.join("projects").as_path())
                        && settings.contains_key("workspace")
                        && !settings.contains_key(&format!("workspace.{project}"))
                        && !engine.state.threads.iter().any(|t| t.project == Some(*project));
                    (path.clone(), first)
                };
                if first_managed_thread || !workspace::has_checkout(&path)? {
                    *planned_worktree = None;
                }
            }
            let refresh = matches!(
                req,
                Request::RefreshProviders | Request::AddAgent { .. } | Request::RemoveAgent(_) | Request::SetProviderVariable {..} | Request::SetProviderRuntime{..} | Request::ResetProvider(_)
            );
            let refresh_quotas = matches!(req, Request::AddQuotaSource { .. } | Request::RefreshQuotas);
            let result = inner.lock().unwrap().handle(req);
            if refresh_quotas && result.is_ok() {
                quota::refresh(&inner);
            }
            if refresh && result.is_ok() {
                Self::probe_sign_in(&inner, true);
            }
            result
        }))
        .await?
    }
}

impl Engine {
    fn emit(&self, event: Event) {
        let _ = self.events.send(event);
    }
    fn thread(&self, id: Id) -> Result<&Thread> {
        self.state
            .threads
            .iter()
            .find(|t| t.id == id)
            .context("Unknown thread")
    }
    fn cwd(&self, project: Option<Id>, id: Id) -> Result<PathBuf> {
        match project {
            Some(key) => Ok(self
                .state
                .projects
                .iter()
                .find(|p| p.id == key)
                .context("Unknown project")?
                .path
                .clone()),
            None => {
                let path = self
                    .scratch_root()?
                    .join(chrono::Local::now().format("%Y-%m-%d").to_string())
                    .join(id.to_string());
                std::fs::create_dir_all(&path)?;
                Ok(path)
            }
        }
    }
    fn save(&mut self, mut thread: Thread, message: Option<Message>) -> Result<()> {
        thread
            .created_at_ms
            .get_or_insert_with(|| chrono::Utc::now().timestamp_millis());
        if let Some(m) = &message {
            thread.last_error = Some(matches!(m.role, Role::Error));
            if let Some(time) = m.user_timestamp() {
                thread.latest_user_at = Some(time);
            }
        }
        self.db.commit(&thread, message.as_ref())?;
        self.publish(thread, message);
        Ok(())
    }
    fn may_predict(&self, id: Id) -> bool {
        self.thread(id).is_ok_and(|t| {
            !t.has_live_provider()
                && !t.conversation_locked()
                && !t.sessions.is_empty()
                && t.section != Section::Archived
                && self.state.options.suggest_next_prompt(t.project)
        })
    }
    fn cancel_suggestion(&mut self, id: Id) {
        self.predicting.remove(&id);
        if self.state.suggestions.remove(&id).is_some() {
            self.emit(Event::PromptSuggestion(id, None));
        }
    }
    fn publish(&mut self, mut thread: Thread, message: Option<Message>) {
        if let Some(run) = self.runs.get(&thread.id)
            && run.dispatching.is_none()
            && run.followup(&thread).is_some()
        {
            run.queued.notify_one();
        }
        if let Some(wake) = thread.wake {
            self.next_wake = Some(self.next_wake.map_or(wake, |previous| previous.min(wake)));
            self.loop_wake.notify_one();
        }
        if thread.has_live_provider()
            || thread.sessions.is_empty()
            || thread.section == Section::Archived
        {
            self.cancel_suggestion(thread.id);
        }
        thread.revision = self
            .thread(thread.id)
            .map_or(1, |old| old.revision.saturating_add(1));
        self.state.threads.retain(|t| t.id != thread.id);
        let index = self
            .state
            .threads
            .partition_point(|t| t.updated > thread.updated);
        self.state.threads.insert(index, thread.clone());
        self.emit(Event::Thread(Box::new(thread)));
        if let Some(m) = message {
            self.emit(Event::Message(m));
        }
    }
    fn apply_file_defaults(&mut self, path: &std::path::Path, defaults: ProjectFileDefaults) {
        if let Some(project) = self.state.projects.iter_mut().find(|p| p.path == path)
            && project.file_defaults != defaults
        {
            project.file_defaults = defaults;
            self.emit(Event::Snapshot(self.state.clone()));
        }
    }
    fn add_project(&mut self, path: PathBuf, title: Option<String>) -> Result<Project> {
        let path = path.canonicalize().context("Project folder not found")?;
        ensure!(path.is_dir(), "Choose a folder");
        ensure!(
            !self
                .removing_worktrees
                .iter()
                .any(|root| path.starts_with(root)),
            "Worktree cleanup in progress."
        );
        let file_defaults = workspace::project_defaults(&path);
        self.apply_file_defaults(&path, file_defaults);
        if let Some(p) = self.state.projects.iter().find(|p| p.path == path) {
            return Ok(p.clone());
        }
        let badge = title.as_deref().map(workspace::project_badge);
        let name = title.unwrap_or_else(|| {
            path.file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy()
                .into_owned()
        });
        let project = Project {
            id: Id::new_v4(),
            updated: now(),
            file_defaults,
            repository: None,
            folders: Vec::new(),
            path,
            name,
            badge,
        };
        self.db.project(&project)?;
        let _ = self
            .repository_probes
            .send((project.id, project.path.clone()));
        self.state.projects.push(project.clone());
        self.emit(Event::Snapshot(self.state.clone()));
        Ok(project)
    }
    fn remove_project_and_threads(&mut self, plans: Vec<ProjectRemoval>) -> Result<()> {
        let ids: std::collections::HashSet<_> = plans.iter().map(|plan| plan.id).collect();
        ensure!(
            !plans.is_empty() && ids.len() == plans.len(),
            "Invalid project list"
        );
        let mut threads = std::collections::HashSet::new();
        let mut options = self.state.options.clone();
        for plan in &plans {
            let id = plan.id;
            ensure!(
                self.state.project_removal(id).as_ref() == Some(plan),
                "The project or its conversations changed. Review them before confirming removal again."
            );
            ensure!(!self.busy.contains_key(&id), "Project is being updated.");
            for &key in plan.threads.keys() {
                let thread = self.thread(key)?;
                ensure!(
                    !thread.has_live_provider()
                        && !matches!(thread.transfer, Some(ThreadTransfer::Sending { .. }))
                        && !self.busy.contains_key(&key)
                        && !self.setting_up.contains_key(&key)
                        && !self.removing_worktrees.contains(&thread.cwd)
                        && self.terminals.list(key).is_empty(),
                    "Stop active work and close terminals in this project before removing it."
                );
                threads.insert(key);
            }
            let suffix = format!(".{id}");
            // User-named providers and models can also end in a project UUID.
            // Leave their settings intact when removing the project.
            options.preferences.retain(|key, _| {
                key.strip_suffix(&suffix).is_none_or(|field| {
                    !field.starts_with("project.")
                        && !field.starts_with("cleanup-")
                        && !field.starts_with("source.")
                        && !matches!(
                            field,
                            "project-scripts"
                                | "permissions"
                                | "workspace"
                                | "thread.model"
                                | "thread.title-model"
                                | "title-instructions"
                                | "promptSuggestionsEnabled"
                                | "auto-settle"
                                | "settle-days"
                                | "settle-merged"
                                | "keep-pr"
                                | "response-streaming"
                                | "worktree-from-remote"
                                | "worktree-submodules"
                                | "branch-naming"
                                | "branch-name-instructions"
                                | "worktree-prefix"
                                | "auto-pull"
                        )
                })
            });
            if id.is_nil() {
                for key in [
                    "scratch-project",
                    "scratch-project.created",
                    "project.scratch-name",
                    "scratch-scripts.group",
                ] {
                    options.preferences.remove(key);
                }
            }
        }
        let mut worktrees = Vec::new();
        for record in self.db.worktrees()? {
            let item = record.candidate;
            if item.project.is_some_and(|id| ids.contains(&id)) || threads.contains(&record.owner) {
                ensure!(
                    !self.removing_worktrees.contains(&item.path),
                    "Worktree cleanup in progress."
                );
                worktrees.push(item.id);
            }
        }
        self.db
            .remove_project_and_threads(&plans, &worktrees, &options)?;
        self.state.options = options;
        self.state.projects.retain(|p| !ids.contains(&p.id));
        self.state.threads.retain(|t| !threads.contains(&t.id));
        self.reclaim_answer_files();
        for key in threads {
            self.titles.remove(&key);
            self.cancel_suggestion(key);
            self.emit(Event::Removed(key));
        }
        self.emit(Event::Snapshot(self.state.clone()));
        Ok(())
    }

    fn history_sync(&self, id: Id) -> Result<Vec<Message>> {
        self.thread(id)?;
        let mut history = self.db.history(id)?;
        for ((thread, _), m) in &self.partial {
            if *thread == id {
                if let Some(row) = history.iter_mut().find(|r| r.id == m.id) {
                    *row = m.clone();
                } else {
                    history.push(m.clone());
                }
            }
        }
        Ok(history)
    }
    fn handle(&mut self, req: Request) -> Result<Event> {
        match &req {
            Request::ResetProvider(name)
            | Request::SetProviderRuntime { name, .. }
            | Request::SetProviderVariable { name, .. }
            | Request::AddAgent {
                activate_builtin: true,
                name,
                ..
            } => {
                // Claude and Codex keep their processes for follow-ups. Changing
                // the environment mid-run would silently end background work.
                let name = name.trim();
                if self
                    .state
                    .providers
                    .iter()
                    .any(|p| p.name == name && matches!(p.driver_name(), "Claude" | "Codex"))
                {
                    ensure!(
                        !self
                            .state
                            .threads
                            .iter()
                            .any(|t| t.has_live_provider() && t.selection.provider == name),
                        "Wait for {name} to finish or stop its work before changing launch settings."
                    );
                }
            }
            Request::Task(id, _)
            | Request::SideChat(id, ..)
            | Request::Stash(id, ..)
            | Request::RestoreStash(id, ..)
            | Request::Terminal(id, _, TerminalAction::Open { .. } | TerminalAction::Write(_))
            | Request::Edit(id, Edit::Rewind(_) | Edit::RewindWithFiles { .. }) => {
                ensure!(
                    !self.thread(*id)?.conversation_locked(),
                    "This copy of the thread is read-only."
                );
            }
            Request::New {
                checkout_from: Some(id),
                ..
            }
            | Request::Fork(id, ..) => {
                ensure!(
                    !matches!(
                        self.thread(*id)?.transfer,
                        Some(
                            ThreadTransfer::Received {
                                needs_review: true,
                                ..
                            } | ThreadTransfer::Sending { .. }
                        )
                    ),
                    "Finish the move and review this thread first."
                );
            }
            _ => {}
        }
        match req {
            Request::Workflow(action) => return self.workflow(action),
            Request::Snapshot => return Ok(Event::Snapshot(self.state.clone())),
            Request::RefreshQuotas => return Ok(Event::Ok),
            Request::AddProject(path) => {
                return self.add_project(path, None).map(Event::Project);
            }
            Request::RenameProject(id, name) => {
                ensure!(!name.trim().is_empty(), "Enter a project name");
                let p = self
                    .state
                    .projects
                    .iter_mut()
                    .find(|p| p.id == id)
                    .context("Unknown project")?;
                let changed = Project {
                    name,
                    updated: now(),
                    ..p.clone()
                };
                self.db.project(&changed)?;
                *p = changed;
                self.emit(Event::Snapshot(self.state.clone()));
            }
            Request::RemoveProjectAndThreads(plan) => self.remove_project_and_threads(plan)?,
            Request::RemoveProject(id) => {
                ensure!(!self.busy.contains_key(&id), "Project is being updated.");
                ensure!(
                    !self.state.threads.iter().any(|t| t.project == Some(id)),
                    "Move or delete this project's threads first"
                );
                self.db.remove(id, true)?;
                self.state.projects.retain(|p| p.id != id);
                self.emit(Event::Snapshot(self.state.clone()));
            }
            Request::SideChat(parent, id, selected, draft) => {
                ensure!(self.thread(id).is_err(), "Thread already exists");
                let source = self.thread(parent)?;
                ensure!(
                    !self.removing_worktrees.contains(&source.cwd),
                    "Worktree cleanup in progress."
                );
                ensure!(
                    !source.side_chat && !source.unsent,
                    "Start the main conversation first"
                );
                ensure!(
                    source.section != Section::Archived,
                    "Reopen the parent thread first"
                );
                let child = Thread {
                    id,
                    parent: Some(parent),
                    side_chat: true,
                    draft,
                    project: source.project,
                    cwd: source.cwd.clone(),
                    title: "New thread".into(),
                    unsent: true,
                    updated: now(),
                    selection: selected.unwrap_or_else(|| source.selection.clone()),
                    ..Default::default()
                };
                self.save(child.clone(), None)?;
                return Ok(Event::Thread(Box::new(child)));
            }
            Request::Fork(source, id, through) => {
                let mut source = self.thread(source)?.clone();
                ensure!(
                    !self.removing_worktrees.contains(&source.cwd),
                    "Worktree cleanup in progress."
                );
                ensure!(
                    !source.has_live_provider(),
                    "Wait for the current turn before forking"
                );
                ensure!(self.thread(id).is_err(), "Thread already exists");
                let mut messages = self.db.history(source.id)?;
                if let Some(key) = through {
                    let i = messages
                        .iter()
                        .position(|m| m.id == key)
                        .context("Message not found")?;
                    messages.truncate(i + 1);
                }
                let mut t = Thread {
                    id,
                    parent: Some(source.id),
                    project: source.project,
                    cwd: source.cwd.clone(),
                    title: format!("Fork of {}", source.title),
                    created_at_ms: Some(chrono::Utc::now().timestamp_millis()),
                    linked_pulls: source.linked_pulls.clone(),
                    latest_user_at: messages.iter().rev().find_map(Message::user_timestamp),
                    last_error: Some(
                        messages
                            .last()
                            .is_some_and(|m| matches!(m.role, Role::Error)),
                    ),
                    selection: source.selection.clone(),
                    updated: now(),
                    ..Default::default()
                };
                let remapped: HashMap<_, _> =
                    messages.iter().map(|m| (m.id, Id::new_v4())).collect();
                let copied = |key: Id| remapped.get(&key).copied();
                for message in &mut messages {
                    message.id = remapped[&message.id];
                    message.thread = id;
                    message.steered_turn = message.steered_turn.and_then(copied);
                    message.resumed_from = message.resumed_from.and_then(copied);
                    message.interrupted_prompt = message.interrupted_prompt.and_then(copied);
                    if message.activity_status == Some(ActivityStatus::Pending) {
                        message.mark_interrupted();
                    }
                }
                t.resume_through = messages.last().map(|m| m.id);
                let mut changed = Vec::with_capacity(2);
                if self.fork_group(&mut source, &mut t) {
                    changed.push(source);
                }
                changed.push(t);
                self.db.save_fork(&changed, &messages, &remapped)?;
                for thread in changed {
                    self.publish(thread, None);
                }
                return Ok(Event::Thread(Box::new(self.thread(id)?.clone())));
            }
            Request::SetThreadGroup { threads, group } => self.set_thread_group(threads, group)?,
            Request::PlaceThreads(placements) => self.place_threads(placements)?,
            Request::New {
                id,
                title,
                project,
                selection,
                group,
                planned_worktree,
                checkout_from,
            } => {
                if group.is_some() {
                    self.check_group(group.as_ref())?;
                }
                ensure!(
                    project.is_some() || planned_worktree.is_none(),
                    "A worktree requires a project"
                );
                ensure!(self.thread(id).is_err(), "Thread already exists");
                if let Some(title) = &title {
                    ensure!(
                        !title.trim().is_empty()
                            && title.chars().count() <= 256
                            && !title.chars().any(char::is_control),
                        "Use a thread title of 1 to 256 characters on one line."
                    );
                }
                let cwd = if let Some(source) = checkout_from {
                    let original = self.thread(source)?;
                    ensure!(
                        project.is_some()
                            && project == original.project
                            && !original.unsent
                            && planned_worktree.is_none(),
                        "Choose an existing checkout in this project"
                    );
                    original.cwd.clone()
                } else {
                    self.draft_cwd(project, id)?
                };
                let t = Thread {
                    id,
                    project,
                    cwd,
                    group,
                    created_at_ms: Some(chrono::Utc::now().timestamp_millis()),
                    planned_worktree,
                    checkout_selected: checkout_from.map(|_| true),
                    title: title.unwrap_or_else(|| "New thread".into()),
                    unsent: true,
                    updated: now(),
                    selection,
                    ..Default::default()
                };
                self.save(t.clone(), None)?;
                return Ok(Event::Thread(Box::new(t)));
            }
            Request::Stash(id, mut prompt) => {
                ensure!(
                    !prompt.text.is_empty() || !prompt.files.is_empty(),
                    "Empty draft"
                );
                ensure!(
                    self.state.stash.len() < 100,
                    "Stash full. Remove a prompt first."
                );
                ensure!(
                    fits_message(&prompt.text) && prompt.files.len() <= 100,
                    "Draft exceeds limits"
                );
                prompt.id = Id::new_v4();
                let mut t = self.thread(id)?.clone();
                if t.draft == prompt.text && t.draft_files == prompt.files {
                    t.draft.clear();
                    t.draft_files.clear();
                }
                // Keep leading indentation intact. Trim only after comparing
                // against the draft, so trailing whitespace cannot prevent a move.
                if let Some((reply, body)) = ReplyTo::split(&prompt.text) {
                    prompt.text = reply.with_prompt(body.trim_end());
                } else {
                    prompt.text.truncate(prompt.text.trim_end().len());
                }
                let mut stash = self.state.stash.clone();
                stash.insert(
                    0,
                    StashedPrompt {
                        prompt,
                        stashed_at: Some(now()),
                    },
                );
                self.db.stash(&stash, Some(&t))?;
                self.state.stash = stash;
                self.publish(t, None);
                self.emit(Event::Stash(self.state.stash.clone()));
                return Ok(Event::Thread(Box::new(self.thread(id)?.clone())));
            }
            Request::RestoreStash(id, key, text, files) => {
                let mut t = self.thread(id)?.clone();
                let mut stash = self.state.stash.clone();
                let index = stash
                    .iter()
                    .position(|entry| entry.prompt.id == key)
                    .context("The stashed prompt is no longer available.")?;
                let entry = stash.remove(index);
                entry
                    .prompt
                    .append_to_draft(id, &mut t.draft, &mut t.draft_files);
                ensure!(
                    t.draft == text && t.draft_files == files,
                    "The draft changed before the prompt could be restored."
                );
                ensure!(
                    files.len() <= 100 && files.iter().all(|path| path.is_absolute()),
                    "Use up to 100 absolute file paths"
                );
                // A crash or disconnect must leave the prompt in at least
                // one place. Update the stack and the destination together.
                self.db.stash(&stash, Some(&t))?;
                self.state.stash = stash;
                self.publish(t, None);
                self.emit(Event::Stash(self.state.stash.clone()));
                return Ok(Event::Thread(Box::new(self.thread(id)?.clone())));
            }
            Request::RemoveStash(key) => {
                let mut stash = self.state.stash.clone();
                stash.retain(|p| p.prompt.id != key);
                self.db.stash(&stash, None)?;
                self.state.stash = stash;
                self.emit(Event::Stash(self.state.stash.clone()));
            }
            Request::Edit(id, edit @ (Edit::Rewind(key) | Edit::RewindWithFiles { key, .. })) => {
                let rollback = matches!(
                    edit,
                    Edit::RewindWithFiles {
                        rollback_files: true,
                        ..
                    }
                );
                self.ensure_delegations_done(id)?;
                let mut t = self.thread(id)?.clone();
                ensure!(
                    !t.has_live_provider() && t.queue.is_empty(),
                    "Finish the current turn and queue first"
                );
                let history = self.db.history(id)?;
                let m = history
                    .iter()
                    .find(|m| m.id == key && matches!(m.role, Role::User))
                    .context("Prompt no longer exists")?;
                let turns = if rollback {
                    let turns = t.rollback_turns(&history, key)
                        .context("No complete file snapshot is available for this prompt and all later turns. Rewind messages only instead.")?;
                    self.ensure_restore_isolated(&t, &turns)?;
                    Some(turns)
                } else {
                    None
                };
                ensure!(
                    t.draft.is_empty() && t.draft_files.is_empty(),
                    "Stash the current draft before rewinding"
                );
                t.draft = m.text.clone();
                t.draft_files = m.files.clone();
                t.clear_sessions();
                t.resume_through = history
                    .iter()
                    .take_while(|m| m.id != key)
                    .last()
                    .map(|m| m.id);
                let result = self.db.rewind(&mut t, key, turns.as_deref(), &self.root);
                if rollback {
                    workspace::invalidate_repo_cache(&t.cwd);
                }
                result?;
                let prompt = Prompt {
                    readable_threads: Vec::new(),
                    agent_origin: m.agent_origin,
                    id: key,
                    text: m.text.clone(),
                    files: m.files.clone(),
                    selection: t.selection.clone(),
                };
                self.publish(t, None);
                self.reclaim_answer_files();
                self.emit(Event::History(id, self.db.history(id)?));
                return Ok(Event::Rewound(id, prompt));
            }
            Request::Edit(
                id,
                action @ (Edit::SetDraft(_)
                | Edit::Compose(..)
                | Edit::ReplaceUnsent { .. }
                | Edit::UpdateQueued { .. }),
            ) => {
                self.edit(id, action)?;
                return Ok(Event::Thread(Box::new(self.thread(id)?.clone())));
            }
            Request::Edit(id, action) => self.edit(id, action)?,
            Request::InspectThread(id) => {
                let question = self
                    .runs
                    .get(&id)
                    .and_then(|run| run.pending.clone())
                    .map(Box::new);
                return Ok(Event::ThreadState(
                    Box::new(self.thread(id)?.clone()),
                    question,
                ));
            }
            Request::ThreadActivity(project) => {
                let mut entries = std::collections::BTreeMap::new();
                for t in &self.state.threads {
                    if t.project == Some(project)
                        && !t.unsent
                        && !t.side_chat
                        && t.section != Section::Archived
                    {
                        let waiting = self
                            .runs
                            .get(&t.id)
                            .is_some_and(|run| run.pending.is_some());
                        entries.insert(t.id, self.db.activity(t.id, waiting)?);
                    }
                }
                return Ok(Event::ThreadActivity(entries));
            }
            Request::PostMessage {
                thread,
                selection,
                text,
            } => {
                let t = self.thread(thread)?;
                self.check_post(t, &selection)?;
                let queued = t.has_live_provider();
                let prompt = Prompt {
                    agent_origin: true,
                    text,
                    selection,
                    ..Default::default()
                };
                let Event::Accepted(message) = self.submit(thread, prompt, false)? else {
                    anyhow::bail!("Check the thread before retrying.");
                };
                return Ok(Event::Posted {
                    environment: self.state.environment_id,
                    message,
                    queued,
                });
            }
            Request::History(id) => {
                let history = self.history_sync(id)?;
                if let Some(q) = self.runs.get(&id).and_then(|r| r.pending.clone()) {
                    self.emit(Event::Question(q));
                }
                return Ok(Event::History(id, history));
            }
            Request::Search(text) => {
                let ids = self.db.search(&text)?;
                return Ok(Event::Search(text, ids));
            }
            Request::Send(id, prompt) => return self.submit(id, prompt, false),
            Request::SubmitDraft(id, prompt) => {
                self.submit(id, prompt, true)?;
                return Ok(Event::Thread(Box::new(self.thread(id)?.clone())));
            }
            Request::Redirect(thread, question, mut prompt) => {
                // Persist the replacement before declining. Both actions apply only to
                // the approval the sender saw, even with multiple clients attached.
                let run = self.runs.get(&thread).context("Turn ended")?;
                let approval = run
                    .pending
                    .as_ref()
                    .filter(|q| q.id == question && q.turn == run.id && q.can_redirect())
                    .context("Approval no longer active")?;
                let mut t = self.thread(thread)?.clone();
                self.validate(&t, &prompt)?;
                ensure!(!approval.expired(), "Approval no longer active");
                let answers = run.answers.clone();
                let slot = answers
                    .try_reserve()
                    .context("The agent is no longer waiting for this approval.")?;
                if t.draft == prompt.text && t.draft_files == prompt.files {
                    t.draft.clear();
                    t.draft_files.clear();
                }
                prompt.id = Id::new_v4();
                t.queued_at.insert(prompt.id, now());
                t.queue.insert(0, prompt);
                self.save(t, None)?;
                slot.send(provider::Reply {
                    id: question,
                    text: "Decline".into(),
                    files: 0,
                    literal: false,
                });
                self.runs.get_mut(&thread).unwrap().pending = None;
                self.emit(Event::Answered(thread, question));
                return Ok(Event::Thread(Box::new(self.thread(thread)?.clone())));
            }
            Request::Interrupt(id) => {
                if self.stop_delegations(id)? && !self.runs.contains_key(&id) {
                    return Ok(Event::Ok);
                }
                if let Some(control) = self.remote_delegations.get(&id) {
                    control.cancel(None)?;
                    return Ok(Event::Ok);
                }
                let paused = self.thread(id)?.queue.iter().map(|p| p.id).collect();
                let run = self.runs.get_mut(&id).context("No active turn")?;
                run.paused = paused;
                run.stop.cancel();
                run.dispatching = None;
                run.parked = None;
                if let Some(ending) = &mut run.ending {
                    // The provider finished, but the database hasn't caught
                    // up. Preserve its result and suppress queued work.
                    ending.resume = false;
                    ending.reset = None;
                }
                run.pending = None;
                // Stop cancels the automatic title job for this turn only.
                // A manual Regenerate title request has its own lifetime.
                if self
                    .titles
                    .get(&id)
                    .is_some_and(|job| job.opening_turn == Some(run.id))
                {
                    self.titles.remove(&id);
                }
            }
            Request::Answer(thread, id, text) => {
                self.answer_question(thread, id, text, Vec::new(), false)?
            }
            Request::AnswerText(thread, id, text) => {
                self.answer_question(thread, id, text, Vec::new(), true)?
            }
            Request::AnswerWithFiles {
                thread,
                question,
                text,
                files,
            } => self.answer_question(thread, question, text, files, false)?,
            Request::CancelWorktree(id, prompt) => setup::Setup::cancel(self, id, prompt)?,
            Request::CancelGit(_) => anyhow::bail!("Cancel Git on the connection that started it."),
            Request::AddQuotaSource { .. } | Request::RemoveQuotaSource(..) => {
                quota::configure(self, req)?;
            }
            Request::SetAutoPull(project, value) => {
                auto_pull::configure(self, project, value)?;
            }
            Request::SetCleanup(project, key, value) => {
                worktree_cleanup::configure(self, project, key, value)?;
            }
            Request::SetActions {
                key,
                previous,
                actions,
            } => {
                self.save_actions(key, previous, actions)?;
            }
            Request::SetModelPrices { previous, prices } => {
                let prefs = &self.state.options.preferences;
                let value = usage_rates::validate_prices(&prices)?;
                if prefs.get("usage.prices") != Some(&value) {
                    ensure!(
                        prefs.get("usage.prices") == previous.as_ref(),
                        "Prices changed on this machine. Reload the table before saving."
                    );
                    let mut options = self.state.options.clone();
                    options.preferences.insert("usage.prices".into(), value);
                    self.db.options(&options)?;
                    self.state.options = options;
                    self.emit(Event::Snapshot(self.state.clone()));
                }
            }
            Request::SetUsageHistory { provider, allowed } => {
                import::history::configure(self, &provider, allowed)?;
            }
            Request::Settings(mut options) => {
                for key in ["workflowsEnabled", "workflowSkippedRunsKept"] {
                    options.preferences.remove(key);
                    if let Some(value) = self.state.options.preferences.get(key) {
                        options.preferences.insert(key.into(), value.clone());
                    }
                }
                options.preferences.remove("linked-environments");
                if let Some(enabled) = self.state.options.preferences.get("linked-environments") {
                    options
                        .preferences
                        .insert("linked-environments".into(), enabled.clone());
                }
                // Stale windows and clients with only settings access cannot
                // opt into cleanup or automatic command execution.
                let managed = |k: &str| {
                    k == "usage.prices"
                        || k.starts_with("cleanup-")
                        || k.starts_with("auto-pull")
                        || actions::action_key(k)
                };
                options.preferences.retain(|k, _| !managed(k));
                options.preferences.extend(
                    self.state
                        .options
                        .preferences
                        .iter()
                        .filter(|(k, _)| managed(k))
                        .map(|(k, v)| (k.clone(), v.clone())),
                );
                self.db.options(&options)?;
                self.state.options = options;
                let disabled: Vec<_> = self
                    .predicting
                    .keys()
                    .chain(self.state.suggestions.keys())
                    .copied()
                    .filter(|&id| !self.may_predict(id))
                    .collect();
                for id in disabled {
                    self.cancel_suggestion(id);
                }
                self.emit(Event::Snapshot(self.state.clone()));
            }
            Request::Terminals(thread) => {
                return Ok(Event::Terminals(
                    thread,
                    self.terminals.list(thread),
                    self.terminals.active(thread),
                ));
            }
            Request::Scrollback(thread, id) => return self.terminals.scrollback(thread, id),
            Request::Terminal(thread, id, action) => {
                if matches!(action, TerminalAction::Open { .. }) {
                    let cwd = &self.thread(thread)?.cwd;
                    ensure!(
                        !self.busy.values().any(|path| path == cwd),
                        "Checkout operation in progress"
                    );
                }
                ensure!(
                    !self.removing_worktrees.contains(&self.thread(thread)?.cwd),
                    "Worktree cleanup in progress."
                );
                if matches!(action, TerminalAction::Open { .. })
                    && self.scratch_draft(self.thread(thread)?)
                {
                    let mut t = self.thread(thread)?.clone();
                    t.cwd = self.scratch_folder(t.id, &t.draft)?;
                    self.save(t, None)?;
                }
                let opening = matches!(action, TerminalAction::Open { .. });
                let current = self.thread(thread)?;
                let cwd = current.cwd.clone();
                let project = current
                    .project
                    .filter(|_| opening)
                    .and_then(|id| self.state.projects.iter().find(|p| p.id == id))
                    .map(|p| p.path.as_path());
                self.terminals.handle(
                    thread,
                    id,
                    (&cwd, project),
                    action,
                    (self.events.clone(), self.output.clone()),
                )?;
                if opening {
                    // Let another desktop watching this conversation discover
                    // a shell even when it has no terminals of its own yet.
                    self.emit(Event::Terminals(
                        thread,
                        self.terminals.list(thread),
                        self.terminals.active(thread),
                    ));
                    self.loop_wake.notify_one();
                }
            }
            Request::Task(id, action) => {
                self.change_schedule(id, action)?;
                return Ok(Event::Thread(Box::new(self.thread(id)?.clone())));
            }
            Request::RefreshProviders => {
                let mut providers = self.db.providers()?;
                // Preserve the last result while probes run. A generation guard
                // ensures that a late result cannot overwrite a newer refresh.
                for entry in providers.iter_mut().filter(|p| p.installed) {
                    if let Some(previous) = self.state.providers.iter().find(|p| {
                        p.name == entry.name && p.executable == entry.executable && p.installed
                    }) {
                        entry.ready = previous.ready;
                        entry.health = previous.health.clone();
                        entry.version = previous.version.clone();
                        if entry.driver_name() == "Pi"
                            && entry.models.is_empty()
                            && !previous.models.is_empty()
                        {
                            entry.models = previous.models.clone();
                            entry.model_labels = previous.model_labels.clone();
                            entry.efforts = previous.efforts.clone();
                            entry.default_efforts = previous.default_efforts.clone();
                        }
                    }
                }
                self.state.usage_history = Some(self.db.usage_permissions(&providers)?);
                self.state.providers = providers;
            }
            Request::ResetProvider(name) => {
                ensure!(
                    matches!(name.as_str(), "Codex" | "Claude")
                        && self
                            .state
                            .providers
                            .iter()
                            .any(|p| !p.custom && p.name == name),
                    "Only built-in Codex and Claude providers support this reset."
                );
                // Device-specific model history, favorites, and project defaults
                // are independent of the provider's own launch settings.
                let mut options = self.state.options.clone();
                let preferences = &mut options.preferences;
                for field in ["provider-label", "provider-color", "provider-modified"] {
                    preferences.remove(&format!("{field}.{name}"));
                }
                preferences.insert(format!("agent.{name}"), "true".into());
                self.state.providers = self.db.reset_provider(&name, &options)?;
                self.state.usage_history = Some(self.db.usage_permissions(&self.state.providers)?);
                self.state.options = options;
                self.emit(Event::Snapshot(self.state.clone()));
                return self.handle(Request::ProviderEnvironment(name));
            }
            Request::SetProviderRuntime { name, key, value } => {
                let p = self
                    .state
                    .providers
                    .iter()
                    .find(|p| p.name == name)
                    .context("Unknown provider")?;
                provider::Runtime::save(&self.db, p, key, value)?;
                if let Some(entry) = self
                    .state
                    .providers
                    .iter_mut()
                    .find(|p| p.name == name && p.driver_name() == "Pi")
                {
                    entry.models.clear();
                    entry.model_labels.clear();
                    entry.efforts.clear();
                    entry.default_efforts.clear();
                    entry.ready = false;
                    entry.version = None;
                    entry.health = Default::default();
                }
                self.handle(Request::RefreshProviders)?;
                return self.handle(Request::ProviderEnvironment(name));
            }
            Request::ProviderEnvironment(name) => {
                ensure!(
                    self.state.providers.iter().any(|p| p.name == name),
                    "Unknown provider"
                );
                let keys = self.db.provider_variables(&name)?.into_keys().collect();
                return Ok(Event::ProviderEnvironment {
                    runtime: self.db.provider_runtime(&name)?,
                    name,
                    keys,
                });
            }
            Request::SetProviderVariable { name, key, value } => {
                ensure!(
                    self.state.providers.iter().any(|p| p.name == name),
                    "Unknown provider"
                );
                ensure!(
                    valid_provider_variable(&key),
                    "Use a valid environment variable name."
                );
                let mut variables = self.db.provider_variables(&name)?;
                if let Some(value) = value {
                    variables.insert(key, value);
                } else {
                    variables.remove(&key);
                }
                self.db.save_provider_variables(&name, &variables)?;
                if let Some(entry) = self
                    .state
                    .providers
                    .iter_mut()
                    .find(|p| p.name == name && p.driver_name() == "Pi")
                {
                    entry.models.clear();
                    entry.model_labels.clear();
                    entry.efforts.clear();
                    entry.default_efforts.clear();
                    entry.ready = false;
                    entry.version = None;
                    entry.health = Default::default();
                }
                self.handle(Request::RefreshProviders)?;
                return self.handle(Request::ProviderEnvironment(name));
            }
            Request::AddAgent {
                activate_builtin,
                name,
                executable,
                arguments,
                driver,
                auth_method,
                variables,
                runtime,
            } => {
                let name = name.trim().to_owned();
                if activate_builtin {
                    let base = self
                        .state
                        .providers
                        .iter()
                        .find(|p| p.name == name)
                        .context("Unknown built-in provider")?;
                    ensure!(
                        driver.as_ref() == Some(&name)
                            && arguments.is_empty()
                            && auth_method.is_none()
                            && self.state.can_activate(base),
                        "This provider is already configured. Choose a different instance ID."
                    );
                    self.db.activate_provider(base, &variables, runtime)?;
                    self.state.providers = self.db.providers()?;
                    self.state.usage_history =
                        Some(self.db.usage_permissions(&self.state.providers)?);
                    self.emit(Event::Snapshot(self.state.clone()));
                    return Ok(Event::Ok);
                }
                ensure!(
                    !name.is_empty() && name.len() <= 80 && !name.contains(char::is_control),
                    "Choose an agent name"
                );
                ensure!(
                    !self
                        .state
                        .providers
                        .iter()
                        .any(|p| p.name.eq_ignore_ascii_case(&name)),
                    "Name already in use"
                );
                let executable = if let Some(relative) = executable.strip_prefix("~/") {
                    dirs::home_dir()
                        .context("Missing home directory")?
                        .join(relative)
                        .to_string_lossy()
                        .into_owned()
                } else {
                    executable
                };
                ensure!(
                    !executable.contains('/') || std::path::Path::new(&executable).is_absolute(),
                    "Use a command name or an absolute path"
                );
                let program =
                    which::which(&executable).context("Executable not found on the server");
                let mut agents: Vec<_> = self
                    .state
                    .providers
                    .iter()
                    .filter(|p| p.custom)
                    .cloned()
                    .collect();
                let instance = if let Some(driver) = driver {
                    let mut instance = self
                        .state
                        .providers
                        .iter()
                        .find(|p| !p.custom && p.name == driver)
                        .context("Unknown built-in provider")?
                        .clone();
                    instance.name = name.clone();
                    instance.driver = Some(driver);
                    instance.custom = true;
                    // A built-in instance can be configured before installation.
                    // Keep its stock command for discovery after the CLI appears.
                    // Explicit overrides and standalone ACP agents still need a binary.
                    let stock =
                        executable == instance.executable && !runtime.contains_key("binary");
                    match program {
                        Ok(path) => {
                            instance.executable = path.to_string_lossy().into_owned();
                            instance.installed = true;
                        }
                        Err(_) if stock => instance.installed = false,
                        Err(error) => return Err(error),
                    }
                    instance.ready = false;
                    instance.version = None;
                    instance.health = Default::default();
                    instance.arguments.extend(arguments);
                    instance
                } else {
                    Provider {
                        unconfigured: false,
                        health: Default::default(),
                        name: name.clone(),
                        driver: None,
                        auth_method,
                        executable: program?.to_string_lossy().into_owned(),
                        arguments,
                        models: vec![],
                        efforts: Default::default(),
                        default_efforts: Default::default(),
                        model_labels: Default::default(),
                        controls: Default::default(),
                        effort_descriptions: Default::default(),
                        custom: true,
                        installed: true,
                        ready: false,
                        version: None,
                    }
                };
                agents.push(instance);
                self.db.agents(&agents, &name, &variables, runtime)?;
                self.state.providers = self.db.providers()?;
                self.emit(Event::Snapshot(self.state.clone()));
            }
            Request::RemoveAgent(name) => {
                ensure!(
                    self.state
                        .providers
                        .iter()
                        .any(|p| p.name == name && p.custom),
                    "Only custom instances can be removed."
                );
                ensure!(
                    !self
                        .state
                        .threads
                        .iter()
                        .any(|t| t.selection.provider == name
                            || t.queue.iter().any(|p| p.selection.provider == name)
                            || t.tasks.iter().any(|a| a.prompt.selection.provider == name)),
                    "This agent is still used by a thread or a scheduled task"
                );
                let agents: Vec<_> = self
                    .state
                    .providers
                    .iter()
                    .filter(|p| p.custom && p.name != name)
                    .cloned()
                    .collect();
                self.db
                    .agents(&agents, &name, &Default::default(), Default::default())?;
                self.state.providers = self.db.providers()?;
                self.emit(Event::Snapshot(self.state.clone()));
            }
            Request::StageAttachment(_)
            | Request::CancelUpload(_)
            | Request::ReadAttachment(..)
            | Request::PrepareTriage => {
                anyhow::bail!("File uploads require a desktop connection.")
            }
            Request::HostResources
            | Request::ReadTranscript(_)
            | Request::AttachTranscript { .. }
            | Request::Link(_)
            | Request::Generator(_)
            | Request::ListUnusedWorktrees
            | Request::RemoveUnusedWorktree(_)
            | Request::Steer(..)
            | Request::SteerQueued(..)
            | Request::SearchMessages(_)
            | Request::ReadUsageHistory
            | Request::Workspace(..)
            | Request::SubmitModels(..)
            | Request::SubmitInWorktree(..)
            | Request::Import { .. }
            | Request::ScanHistory(_)
            | Request::ImportHistory { .. }
            | Request::CreateProject { .. }
            | Request::ProjectSources
            | Request::SourceTools
            | Request::RefreshProjectFile(_)
            | Request::PullDetail(_)
            | Request::CheckoutPull { .. }
            | Request::PullDiff(_)
            | Request::GithubRepository(_)
            | Request::BrowseFolders(_)
            | Request::TrackFolder { .. }
            | Request::ProjectFile(..)
            | Request::ViewProject(..)
            | Request::RecoverWorkspace { .. }
            | Request::DesktopTree(..)
            | Request::DesktopRead(..)
            | Request::Repository(..)
            | Request::OpenProjectFolder { .. }
            | Request::Inbox { .. } => unreachable!(),
        }
        Ok(Event::Ok)
    }
    fn settle_inactive(&mut self) -> Result<()> {
        let options = &self.state.options;
        let time = now();
        let ids = self
            .state
            .threads
            .iter()
            .filter(|t| {
                let value = |key: &str| {
                    options.project_setting(Some(t.project.unwrap_or_else(Id::nil)), key)
                };
                if value("auto-settle") != Some("true") || t.limit_resume.is_some() {
                    return false;
                }
                const SETTLE_DAYS: i64 = 7;
                let days = value("settle-days")
                    .and_then(|n| n.parse::<i64>().ok())
                    .unwrap_or(SETTLE_DAYS)
                    .clamp(1, 90);
                let keep_pr = value("keep-pr") == Some("true");
                let cutoff = time - 86400 * days;
                t.section == Section::Active
                    && !t.has_live_provider()
                    && !t.never_settle
                    && (!keep_pr || t.linked_pulls.is_empty())
                    && !t.unsent
                    && t.updated < cutoff
                    && t.tasks.is_empty()
                    && t.queue.is_empty()
                    && t.draft.is_empty()
                    && t.draft_files.is_empty()
                    && !self.busy.contains_key(&t.id)
                    && !self.terminals.blocks_settle(t.id)
            })
            .map(|t| t.id)
            .collect::<Vec<_>>();
        for id in ids {
            self.edit(id, Edit::Organize(Section::Settled, None))?;
        }
        Ok(())
    }
    fn clear_woke(&mut self, id: Id) {
        if self
            .state
            .options
            .preferences
            .remove(&format!("woke.{id}"))
            .is_some()
        {
            if let Err(err) = self.db.options(&self.state.options) {
                self.emit(Event::Error(err.to_string()));
            } else {
                self.emit(Event::Snapshot(self.state.clone()));
            }
        }
    }
    // Use the existing activity tick so a short snooze doesn't sit at "now"
    // until the next maintenance pass. Only scan the list at a deadline.
    fn wake_snoozed(&mut self) {
        if let Err(err) = self.check_recovery() {
            self.emit(Event::Error(err.to_string()));
        }
        let time = now();
        let ids: Vec<_> = self
            .state
            .threads
            .iter()
            .filter(|t| t.section == Section::Snoozed && t.wake.is_some_and(|w| w <= time))
            .map(|t| t.id)
            .collect();
        let mut woke = false;
        for id in ids {
            match self.edit(id, Edit::Organize(Section::Active, None)) {
                Ok(()) => {
                    self.state
                        .options
                        .preferences
                        .insert(format!("woke.{id}"), "true".to_owned());
                    woke = true;
                }
                Err(err) => self.emit(Event::Error(err.to_string())),
            }
        }
        if woke {
            if let Err(err) = self.db.options(&self.state.options) {
                self.emit(Event::Error(err.to_string()));
            } else {
                self.emit(Event::Snapshot(self.state.clone()));
            }
        }
        self.next_wake = self
            .state
            .threads
            .iter()
            .filter(|t| t.section == Section::Snoozed)
            .filter_map(|thread| thread.wake)
            .map(|wake| if wake <= time { time + 15 } else { wake })
            .min();
    }

    fn sidebar_slot(&self, id: Id, section: Section, before: Option<Id>) -> Result<Vec<u8>> {
        if let Some(next) = before {
            ensure!(
                self.thread(next)?.section == section,
                "The drop target moved. Drag the thread again."
            );
        }
        let mut rows: Vec<_> = self
            .state
            .threads
            .iter()
            .filter(|t| {
                // A pin can be hidden by Snoozed. Its slot must remain available
                // on wake, just like the active position of a pinned thread.
                t.id != id
                    && !t.unsent
                    && (t.underlying_section() == section
                        || section == Section::Active && t.active_order.is_some())
            })
            .map(|t| (t.sidebar_order(section), t.id))
            .collect();
        rows.sort_unstable();
        let index = match before {
            Some(next) => rows
                .iter()
                .position(|(_, key)| *key == next)
                .context("The drop target moved. Drag the thread again.")?,
            None => rows.len(),
        };
        let lower = index
            .checked_sub(1)
            .map(|i| rows[i].0.as_slice())
            .unwrap_or_default();
        let upper = rows
            .get(index)
            .map(|row| row.0.as_slice())
            .unwrap_or_default();
        sidebar_keys(section, lower, upper, 1)
            .and_then(|mut keys| keys.pop())
            .context("That position is unavailable. Drag the thread to another spot.")
    }

    fn edit(&mut self, id: Id, edit: Edit) -> Result<()> {
        let mut t = self.thread(id)?.clone();
        if t.conversation_locked() {
            ensure!(
                matches!(
                    edit,
                    Edit::AdoptThread
                        | Edit::Organize(..)
                        | Edit::Unpin
                        | Edit::RestorePin { .. }
                        | Edit::Place { .. }
                        | Edit::SetUnread { .. }
                        | Edit::NeverSettle(_)
                        | Edit::Label(_)
                ) || matches!(edit, Edit::Delete)
                    && !matches!(t.transfer, Some(ThreadTransfer::Sending { .. })),
                "This copy of the thread is read-only."
            );
        }
        if matches!(
            edit,
            Edit::Organize(Section::Archived, _)
                | Edit::Move(_)
                | Edit::Delete
                | Edit::ClearSession
        ) {
            self.ensure_delegations_done(id)?;
        }
        if let Edit::Place {
            from,
            section,
            before,
        } = edit
        {
            ensure!(
                matches!(section, Section::Active | Section::Pinned)
                    && from != Section::Archived
                    && t.section == from
                    && !t.unsent,
                "The thread moved. Drag it again."
            );
            let key = self.sidebar_slot(id, section, before)?;
            if section == Section::Pinned {
                t.pin_order = Some(key);
            } else {
                t.active_order = Some(key);
            }
            t.section = section;
            t.wake = None;
            t.snoozed_from = None;
            t.limit_resume = None;
            t.settled_at = None;
            self.save(t, None)?;
            self.clear_woke(id);
            return Ok(());
        }
        let settling = matches!(edit, Edit::Organize(Section::Settled, _))
            && t.underlying_section() != Section::Settled;
        let clear_woke = matches!(edit, Edit::Organize(..));
        match edit {
            Edit::AdoptThread => {
                let Some(ThreadTransfer::Received { needs_review, .. }) = &mut t.transfer else {
                    anyhow::bail!("This thread did not arrive over a link.");
                };
                *needs_review = false;
            }
            Edit::Place { .. } => unreachable!(),
            Edit::SetUnread { turn, unread } => {
                // A visit to the previous result must never clear a newer one.
                if t.latest_turn != turn || !t.can_mark_read() || t.unread == Some(unread) {
                    return Ok(());
                }
                t.unread = Some(unread);
            }
            Edit::Unpin => {
                ensure!(
                    t.underlying_section() == Section::Pinned,
                    "Thread is no longer pinned"
                );
                if t.section == Section::Snoozed {
                    t.snoozed_from = Some(Section::Active);
                } else {
                    t.section = Section::Active;
                }
                // Keep pin_order for Undo. A new, explicit pin gets a fresh slot.
            }
            Edit::RestorePin { from, wake } => {
                ensure!(
                    t.section == from && t.wake == wake && !t.unsent,
                    "Thread changed after it was moved"
                );
                if from == Section::Snoozed {
                    ensure!(
                        t.underlying_section() == Section::Active,
                        "Thread changed while snoozed"
                    );
                    t.snoozed_from = Some(Section::Pinned);
                } else {
                    t.section = Section::Pinned;
                    t.settled_at = None;
                }
            }
            Edit::Rewind(_) | Edit::RewindWithFiles { .. } => unreachable!(),
            Edit::ClearSession => {
                ensure!(
                    !t.has_live_provider() && t.queue.is_empty(),
                    "Finish the current turn and queue first"
                );
                t.clear_sessions();
                let already_divided =
                    self.db.history(id)?.last().is_some_and(|m| {
                        matches!(m.role, Role::Divider) && m.text == "New session"
                    });
                let divider =
                    (!already_divided).then(|| Message::new(id, Role::Divider, "New session"));
                return self.save(t, divider);
            }
            Edit::PlanWorktree(plan) => {
                ensure!(
                    !t.has_live_provider() && !self.busy.contains_key(&id) && t.queue.is_empty(),
                    "Workspace in use"
                );
                ensure!(
                    plan.is_none() || (t.unsent && t.project.is_some()),
                    "Choose a workspace in a new project thread."
                );
                if plan.is_some() {
                    let root = self.cwd(t.project, id)?;
                    if t.cwd != root {
                        ensure!(
                            self.terminals.list(id).is_empty(),
                            "Close the terminal in the current worktree first."
                        );
                        ensure!(
                            !self.removing_worktrees.contains(&root),
                            "Worktree cleanup in progress."
                        );
                        t.cwd = root;
                        t.clear_sessions();
                    }
                }
                t.planned_worktree = plan;
                t.checkout_selected = None;
            }
            Edit::CancelResume(reset) => {
                ensure!(t.limit_resume == Some(reset), "Auto-resume has changed");
                t.limit_resume = None;
            }
            Edit::NeverSettle(never) => t.never_settle = never,
            Edit::RegenerateTitle => {
                let history = self.db.history(id)?;
                let prompt = history
                    .iter()
                    .rev()
                    .find(|m| matches!(m.role, Role::User) && !m.text.trim().is_empty())
                    .context("No messages to generate a title from")?;
                let prompt_text = readable_reviews(&prompt.text);
                if self
                    .start_title(&t, &prompt_text, None)
                    .context("Could not generate a thread title")?
                {
                    return Ok(());
                }
                t.title = prompt_text
                    .split_whitespace()
                    .take(8)
                    .collect::<Vec<_>>()
                    .join(" ")
                    .chars()
                    .take(72)
                    .collect();
            }
            Edit::Promote(name) => {
                ensure!(t.project.is_none(), "Thread already has a project");
                ensure!(
                    self.state.can_promote_thread(&t),
                    "Only a thread with its own scratch folder can become a project"
                );
                ensure!(
                    t.cwd.is_dir() && t.cwd.canonicalize()? == t.cwd,
                    "The thread’s original scratch folder is unavailable"
                );
                ensure!(!name.trim().is_empty(), "Choose a project name");
                let project = Project {
                    id: Id::new_v4(),
                    file_defaults: workspace::project_defaults(&t.cwd),
                    repository: None,
                    folders: Vec::new(),
                    updated: now(),
                    path: t.cwd.clone(),
                    name: name.trim().to_string(),
                    badge: None,
                };
                // Keep the original directory, including any live agent and terminal.
                t.project = Some(project.id);
                self.db.promote(&t, &project)?;
                let _ = self
                    .repository_probes
                    .send((project.id, project.path.clone()));
                self.state.projects.push(project);
                self.emit(Event::Snapshot(self.state.clone()));
                self.publish(t, None);
                return Ok(());
            }
            Edit::ConfigureModel {
                revision,
                selection,
            } => {
                ensure!(
                    t.revision == revision,
                    "The conversation changed. Review its configuration again."
                );
                ensure!(
                    !t.has_live_provider()
                        && t.queue.is_empty()
                        && !self.busy.contains_key(&id)
                        && t.delegation.is_none()
                        && t.section != Section::Archived,
                    "Choose an idle, active conversation."
                );
                ensure!(
                    t.selection.permission == selection.permission
                        && t.selection.plan == selection.plan,
                    "Changing a model cannot change permissions or plan mode."
                );
                ensure!(
                    !selection.model.trim().is_empty()
                        && self
                            .state
                            .providers
                            .iter()
                            .any(|p| p.name == selection.provider && p.installed),
                    "Choose a model from an installed provider."
                );
                if t.selection.provider != selection.provider {
                    t.clear_sessions();
                } else if t.selection.model != selection.model {
                    t.context_window = None;
                }
                t.selection = *selection;
            }
            Edit::Rename(title) => {
                ensure!(!title.trim().is_empty(), "Enter a title");
                t.unsent = false;
                self.titles.remove(&id);
                t.title = title;
            }
            Edit::Organize(section, wake) => {
                if settling {
                    ensure!(!self.busy.contains_key(&id), "Workspace in use");
                    ensure!(
                        !self.terminals.blocks_settle(id),
                        "Close the thread’s terminals before settling it."
                    );
                }
                ensure!(
                    section != Section::Archived || !t.has_live_provider(),
                    "Stop this thread before archiving it"
                );
                t.unsent = false;
                t.limit_resume = None;
                if section == Section::Snoozed {
                    t.snooze(wake);
                } else {
                    if section == Section::Pinned && t.underlying_section() != Section::Pinned {
                        let first = self
                            .state
                            .threads
                            .iter()
                            .filter(|row| row.section == Section::Pinned && !row.unsent)
                            .min_by_key(|row| row.sidebar_order(Section::Pinned))
                            .map(|row| row.id);
                        t.pin_order = Some(self.sidebar_slot(id, section, first)?);
                    }
                    // Timer, manual wake and Undo all restore the existing shelf.
                    // Waking a settled conversation must not run settle hooks again.
                    let next = if section == Section::Active && t.section == Section::Snoozed {
                        t.underlying_section()
                    } else {
                        section
                    };
                    if next == Section::Active
                        && matches!(t.section, Section::Settled | Section::Snoozed)
                    {
                        t.returned_at_ms = Some(chrono::Utc::now().timestamp_millis());
                        t.active_order = None;
                    }
                    t.section = next;
                    t.snoozed_from = None;
                    t.wake = None;
                    if settling {
                        t.settled_at = Some(now());
                    } else if next != Section::Settled {
                        t.settled_at = None;
                    }
                }
                if settling || section == Section::Archived {
                    self.terminals.close_thread(id);
                }
            }
            Edit::Label(labels) => t.labels = labels,
            Edit::UnlinkPull(url) => t.linked_pulls.retain(|p| p.url != url),
            Edit::SetDraft(draft) => t.draft = draft,
            Edit::ReplaceUnsent {
                revision,
                text,
                files,
            } => {
                // An existing conversation can also have an unsent follow-up.
                // Only change its composer at the revision shown in the sidebar.
                ensure!(
                    t.revision == revision
                        && (text.is_empty() && files.is_empty()
                            || t.draft.is_empty() && t.draft_files.is_empty()),
                    "The draft has changed."
                );
                return self.edit(id, Edit::Compose(text, files));
            }
            Edit::Compose(text, files) => {
                ensure!(
                    files.len() <= 100 && files.iter().all(|p| p.is_absolute()),
                    "Use up to 100 absolute file paths"
                );
                t.draft = text;
                t.draft_files = files;
            }
            Edit::UpdateQueued {
                expected,
                replacement,
                stash,
            } => {
                // Queue edits have a different lifetime from the normal draft.
                // Compare just this item, since a different draft or queue
                // tail can legitimately change before the save arrives.
                let key = expected.id;
                self.check_queued_edit(id, key)?;
                let index = t
                    .queue
                    .iter()
                    .position(|item| item == expected.as_ref())
                    .context("The queued message changed or has already started.")?;
                ensure!(
                    replacement.id == key && replacement.agent_origin == expected.agent_origin,
                    "Cannot change the identity of a queued message"
                );
                let mut next = *replacement;
                if stash {
                    ensure!(
                        self.state.stash.len() < 100,
                        "Stash full. Remove a prompt first."
                    );
                    ensure!(
                        !next.text.trim().is_empty() || !next.files.is_empty(),
                        "Empty draft"
                    );
                    ensure!(
                        fits_message(&next.text)
                            && next.files.len() <= 100
                            && next.files.iter().all(|path| path.is_absolute()),
                        "Draft exceeds limits"
                    );
                    next.id = Id::new_v4();
                    t.queue.remove(index);
                    t.queued_at.remove(&key);
                    let mut stash = self.state.stash.clone();
                    stash.insert(
                        0,
                        StashedPrompt {
                            prompt: next,
                            stashed_at: Some(now()),
                        },
                    );
                    // Moving an edited message must neither clear nor replace
                    // the ordinary composer draft, even for identical text.
                    self.db.stash(&stash, Some(&t))?;
                    self.state.stash = stash;
                    self.publish(t, None);
                    self.emit(Event::Stash(self.state.stash.clone()));
                    self.emit(Event::TurnEnded(key, Some("Moved to stash".into())));
                    return Ok(());
                }
                self.validate(&t, &next)?;
                t.queue[index] = next;
            }
            Edit::RemoveQueued(key) => {
                self.check_queued_edit(id, key)?;
                let index = t
                    .queue
                    .iter()
                    .position(|p| p.id == key)
                    .context("No queued message")?;
                t.queue.remove(index);
                t.queued_at.remove(&key);
                self.save(t, None)?;
                self.emit(Event::TurnEnded(key, Some("Removed from queue".into())));
                return Ok(());
            }
            Edit::ResumeQueued(key) => {
                ensure!(!t.has_live_provider(), "A turn is already running");
                let index = t
                    .queue
                    .iter()
                    .position(|p| p.id == key)
                    .context("No queued message")?;
                let prompt = t.queue.remove(index);
                return self.launch_turn(t, prompt);
            }
            Edit::ContinueInterrupted(notice, selection) => {
                let prompt = self.interrupted_prompt(&t, notice, &selection)?;
                return self.start_turn(t, prompt, None, false, Some(notice), None);
            }
            Edit::ResumeQueue => {
                ensure!(!t.has_live_provider(), "A turn is already running");
                ensure!(!t.queue.is_empty(), "No queued message");
                let prompt = t.queue.remove(0);
                return self.launch_turn(t, prompt);
            }
            Edit::LeaveMissing(previous) => {
                ensure!(
                    t.cwd == previous && workspace::missing_folder(&previous)?,
                    "The workspace changed. Check the current folder again."
                );
                ensure!(
                    !t.unsent
                        && !t.side_chat
                        && t.delegation.is_none()
                        && t.section != Section::Archived,
                    "Choose an active main conversation to leave this workspace."
                );
                return self.edit(id, Edit::Move(None));
            }
            Edit::Move(project) => {
                ensure!(
                    t.queue.is_empty() && !t.tasks.iter().any(|a| a.next.is_some()),
                    "Remove queued messages and pause scheduled tasks before moving"
                );
                ensure!(
                    !t.has_live_provider() && !self.busy.contains_key(&id),
                    "Workspace in use"
                );
                let cwd = if t.unsent {
                    self.draft_cwd(project, id)?
                } else if project.is_none() {
                    if t.project.is_none() && t.cwd.is_dir() && !self.scratch_draft(&t) {
                        t.cwd.clone()
                    } else {
                        self.scratch_folder(id, &t.title)?
                    }
                } else {
                    self.cwd(project, id)?
                };
                ensure!(
                    cwd.is_dir(),
                    "The destination directory is unavailable: {}",
                    cwd.display()
                );
                if t.cwd != cwd {
                    t.checkpoints.clear();
                    t.latest_turn = None;
                }
                t.cwd = cwd;
                t.project = project;
                t.checkout_selected = Some(false);
                t.planned_worktree = None;
                t.clear_sessions();
                self.terminals.close_thread(id);
            }
            Edit::CloseUnusedSideChat => {
                // Another client may have used this chat since the tab was opened.
                if t.side_chat
                    && t.unsent
                    && !t.has_live_provider()
                    && t.draft.is_empty()
                    && t.draft_files.is_empty()
                    && t.tasks.is_empty()
                    && t.queue.is_empty()
                    && self.terminals.list(id).is_empty()
                    && self.db.history(id)?.is_empty()
                {
                    return self.edit(id, Edit::Delete);
                }
                return Ok(());
            }
            Edit::Delete => {
                ensure!(
                    !t.has_live_provider() && !self.busy.contains_key(&id),
                    "Workspace in use"
                );
                self.db.remove(id, false)?;
                self.titles.remove(&id);
                self.cancel_suggestion(id);
                self.state.threads.retain(|t| t.id != id);
                self.reclaim_answer_files();
                self.terminals.close_thread(id);
                self.emit(Event::Removed(id));
                self.clear_woke(id);
                return Ok(());
            }
        }
        self.save(t, None)?;
        if clear_woke {
            self.clear_woke(id);
        }
        if settling && let Err(error) = self.run_project_action(id, true) {
            self.emit(Event::Error(format!(
                "Could not run settle action. {error:#}"
            )));
        }
        Ok(())
    }
    fn check_queued_edit(&self, id: Id, key: Id) -> Result<()> {
        ensure!(
            self.runs.get(&id).and_then(|r| r.dispatching) != Some(key),
            "This message is already being sent."
        );
        ensure!(
            self.runs
                .get(&id)
                .and_then(|r| r.steering.as_ref())
                .and_then(|s| s.queued)
                != Some(key),
            "Waiting for the agent to confirm this queued message"
        );
        Ok(())
    }
    fn steer(
        &mut self,
        id: Id,
        turn: Id,
        text: String,
        queued: Option<Id>,
    ) -> Result<tokio::sync::oneshot::Receiver<Result<Event>>> {
        ensure!(
            !text.trim().is_empty() && fits_message(&text),
            "Enter a message of up to 120,000 characters"
        );
        ensure!(
            !text.trim_start().starts_with('/')
                || ProviderCommand::parse(&text, &[]).is_some_and(ProviderCommand::during_turn),
            "Queue slash commands for the next turn"
        );
        let run = self
            .runs
            .get_mut(&id)
            .filter(|r| r.id == turn && !r.stop.is_cancelled() && r.ending.is_none())
            .context("That turn has ended")?;
        ensure!(run.pending.is_none(), "Answer the current question first");
        ensure!(run.steering.is_none(), "Waiting for the previous follow-up");
        let sender = run
            .steer
            .as_ref()
            .context("Steering is available for Codex turns only")?;
        let (tx, rx) = tokio::sync::oneshot::channel();
        sender
            .try_send(provider_reviews(&text))
            .map_err(|_| anyhow::anyhow!("Agent no longer accepting follow-ups"))?;
        run.steering = Some(provider::PendingSteer {
            text,
            queued,
            reply: tx,
        });
        Ok(rx)
    }
    fn submit(&mut self, id: Id, mut prompt: Prompt, draft: bool) -> Result<Event> {
        ensure!(!self.shutting_down, "Server is shutting down");
        let mut t = self.thread(id)?.clone();
        let key = Id::new_v4();
        prompt.id = key;
        if draft && t.draft == prompt.text && t.draft_files == prompt.files {
            t.draft.clear();
            t.draft_files.clear();
        }
        if t.has_live_provider() {
            self.enqueue(t, prompt)?;
            self.clear_woke(id);
            if let Some(question) = self.runs.get(&id).and_then(|run| run.pending.clone()) {
                return Ok(Event::QueuedBehindQuestion(key, question));
            }
        } else {
            ensure!(
                t.queue.is_empty(),
                "Resume or remove the paused messages first"
            );
            self.launch_turn(t, prompt)?;
            self.clear_woke(id);
        }
        Ok(Event::Accepted(key))
    }
    fn enqueue(&mut self, mut t: Thread, prompt: Prompt) -> Result<()> {
        self.validate(&t, &prompt)?;
        t.queued_at.insert(prompt.id, now());
        t.queue.push(prompt);
        self.save(t, None)
    }
    fn check_post(&self, t: &Thread, selection: &Selection) -> Result<()> {
        ensure!(
            &t.selection == selection,
            "The model or permissions changed. Check the thread and retry."
        );
        ensure!(
            !self.runs.get(&t.id).is_some_and(|r| r.pending.is_some()),
            "A question just arrived. Check the thread before answering."
        );
        Ok(())
    }
    fn interrupted_prompt(&self, t: &Thread, notice: Id, selection: &Selection) -> Result<Prompt> {
        ensure!(!t.has_live_provider(), "A turn is already running");
        let history = self.db.latest_interruption(t.id, notice)?;
        ensure!(
            selection.provider == t.selection.provider
                && self
                    .state
                    .providers
                    .iter()
                    .any(|p| p.name == selection.provider
                        && matches!(p.driver_name(), "Codex" | "Claude")),
            "The provider session cannot be resumed."
        );
        let (text, files, selection) = if t.sessions.contains_key(&selection.provider) {
            (
                "Continue where you left off.".to_owned(),
                Vec::new(),
                selection.clone(),
            )
        } else {
            // A pre-start interruption has no native session to continue.
            // start_turn will validate the original attachments and build
            // the same context handoff as any other new session.
            let (original, saved) = t
                .startup_prompt(&history, selection)
                .context("The interrupted prompt can no longer be resumed.")?;
            (original.text.clone(), original.files.clone(), saved.clone())
        };
        Ok(Prompt {
            id: Id::new_v4(),
            text,
            files,
            selection,
            ..Default::default()
        })
    }
    fn validate(&self, t: &Thread, prompt: &Prompt) -> Result<()> {
        ensure!(
            !t.background_only
                || t.selection == prompt.selection
                || self.runs.get(&t.id).is_some_and(|r| r.stop.is_cancelled()),
            "Stop background work before changing the provider, model, permissions or plan mode."
        );
        self.validate_prompt(t, prompt)?;
        ensure!(
            !workspace::missing_folder(&t.cwd)?,
            "Workspace folder is missing"
        );
        self.check_worktree(&t.cwd)?;
        ensure!(
            !self.busy.values().any(|path| path == &t.cwd),
            "Workspace in use"
        );
        Ok(())
    }
    fn validate_prompt(&self, t: &Thread, prompt: &Prompt) -> Result<()> {
        ensure!(
            !t.conversation_locked(),
            "This copy of the thread is read-only."
        );
        if let Some(task) = &t.delegation {
            ensure!(
                task.remote.is_none(),
                "Open the child on its linked machine to continue this conversation."
            );
            delegation::validate_access(&task.selection, &prompt.selection)?;
            if let Some(parent) = t.parent.and_then(|id| self.thread(id).ok()) {
                delegation::validate_access(&parent.selection, &prompt.selection)?;
            } else if t.parent.is_some() {
                ensure!(
                    task.status != DelegationStatus::Running,
                    "Missing subagent parent"
                );
            }
        }
        if let Some(driver) = self
            .state
            .providers
            .iter()
            .find(|p| p.name == prompt.selection.provider)
            .map(Provider::driver_name)
            && let Some(command) = ProviderCommand::for_driver(driver, &prompt.text, &prompt.files)
        {
            match command {
                ProviderCommand::Compact => {
                    ensure!(
                        t.sessions.contains_key(&prompt.selection.provider),
                        "Send a message before compacting this conversation."
                    );
                }
                ProviderCommand::Pause | ProviderCommand::Resume if driver == "Claude" => {
                    anyhow::bail!(
                        "Claude goals cannot be paused or resumed. Send /goal clear to remove the goal."
                    );
                }
                ProviderCommand::Set(objective) if driver == "Codex" => {
                    let length = objective.chars().count();
                    ensure!(
                        length <= 4000,
                        "The goal objective is {length} characters. Codex supports at most 4000. Shorten it and send /goal again. The current goal was not changed."
                    );
                }
                ProviderCommand::Feedback(_) => {
                    ensure!(
                        t.sessions.contains_key(&prompt.selection.provider),
                        "Start a Codex thread first. Send a message before you submit feedback."
                    );
                }
                _ => {}
            }
        }
        ensure!(
            t.section != Section::Archived,
            "Unarchive this thread first"
        );
        ensure!(
            !prompt.text.trim().is_empty() || !prompt.files.is_empty(),
            "Empty message"
        );
        ensure!(
            fits_message(&prompt.text) && prompt.files.len() <= 100,
            "Message exceeds limits"
        );
        ensure!(
            self.state
                .providers
                .iter()
                .any(|p| p.name == prompt.selection.provider && p.installed),
            "Provider not installed. Check Settings → Providers."
        );
        for path in &prompt.files {
            ensure!(
                path.is_absolute() && (path.is_file() || path.is_dir()),
                "File or folder unavailable: {}",
                path.display()
            );
        }
        Ok(())
    }
    fn compact_idle(&mut self) {
        let time = now();
        let due = self
            .state
            .threads
            .iter()
            .filter(|t| {
                t.prompt_cache_expires
                    .is_some_and(|expiry| expiry > time && expiry - time <= 120)
                    && !t.conversation_locked()
                    && !t.has_live_provider()
                    && !t.unsent
                    && !t.side_chat
                    && t.queue.is_empty()
                    && t.draft.is_empty()
                    && t.draft_files.is_empty()
                    && t.limit_resume.is_none()
                    && matches!(t.section, Section::Active | Section::Pinned)
                    && t.goal.is_none()
                    && !self.busy.contains_key(&t.id)
                    && !self.runs.contains_key(&t.id)
                    && t.sessions.contains_key(&t.selection.provider)
                    && t.context_window
                        .as_ref()
                        .is_some_and(|c| c.used_tokens >= 200_000)
                    && self.state.options.idle_compaction(&t.selection.provider)
                        == "Before the cache expires (beta)"
                    && self.state.providers.iter().any(|p| {
                        p.name == t.selection.provider && p.driver_name() == "Claude" && p.ready
                    })
            })
            .cloned()
            .collect::<Vec<_>>();
        for t in due {
            let prompt = Prompt {
                readable_threads: Vec::new(),
                agent_origin: false,
                id: Id::new_v4(),
                selection: t.selection.clone(),
                text: "/compact".into(),
                files: vec![],
            };
            let _ = self.launch_turn(t, prompt);
        }
    }
    fn launch_turn(&mut self, t: Thread, prompt: Prompt) -> Result<()> {
        self.start_turn(t, prompt, None, false, None, None)
    }
    fn start_turn(
        &mut self,
        mut t: Thread,
        prompt: Prompt,
        previous_owner: Option<Thread>,
        fresh: bool,
        resumed_from: Option<Id>,
        parked: Option<Box<provider::Parked>>,
    ) -> Result<()> {
        ensure!(!self.shutting_down, "Server is shutting down");
        ensure!(
            t.planned_worktree.is_none(),
            "Create the selected worktree or choose Current checkout before sending."
        );
        self.validate(&t, &prompt)?;
        let id = t.id;
        t.limit_resume = None;
        t.startup_retry = None;
        t.has_completed_run = Some(false);
        t.unread = Some(false);
        t.last_error = Some(false);
        t.prompt_cache_expires = None;
        t.extension_statuses.clear();
        t.activate();
        let needs_title = t.unsent && t.title == "New thread" && !prompt.text.trim().is_empty();
        let joining_group = t.unsent && t.group.is_some();
        if t.unsent || t.created_at_ms.is_none() {
            t.created_at_ms = Some(chrono::Utc::now().timestamp_millis());
        }
        t.unsent = false;
        if joining_group {
            let group = t.group.take();
            t.join_group(group);
            self.inherit_group_snooze(&mut t);
        }
        t.checkout_selected = Some(true);
        if t.title == "New thread" {
            t.title = prompt.preview_title();
        }
        t.updated = now();
        // On a provider change the old native session no longer has the full
        // timeline. Returning to that provider must include intervening turns.
        if fresh || t.selection.provider != prompt.selection.provider {
            t.clear_sessions();
        } else if t.selection.model != prompt.selection.model {
            t.context_window = None;
        }
        let mut effective = prompt.clone();
        let provider = self
            .state
            .providers
            .iter()
            .find(|p| p.name == prompt.selection.provider)
            .context("Unknown provider")?
            .clone();
        let mut runtime = provider::Runtime::load(&self.db, &provider)?;
        effective.restrict_thread_reads();
        let prompt_body = provider_reviews(&prompt.text);
        // Expand only direct children in this checkout. Keep the original prompt
        // in history and limit the amount of context introduced by references.
        let mut related = Vec::new();
        let mut referenced = std::collections::HashSet::new();
        for (_, side) in side_links(&prompt.text) {
            if !referenced.insert(side) {
                continue;
            }
            ensure!(
                referenced.len() <= 8,
                "Attach at most eight side chats to one message."
            );
            let child = self
                .thread(side)
                .context("The referenced side chat was deleted.")?;
            ensure!(
                child.side_chat && child.parent == Some(id) && !child.unsent && child.cwd == t.cwd,
                "Only side chats from this thread and checkout can be referenced."
            );
            let history = self.db.history(side)?;
            let start = history
                .iter()
                .rposition(|m| matches!(m.role, Role::Divider))
                .map_or(0, |i| i + 1);
            related.extend(
                history
                    .into_iter()
                    .skip(start)
                    .filter(|m| matches!(m.role, Role::User | Role::Assistant | Role::Plan)),
            );
        }
        effective.text = handoff::prepend(&related, &prompt_body);
        let mut fallback = None;
        if !fresh && !t.sessions.contains_key(&prompt.selection.provider) {
            let messages = self.db.history(id)?;
            // Interrupted startup attempts never reached the provider. Follow
            // the retry links back to the history seen by the original prompt.
            let mut history = messages.as_slice();
            let mut retry = resumed_from;
            while let [earlier @ .., attempt, notice] = history
                && retry == Some(notice.id)
                && notice.interrupted_prompt == Some(attempt.id)
            {
                retry = attempt.resumed_from;
                history = earlier;
            }
            let transcript = if t.side_chat
                && t.delegation.is_none()
                && history.is_empty()
                && let Some(parent) = t.parent
                && self
                    .thread(parent)
                    .is_ok_and(|p| p.cwd == t.cwd && p.section != Section::Archived)
            {
                handoff::prepend(&self.db.history(parent)?, &effective.text)
            } else {
                handoff::prepend(history, &effective.text)
            };
            if let Some(through) = t.resume_through
                && history.last().is_some_and(|m| m.id == through)
                && matches!(provider.driver_name(), "Claude" | "Codex")
            {
                runtime.fork = self.db.native_point(&t, through, &provider)?;
            }
            if runtime.fork.is_some() {
                fallback = Some(transcript);
            } else {
                runtime.shortened = t.resume_through.is_some() && effective.text != transcript;
                effective.text = transcript;
            }
        } else if !fresh && !matches!(prompt.selection.provider.as_str(), "Claude" | "Codex") {
            // Older clients saved ACP session IDs even for agents without loadSession.
            fallback = Some(handoff::prepend(&self.db.history(id)?, &effective.text));
        }
        t.selection = prompt.selection.clone();
        t.running = true;
        t.background_only = false;
        t.background_edits = parked.is_some();
        t.active_turn = Some(prompt.id);
        t.latest_turn = Some(prompt.id);
        t.queued_at.remove(&prompt.id);
        let mut m = Message::new(id, Role::User, &prompt.text);
        m.agent_origin = prompt.agent_origin;
        if let Some(time) = m.user_timestamp() {
            t.latest_user_at = Some(time);
        }
        m.resumed_from = resumed_from;
        m.id = prompt.id;
        m.selection = Some(Box::new(t.selection.clone()));
        m.files = prompt.files.clone();
        runtime.gateway = self.gateway.prepare();
        runtime.unattended = parked.is_none()
            && (t.delegation.as_ref().is_some_and(|d| d.turn == prompt.id)
                || t.tasks.iter().any(|task| task.prompt.id == prompt.id)
                || self.workflow_turn(prompt.id));
        runtime.private |= runtime.gateway.is_some();
        runtime.suggest = self.state.options.suggest_next_prompt(t.project)
            && !t.side_chat
            && matches!(provider.driver_name(), "Codex" | "Claude")
            && !t.tasks.iter().any(|task| task.prompt.id == prompt.id)
            && ProviderCommand::for_driver(provider.driver_name(), &prompt.text, &prompt.files)
                .is_none();
        runtime.ask_resume = self.state.options.idle_compaction(&provider.name) != "Never"
            && prompt.text.trim() != "/compact";
        if provider.driver_name() == "Pi"
            && prompt.files.is_empty()
            && let Some(name) = prompt
                .text
                .trim()
                .strip_prefix('/')
                .and_then(|s| s.split_whitespace().next())
            && !name.contains('/')
        {
            // Commands installed after discovery or local to one checkout
            // must also reach Pi without a transcript or plan prefix.
            let known = provider.health.commands.contains_key(name) || name.starts_with("skill:");
            runtime.pi_command = Some((prompt.text.trim().to_owned(), known));
        }
        if ProviderCommand::for_driver(provider.driver_name(), &prompt.text, &prompt.files)
            .is_some()
        {
            effective.text.clone_from(&prompt.text);
            if runtime.fork.is_some() {
                fallback = Some(prompt.text.clone());
            }
            if provider.driver_name() == "Pi" {
                fallback = None;
            }
        }
        if self.scratch_draft(&t) {
            t.cwd = self.scratch_folder(id, &prompt.text)?;
        }
        if let Some(previous) = previous_owner {
            self.db
                .commit_with_previous(&t, Some(&m), Some(&previous))?;
            self.publish(previous, None);
            self.publish(t.clone(), Some(m));
        } else {
            self.save(t.clone(), Some(m))?;
        }
        if needs_title {
            // Keep the prompt-derived title if automatic naming is unavailable.
            let _ = self.start_title(&t, &prompt_body, Some(prompt.id));
        }
        let run = provider::start(
            (provider, runtime),
            t,
            effective,
            fallback,
            self.updates.clone(),
            self.root.clone(),
            parked,
        );
        self.runs.insert(id, run);
        Ok(())
    }
    fn update(&mut self, owner: &Arc<Mutex<Self>>, run_id: Id, update: Update) -> Result<()> {
        if let Update::Suggestion(id, text) = update {
            if self.predicting.get(&id).is_some_and(|p| p.run == run_id) {
                self.predicting.remove(&id);
                if let Some(text) = text
                    && self.may_predict(id)
                {
                    let prediction = PromptSuggestion { turn: run_id, text };
                    self.state.suggestions.insert(id, prediction.clone());
                    self.emit(Event::PromptSuggestion(id, Some(prediction)));
                }
            }
            return Ok(());
        }
        if let Update::PreparedTask(prepared) = update {
            return self.finish_scheduled_workspace(run_id, prepared);
        }
        if let Update::Title(id, result) = update {
            return self.finish_title(run_id, id, result);
        }
        if let Update::CreatedPull(id, cwd, pull) = update {
            // Bind an observed creation before scheduling its metadata lookup.
            if let Ok(thread) = self.thread(id)
                && thread.cwd == cwd
                && !thread
                    .linked_pulls
                    .iter()
                    .any(|p| p.url.eq_ignore_ascii_case(&pull.url))
            {
                let mut thread = thread.clone();
                let pending = (pull.key, pull.url.clone());
                thread.linked_pulls.insert(0, *pull);
                self.save(thread, None)?;
                self.refresh_links(owner, id, vec![pending]);
            }
            return Ok(());
        }
        let Some((&id, run)) = self.runs.iter_mut().find(|(_, r)| r.id == run_id) else {
            if let Update::Orchestration { reply, .. } = update {
                let _ = reply.send(Err("The calling turn has ended.".into()));
            }
            return Ok(());
        };
        if run.stop.is_cancelled()
            && matches!(update, Update::Question(_) | Update::Orchestration { .. })
        {
            return Ok(());
        }
        match update {
            Update::Orchestration {
                name,
                arguments,
                reply,
            } => {
                self.orchestrate(owner, id, &name, arguments, reply);
            }
            Update::Suggestion(..)
            | Update::Title(..)
            | Update::PreparedTask(_)
            | Update::CreatedPull(..) => unreachable!(),
            Update::Baseline(ready) => {
                if let Some(before) = run.baseline.get() {
                    self.db.baseline(run_id, before)?;
                }
                let _ = ready.send(());
            }
            Update::NativePoint(driver, point) => run.native_point = Some((driver, point)),
            Update::Checkpoint(patch) => {
                run.checkpoint = Some(patch);
                if run.replied {
                    let mut thread = self
                        .state
                        .threads
                        .iter()
                        .find(|t| t.id == id)
                        .unwrap()
                        .clone();
                    // Keep the patch in the run if this write fails. The final
                    // save can retry it after a temporary database lock.
                    self.db.finish_turn(
                        &mut thread,
                        run_id,
                        std::iter::empty(),
                        None,
                        run.checkpoint.as_ref(),
                        None,
                    )?;
                    run.checkpoint = None;
                    self.publish(thread, None);
                }
            }
            Update::ClaimFollowup(reply) => {
                // Serialize the hand-off with queue edits. Once claimed, the
                // prompt must stay in the queue until its checkpoint is saved.
                run.dispatching = self
                    .state
                    .threads
                    .iter()
                    .find(|t| t.id == id)
                    .and_then(|t| run.followup(t));
                let _ = reply.send(run.dispatching.is_some());
            }
            Update::Parked(process) => {
                if !run.stop.is_cancelled() {
                    run.parked = Some(process);
                }
            }
            Update::Background(ready) => {
                if run.stop.is_cancelled() || run.ending.is_some() {
                    return Ok(());
                }
                let report = ready && !run.replied;
                let mut thread = self.thread(id)?.clone();
                thread.background_only = ready;
                thread.background_edits = true;
                thread.running = !ready;
                thread.has_completed_run = Some(ready);
                thread.unread = Some(ready && !thread.side_chat);
                thread.updated = now();
                if report {
                    for ((thread, key), row) in &mut self.partial {
                        if *thread == id
                            && key.starts_with("tool:command:")
                            && row.activity_status == Some(ActivityStatus::Pending)
                        {
                            row.activity_kind = Some(ActivityKind::Background);
                            let _ = self.events.send(Event::Message(row.clone()));
                        }
                    }
                    if let Some(task) = thread.tasks.iter_mut().find(|t| t.prompt.id == run_id) {
                        task.last_success = Some(true);
                    }
                    let run = self.runs.get_mut(&id).unwrap();
                    let mut saved = thread.clone();
                    if let Err(error) = self.db.finish_turn(
                        &mut saved,
                        run_id,
                        self.partial.values().filter(|m| m.thread == id),
                        None,
                        run.checkpoint.as_ref(),
                        run.native_point,
                    ) {
                        let updates = self.updates.clone();
                        tokio::spawn(async move {
                            tokio::time::sleep(std::time::Duration::from_secs(3)).await;
                            let _ = updates.send((run_id, Update::RetryBackground)).await;
                        });
                        self.publish(thread, None);
                        return Err(
                            error.context("Could not save the reply. Retrying automatically.")
                        );
                    }
                    run.checkpoint = None;
                    run.native_point = None;
                    run.replied = true;
                    if let Some(next) = saved.queue.iter().find(|p| !run.paused.contains(&p.id))
                        && next.selection != saved.selection
                    {
                        self.emit(Event::TurnEnded(next.id, Some("Stop background work to switch settings, then resume this queued message.".into())));
                    }
                    self.publish(saved, None);
                    self.emit(Event::TurnEnded(run_id, None));
                } else {
                    self.save_progress(thread)?;
                }
            }
            Update::RetryBackground => {
                if !run.replied && self.thread(id)?.background_only {
                    return self.update(owner, run_id, Update::Background(true));
                }
            }
            Update::BackgroundStopped => self.stop_background_rows(id)?,
            Update::UsageBlocked => run.blocked = true,
            Update::UsageLimit(reset) => {
                run.limit_reset = reset;
                let provider = self.thread(id)?.selection.provider.clone();
                let limits = &mut self.state.exhausted_until;
                let changed = match reset.filter(|t| *t > now()) {
                    Some(t) => limits.insert(provider, t) != Some(t),
                    None => limits.remove(&provider).is_some(),
                };
                if changed {
                    self.emit(Event::Snapshot(self.state.clone()));
                }
            }
            Update::Goal(goal) => {
                let mut t = self.thread(id)?.clone();
                if t.goal != goal {
                    t.goal = goal;
                    self.save(t, None)?;
                }
            }
            Update::AgentTasks(tasks) => {
                let mut t = self.thread(id)?.clone();
                if t.agent_tasks != tasks {
                    t.agent_tasks = tasks;
                    self.save(t, None)?;
                }
            }
            Update::Steered(result) => {
                if let Some(provider::PendingSteer {
                    text,
                    queued,
                    reply,
                }) = run.steering.take()
                {
                    let delivered = result.is_ok();
                    let result = result.and_then(|_| {
                        let mut t = self.thread(id)?.clone();
                        let mut follow_up = Message::new(id, Role::User, text);
                        follow_up.steered_turn = Some(run_id);
                        if let Some(key) = queued {
                            let index = t
                                .queue
                                .iter()
                                .position(|p| p.id == key)
                                .context("Delivered follow-up is no longer in the queue")?;
                            // Preserve the identity that waiting clients received on submit.
                            follow_up.id = key;
                            follow_up.agent_origin = t.queue.remove(index).agent_origin;
                            follow_up.selection = Some(Box::new(t.selection.clone()));
                            t.queued_at.remove(&key);
                        } else if t.draft == follow_up.text && t.draft_files.is_empty() {
                            t.draft.clear();
                            t.draft_files.clear();
                        }
                        self.save(t, Some(follow_up))
                            .context("Follow-up delivered, but history could not be saved")?;
                        Ok(Event::Ok)
                    });
                    if delivered
                        && queued.is_some()
                        && result.is_err()
                        && let Some(run) = self.runs.get_mut(&id)
                    {
                        // The provider already has the text, even if the database still
                        // lists it in the queue. Do not send it again on turn completion.
                        run.pause_queue = true;
                    }
                    let _ = reply.send(result);
                }
            }
            Update::Question(q) => {
                run.pending = Some(q.clone());
                self.emit(Event::Question(q));
                self.answer_delegation_wait(id, false);
            }
            Update::QuestionExpired(key) => {
                if run.pending.take_if(|q| q.id == key).is_some() {
                    self.emit(Event::QuestionExpired(id, key));
                }
            }
            Update::ForgetSession => {
                let mut t = self.thread(id)?.clone();
                t.sessions.remove(&t.selection.provider);
                t.claude_cost = None;
                t.context_window = None;
                t.prompt_cache_expires = None;
                self.save(t, None)?;
            }
            Update::Session(session) => self.record_session(id, session, false)?,
            Update::ExtensionStatus { key, text } => {
                let mut t = self.thread(id)?.clone();
                if text.is_empty() {
                    if t.extension_statuses.remove(&key).is_none() {
                        return Ok(());
                    }
                } else {
                    if t.extension_statuses.get(&key).is_some_and(|v| v == &text)
                        || t.extension_statuses.len() >= 32
                            && !t.extension_statuses.contains_key(&key)
                    {
                        return Ok(());
                    }
                    t.extension_statuses.insert(key, text);
                }
                self.publish(t, None);
            }
            Update::CodexSession(session, ready) => {
                self.record_session(id, session, true)?;
                let _ = ready.send(());
            }
            Update::Html(page) => {
                let mut message = Message::new(id, Role::Assistant, page.title.clone());
                message.html = Some(page.into());
                self.db.message(&message)?;
                self.emit(Event::Message(message));
            }
            Update::Part(key, role, text, append, approval_summary, activity_status) => {
                let entry = (id, key);
                if append && let Some(m) = self.partial.get_mut(&entry) {
                    let before = m.text.len();
                    m.text.push_str(&text);
                    if before / 2048 != m.text.len() / 2048 {
                        self.db.message(m)?;
                    }
                    let message = m.id;
                    self.emit(Event::Delta(id, message, before, text));
                } else {
                    let mut m = Message::new(id, role, text);
                    m.approval_summary = approval_summary;
                    m.activity_status = activity_status;
                    m.activity_kind = if entry.1.starts_with("tool:agent:") {
                        Some(ActivityKind::Agent)
                    } else if entry.1.starts_with("tool:background:") {
                        Some(ActivityKind::Background)
                    } else {
                        None
                    };
                    if let Some(previous) = self.partial.get(&entry) {
                        m.id = previous.id;
                        m.activity_kind = m.activity_kind.or(previous.activity_kind);
                    }
                    self.partial.insert(entry, m.clone());
                    let saved = self.db.message(&m);
                    self.emit(Event::Message(m));
                    saved?;
                }
            }
            Update::Usage {
                usage,
                cost_usd,
                context_window,
            } => {
                let mut t = self.thread(id)?.clone();
                t.context_window = context_window.map(Box::new);
                let provider = t.selection.provider.clone();
                let model = t.selection.model.clone();
                t.usage_by_provider
                    .entry(provider.clone())
                    .or_default()
                    .accumulate(usage);
                t.usage.accumulate(usage);
                let timestamp = now();
                let speed = if t.selection.ultrafast {
                    UsageSpeed::Ultrafast
                } else if t.selection.fast {
                    UsageSpeed::Fast
                } else {
                    UsageSpeed::Standard
                };
                let mut sample = UsageSample {
                    timestamp,
                    provider,
                    model,
                    usage,
                    speed,
                    calls: 1,
                    cost_usd: cost_usd.filter(|n| n.is_finite() && *n >= 0.),
                    ..Default::default()
                };
                let driver = self
                    .state
                    .providers
                    .iter()
                    .find(|p| p.name == sample.provider)
                    .map_or(sample.provider.as_str(), |p| p.driver_name());
                let driver = driver.to_owned();
                sample.native_session = t
                    .sessions
                    .get(&sample.provider)
                    .map(|session| import::usage::native_key(&driver, session));
                if driver == "Claude"
                    && let (Some(key), Some(total)) = (sample.native_session, sample.cost_usd)
                {
                    // A pre-upgrade session has no reliable baseline. Use
                    // token pricing for that first reply, then exact deltas.
                    sample.cost_usd = t.claude_cost.filter(|&(session, _)| session == key).map(
                        |(_, previous)| {
                            if total >= previous {
                                total - previous
                            } else {
                                total
                            }
                        },
                    );
                    t.claude_cost = Some((key, total));
                }
                sample.record(&mut t.usage_samples, &driver);
                self.save_progress(t)?;
            }
            Update::PromptCacheExpiry(expiry) => {
                let mut t = self.thread(id)?.clone();
                t.prompt_cache_expires = Some(expiry);
                self.save(t, None)?;
            }
            Update::Done(result, sample) => {
                let stopped = run.stop.is_cancelled();
                let reset = run.limit_reset.filter(|_| {
                    !stopped && result.is_err() && run.blocked && run.pending.is_none()
                });
                // An unacknowledged promotion must never auto-launch a second copy.
                let unresolved =
                    run.pause_queue || run.steering.as_ref().is_some_and(|s| s.queued.is_some());
                let resume = !stopped && result.is_ok() && !unresolved;
                run.pending = None;
                let notice = if stopped {
                    let mut notice = Message::new(
                        id,
                        Role::Notice,
                        if run.replied {
                            "Background work stopped"
                        } else {
                            "Turn interrupted"
                        },
                    );
                    // Only Codex waits for the server to record the session
                    // before sending the prompt. Earlier stops are retryable.
                    let thread = self.thread(id)?;
                    if thread.sessions.is_empty()
                        && self.state.providers.iter().any(|p| {
                            p.name == thread.selection.provider && p.driver_name() == "Codex"
                        })
                    {
                        notice.interrupted_prompt = Some(run_id);
                    }
                    Some(notice)
                } else {
                    result
                        .err()
                        .map(|e| Message::new(id, Role::Error, format!("{e:#}")))
                };
                self.runs.get_mut(&id).unwrap().ending = Some(provider::Ending {
                    notice,
                    reset,
                    resume,
                    attempts: 0,
                });
                self.try_finish(id)?;
                // finish() may already have started the next queued prompt.
                if resume
                    && let Some(sample) = sample
                    && self.may_predict(id)
                    && self.thread(id)?.queue.is_empty()
                {
                    self.predicting.insert(id, sample.start());
                }
            }
            Update::RetryFinish => self.try_finish(id)?,
        }
        Ok(())
    }
    // Live provider state can arrive only once. Keep it in the engine during
    // a transient write failure so finish_turn can persist it on the next try.
    fn save_progress(&mut self, thread: Thread) -> Result<()> {
        let result = self.db.commit(&thread, None);
        self.publish(thread, None);
        result
    }
    fn record_session(&mut self, id: Id, session: String, required: bool) -> Result<()> {
        let mut t = self.thread(id)?.clone();
        t.resume_through = None;
        if t.sessions.get(&t.selection.provider) != Some(&session) {
            t.context_window = None;
            t.claude_cost = self
                .state
                .providers
                .iter()
                .any(|p| p.name == t.selection.provider && p.driver_name() == "Claude")
                .then(|| (import::usage::native_key("Claude", &session), 0.));
            t.sessions.insert(t.selection.provider.clone(), session);
        }
        if required {
            self.save(t, None)
        } else {
            self.save_progress(t)
        }
    }
    fn stop_background_rows(&mut self, id: Id) -> Result<()> {
        let mut changed = Vec::new();
        for ((thread, _), message) in &mut self.partial {
            if *thread == id
                && message.activity_kind == Some(ActivityKind::Background)
                && message.activity_status == Some(ActivityStatus::Pending)
            {
                message.mark_interrupted();
                let _ = self.events.send(Event::Message(message.clone()));
                changed.push(message.clone());
            }
        }
        self.db.save_threads(&[], &changed)
    }
    fn try_finish(&mut self, id: Id) -> Result<()> {
        let Err(error) = self.finish(id) else {
            return Ok(());
        };
        let Some(run) = self.runs.get_mut(&id) else {
            return Err(error);
        };
        let Some(ending) = &mut run.ending else {
            return Err(error);
        };
        let run_id = run.id;
        let updates = self.updates.clone();
        let delay = 1_u64 << ending.attempts.min(4);
        ending.attempts = ending.attempts.saturating_add(1);
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_secs(delay)).await;
            let _ = updates.send((run_id, Update::RetryFinish)).await;
        });
        if ending.attempts == 1 {
            return Err(error.context("Could not save the completed turn. Retrying automatically. Queued messages will wait."));
        }
        Ok(())
    }
    fn finish(&mut self, id: Id) -> Result<()> {
        let run = self.runs.get(&id).context("No active turn")?;
        let run_id = run.id;
        let ending = run.ending.as_ref().context("The turn has not ended")?;
        let notice = ending.notice.clone();
        let reset = ending.reset;
        let resume = !self.shutting_down && (ending.resume || run.stop.is_cancelled());
        let mut t = self.thread(id)?.clone();
        // Publish the end of a turn without reporting an unanswered question as
        // answered. Clients use this distinction to recover unfinished forms.
        t.running = false;
        t.background_only = false;
        t.active_turn = None;
        t.startup_retry = notice
            .as_ref()
            .filter(|m| m.interrupted_prompt.is_some())
            .map(|m| m.id);
        t.has_completed_run = Some(
            run.replied
                || notice
                    .as_ref()
                    .is_none_or(|m| !matches!(m.role, Role::Notice)),
        );
        if !run.replied || notice.is_some() {
            t.unread =
                Some(t.has_completed_run == Some(true) && !t.side_chat && !run.stop.is_cancelled());
        }
        if notice.is_some() {
            t.last_error = Some(
                notice
                    .as_ref()
                    .is_some_and(|m| matches!(m.role, Role::Error)),
            );
            t.prompt_cache_expires = None;
            t.pause_active_goal();
        }
        if let Some(task) = t.tasks.iter_mut().find(|task| {
            task.prompt.id == run_id && task.last.is_some() && task.last_success.is_none()
        }) {
            task.last_success = Some(notice.is_none());
        }
        t.updated = now();
        if t.section == Section::Settled || (t.section == Section::Snoozed && notice.is_some()) {
            t.activate();
        }
        let completed_task = self.finish_delegation(&mut t, run_id, notice.as_ref())?;
        if !completed_task {
            self.arm_recovery(&mut t, reset);
        }
        let failure = notice.as_ref().map(|m| m.text.clone());
        let next = run.dispatching.or_else(|| {
            t.queue
                .iter()
                .find(|p| !run.paused.contains(&p.id))
                .map(|p| p.id)
        });
        let handoff = resume && next.is_some() && run.parked.is_some();
        for message in self.partial.values_mut().filter(|m| {
            m.thread == id
                && m.activity_status == Some(ActivityStatus::Pending)
                && !(handoff && m.activity_kind == Some(ActivityKind::Background))
        }) {
            message.mark_interrupted();
            let _ = self.events.send(Event::Message(message.clone()));
        }
        workspace::invalidate_repo_cache(&t.cwd);
        self.db.finish_turn(
            &mut t,
            run_id,
            self.partial.values().filter(|m| m.thread == id),
            notice.as_ref(),
            run.checkpoint.as_ref(),
            run.native_point,
        )?;
        self.partial.retain(|(tid, _), m| {
            *tid != id
                || handoff
                    && m.activity_kind == Some(ActivityKind::Background)
                    && m.activity_status == Some(ActivityStatus::Pending)
        });
        let mut run = self.runs.remove(&id).unwrap();
        self.publish(t, notice);
        run.finished.cancel();
        if !run.replied {
            self.emit(Event::TurnEnded(run_id, failure));
        }
        if completed_task && let Err(err) = self.deliver_delegation(id) {
            self.emit(Event::Error(format!(
                "Could not notify the parent thread. {err:#}"
            )));
        }
        let mut started = false;
        if resume && let Some(key) = next {
            let mut thread = self.thread(id)?.clone();
            if let Some(index) = thread.queue.iter().position(|p| p.id == key) {
                let prompt = thread.queue.remove(index);
                match self.start_turn(thread, prompt, None, false, None, run.parked.take()) {
                    Ok(()) => started = true,
                    Err(error) => {
                        self.emit(Event::Error(format!(
                            "Could not start the queued message. {error:#}"
                        )));
                        if handoff {
                            self.stop_background_rows(id)?;
                        }
                    }
                }
            }
        }
        for prompt in &self.thread(id)?.queue {
            if !started || run.paused.contains(&prompt.id) && run.stop.is_cancelled() {
                self.emit(Event::TurnEnded(
                    prompt.id,
                    Some("Queue paused. Resume it in the thread.".into()),
                ));
            }
        }
        if started && let Some(next) = self.runs.get_mut(&id) {
            next.paused = run.paused;
        }
        Ok(())
    }
}
impl Drop for Engine {
    fn drop(&mut self) {
        for run in self.runs.values() {
            run.task.abort();
        }
        for m in self.partial.values() {
            let _ = self.db.message(m);
        }
    }
}
