mod branches;
mod commit;
mod comparison;
pub(crate) use commit::selection_revision;
mod publish;
pub(super) mod pull_requests;
mod search;
pub(crate) mod skills;
use crate::protocol::{
    Change, GitStatus, Id, LinkedPull, WorkspaceAction as A, WorkspaceResult as R,
};
use anyhow::{Context, Result, bail, ensure};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    path::{Component, Path, PathBuf},
    process::Stdio,
    time::Duration,
};

pub(crate) fn run(root: &Path, exe: &str, args: &[&str]) -> Result<String> {
    run_command(root, exe, args, None)?.context("Unexpected output limit")
}

pub(super) fn run_command(
    root: &Path,
    exe: &str,
    args: &[&str],
    limit: Option<usize>,
) -> Result<Option<String>> {
    run_with_timeout(root, exe, args, limit, 120)
}

pub(super) fn run_with_timeout(
    root: &Path,
    exe: &str,
    args: &[&str],
    limit: Option<usize>,
    seconds: u64,
) -> Result<Option<String>> {
    execute_command(root, exe, args, limit, seconds, None)
}

fn execute_command(
    root: &Path,
    exe: &str,
    args: &[&str],
    limit: Option<usize>,
    seconds: u64,
    index: Option<&Path>,
) -> Result<Option<String>> {
    use tokio::io::AsyncReadExt;

    let mut command = tokio::process::Command::new(exe);
    if let Some(index) = index {
        command
            .env("GIT_INDEX_FILE", index)
            .env("GIT_OPTIONAL_LOCKS", "0")
            .args([
                "-c",
                "core.hooksPath=/dev/null",
                "-c",
                "core.splitIndex=false",
                "-c",
                "core.fsmonitor=false",
            ]);
    }
    #[cfg(unix)]
    command.process_group(0);
    let mut child = command
        .env_remove("G3_TOKEN")
        .env_remove("G3_READ_TOKEN")
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_LITERAL_PATHSPECS", "1")
        .env("GH_PROMPT_DISABLED", "1")
        .env("GH_NO_UPDATE_NOTIFIER", "1")
        .env("GH_NO_EXTENSION_UPDATE_NOTIFIER", "1")
        .current_dir(root)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .with_context(|| format!("Cannot start {exe}"))?;
    #[cfg(unix)]
    let group = child.id();
    // Workspace actions already run on the blocking pool. Bound the whole
    // command, including helpers that inherit its output pipes.
    let finished = async {
        let Some(limit) = limit else {
            return child.wait_with_output().await.map(Some);
        };
        // The expanded patch is optional. Close its pipe as soon as the
        // budget is exceeded and drain stderr concurrently to avoid deadlock.
        let stdout = child.stdout.take().expect("piped command stdout");
        let mut bytes = Vec::new();
        let read = async { stdout.take(limit as u64 + 1).read_to_end(&mut bytes).await };
        let (len, mut output) = tokio::try_join!(read, child.wait_with_output())?;
        if len > limit {
            return Ok(None);
        }
        output.stdout = bytes;
        Ok(Some(output))
    };
    let output = tokio::runtime::Handle::current()
        .block_on(async { tokio::time::timeout(Duration::from_secs(seconds), finished).await })
        .map_err(|_| {
            #[cfg(unix)]
            if let Some(id) = group {
                use nix::{
                    sys::signal::{Signal, killpg},
                    unistd::Pid,
                };
                let _ = killpg(Pid::from_raw(id as i32), Signal::SIGKILL);
            }
            anyhow::anyhow!(
                "{exe} timed out after {seconds} seconds. Check the repository before retrying."
            )
        })??;
    let Some(output) = output else {
        return Ok(None);
    };
    if !output.status.success() {
        bail!(
            "{exe}: {}{}",
            String::from_utf8_lossy(&output.stderr).trim(),
            String::from_utf8_lossy(&output.stdout).trim()
        );
    }
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    if text.is_empty() {
        text = String::from_utf8_lossy(&output.stderr).into_owned();
    }
    Ok(Some(text))
}

// Explicitly viewed pull requests need no checkout. Rebuild the URL from the
// parsed components before using the host's authenticated GitHub CLI.
pub fn pull_detail(root: &Path, input: &str) -> Result<serde_json::Value> {
    let (repo, number) = LinkedPull::reference(input, None).map_err(anyhow::Error::msg)?;
    let url = format!("https://github.com/{repo}/pull/{number}");
    let fields = "title,number,state,body,author,url,headRefName,baseRefName,updatedAt,additions,deletions,isDraft,reviewDecision,comments,reviews,commits,files,statusCheckRollup,changedFiles,mergeable,mergeStateStatus,headRefOid,isCrossRepository,labels,reviewRequests,createdAt,closedAt,mergedAt,id";
    let raw = run_command(
        root,
        "gh",
        &["pr", "view", &url, "--json", fields],
        Some(4 * 1024 * 1024),
    )?
    .context("Pull request data exceeds 4 MiB. Open it on GitHub to view all activity.")?;
    let data: serde_json::Value = serde_json::from_str(&raw)?;
    ensure!(
        data["url"]
            .as_str()
            .is_some_and(|u| u.eq_ignore_ascii_case(&url))
            && data["number"] == number,
        "Unexpected pull request URL"
    );
    Ok(data)
}

pub fn pull_diff(root: &Path, input: &str) -> Result<String> {
    let (repo, number) = LinkedPull::reference(input, None).map_err(anyhow::Error::msg)?;
    let url = format!("https://github.com/{repo}/pull/{number}");
    if let Some(sha) = input.strip_prefix(&format!("{url}/commits/")) {
        ensure!(
            sha.len() == 40 && sha.bytes().all(|b| b.is_ascii_hexdigit()),
            "Invalid commit ID"
        );
        return run_command(
            root,
            "gh",
            &[
                "api",
                "--hostname",
                "github.com",
                "-H",
                "Accept: application/vnd.github.diff",
                &format!("repos/{repo}/commits/{sha}"),
            ],
            Some(4 * 1024 * 1024),
        )?
        .context("Commit diff exceeds 4 MiB. Open it on GitHub.");
    }
    run_command(
        root,
        "gh",
        &["pr", "diff", &url, "--color", "never"],
        Some(4 * 1024 * 1024),
    )?
    .context("Pull request diff exceeds 4 MiB. Open it on GitHub to view all changes.")
}

// The native viewer folds unchanged source into expandable rows. Have Git
// provide the real original and modified coordinates, including for staged
// changes and comparisons where the working copy is a different revision.
fn patch(root: &Path, args: &[&str]) -> Result<String> {
    indexed_patch(root, args, None)
}

fn indexed_patch(root: &Path, args: &[&str], index: Option<&Path>) -> Result<String> {
    let mut wide = args.to_vec();
    wide.insert(1, "--unified=512");
    if let Some(text) = execute_command(root, "git", &wide, Some(1_000_000), 120, index)?
        && text.lines().take(16_001).count() <= 16_000
    {
        return Ok(text);
    }
    // Keep large reviews navigable instead of truncating later files.
    execute_command(root, "git", args, None, 120, index)?.context("Unexpected output limit")
}
fn relative(path: &Path) -> Result<&str> {
    ensure!(
        path.components().all(|p| matches!(p, Component::Normal(_))),
        "Choose a workspace file"
    );
    path.to_str().context("Filename is not UTF-8")
}
fn read_text(root: &Path, path: &Path) -> Result<(PathBuf, String)> {
    let file = root.join(relative(path)?).canonicalize()?;
    ensure!(
        file.starts_with(root) && file.is_file(),
        "Choose a file inside this project"
    );
    let mut text = String::new();
    fs::File::open(&file)?
        .take(2_000_001)
        .read_to_string(&mut text)
        .context("Cannot display a binary file")?;
    ensure!(
        text.len() <= 2_000_000 && !text.contains('\0'),
        "File is binary or larger than 2 MB"
    );
    Ok((file, text))
}
fn read(root: &Path, path: &Path) -> Result<(PathBuf, String, String)> {
    let (file, text) = read_text(root, path)?;
    let hash = revision(&file, &text);
    Ok((file, text, hash))
}

/// Local breadcrumb navigation can reach a parent of a project. Never run a
/// whole-workspace walk there. Only visit visible expanded directories, using
/// direct directory entries so a symlink cannot open an unrelated subtree.
pub(super) fn desktop_files(request: &crate::Request) -> Result<R> {
    use crate::Request;
    let (root, expanded) = match request {
        Request::DesktopTree(_, root, expanded) => (root, expanded),
        Request::DesktopRead(_, root, file) => {
            ensure!(
                root.is_absolute() && root.canonicalize()? == *root,
                "Folder moved"
            );
            let path = file.strip_prefix(root)?;
            ensure!(file.canonicalize()? == *file, "File moved");
            let (_, text, revision) = read(root, path)?;
            return Ok(R::File(file.clone(), text, revision));
        }
        _ => bail!("Unsupported desktop operation"),
    };
    ensure!(
        root.is_absolute() && root.canonicalize()? == *root,
        "Folder moved"
    );
    let open = expanded.iter().collect::<std::collections::HashSet<_>>();
    let mut queue = std::collections::VecDeque::from([root.clone()]);
    let (mut files, mut directories) = (Vec::new(), Vec::new());
    while let Some(parent) = queue.pop_front() {
        if parent != *root && parent.canonicalize().as_ref().ok() != Some(&parent) {
            continue;
        }
        let entries = match fs::read_dir(&parent) {
            Ok(entries) => entries,
            Err(error) if parent == *root => return Err(error.into()),
            Err(_) => continue,
        };
        let (start_dirs, start_files) = (directories.len(), files.len());
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if entry.file_name() == ".git" || entry.file_name().to_str().is_none() {
                continue;
            }
            let path = entry.path();
            if kind.is_dir() {
                if open.contains(&path) {
                    queue.push_back(path.clone());
                }
                directories.push(path);
            } else if kind.is_file() {
                files.push(path);
            }
            if directories.len() + files.len() == 10_000 {
                return Ok(R::Paths { files, directories });
            }
        }
        // A directory with a single child directory renders as one
        // expandable row. Load through that chain in the same request.
        if parent != *root
            && files.len() == start_files
            && directories.len() == start_dirs + 1
            && !open.contains(&directories[start_dirs])
        {
            queue.push_back(directories[start_dirs].clone());
        }
    }
    Ok(R::Paths { files, directories })
}

fn revision(path: &Path, text: &str) -> String {
    let mut hash = Sha256::new();
    hash.update(path.as_os_str().as_encoded_bytes());
    hash.update([0]);
    hash.update(text.as_bytes());
    format!("{:x}", hash.finalize())
}
fn save(root: &Path, home: &Path, path: &Path, text: &str, expected: &str) -> Result<String> {
    ensure!(text.len() <= 2_000_000, "File exceeds 2 MB");
    let (target, _, hash) = read(root, path)?;
    ensure!(
        !target.starts_with(crate::workflows::directory(home))
            && target != home.join("workflow-runs.json"),
        "Use Workflows → Definitions to edit server workflows."
    );
    ensure!(
        hash == expected,
        "File changed on disk. Reopen it before saving."
    );
    let temp = target.with_file_name(format!(".g3-{}", Id::new_v4()));
    let mut stream = fs::File::create_new(&temp)?;
    let result = (|| -> Result<String> {
        stream.set_permissions(target.metadata()?.permissions())?;
        stream.write_all(text.as_bytes())?;
        stream.sync_all()?;
        // Serialize the short check-and-replace section for all server clients,
        // including clients that opened the same target through different aliases.
        static REPLACE: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _guard = REPLACE.lock().unwrap();
        ensure!(read(root, path)?.2 == expected, "File changed on disk");
        fs::rename(&temp, &target)?;
        Ok(revision(&target, text))
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

pub(super) fn has_checkout(path: &Path) -> Result<bool> {
    // A plain folder can have an empty .git directory above it. A real checkout
    // has a HEAD file, or a gitfile pointing at its repository metadata.
    let metadata = path.ancestors().any(|dir| {
        let dot_git = dir.join(".git");
        dot_git.is_file() || dot_git.join("HEAD").is_file()
    });
    if !metadata {
        return Ok(false);
    }
    Ok(run(path, "git", &["rev-parse", "--is-inside-work-tree"])?.trim() == "true")
}

fn status(root: &Path) -> Result<GitStatus> {
    let raw = run(
        root,
        "git",
        &[
            "status",
            "--porcelain=v1",
            "--branch",
            "--no-renames",
            "-z",
            "-uall",
        ],
    )?;
    let prefix = run(root, "git", &["rev-parse", "--show-prefix"])?;
    let mut entries = raw.split('\0');
    let header = entries.next().unwrap_or_default().trim_start_matches("## ");
    let (line, tracking) = header.split_once(" [").unwrap_or((header, ""));
    let distance = |prefix: &str| {
        tracking
            .trim_end_matches(']')
            .split(", ")
            .find_map(|entry| entry.strip_prefix(prefix)?.parse().ok())
            .unwrap_or(0)
    };
    let (branch, upstream) = line.split_once("...").unwrap_or((line, ""));
    let remotes = run(root, "git", &["remote"])?;
    let primary = branches::primary(&remotes);
    let has_origin = primary == Some("origin");
    let has_remote = primary.is_some();
    let origin = primary.and_then(|r| run(root, "git", &["remote", "get-url", r]).ok());
    let branch = branch.trim_start_matches("No commits yet on ");
    let (push_target, head) = branches::push_target(root, &remotes, branch)
        .map(|(target, head)| (Some(target), head))
        .unwrap_or_default();
    // Git keeps a configured tracking name after the remote ref disappears.
    // A missing ref cannot supply a push distance or a pull target.
    let upstream = if tracking == "gone]" { "" } else { upstream };
    let mut result = GitStatus {
        head,
        has_remote,
        has_origin,
        push_target,
        github: origin.as_deref().and_then(github_remote),
        ahead: distance("ahead "),
        behind: distance("behind "),
        branch: branch.to_owned(),
        upstream: upstream.to_owned(),
        ..Default::default()
    };
    if has_remote && upstream.is_empty() && !branch.starts_with("HEAD ") {
        result.ahead = comparison::ahead_of_base(root).unwrap_or_default();
    }
    for entry in entries.filter(|e| e.len() > 3) {
        let Some(path) = entry[3..].strip_prefix(prefix.trim_end_matches('\n')) else {
            continue;
        };
        result.changes.push(Change {
            added: 0,
            removed: 0,
            path: path.into(),
            status: entry[..2].to_owned(),
        });
    }
    // A small, bounded scan includes new files without following symlinks or
    // reading arbitrary amounts of data when a directory is first opened.
    let mut remaining = 8_000_000u64;
    for change in result
        .changes
        .iter_mut()
        .filter(|c| c.status == "??")
        .take(256)
    {
        if let Ok(meta) = root.join(&change.path).symlink_metadata()
            && meta.is_file()
            && meta.len() <= remaining.min(2_000_000)
        {
            remaining = remaining.saturating_sub(meta.len());
            if let Ok((_, text, _)) = read(root, &change.path) {
                change.added = text.lines().count() as u64;
                result.added += change.added;
            }
        }
    }
    let stats = run(
        root,
        "git",
        &["diff", "--no-renames", "--numstat", "-z", "HEAD", "--", "."],
    )
    .or_else(|_| {
        run(
            root,
            "git",
            &[
                "diff",
                "--cached",
                "--no-renames",
                "--numstat",
                "-z",
                "--",
                ".",
            ],
        )
    })
    .unwrap_or_default();
    let mut entries = result
        .changes
        .iter_mut()
        .filter_map(|c| Some((c.path.to_str()?.to_owned(), c)))
        .collect::<std::collections::HashMap<_, _>>();
    for line in stats.split('\0') {
        let mut fields = line.splitn(3, '\t');
        let added = fields
            .next()
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0);
        let removed = fields
            .next()
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0);
        if let Some(path) = fields
            .next()
            .and_then(|p| p.strip_prefix(prefix.trim_end_matches('\n')))
            && let Some(change) = entries.get_mut(path)
        {
            change.added = added;
            change.removed = removed;
        }
        result.added += added;
        result.removed += removed;
    }
    let default = primary.and_then(|remote| {
        run(
            root,
            "git",
            &[
                "symbolic-ref",
                "--quiet",
                "--short",
                &format!("refs/remotes/{remote}/HEAD"),
            ],
        )
        .ok()
        .and_then(|name| {
            name.trim()
                .strip_prefix(&format!("{remote}/"))
                .map(str::to_owned)
        })
    });
    result.default_branch = default.as_deref().map_or_else(
        || matches!(result.branch.as_str(), "main" | "master"),
        |name| name == result.branch,
    );
    Ok(result)
}

// Resolve the path from the repository at selection time. The client only supplies a branch.
fn checkout_paths(cwd: &Path) -> Result<std::collections::HashMap<String, PathBuf>> {
    let entries = run(cwd, "git", &["worktree", "list", "--porcelain", "-z"])?;
    Ok(entries
        .split("\0\0")
        .filter_map(|record| {
            let mut fields = record.split('\0');
            let path = fields.next()?.strip_prefix("worktree ")?;
            let branch = fields.find_map(|v| v.strip_prefix("branch refs/heads/"))?;
            Some((branch.to_owned(), PathBuf::from(path)))
        })
        .collect())
}

fn worktree_base(
    cwd: &Path,
    expected: &str,
    from_remote: bool,
    start_ref: Option<&str>,
    start_remote: Option<&str>,
    fetched: &mut bool,
) -> Result<String> {
    let git = |args: &[&str]| run(cwd, "git", args);
    let current = git(&["branch", "--show-current"])?;
    let current = current.trim();
    ensure!(
        current == expected,
        "The current branch changed. Reopen New worktree to check the starting point."
    );
    let current = start_ref.unwrap_or(current);
    let explicit_remote = if let Some(expected_remote) = start_remote {
        let name = start_ref.context("Select a remote branch.")?;
        let (remote, short) = branches::remote_ref(cwd, name)?;
        ensure!(
            remote == expected_remote,
            "The branch's remote changed. Please select it again."
        );
        Some((remote, format!("refs/heads/{short}")))
    } else {
        None
    };
    let revision = if explicit_remote.is_some() {
        format!("refs/remotes/{current}^{{commit}}")
    } else if let Some(name) = start_ref {
        ensure!(
            git(&["check-ref-format", "--branch", name])?.trim_end() == name,
            "Invalid starting branch"
        );
        format!("refs/heads/{name}^{{commit}}")
    } else {
        "HEAD^{commit}".to_owned()
    };
    let local = git(&["rev-parse", "--verify", &revision])
        .context("Make an initial commit before creating a worktree")?;
    if !from_remote || current.is_empty() {
        return Ok(local.trim().to_owned());
    }

    let tracked = git(&[
        "for-each-ref",
        "--format=%(upstream:remotename)%00%(upstream:remoteref)",
        &format!("refs/heads/{current}"),
    ])?;
    let default_ref = format!("refs/heads/{current}");
    let (remote, reference) = explicit_remote
        .as_ref()
        .map(|(remote, reference)| (remote.as_str(), reference.as_str()))
        .or_else(|| {
            tracked
                .trim_end()
                .split_once('\0')
                .filter(|(remote, reference)| {
                    !remote.is_empty() && *remote != "." && reference.starts_with("refs/heads/")
                })
        })
        .unwrap_or(("origin", &default_ref));
    if !git(&["remote"])?.lines().any(|name| name == remote) {
        return Ok(local.trim().to_owned());
    }

    *fetched = true;
    // An absent branch may fall back to the local commit. Network or
    // authentication failures must surface instead of silently using stale data.
    let listing = git(&["ls-remote", "--refs", "--heads", "--", remote, reference])?;
    let Some(commit) = listing.lines().find_map(|line| {
        let (hash, name) = line.split_once('\t')?;
        (name == reference).then_some(hash)
    }) else {
        return Ok(local.trim().to_owned());
    };
    ensure!(
        matches!(commit.len(), 40 | 64) && commit.bytes().all(|b| b.is_ascii_hexdigit()),
        "Invalid remote commit for {remote}/{current}"
    );
    // Fetch only the advertised commit, without updating tracking branches,
    // tags, FETCH_HEAD or any checkout. Pin creation to this exact object.
    if git(&["cat-file", "-e", &format!("{commit}^{{commit}}")]).is_err() {
        git(&[
            "fetch",
            "--no-tags",
            "--no-recurse-submodules",
            "--no-write-fetch-head",
            "--refmap=",
            "--",
            remote,
            commit,
        ])?;
    }
    Ok(commit.to_owned())
}

fn worktree_directory(home: &Path, directory: &str) -> Result<PathBuf> {
    let selected = directory.trim();
    ensure!(
        crate::protocol::WorktreeRequest::valid_directory(selected),
        "Choose an absolute worktree folder or a path under ~/ in Settings → Worktrees"
    );
    if selected.is_empty() {
        return Ok(home.join("worktrees"));
    }
    let mut path = PathBuf::from(selected);
    if let Ok(relative) = path.strip_prefix("~") {
        path = dirs::home_dir()
            .context("Cannot locate the server home folder")?
            .join(relative);
    }
    Ok(path)
}

pub(super) fn scheduled_workspace(
    repo: &Path,
    home: &Path,
    workspace: crate::protocol::TaskWorkspace,
    directory: String,
) -> Result<PathBuf> {
    use crate::protocol::{Submodules, TaskWorkspace, WorktreeRequest};
    match workspace {
        TaskWorkspace::Root => Ok(repo.to_owned()),
        TaskWorkspace::Worktree { base, from_remote } => {
            if !has_checkout(repo)? {
                return Ok(repo.to_owned());
            }
            let branch = run(repo, "git", &["branch", "--show-current"])?;
            let start_remote = branches::list(repo)?
                .into_iter()
                .find(|r| r.name == base)
                .and_then(|r| r.remote);
            let request = WorktreeRequest::Create {
                start_remote,
                cwd: repo.to_owned(),
                branch: format!("t3/task-{}", Id::new_v4().simple()),
                directory,
                from_remote,
                base_branch: branch.trim_end().into(),
                start_ref: Some(base),
                submodules: Submodules::Skip,
            };
            let R::Worktree(path) = create_worktree(repo, home, request, None)? else {
                anyhow::bail!("Unable to create the scheduled worktree.")
            };
            Ok(path)
        }
        TaskWorkspace::Checkout(path) => {
            let path = path
                .canonicalize()
                .context("The selected checkout is missing.")?;
            let branch = checkout_paths(repo)?
                .into_iter()
                .find(|(_, p)| p.canonicalize().is_ok_and(|p| p == path))
                .map(|(b, _)| b)
                .context("Choose a checkout belonging to the selected project.")?;
            ensure!(
                matches!(execute(repo, home, A::UseCheckout(branch))?, R::SelectedCheckout(p) if p == path),
                "The selected checkout changed."
            );
            Ok(path)
        }
    }
}

pub(super) fn project_defaults(root: &Path) -> crate::protocol::ProjectFileDefaults {
    use crate::protocol::{ProjectFileDefaults, Submodules};
    const LIMIT: u64 = 1_048_576;
    let read = || -> Option<serde_json::Value> {
        let mut options = fs::File::options();
        options.read(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_NONBLOCK);
        }
        let file = options.open(root.join("t3.json")).ok()?;
        let meta = file.metadata().ok()?;
        if !meta.is_file() || meta.len() > LIMIT {
            return None;
        }
        let mut body = Vec::new();
        if file.take(LIMIT + 1).read_to_end(&mut body).ok()? as u64 > LIMIT {
            return None;
        }
        serde_json::from_slice(&body).ok()
    };
    // Only expose declarative settings. A checkout cannot opt into running hooks.
    let Some(json) = read() else {
        return ProjectFileDefaults::default();
    };
    ProjectFileDefaults {
        worktree: match json["defaultThreadEnvMode"].as_str() {
            Some("local") => Some(false),
            Some("worktree") => Some(true),
            _ => None,
        },
        submodules: match json["worktreeSubmodules"].as_str() {
            Some("none") => Some(Submodules::Skip),
            Some("top-level") => Some(Submodules::TopLevel),
            Some("recursive") => Some(Submodules::Recursive),
            _ => None,
        },
    }
}

pub(super) fn create_worktree(
    root: &Path,
    home: &Path,
    request: crate::protocol::WorktreeRequest,
    mut progress: Option<&mut crate::setup::Setup>,
) -> Result<R> {
    if let Some(job) = &progress {
        job.check()?;
    }
    let mut fetched = false;
    use crate::protocol::WorktreeRequest;
    let git = |args: &[&str]| run(root, "git", args);
    if let WorktreeRequest::Create { cwd, .. } = &request {
        ensure!(cwd == root, "The checkout changed. Reopen New worktree.");
    }
    let branch = match &request {
        WorktreeRequest::Manual(branch) | WorktreeRequest::Create { branch, .. } => branch,
    };
    ensure!(
        git(&["check-ref-format", "--branch", branch])?.trim_end() == branch,
        "Enter a literal branch name"
    );
    let reference = format!("refs/heads/{branch}");
    ensure!(
        git(&["for-each-ref", "--format=%(refname)", &reference])?.is_empty(),
        "Branch {branch} already exists or contains nested branches. Choose a different name."
    );
    // A loose folder inside another repository is not its own project.
    // Avoid accidentally adding a worktree to the enclosing repository.
    if !git(&["rev-parse", "--show-prefix"])?.trim().is_empty() {
        git(&["rev-parse", "--verify", "--quiet", "HEAD:./"])
            .context("This folder is not tracked by the enclosing Git repository. Open the repository root first.")?;
    }
    let (directory, folder, base) = match &request {
        WorktreeRequest::Manual(_) => (
            home.join("worktrees"),
            PathBuf::from(Id::new_v4().to_string()),
            "HEAD".to_owned(),
        ),
        WorktreeRequest::Create {
            directory,
            from_remote,
            base_branch,
            start_ref,
            start_remote,
            ..
        } => (
            worktree_directory(home, directory)?,
            WorktreeRequest::folder(root, branch),
            worktree_base(
                root,
                base_branch,
                *from_remote,
                start_ref.as_deref(),
                start_remote.as_deref(),
                &mut fetched,
            )?,
        ),
    };
    if let Some(job) = &mut progress {
        if let WorktreeRequest::Create {
            start_ref,
            base_branch,
            ..
        } = &request
        {
            job.details
                .base
                .clone_from(start_ref.as_ref().unwrap_or(base_branch));
        }
        job.details.branch.clone_from(branch);
        job.complete((!fetched).then_some("skipped"));
        job.check()?;
    }
    fs::create_dir_all(&directory)?;
    let directory = directory.canonicalize()?;
    ensure!(
        directory.parent().is_some() && !directory.components().any(|c| c.as_os_str() == ".git"),
        "Choose a worktree folder below the filesystem root and outside Git metadata"
    );
    let path = directory.join(folder);
    let parent = path.parent().context("Invalid worktree location")?;
    fs::create_dir_all(parent)?;
    ensure!(
        parent.canonicalize()? == parent,
        "The project's worktree folder points to a different location"
    );
    let dest = path.to_str().context("Invalid worktree path")?;
    // Reserve a new directory exclusively. Even an empty pre-existing folder
    // must not be adopted by Git or removed on a failed checkout.
    fs::create_dir(&path).with_context(|| {
        format!("Cannot create {dest}. Choose a different branch or worktree location.")
    })?;
    if let Err(error) = git(&[
        "worktree",
        "add",
        "--no-track",
        "-b",
        branch,
        "--",
        dest,
        &base,
    ]) {
        let _ = fs::remove_dir(&path);
        return Err(error);
    }
    if let Some(job) = &mut progress {
        job.details.path = Some(path.clone());
        job.complete(None);
        if job.check().is_err() {
            return Ok(R::Worktree(path));
        }
    }
    let mut modules = "none";
    if let WorktreeRequest::Create { submodules, .. } = request
        && submodules != crate::protocol::Submodules::Skip
        && path.join(".gitmodules").is_file()
    {
        let submodules = if submodules == crate::protocol::Submodules::Inherit {
            project_defaults(root)
                .submodules
                .unwrap_or(crate::protocol::Submodules::Recursive)
        } else {
            submodules
        };
        if submodules == crate::protocol::Submodules::Skip {
            if let Some(job) = &mut progress {
                job.complete(Some("skipped"));
            }
            return Ok(R::Worktree(path));
        }
        modules = "";
        let mut args = vec!["submodule", "update", "--init"];
        if submodules == crate::protocol::Submodules::Recursive {
            args.push("--recursive");
        }
        if let Err(err) = run(&path, "git", &args) {
            // The checkout already exists and must stay associated with this thread.
            return Ok(R::WorktreeWarning(path, err.to_string()));
        }
    }
    if let Some(job) = progress {
        if !path.join(".gitmodules").is_file() {
            modules = "none";
        } else if !modules.is_empty() {
            modules = "skipped";
        }
        job.complete((!modules.is_empty()).then_some(modules));
    }
    Ok(R::Worktree(path))
}

pub fn execute(root: &Path, home: &Path, action: A) -> Result<R> {
    let cwd = root.canonicalize()?;
    let scratch = cwd.starts_with(home.join("scratch"));
    // A data directory may itself live under a checkout. Do not treat that
    // enclosing repository as the repository of an unrelated scratch thread.
    let plain_scratch = scratch && !cwd.join(".git").exists();
    if plain_scratch {
        match action {
            A::Status => return Ok(R::Status(Default::default())),
            A::Files(_)
            | A::RecentFiles
            | A::LinkPull(_)
            | A::MentionPaths
            | A::Read(_)
            | A::Save(..)
            | A::Find(_)
            | A::SearchContents(..)
            | A::Skills
            | A::SkillCatalog
            | A::Scripts
            | A::Init => {}
            A::Diff(_) | A::DiffIgnoringSpace(_) | A::Uncommitted(_) => {
                return Ok(R::Diff(String::new()));
            }
            _ => anyhow::bail!("Initialize Git in the scratch folder first."),
        }
    }
    let git = |args: &[&str]| run(&cwd, "git", args);
    let output = |name: &str, value: String| R::Output(name.to_owned(), value);
    match action {
        A::SearchContents(query, options) => {
            search::contents(&cwd, &query, options).map(R::Contents)
        }
        A::Find(query) => {
            ensure!(!query.trim().is_empty(), "Enter a search term");
            let mut matches = Vec::new();
            let needle = query.to_lowercase();
            'files: for entry in search::walk(&cwd).flatten() {
                if !entry.file_type().is_some_and(|f| f.is_file())
                    || entry.metadata().map_or(true, |m| m.len() > 2_000_000)
                {
                    continue;
                }
                let path = entry.path().strip_prefix(&cwd)?;
                let Ok((_, text, _)) = read(&cwd, path) else {
                    continue;
                };
                for (i, line) in text.lines().enumerate() {
                    if line.to_lowercase().contains(&needle) {
                        matches.push((
                            path.to_path_buf(),
                            i + 1,
                            line.trim().chars().take(200).collect(),
                        ));
                        if matches.len() >= 500 {
                            break 'files;
                        }
                    }
                }
            }
            Ok(R::Matches(matches))
        }
        A::Files(_) | A::RecentFiles | A::MentionPaths => {
            let mentions = matches!(action, A::MentionPaths);
            let recent = matches!(action, A::RecentFiles);
            let needle = if let A::Files(query) = action {
                query.to_lowercase()
            } else {
                String::new()
            };
            let mut paths = search::walk(&cwd)
                .filter_map(Result::ok)
                .filter_map(|e| {
                    let kind = e.file_type()?;
                    if e.path() == cwd || !(kind.is_file() || kind.is_dir()) {
                        return None;
                    }
                    let path = e.path().strip_prefix(&cwd).ok()?;
                    (needle.is_empty() || path.to_string_lossy().to_lowercase().contains(&needle))
                        .then(|| (path.to_path_buf(), kind.is_dir()))
                })
                .take(10000)
                .collect::<Vec<_>>();
            if recent {
                let files = paths.into_iter().filter(|(_, dir)| !dir).map(|(path, _)| {
                    let meta = fs::symlink_metadata(cwd.join(&path)).ok();
                    search::File::new(path, meta.as_ref())
                });
                return Ok(R::RecentFiles(search::recent_first(files)));
            }
            paths.sort_unstable_by(|(a, ad), (b, bd)| bd.cmp(ad).then(a.cmp(b)));
            if mentions {
                Ok(R::MentionPaths(paths))
            } else {
                let (mut files, mut directories) = (Vec::new(), Vec::new());
                for (path, dir) in paths {
                    if dir {
                        directories.push(path);
                    } else {
                        files.push(path);
                    }
                }
                Ok(R::Paths { files, directories })
            }
        }
        A::Read(path) => {
            let (_, text, hash) = read(&cwd, &path)?;
            Ok(R::File(path, text, hash))
        }
        A::Save(path, text, expected) => {
            let hash = save(&cwd, home, &path, &text, &expected)?;
            Ok(R::Saved(path, hash))
        }
        A::Status => Ok(R::Status(status(&cwd).unwrap_or_default())),
        A::BranchSummary {
            base,
            ignore_space,
            untracked,
        } => Ok(R::BranchSummary(
            comparison::summary(&cwd, base.as_deref(), ignore_space, untracked).ok(),
        )),
        A::LinkPull(text) => {
            // A complete URL identifies its repository even on No project.
            // A bare number must never inherit a parent checkout's remote.
            let remote = if plain_scratch || text.trim().starts_with("https://github.com/") {
                None
            } else {
                github_repo(&cwd)
            };
            let (repo, number) =
                LinkedPull::reference(&text, remote.as_deref()).map_err(anyhow::Error::msg)?;
            Ok(R::Linked(pull_requests::lookup(&cwd, &repo, number)?))
        }
        A::BranchPull => Ok(R::BranchPull(pull_requests::branch(&cwd)?)),
        A::ChangePull { url, head, action } => pull_requests::change(&cwd, &url, &head, action),
        A::Compare(branch, ignore_space) => {
            comparison::review(&cwd, Some(&branch), false, ignore_space)
        }
        A::ComparisonRefs => comparison::choices(&cwd),
        A::Diff(None) => comparison::review(&cwd, None, false, false),
        A::DiffIgnoringSpace(None) => comparison::review(&cwd, None, false, true),
        A::Uncommitted(ignore) => comparison::review(&cwd, None, true, ignore),
        A::CommitList => comparison::commits(&cwd, None),
        A::CommitsSince(branch) => comparison::commits(&cwd, Some(&branch)),
        A::ShowCommit(commit) => {
            ensure!(
                commit.len() >= 4 && commit.chars().all(|c| c.is_ascii_hexdigit()),
                "Enter a commit hash"
            );
            // The selected commit can outlive the menu or be reopened after a
            // restart. Read its subject and patch from the same Git object.
            let output = patch(
                &cwd,
                &[
                    "show",
                    "--format=%H%x00%s%x00",
                    "--no-notes",
                    "--no-show-signature",
                    "--relative",
                    "--no-color",
                    "--no-ext-diff",
                    &format!("{commit}^{{commit}}"),
                    "--",
                    ".",
                ],
            )?;
            let mut parts = output.splitn(3, '\0');
            let hash = parts.next().context("Missing commit ID")?;
            let subject = parts.next().context("Missing commit subject")?;
            let text = parts.next().context("Missing commit diff")?;
            Ok(R::CommitDiff {
                hash: hash.to_owned(),
                subject: subject.chars().take(512).collect(),
                text: text.trim_start_matches('\n').to_owned(),
            })
        }
        A::TurnDiff(..) => bail!("Choose a turn from the thread to view its changes."),
        A::Diff(Some(_)) | A::DiffIgnoringSpace(Some(_)) | A::Review { .. } => {
            let (path, side, ignore_space) = match action {
                A::Diff(p) => (p, None, false),
                A::DiffIgnoringSpace(p) => (p, None, true),
                A::Review {
                    path,
                    staged,
                    ignore_space,
                } => (Some(path), Some(staged), ignore_space),
                _ => unreachable!(),
            };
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
            // --cached compares against the empty tree on an unborn branch.
            // A working copy can exactly undo a staged change. Show both sides.
            let target = path.as_deref().map(relative).transpose()?.unwrap_or(".");
            let mut staged_args = args.clone();
            staged_args.extend(["--cached", "--", target]);
            args.extend(["--", target]);
            let changes = if side == Some(true) {
                Vec::new()
            } else {
                status(&cwd)?.changes
            };
            // The sectioned text fallback shows both sides of a partially
            // staged path and has no folds. Keep its normal patch size.
            let mixed = side.is_none()
                && changes.iter().any(|change| {
                    change.status != "??"
                        && !change.status.contains(' ')
                        && path.as_ref().is_none_or(|p| p == &change.path)
                });
            let review = |args: &[&str]| if mixed { git(args) } else { patch(&cwd, args) };
            let staged = if side == Some(false) {
                String::new()
            } else {
                review(&staged_args)?
            };
            if side == Some(true) {
                return Ok(R::Diff(format!("Staged for commit\n\n{staged}")));
            }
            let mut diff = review(&args)?;
            for change in changes {
                if change.status != "??" || path.as_ref().is_some_and(|p| p != &change.path) {
                    continue;
                }
                if diff.len() > 2_000_000 {
                    diff.push_str("\nDiff truncated\n");
                    break;
                }
                diff.push_str(&format!("\n+++ b/{}\n", change.path.display()));
                if let Ok((_, text, _)) = read(&cwd, &change.path) {
                    for line in text.lines() {
                        diff.push('+');
                        diff.push_str(line);
                        diff.push('\n');
                    }
                } else {
                    diff.push_str("Binary or too large to display\n");
                }
            }
            if !diff.is_empty() {
                diff.insert_str(0, "Unstaged changes\n\n");
            }
            if !staged.is_empty() {
                diff.insert_str(0, &format!("Staged for commit\n\n{staged}\n"));
            }
            Ok(R::Diff(diff))
        }
        A::Branches => Ok(R::Branches(branches::list(&cwd)?)),
        A::SwitchRemote(branch) => {
            branches::switch_remote(&cwd, &branch)?;
            Ok(R::Status(status(&cwd)?))
        }
        A::UsePreviousCheckout(path) => {
            let branch = checkout_paths(&cwd)?
                .into_iter()
                .find_map(|(branch, actual)| (actual == path).then_some(branch))
                .context("The previous worktree is no longer available.")?;
            let selected = execute(&cwd, home, A::UseCheckout(branch))?;
            ensure!(
                matches!(&selected,R::SelectedCheckout(actual) if *actual==path),
                "Worktree moved during selection."
            );
            Ok(selected)
        }
        A::UseCheckout(branch) => {
            let path = checkout_paths(&cwd)?
                .remove(&branch)
                .context("That worktree is no longer available. Reopen the branch picker.")?
                .canonicalize()?;
            let common = |dir: &Path| -> Result<PathBuf> {
                let path = run(
                    dir,
                    "git",
                    &["rev-parse", "--path-format=absolute", "--git-common-dir"],
                )?;
                Ok(Path::new(path.trim_end_matches(['\r', '\n'])).canonicalize()?)
            };
            ensure!(
                common(&cwd)? == common(&path)?
                    && run(&path, "git", &["branch", "--show-current"])?.trim_end() == branch,
                "The worktree has changed. Reopen the branch picker."
            );
            Ok(R::SelectedCheckout(path))
        }
        A::Switch(branch) => {
            git(&["switch", "--", &branch])?;
            Ok(R::Status(status(&cwd)?))
        }
        A::Branch(branch) => {
            ensure!(
                git(&["check-ref-format", "--branch", &branch])?.trim_end() == branch,
                "Enter a literal branch name"
            );
            git(&["switch", "-c", &branch])?;
            Ok(R::Status(status(&cwd)?))
        }
        A::Worktree(request) => create_worktree(root, home, request, None),
        A::CommitChanges {
            branch,
            files,
            message,
            feature,
            generated_revision,
        } => commit::changes(&cwd, branch, files, message, feature, generated_revision),
        A::Commit(message) => {
            ensure!(
                git(&["rev-parse", "--show-prefix"])?.trim().is_empty(),
                "Open the repository root before committing all staged changes"
            );
            ensure!(!message.trim().is_empty(), "Enter a commit message");
            Ok(output("Commit", git(&["commit", "-m", &message])?))
        }
        A::Stage(path) => {
            git(&["add", "--", relative(&path)?])?;
            Ok(R::Status(status(&cwd)?))
        }
        A::Unstage(path) => {
            git(&["reset", "--", relative(&path)?])?;
            Ok(R::Status(status(&cwd)?))
        }
        A::History => Ok(output(
            "Commit history",
            git(&["log", "-100", "--format=%h  %s  ·  %ar"])?,
        )),
        A::Push => Ok(output("Push", git(&["push", "-u", "origin", "HEAD"])?)),
        A::PushReviewed(target) => Ok(output("Push", branches::push_reviewed(root, target)?)),
        A::Publish(plan) => publish::github(&cwd, home, plan),
        A::Pull => Ok(output("Pull", git(&["pull", "--ff-only"])?)),
        A::Init => {
            git(&["init"])?;
            Ok(R::Status(status(&cwd)?))
        }
        A::PullRequests => Ok(output(
            "Pull requests",
            run(&cwd, "gh", &["pr", "list", "--limit", "100"])?,
        )),
        A::Issues => Ok(output(
            "Issues",
            run(&cwd, "gh", &["issue", "list", "--limit", "100"])?,
        )),
        A::NewPullRequest(title, body) => {
            let response = run(
                &cwd,
                "gh",
                &["pr", "create", "--title", &title, "--body", &body],
            )?;
            // Creation has already succeeded. A failed metadata lookup must
            // never suggest that the user should submit the form a second time.
            for line in response.lines().rev() {
                if let Ok((repo, number)) = LinkedPull::reference(line, None) {
                    let pull = pull_requests::lookup(&cwd, &repo, number)
                        .unwrap_or_else(|_| LinkedPull::pending(&repo, number));
                    return Ok(R::Linked(pull));
                }
            }
            Ok(output("Pull request", response))
        }
        A::SkillCatalog => skills::result(&cwd, &A::SkillCatalog, None),
        A::ProviderSkills { .. } => bail!("Choose a configured provider."),
        A::Skills => {
            let mut skills = std::collections::BTreeSet::new();
            for parent in std::iter::once(cwd).chain(dirs::home_dir()) {
                for folder in [".agents/skills", ".claude/skills", ".codex/skills"] {
                    if let Ok(dir) = fs::read_dir(parent.join(folder)) {
                        for entry in dir.flatten() {
                            if entry.path().join("SKILL.md").is_file()
                                && let Ok(name) = entry.file_name().into_string()
                            {
                                skills.insert(name);
                            }
                        }
                    }
                }
            }
            Ok(R::Skills(skills.into_iter().collect()))
        }
        A::Scripts => {
            let mut scripts = vec![];
            if cwd.join("t3.json").is_file() {
                let config: serde_json::Value =
                    serde_json::from_str(&read(&cwd, Path::new("t3.json"))?.1)?;
                for entry in config["scripts"].as_array().into_iter().flatten() {
                    if let (Some(name), Some(cmd)) =
                        (entry["name"].as_str(), entry["command"].as_str())
                    {
                        scripts.push((name.into(), cmd.into()));
                    }
                }
            }
            Ok(R::Scripts(scripts))
        }
    }
}

// Always expand home on the server, including when the desktop is remote.
pub(super) fn project_path(value: &str) -> Result<PathBuf> {
    if let Some(rest) = value.strip_prefix("~/") {
        let root = dirs::home_dir().context("Home directory unavailable")?;
        let mut path = root.clone();
        for part in rest.split('/') {
            match part {
                "" | "." => {}
                ".." if path == root => {}
                ".." => {
                    path.pop();
                }
                name => path.push(name),
            }
        }
        return Ok(path);
    }
    let path = PathBuf::from(value);
    ensure!(
        path.is_absolute(),
        "Choose an absolute path or a path under ~/"
    );
    Ok(path)
}

fn collation_preferences() -> icu_collator::CollatorPreferences {
    let locale = ["LC_ALL", "LC_COLLATE", "LANG"]
        .into_iter()
        .filter_map(|key| std::env::var(key).ok())
        .find(|value| !value.is_empty())
        .and_then(|value| {
            value
                .split(['.', '@'])
                .next()?
                .replace('_', "-")
                .parse::<icu_locale_core::Locale>()
                .ok()
        });
    locale
        .map(icu_collator::CollatorPreferences::from)
        .unwrap_or_default()
}

/// Match localeCompare(..., {numeric: true}) in the folder picker and Files tree.
pub fn compare_file_names(a: &str, b: &str) -> std::cmp::Ordering {
    use icu_collator::{Collator, preferences::CollationNumericOrdering};
    static COLLATOR: std::sync::LazyLock<Option<icu_collator::CollatorBorrowed<'static>>> =
        std::sync::LazyLock::new(|| {
            let mut preferences = collation_preferences();
            preferences.numeric_ordering = Some(CollationNumericOrdering::True);
            Collator::try_new(preferences, Default::default()).ok()
        });
    COLLATOR
        .as_ref()
        .map_or_else(|| a.cmp(b), |c| c.compare(a, b))
}

pub fn browse_folders(value: &str) -> Result<Option<Vec<String>>> {
    let path = project_path(value)?;
    let entries = match fs::read_dir(&path) {
        Ok(entries) => entries,
        Err(error)
            if matches!(
                error.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
            ) =>
        {
            return Ok(None);
        }
        Err(error) => return Err(error).with_context(|| format!("Cannot read {}", path.display())),
    };
    let mut names = Vec::new();
    for entry in entries {
        let entry = entry?;
        if let Ok(kind) = entry.file_type()
            && (kind.is_dir() || (kind.is_symlink() && entry.path().is_dir()))
            && let Ok(name) = entry.file_name().into_string()
            && !name.chars().any(char::is_control)
            && name.trim_end() == name
        {
            names.push(name);
        }
    }
    names.sort_by(|a, b| compare_file_names(a, b));
    Ok(Some(names))
}

pub(crate) fn local_clone_path(source: &str) -> bool {
    source.starts_with('/') || source.starts_with("~/")
}

pub fn open_project_folder(value: &str, create: bool, origin: Option<&str>) -> Result<PathBuf> {
    let path = project_path(value)?;
    // Resolve a local source on the machine that owns the checkout, before
    // creating anything. Do not pass arbitrary Git transports to clone.
    let local = match origin {
        Some(source) if local_clone_path(source) => {
            let source = project_path(source)?
                .canonicalize()
                .context("Cannot open the source repository")?;
            ensure!(source.is_dir(), "Choose a local Git repository");
            Some(source)
        }
        Some(url) => {
            validate_clone_url(url)?;
            None
        }
        None => None,
    };
    if create {
        fs::create_dir_all(&path).with_context(|| format!("Cannot create {}", path.display()))?;
    }
    ensure!(path.is_dir(), "Choose an existing folder");
    if let Some(url) = origin {
        ensure!(
            fs::read_dir(&path)?.next().is_none(),
            "Choose an empty folder to clone into"
        );
        let cloned = if let Some(source) = local {
            let source = source.to_str().context("Invalid repository path")?;
            run(&path, "git", &["clone", "--no-local", "--", source, "."])
        } else {
            run(&path, "git", &["clone", "--", url, "."])
        };
        cloned?;
    }
    Ok(path)
}

fn validate_clone_url(url: &str) -> Result<()> {
    ensure!(
        (url.starts_with("https://") || url.starts_with("git@") || url.starts_with("ssh://"))
            && !url.chars().any(|c| c.is_whitespace() || c.is_control())
            && !url.contains("::"),
        "Enter an HTTPS or SSH Git repository URL"
    );
    Ok(())
}

// Use local CLI configuration here. Opening the palette should never make a GitHub API call.
/// Discovery runs on the workspace worker, without a network login or token query.
pub(super) fn source_tools(root: &Path) -> crate::protocol::Event {
    let version = |exe| {
        run_command(root, exe, &["--version"], Some(8192))
            .ok()
            .flatten()?
            .lines()
            .next()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_owned)
    };
    let github_version = version("gh");
    crate::protocol::Event::SourceTools {
        git_version: version("git"),
        github: github_version.as_ref().and_then(|_| github_login(root)),
        github_version,
    }
}

pub fn legacy_github_cli(root: &Path) -> bool {
    run(root, "gh", &["--version"]).is_ok_and(|v| crate::protocol::legacy_github_version(&v))
}

pub fn github_login(root: &Path) -> Option<String> {
    let value = run(
        root,
        "gh",
        &["config", "get", "user", "--host", "github.com"],
    )
    .ok()?;
    let login = value.trim();
    if login.is_empty()
        || login.starts_with('-')
        || !login
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-')
    {
        return None;
    }
    Some(login.into())
}

pub fn lookup_repository(root: &Path, repository: &str) -> Result<(String, String)> {
    let query = repository.trim().trim_end_matches('/');
    let query = query.strip_prefix("https://github.com/").unwrap_or(query);
    let query = query.strip_suffix(".git").unwrap_or(query);
    ensure!(
        LinkedPull::reference("#1", Some(query)).is_ok(),
        "Enter the repository as owner/repo."
    );
    let output = run(
        root,
        "gh",
        &[
            "repo",
            "view",
            &format!("github.com/{query}"),
            "--json",
            "nameWithOwner,url,sshUrl",
        ],
    )?;
    let result: serde_json::Value = serde_json::from_str(&output)?;
    let name = result["nameWithOwner"]
        .as_str()
        .context("GitHub did not return a repository name")?;
    ensure!(
        LinkedPull::reference("#1", Some(name)).is_ok(),
        "Invalid repository name from GitHub"
    );
    let ssh = run(
        root,
        "gh",
        &["config", "get", "git_protocol", "--host", "github.com"],
    )
    .is_ok_and(|p| p.trim() == "ssh");
    let url = result[if ssh { "sshUrl" } else { "url" }]
        .as_str()
        .context("Missing repository URL")?;
    validate_clone_url(url)?;
    Ok((name.to_owned(), url.to_owned()))
}

pub fn project_badge(name: &str) -> crate::ProjectBadge {
    const COLORS: [u32; 15] = [
        0xdc2626, 0xea580c, 0xd97706, 0x16a34a, 0x059669, 0x0d9488, 0x0891b2, 0x0284c7, 0x2563eb,
        0x4f46e5, 0x7c3aed, 0x9333ea, 0xc026d3, 0xdb2777, 0xe11d48,
    ];
    let hash = name
        .chars()
        .fold(0u32, |h, c| h.wrapping_mul(31).wrapping_add(c as u32));
    let bg = COLORS[hash as usize % COLORS.len()];
    let mut initials = name
        .split(|c: char| !c.is_alphanumeric())
        .filter_map(|word| word.chars().next())
        .take(2)
        .collect::<String>()
        .to_uppercase();
    if initials.is_empty() {
        initials.push('?');
    }
    crate::ProjectBadge {
        initials,
        background: bg,
    }
}

fn project_icon(name: &str) -> String {
    let crate::ProjectBadge {
        initials,
        background,
    } = project_badge(name);
    let bg = format!("#{background:06x}");
    let size = if initials.chars().count() > 1 { 26 } else { 32 };
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64">
  <rect width="64" height="64" rx="14" fill="{bg}"/>
  <text x="32" y="32" dy="0.35em" text-anchor="middle" font-family="ui-sans-serif, system-ui, -apple-system, sans-serif" font-size="{size}" font-weight="600" fill="#ffffff">{initials}</text>
</svg>
"##
    )
}

pub fn new_project(
    root: &Path,
    name: &str,
    publish: Option<&str>,
) -> Result<(PathBuf, Option<crate::ProjectWarning>)> {
    let name = name.trim();
    ensure!(
        !name.is_empty() && !name.chars().any(char::is_control),
        "Enter a project name"
    );
    if let Some(owner) = publish {
        ensure!(
            github_login(root).as_deref() == Some(owner),
            "Your GitHub account changed. Reopen New project to confirm the destination."
        );
    }
    let parent = root.join("projects");
    fs::create_dir_all(&parent)?;
    let slug = crate::protocol::new_project_folder(name);
    for attempt in 1..=100 {
        let folder = if attempt == 1 {
            slug.clone()
        } else {
            format!("{slug}-{attempt}")
        };
        let path = parent.join(&folder);
        match fs::create_dir(&path) {
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e).with_context(|| format!("Cannot create {}", path.display())),
        }
        let branch = run(&path, "git", &["config", "--get", "init.defaultBranch"])
            .unwrap_or_else(|_| "main".into());
        run(&path, "git", &["init", "-b", branch.trim()])?;
        fs::write(
            path.join("README.md"),
            format!(
                "<img src=\"assets/icon.svg\" width=\"64\" height=\"64\" alt=\"\">\n\n# {name}\n\nCreated in G3 Code.\n"
            ),
        )?;
        fs::create_dir(path.join("assets"))?;
        fs::write(path.join("assets/icon.svg"), project_icon(name))?;
        run(
            &path,
            "git",
            &[
                "-c",
                "core.safecrlf=false",
                "add",
                "--force",
                "--",
                "README.md",
                "assets/icon.svg",
            ],
        )?;
        // A missing local Git identity should not strand the newly created project.
        if let Err(error) = run(&path, "git", &["commit", "--message", "Initial commit"]) {
            let text = error.to_string();
            let reason = if text.contains("identity unknown")
                || text.contains("tell me who you are")
            {
                "Git has no name or email on this machine. Set user.name and user.email, then commit."
            } else {
                text.lines()
                    .last()
                    .unwrap_or("Git could not make the first commit.")
            };
            let warning = crate::ProjectWarning {
                title: format!("Created {name} without a first commit"),
                detail: format!("{reason} The project is in {}.", path.display()),
            };
            return Ok((path, Some(warning)));
        }
        if let Some(owner) = publish {
            let repository = format!("{owner}/{folder}");
            if let Err(error) = run(
                &path,
                "gh",
                &[
                    "repo",
                    "create",
                    &repository,
                    "--private",
                    "--source=.",
                    "--remote=origin",
                    "--push",
                ],
            ) {
                return Ok((
                    path,
                    Some(crate::ProjectWarning {
                        title: format!("Created {name} locally"),
                        detail: format!("Check GitHub before retrying publication. {error}"),
                    }),
                ));
            }
        }
        return Ok((path, None));
    }
    bail!("Every folder name for {name} is taken")
}

pub fn create_project(root: &Path, name: &str, url: &str) -> Result<PathBuf> {
    let name = name.trim();
    ensure!(
        !name.is_empty()
            && !name.starts_with(['.', '-'])
            && name.len() <= 120
            && name
                .chars()
                .all(|c| c.is_alphanumeric() || " ._-".contains(c)),
        "Use a project name without path separators or special characters"
    );
    validate_clone_url(url)?;
    let parent = root.join("projects");
    fs::create_dir_all(&parent)?;
    let path = parent.join(name);
    fs::create_dir(&path).with_context(|| format!("Cannot create {}", path.display()))?;
    let created = run(&path, "git", &["clone", "--", url, "."]);
    if let Err(error) = created {
        // A failed checkout can leave files. Only remove a still-empty directory.
        let _ = fs::remove_dir(&path);
        return Err(error);
    }
    Ok(path)
}

fn github_repo(root: &Path) -> Option<String> {
    // Do not use gh's ambient default repository in a scratch directory.
    let names = run(root, "git", &["remote"]).ok()?;
    let remote = run(
        root,
        "git",
        &["remote", "get-url", branches::primary(&names)?],
    )
    .ok()?;
    github_remote(&remote)
}

fn github_remote(remote: &str) -> Option<String> {
    let repo = [
        "git@github.com:",
        "https://github.com/",
        "ssh://git@github.com/",
    ]
    .iter()
    .find_map(|prefix| remote.trim().strip_prefix(prefix))
    .map(|s| s.trim_end_matches('/').trim_end_matches(".git"))?;
    LinkedPull::reference("#1", Some(repo))
        .ok()
        .map(|(repo, _)| repo)
}

pub fn inbox(root: &Path, pull_requests: bool) -> Result<Vec<serde_json::Value>> {
    let Some(repo) = github_repo(root) else {
        return Ok(Vec::new());
    };
    let repo = repo.as_str();
    let (kind, fields) = if pull_requests {
        (
            "pr",
            "number,title,url,state,author,labels,assignees,updatedAt,createdAt,additions,deletions,isDraft,reviewDecision,mergeStateStatus,reviewRequests,statusCheckRollup",
        )
    } else {
        (
            "issue",
            "number,title,url,state,author,labels,assignees,updatedAt,createdAt",
        )
    };
    let list = |fields: &str| {
        run(
            root,
            "gh",
            &[
                kind, "list", "--repo", repo, "--limit", "100", "--state", "all", "--json", fields,
            ],
        )
    };
    // GitHub can time out computing merge status and check runs for busy repositories.
    // Preserve the rows in this case. Missing check data must never imply success.
    let data = list(fields).or_else(|err| {
        if pull_requests && ["502", "503", "504", "timed out"].iter().any(|s| err.to_string().contains(s)) {
            list("number,title,url,state,author,labels,assignees,updatedAt,createdAt,additions,deletions,isDraft,reviewDecision")
        } else {
            Err(err)
        }
    })?;
    let mut items: Vec<serde_json::Value> = serde_json::from_str(&data)?;
    let viewer = if items.is_empty() {
        String::new()
    } else {
        run(root, "gh", &["api", "user", "--jq", ".login"]).unwrap_or_default()
    };
    let mentions = if !pull_requests && !items.is_empty() {
        run(
            root,
            "gh",
            &[
                "issue",
                "list",
                "--repo",
                repo,
                "--state",
                "all",
                "--limit",
                "100",
                "--mention",
                "@me",
                "--json",
                "number",
            ],
        )
        .ok()
        .and_then(|s| serde_json::from_str::<Vec<serde_json::Value>>(&s).ok())
        .unwrap_or_default()
    } else {
        Vec::new()
    };
    for item in &mut items {
        if !pull_requests {
            item["mentioned"] = mentions
                .iter()
                .any(|v| v["number"] == item["number"])
                .into();
        }
        item["viewer"] = viewer.trim().into();
        if let Some(obj) = item.as_object_mut()
            && let Some(checks) = obj.remove("statusCheckRollup")
        {
            let mut result = "None";
            for check in checks.as_array().into_iter().flatten() {
                let state = check["conclusion"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .or_else(|| check["state"].as_str());
                match state {
                    Some("FAILURE" | "ERROR" | "TIMED_OUT" | "CANCELLED") => {
                        result = "Failing";
                        break;
                    }
                    Some("SUCCESS" | "NEUTRAL" | "SKIPPED") if result == "None" => {
                        result = "Passing"
                    }
                    Some("SUCCESS" | "NEUTRAL" | "SKIPPED") => {}
                    _ => result = "Pending",
                }
            }
            obj.insert("checks".into(), result.into());
        }
    }
    Ok(items)
}
