//! Commit precisely the displayed file selection. Git's --only keeps staged
//! changes outside that set intact, including when hooks reject a commit.
use super::*;

/// A writer may spend a minute generating a message. Avoid committing a
/// different checkout or edited selection after the user started that job.
/// Only inspect metadata, never open untracked files or follow symlinks.
pub(crate) fn selection_revision(root: &Path, paths: &[PathBuf]) -> Result<String> {
    let mut hash = Sha256::new();
    hash.update(
        run(root, "git", &["rev-parse", "--verify", "--quiet", "HEAD"]).unwrap_or_default(),
    );
    for path in paths {
        hash.update(relative(path)?.as_bytes());
        hash.update([0]);
        match fs::symlink_metadata(root.join(path)) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => hash.update([0]),
            Err(e) => return Err(e.into()),
            Ok(stat) => {
                hash.update([1]);
                hash.update(stat.len().to_ne_bytes());
                hash.update(format!("{:?}", stat.modified()?));
                #[cfg(unix)]
                {
                    use std::os::unix::fs::MetadataExt;
                    hash.update(stat.ino().to_ne_bytes());
                    hash.update(stat.ctime().to_ne_bytes());
                    hash.update(stat.ctime_nsec().to_ne_bytes());
                }
            }
        }
    }
    Ok(format!("{:x}", hash.finalize()))
}

pub(super) fn changes(
    root: &Path,
    branch: String,
    files: Vec<PathBuf>,
    message: String,
    feature: bool,
    generated_revision: Option<String>,
) -> Result<R> {
    let git = |args: &[&str]| run(root, "git", args);
    ensure!(
        !message.trim().is_empty() && message.len() <= 65536,
        "Enter a commit message."
    );
    ensure!(!files.is_empty(), "Select files to commit.");
    ensure!(
        git(&["rev-parse", "--show-prefix"])?.trim().is_empty(),
        "Open the repository root before committing changes."
    );
    let current = status(root)?;
    ensure!(
        branch == current.branch,
        "The branch changed. Review the commit again."
    );
    let changes = current
        .changes
        .iter()
        .map(|c| (&c.path, c.status.as_str()))
        .collect::<std::collections::HashMap<_, _>>();
    let mut selected = Vec::new();
    let mut untracked = Vec::new();
    for file in &files {
        let name = relative(file)?;
        ensure!(
            !name.is_empty() && !root.join(file).is_dir(),
            "Choose individual files in this checkout."
        );
        let state = changes
            .get(file)
            .context("A selected file changed. Review the commit again.")?;
        if *state == "??" {
            untracked.push(name);
        }
        selected.push(name);
    }
    if let Some(expected) = generated_revision {
        ensure!(
            selection_revision(root, &files)? == expected,
            "Files changed while the commit message was generated. Review the changes before committing."
        );
    }
    let mut new_branch = None;
    if feature {
        let slug = message
            .lines()
            .next()
            .unwrap_or_default()
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|s| !s.is_empty())
            .take(7)
            .collect::<Vec<_>>()
            .join("-")
            .to_ascii_lowercase();
        let slug = slug[..slug.len().min(54)].trim_end_matches('-');
        let slug = if slug.is_empty() { "change" } else { slug };
        let mut existing = git(&["for-each-ref", "--format=%(refname:short)", "refs/heads/"])
            .unwrap_or_default()
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_ascii_lowercase)
            .collect::<std::collections::HashSet<_>>();
        if !current.branch.is_empty() {
            existing.insert(current.branch.to_ascii_lowercase());
        }
        // If a branch named `feat` already exists, Git cannot create refs under `feat/*`.
        let base = if existing.contains("feat") {
            format!("feat-{slug}")
        } else {
            format!("feat/{slug}")
        };
        let collides = |candidate: &str| {
            let lower = candidate.to_ascii_lowercase();
            existing.contains(&lower)
                || existing.iter().any(|branch| {
                    branch
                        .strip_prefix(&lower)
                        .is_some_and(|rest| rest.starts_with('/'))
                        || lower
                            .strip_prefix(branch.as_str())
                            .is_some_and(|rest| rest.starts_with('/'))
                })
        };
        let mut name = base.clone();
        if collides(&name) {
            let mut found = None;
            for suffix in 2..=10_000usize {
                let candidate = format!("{base}-{suffix}");
                if !collides(&candidate) {
                    found = Some(candidate);
                    break;
                }
            }
            name = found.context("Could not pick a unique branch name for this commit.")?;
        }
        git(&["switch", "-c", &name])?;
        new_branch = Some(name);
    }
    let previous = git(&["rev-parse", "--verify", "--quiet", "HEAD"]).ok();
    let outcome = (|| {
        if !untracked.is_empty() {
            let mut args = vec!["add", "--intent-to-add", "--"];
            args.extend(&untracked);
            git(&args)?;
        }
        let mut args = vec!["commit", "--only", "-m", message.trim(), "--"];
        args.extend(&selected);
        git(&args)
    })();
    if outcome.is_err() && !untracked.is_empty() {
        // Remove only untouched intent entries. Never clear content staged
        // by a hook or another user while the commit was running.
        // Cancellation must not also cancel the narrowly scoped cleanup.
        STOP.sync_scope(CancellationToken::new(), || {
            if let Ok(after) = status(root) {
                let mut undo = vec!["reset", "-q", "--"];
                undo.extend(
                    after
                        .changes
                        .iter()
                        .filter(|c| c.status == " A")
                        .filter_map(|c| c.path.to_str())
                        .filter(|p| untracked.contains(p)),
                );
                if undo.len() > 3 {
                    let _ = git(&undo);
                }
            }
        });
    }
    if outcome.is_err()
        && STOP
            .try_with(CancellationToken::is_cancelled)
            .unwrap_or(false)
    {
        // A post-commit hook runs after the ref has moved. Avoid suggesting
        // the same commit should simply be retried.
        let current = STOP.sync_scope(CancellationToken::new(), || {
            git(&["rev-parse", "--verify", "--quiet", "HEAD"]).ok()
        });
        if current != previous
            && let Some(head) = current
        {
            bail!(
                "HEAD changed to {} before cancellation finished. Check the new commit before retrying.",
                head.trim()
            );
        }
    }
    match (outcome, new_branch) {
        (Err(error), Some(name)) => {
            Err(error.context(format!("Switched to {name} but the commit failed.")))
        }
        (Err(error), None) => Err(error),
        (Ok(result), _) => Ok(R::Output("Commit".into(), result)),
    }
}
