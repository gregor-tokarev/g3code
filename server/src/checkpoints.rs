//! Turn changes are relative to the files at dispatch. Keep the baseline until
//! the turn ends, then retain only changed originals and the display patch.
mod git;
mod restore;
pub use restore::restore;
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

#[derive(Default)]
pub struct Patch {
    pub cwd: PathBuf,
    pub branch: Option<String>,
    pub checkout_changed: bool,
    pub restore: BTreeMap<PathBuf, Option<FileState>>,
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

#[derive(Clone, PartialEq, Eq)]
pub struct FileState {
    pub bytes: Vec<u8>,
    pub mode: u32,
}

pub type Files = BTreeMap<PathBuf, FileState>;

pub struct Snapshot {
    pub cwd: PathBuf,
    pub data_dir: PathBuf,
    pub checkout: Option<git::Checkout>,
    pub files: Files,
}

const BUDGET: Duration = Duration::from_secs(2);
const MAX_BYTES: usize = 32 * 1024 * 1024;
const MAX_PATCH: u64 = 2_000_000;

fn safe_relative(path: &Path) -> bool {
    path.to_str().is_some_and(|s| {
        !s.contains('\0')
            && s.split(std::path::is_separator)
                .all(|part| !matches!(part, "" | "." | "..") && !part.eq_ignore_ascii_case(".git"))
    }) && path
        .components()
        .all(|part| matches!(part, std::path::Component::Normal(_)))
}

fn read_files(cwd: &Path, data_dir: &Path, paths: impl Iterator<Item = PathBuf>) -> Option<Files> {
    let start = Instant::now();
    let mut files = Files::new();
    let mut budget = MAX_BYTES;
    for (i, rel) in paths.enumerate() {
        if start.elapsed() >= BUDGET || i > 30_000 {
            return None;
        }
        if !safe_relative(&rel) {
            return None;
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
        if !meta.is_file() || path.canonicalize().ok()? != path {
            continue;
        }
        if meta.len() > budget as u64 {
            return None;
        }
        let mut bytes = Vec::new();
        fs::File::open(path)
            .ok()?
            .take(budget as u64 + 1)
            .read_to_end(&mut bytes)
            .ok()?;
        budget = budget.checked_sub(bytes.len())?;
        #[cfg(unix)]
        let mode = std::os::unix::fs::PermissionsExt::mode(&meta.permissions()) & 0o777;
        #[cfg(not(unix))]
        let mode = 0o644;
        files.insert(rel, FileState { bytes, mode });
    }
    Some(files)
}

pub async fn capture(cwd: &Path, data_dir: &Path) -> Option<Arc<Snapshot>> {
    let cwd = cwd.to_owned();
    let data_dir = data_dir.to_owned();
    tokio::time::timeout(BUDGET, async move {
        let cwd = tokio::fs::canonicalize(cwd).await.ok()?;
        if cwd == data_dir
            || cwd
                .components()
                .any(|p| p.as_os_str().eq_ignore_ascii_case(".git"))
        {
            return None;
        }
        let mut checkout = git::Checkout::capture(&cwd).await;
        if let Some(repo) = &mut checkout {
            repo.include_converted(&cwd).await?;
        }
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
        .standard_filters(false)
        .follow_links(false)
        .filter_entry(move |e| {
            let name = e.file_name();
            e.path() != skip
                && name != ".git"
                && !matches!(
                    name.to_str(),
                    Some("node_modules" | "target" | ".venv" | "__pycache__" | ".next")
                )
        })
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
        if self.cwd.canonicalize().ok()? != self.cwd {
            return None;
        }
        let branch = self
            .checkout
            .as_ref()
            .and_then(|checkout| checkout.branch.clone());
        let (paths, originals, checkout_changed) = if let Some(before) = &self.checkout {
            tokio::time::timeout(BUDGET, async {
                let after = git::Checkout::capture(&self.cwd).await?;
                let paths = before.candidates(&self.cwd, &after).await?;
                let originals = before.originals(&self.cwd, &paths).await?;
                Some((Some(paths), originals, before.branch != after.branch))
            })
            .await
            .ok()??
        } else {
            (None, Files::new(), false)
        };
        let cwd = self.cwd.clone();
        let (trees, restore) = tokio::task::spawn_blocking(move || {
            let mut after = match paths {
                Some(paths) => read_files(&self.cwd, &self.data_dir, paths.into_iter())?,
                None => scan(&self.cwd, &self.data_dir)?,
            };
            let mut restore = BTreeMap::new();
            let trees = tempfile::tempdir().ok()?;
            let a = trees.path().join("a");
            let b = trees.path().join("b");
            fs::create_dir(&a).ok()?;
            fs::create_dir(&b).ok()?;
            let write = |path: PathBuf, file: &FileState| {
                fs::create_dir_all(path.parent()?).ok()?;
                fs::write(&path, &file.bytes).ok()?;
                #[cfg(unix)]
                if file.mode & 0o111 != 0 {
                    use std::os::unix::fs::PermissionsExt;
                    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).ok()?;
                }
                Some(())
            };
            for (path, old) in self.files.iter().chain(&originals) {
                if !safe_relative(path) {
                    return None;
                }
                if let Some(new) = after.remove(path) {
                    if new == *old {
                        continue;
                    }
                    write(b.join(path), &new)?;
                }
                write(a.join(path), old)?;
                restore.insert(path.clone(), Some(old.clone()));
            }
            for (path, new) in after {
                write(b.join(&path), &new)?;
                restore.insert(path, None);
            }
            Some((trees, restore))
        })
        .await
        .ok()??;
        // Binary, oversized and non-UTF8 changes remain reversible even when
        // Git cannot produce a displayable text diff.
        let full = patch(trees.path(), false).await.unwrap_or_default();
        let ignore_space = if full.is_empty() {
            None
        } else {
            patch(trees.path(), true)
                .await
                .filter(|filtered| *filtered != full)
        };
        Some(Patch {
            cwd,
            branch,
            checkout_changed,
            restore,
            full,
            ignore_space,
        })
    }

    // Stops and startup recovery can run on a runtime worker or a blocking
    // thread. Use an independent driver so neither has to re-enter Tokio.
    pub fn interrupted(self: Arc<Self>) -> Option<Patch> {
        std::thread::spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .ok()?
                .block_on(self.finish())
        })
        .join()
        .ok()?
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
    crate::workspace::clear_checkout_env(&mut git);
    git.current_dir(root)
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
