use super::*;
use crate::protocol::{LocalRef, PushTarget};
use std::collections::HashSet;

pub(super) fn primary(names: &str) -> Option<&str> {
    names
        .lines()
        .find(|r| *r == "origin")
        .or_else(|| names.lines().next())
}

// Like T3, treat a differently named upstream as the base of the topic,
// not permission to publish the topic straight to the shared base branch.
pub(super) fn push_target(root: &Path, names: &str, local: &str) -> Result<(PushTarget, String)> {
    let primary = primary(names).context("Add a remote before pushing.")?;
    ensure!(
        !local.starts_with("HEAD ") && !local.is_empty(),
        "Select a branch first."
    );
    let git = |args: &[&str]| run(root, "git", args);
    let read = |key: &str| {
        git(&["config", "--get", key])
            .ok()
            .map(|s| s.trim_end().to_owned())
            .filter(|v| !v.is_empty())
    };
    let branch = |key: &str| read(&format!("branch.{local}.{key}"));
    let override_remote = branch("pushRemote").or_else(|| read("remote.pushDefault"));
    let tracks = branch("remote");
    let merge = branch("merge");
    let upstream = tracks
        .as_deref()
        .filter(|r| *r != ".")
        .zip(merge.as_deref().and_then(|s| s.strip_prefix("refs/heads/")))
        .filter(|(r, b)| local == *b || local == format!("{r}/{b}"));
    let remote = override_remote
        .as_deref()
        .or_else(|| upstream.map(|(r, _)| r))
        .unwrap_or(primary);
    ensure!(
        names.lines().any(|r| r == remote) && !remote.starts_with('-'),
        "Check the configured push remote."
    );
    let dest = upstream.map(|(_, b)| b).unwrap_or_else(|| {
        if tracks.as_deref() == Some(".") {
            local
        } else {
            local.strip_prefix(&format!("{remote}/")).unwrap_or(local)
        }
    });
    let urls = git(&["remote", "get-url", "--push", "--all", remote])?;
    ensure!(!urls.trim().is_empty(), "No push URL.");
    let head = git(&["rev-parse", "--verify", "--quiet", "HEAD"]).unwrap_or_default();
    let revision = format!(
        "{:x}",
        Sha256::digest(format!("{head}\0{urls}\0{tracks:?}\0{merge:?}"))
    );
    Ok((
        PushTarget {
            remote: remote.into(),
            local: local.into(),
            branch: dest.into(),
            revision,
        },
        head.trim().into(),
    ))
}

pub(super) fn push_reviewed(root: &Path, requested: PushTarget) -> Result<String> {
    let git = |args: &[&str]| run(root, "git", args);
    let names = git(&["remote"])?;
    let current = git(&["branch", "--show-current"])?;
    let (target, _) = push_target(root, &names, current.trim_end())?;
    ensure!(
        requested == target,
        "The branch, commit or remote changed. Review the push again."
    );
    let dest = format!("refs/heads/{}", target.branch);
    git(&["check-ref-format", &dest])?;
    let refspec = format!("refs/heads/{}:{dest}", target.local);
    let mut args = vec!["push"];
    // Do not rewrite pull tracking in a fork that uses a separate pushRemote.
    let tracking = git(&[
        "config",
        "--get",
        &format!("branch.{}.remote", target.local),
    ])
    .unwrap_or_default();
    if tracking.is_empty() || tracking.trim_end() == target.remote {
        args.push("--set-upstream");
    }
    args.extend(["--", &target.remote, &refspec]);
    git(&args)
}

fn remote_and_branch<'a>(remotes: &'a str, name: &'a str) -> Option<(&'a str, &'a str)> {
    // A configured remote may itself have slashes in its name.
    remotes
        .lines()
        .filter_map(|remote| Some((remote, name.strip_prefix(remote)?.strip_prefix('/')?)))
        .max_by_key(|(remote, _)| remote.len())
}

pub(super) fn list(cwd: &Path) -> Result<Vec<LocalRef>> {
    let git = |args: &[&str]| run(cwd, "git", args);
    let checkouts = checkout_paths(cwd)?;
    let remotes = git(&["remote"])?;
    let refs = git(&[
        "for-each-ref",
        "--sort=refname",
        "--format=%(refname)%00%(symref)%00%(committerdate:unix)",
        "refs/heads/",
        "refs/remotes/",
    ])?;
    let entries = refs.lines().filter_map(|line| {
        let (name, fields) = line.split_once('\0')?;
        let (target, time) = fields.split_once('\0')?;
        Some((name, target, time.parse::<i64>().unwrap_or_default()))
    });
    let locals: HashSet<_> = entries
        .clone()
        .filter(|(_, target, _)| target.is_empty())
        .filter_map(|(r, _, _)| r.strip_prefix("refs/heads/"))
        .collect();
    let prefix = format!("refs/remotes/{}/", primary(&remotes).unwrap_or("origin"));
    let symbolic = format!("{prefix}HEAD");
    let default = entries
        .clone()
        .find_map(|(r, target, _)| (r == symbolic).then_some(target))
        .and_then(|r| r.strip_prefix(&prefix))
        .or_else(|| ["main", "master"].into_iter().find(|b| locals.contains(b)));
    // Both the draft selector and the worktree selector rely on this order.
    // Keep local and remote names separate and break equal commit times by name.
    let collator = icu_collator::Collator::try_new(collation_preferences(), Default::default())?;
    let mut ordered: Vec<_> = entries.filter(|(_, target, _)| target.is_empty()).collect();
    ordered.sort_by(|(a, _, ta), (b, _, tb)| {
        a.starts_with("refs/remotes/")
            .cmp(&b.starts_with("refs/remotes/"))
            .then_with(|| tb.cmp(ta))
            .then_with(|| collator.compare(a, b))
    });
    Ok(ordered
        .into_iter()
        .filter_map(|(r, _, _)| {
            if let Some(name) = r.strip_prefix("refs/heads/") {
                return Some(LocalRef {
                    name: name.into(),
                    checkout: checkouts.get(name).cloned(),
                    remote: None,
                    is_default: default == Some(name),
                });
            }
            let name = r.strip_prefix("refs/remotes/")?;
            let (remote, short) = remote_and_branch(&remotes, name)?;
            if short == "HEAD"
                || locals.contains(name)
                || remote == "origin" && locals.contains(short)
            {
                return None;
            }
            Some(LocalRef {
                name: name.into(),
                checkout: None,
                remote: Some(remote.into()),
                is_default: r.starts_with(&prefix) && default == Some(short),
            })
        })
        .collect())
}

/// Resolve again at selection time. Never interpret a typed path or URL as a remote.
pub(super) fn remote_ref(cwd: &Path, name: &str) -> Result<(String, String)> {
    let git = |args: &[&str]| run(cwd, "git", args);
    let remotes = git(&["remote"])?;
    let (remote, short) = remote_and_branch(&remotes, name)
        .context("The selected remote is no longer configured.")?;
    ensure!(
        short != "HEAD" && git(&["check-ref-format", "--branch", short])?.trim_end() == short,
        "Invalid remote branch"
    );
    let full = format!("refs/remotes/{name}");
    git(&["show-ref", "--verify", "--hash", &full])
        .context("Remote branch no longer available. Reopen the branch picker.")?;
    Ok((remote.into(), short.into()))
}

pub(super) fn switch_remote(cwd: &Path, name: &str) -> Result<()> {
    let (_, short) = remote_ref(cwd, name)?;
    // Creating the tracking branch must never reset an existing local branch.
    run(
        cwd,
        "git",
        &[
            "switch",
            "--track",
            "-c",
            &short,
            "--",
            &format!("refs/remotes/{name}"),
        ],
    )?;
    Ok(())
}
