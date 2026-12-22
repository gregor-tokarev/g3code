//! Reuse Git blobs for clean paths unless a checkout conversion could have
//! changed their bytes. Read dirty and converted files directly from disk.
use super::*;
use std::collections::BTreeSet;
use tokio::io::AsyncWriteExt;

type Paths = BTreeSet<PathBuf>;
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Checkout {
    head: String,
    #[serde(default)]
    pub(super) branch: Option<String>,
    captured: i64,
    dirty: Paths,
}

fn command(root: &Path) -> Command {
    let mut git = Command::new("git");
    crate::workspace::clear_checkout_env(&mut git);
    git.current_dir(root)
        .env_remove("G3_TOKEN")
        .env_remove("G3_READ_TOKEN")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .args([
            "--no-optional-locks",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "log.showSignature=false",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    git
}

async fn read(root: &Path, args: &[&str], input: &[u8], limit: usize) -> Option<Vec<u8>> {
    let mut git = command(root);
    if !input.is_empty() {
        git.stdin(Stdio::piped());
    }
    let mut child = git.args(args).spawn().ok()?;
    let mut output = Vec::new();
    let mut stdout = child.stdout.take()?.take(limit as u64 + 1);
    let send = async {
        if let Some(mut pipe) = child.stdin.take() {
            pipe.write_all(input).await?;
        }
        std::io::Result::Ok(())
    };
    tokio::try_join!(send, stdout.read_to_end(&mut output)).ok()?;
    (output.len() <= limit && child.wait().await.ok()?.success()).then_some(output)
}

async fn git(root: &Path, args: &[&str]) -> Option<String> {
    String::from_utf8(read(root, args, b"", 8 * 1024 * 1024).await?).ok()
}

fn paths(text: &str) -> impl Iterator<Item = PathBuf> + '_ {
    text.split_terminator('\0')
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
}

impl Checkout {
    pub(super) async fn capture(root: &Path) -> Option<Self> {
        let captured = crate::protocol::now();
        let branch = crate::workspace::linked_checkout(root).map(|(_, branch)| branch);
        let head = git(root, &["rev-parse", "--verify", "HEAD^{commit}"])
            .await?
            .trim()
            .to_owned();
        let diff = [
            #[cfg(unix)]
            "-c",
            #[cfg(unix)]
            "core.fileMode=true",
            "diff",
            "--name-only",
            "-z",
            "--no-renames",
            "--relative",
            "--no-ext-diff",
            "--no-textconv",
            "--ignore-submodules=all",
            &head,
            "--",
            ".",
        ];
        let (tracked, other) = tokio::join!(
            git(root, &diff),
            git(
                root,
                &[
                    "ls-files",
                    "-z",
                    "--others",
                    "--exclude-standard",
                    "--",
                    "."
                ]
            )
        );
        let dirty = paths(&tracked?).chain(paths(&other?)).collect();
        Some(Self {
            head,
            branch,
            captured,
            dirty,
        })
    }

    // A clean Git status does not guarantee that a blob contains the bytes
    // on disk. Never run a smudge filter while constructing a checkpoint.
    pub(super) async fn include_converted(&mut self, root: &Path) -> Option<()> {
        let (tracked, autocrlf) = tokio::join!(
            git(root, &["ls-files", "-z", "--cached", "--", "."]),
            git(
                root,
                &["config", "--default", "false", "--get", "core.autocrlf"]
            )
        );
        let tracked = tracked?;
        if tracked.is_empty() {
            return Some(());
        }
        let attrs = read(
            root,
            &["check-attr", "-z", "--all", "--stdin"],
            tracked.as_bytes(),
            8 * 1024 * 1024,
        )
        .await?;
        let mut check_eol = matches!(
            autocrlf?.trim().to_ascii_lowercase().as_str(),
            "true" | "yes" | "on" | "1"
        );
        let mut fields = std::str::from_utf8(&attrs).ok()?.split_terminator('\0');
        while let Some(path) = fields.next() {
            let attr = fields.next()?;
            let value = fields.next()?;
            if matches!(attr, "filter" | "ident" | "working-tree-encoding") && value != "unset" {
                self.dirty.insert(path.into());
            } else if matches!(attr, "eol" | "crlf") && value != "unset" {
                check_eol = true;
            }
        }
        if check_eol {
            // Only snapshot files whose on-disk line endings actually diverge
            // from the Git blob (e.g. CRLF on disk vs LF in index), avoiding
            // reading every clean file in repos with `* text=auto eol=lf`.
            let endings = git(root, &["ls-files", "--eol", "-z", "--", "."]).await?;
            for item in endings.split_terminator('\0') {
                let (info, path) = item.split_once('\t')?;
                let diverges = (info.contains("i/lf")
                    && (info.contains("w/crlf") || info.contains("w/mixed")))
                    || (info.contains("i/crlf")
                        && (info.contains("w/lf") || info.contains("w/mixed")));
                if diverges {
                    self.dirty.insert(path.into());
                }
            }
        }
        Some(())
    }

    // A pull, branch change or rebase can replace thousands of clean files
    // without the agent touching them. Retain uncommitted work at either
    // end, local commits, conflict resolutions and rewritten local paths.
    pub(super) async fn candidates(&self, root: &Path, after: &Self) -> Option<Paths> {
        let mut changed: Paths = self.dirty.union(&after.dirty).cloned().collect();
        if self.head == after.head {
            return Some(changed);
        }
        let moves = git(
            root,
            &[
                "log",
                "--walk-reflogs",
                "--format=%H%x09%gs",
                &format!("--max-age={}", self.captured),
                "HEAD",
            ],
        )
        .await?;
        let created: BTreeSet<_> = moves
            .lines()
            .filter_map(|s| {
                let (oid, msg) = s.split_once('\t')?;
                let action = msg.split(':').next()?.to_ascii_lowercase();
                (!action.is_empty()
                    && !["checkout", "branch", "clone", "reset", "fetch"]
                        .contains(&action.as_str())
                    && !["(start)", "(finish)", "(abort)", "(reset)"]
                        .iter()
                        .any(|kind| action.ends_with(kind))
                    && !msg.to_ascii_lowercase().ends_with(": fast-forward"))
                .then_some(oid)
            })
            .collect();
        let recent = git(
            root,
            &[
                "rev-list",
                &format!("{}..{}", self.head, after.head),
                &format!("--max-age={}", self.captured),
            ],
        )
        .await?;
        let local: Vec<_> = recent.lines().filter(|oid| created.contains(oid)).collect();
        if !local.is_empty() {
            changed.extend(commit_paths(root, &local, true).await?);
        }
        let rewritten = format!("{}..{}", after.head, self.head);
        changed.extend(commit_paths(root, &[&rewritten], false).await?);
        Some(changed)
    }

    pub(super) fn dirty(&self) -> &Paths {
        &self.dirty
    }

    pub(super) async fn originals(&self, root: &Path, paths: &Paths) -> Option<Files> {
        if paths.is_subset(&self.dirty) {
            return Some(Files::new());
        }
        // Do not dereference symlinks, run checkout filters, or parse a
        // filename as a Git revision. ls-tree names are relative to cwd.
        let entries = git(root, &["ls-tree", "-rlz", &self.head, "--", "."]).await?;
        let mut requests = String::new();
        let mut wanted = Vec::new();
        let mut budget = MAX_BYTES;
        for item in entries.split_terminator('\0') {
            let (info, name) = item.split_once('\t')?;
            let path = Path::new(name);
            if !paths.contains(path) || self.dirty.contains(path) || !info.starts_with("100") {
                continue;
            }
            let mut fields = info.split_whitespace();
            let oid = fields.nth(2)?;
            let size = fields.next()?.parse::<usize>().ok()?;
            if !safe_relative(path) {
                return None;
            }
            let mode = if info.starts_with("100755") {
                0o755
            } else {
                0o644
            };
            budget = budget.checked_sub(size)?;
            requests.push_str(oid);
            requests.push('\n');
            wanted.push((path, size, mode));
        }
        let mut originals = Files::new();
        if wanted.is_empty() {
            return Some(originals);
        }
        let batch = read(
            root,
            &["cat-file", "--batch"],
            requests.as_bytes(),
            MAX_BYTES + 100 * wanted.len(),
        )
        .await?;
        let mut data = batch.as_slice();
        for (path, size, mode) in wanted {
            let n = data.iter().position(|b| *b == b'\n')?;
            let header = std::str::from_utf8(&data[..n]).ok()?;
            if !header.ends_with(&format!(" blob {size}")) {
                return None;
            }
            let bytes = data.get(n + 1..n + 1 + size)?;
            originals.insert(
                path.to_owned(),
                FileState {
                    bytes: bytes.to_vec(),
                    mode,
                },
            );
            data = data.get(n + size + 2..)?;
        }
        Some(originals)
    }
}

async fn commit_paths(root: &Path, revisions: &[&str], exact: bool) -> Option<Paths> {
    for merges in ["--diff-merges=remerge", "--cc"] {
        let mut args = vec![
            "log",
            "--format=",
            "--no-ext-diff",
            "--no-renames",
            "--relative",
            "--name-only",
            "-z",
            merges,
        ];
        if exact {
            args.push("--no-walk=unsorted");
        }
        args.extend_from_slice(revisions);
        args.extend(["--", "."]);
        if let Some(text) = git(root, &args).await {
            return Some(paths(&text).collect());
        }
    }
    None
}
