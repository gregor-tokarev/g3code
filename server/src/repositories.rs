use super::*;
use sha2::{Digest, Sha256};
use std::path::Path;

impl ProjectRepository {
    /// Only expose a repository the hosted prompt reader recognizes. The source
    /// remote may contain credentials and is never part of a prompt link.
    pub fn prompt_link_target(&self) -> Option<String> {
        let path = self.label.to_ascii_lowercase();
        let segments = path.split('/').collect::<Vec<_>>();
        if segments.len() < 2
            || segments.iter().any(|s| {
                s.trim_matches('.').is_empty()
                    || !s
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
            })
        {
            return None;
        }
        for host in ["github.com", "gitlab.com", "bitbucket.org"] {
            let key = format!("{host}/{path}");
            if self.key == format!("{:x}", Sha256::digest(&key)) {
                return match host {
                    "github.com" if segments.len() == 2 => Some(path),
                    "gitlab.com" => Some(format!("https://{key}")),
                    "bitbucket.org" if segments.len() == 2 => Some(format!("https://{key}")),
                    _ => None,
                };
            }
        }
        None
    }
}

// Discover identity off the engine lock. No remote request or credentials are
// needed for grouping, and the original remote URL must stay on this machine.
pub(super) fn start(
    inner: &Arc<Mutex<Engine>>,
    mut probes: mpsc::UnboundedReceiver<(Id, PathBuf)>,
) {
    let weak = Arc::downgrade(inner);
    tokio::spawn(async move {
        while let Some((id, path)) = probes.recv().await {
            let weak = weak.clone();
            let _ = tokio::task::spawn_blocking(move || {
                if let Some(inner) = weak.upgrade() {
                    refresh(&inner, id, &path);
                }
            })
            .await;
        }
    });
}

pub(super) fn refresh(inner: &Arc<Mutex<Engine>>, id: Id, path: &Path) {
    let prior = {
        let engine = inner.lock().unwrap();
        let Some(p) = engine.state.projects.iter().find(|p| p.id == id) else {
            return;
        };
        p.folders.clone()
    };
    let repository = identity(path);
    let mut folders = prior
        .iter()
        .filter(|f| !f.discovered)
        .map(|f| describe_folder(&f.path, false))
        .collect::<Vec<_>>();
    // Never follow symlinks, descend into .git, or scan a whole volume.
    if path.parent().is_some() && path.canonicalize().ok().as_deref() == Some(path) {
        let ignores = ignored_folders(path);
        let mut walk = ignore::WalkBuilder::new(path)
            .max_depth(Some(6))
            .follow_links(false)
            .filter_entry(move |entry| {
                let dir = entry.path();
                entry.file_type().is_some_and(|kind| kind.is_dir())
                    && !matches!(
                        entry.file_name().to_str(),
                        Some(".git" | "node_modules" | "target" | "dist" | "build")
                    )
                    && !ignores.iter().any(|skip| dir.starts_with(skip))
            })
            .build();
        for entry in walk.by_ref().filter_map(Result::ok).take(4096).skip(1) {
            if folders.len() >= 128 {
                break;
            }
            let folder = entry.path();
            if folder.join(".git").is_dir() && !folders.iter().any(|f| f.path == folder) {
                folders.push(describe_folder(folder, true));
            }
        }
    }
    let mut engine = inner.lock().unwrap();
    if let Some(p) = engine
        .state
        .projects
        .iter_mut()
        .find(|p| p.id == id && p.path == path)
    {
        // A concurrent Add or Remove must win over the older directory scan.
        let replace = p.folders == prior && p.folders != folders;
        if !replace && p.repository == repository {
            return;
        }
        if replace {
            p.folders = folders;
        }
        p.repository = repository;
        engine.emit(Event::Snapshot(engine.state.clone()));
    }
}

pub(super) fn identity(path: &Path) -> Option<ProjectRepository> {
    let git = |args: &[&str]| {
        workspace::run_with_timeout(path, "git", args, Some(16384), 3)
            .ok()
            .flatten()
    };
    let remotes = git(&["remote"])?;
    let remote = remotes
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .min_by_key(|&s| match s {
            "origin" => 0,
            "upstream" => 1,
            _ => 2,
        })?;
    let address = git(&["remote", "get-url", "--", remote])?;
    let raw = address.lines().next()?.trim();
    let (host, repo) = if raw.contains("://") {
        let url = reqwest::Url::parse(raw).ok()?;
        let host = url.host_str()?;
        let host = url
            .port()
            .map_or_else(|| host.to_owned(), |port| format!("{host}:{port}"));
        (host, url.path().to_owned())
    } else {
        let (user_host, path) = raw.split_once(':')?;
        let host = user_host.rsplit('@').next()?;
        if host.contains('/') || host.is_empty() {
            return None;
        }
        (
            host.to_ascii_lowercase(),
            path.split(['?', '#']).next()?.to_owned(),
        )
    };
    let label = repo.trim_matches('/').trim_end_matches(".git");
    if label.is_empty() || label.chars().any(char::is_control) {
        return None;
    }
    let canonical = format!("{host}/{label}");
    let canonical = if matches!(host.as_str(), "github.com" | "gitlab.com" | "bitbucket.org") {
        canonical.to_lowercase()
    } else {
        canonical
    };
    let relative = git(&["rev-parse", "--show-prefix"])?;
    Some(ProjectRepository {
        key: format!("{:x}", Sha256::digest(canonical)),
        label: label.to_owned(),
        relative_path: relative.trim_end_matches(['\n', '\r', '/']).to_owned(),
    })
}

fn ignored_folders(root: &Path) -> Vec<PathBuf> {
    let file = root.join(crate::workspace::project_config(root));
    if !std::fs::symlink_metadata(&file).is_ok_and(|m| m.is_file() && m.len() <= 1024 * 1024) {
        return Vec::new();
    }
    let Some(cfg) = std::fs::read(file)
        .ok()
        .and_then(|s| serde_json::from_slice::<serde_json::Value>(&s).ok())
    else {
        return Vec::new();
    };
    cfg["ignoreRepositories"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|value| root.join(value.as_str()?).canonicalize().ok())
        .collect()
}

fn describe_folder(path: &Path, discovered: bool) -> ProjectFolder {
    let valid = path.is_dir() && path.canonicalize().ok().as_deref() == Some(path);
    ProjectFolder {
        path: path.to_owned(),
        git: valid && path.join(".git").exists(),
        missing: !valid,
        discovered,
    }
}

pub(super) fn track(inner: &Arc<Mutex<Engine>>, id: Id, value: &str, add: bool) -> Result<Event> {
    let value = value.trim();
    ensure!(!value.chars().any(char::is_control), "Invalid folder path");
    let path = workspace::project_path(value)?;
    let folder = if add {
        let path = path
            .canonicalize()
            .ok()
            .filter(|candidate| candidate.is_dir())
            .with_context(|| format!("'{}' is not a folder on this machine.", path.display()))?;
        describe_folder(&path, false)
    } else {
        ProjectFolder {
            path,
            git: false,
            missing: false,
            discovered: false,
        }
    };
    let mut engine = inner.lock().unwrap();
    let index = engine
        .state
        .projects
        .iter()
        .position(|p| p.id == id)
        .context("Project is no longer available")?;
    let mut project = engine.state.projects[index].clone();
    if add {
        ensure!(
            folder.path != project.path,
            "The project's own folder is always part of it; track other folders."
        );
        ensure!(
            !project.path.starts_with(&folder.path),
            "Tracked folder '{}' contains the project's own folder.",
            folder.path.display()
        );
        ensure!(
            !folder.path.starts_with(&engine.root)
                || folder.path.starts_with(engine.root.join("projects")),
            "Choose a folder outside the application data directory."
        );
        // Repeating the same action, including a retry after disconnect, is
        // harmless. It must never add a second row or replace a display name.
        if project.folders.iter().any(|f| f.path == folder.path) {
            return Ok(Event::Ok);
        }
        ensure!(
            project.folders.len() < 128,
            "A project can track up to 128 folders."
        );
        project.folders.push(folder);
    } else {
        let i = project
            .folders
            .iter()
            .position(|f| f.path == folder.path && !f.discovered)
            .context("The folder is no longer tracked.")?;
        project.folders.remove(i);
    }
    engine.db.project(&project)?;
    engine.state.projects[index] = project;
    engine.emit(Event::Snapshot(engine.state.clone()));
    Ok(Event::Ok)
}

pub(super) fn review(
    inner: &Arc<Mutex<Engine>>,
    id: Id,
    path: &Path,
    action: WorkspaceAction,
) -> Result<Event> {
    use WorkspaceAction as A;
    ensure!(
        matches!(
            action,
            A::Diff(None)
                | A::DiffIgnoringSpace(None)
                | A::Uncommitted(_)
                | A::Compare(..)
                | A::ShowCommit(_)
                | A::CommitList
                | A::CommitsSince(_)
                | A::ComparisonRefs
        ),
        "Unsupported repository review"
    );
    let validate = |engine: &Engine| -> Result<()> {
        let thread = engine.thread(id)?;
        let project = engine
            .state
            .projects
            .iter()
            .find(|p| Some(p.id) == thread.project && p.path == thread.cwd)
            .context("Project checkout changed")?;
        ensure!(
            project
                .folders
                .iter()
                .any(|f| f.path == path && f.git && !f.missing),
            "Repository is no longer tracked"
        );
        Ok(())
    };
    let home = {
        let engine = inner.lock().unwrap();
        validate(&engine)?;
        engine.root.clone()
    };
    ensure!(
        path.canonicalize()? == path && path.join(".git").exists(),
        "Repository moved or missing"
    );
    let result = workspace::execute(path, &home, action)?;
    validate(&inner.lock().unwrap())?;
    Ok(Event::Workspace(id, result))
}

/// Repair a workspace without moving files or reusing a provider session
/// tied to the old directory. A project and its root conversations must land
/// in the same transaction, including drafts and archived conversations.
pub(super) fn recover(
    inner: &Arc<Mutex<Engine>>,
    id: Id,
    previous: &Path,
    project: Option<Id>,
    value: &str,
) -> Result<Event> {
    let path = workspace::project_path(value)?
        .canonicalize()
        .context("Choose an existing folder")?;
    ensure!(path.is_dir(), "Choose a folder.");
    let defaults = project.map(|_| workspace::project_defaults(&path));
    let mut e = inner.lock().unwrap();
    let current = e.thread(id)?;
    ensure!(
        current.cwd == previous && workspace::missing_folder(previous)?,
        "The workspace changed. Check the current folder again."
    );
    ensure!(
        current.section != Section::Archived && current.delegation.is_none() && !current.side_chat,
        "Choose an active main conversation to change the folder."
    );
    let root = e
        .state
        .projects
        .iter()
        .find(|p| Some(p.id) == current.project && p.path == previous);
    ensure!(
        project == root.map(|p| p.id),
        "The project changed. Check the current folder again."
    );
    ensure!(
        !path.starts_with(&e.root),
        "Choose a folder outside the G3 Code data directory."
    );
    ensure!(
        !e.removing_worktrees.iter().any(|p| path.starts_with(p))
            && !e.busy.values().any(|p| p == previous || p == &path)
            && project.is_none_or(|id| !e.busy.contains_key(&id)),
        "Workspace in use."
    );
    let mut updated = root.cloned();
    if let Some(p) = &mut updated {
        ensure!(
            !e.state
                .projects
                .iter()
                .any(|other| other.id != p.id && other.path == path),
            "This folder belongs to another project. Use Move to project instead."
        );
        p.path = path.clone();
        p.updated = now();
        p.repository = None;
        p.file_defaults = defaults.unwrap_or_default();
        p.folders.retain(|f| !f.discovered && f.path != path);
    }
    let mut threads = Vec::new();
    for old in
        e.state.threads.iter().filter(|t| {
            t.id == id || (project.is_some() && t.project == project && t.cwd == previous)
        })
    {
        ensure!(
            !old.running
                && !old.conversation_locked()
                && !e.busy.contains_key(&old.id)
                && old.queue.is_empty()
                && !old.tasks.iter().any(|task| task.next.is_some()),
            "Finish active work, clear queued messages and pause scheduled tasks in “{}” first.",
            old.title
        );
        e.ensure_delegations_done(old.id)?;
        let mut t = old.clone();
        t.cwd = path.clone();
        t.checkpoints.clear();
        t.latest_turn = None;
        t.planned_worktree = None;
        t.checkout_selected = Some(false);
        t.clear_sessions();
        threads.push(t);
    }
    e.db.save_workspace(&threads, updated.as_ref())?;
    if let Some(p) = updated {
        let _ = e.repository_probes.send((p.id, path));
        if let Some(slot) = e.state.projects.iter_mut().find(|other| other.id == p.id) {
            *slot = p;
        }
    }
    for t in threads {
        e.terminals.close_thread(t.id);
        e.publish(t, None);
    }
    if project.is_some() {
        e.emit(Event::Snapshot(e.state.clone()));
    }
    Ok(Event::Ok)
}

/// View a registered checkout from an unsent, device-local draft. Accept
/// only project reads, never an arbitrary root or a mutating Git operation.
pub(super) fn view_project(
    inner: &Arc<Mutex<Engine>>,
    draft: Id,
    project: Id,
    action: WorkspaceAction,
) -> Result<Event> {
    use WorkspaceResult as R;
    ensure!(
        action.can_view_project(),
        "This connection cannot change the workspace."
    );
    let validate = |engine: &Engine| -> Result<PathBuf> {
        let p = engine
            .state
            .projects
            .iter()
            .find(|p| p.id == project)
            .context("Project is no longer available.")?;
        ensure!(
            !engine.busy.values().any(|root| *root == p.path),
            "Checkout operation in progress."
        );
        Ok(p.path.clone())
    };
    let (root, home) = {
        let e = inner.lock().unwrap();
        (validate(&e)?, e.root.clone())
    };
    ensure!(root.canonicalize()? == root, "Project moved or missing.");
    let result = match workspace::execute(&root, &home, action)? {
        R::Paths { files, directories } => {
            let ignored = workspace::git_ignored(&root, &files, &directories);
            R::ExplorerPaths {
                files,
                directories,
                ignored,
            }
        }
        other => other,
    };
    ensure!(
        validate(&inner.lock().unwrap())? == root,
        "Project changed during operation."
    );
    Ok(Event::Workspace(draft, result))
}

/// A project mention can open a second explorer in the same conversation.
/// Resolve its directory on the server and keep all file operations under the
/// existing checkout checks. Never use a caller-supplied path as a new root.
pub(super) fn project_file(
    inner: &Arc<Mutex<Engine>>,
    id: Id,
    project: Id,
    mut action: WorkspaceAction,
    expected: Option<&Path>,
) -> Result<Event> {
    use WorkspaceAction as A;
    use WorkspaceResult as R;
    let validate = |e: &Engine| -> Result<PathBuf> {
        let thread = e.thread(id)?;
        ensure!(
            expected.is_none_or(|cwd| cwd == thread.cwd),
            "Workspace changed during operation"
        );
        let p = e
            .state
            .projects
            .iter()
            .find(|p| p.id == project)
            .context("Project is no longer available")?;
        Ok(p.path.clone())
    };
    let (root, home) = {
        let e = inner.lock().unwrap();
        let root = validate(&e)?;
        ensure!(
            !e.busy.values().any(|p| p == &root),
            "Checkout operation in progress"
        );
        (root, e.root.clone())
    };
    ensure!(root.canonicalize()? == root, "Project moved or missing");
    match &mut action {
        A::Files(_) => {}
        A::Read(path) => {
            *path = path
                .strip_prefix(&root)
                .context("File belongs to a different project")?
                .to_owned();
        }
        _ => anyhow::bail!("Unsupported project file action"),
    }
    let mut result = workspace::execute(&root, &home, action)?;
    ensure!(
        validate(&inner.lock().unwrap())? == root,
        "Project changed during operation"
    );
    match &mut result {
        R::Paths { files, directories } => {
            for path in files.iter_mut().chain(directories) {
                *path = root.join(&*path);
            }
        }
        R::File(path, ..) => {
            *path = root.join(&*path);
        }
        _ => unreachable!(),
    }
    Ok(Event::Workspace(id, result))
}
