//! The sender works against a private index and object directory. A move
//! never pushes, fetches, overwrites a ref or checks out in an existing tree.
use super::*;
use std::{fs, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
};

#[derive(Serialize, Deserialize)]
pub(super) struct Trees {
    tip: String,
    staged: String,
    working: String,
    branch: String,
}

struct Repo<'a> {
    root: &'a Path,
    index: Option<PathBuf>,
    objects: Option<(PathBuf, PathBuf)>,
    receiving: bool,
}

fn oid(value: &str) -> bool {
    matches!(value.len(), 40 | 64) && value.bytes().all(|c| c.is_ascii_hexdigit())
}

impl<'a> Repo<'a> {
    fn at(root: &'a Path) -> Self {
        Self {
            root,
            index: None,
            objects: None,
            receiving: true,
        }
    }

    fn run(&self, args: &[&str], input: &[u8], limit: usize) -> Result<Vec<u8>> {
        let mut cmd = Command::new("git");
        for (key, _) in std::env::vars_os() {
            if key.to_string_lossy().starts_with("GIT_") {
                cmd.env_remove(key);
            }
        }
        cmd.current_dir(self.root)
            .env_remove("G3_TOKEN")
            .env_remove("G3_READ_TOKEN")
            .env("GIT_NO_LAZY_FETCH", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("LC_ALL", "C")
            .env("GIT_LFS_SKIP_SMUDGE", "1")
            .env("GIT_LITERAL_PATHSPECS", "1")
            .args(["--no-optional-locks", "--no-replace-objects"]);
        if self.receiving {
            cmd.env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_CONFIG_GLOBAL", "/dev/null");
        }
        for config in [
            "core.hooksPath=/dev/null",
            "core.fsmonitor=false",
            "core.splitIndex=false",
            "core.untrackedCache=false",
            "core.preloadIndex=false",
            "core.useBuiltinFSMonitor=false",
            "core.protectHFS=true",
            "core.protectNTFS=true",
            "protocol.allow=never",
            "submodule.recurse=false",
            "hook.post-checkout.enabled=false",
            "hook.reference-transaction.enabled=false",
            "hook.post-index-change.enabled=false",
            "gc.auto=0",
            "maintenance.auto=false",
        ] {
            cmd.args(["-c", config]);
        }
        if let Some(index) = &self.index {
            cmd.env("GIT_INDEX_FILE", index);
        }
        if let Some((objects, alternate)) = &self.objects {
            cmd.env("GIT_OBJECT_DIRECTORY", objects)
                .env("GIT_ALTERNATE_OBJECT_DIRECTORIES", alternate);
        }
        let mut child = cmd
            .args(args)
            .kill_on_drop(true)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .context("Cannot start Git.")?;
        let mut stdout = child.stdout.take().unwrap().take(limit as u64 + 1);
        let mut stderr = child.stderr.take().unwrap().take(16384);
        let mut stdin = child.stdin.take().unwrap();
        let operation = async {
            let send = async move { stdin.write_all(input).await };
            let output = async move {
                let mut out = Vec::new();
                stdout.read_to_end(&mut out).await?;
                ensure!(
                    out.len() <= limit,
                    "The move is too large. Push the branch or reduce the number of files."
                );
                Ok::<_, anyhow::Error>(out)
            };
            let diagnostics = async move {
                let mut err = Vec::new();
                stderr.read_to_end(&mut err).await?;
                ensure!(
                    err.len() < 16384,
                    "Too many Git diagnostics. Check this repository."
                );
                Ok::<_, anyhow::Error>(err)
            };
            let (out, err, written) =
                tokio::try_join!(output, diagnostics, async { Ok(send.await) })?;
            let status = child.wait().await?;
            ensure!(
                status.success(),
                "Git {} failed. {}",
                args[0],
                String::from_utf8_lossy(&err).trim()
            );
            written?;
            Ok(out)
        };
        tokio::runtime::Handle::current()
            .block_on(async { tokio::time::timeout(Duration::from_secs(75), operation).await })
            .context("Git timed out while preparing the move.")?
    }

    fn text(&self, args: &[&str]) -> Result<String> {
        Ok(String::from_utf8(self.run(args, &[], 1024 * 1024)?)?
            .trim_end_matches(['\n', '\r'])
            .to_owned())
    }

    fn ensure_safe_config(&self) -> Result<()> {
        let names = self.text(&["config", "--null", "--name-only", "--list"])?;
        ensure!(
            !names.split('\0').any(|name| {
                let name = name.to_ascii_lowercase();
                name.starts_with("hook.") && name.ends_with(".command")
                    || self.receiving
                        && name.starts_with("filter.")
                        && (name.ends_with(".process") || name.ends_with(".smudge"))
            }),
            "This repository has command hooks or checkout filters that cannot run during a move."
        );
        Ok(())
    }

    fn tree_size(&self, tree: &str) -> Result<()> {
        let listing = self.run(&["ls-tree", "-rlz", tree], &[], 24 * 1024 * 1024)?;
        let mut bytes = 0u64;
        for row in listing.split(|&c| c == 0).filter(|r| !r.is_empty()) {
            let meta = row.split(|&c| c == b'\t').next().unwrap();
            let fields = std::str::from_utf8(meta)?
                .split_ascii_whitespace()
                .collect::<Vec<_>>();
            ensure!(
                matches!(fields.as_slice(), ["100644" | "100755", "blob", _, _]),
                "Moves do not support submodules or symbolic links in this checkout."
            );
            bytes = bytes.saturating_add(fields[3].parse::<u64>()?);
            ensure!(
                bytes <= 1024 * 1024 * 1024,
                "The expanded checkout is larger than 1 GiB."
            );
        }
        Ok(())
    }
}

pub(super) fn head(root: &Path) -> Result<String> {
    let repo = Repo::at(root);
    ensure!(
        root.canonicalize()? == root
            && root.join(".git").try_exists()?
            && Path::new(&repo.text(&["rev-parse", "--show-toplevel"])?) == root,
        "Choose a project at the root of a Git repository."
    );
    let head = repo
        .text(&["rev-parse", "--verify", "HEAD^{commit}"])
        .context("This repository needs a commit before the thread can move.")?;
    ensure!(oid(&head), "Invalid Git commit.");
    Ok(head)
}

pub(super) fn pack(root: &Path, remote: &str) -> Result<(Trees, Vec<u8>)> {
    let tip = head(root)?;
    ensure!(
        oid(remote) && remote.len() == tip.len(),
        "The repositories use different Git object formats."
    );
    let temp = tempfile::tempdir()?;
    let mut repo = Repo::at(root);
    // Honor the sender's global Git excludes. Never run a clean filter on
    // what may be an untracked file, or silently drop a conflicted entry.
    repo.receiving = false;
    repo.ensure_safe_config()?;
    let branch = repo.text(&["branch", "--show-current"])?;
    let common = repo.text(&[
        "rev-parse",
        "--path-format=absolute",
        "--git-path",
        "objects",
    ])?;
    ensure!(
        !common.contains(':'),
        "This repository path cannot be used as a Git object directory."
    );
    let actual = PathBuf::from(repo.text(&[
        "rev-parse",
        "--path-format=absolute",
        "--git-path",
        "index",
    ])?);
    let index = temp.path().join("index");
    if actual.try_exists()? {
        fs::copy(&actual, &index)?;
    }
    let objects = temp.path().join("objects");
    fs::create_dir(&objects)?;
    repo.objects = Some((objects, common.into()));
    repo.index = Some(index);
    ensure!(
        repo.text(&["ls-files", "--unmerged"])?.is_empty(),
        "Resolve Git conflicts before moving this thread."
    );
    let files = repo.run(
        &[
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
        ],
        &[],
        16 * 1024 * 1024,
    )?;
    let attrs = repo.run(
        &["check-attr", "-z", "--stdin", "filter"],
        &files,
        32 * 1024 * 1024,
    )?;
    ensure!(
        attrs
            .split(|&b| b == 0)
            .skip(2)
            .step_by(3)
            .all(|v| v == b"unspecified" || v == b"unset"),
        "This checkout uses Git LFS or a file filter. Move a checkout without filtered files."
    );
    ensure!(
        !repo
            .run(&["ls-files", "-v", "-z"], &[], 16 * 1024 * 1024)?
            .split(|&b| b == 0)
            .any(|record| record
                .first()
                .is_some_and(|b| *b == b'S' || b.is_ascii_lowercase())),
        "Turn off sparse checkout or assume-unchanged flags before moving."
    );
    let staged = repo.text(&["write-tree"])?;
    repo.tree_size(&staged)?;
    // Re-reading the tree drops the copied index's stat cache, including
    // racy timestamps. The user's index is never refreshed or replaced.
    repo.index = Some(temp.path().join("working"));
    repo.text(&["read-tree", &staged])?;
    repo.text(&["add", "--all", "--", "."])?;
    let working = repo.text(&["write-tree"])?;
    if working != staged {
        repo.tree_size(&working)?;
    }
    let mut revs = format!("{tip}\n{staged}\n{working}\n");
    // Only exclude a common ancestor resolved by the sender itself. Never
    // put a ref or argument supplied by the other machine in a revision list.
    if let Ok(base) = repo.text(&["merge-base", &tip, remote])
        && oid(&base)
    {
        revs.push_str(&format!("^{base}\n"));
    }
    let bytes = repo.run(
        &["pack-objects", "--revs", "--stdout", "--quiet"],
        revs.as_bytes(),
        CODE_LIMIT,
    )?;
    ensure!(
        head(root)? == tip && repo.text(&["branch", "--show-current"])? == branch,
        "The branch changed during the move. Try again."
    );
    let current = temp.path().join("latest");
    if actual.try_exists()? {
        fs::copy(&actual, &current)?;
    }
    repo.index = Some(current);
    ensure!(
        repo.text(&["write-tree"])? == staged,
        "The staged changes changed during the move. Try again."
    );
    repo.index = Some(temp.path().join("verify"));
    repo.text(&["read-tree", &staged])?;
    repo.text(&["add", "--all", "--", "."])?;
    ensure!(
        repo.text(&["write-tree"])? == working,
        "The working files changed during the move. Try again."
    );
    Ok((
        Trees {
            tip,
            working,
            staged,
            branch,
        },
        bytes,
    ))
}

pub(super) struct Checkout {
    pub repo: PathBuf,
    pub path: PathBuf,
    pub branch: Option<String>,
    tip: String,
    pub accepted: bool,
}

impl Drop for Checkout {
    fn drop(&mut self) {
        if self.accepted {
            return;
        }
        let repo = Repo::at(&self.repo);
        if let Some(path) = self.path.to_str()
            && repo
                .text(&["worktree", "remove", "--force", "--", path])
                .is_ok()
            && let Some(branch) = &self.branch
        {
            let name = format!("refs/heads/{branch}");
            if repo
                .text(&["for-each-ref", "--format=%(worktreepath)", &name])
                .is_ok_and(|s| s.is_empty())
            {
                let _ = repo.text(&["update-ref", "-d", &name, &self.tip]);
            }
        }
    }
}

pub(super) fn unpack(root: &Path, base: &Path, trees: Trees, bytes: &[u8]) -> Result<Checkout> {
    let repo = Repo::at(root);
    let head = head(root)?;
    let Trees {
        tip,
        staged,
        working,
        branch,
    } = trees;
    ensure!(
        [&tip, &staged, &working]
            .into_iter()
            .all(|s| oid(s) && s.len() == head.len()),
        "Invalid Git object name."
    );
    repo.ensure_safe_config()?;
    ensure!(
        bytes.starts_with(b"PACK") && bytes.len() <= CODE_LIMIT,
        "Invalid Git transfer."
    );
    // index-pack verifies the pack, object types, hashes and connectivity.
    // It updates no refs. Ignore any extra objects when choosing the checkout.
    repo.run(
        &[
            "index-pack",
            "--stdin",
            "--strict",
            "--max-input-size=52428800",
        ],
        bytes,
        4096,
    )?;
    ensure!(
        repo.text(&["cat-file", "-t", &tip])? == "commit",
        "Expected a Git commit."
    );
    for tree in [&working, &staged] {
        ensure!(
            repo.text(&["cat-file", "-t", tree])? == "tree",
            "Expected a Git tree."
        );
        repo.tree_size(tree)?;
    }
    fs::create_dir_all(base)?;
    ensure!(
        !base.canonicalize()?.starts_with(root),
        "Choose a worktree directory outside this repository."
    );
    let dir = tempfile::Builder::new()
        .prefix("moved-")
        .tempdir_in(base.canonicalize()?)?;
    let path = dir.path().to_str().context("Invalid worktree path.")?;
    repo.text(&[
        "worktree",
        "add",
        "--no-checkout",
        "--detach",
        "--",
        path,
        &tip,
    ])?;
    let mut checkout = Checkout {
        repo: root.to_owned(),
        path: dir.keep(),
        branch: None,
        tip,
        accepted: false,
    };
    let tree = Repo::at(&checkout.path);
    tree.ensure_safe_config()?;
    tree.text(&[
        "-c",
        "core.sparseCheckout=false",
        "read-tree",
        "--reset",
        "-u",
        &working,
    ])?;
    tree.text(&["read-tree", &staged])?;
    // Never advance another checkout's branch. If the name already exists,
    // leave the arriving checkout detached at the exact source commit.
    if !branch.is_empty()
        && branch.len() <= 240
        && !branch.starts_with('-')
        && !branch.contains(char::is_control)
        && repo
            .text(&["check-ref-format", "--branch", &branch])
            .is_ok_and(|b| b == branch)
    {
        let name = format!("refs/heads/{branch}");
        if repo
            .text(&["update-ref", "--no-deref", &name, &checkout.tip, ""])
            .is_ok()
        {
            checkout.branch = Some(branch);
            tree.text(&["symbolic-ref", "HEAD", &name])?;
        }
    }
    Ok(checkout)
}
