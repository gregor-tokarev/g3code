//! Refresh opt-in project roots without blocking the command queue. Network
//! operations run before reserving a checkout. The final update is local.
use crate::{Engine, Event, Id, Options, Project, power, workspace};
use anyhow::{Context, Result, ensure};
use std::{
    collections::HashMap,
    path::Path,
    sync::{Mutex, Weak},
    time::{Duration, Instant},
};

const KEY: &str = "auto-pull";

pub(super) fn configure(e: &mut Engine, project: Option<Id>, value: Option<bool>) -> Result<()> {
    ensure!(
        project.is_none_or(|id| e.state.projects.iter().any(|p| p.id == id)),
        "Unknown project"
    );
    let key = project.map_or_else(|| KEY.into(), |id| format!("{KEY}.{id}"));
    let mut options = e.state.options.clone();
    if let Some(enabled) = value.filter(|on| *on || project.is_some()) {
        options.preferences.insert(key, enabled.to_string());
    } else {
        options.preferences.remove(&key);
    }
    e.db.options(&options)?;
    e.state.options = options;
    e.emit(Event::Snapshot(e.state.clone()));
    Ok(())
}

fn allowed(opts: &Options, state: power::Power) -> bool {
    let profile = opts.project_setting(None, "background-activity");
    let paused = |key, default| {
        opts.project_setting(None, key)
            .map_or(default, |v| v == "true")
    };
    !(state.locked && paused("power.lock", true)
        || state.battery && paused("power.battery", profile == Some("Battery saver"))
        || state.low && paused("power.host-low", profile != Some("Performance")))
}

fn enabled(e: &Engine, id: Id) -> bool {
    e.scheduling && e.state.options.project_setting(Some(id), KEY) == Some("true")
}

fn idle(e: &Engine, project: &Project) -> bool {
    let root = &project.path;
    enabled(e, project.id)
        && e.state
            .projects
            .iter()
            .any(|p| p.id == project.id && &p.path == root)
        && !e.root.starts_with(root)
        && !e.busy.contains_key(&project.id)
        && !e.busy.values().any(|path| path.starts_with(root))
        && !e.state.threads.iter().any(|t| {
            t.cwd.starts_with(root)
                && (t.running
                    || !t.queue.is_empty()
                    || e.setting_up.contains_key(&t.id)
                    || !e.terminals.list(t.id).is_empty())
        })
}

pub(super) fn watch(weak: Weak<Mutex<Engine>>) {
    tokio::spawn(async move {
        let mut last = HashMap::<Id, Instant>::new();
        let mut startup = true;
        loop {
            tokio::time::sleep(Duration::from_secs(2)).await;
            let Some(inner) = weak.upgrade() else { return };
            let (initial, projects) = {
                let e = inner.lock().unwrap();
                if !e.scheduling {
                    continue;
                }
                let interval = e.state.options.auto_pull_seconds();
                let initial = std::mem::take(&mut startup);
                last.retain(|&id, _| {
                    enabled(&e, id) && e.state.projects.iter().any(|p| p.id == id)
                });
                if !initial && interval == 0 {
                    continue;
                }
                let due = e
                    .state
                    .projects
                    .iter()
                    .filter(|p| {
                        enabled(&e, p.id)
                            && last
                                .get(&p.id)
                                .is_none_or(|at| at.elapsed().as_secs() >= interval)
                    })
                    .cloned()
                    .collect::<Vec<_>>();
                (initial, due)
            };
            drop(inner);
            if projects.is_empty() {
                continue;
            }
            let state = power::read_power().await;
            // A single bounded worker limits simultaneous remote connections. Never
            // queue a second sweep while a slow remote is still being checked.
            for project in projects {
                last.insert(project.id, Instant::now());
                let engine = weak.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    let _ = refresh(&engine, &project, state, initial);
                })
                .await;
            }
        }
    });
}

fn git(root: &Path, args: &[&str]) -> Result<String> {
    // Never recurse into arbitrary submodule remotes, run repository hooks,
    // or prompt on a background timer.
    let mut command = vec![
        "--no-optional-locks",
        "-c",
        "core.hooksPath=/dev/null",
        "-c",
        "submodule.recurse=false",
        "-c",
        "protocol.ext.allow=never",
    ];
    command.extend(args);
    workspace::run_with_timeout(root, "git", &command, Some(64 * 1024), 30)?
        .context("Git output too large")
}

#[derive(PartialEq, Eq)]
struct Checkout {
    source: String,
    remote: String,
    tracking: String,
    commit: String,
}

fn checkout(root: &Path) -> Result<Checkout> {
    ensure!(
        root.canonicalize()? == root && root.join(".git").exists(),
        "Project moved"
    );
    let top = git(root, &["rev-parse", "--show-toplevel"])?;
    ensure!(
        Path::new(top.trim_end_matches('\n')).canonicalize()? == root,
        "Not a checkout root"
    );
    let branch = git(root, &["symbolic-ref", "--quiet", "HEAD"])?;
    let branch = branch.trim();
    let name = branch
        .strip_prefix("refs/heads/")
        .context("Not on a branch")?;
    let info = git(
        root,
        &[
            "for-each-ref",
            "--format=%(objectname)%09%(upstream)%09%(upstream:remotename)%09%(upstream:remoteref)",
            branch,
        ],
    )?;
    let mut fields = info.trim_end().split('\t');
    let commit = fields.next().context("No HEAD")?;
    let tracking = fields.next().context("No upstream")?;
    let remote = fields.next().context("No remote")?;
    ensure!(
        !remote.is_empty()
            && remote != "."
            && !remote.starts_with('-')
            && tracking == format!("refs/remotes/{remote}/{name}")
            && fields.next() == Some(branch),
        "Unexpected upstream"
    );
    Ok(Checkout {
        source: branch.into(),
        remote: remote.into(),
        tracking: tracking.into(),
        commit: commit.into(),
    })
}

fn fetch(root: &Path, current: &Checkout) -> Result<Option<String>> {
    // A cached origin/HEAD may be stale (or absent). Check the remote's
    // actual symbolic HEAD, then fetch only this exact tracking branch.
    let info = git(
        root,
        &[
            "ls-remote",
            "--symref",
            "--exit-code",
            "--",
            &current.remote,
            "HEAD",
        ],
    )?;
    let mut lines = info.lines();
    ensure!(
        lines.next() == Some(format!("ref: {}\tHEAD", current.source).as_str()),
        "Not the default branch"
    );
    let target = lines
        .next()
        .and_then(|s| s.strip_suffix("\tHEAD"))
        .context("No remote HEAD")?;
    ensure!(
        matches!(target.len(), 40 | 64) && target.bytes().all(|b| b.is_ascii_hexdigit()),
        "Invalid remote commit"
    );
    if target == current.commit {
        return Ok(None);
    }
    let spec = format!("{}:{}", current.source, current.tracking);
    git(
        root,
        &[
            "fetch",
            "--quiet",
            "--no-tags",
            "--no-prune",
            "--no-write-fetch-head",
            "--no-auto-maintenance",
            "--no-recurse-submodules",
            "--refmap=",
            "--",
            &current.remote,
            &spec,
        ],
    )?;
    ensure!(
        git(root, &["rev-parse", "--verify", &current.tracking])?.trim() == target,
        "Remote changed during fetch"
    );
    git(
        root,
        &["merge-base", "--is-ancestor", &current.commit, target],
    )?;
    Ok(Some(target.into()))
}

fn fast_forward(root: &Path, current: &Checkout, target: &str) -> Result<()> {
    let admin = git(root, &["rev-parse", "--absolute-git-dir"])?;
    let admin = Path::new(admin.trim_end_matches('\n'));
    for marker in [
        "index.lock",
        "MERGE_HEAD",
        "CHERRY_PICK_HEAD",
        "REVERT_HEAD",
        "BISECT_LOG",
        "rebase-apply",
        "rebase-merge",
        "sequencer",
    ] {
        ensure!(!admin.join(marker).try_exists()?, "Operation in progress");
    }
    ensure!(
        git(
            root,
            &[
                "status",
                "--porcelain=v1",
                "--untracked-files=normal",
                "--ignore-submodules=none"
            ]
        )?
        .is_empty(),
        "Working tree changes"
    );
    ensure!(&checkout(root)? == current, "Checkout changed during fetch");
    git(
        root,
        &[
            "merge",
            "--ff-only",
            "--no-squash",
            "--no-edit",
            "--no-autostash",
            "--no-overwrite-ignore",
            "--no-stat",
            "--",
            target,
        ],
    )?;
    Ok(())
}

fn refresh(
    engine: &Weak<Mutex<Engine>>,
    project: &Project,
    power: power::Power,
    initial: bool,
) -> Result<()> {
    let eligible = |e: &Engine| {
        idle(e, project)
            && allowed(&e.state.options, power)
            && (initial || e.state.options.auto_pull_seconds() > 0)
    };
    if !engine
        .upgrade()
        .is_some_and(|inner| eligible(&inner.lock().unwrap()))
    {
        return Ok(());
    }
    let root = &project.path;
    let current = checkout(root)?;
    let Some(target) = fetch(root, &current)? else {
        return Ok(());
    };
    let Some(inner) = engine.upgrade() else {
        return Ok(());
    };
    {
        let mut e = inner.lock().unwrap();
        if !eligible(&e) {
            return Ok(());
        }
        e.busy.insert(project.id, root.clone());
    }
    let result = fast_forward(root, &current, &target);
    let defaults = result.is_ok().then(|| workspace::project_defaults(root));
    let mut e = inner.lock().unwrap();
    e.busy.remove(&project.id);
    if let Some(defaults) = defaults {
        e.apply_file_defaults(root, defaults);
        e.emit(Event::AutoPulled(project.id));
    }
    result
}
