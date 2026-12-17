//! Turn changes are relative to the files at dispatch, never to HEAD. Keep
//! unchanged files in memory only during the run and store only the patch.
//! Neither snapshot takes the engine lock, touches the index or runs hooks.
mod git;
use std::{
    collections::BTreeMap,
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::Stdio,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{io::AsyncReadExt, process::Command};

pub struct Patch {
    pub full: String,
    pub ignore_space: Option<String>,
}

impl Patch {
    pub fn summary(&self) -> crate::protocol::TurnChanges {
        let mut summary = crate::protocol::TurnChanges::default();
        let mut hunk = false;
        for line in self.full.lines() {
            if line.starts_with("diff --git ") {
                summary.files += 1;
                hunk = false;
            } else if line.starts_with("@@ ") {
                hunk = true;
            } else if hunk && line.starts_with('+') {
                summary.added += 1;
            } else if hunk && line.starts_with('-') {
                summary.removed += 1;
            }
        }
        summary
    }
}

type Files = BTreeMap<PathBuf, Vec<u8>>;

pub struct Snapshot {
    cwd: PathBuf,
    data_dir: PathBuf,
    checkout: Option<git::Checkout>,
    files: Files,
}

const BUDGET: Duration = Duration::from_secs(2);
const MAX_BYTES: usize = 32 * 1024 * 1024;
const MAX_PATCH: u64 = 2_000_000;

fn is_text(bytes: &[u8]) -> bool {
    bytes.len() as u64 <= MAX_PATCH && !bytes.contains(&0) && std::str::from_utf8(bytes).is_ok()
}

fn read_files(cwd: &Path, data_dir: &Path, paths: impl Iterator<Item = PathBuf>) -> Option<Files> {
    let start = Instant::now();
    let mut files = Files::new();
    let mut budget = MAX_BYTES;
    for (i, rel) in paths.enumerate() {
        if start.elapsed() >= BUDGET || i > 30_000 {
            return None;
        }
        if rel
            .components()
            .any(|p| !matches!(p, std::path::Component::Normal(_)) || p.as_os_str() == ".git")
        {
            continue;
        }
        let path = cwd.join(&rel);
        if !cwd.starts_with(data_dir) && path.starts_with(data_dir) {
            continue;
        }
        let meta = match path.symlink_metadata() {
            Ok(m) => m,
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
                ) =>
            {
                continue;
            }
            Err(_) => return None,
        };
        if !meta.is_file() || meta.len() > MAX_PATCH || path.canonicalize().ok()? != path {
            continue;
        }
        let mut bytes = Vec::new();
        fs::File::open(path)
            .ok()?
            .take(MAX_PATCH + 1)
            .read_to_end(&mut bytes)
            .ok()?;
        if !is_text(&bytes) {
            continue;
        }
        budget = budget.checked_sub(bytes.len())?;
        files.insert(rel, bytes);
    }
    Some(files)
}

pub async fn capture(cwd: &Path, data_dir: &Path) -> Option<Arc<Snapshot>> {
    let cwd = cwd.to_owned();
    let data_dir = data_dir.to_owned();
    tokio::time::timeout(BUDGET, async move {
        let cwd = tokio::fs::canonicalize(cwd).await.ok()?;
        if cwd == data_dir {
            return None;
        }
        let checkout = git::Checkout::capture(&cwd).await;
        tokio::task::spawn_blocking(move || {
            let files = if let Some(repo) = &checkout {
                read_files(&cwd, &data_dir, repo.dirty().iter().cloned())?
            } else {
                scan(&cwd, &data_dir)?
            };
            Some(Arc::new(Snapshot {
                cwd,
                data_dir,
                checkout,
                files,
            }))
        })
        .await
        .ok()?
    })
    .await
    .ok()?
}

// Non-Git workspaces and repositories without a first commit.
fn scan(cwd: &Path, data_dir: &Path) -> Option<Files> {
    let start = Instant::now();
    let skip = data_dir.to_owned();
    let entries = ignore::WalkBuilder::new(cwd)
        .hidden(false)
        .follow_links(false)
        .filter_entry(move |e| e.file_name() != ".git" && e.path() != skip)
        .build();
    let mut paths = Vec::new();
    for (i, entry) in entries.enumerate() {
        if start.elapsed() >= BUDGET || i > 30_000 {
            return None;
        }
        let e = entry.ok()?;
        if e.file_type()?.is_file() {
            paths.push(e.path().strip_prefix(cwd).ok()?.to_owned());
        }
    }
    read_files(cwd, data_dir, paths.into_iter())
}

impl Snapshot {
    pub async fn finish(self: Arc<Self>) -> Option<Patch> {
        let (paths, originals) = if let Some(before) = &self.checkout {
            tokio::time::timeout(BUDGET, async {
                let after = git::Checkout::capture(&self.cwd).await?;
                let paths = before.candidates(&self.cwd, &after).await?;
                let originals = before.originals(&self.cwd, &paths).await?;
                Some((Some(paths), originals))
            })
            .await
            .ok()??
        } else {
            (None, Files::new())
        };
        let trees = tokio::task::spawn_blocking(move || {
            let mut after = match paths {
                Some(paths) => read_files(&self.cwd, &self.data_dir, paths.into_iter())?,
                None => scan(&self.cwd, &self.data_dir)?,
            };
            let trees = tempfile::tempdir().ok()?;
            let a = trees.path().join("a");
            let b = trees.path().join("b");
            fs::create_dir(&a).ok()?;
            fs::create_dir(&b).ok()?;
            let write = |path: PathBuf, bytes: &[u8]| {
                fs::create_dir_all(path.parent()?).ok()?;
                fs::write(path, bytes).ok()
            };
            for (path, old) in self.files.iter().chain(&originals) {
                if let Some(new) = after.remove(path) {
                    if &new == old {
                        continue;
                    }
                    write(b.join(path), &new)?;
                }
                write(a.join(path), old)?;
            }
            for (path, new) in after {
                write(b.join(path), &new)?;
            }
            Some(trees)
        })
        .await
        .ok()??;
        let full = patch(trees.path(), false).await?;
        let ignore_space = if full.is_empty() {
            None
        } else {
            let filtered = patch(trees.path(), true).await?;
            (filtered != full).then_some(filtered)
        };
        Some(Patch { full, ignore_space })
    }
}

async fn patch(root: &Path, ignore: bool) -> Option<String> {
    if let Some(text) = render(root, ignore, "--unified=512").await {
        return Some(text);
    }
    render(root, ignore, "--unified=3").await
}

async fn render(root: &Path, ignore: bool, context: &str) -> Option<String> {
    let mut git = Command::new("git");
    git.current_dir(root)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("G3_TOKEN")
        .env_remove("G3_READ_TOKEN")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CEILING_DIRECTORIES", root.parent()?)
        .args([
            "diff",
            "--no-index",
            "--no-prefix",
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
            context,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    if ignore {
        git.arg("-w");
    }
    let mut child = git.args(["--", "a", "b"]).spawn().ok()?;
    tokio::time::timeout(BUDGET, async {
        let mut text = String::new();
        let n = child
            .stdout
            .take()?
            .take(MAX_PATCH + 1)
            .read_to_string(&mut text)
            .await
            .ok()?;
        if n as u64 > MAX_PATCH || !matches!(child.wait().await.ok()?.code(), Some(0 | 1)) {
            return None;
        }
        Some(text)
    })
    .await
    .ok()?
}

// Git --no-index uses the same path twice for additions and deletions.
// A normal diff has distinct a/ and b/ prefixes even for those files. Restore
// them before parsing or quoting so a real "b/notes" directory survives.
pub fn review_path_headers(patch: String) -> String {
    let mut out = String::with_capacity(patch.len());
    for line in patch.split_inclusive('\n') {
        if let Some(header) = line.strip_prefix("diff --git ") {
            let paths = header.trim_end_matches('\n');
            let middle = paths.len() / 2;
            if let Some(left) = paths.get(..middle)
                && paths.get(middle..middle + 1) == Some(" ")
                && Some(left) == paths.get(middle + 1..)
            {
                let start = usize::from(left.starts_with('"'));
                if matches!(left.get(start..start + 2), Some("a/" | "b/")) {
                    let name = &left[start + 1..];
                    let quote = &left[..start];
                    out.push_str(&format!("diff --git {quote}a{name} {quote}b{name}\n"));
                    continue;
                }
            }
        }
        out.push_str(line);
    }
    out
}
