mod branches;
mod commit;
mod comparison;
pub(crate) use commit::selection_revision;
mod publish;
pub(super) mod pull_requests;
mod search;
pub(crate) mod skills;
use crate::protocol::{
    Change, GitStatus, Id, LinkedPull, PushTarget, WorkspaceAction as A, WorkspaceResult as R,
};
use anyhow::{Context, Result, bail, ensure};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{Read, Write},
    path::{Component, Path, PathBuf},
    process::Stdio,
    sync::{
        Arc, LazyLock, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant, SystemTime},
};
use tokio_util::sync::CancellationToken;

// Workspace operations run synchronously on the blocking pool. Scope
// cancellation to the request and every Git subprocess it launches.
tokio::task_local! {
    pub(super) static STOP: CancellationToken;
}

pub(crate) fn run(root: &Path, exe: &str, args: &[&str]) -> Result<String> {
    run_command(root, exe, args, None)?.context("Unexpected output limit")
}

pub(super) fn run_command(
    root: &Path,
    exe: &str,
    args: &[&str],
    limit: Option<usize>,
) -> Result<Option<String>> {
    // Hooks, transfers and checkout filters can legitimately run much
    // longer than status and other interactive reads.
    let mut command = args;
    while let ["-c", _, rest @ ..] = command {
        command = rest;
    }
    let seconds = match (exe, command) {
        (
            "git",
            [
                "commit" | "push" | "pull" | "fetch" | "clone" | "switch" | "checkout" | "add",
                ..,
            ],
        )
        | ("git", ["worktree", "add" | "remove", ..] | ["submodule", "update", ..]) => 600,
        _ => 120,
    };
    run_with_timeout(root, exe, args, limit, seconds)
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

pub(super) fn clear_checkout_env(command: &mut tokio::process::Command) {
    // Git helpers can start the server with paths pointing at their own
    // checkout. Always resolve the repository from the working directory.
    for key in [
        "GIT_DIR",
        "GIT_COMMON_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_NAMESPACE",
        "GIT_PREFIX",
    ] {
        command.env_remove(key);
    }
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

    let stop = STOP.try_with(Clone::clone).unwrap_or_default();
    ensure!(!stop.is_cancelled(), "Workspace operation cancelled.");
    let mut command = tokio::process::Command::new(exe);
    clear_checkout_env(&mut command);
    if exe == "git" && matches!(args.first().copied(), Some("status" | "diff")) {
        // Prevent read-only status/diff commands from rewriting `.git/index`
        // stat caches and triggering spurious worktree watcher invalidations.
        command.env("GIT_OPTIONAL_LOCKS", "0");
    }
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
    let output = tokio::runtime::Handle::current().block_on(async {
        // Keep ownership of the future (and Child) through the grace period.
        // Dropping wait_with_output at the first timeout invokes kill_on_drop
        // before Git can remove its own locks.
        tokio::pin!(finished);
        let cancelled = tokio::select! {
            biased;
            output = &mut finished => return Ok(output?),
            _ = stop.cancelled() => true,
            _ = tokio::time::sleep(Duration::from_secs(seconds)) => false,
        };
        #[cfg(unix)]
        if let Some(id) = group {
            use nix::{
                sys::signal::{Signal, killpg},
                unistd::Pid,
            };
            let group = Pid::from_raw(id as i32);
            let _ = killpg(group, Signal::SIGTERM);
            let grace = if cancelled {
                Duration::from_millis(1500)
            } else {
                Duration::from_secs(5)
            };
            if tokio::time::timeout(grace, &mut finished).await.is_err() {
                let _ = killpg(group, Signal::SIGKILL);
                let _ = tokio::time::timeout(Duration::from_millis(500), &mut finished).await;
            }
        }
        if cancelled {
            bail!("{exe} cancelled. Check the repository before retrying.")
        }
        bail!("{exe} timed out after {seconds} seconds. Check the repository before retrying.")
    })?;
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
    let mut bytes = Vec::new();
    fs::File::open(&file)?
        .take(2_000_001)
        .read_to_end(&mut bytes)?;
    ensure!(!bytes.contains(&0), "Cannot display a binary file");
    ensure!(bytes.len() <= 2_000_000, "File is larger than 2 MB");
    let text = String::from_utf8(bytes).context("Cannot display a binary file")?;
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
                let ignored = git_ignored(root, &files, &directories);
                return Ok(R::ExplorerPaths {
                    files,
                    directories,
                    ignored,
                });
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
    let ignored = git_ignored(root, &files, &directories);
    Ok(R::ExplorerPaths {
        files,
        directories,
        ignored,
    })
}

/// Classify gitignored paths via `git check-ignore -z --stdin` in chunks so
/// large workspaces never exceed command-line limits. Non-git workspaces and
/// missing git installations return an empty list without failing the listing.
pub(crate) fn git_ignored(root: &Path, files: &[PathBuf], directories: &[PathBuf]) -> Vec<PathBuf> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    const CHUNK_SIZE: usize = 1000;
    const MAX_OUTPUT: u64 = 16 * 1024 * 1024;

    let all: Vec<&PathBuf> = files.iter().chain(directories).collect();
    if all.is_empty() {
        return Vec::new();
    }

    let mut ignored = Vec::new();
    let handle = tokio::runtime::Handle::current();

    for chunk in all.chunks(CHUNK_SIZE) {
        let mut stdin_bytes = Vec::new();
        let mut lookup: HashMap<String, PathBuf> = HashMap::with_capacity(chunk.len());
        for &entry in chunk {
            let rel = entry.strip_prefix(root).unwrap_or(entry.as_path());
            if rel.as_os_str().is_empty() {
                continue;
            }
            let Some(text) = rel.to_str() else {
                continue;
            };
            let normalized = if cfg!(windows) {
                text.replace('\\', "/")
            } else {
                text.to_owned()
            };
            if normalized.contains('\0') {
                continue;
            }
            stdin_bytes.extend_from_slice(normalized.as_bytes());
            stdin_bytes.push(0);
            lookup.insert(normalized, entry.clone());
        }
        if stdin_bytes.is_empty() {
            continue;
        }

        let mut command = tokio::process::Command::new("git");
        clear_checkout_env(&mut command);
        #[cfg(unix)]
        command.process_group(0);
        let Ok(mut child) = command
            .args([
                "-c",
                "core.fsmonitor=false",
                "check-ignore",
                "-z",
                "--stdin",
            ])
            .env("GIT_OPTIONAL_LOCKS", "0")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env_remove("G3_TOKEN")
            .env_remove("G3_READ_TOKEN")
            .current_dir(root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
        else {
            break;
        };
        #[cfg(unix)]
        let group = child.id();

        let result = handle.block_on(async {
            tokio::time::timeout(Duration::from_secs(10), async {
                let mut child_stdin = child.stdin.take();
                let child_stdout = child.stdout.take();
                let write_fut = async move {
                    if let Some(mut stdin) = child_stdin.take() {
                        let _ = stdin.write_all(&stdin_bytes).await;
                        let _ = stdin.shutdown().await;
                    }
                };
                let read_fut = async move {
                    let mut buf = Vec::new();
                    if let Some(stdout) = child_stdout {
                        let _ = stdout.take(MAX_OUTPUT).read_to_end(&mut buf).await;
                    }
                    buf
                };
                let (_, stdout, status) = tokio::join!(write_fut, read_fut, child.wait());
                (stdout, status)
            })
            .await
        });

        let Ok((stdout, Ok(status))) = result else {
            #[cfg(unix)]
            if let Some(id) = group {
                use nix::{
                    sys::signal::{Signal, killpg},
                    unistd::Pid,
                };
                let _ = killpg(Pid::from_raw(id as i32), Signal::SIGKILL);
            }
            break;
        };

        match status.code() {
            Some(0) => {
                for raw in stdout.split(|&b| b == 0) {
                    if raw.is_empty() {
                        continue;
                    }
                    if let Ok(path_str) = std::str::from_utf8(raw)
                        && let Some(original) = lookup.remove(path_str)
                    {
                        ignored.push(original);
                    }
                }
            }
            Some(1) => {}
            _ => break,
        }
    }

    ignored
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
        invalidate_repo_cache(root);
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

struct GitDirs {
    worktree_root: PathBuf,
    git_dir: PathBuf,
    common_dir: PathBuf,
}

pub(super) fn git_common_directory(cwd: &Path) -> Option<PathBuf> {
    locate_git_dirs(cwd).map(|dirs| dirs.common_dir)
}

/// Verify both directions of a linked worktree's registration. A copy of a
/// gitfile from another checkout must never authorize writes to its index.
pub(super) fn linked_checkout(cwd: &Path) -> Option<(PathBuf, String)> {
    let dirs = locate_git_dirs(cwd)?;
    let admin = dirs.git_dir.canonicalize().ok()?;
    if dirs.worktree_root != cwd
        || admin.parent()? != dirs.common_dir.join("worktrees")
        || !cwd.join(".git").symlink_metadata().ok()?.is_file()
    {
        return None;
    }
    let back = fs::read_to_string(admin.join("gitdir")).ok()?;
    let target = admin.join(back.trim_end_matches(['\r', '\n']));
    if target.canonicalize().ok()? != cwd.join(".git") {
        return None;
    }
    let head = fs::read_to_string(admin.join("HEAD")).ok()?;
    let head = head.trim_end();
    let branch = if let Some(branch) = head.strip_prefix("ref: refs/heads/") {
        branch.to_owned()
    } else if matches!(head.len(), 40 | 64) && head.bytes().all(|b| b.is_ascii_hexdigit()) {
        // A detached checkout is valid but cannot be recreated by branch.
        String::new()
    } else {
        return None;
    };
    Some((dirs.common_dir, branch))
}

fn locate_git_dirs(cwd: &Path) -> Option<GitDirs> {
    for dir in cwd.ancestors() {
        let dot_git = dir.join(".git");
        let Ok(meta) = fs::metadata(&dot_git) else {
            continue;
        };
        if meta.is_dir() && dot_git.join("HEAD").is_file() {
            let common_dir = dot_git.canonicalize().unwrap_or_else(|_| dot_git.clone());
            return Some(GitDirs {
                worktree_root: dir.to_path_buf(),
                git_dir: dot_git,
                common_dir,
            });
        }
        if meta.is_file() {
            let content = fs::read_to_string(&dot_git).ok()?;
            let raw = content.trim().strip_prefix("gitdir:")?.trim();
            let git_dir = if Path::new(raw).is_absolute() {
                PathBuf::from(raw)
            } else {
                dir.join(raw)
            };
            if !git_dir.join("HEAD").is_file() {
                return None;
            }
            let common_dir = fs::read_to_string(git_dir.join("commondir"))
                .ok()
                .map(|s| {
                    let c = s.trim();
                    if Path::new(c).is_absolute() {
                        PathBuf::from(c)
                    } else {
                        git_dir.join(c)
                    }
                })
                .unwrap_or_else(|| git_dir.clone());
            let common_dir = common_dir.canonicalize().unwrap_or(common_dir);
            return Some(GitDirs {
                worktree_root: dir.to_path_buf(),
                git_dir,
                common_dir,
            });
        }
    }
    None
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct FileStamp {
    exists: bool,
    len: u64,
    modified: Option<SystemTime>,
    #[cfg(unix)]
    ino: u64,
    #[cfg(unix)]
    ctime: i64,
    #[cfg(unix)]
    ctime_nsec: i64,
}

fn stamp_path(path: &Path) -> FileStamp {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            #[cfg(unix)]
            use std::os::unix::fs::MetadataExt;
            FileStamp {
                exists: true,
                len: meta.len(),
                modified: meta.modified().ok(),
                #[cfg(unix)]
                ino: meta.ino(),
                #[cfg(unix)]
                ctime: meta.ctime(),
                #[cfg(unix)]
                ctime_nsec: meta.ctime_nsec(),
            }
        }
        Err(_) => FileStamp {
            exists: false,
            len: 0,
            modified: None,
            #[cfg(unix)]
            ino: 0,
            #[cfg(unix)]
            ctime: 0,
            #[cfg(unix)]
            ctime_nsec: 0,
        },
    }
}

#[derive(Clone, PartialEq, Eq)]
struct RepoStamp {
    head_content: Vec<u8>,
    head_ref_stamp: Option<FileStamp>,
    index: FileStamp,
    packed_refs: FileStamp,
    config: FileStamp,
    worktree_config: FileStamp,
    refs_heads: FileStamp,
    refs_remotes: FileStamp,
    refs_origin: FileStamp,
    merge_head: FileStamp,
    rebase_head: FileStamp,
    cwd_dir: FileStamp,
}

fn repo_stamp(cwd: &Path, dirs: &GitDirs) -> Option<RepoStamp> {
    if dirs.common_dir.join("reftable").is_dir() {
        return None;
    }
    let head_content = fs::read(dirs.git_dir.join("HEAD")).ok()?;
    let head_ref_stamp = std::str::from_utf8(&head_content)
        .ok()
        .and_then(|s| s.trim().strip_prefix("ref: "))
        .map(|ref_name| stamp_path(&dirs.common_dir.join(ref_name)));
    Some(RepoStamp {
        head_content,
        head_ref_stamp,
        index: stamp_path(&dirs.git_dir.join("index")),
        packed_refs: stamp_path(&dirs.common_dir.join("packed-refs")),
        config: stamp_path(&dirs.common_dir.join("config")),
        worktree_config: stamp_path(&dirs.git_dir.join("config.worktree")),
        refs_heads: stamp_path(&dirs.common_dir.join("refs/heads")),
        refs_remotes: stamp_path(&dirs.common_dir.join("refs/remotes")),
        refs_origin: stamp_path(&dirs.common_dir.join("refs/remotes/origin")),
        merge_head: stamp_path(&dirs.git_dir.join("MERGE_HEAD")),
        rebase_head: stamp_path(&dirs.git_dir.join("REBASE_HEAD")),
        cwd_dir: stamp_path(cwd),
    })
}

#[derive(Clone, PartialEq, Eq, Hash)]
enum RepoCacheKey {
    Status(PathBuf),
    BranchSummary(PathBuf, Option<String>, bool, bool),
    Compare(PathBuf, Option<String>, bool, bool),
    Review(PathBuf, PathBuf, Option<bool>, bool),
    ComparisonRefs(PathBuf),
    CommitList(PathBuf, Option<String>),
    Branches(PathBuf),
}

impl RepoCacheKey {
    fn cwd(&self) -> &Path {
        match self {
            Self::Status(p)
            | Self::BranchSummary(p, ..)
            | Self::Compare(p, ..)
            | Self::Review(p, ..)
            | Self::ComparisonRefs(p)
            | Self::CommitList(p, _)
            | Self::Branches(p) => p,
        }
    }

    fn depends_on_worktree(&self) -> bool {
        matches!(
            self,
            Self::Status(_) | Self::BranchSummary(..) | Self::Compare(..) | Self::Review(..)
        )
    }
}

struct WatchedWorktree {
    id: u64,
    rev: Arc<AtomicU64>,
    last_used: Instant,
    _watcher: notify::RecommendedWatcher,
}

static NEXT_WATCHER_ID: AtomicU64 = AtomicU64::new(1);

static WORKTREE_WATCHERS: LazyLock<Mutex<HashMap<PathBuf, WatchedWorktree>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static WATCHER_FAILURES: LazyLock<Mutex<HashMap<PathBuf, Instant>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn worktree_revision(worktree_root: &Path, common_dir: &Path) -> Option<(u64, u64)> {
    use notify::{Config, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
    let canonical = worktree_root.canonicalize().ok()?;
    {
        let mut guard = WORKTREE_WATCHERS.lock().ok()?;
        if let Some(entry) = guard.get_mut(&canonical) {
            entry.last_used = Instant::now();
            return Some((entry.id, entry.rev.load(Ordering::Acquire)));
        }
    }
    if let Ok(failures) = WATCHER_FAILURES.lock()
        && let Some(failed_at) = failures.get(&canonical)
        && failed_at.elapsed() < Duration::from_secs(60)
    {
        return None;
    }
    let id = NEXT_WATCHER_ID.fetch_add(1, Ordering::Relaxed);
    let rev = Arc::new(AtomicU64::new(1));
    let cb_rev = rev.clone();
    let Ok(mut watcher) = RecommendedWatcher::new(
        move |res: notify::Result<notify::Event>| match res {
            Ok(event) => {
                if !matches!(event.kind, EventKind::Access(_)) {
                    cb_rev.fetch_add(1, Ordering::Release);
                }
            }
            Err(_) => {
                cb_rev.fetch_add(1, Ordering::Release);
            }
        },
        Config::default(),
    ) else {
        if let Ok(mut failures) = WATCHER_FAILURES.lock() {
            failures.insert(canonical, Instant::now());
        }
        return None;
    };
    // Perform recursive watch registration outside the global mutex so slow or
    // failing directory walks never stall unrelated repositories.
    if watcher.watch(&canonical, RecursiveMode::Recursive).is_err() {
        if let Ok(mut failures) = WATCHER_FAILURES.lock() {
            failures.insert(canonical, Instant::now());
        }
        return None;
    }
    // Also watch common_dir/refs and common_dir/worktrees so linked worktrees,
    // slash-named branches, non-origin remotes, and sibling switches invalidate.
    let canonical_common = common_dir
        .canonicalize()
        .unwrap_or_else(|_| common_dir.to_path_buf());
    for sub in ["refs", "worktrees"] {
        let p = canonical_common.join(sub);
        if p.is_dir() && !p.starts_with(&canonical) {
            let _ = watcher.watch(&p, RecursiveMode::Recursive);
        }
    }
    if let Ok(mut failures) = WATCHER_FAILURES.lock() {
        failures.remove(&canonical);
    }
    let mut guard = WORKTREE_WATCHERS.lock().ok()?;
    if let Some(entry) = guard.get_mut(&canonical) {
        entry.last_used = Instant::now();
        return Some((entry.id, entry.rev.load(Ordering::Acquire)));
    }
    if guard.len() >= 16
        && let Some(oldest) = guard
            .iter()
            .min_by_key(|(_, entry)| entry.last_used)
            .map(|(path, _)| path.clone())
    {
        guard.remove(&oldest);
    }
    let initial = rev.load(Ordering::Acquire);
    guard.insert(
        canonical,
        WatchedWorktree {
            id,
            rev,
            last_used: Instant::now(),
            _watcher: watcher,
        },
    );
    Some((id, initial))
}

pub(super) fn evict_worktree_watcher(path: &Path) {
    let canonical = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    if let Ok(mut guard) = WORKTREE_WATCHERS.lock() {
        guard.remove(&canonical);
        guard.remove(path);
    }
    if let Ok(mut failures) = WATCHER_FAILURES.lock() {
        failures.remove(&canonical);
        failures.remove(path);
    }
}

fn bump_worktree_revision(worktree_root: &Path) {
    let canonical = worktree_root
        .canonicalize()
        .unwrap_or_else(|_| worktree_root.to_path_buf());
    if let Ok(guard) = WORKTREE_WATCHERS.lock()
        && let Some(entry) = guard.get(&canonical)
    {
        entry.rev.fetch_add(1, Ordering::Release);
    }
}

struct CachedRepoEntry {
    created: Instant,
    ttl: Duration,
    common_dir: PathBuf,
    repo: RepoStamp,
    worktree_rev: Option<(u64, u64)>,
    watched: Vec<(PathBuf, FileStamp)>,
    result: R,
}

static REPO_CACHE: LazyLock<Mutex<HashMap<RepoCacheKey, CachedRepoEntry>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

// Concurrent status requests share the first successful refresh via the
// normal stamp-validated cache. No global lock is held while Git is running.
fn status_gate(cwd: &Path) -> Arc<Mutex<()>> {
    use std::sync::Weak;
    static GATES: LazyLock<Mutex<HashMap<PathBuf, Weak<Mutex<()>>>>> =
        LazyLock::new(|| Mutex::new(HashMap::new()));
    let mut gates = GATES.lock().unwrap();
    gates.retain(|_, gate| gate.strong_count() != 0);
    if let Some(gate) = gates.get(cwd).and_then(Weak::upgrade) {
        return gate;
    }
    let gate = Arc::new(Mutex::new(()));
    gates.insert(cwd.to_owned(), Arc::downgrade(&gate));
    gate
}

fn cache_lookup(
    key: &RepoCacheKey,
    cwd: &Path,
) -> Option<(GitDirs, RepoStamp, Option<(u64, u64)>, Option<R>)> {
    if std::env::var_os("GIT_DIR").is_some() {
        return None;
    }
    let dirs = locate_git_dirs(cwd)?;
    let _ = key.depends_on_worktree();
    let worktree_rev = Some(worktree_revision(&dirs.worktree_root, &dirs.common_dir)?);
    let stamp = repo_stamp(cwd, &dirs)?;
    let hit = {
        let guard = REPO_CACHE.lock().ok()?;
        guard.get(key).and_then(|entry| {
            if entry.created.elapsed() <= entry.ttl
                && entry.repo == stamp
                && entry.worktree_rev == worktree_rev
                && entry
                    .watched
                    .iter()
                    .all(|(path, expected)| stamp_path(path) == *expected)
            {
                Some(entry.result.clone())
            } else {
                None
            }
        })
    };
    Some((dirs, stamp, worktree_rev, hit))
}

fn cache_store(
    key: RepoCacheKey,
    cwd: &Path,
    dirs: &GitDirs,
    repo: RepoStamp,
    worktree_rev: Option<(u64, u64)>,
    watched: Vec<(PathBuf, FileStamp)>,
    ttl: Duration,
    result: R,
) {
    if let Some(expected_rev) = worktree_rev
        && worktree_revision(&dirs.worktree_root, &dirs.common_dir) != Some(expected_rev)
    {
        return;
    }
    if repo_stamp(cwd, dirs).as_ref() != Some(&repo) {
        return;
    }
    let Ok(mut guard) = REPO_CACHE.lock() else {
        return;
    };
    if guard.len() >= 64 {
        guard.retain(|_, entry| entry.created.elapsed() <= entry.ttl);
        if guard.len() >= 64 {
            guard.clear();
        }
    }
    guard.insert(
        key,
        CachedRepoEntry {
            created: Instant::now(),
            ttl,
            common_dir: dirs.common_dir.clone(),
            repo,
            worktree_rev,
            watched,
            result,
        },
    );
}

pub(super) fn invalidate_repo_cache(cwd: &Path) {
    let canonical = cwd.canonicalize().ok();
    let target = canonical.as_deref().unwrap_or(cwd);
    let dirs = locate_git_dirs(target);
    if let Some(dirs) = &dirs {
        bump_worktree_revision(&dirs.worktree_root);
    }
    let common = dirs.map(|d| d.common_dir);
    let Ok(mut guard) = REPO_CACHE.lock() else {
        return;
    };
    guard.retain(|key, entry| {
        if key.cwd() == target || key.cwd() == cwd {
            return false;
        }
        if let Some(common) = &common
            && entry.common_dir == *common
        {
            return false;
        }
        true
    });
}

fn build_watched_stamps(
    cwd: &Path,
    rel_paths: &[PathBuf],
    extra_paths: impl IntoIterator<Item = PathBuf>,
) -> Vec<(PathBuf, FileStamp)> {
    let mut watched = Vec::with_capacity(rel_paths.len() + 4);
    let mut seen_dirs = HashSet::new();
    for rel in rel_paths {
        let full = cwd.join(rel);
        watched.push((full.clone(), stamp_path(&full)));
        if let Some(parent) = rel.parent()
            && !parent.as_os_str().is_empty()
            && seen_dirs.insert(parent.to_path_buf())
        {
            let dir = cwd.join(parent);
            watched.push((dir.clone(), stamp_path(&dir)));
        }
    }
    for extra in extra_paths {
        watched.push((extra.clone(), stamp_path(&extra)));
    }
    watched
}

fn ref_watch_paths(dirs: &GitDirs, name: &str) -> Vec<PathBuf> {
    let mut out = Vec::with_capacity(2);
    if name.starts_with("refs/") {
        out.push(dirs.common_dir.join(name));
    } else {
        out.push(dirs.common_dir.join("refs/remotes").join(name));
        out.push(dirs.common_dir.join("refs/heads").join(name));
    }
    out
}

fn v2_xy(xy: &str) -> String {
    let mut out = String::with_capacity(2);
    for c in xy.chars().take(2) {
        out.push(if c == '.' { ' ' } else { c });
    }
    out
}

fn rev_list_count(root: &Path, base: &str) -> Option<u64> {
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

fn status(root: &Path) -> Result<GitStatus> {
    let git_dirs = locate_git_dirs(root);
    let raw = run(
        root,
        "git",
        &[
            "status",
            "--porcelain=v2",
            "--branch",
            "--no-renames",
            "-z",
            "-uall",
        ],
    )?;
    let prefix = if git_dirs.as_ref().is_some_and(|d| d.worktree_root == root) {
        String::new()
    } else {
        run(root, "git", &["rev-parse", "--show-prefix"])?
    };
    let prefix_trimmed = prefix.trim_end_matches('\n');

    let mut head_oid = "";
    let mut unborn = false;
    let mut branch = "";
    let mut raw_upstream = "";
    let mut has_ab = false;
    let mut ahead = 0u64;
    let mut behind = 0u64;
    let mut changes = Vec::new();

    let mut entries = raw.split('\0');
    while let Some(entry) = entries.next() {
        if entry.is_empty() {
            continue;
        }
        if let Some(val) = entry.strip_prefix("# branch.oid ") {
            if val == "(initial)" {
                unborn = true;
                head_oid = "";
            } else {
                head_oid = val;
            }
        } else if let Some(val) = entry.strip_prefix("# branch.head ") {
            branch = if val == "(detached)" {
                "HEAD (no branch)"
            } else {
                val
            };
        } else if let Some(val) = entry.strip_prefix("# branch.upstream ") {
            raw_upstream = val;
        } else if let Some(val) = entry.strip_prefix("# branch.ab ") {
            has_ab = true;
            if let Some((a, b)) = val.split_once(' ') {
                ahead = a
                    .strip_prefix('+')
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(0);
                behind = b
                    .strip_prefix('-')
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(0);
            }
        } else if entry.starts_with("# ") {
            continue;
        } else if entry.starts_with("1 ") {
            let mut parts = entry.splitn(9, ' ');
            let _ = parts.next();
            if let (Some(xy), Some(raw_path)) = (parts.next(), parts.nth(6))
                && let Some(path) = raw_path.strip_prefix(prefix_trimmed)
            {
                changes.push(Change {
                    added: 0,
                    removed: 0,
                    path: path.into(),
                    status: v2_xy(xy),
                });
            }
        } else if entry.starts_with("u ") {
            let mut parts = entry.splitn(11, ' ');
            let _ = parts.next();
            if let (Some(xy), Some(raw_path)) = (parts.next(), parts.nth(8))
                && let Some(path) = raw_path.strip_prefix(prefix_trimmed)
            {
                changes.push(Change {
                    added: 0,
                    removed: 0,
                    path: path.into(),
                    status: v2_xy(xy),
                });
            }
        } else if entry.starts_with("2 ") {
            let mut parts = entry.splitn(10, ' ');
            let _ = parts.next();
            if let (Some(xy), Some(raw_path)) = (parts.next(), parts.nth(7))
                && let Some(path) = raw_path.strip_prefix(prefix_trimmed)
            {
                changes.push(Change {
                    added: 0,
                    removed: 0,
                    path: path.into(),
                    status: v2_xy(xy),
                });
            }
            let _ = entries.next();
        } else if let Some(raw_path) = entry.strip_prefix("? ")
            && let Some(path) = raw_path.strip_prefix(prefix_trimmed)
        {
            changes.push(Change {
                added: 0,
                removed: 0,
                path: path.into(),
                status: "??".to_owned(),
            });
        }
    }

    // Git keeps a configured tracking name after the remote ref disappears.
    // A missing ref cannot supply a push distance or a pull target.
    let upstream = if raw_upstream.is_empty() {
        ""
    } else if has_ab
        || (unborn
            && (git_dirs.as_ref().is_some_and(|d| {
                d.common_dir
                    .join("refs/remotes")
                    .join(raw_upstream)
                    .is_file()
            }) || run(
                root,
                "git",
                &[
                    "rev-parse",
                    "--verify",
                    "--quiet",
                    &format!("refs/remotes/{raw_upstream}"),
                ],
            )
            .is_ok()))
    {
        raw_upstream
    } else {
        ""
    };

    // Read all remote & branch config in ONE `git config --list -z` invocation
    // instead of spawning `git remote`, `git remote get-url`, and 6 separate
    // `git config` / `git rev-parse` calls inside `branches::push_target`.
    let has_legacy_remotes = git_dirs.as_ref().is_none_or(|d| {
        ["remotes", "branches"].into_iter().any(|sub| {
            fs::read_dir(d.common_dir.join(sub))
                .ok()
                .and_then(|mut it| it.next())
                .is_some()
        })
    });
    let config_raw = run(root, "git", &["config", "--list", "-z"]).ok();

    let mut remote_names: Vec<String> = Vec::new();
    let mut remote_urls: HashMap<String, Vec<String>> = HashMap::new();
    let mut remote_pushurls: HashMap<String, Vec<String>> = HashMap::new();
    let mut push_default: Option<String> = None;
    let mut branch_push_remote: Option<String> = None;
    let mut branch_remote: Option<String> = None;
    let mut branch_merge: Option<String> = None;
    let mut g3_merge_base_ref: Option<String> = None;
    let mut t3_merge_base_ref: Option<String> = None;
    let mut has_merge_base = false;
    let mut gh_merge_base: Option<String> = None;
    let mut has_url_rewrite = false;

    if let Some(cfg) = &config_raw {
        for record in cfg.split('\0') {
            if record.is_empty() {
                continue;
            }
            let (key, val) = record.split_once('\n').unwrap_or((record, ""));
            if key == "remote.pushdefault" {
                let trimmed = val.trim_end();
                push_default = (!trimmed.is_empty()).then(|| trimmed.to_owned());
            } else if let Some(rest) = key.strip_prefix("remote.") {
                if let Some((name, var)) = rest.rsplit_once('.')
                    && !name.is_empty()
                {
                    if matches!(var, "url" | "pushurl" | "fetch" | "vcs")
                        && !remote_names.iter().any(|r| r == name)
                    {
                        remote_names.push(name.to_owned());
                    }
                    if var == "url" {
                        if val.is_empty() {
                            has_url_rewrite = true;
                        } else {
                            remote_urls
                                .entry(name.to_owned())
                                .or_default()
                                .push(val.to_owned());
                        }
                    } else if var == "pushurl" {
                        if val.is_empty() {
                            has_url_rewrite = true;
                        } else {
                            remote_pushurls
                                .entry(name.to_owned())
                                .or_default()
                                .push(val.to_owned());
                        }
                    }
                }
            } else if let Some(rest) = key.strip_prefix("branch.") {
                if let Some((bname, var)) = rest.rsplit_once('.')
                    && bname == branch
                {
                    let trimmed = val.trim_end();
                    let opt = (!trimmed.is_empty()).then(|| trimmed.to_owned());
                    match var {
                        "pushremote" => branch_push_remote = opt,
                        "remote" => branch_remote = opt,
                        "merge" => branch_merge = opt,
                        "g3-merge-base-ref" => g3_merge_base_ref = opt,
                        "t3-merge-base-ref" => t3_merge_base_ref = opt,
                        "g3-merge-base" | "t3-merge-base" => {
                            has_merge_base |= !val.trim_end_matches('\n').is_empty();
                        }
                        "gh-merge-base" => {
                            let v = val.trim_end_matches('\n');
                            gh_merge_base = (!v.is_empty()).then(|| v.to_owned());
                        }
                        _ => {}
                    }
                }
            } else if key.starts_with("url.")
                && (key.ends_with(".insteadof") || key.ends_with(".pushinsteadof"))
            {
                has_url_rewrite = true;
            }
        }
    }

    let use_fast_config = config_raw.is_some() && !has_legacy_remotes && !has_url_rewrite;
    let fallback_remotes: String;
    let (primary, origin, push_target, head) = if use_fast_config {
        let primary = remote_names
            .iter()
            .find(|r| r.as_str() == "origin")
            .or_else(|| remote_names.first())
            .map(String::as_str);
        let origin = primary.and_then(|r| remote_urls.get(r)?.first()).cloned();
        let computed = (|| -> Option<(PushTarget, String)> {
            let primary_remote = primary?;
            if branch.starts_with("HEAD ") || branch.is_empty() {
                return None;
            }
            let override_remote = branch_push_remote.as_deref().or(push_default.as_deref());
            let tracks = branch_remote.as_deref();
            let merge = branch_merge.as_deref();
            let tracked_upstream = tracks
                .filter(|r| *r != ".")
                .zip(merge.and_then(|s| s.strip_prefix("refs/heads/")))
                .filter(|(r, b)| branch == *b || branch == format!("{r}/{b}"));
            let remote = override_remote
                .or_else(|| tracked_upstream.map(|(r, _)| r))
                .unwrap_or(primary_remote);
            if !remote_names.iter().any(|r| r == remote) || remote.starts_with('-') {
                return None;
            }
            let dest = tracked_upstream.map(|(_, b)| b).unwrap_or_else(|| {
                if tracks == Some(".") {
                    branch
                } else {
                    branch.strip_prefix(&format!("{remote}/")).unwrap_or(branch)
                }
            });
            let url_list = remote_pushurls
                .get(remote)
                .filter(|v| !v.is_empty())
                .or_else(|| remote_urls.get(remote).filter(|v| !v.is_empty()))?;
            let mut urls = String::new();
            for u in url_list {
                urls.push_str(u);
                urls.push('\n');
            }
            if urls.trim().is_empty() {
                return None;
            }
            let head_raw = if head_oid.is_empty() {
                String::new()
            } else {
                format!("{head_oid}\n")
            };
            let revision = format!(
                "{:x}",
                Sha256::digest(format!(
                    "{head_raw}\0{urls}\0{branch_remote:?}\0{branch_merge:?}"
                ))
            );
            Some((
                PushTarget {
                    remote: remote.into(),
                    local: branch.into(),
                    branch: dest.into(),
                    revision,
                },
                head_oid.to_owned(),
            ))
        })();
        let (push_target, head) = computed
            .map(|(target, head)| (Some(target), head))
            .unwrap_or_default();
        (primary, origin, push_target, head)
    } else {
        fallback_remotes = run(root, "git", &["remote"])?;
        let primary = branches::primary(&fallback_remotes);
        let origin = primary.and_then(|r| run(root, "git", &["remote", "get-url", r]).ok());
        let (push_target, head) = branches::push_target(root, &fallback_remotes, branch)
            .map(|(target, head)| (Some(target), head))
            .unwrap_or_default();
        (primary, origin, push_target, head)
    };

    let has_origin = primary == Some("origin");
    let has_remote = primary.is_some();

    let default = primary.and_then(|remote| {
        if let Some(dirs) = &git_dirs
            && !dirs.common_dir.join("reftable").is_dir()
        {
            let head_path = dirs
                .common_dir
                .join("refs/remotes")
                .join(remote)
                .join("HEAD");
            return fs::read_to_string(head_path).ok().and_then(|content| {
                content
                    .trim()
                    .strip_prefix("ref: ")?
                    .strip_prefix(&format!("refs/remotes/{remote}/"))
                    .map(str::to_owned)
            });
        }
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

    let mut result = GitStatus {
        head: if head.is_empty() {
            head_oid.to_owned()
        } else {
            head
        },
        has_remote,
        has_origin,
        push_target,
        github: origin.as_deref().and_then(github_remote),
        ahead,
        behind,
        branch: branch.to_owned(),
        upstream: upstream.to_owned(),
        changes,
        default_branch: default.as_deref().map_or_else(
            || matches!(branch, "main" | "master"),
            |name| name == branch,
        ),
        ..Default::default()
    };

    if has_remote && upstream.is_empty() && !branch.starts_with("HEAD ") && !unborn {
        let merge_base_ref = g3_merge_base_ref.or(t3_merge_base_ref);
        let fast_ahead = if let Some(full) = merge_base_ref.as_deref()
            && (full.starts_with("refs/heads/") || full.starts_with("refs/remotes/"))
            && !full.ends_with("/HEAD")
        {
            rev_list_count(root, full)
        } else if merge_base_ref.is_none()
            && !has_merge_base
            && gh_merge_base.is_none()
            && let (Some(prim), Some(def)) = (primary, default.as_deref())
            && def != branch
            && def != "HEAD"
            && !def.starts_with(&format!("{prim}/"))
            && !def.starts_with("origin/")
        {
            rev_list_count(root, &format!("refs/remotes/{prim}/{def}"))
        } else {
            None
        };
        result.ahead =
            fast_ahead.unwrap_or_else(|| comparison::ahead_of_base(root).unwrap_or_default());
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
            if let Ok((_, text)) = read_text(root, &change.path) {
                change.added = text.lines().count() as u64;
                result.added += change.added;
            }
        }
    }

    if result.changes.iter().any(|c| c.status != "??") {
        let stats = if unborn {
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
            .unwrap_or_default()
        } else {
            run(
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
            .unwrap_or_default()
        };
        let mut by_path = result
            .changes
            .iter_mut()
            .filter_map(|c| Some((c.path.to_str()?.to_owned(), c)))
            .collect::<HashMap<_, _>>();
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
            if let Some(path) = fields.next().and_then(|p| p.strip_prefix(prefix_trimmed))
                && let Some(change) = by_path.get_mut(path)
            {
                change.added = added;
                change.removed = removed;
            }
            result.added += added;
            result.removed += removed;
        }
    }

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
    allow_revision: bool,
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
    if allow_revision && let Some(name) = start_ref {
        ensure!(
            !from_remote && start_remote.is_none(),
            "Select a local revision or a remote branch."
        );
        // Accept literal refs and abbreviated object IDs, never a revision
        // expression or an option. Resolve once so the worktree is pinned to
        // this commit, even if the branch moves before git worktree add.
        ensure!(
            !name.starts_with('-')
                && !name.is_empty()
                && git(&["check-ref-format", &format!("refs/heads/{name}")]).is_ok(),
            "Enter a literal branch, tag or commit."
        );
        let mut candidates = if name.starts_with("refs/") {
            ensure!(
                ["refs/heads/", "refs/tags/", "refs/remotes/"]
                    .iter()
                    .any(|p| name.starts_with(p)),
                "Enter a branch or tag ref."
            );
            vec![name.to_owned()]
        } else {
            vec![
                format!("refs/heads/{name}"),
                format!("refs/tags/{name}"),
                format!("refs/remotes/{name}"),
            ]
        };
        if (4..=64).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_hexdigit()) {
            candidates.push(name.to_owned());
        }
        for candidate in candidates {
            if let Ok(commit) = git(&[
                "rev-parse",
                "--verify",
                "--quiet",
                "--end-of-options",
                &format!("{candidate}^{{commit}}"),
            ]) {
                return Ok(commit.trim().to_owned());
            }
        }
        anyhow::bail!("Cannot find a branch, tag or commit named {name}.");
    }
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
    let local = git(&["rev-parse", "--verify", &revision]).map_err(|error| match start_ref {
        Some(name) => {
            anyhow::anyhow!("Cannot find the starting branch {name}. Choose a base branch again.")
        }
        None => error.context("Make an initial commit before creating a worktree"),
    })?;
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

pub(super) fn worktree_directory(home: &Path, directory: &str) -> Result<PathBuf> {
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
                branch: format!("g3/task-{}", Id::new_v4().simple()),
                allow_revision: false,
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

// Choose the file before opening it. An invalid or inaccessible g3.json
// must not silently activate scripts from an older configuration.
pub(super) fn project_config(root: &Path) -> &'static str {
    if root
        .join("g3.json")
        .symlink_metadata()
        .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
    {
        "t3.json"
    } else {
        "g3.json"
    }
}

pub(super) fn project_defaults(root: &Path) -> crate::protocol::ProjectFileDefaults {
    use crate::protocol::{ProjectFileDefaults, Submodules};
    let config = project_config(root);
    const LIMIT: u64 = 1_048_576;
    let read = || -> Option<serde_json::Value> {
        let mut options = fs::File::options();
        options.read(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_NONBLOCK);
        }
        let file = options.open(root.join(config)).ok()?;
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
        legacy_config: config == "t3.json",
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
            allow_revision,
            base_branch,
            start_ref,
            start_remote,
            ..
        } => (
            worktree_directory(home, directory)?,
            WorktreeRequest::folder(root, branch),
            {
                let mut resolve = || {
                    worktree_base(
                        root,
                        base_branch,
                        *from_remote,
                        *allow_revision,
                        start_ref.as_deref(),
                        start_remote.as_deref(),
                        &mut fetched,
                    )
                };
                if let Some(base) = progress.as_ref().and_then(|job| job.batch_base.as_ref()) {
                    base.get_or_init(|| resolve().map_err(|e| format!("{e:#}")))
                        .clone()
                        .map_err(anyhow::Error::msg)?
                } else {
                    resolve()?
                }
            },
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
        // A post-checkout hook can still be running after Git registered
        // the new worktree. Preserve the checkout (including hook edits)
        // and let the normal owner registration make it recoverable.
        if path.join(".git").is_file()
            && linked_checkout(&path).is_some_and(|(_, name)| name == branch.as_str())
        {
            invalidate_repo_cache(root);
            return Ok(R::WorktreeWarning(
                path,
                format!(
                    "Checkout hook did not finish. It will not rerun on the next send. {error:#}"
                ),
            ));
        }
        let _ = fs::remove_dir(&path);
        // Git may have created the ref before a cancelled checkout. Only
        // discard an unclaimed, server-generated temporary name that is
        // still at the exact commit we asked Git to check out.
        if !path.exists()
            && progress.as_ref().is_some_and(|job| {
                job.cancelled.is_cancelled() && job.temporary_branch.as_ref() == Some(branch)
            })
            && matches!(base.len(), 40 | 64)
            && base.bytes().all(|c| c.is_ascii_hexdigit())
        {
            STOP.sync_scope(CancellationToken::new(), || {
                if git(&["worktree", "list", "--porcelain", "-z"]).is_ok_and(|list| {
                    !list
                        .split('\0')
                        .any(|line| line.strip_prefix("branch ") == Some(&reference))
                }) {
                    let _ = git(&[
                        "-c",
                        "core.hooksPath=/dev/null",
                        "update-ref",
                        "--no-deref",
                        "-d",
                        &reference,
                        &base,
                    ]);
                }
            });
        }
        return Err(error);
    }
    invalidate_repo_cache(root);
    if let Some(job) = &mut progress {
        job.details.path = Some(path.clone());
        job.complete(None);
        if job.check().is_err() {
            return Ok(R::Worktree(path));
        }
    }
    let submodules = match request {
        WorktreeRequest::Create { submodules, .. } => submodules,
        _ => crate::Submodules::Skip,
    };
    match init_submodules(root, &path, submodules) {
        Ok(updated) => {
            if let Some(job) = progress {
                job.complete((!updated).then_some("skipped"));
            }
        }
        Err(err) => {
            // The checkout already exists and must stay attached to the thread.
            return Ok(R::WorktreeWarning(path, err.to_string()));
        }
    }
    Ok(R::Worktree(path))
}

pub(super) fn init_submodules(root: &Path, path: &Path, mode: crate::Submodules) -> Result<bool> {
    use crate::Submodules;
    if mode == Submodules::Skip || !path.join(".gitmodules").is_file() {
        return Ok(false);
    }
    let mode = if mode == Submodules::Inherit {
        project_defaults(root)
            .submodules
            .unwrap_or(Submodules::Recursive)
    } else {
        mode
    };
    if mode == Submodules::Skip {
        return Ok(false);
    }
    let mut args = vec!["submodule", "update", "--init"];
    if mode == Submodules::Recursive {
        args.push("--recursive");
    }
    run(path, "git", &args)?;
    Ok(true)
}

pub(super) fn missing_folder(path: &Path) -> Result<bool> {
    match fs::metadata(path) {
        Ok(meta) => Ok(!meta.is_dir()),
        Err(e)
            if matches!(
                e.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
            ) =>
        {
            Ok(true)
        }
        Err(e) => Err(e).with_context(|| format!("Cannot check {}", path.display())),
    }
}

pub fn execute(root: &Path, home: &Path, action: A) -> Result<R> {
    if matches!(action, A::Status) && missing_folder(root)? {
        return Ok(R::Status(GitStatus {
            missing: true,
            ..Default::default()
        }));
    }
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
                let Ok((_, text)) = read_text(&cwd, path) else {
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
            let mut paths = if let A::Files(query) = action {
                let needle = query.to_lowercase();
                search::explorer_entries(&cwd, &needle, 10000)
            } else {
                search::walk(&cwd)
                    .filter_map(Result::ok)
                    .filter_map(|e| {
                        let kind = e.file_type()?;
                        if e.path() == cwd || !(kind.is_file() || kind.is_dir()) {
                            return None;
                        }
                        let path = e.path().strip_prefix(&cwd).ok()?;
                        Some((path.to_path_buf(), kind.is_dir()))
                    })
                    .take(10000)
                    .collect::<Vec<_>>()
            };
            if recent {
                let files = paths.into_iter().filter(|(_, dir)| !dir).map(|(path, _)| {
                    let meta = fs::symlink_metadata(cwd.join(&path)).ok();
                    search::File::new(path, meta.as_ref())
                });
                return Ok(R::RecentFiles(search::picker_files(&cwd, files)));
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
            invalidate_repo_cache(&cwd);
            Ok(R::Saved(path, hash))
        }
        A::Status => {
            let gate = status_gate(&cwd);
            let _refresh = gate.lock().unwrap_or_else(|e| e.into_inner());
            let key = RepoCacheKey::Status(cwd.clone());
            let cache_ctx = match cache_lookup(&key, &cwd) {
                Some((_, _, _, Some(cached))) => return Ok(cached),
                Some((dirs, stamp, rev, None)) => Some((dirs, stamp, rev)),
                None => None,
            };
            let raw = status(&cwd);
            let ok = raw.is_ok();
            let result = raw.unwrap_or_default();
            if ok && let Some((dirs, stamp, rev)) = cache_ctx {
                let paths: Vec<PathBuf> = result.changes.iter().map(|c| c.path.clone()).collect();
                let watched = build_watched_stamps(&cwd, &paths, std::iter::empty());
                cache_store(
                    key,
                    &cwd,
                    &dirs,
                    stamp,
                    rev,
                    watched,
                    Duration::from_secs(15),
                    R::Status(result.clone()),
                );
            }
            Ok(R::Status(result))
        }
        A::BranchSummary {
            base,
            ignore_space,
            untracked,
        } => {
            let key =
                RepoCacheKey::BranchSummary(cwd.clone(), base.clone(), ignore_space, untracked);
            let cache_ctx = match cache_lookup(&key, &cwd) {
                Some((_, _, _, Some(cached))) => return Ok(cached),
                Some((dirs, stamp, rev, None)) => Some((dirs, stamp, rev)),
                None => None,
            };
            let raw = comparison::summary(&cwd, base.as_deref(), ignore_space, untracked);
            let ok = raw.is_ok();
            let result = R::BranchSummary(raw.ok());
            if ok && let Some((dirs, stamp, rev)) = cache_ctx {
                let extra = base
                    .as_deref()
                    .map(|b| ref_watch_paths(&dirs, b))
                    .unwrap_or_default();
                let watched = build_watched_stamps(&cwd, &[], extra);
                cache_store(
                    key,
                    &cwd,
                    &dirs,
                    stamp,
                    rev,
                    watched,
                    Duration::from_secs(15),
                    result.clone(),
                );
            }
            Ok(result)
        }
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
        A::ChangePull { url, head, action } => {
            let res = pull_requests::change(&cwd, &url, &head, action);
            invalidate_repo_cache(&cwd);
            res
        }
        A::Compare(..) | A::Diff(None) | A::DiffIgnoringSpace(None) | A::Uncommitted(_) => {
            let (selected, uncommitted, ignore_space) = match action {
                A::Compare(branch, ignore_space) => (Some(branch), false, ignore_space),
                A::Diff(None) => (None, false, false),
                A::DiffIgnoringSpace(None) => (None, false, true),
                A::Uncommitted(ignore_space) => (None, true, ignore_space),
                _ => unreachable!(),
            };
            let key =
                RepoCacheKey::Compare(cwd.clone(), selected.clone(), uncommitted, ignore_space);
            let cache_ctx = match cache_lookup(&key, &cwd) {
                Some((_, _, _, Some(cached))) => return Ok(cached),
                Some((dirs, stamp, rev, None)) => Some((dirs, stamp, rev)),
                None => None,
            };
            let result = comparison::review(&cwd, selected.as_deref(), uncommitted, ignore_space)?;
            if let Some((dirs, stamp, rev)) = cache_ctx {
                let extra = selected
                    .as_deref()
                    .map(|b| ref_watch_paths(&dirs, b))
                    .unwrap_or_default();
                let watched = build_watched_stamps(&cwd, &[], extra);
                cache_store(
                    key,
                    &cwd,
                    &dirs,
                    stamp,
                    rev,
                    watched,
                    Duration::from_secs(15),
                    result.clone(),
                );
            }
            Ok(result)
        }
        A::ComparisonRefs => {
            let key = RepoCacheKey::ComparisonRefs(cwd.clone());
            let cache_ctx = match cache_lookup(&key, &cwd) {
                Some((_, _, _, Some(cached))) => return Ok(cached),
                Some((dirs, stamp, rev, None)) => Some((dirs, stamp, rev)),
                None => None,
            };
            let result = comparison::choices(&cwd)?;
            if let Some((dirs, stamp, rev)) = cache_ctx {
                cache_store(
                    key,
                    &cwd,
                    &dirs,
                    stamp,
                    rev,
                    Vec::new(),
                    Duration::from_secs(15),
                    result.clone(),
                );
            }
            Ok(result)
        }
        A::CommitList | A::CommitsSince(_) => {
            let branch = match action {
                A::CommitsSince(b) => Some(b),
                _ => None,
            };
            let key = RepoCacheKey::CommitList(cwd.clone(), branch.clone());
            let cache_ctx = match cache_lookup(&key, &cwd) {
                Some((_, _, _, Some(cached))) => return Ok(cached),
                Some((dirs, stamp, rev, None)) => Some((dirs, stamp, rev)),
                None => None,
            };
            let result = comparison::commits(&cwd, branch.as_deref())?;
            if let Some((dirs, stamp, rev)) = cache_ctx {
                let extra = branch
                    .as_deref()
                    .map(|b| ref_watch_paths(&dirs, b))
                    .unwrap_or_default();
                let watched = build_watched_stamps(&cwd, &[], extra);
                cache_store(
                    key,
                    &cwd,
                    &dirs,
                    stamp,
                    rev,
                    watched,
                    Duration::from_secs(15),
                    result.clone(),
                );
            }
            Ok(result)
        }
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
            let (path_buf, side, ignore_space) = match action {
                A::Diff(Some(p)) => (p, None, false),
                A::DiffIgnoringSpace(Some(p)) => (p, None, true),
                A::Review {
                    path,
                    staged,
                    ignore_space,
                } => (path, Some(staged), ignore_space),
                _ => unreachable!(),
            };
            let key = RepoCacheKey::Review(cwd.clone(), path_buf.clone(), side, ignore_space);
            let cache_ctx = match cache_lookup(&key, &cwd) {
                Some((_, _, _, Some(cached))) => return Ok(cached),
                Some((dirs, stamp, rev, None)) => Some((dirs, stamp, rev)),
                None => None,
            };
            let target = relative(&path_buf)?;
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
                    change.status != "??" && !change.status.contains(' ') && path_buf == change.path
                });
            let review = |args: &[&str]| if mixed { git(args) } else { patch(&cwd, args) };
            let staged = if side == Some(false) {
                String::new()
            } else {
                review(&staged_args)?
            };
            let result = if side == Some(true) {
                R::Diff(format!("Staged for commit\n\n{staged}"))
            } else {
                let mut diff = review(&args)?;
                for change in changes {
                    if change.status != "??" || path_buf != change.path {
                        continue;
                    }
                    if diff.len() > 2_000_000 {
                        diff.push_str("\nDiff truncated\n");
                        break;
                    }
                    diff.push_str(&format!("\n+++ b/{}\n", change.path.display()));
                    if let Ok((_, text)) = read_text(&cwd, &change.path) {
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
                R::Diff(diff)
            };
            if let Some((dirs, stamp, rev)) = cache_ctx {
                let watched =
                    build_watched_stamps(&cwd, std::slice::from_ref(&path_buf), std::iter::empty());
                cache_store(
                    key,
                    &cwd,
                    &dirs,
                    stamp,
                    rev,
                    watched,
                    Duration::from_secs(15),
                    result.clone(),
                );
            }
            Ok(result)
        }
        A::Branches => {
            let key = RepoCacheKey::Branches(cwd.clone());
            let cache_ctx = match cache_lookup(&key, &cwd) {
                Some((_, _, _, Some(cached))) => return Ok(cached),
                Some((dirs, stamp, rev, None)) => Some((dirs, stamp, rev)),
                None => None,
            };
            let result = R::Branches(branches::list(&cwd)?);
            if let Some((dirs, stamp, rev)) = cache_ctx {
                let watched = build_watched_stamps(&cwd, &[], [dirs.common_dir.join("worktrees")]);
                cache_store(
                    key,
                    &cwd,
                    &dirs,
                    stamp,
                    rev,
                    watched,
                    Duration::from_secs(15),
                    result.clone(),
                );
            }
            Ok(result)
        }
        A::SwitchRemote(branch) => {
            let res = branches::switch_remote(&cwd, &branch);
            invalidate_repo_cache(&cwd);
            res?;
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
            let res = git(&["switch", "--", &branch]);
            invalidate_repo_cache(&cwd);
            res?;
            Ok(R::Status(status(&cwd)?))
        }
        A::Branch(branch) => {
            ensure!(
                git(&["check-ref-format", "--branch", &branch])?.trim_end() == branch,
                "Enter a literal branch name"
            );
            let res = git(&["switch", "-c", &branch]);
            invalidate_repo_cache(&cwd);
            res?;
            Ok(R::Status(status(&cwd)?))
        }
        A::Worktree(request) => create_worktree(root, home, request, None),
        A::CommitChanges {
            branch,
            files,
            message,
            feature,
            generated_revision,
        } => {
            let res = commit::changes(&cwd, branch, files, message, feature, generated_revision);
            invalidate_repo_cache(&cwd);
            res
        }
        A::Commit(message) => {
            ensure!(
                git(&["rev-parse", "--show-prefix"])?.trim().is_empty(),
                "Open the repository root before committing all staged changes"
            );
            ensure!(!message.trim().is_empty(), "Enter a commit message");
            let res = git(&["commit", "-m", &message]);
            invalidate_repo_cache(&cwd);
            Ok(output("Commit", res?))
        }
        A::Stage(path) => {
            let res = git(&["add", "--", relative(&path)?]);
            invalidate_repo_cache(&cwd);
            res?;
            Ok(R::Status(status(&cwd)?))
        }
        A::Unstage(path) => {
            let res = git(&["reset", "--", relative(&path)?]);
            invalidate_repo_cache(&cwd);
            res?;
            Ok(R::Status(status(&cwd)?))
        }
        A::History => Ok(output(
            "Commit history",
            git(&["log", "-100", "--format=%h  %s  ·  %ar"])?,
        )),
        A::Push => {
            let res = git(&["push", "-u", "origin", "HEAD"]);
            invalidate_repo_cache(&cwd);
            Ok(output("Push", res?))
        }
        A::PushReviewed(target) => {
            let res = branches::push_reviewed(root, target);
            invalidate_repo_cache(&cwd);
            Ok(output("Push", res?))
        }
        A::Publish(plan) => {
            let res = publish::github(&cwd, home, plan);
            invalidate_repo_cache(&cwd);
            res
        }
        A::Pull => {
            let res = git(&["pull", "--ff-only"]);
            invalidate_repo_cache(&cwd);
            Ok(output("Pull", res?))
        }
        A::Init => {
            let res = git(&["init"]);
            invalidate_repo_cache(&cwd);
            res?;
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
            invalidate_repo_cache(&cwd);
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
            let file = Path::new(project_config(&cwd));
            if cwd.join(file).is_file() {
                let config: serde_json::Value = serde_json::from_str(&read_text(&cwd, file)?.1)?;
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
    let value = value.trim();
    if value == "~" {
        return dirs::home_dir().context("Home directory unavailable");
    }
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

fn is_file_url(source: &str) -> bool {
    source
        .get(..7)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("file://"))
}

pub(crate) fn local_clone_path(source: &str) -> bool {
    let source = source.trim();
    source.starts_with('/') || source.starts_with("~/") || is_file_url(source)
}

fn parse_local_clone_source(source: &str) -> Result<PathBuf> {
    let source = source.trim();
    if is_file_url(source) {
        ensure!(
            !source.chars().any(char::is_control) && !source.contains("::"),
            "Enter a valid file:// Git repository URL"
        );
        let url =
            reqwest::Url::parse(source).context("Enter a valid file:// Git repository URL")?;
        ensure!(
            url.scheme() == "file" && url.query().is_none() && url.fragment().is_none(),
            "Enter a valid file:// Git repository URL"
        );
        let path = url
            .to_file_path()
            .map_err(|()| anyhow::anyhow!("Enter a valid file:// Git repository URL"))?;
        return path
            .canonicalize()
            .context("Cannot open the source repository");
    }
    project_path(source)?
        .canonicalize()
        .context("Cannot open the source repository")
}

fn missing_ancestors(start: &Path) -> Vec<PathBuf> {
    let mut created = Vec::new();
    let mut current = start;
    while !current.exists() {
        created.push(current.to_path_buf());
        match current.parent() {
            Some(parent) if parent != current => current = parent,
            _ => break,
        }
    }
    created
}

fn remove_empty_dirs(dirs: &[PathBuf]) {
    for dir in dirs {
        if fs::remove_dir(dir).is_err() {
            break;
        }
    }
}

pub fn open_project_folder(value: &str, create: bool, origin: Option<&str>) -> Result<PathBuf> {
    let path = project_path(value)?;
    let origin = origin.map(str::trim);
    // Resolve a local source on the machine that owns the checkout, before
    // creating anything. Do not pass arbitrary Git transports to clone.
    let local = match origin {
        Some(source) if local_clone_path(source) => {
            let source = parse_local_clone_source(source)?;
            ensure!(source.is_dir(), "Choose a local Git repository");
            Some(source)
        }
        Some(url) => {
            validate_clone_url(url)?;
            None
        }
        None => None,
    };
    let existed = match fs::metadata(&path) {
        Ok(meta) => {
            ensure!(
                meta.is_dir(),
                "Path already exists and is not a directory: {}",
                path.display()
            );
            true
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            if fs::symlink_metadata(&path).is_ok() {
                bail!(
                    "Path already exists and is not a directory: {}",
                    path.display()
                );
            }
            false
        }
        Err(error) => {
            return Err(error).with_context(|| format!("Cannot access folder {}", path.display()));
        }
    };
    if !existed {
        ensure!(create, "Folder does not exist: {}", path.display());
        if let Some(url) = origin {
            if let (Some(parent), Some(name)) =
                (path.parent(), path.file_name().and_then(|n| n.to_str()))
            {
                let created_parents = missing_ancestors(parent);
                fs::create_dir_all(parent).map_err(|error| {
                    anyhow::anyhow!("Failed to create folder {}: {error}", path.display())
                })?;
                let cloned = if let Some(source) = local {
                    let source = source.to_str().context("Invalid repository path")?;
                    run(parent, "git", &["clone", "--no-local", "--", source, name])
                } else {
                    run(parent, "git", &["clone", "--", url, name])
                };
                if let Err(error) = cloned {
                    let _ = fs::remove_dir(&path);
                    remove_empty_dirs(&created_parents);
                    return Err(error);
                }
                return Ok(path);
            }
            let created_dirs = missing_ancestors(&path);
            fs::create_dir_all(&path).map_err(|error| {
                anyhow::anyhow!("Failed to create folder {}: {error}", path.display())
            })?;
            let cloned = if let Some(source) = local {
                let source = source.to_str().context("Invalid repository path")?;
                run(&path, "git", &["clone", "--no-local", "--", source, "."])
            } else {
                run(&path, "git", &["clone", "--", url, "."])
            };
            if let Err(error) = cloned {
                remove_empty_dirs(&created_dirs);
                return Err(error);
            }
            return Ok(path);
        }
        fs::create_dir_all(&path).map_err(|error| {
            anyhow::anyhow!("Failed to create folder {}: {error}", path.display())
        })?;
        return Ok(path);
    }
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
    let url = url.trim();
    ensure!(
        (url.starts_with("https://")
            || url.starts_with("http://")
            || url.starts_with("git@")
            || url.starts_with("ssh://"))
            && !url.chars().any(|c| c.is_whitespace() || c.is_control())
            && !url.contains("::"),
        "Enter an HTTPS, HTTP, SSH, file://, or local Git repository path"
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
