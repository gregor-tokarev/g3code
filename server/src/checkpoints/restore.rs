use super::{FileState, safe_relative};
use crate::{DelegationStatus, Engine, Snapshot, Thread, workspace};
use anyhow::{Context, Result, ensure};
use std::{
    collections::BTreeMap,
    fs,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
};

fn overlaps(left: &Path, right: &Path) -> bool {
    left.starts_with(right) || right.starts_with(left)
}

impl Snapshot {
    pub fn isolated_for_restore(&self, thread: &Thread) -> bool {
        self.restore_scope(thread, |other| overlaps(&thread.cwd, other))
    }

    fn restore_scope(&self, thread: &Thread, mut touches: impl FnMut(&Path) -> bool) -> bool {
        let scratch = self.scratch_workspace_root.as_deref();
        let dedicated = match thread.project {
            Some(id) => self
                .projects
                .iter()
                .any(|p| p.id == id && p.path != thread.cwd),
            None => scratch.is_some_and(|root| thread.cwd != root && thread.cwd.starts_with(root)),
        };
        dedicated
            && !self.projects.iter().any(|p| p.path == thread.cwd)
            && !self.threads.iter().any(|other| {
                if other.id == thread.id
                    || (other.unsent
                        && other.project.is_none()
                        && Some(other.cwd.as_path()) == scratch)
                {
                    return false;
                }
                // A finished shared child is part of this turn. A conversation
                // continued independently in that child is a separate writer.
                if other.cwd == thread.cwd
                    && other.parent == Some(thread.id)
                    && !other.has_live_provider()
                    && other.queue.is_empty()
                    && other.tasks.is_empty()
                    && other.delegation.as_ref().is_some_and(|task| {
                        task.status == DelegationStatus::Completed
                            && other.latest_turn == Some(task.turn)
                            && task.remote.is_none()
                    })
                {
                    return false;
                }
                touches(&other.cwd)
            })
    }
}

// Check aliases again on the server at the point of mutation. A missing leaf
// can still have a symlinked parent inside the checkout being restored.
fn resolved(path: &Path) -> PathBuf {
    for parent in path.ancestors() {
        match parent.canonicalize() {
            Ok(real) => return real.join(path.strip_prefix(parent).unwrap()),
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            Err(_) => break,
        }
    }
    path.into()
}

impl Engine {
    pub(crate) fn ensure_restore_isolated(
        &self,
        thread: &Thread,
        turns: &[crate::Id],
    ) -> Result<()> {
        let root = &thread.cwd;
        self.check_worktree(root)?;
        ensure!(root.canonicalize()? == *root, "Workspace folder changed.");
        let mut seen = std::collections::HashSet::new();
        let touches = |path: &Path| {
            overlaps(root, path)
                || (seen.insert(path.to_owned()) && overlaps(root, &resolved(path)))
        };
        ensure!(
            self.state.restore_scope(thread, touches),
            "Restoring files requires an isolated worktree. Rewind messages only to keep changes from other conversations."
        );
        if let Some(id) = thread.project {
            let project = self
                .state
                .projects
                .iter()
                .find(|p| p.id == id)
                .context("Project unavailable")?;
            let (common, branch) = workspace::linked_checkout(root)
                .context("File restore requires a registered worktree.")?;
            ensure!(
                workspace::git_common_directory(&project.path).as_ref() == Some(&common)
                    && project.path.canonicalize()? != *root,
                "This checkout no longer belongs to the project."
            );
            ensure!(
                thread.rollback_matches_branch(turns, &branch),
                "The checkpoint has no matching branch. Switch back to the original branch or rewind messages only."
            );
        }
        ensure!(
            !self
                .busy
                .values()
                .chain(&self.removing_worktrees)
                .any(|p| overlaps(root, p)),
            "Finish other workspace operations before restoring files."
        );
        Ok(())
    }
}

pub fn restore(cwd: &Path, home: &Path, files: BTreeMap<PathBuf, Option<FileState>>) -> Result<()> {
    // Validate the entire plan before touching any file. In particular, an
    // absent leaf is not evidence that its parent is safe to create through.
    for path in files.keys() {
        ensure!(
            safe_relative(path),
            "Unsafe checkpoint path: {}",
            path.display()
        );
        let target = cwd.join(path);
        ensure!(
            (cwd.starts_with(home) || !target.starts_with(home))
                && !target.starts_with(crate::workflows::directory(home))
                && target != home.join("workflow-runs.json"),
            "Cannot rewind server data"
        );
        let mut current = cwd.to_owned();
        for part in path.components() {
            current.push(part);
            match current.symlink_metadata() {
                Ok(meta) => ensure!(
                    if current == target {
                        meta.is_file()
                    } else {
                        meta.is_dir() && current.canonicalize()? == current
                    },
                    "Cannot restore through a link or unexpected file type: {}",
                    current.display()
                ),
                Err(e) if e.kind() == ErrorKind::NotFound => break,
                Err(e) => return Err(e.into()),
            }
        }
    }
    for (path, state) in files {
        apply(cwd, &path, state.as_ref())
            .with_context(|| format!("Could not rewind {}", path.display()))?;
    }
    Ok(())
}

// Resolve every component relative to an open directory. Even a concurrent
// symlink swap cannot redirect writes, unlinks or directory cleanup. Replace
// files atomically so a hard link cannot modify another copy outside cwd.
#[cfg(unix)]
fn apply(cwd: &Path, path: &Path, state: Option<&FileState>) -> Result<()> {
    use nix::{
        errno::Errno,
        fcntl::{OFlag, openat, renameat},
        sys::stat::{Mode, mkdirat},
        unistd::{UnlinkatFlags, unlinkat},
    };
    use std::os::{
        fd::{AsRawFd, FromRawFd},
        unix::fs::{OpenOptionsExt, PermissionsExt},
    };

    let flags = OFlag::O_DIRECTORY | OFlag::O_NOFOLLOW | OFlag::O_CLOEXEC;
    let mut dir = fs::File::options()
        .read(true)
        .custom_flags(flags.bits())
        .open(cwd)?;
    let mut parents = Vec::new();
    for part in path.parent().unwrap().iter() {
        let fd = Some(dir.as_raw_fd());
        let child = match openat(fd, part, flags, Mode::empty()) {
            Err(Errno::ENOENT) if state.is_none() => return Ok(()),
            Err(Errno::ENOENT) => {
                mkdirat(fd, part, Mode::from_bits_truncate(0o755))?;
                openat(fd, part, flags, Mode::empty())?
            }
            result => result?,
        };
        parents.push((dir, part));
        // SAFETY: openat returned a fresh descriptor owned by this call.
        dir = unsafe { fs::File::from_raw_fd(child) };
    }
    let fd = Some(dir.as_raw_fd());
    let name = path.file_name().unwrap();
    if let Some(file) = state {
        let temp = format!(".g3-{}", uuid::Uuid::new_v4());
        let raw = openat(
            fd,
            temp.as_str(),
            OFlag::O_CREAT | OFlag::O_EXCL | OFlag::O_WRONLY | OFlag::O_CLOEXEC,
            Mode::S_IRUSR | Mode::S_IWUSR,
        )?;
        // SAFETY: openat created the temporary file and transferred ownership.
        let mut stream = unsafe { fs::File::from_raw_fd(raw) };
        let result = (|| -> Result<()> {
            stream.write_all(&file.bytes)?;
            stream.set_permissions(fs::Permissions::from_mode(file.mode & 0o777))?;
            renameat(fd, temp.as_str(), fd, name)?;
            Ok(())
        })();
        if result.is_err() {
            let _ = unlinkat(fd, temp.as_str(), UnlinkatFlags::NoRemoveDir);
        }
        result?;
    } else {
        match unlinkat(fd, name, UnlinkatFlags::NoRemoveDir) {
            Err(Errno::ENOENT) => return Ok(()),
            result => result?,
        }
        for (parent, part) in parents.into_iter().rev() {
            if unlinkat(Some(parent.as_raw_fd()), part, UnlinkatFlags::RemoveDir).is_err() {
                break;
            }
        }
    }
    Ok(())
}

#[cfg(not(unix))]
fn apply(cwd: &Path, path: &Path, state: Option<&FileState>) -> Result<()> {
    let target = cwd.join(path);
    let parent = target.parent().unwrap();
    if let Some(file) = state {
        fs::create_dir_all(parent)?;
        ensure!(parent.canonicalize()? == parent, "Workspace folder moved");
        let mut temp = tempfile::NamedTempFile::new_in(parent)?;
        temp.write_all(&file.bytes)?;
        temp.persist(target)?;
    } else {
        match fs::remove_file(&target) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
            result => result?,
        }
        for dir in parent.ancestors().take_while(|dir| *dir != cwd) {
            if fs::remove_dir(dir).is_err() {
                break;
            }
        }
    }
    Ok(())
}
