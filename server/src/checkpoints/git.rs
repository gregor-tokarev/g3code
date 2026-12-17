//! A Git checkout already has an immutable baseline for all its clean files.
//! Keep just the dirty paths in memory and read missing originals by blob id.
use super::*;
use std::collections::BTreeSet;
use tokio::io::AsyncWriteExt;

type Paths = BTreeSet<PathBuf>;
pub(super) struct Checkout {
    head: String,
    captured: i64,
    dirty: Paths,
}

fn command(root: &Path) -> Command {
    let mut git = Command::new("git");
    git.current_dir(root)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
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
        let head = git(root, &["rev-parse", "--verify", "HEAD^{commit}"])
            .await?
            .trim()
            .to_owned();
        let diff = [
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
            captured,
            dirty,
        })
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
            if size > MAX_PATCH as usize {
                continue;
            }
            budget = budget.checked_sub(size)?;
            requests.push_str(oid);
            requests.push('\n');
            wanted.push((path, size));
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
        for (path, size) in wanted {
            let n = data.iter().position(|b| *b == b'\n')?;
            let header = std::str::from_utf8(&data[..n]).ok()?;
            if !header.ends_with(&format!(" blob {size}")) {
                return None;
            }
            let bytes = data.get(n + 1..n + 1 + size)?;
            if is_text(bytes) {
                originals.insert(path.to_owned(), bytes.to_vec());
            }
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
