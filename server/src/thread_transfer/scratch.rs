//! Only regular files and folders from an individual No project workspace.
//! The wire format has no links, ownership information or executable modes
//! beyond a file's user-executable bit.
use super::*;
use std::{
    fs,
    io::{Read, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
};

const MAX_ENTRIES: usize = 10000;

#[derive(Serialize, Deserialize)]
pub(super) struct Entry {
    path: String,
    len: Option<usize>,
    executable: bool,
}

fn excluded(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    matches!(name.as_str(), "node_modules" | ".env") || name.starts_with(".env.")
}

fn valid(path: &str) -> bool {
    path.len() <= 4096
        && !path.contains(['\\', ':'])
        && !path.contains(char::is_control)
        && path.split('/').all(|part| {
            !matches!(part, "" | "." | "..")
                && !part.eq_ignore_ascii_case(".git")
                && !excluded(part)
        })
}

pub(super) fn pack(root: &Path) -> Result<(Vec<Entry>, Vec<u8>)> {
    let mut files = vec![];
    let mut bytes = vec![];
    let walk = ignore::WalkBuilder::new(root)
        .follow_links(false)
        .parents(false)
        .hidden(false)
        .ignore(false)
        .require_git(false)
        .git_global(false)
        .git_exclude(false)
        .filter_entry(|e| e.depth() == 0 || !excluded(&e.file_name().to_string_lossy()))
        .build();
    for item in walk {
        let item = item?;
        ensure!(
            item.error().is_none(),
            "Could not apply a .gitignore rule in this folder."
        );
        if item.depth() == 0 {
            continue;
        }
        let entry = item.path();
        let path = entry
            .strip_prefix(root)?
            .to_str()
            .context("A file name is not valid UTF-8.")?
            .to_owned();
        ensure!(
            valid(&path) && entry.canonicalize()? == entry,
            "Cannot move links, nested Git repositories or unsafe file names."
        );
        ensure!(
            files.len() < MAX_ENTRIES,
            "This folder exceeds 10,000 files or directories."
        );
        let info = entry.symlink_metadata()?;
        let mut file = Entry {
            path,
            len: None,
            executable: false,
        };
        if !info.is_dir() {
            ensure!(
                info.is_file() && info.nlink() == 1,
                "Cannot move links or special files."
            );
            let mut input = fs::OpenOptions::new()
                .read(true)
                .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_NONBLOCK)
                .open(entry)?;
            let opened = input.metadata()?;
            ensure!(
                opened.dev() == info.dev() && opened.ino() == info.ino() && opened.nlink() == 1,
                "A file changed while preparing this move."
            );
            let n = Read::by_ref(&mut input)
                .take((CODE_LIMIT - bytes.len() + 1) as u64)
                .read_to_end(&mut bytes)?;
            ensure!(
                bytes.len() <= CODE_LIMIT,
                "This folder is larger than 50 MiB."
            );
            let end = input.metadata()?;
            ensure!(
                n as u64 == info.len()
                    && end.len() == info.len()
                    && end.modified()? == info.modified()?,
                "A file changed while preparing this move."
            );
            file.len = Some(n);
            file.executable = info.mode() & 0o100 != 0;
        }
        files.push(file);
    }
    Ok((files, bytes))
}

pub(super) fn unpack(
    root: &Path,
    files: Vec<Entry>,
    mut bytes: &[u8],
) -> Result<tempfile::TempDir> {
    ensure!(
        files.len() <= MAX_ENTRIES && bytes.len() <= CODE_LIMIT,
        "This No project move is too large."
    );
    fs::create_dir_all(root)?;
    ensure!(root.canonicalize()? == root, "Invalid No project folder.");
    let dir = tempfile::Builder::new().prefix("moved-").tempdir_in(root)?;
    for file in files {
        ensure!(valid(&file.path), "Invalid No project file name.");
        let path = dir.path().join(file.path);
        let parent = path.parent().context("Missing parent directory.")?;
        ensure!(
            parent.canonicalize()? == parent,
            "The destination folder changed."
        );
        if let Some(len) = file.len {
            let (contents, rest) = bytes.split_at_checked(len).context("Missing file data.")?;
            fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .mode(if file.executable { 0o700 } else { 0o600 })
                .open(path)?
                .write_all(contents)?;
            bytes = rest;
        } else {
            fs::create_dir(path)?;
        }
    }
    ensure!(bytes.is_empty(), "Unexpected file data.");
    Ok(dir)
}
