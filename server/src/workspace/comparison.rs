//! Changes compares the working directory to the branch point. Uncommitted
//! uses the same working directory but starts at HEAD. Neither view modifies
//! the user's index, fetches refs or runs a checkout.
use super::*;
use std::collections::HashMap;

struct Refs {
    head: String,
    local: Vec<String>,
    remote: Vec<String>,
    tracked: HashMap<String, String>,
    primary: String,
    default: Option<String>,
}

impl Refs {
    fn read(root: &Path) -> Result<Self> {
        let head = run(root, "git", &["branch", "--show-current"])?;
        let remotes = run(root, "git", &["remote"])?;
        let primary = branches::primary(&remotes).unwrap_or("origin").to_owned();
        let refs = run(
            root,
            "git",
            &[
                "for-each-ref",
                "--format=%(refname)%00%(symref)%00%(upstream)",
                "refs/heads/",
                "refs/remotes/",
            ],
        )?;
        let mut local = Vec::new();
        let mut remote = Vec::new();
        let mut tracked = HashMap::new();
        let mut default = None;
        let prefix = format!("refs/remotes/{primary}/");
        let symbolic_head = format!("{prefix}HEAD");
        for line in refs.lines() {
            let mut fields = line.split('\0');
            let (Some(name), Some(link), Some(upstream)) =
                (fields.next(), fields.next(), fields.next())
            else {
                continue;
            };
            if name == symbolic_head {
                default = link.strip_prefix(&prefix).map(str::to_owned);
            } else if let Some(name) = name.strip_prefix("refs/heads/") {
                if let Some(target) = upstream.strip_prefix("refs/remotes/") {
                    tracked.insert(name.to_owned(), target.to_owned());
                }
                local.push(name.to_owned());
            } else if link.is_empty()
                && let Some(name) = name.strip_prefix("refs/remotes/")
            {
                remote.push(name.to_owned());
            }
        }
        if default.is_none() {
            default = ["main", "master"]
                .into_iter()
                .find(|candidate| {
                    local.iter().any(|n| n == candidate)
                        || remote.contains(&format!("{primary}/{candidate}"))
                })
                .map(str::to_owned);
        }
        Ok(Self {
            head: head.trim_end_matches('\n').into(),
            local,
            remote,
            tracked,
            primary,
            default,
        })
    }

    // Keep the full ref for Git. A tag or branch with the same short name
    // must never silently change which tree the user is looking at.
    fn resolve(&self, input: &str) -> Option<String> {
        let local = input.strip_prefix("refs/heads/").unwrap_or(input);
        let remote = input.strip_prefix("refs/remotes/").unwrap_or(input);
        if !input.starts_with("refs/remotes/") && self.local.iter().any(|r| r == local) {
            Some(format!("refs/heads/{local}"))
        } else if self.remote.iter().any(|r| r == remote) {
            Some(format!("refs/remotes/{remote}"))
        } else {
            None
        }
    }

    fn automatic(&self, root: &Path) -> Option<String> {
        if self.head.is_empty() {
            return None;
        }
        let config = |key: &str| {
            run(
                root,
                "git",
                &["config", "--get", &format!("branch.{}.{key}", self.head)],
            )
            .ok()
            .map(|s| s.trim_end_matches('\n').to_owned())
            .filter(|s| !s.is_empty())
        };
        if let Some(full) = config("g3-merge-base-ref").or_else(|| config("t3-merge-base-ref"))
            && (full.starts_with("refs/heads/") || full.starts_with("refs/remotes/"))
            && self.resolve(&full).is_some()
        {
            return Some(full);
        }
        let configured = config("g3-merge-base")
            .or_else(|| config("t3-merge-base"))
            .or_else(|| config("gh-merge-base"));
        let tracked = |name: &str| {
            self.tracked
                .get(name)
                .and_then(|n| self.resolve(&format!("refs/remotes/{n}")))
        };
        if let Some(name) = configured.as_deref() {
            if (name.starts_with("refs/") || self.remote.iter().any(|r| r == name))
                && let Some(full) = self.resolve(name)
            {
                return Some(full);
            }
            if name != self.head
                && let Some(full) = tracked(name)
            {
                return Some(full);
            }
        }
        let prefix = format!("{}/", self.primary);
        for candidate in [
            configured.as_deref(),
            self.default.as_deref(),
            Some("main"),
            Some("master"),
        ]
        .into_iter()
        .flatten()
        {
            let name = candidate
                .strip_prefix(&prefix)
                .or_else(|| candidate.strip_prefix("origin/"))
                .unwrap_or(candidate);
            if name == self.head
                && let Some(full) = tracked(name)
            {
                return Some(full);
            }
            if let Some(full) = self.resolve(&format!("refs/remotes/{prefix}{name}")) {
                return Some(full);
            }
            if name != self.head
                && let Some(full) = self.resolve(&format!("refs/heads/{name}"))
            {
                return Some(full);
            }
        }
        None
    }
}

// An untracked branch still has a meaningful push distance. Use its
// automatic base, independent of the comparison chosen in the diff panel.
pub(super) fn ahead_of_base(root: &Path) -> Option<u64> {
    let base = Refs::read(root).ok()?.automatic(root)?;
    let range = format!("{base}..HEAD");
    run(
        root,
        "git",
        &["rev-list", "--count", "--end-of-options", &range],
    )
    .ok()?
    .trim()
    .parse()
    .ok()
}

pub(super) fn choices(root: &Path) -> Result<R> {
    let mut refs = Refs::read(root)?;
    refs.local.retain(|r| r != &refs.head);
    if let Some(default) = refs.default {
        refs.local.sort_by_key(|r| r != &default);
        let remote = format!("{}/{default}", refs.primary);
        refs.remote.sort_by_key(|r| r != &remote);
    }
    Ok(R::ComparisonRefs {
        head: refs.head,
        local: refs.local,
        remote: refs.remote,
    })
}

// Use a private copy so intent entries include new files in the same patch
// as tracked edits. This also handles staged deletion followed by recreation.
// Include only regular files and symlinks, never traverse untracked subrepos.
fn review_index(root: &Path) -> Result<Option<tempfile::TempDir>> {
    let others = run(
        root,
        "git",
        &[
            "ls-files",
            "--others",
            "--exclude-standard",
            "-z",
            "--",
            ".",
        ],
    )?;
    let mut names = Vec::new();
    for name in others.split_terminator('\0') {
        if name.is_empty() || name.ends_with('/') || relative(Path::new(name)).is_err() {
            continue;
        }
        if let Ok(meta) = root.join(name).symlink_metadata()
            && (meta.is_file() || meta.is_symlink())
        {
            names.extend_from_slice(name.as_bytes());
            names.push(0);
        }
    }
    if names.is_empty() {
        return Ok(None);
    }
    let directory = tempfile::tempdir()?;
    let index = directory.path().join("index");
    let source = run(root, "git", &["rev-parse", "--git-path", "index"])?;
    let source = root.join(source.trim_end_matches('\n'));
    if source.try_exists()? {
        fs::copy(source, &index)?;
    }
    let paths = directory.path().join("paths");
    fs::write(&paths, names)?;
    let arg = format!("--pathspec-from-file={}", paths.display());
    execute_command(
        root,
        "git",
        &["add", "--intent-to-add", &arg, "--pathspec-file-nul"],
        None,
        120,
        Some(&index),
    )?;
    Ok(Some(directory))
}

fn starting_point(
    root: &Path,
    refs: &Refs,
    head: Option<&str>,
    selected: Option<&str>,
    uncommitted: bool,
) -> Result<(Option<String>, String)> {
    let base = if let Some(name) = selected {
        Some(
            refs.resolve(name)
                .context("Comparison branch no longer exists. Choose another branch.")?,
        )
    } else if uncommitted || head.is_none() {
        None
    } else {
        refs.automatic(root)
    };
    let start = if let Some(full) = &base {
        run(
            root,
            "git",
            &["merge-base", "--end-of-options", full, "HEAD"],
        )
        .with_context(|| format!("Could not find a common commit between '{full}' and HEAD."))?
    } else if let Some(head) = head {
        head.to_owned()
    } else {
        // Git recognizes the empty tree in both SHA-1 and SHA-256 repositories.
        run(root, "git", &["hash-object", "-t", "tree", "--stdin"])?
    };
    Ok((base, start.trim().to_owned()))
}

// The submenu is the history unique to the chosen branch. A local or
// remote ref pointing at HEAD therefore has no commits to select.
pub(super) fn commits(root: &Path, selected: Option<&str>) -> Result<R> {
    let Ok(head) = run(root, "git", &["rev-parse", "--verify", "--quiet", "HEAD"]) else {
        return Ok(R::CommitList(Vec::new()));
    };
    let refs = Refs::read(root)?;
    let (_, start) = starting_point(root, &refs, Some(&head), selected, false)?;
    let range = format!("{}..{}", start, head.trim());
    let log = run_command(
        root,
        "git",
        &[
            "log",
            "-z",
            "--max-count=100",
            "--no-notes",
            "--no-show-signature",
            "--format=%H%x00%s%x00%ct",
            &range,
            "--",
            ".",
        ],
        Some(2_000_000),
    )?
    .context("Branch commit metadata exceeds the response limit.")?;
    let mut fields = log.split_terminator('\0');
    let mut commits = Vec::new();
    let now = crate::protocol::now();
    while let Some(hash) = fields.next() {
        let title = fields.next().context("Missing commit title")?;
        let at = fields
            .next()
            .context("Missing commit date")?
            .parse::<i64>()?;
        let minutes = now.saturating_sub(at) / 60;
        let age = match minutes {
            ..=0 => "just now".to_owned(),
            1..60 => format!("{minutes}m ago"),
            60..1440 => format!("{}h ago", minutes / 60),
            _ => format!("{}d ago", minutes / 1440),
        };
        commits.push((hash.to_owned(), title.chars().take(512).collect(), age));
    }
    Ok(R::CommitList(commits))
}

fn short_ref(name: String) -> String {
    name.strip_prefix("refs/remotes/")
        .or_else(|| name.strip_prefix("refs/heads/"))
        .unwrap_or(&name)
        .to_owned()
}

// One diff against the working tree accounts for edits that undo part of
// a commit. Adding the committed and uncommitted totals would double count.
pub(super) fn summary(
    root: &Path,
    selected: Option<&str>,
    ignore_space: bool,
    untracked: bool,
) -> Result<crate::protocol::BranchSummary> {
    let head = run(root, "git", &["rev-parse", "--verify", "--quiet", "HEAD"])?;
    let refs = Refs::read(root)?;
    let (base, start) = starting_point(root, &refs, Some(&head), selected, false)?;
    // Choosing a different diff base must not change whether the current
    // branch has commits beyond the remote's default branch.
    let ahead_of_default = refs.default.as_ref().and_then(|name| {
        let remote = refs.resolve(&format!("refs/remotes/{}/{name}", refs.primary))?;
        if base.as_ref() == Some(&remote) {
            Some(start != head.trim())
        } else {
            let common = run(
                root,
                "git",
                &["merge-base", "--end-of-options", &remote, "HEAD"],
            )
            .ok()?;
            Some(common.trim() != head.trim())
        }
    });
    let index = if untracked { review_index(root)? } else { None };
    let path = index.as_ref().map(|d| d.path().join("index"));
    let mut args = vec![
        "diff",
        "--no-color",
        "--no-ext-diff",
        "--no-textconv",
        "--relative",
        "--numstat",
        "-z",
    ];
    if ignore_space {
        args.push("-w");
    }
    args.extend([&start, "--", "."]);
    let stats = execute_command(root, "git", &args, Some(2_000_000), 10, path.as_deref())?
        .context("Comparison exceeds the summary limit")?;
    let mut entries = stats.split_terminator('\0');
    let (mut added, mut removed) = (0, 0);
    while let Some(entry) = entries.next() {
        let mut fields = entry.splitn(3, '\t');
        let (Some(a), Some(d), Some(name)) = (fields.next(), fields.next(), fields.next()) else {
            continue;
        };
        if name.is_empty() {
            // With -z a rename has two separate, NUL-delimited paths.
            entries.next();
            entries.next();
        }
        added += a.parse::<u64>().unwrap_or_default();
        removed += d.parse::<u64>().unwrap_or_default();
    }
    Ok(crate::protocol::BranchSummary {
        branch: refs.head,
        base: base.map(short_ref),
        added,
        removed,
        ahead_of_default,
    })
}

pub(super) fn review(
    root: &Path,
    selected: Option<&str>,
    uncommitted: bool,
    ignore_space: bool,
) -> Result<R> {
    let refs = Refs::read(root)?;
    let head = run(root, "git", &["rev-parse", "--verify", "--quiet", "HEAD"]).ok();
    let (base, start) = starting_point(root, &refs, head.as_deref(), selected, uncommitted)?;
    let index = review_index(root)?;
    let path = index.as_ref().map(|d| d.path().join("index"));
    let mut args = vec![
        "diff",
        "--no-color",
        "--no-ext-diff",
        "--src-prefix=a/",
        "--dst-prefix=b/",
        "--relative",
    ];
    if ignore_space {
        args.push("-w");
    }
    args.extend([start.trim(), "--", "."]);
    let text = indexed_patch(root, &args, path.as_deref())?;
    let base = base.map(short_ref);
    Ok(R::BranchDiff {
        head: refs.head,
        base,
        text,
    })
}
