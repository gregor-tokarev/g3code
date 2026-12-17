use super::{FileState, safe_relative};
use anyhow::{Context, Result, ensure};
use std::{
    collections::BTreeMap,
    fs,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
};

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
