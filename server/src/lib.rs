mod actions;
mod analytics;
pub use analytics::{ClientInfo, DesktopFeature};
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
#[cfg(unix)]
pub use terminal::{PTY_HOLDER_ARG, run_pty_holder};
mod titles;
pub use titles::TextWriter;
pub mod transport;
mod workflows;
mod workspace;
mod worktree_cleanup;
pub use protocol::*;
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
    analytics: analytics::Analytics,
    client_info: Option<ClientInfo>,
    resources: resources::Sampler,
    inner: Arc<Mutex<Engine>>,
    events: broadcast::Sender<Event>,
    output: broadcast::Sender<Event>,
}

struct Engine {
    analytics: analytics::Analytics,
    gateway: gateway::Registry,
    workflows: workflows::State,
    _lock: std::fs::File,
    peers: transport::pairing::peers::Outgoing,
    scheduling: bool,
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
    partial: HashMap<(Id, String), Message>,
    terminals: terminal::Terminals,
    busy: HashMap<Id, PathBuf>,
    setting_up: HashMap<Id, (Id, tokio::sync::watch::Sender<bool>)>,
    removing_worktrees: std::collections::HashSet<PathBuf>,
    updates: mpsc::Sender<(Id, Update)>,
    repository_probes: mpsc::UnboundedSender<(Id, PathBuf)>,
}

impl Server {
    pub fn flush_analytics(&self) -> impl Future<Output = ()> + Send + use<> {
        let analytics = self.analytics.clone();
        async move { analytics.flush().await }
    }

    pub fn open(root: PathBuf) -> Result<Self> {
        Self::open_with_mode(root, false)
    }

    pub fn open_with_mode(root: PathBuf, desktop: bool) -> Result<Self> {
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
        delegation::recover(&mut state, &db)?;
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
        let analytics = analytics::Analytics::start(&root, &state, desktop);
        let inner = Arc::new(Mutex::new(Engine {
            analytics: analytics.clone(),
            gateway: gateway::Registry::load(&root),
            workflows: workflows::State::new(&root),
            _lock: lock,
            peers: Default::default(),
            scheduling: false,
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
            partial: HashMap::new(),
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
        Ok(Self {
            analytics,
            client_info: None,
            resources,
            inner,
            events,
            output,
        })
    }

    fn probe_sign_in_startup(inner: &Arc<Mutex<Engine>>, expected_generations: HashMap<String, Id>) {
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
    /// Direct synchronous snapshot plus optional thread history for
    /// zero-round-trip initial hydration in an embedded desktop window.
    pub fn initial_snapshot_and_history(
        &self,
        target_thread: Option<Id>,
    ) -> (Snapshot, Option<(Id, Vec<Message>)>) {
        let engine = self.inner.lock().unwrap();
        let snapshot = engine.state.clone();
        let history = target_thread
            .filter(|id| engine.state.threads.iter().any(|t| t.id == *id && !t.unsent))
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
    async fn request_at(&self, req: Request, expected: Option<PathBuf>) -> Result<Event> {
        let events = self
            .client_info
            .map(|info| self.analytics.command(&req, info));
        let result = self.execute(req, expected).await;
        if let (Ok(reply), Some(events)) = (&result, events) {
            self.analytics.accepted(events, reply);
        }
        result
    }
    async fn execute(&self, req: Request, expected: Option<PathBuf>) -> Result<Event> {
        if let Request::SearchMessages(query) = req {
            return message_search::search(self, query).await;
        }
        if let Request::Link(action) = req {
            return self.link_request(action).await;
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
            Some(setup::Setup::start(self, *id, prompt.id)?)
        } else {
            None
        };
        let inner = self.inner.clone();
        tokio::task::spawn_blocking(move || {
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
                let (source, messages) = import::read(&path, id)?;
                let t = inner.lock().unwrap().import_thread(id, project, source, messages, None)?;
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
                        ensure!(!t.running && t.queue.is_empty() && t.project.is_some(),"Workspace in use");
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
                        if t.checkpoints.iter().any(|c| c.turn == turn) {
                            return Ok(result(e.db.turn_diff(id, turn, ignore)?));
                        }
                        ensure!(t.active_turn == Some(turn), "Turn unavailable in this checkout");
                        let baseline = e.runs.get(&id).filter(|r| r.id == turn).and_then(|r| r.baseline.get()).cloned();
                        drop(e);
                        let Some(before) = baseline else { return Ok(result(String::new())) };
                        let patch = tokio::runtime::Handle::current().block_on(before.finish());
                        let e = inner.lock().unwrap();
                        let t = e.thread(id)?;
                        ensure!(t.cwd == path, "Workspace changed during operation");
                        if t.checkpoints.iter().any(|c| c.turn == turn) {
                            return Ok(result(e.db.turn_diff(id, turn, ignore)?));
                        }
                        ensure!(t.active_turn == Some(turn), "Turn unavailable in this checkout");
                        let text=patch.map_or_else(String::new,|patch| {
                            if ignore {patch.ignore_space.unwrap_or(patch.full)} else {patch.full}
                        });
                        return Ok(result(checkpoints::review_path_headers(text)));
                    }
                    ensure!(
                        !e.busy.values().any(|p| p == &path),
                        "Checkout operation in progress"
                    );
                    if let (Some(job), Some(prompt), WorkspaceAction::Worktree(WorktreeRequest::Create {branch, cwd, ..})) =
                        (&mut progress, &first_prompt, &mut action)
                    {
                        ensure!(*cwd == path, "The checkout changed. Reopen New worktree.");
                        job.start_naming(&e, t, prompt, branch)?;
                    }
                    if changing {
                        ensure!(
                            !e.state.threads.iter().any(|t| t.cwd == path
                                && (t.running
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
                        if let Some(record) = worktree_cleanup::Record::capture(id, e.thread(id)?.project, &cwd, branch, path) {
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
                            anyhow::bail!("Worktree created. {}. Check the draft before sending again.", detail.trim_end_matches('.'));
                        }
                        ensure!(e.thread(id)?.cwd == *path, "The worktree changed while running setup.");
                    }
                    if let Some(job) = progress.as_mut() {
                        job.complete(setup.is_none().then_some("skipped"));
                    }
                }
                if let Some(prompt)=first_prompt {
                    if let WorkspaceResult::WorktreeWarning(_,warning)=result {anyhow::bail!("Worktree created. {warning}. Check the draft and send again.");}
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
        })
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
            !t.running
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
        if let Some(wake) = thread.wake {
            self.next_wake = Some(self.next_wake.map_or(wake, |previous| previous.min(wake)));
            self.loop_wake.notify_one();
        }
        if thread.running || thread.sessions.is_empty() || thread.section == Section::Archived {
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
                    !thread.running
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
            if *thread == id
                && let Some(row) = history.iter_mut().find(|r| r.id == m.id)
            {
                *row = m.clone();
            }
        }
        Ok(history)
    }
    fn handle(&mut self, req: Request) -> Result<Event> {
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
                let source = self.thread(source)?.clone();
                ensure!(
                    !self.removing_worktrees.contains(&source.cwd),
                    "Worktree cleanup in progress."
                );
                ensure!(!source.running, "Wait for the current turn before forking");
                ensure!(self.thread(id).is_err(), "Thread already exists");
                let mut messages = self.db.history(source.id)?;
                if let Some(key) = through {
                    let i = messages
                        .iter()
                        .position(|m| m.id == key)
                        .context("Message not found")?;
                    messages.truncate(i + 1);
                }
                let t = Thread {
                    id,
                    parent: Some(source.id),
                    project: source.project,
                    cwd: source.cwd,
                    title: format!("Fork of {}", source.title),
                    latest_user_at: messages.iter().rev().find_map(Message::user_timestamp),
                    last_error: Some(
                        messages
                            .last()
                            .is_some_and(|m| matches!(m.role, Role::Error)),
                    ),
                    selection: source.selection,
                    updated: now(),
                    ..Default::default()
                };
                for message in &mut messages {
                    message.id = Id::new_v4();
                    message.thread = id;
                }
                self.db.fork(&t, &messages)?;
                self.state.threads.insert(0, t.clone());
                self.emit(Event::Thread(Box::new(t.clone())));
                return Ok(Event::Thread(Box::new(t)));
            }
            Request::New {
                id,
                project,
                selection,
                planned_worktree,
                checkout_from,
            } => {
                ensure!(
                    project.is_some() || planned_worktree.is_none(),
                    "A worktree requires a project"
                );
                ensure!(self.thread(id).is_err(), "Thread already exists");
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
                    planned_worktree,
                    checkout_selected: checkout_from.map(|_| true),
                    title: "New thread".into(),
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
                    prompt.text.chars().count() <= 120000 && prompt.files.len() <= 100,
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
                    !t.running && t.queue.is_empty(),
                    "Finish the current turn and queue first"
                );
                let history = self.db.history(id)?;
                let m = history
                    .iter()
                    .find(|m| m.id == key && matches!(m.role, Role::User))
                    .context("Prompt no longer exists")?;
                let turns = if rollback {
                    ensure!(
                        !self.busy.values().any(|path| *path == t.cwd)
                            && !self
                                .state
                                .threads
                                .iter()
                                .any(|other| other.cwd == t.cwd && other.running),
                        "Finish other operations in this workspace before restoring files"
                    );
                    Some(t.rollback_turns(&history, key)
                        .context("No complete file snapshot is available for this prompt and all later turns. Rewind messages only instead.")?)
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
                let result = self.db.rewind(&mut t, key, turns.as_deref(), &self.root);
                if rollback {
                    workspace::invalidate_repo_cache(&t.cwd);
                }
                result?;
                let prompt = Prompt {
                    agent_origin: m.agent_origin,
                    id: key,
                    text: m.text.clone(),
                    files: m.files.clone(),
                    selection: t.selection.clone(),
                };
                self.publish(t, None);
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
                ensure!(
                    run.pending
                        .as_ref()
                        .is_some_and(|q| q.id == question && q.is_approval()),
                    "Approval no longer active"
                );
                let answers = run.answers.clone();
                let mut t = self.thread(thread)?.clone();
                self.validate(&t, &prompt)?;
                if t.draft == prompt.text && t.draft_files == prompt.files {
                    t.draft.clear();
                    t.draft_files.clear();
                }
                prompt.id = Id::new_v4();
                t.queued_at.insert(prompt.id, now());
                t.queue.insert(0, prompt);
                self.save(t, None)?;
                if answers.send((question, "Decline".into())).is_ok() {
                    self.runs.get_mut(&thread).unwrap().pending = None;
                    self.emit(Event::Answered(thread, question));
                }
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
                let run = self.end_run(id).context("No active turn")?;
                run.task.abort();
                if let Some(turn) = run.analytics {
                    self.analytics.finished(turn, "interrupted");
                }
                // Stop cancels the automatic title job for this turn only.
                // A manual Regenerate title request has its own lifetime.
                if self
                    .titles
                    .get(&id)
                    .is_some_and(|job| job.opening_turn == Some(run.id))
                {
                    self.titles.remove(&id);
                }
                let mut notice = Message::new(id, Role::Notice, "Turn interrupted");
                // Codex opens and records the session before it starts a
                // turn. Other providers may send the prompt first.
                let thread = self.thread(id)?;
                if thread.sessions.is_empty()
                    && self
                        .state
                        .providers
                        .iter()
                        .any(|p| p.name == thread.selection.provider && p.driver_name() == "Codex")
                {
                    notice.interrupted_prompt = Some(run.id);
                }
                if !thread.checkpoints.iter().any(|c| c.turn == run.id)
                    && let Some(before) = run.baseline.get()
                    && let Some(patch) = before.clone().interrupted()
                {
                    let mut t = thread.clone();
                    match self.db.checkpoint(&mut t, run.id, patch) {
                        Ok(()) => self.publish(t, None),
                        Err(e) => self.emit(Event::Error(format!(
                            "Could not save interrupted turn: {e}"
                        ))),
                    }
                }
                self.finish(run.id, id, Some(notice), false, None)?;
            }
            Request::Answer(thread, id, text) => {
                let run = self.runs.get_mut(&thread).context("No active turn")?;
                ensure!(
                    run.pending.as_ref().is_some_and(|q| q.id == id),
                    "Question no longer active"
                );
                run.answers.send((id, text)).context("Agent exited")?;
                run.pending = None;
                self.emit(Event::Answered(thread, id));
            }
            Request::CancelWorktree(id, prompt) => setup::Setup::cancel(self, id, prompt)?,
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
                    k.starts_with("cleanup-")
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
                name,
                executable,
                arguments,
                driver,
                auth_method,
                variables,
                runtime,
            } => {
                let name = name.trim().to_owned();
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
            Request::HostResources
            | Request::Link(_)
            | Request::Generator(_)
            | Request::ListUnusedWorktrees
            | Request::RemoveUnusedWorktree(_)
            | Request::Steer(..)
            | Request::SteerQueued(..)
            | Request::SearchMessages(_)
            | Request::Workspace(..)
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
                    && !t.running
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
        // Choose a key strictly between the neighbours. An adjacent pair of
        // digits shares its lower digit, then has room at the next position.
        // No other thread needs a write, even for repeated moves into one gap.
        let lower = index
            .checked_sub(1)
            .map(|i| rows[i].0.as_slice())
            .unwrap_or_default();
        let mut upper = rows
            .get(index)
            .map(|row| row.0.as_slice())
            .unwrap_or_default();
        let mut key = Vec::new();
        for i in 0.. {
            let low = lower.get(i).copied().unwrap_or(0) as u16;
            let high = upper.get(i).map_or(256, |n| *n as u16);
            if high > low + 1 {
                key.push(((low + high) / 2) as u8);
                break;
            }
            key.push(low as u8);
            if high > low {
                upper = &[];
            }
        }
        Ok(key)
    }

    fn edit(&mut self, id: Id, edit: Edit) -> Result<()> {
        let mut t = self.thread(id)?.clone();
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
            Edit::Place { .. } => unreachable!(),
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
                    !t.running && t.queue.is_empty(),
                    "Finish the current turn and queue first"
                );
                t.clear_sessions();
                let already_divided = self
                    .db
                    .history(id)?
                    .last()
                    .is_some_and(|m| matches!(m.role, Role::Divider) && m.text == "New session");
                let divider =
                    (!already_divided).then(|| Message::new(id, Role::Divider, "New session"));
                return self.save(t, divider);
            }
            Edit::PlanWorktree(plan) => {
                ensure!(
                    !t.running && !self.busy.contains_key(&id) && t.queue.is_empty(),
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
                    section != Section::Archived || !t.running,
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
                        next.text.chars().count() <= 120000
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
                ensure!(!t.running, "A turn is already running");
                let index = t
                    .queue
                    .iter()
                    .position(|p| p.id == key)
                    .context("No queued message")?;
                let prompt = t.queue.remove(index);
                return self.launch_turn(t, prompt);
            }
            Edit::ContinueInterrupted(notice, selection) => {
                ensure!(!t.running, "A turn is already running");
                let history = self.db.latest_interruption(id, notice)?;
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
                        *selection,
                    )
                } else {
                    // A pre-start interruption has no native session to continue.
                    // start_turn will validate the original attachments and build
                    // the same context handoff as any other new session.
                    let (original, saved) = t
                        .startup_prompt(&history, &selection)
                        .context("The interrupted prompt can no longer be resumed.")?;
                    (original.text.clone(), original.files.clone(), saved.clone())
                };
                let prompt = Prompt {
                    id: Id::new_v4(),
                    text,
                    files,
                    selection,
                    ..Default::default()
                };
                return self.start_turn(t, prompt, None, false, Some(notice), false);
            }
            Edit::ResumeQueue => {
                ensure!(!t.running, "A turn is already running");
                ensure!(!t.queue.is_empty(), "No queued message");
                let prompt = t.queue.remove(0);
                return self.launch_turn(t, prompt);
            }
            Edit::Move(project) => {
                ensure!(
                    t.queue.is_empty() && !t.tasks.iter().any(|a| a.next.is_some()),
                    "Remove queued messages and pause scheduled tasks before moving"
                );
                ensure!(
                    !t.running && !self.busy.contains_key(&id),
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
                    && !t.running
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
                    !t.running && !self.busy.contains_key(&id),
                    "Workspace in use"
                );
                self.db.remove(id, false)?;
                self.titles.remove(&id);
                self.cancel_suggestion(id);
                self.state.threads.retain(|t| t.id != id);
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
            !text.trim().is_empty() && text.chars().count() <= 120000,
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
            .filter(|r| r.id == turn)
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
        let mut t = self.thread(id)?.clone();
        let key = Id::new_v4();
        prompt.id = key;
        if draft && t.draft == prompt.text && t.draft_files == prompt.files {
            t.draft.clear();
            t.draft_files.clear();
        }
        if t.running {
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
    fn validate(&self, t: &Thread, prompt: &Prompt) -> Result<()> {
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
        ensure!(t.cwd.is_dir(), "Workspace folder is missing");
        ensure!(
            !self.busy.values().any(|path| path == &t.cwd),
            "Workspace in use"
        );
        ensure!(
            !prompt.text.trim().is_empty() || !prompt.files.is_empty(),
            "Empty message"
        );
        ensure!(
            prompt.text.chars().count() <= 120000 && prompt.files.len() <= 100,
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
                    && !t.running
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
                agent_origin: false,
                id: Id::new_v4(),
                selection: t.selection.clone(),
                text: "/compact".into(),
                files: vec![],
            };
            let _ = self.launch_automatic(t, prompt);
        }
    }
    fn launch_turn(&mut self, t: Thread, prompt: Prompt) -> Result<()> {
        self.start_turn(t, prompt, None, false, None, false)
    }
    fn launch_automatic(&mut self, t: Thread, prompt: Prompt) -> Result<()> {
        self.start_turn(t, prompt, None, false, None, true)
    }
    fn start_turn(
        &mut self,
        mut t: Thread,
        prompt: Prompt,
        previous_owner: Option<Thread>,
        fresh: bool,
        resumed_from: Option<Id>,
        automatic: bool,
    ) -> Result<()> {
        ensure!(
            t.planned_worktree.is_none(),
            "Create the selected worktree or choose Current checkout before sending."
        );
        self.validate(&t, &prompt)?;
        let id = t.id;
        t.limit_resume = None;
        t.startup_retry = None;
        t.has_completed_run = Some(false);
        t.last_error = Some(false);
        t.prompt_cache_expires = None;
        t.activate();
        let previous_selection = (self.analytics.enabled() && !t.unsent && !prompt.agent_origin)
            .then(|| t.selection.clone());
        let needs_title = t.unsent && t.title == "New thread" && !prompt.text.trim().is_empty();
        t.unsent = false;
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
            effective.text = if t.side_chat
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
        } else if !fresh && !matches!(prompt.selection.provider.as_str(), "Claude" | "Codex") {
            // Older clients saved ACP session IDs even for agents without loadSession.
            fallback = Some(handoff::prepend(&self.db.history(id)?, &effective.text));
        }
        t.selection = prompt.selection.clone();
        t.running = true;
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
        let provider = self
            .state
            .providers
            .iter()
            .find(|p| p.name == t.selection.provider)
            .context("Unknown provider")?
            .clone();
        let mut runtime = provider::Runtime::load(&self.db, &provider)?;
        runtime.gateway = self.gateway.prepare();
        runtime.private |= runtime.gateway.is_some();
        runtime.suggest = self.state.options.suggest_next_prompt(t.project)
            && !t.side_chat
            && matches!(provider.driver_name(), "Codex" | "Claude")
            && !t.tasks.iter().any(|task| task.prompt.id == prompt.id)
            && ProviderCommand::for_driver(provider.driver_name(), &prompt.text, &prompt.files)
                .is_none();
        runtime.ask_resume = self.state.options.idle_compaction(&provider.name) != "Never"
            && prompt.text.trim() != "/compact";
        if ProviderCommand::for_driver(provider.driver_name(), &prompt.text, &prompt.files)
            .is_some()
        {
            // Never prepend a handoff transcript to a native control command.
            effective.text.clone_from(&prompt.text);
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
        if let Some(previous) = previous_selection {
            self.analytics.changed(&previous, &prompt.selection);
        }
        let turn = self.analytics.turn(&self.state, &t, &prompt, automatic);
        let run = provider::start(
            turn,
            (provider, runtime),
            t,
            effective,
            fallback,
            self.updates.clone(),
            self.root.clone(),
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
        match update {
            Update::GoalTurnFinished => {
                if let Some(turn) = &mut run.analytics {
                    self.analytics.segment_finished(turn, "completed");
                }
            }
            Update::GoalContinuation => {
                if let Some(turn) = &mut run.analytics {
                    turn.continuation();
                }
            }
            Update::Tool(tool) => tool.finish(self, Some(id)),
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
            Update::Checkpoint(patch) => {
                let mut t = self.thread(id)?.clone();
                self.db.checkpoint(&mut t, run_id, patch)?;
                self.publish(t, None);
            }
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
            Update::ForgetSession => {
                let mut t = self.thread(id)?.clone();
                t.sessions.remove(&t.selection.provider);
                t.context_window = None;
                t.prompt_cache_expires = None;
                self.save(t, None)?;
            }
            Update::Session(session) => self.record_session(id, session)?,
            Update::CodexSession(session, ready) => {
                self.record_session(id, session)?;
                let _ = ready.send(());
            }
            Update::Html(page) => {
                let mut message = Message::new(id, Role::Assistant, page.title.clone());
                message.html = Some(page.into());
                self.db.message(&message)?;
                self.emit(Event::Message(message));
            }
            Update::Part(key, role, text, append, approval_summary) => {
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
                    if let Some(previous) = self.partial.get(&entry) {
                        m.id = previous.id;
                    }
                    self.db.message(&m)?;
                    self.partial.insert(entry, m.clone());
                    self.emit(Event::Message(m));
                }
            }
            Update::Usage {
                reasoning,
                usage,
                cost_usd,
                context_window,
            } => {
                if let Some(turn) = &mut run.analytics {
                    turn.usage(usage, reasoning);
                }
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
                if let Some(bucket) = t.usage_samples.iter_mut().rev().find(|b| {
                    b.timestamp / 3600 == timestamp / 3600
                        && b.provider == provider
                        && b.model == model
                }) {
                    bucket.timestamp = timestamp;
                    bucket.usage.accumulate(usage);
                    bucket.cost_usd = bucket.cost_usd.zip(cost_usd).map(|(a, b)| a + b);
                } else {
                    t.usage_samples.push(UsageSample {
                        timestamp,
                        provider,
                        model,
                        usage,
                        cost_usd,
                    });
                }
                self.save(t, None)?;
            }
            Update::PromptCacheExpiry(expiry) => {
                let mut t = self.thread(id)?.clone();
                t.prompt_cache_expires = Some(expiry);
                self.save(t, None)?;
            }
            Update::Done(result, sample) => {
                let reset = run
                    .limit_reset
                    .filter(|_| result.is_err() && run.blocked && run.pending.is_none());
                // An unacknowledged promotion must never auto-launch a second copy.
                let unresolved =
                    run.pause_queue || run.steering.as_ref().is_some_and(|s| s.queued.is_some());
                if let Some(turn) = self.end_run(id).and_then(|r| r.analytics) {
                    self.analytics.finished(
                        turn,
                        if result.is_ok() {
                            "completed"
                        } else {
                            "failed"
                        },
                    );
                }
                let success = result.is_ok() && !unresolved;
                self.finish(
                    run_id,
                    id,
                    result
                        .err()
                        .map(|e| Message::new(id, Role::Error, format!("{e:#}"))),
                    success,
                    reset,
                )?;
                // finish() may already have started the next queued prompt.
                if let Some(sample) = sample
                    && self.may_predict(id)
                    && self.thread(id)?.queue.is_empty()
                {
                    self.predicting.insert(id, sample.start());
                }
            }
        }
        Ok(())
    }
    fn record_session(&mut self, id: Id, session: String) -> Result<()> {
        let mut t = self.thread(id)?.clone();
        if t.sessions.get(&t.selection.provider) != Some(&session) {
            t.context_window = None;
            t.sessions.insert(t.selection.provider.clone(), session);
        }
        self.save(t, None)
    }
    fn end_run(&mut self, id: Id) -> Option<provider::Run> {
        let run = self.runs.remove(&id)?;
        if let Some(q) = &run.pending {
            self.emit(Event::Answered(id, q.id));
        }
        Some(run)
    }
    fn finish(
        &mut self,
        run_id: Id,
        id: Id,
        notice: Option<Message>,
        resume: bool,
        reset: Option<i64>,
    ) -> Result<()> {
        for ((tid, _), m) in &self.partial {
            if *tid == id {
                self.db.message(m)?;
            }
        }
        self.partial.retain(|(tid, _), _| *tid != id);
        self.db.discard_baseline(run_id)?;
        let mut t = self.thread(id)?.clone();
        t.running = false;
        t.active_turn = None;
        t.startup_retry = notice
            .as_ref()
            .filter(|m| m.interrupted_prompt.is_some())
            .map(|m| m.id);
        t.has_completed_run = Some(
            notice
                .as_ref()
                .is_none_or(|m| !matches!(m.role, Role::Notice)),
        );
        if notice.is_some() {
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
        let queued = !t.queue.is_empty();
        workspace::invalidate_repo_cache(&t.cwd);
        self.save(t, notice)?;
        self.emit(Event::TurnEnded(run_id, failure));
        if completed_task && let Err(err) = self.deliver_delegation(id) {
            self.emit(Event::Error(format!(
                "Could not notify the parent thread. {err:#}"
            )));
        }
        if queued {
            if resume && self.edit(id, Edit::ResumeQueue).is_ok() {
                return Ok(());
            }
            for prompt in &self.thread(id)?.queue {
                self.emit(Event::TurnEnded(
                    prompt.id,
                    Some("Queue paused. Resume it in the thread.".into()),
                ));
            }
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
