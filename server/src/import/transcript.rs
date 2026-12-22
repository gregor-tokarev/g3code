//! Stream plain and Zstandard session logs under the same byte limits.
//! Keep both compressed input and expanded text bounded, including when a
//! batch contains damaged archives or concatenated frames.
use anyhow::{Result, ensure};
use std::{
    fs::{File, OpenOptions},
    io::{BufRead, BufReader, Read, Take},
    path::{Path, PathBuf},
};

pub(super) fn compressed(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|s| s.as_encoded_bytes().ends_with(b".jsonl.zst"))
}

pub(super) fn supported(path: &Path, driver: &str) -> bool {
    path.extension().is_some_and(|s| s == "jsonl") || (driver == "Codex" && compressed(path))
}

// Compression doesn't create a new session. Also used for usage logs
// without a native session ID.
pub(super) fn identity(path: &Path) -> PathBuf {
    if compressed(path) {
        path.with_extension("")
    } else {
        path.to_owned()
    }
}

pub(super) fn open(path: &Path) -> Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_NONBLOCK);
    }
    let file = options.open(path)?;
    ensure!(file.metadata()?.is_file(), "Choose a regular session file.");
    Ok(file)
}

fn stream<'a>(path: &Path, input: impl Read + 'a) -> Result<Box<dyn Read + 'a>> {
    if compressed(path) {
        let mut decoder = zstd::stream::read::Decoder::new(input)?;
        // Don't trust an archive's requested window size, even for a
        // metadata-only scan that may need only its first line.
        decoder.window_log_max(26)?;
        Ok(Box::new(decoder))
    } else {
        Ok(Box::new(input))
    }
}

pub(super) fn header<T>(
    path: &Path,
    budget: &mut u64,
    read: impl FnOnce(&mut dyn BufRead) -> Result<T>,
) -> Result<T> {
    let encoded = (*budget).min(1 << 20);
    let decoded = (*budget).min(256 << 10);
    let mut input = open(path)?.take(encoded);
    let mut data = stream(path, &mut input)?.take(decoded);
    let result = read(&mut BufReader::new(&mut data));
    let expanded = decoded - data.limit();
    drop(data);
    *budget -= expanded.max(encoded - input.limit());
    result
}

pub(super) type Reader = BufReader<Take<Box<dyn Read>>>;

pub(super) fn consume<T>(
    path: &Path,
    input: File,
    length: u64,
    budget: &mut u64,
    read: impl FnOnce(&mut Reader) -> Result<T>,
) -> Result<T> {
    ensure!(
        length <= *budget && *budget > 0,
        "Session exceeds the remaining byte limit."
    );
    let limit = *budget + 1;
    let data = stream(path, input.take(length))?;
    let mut reader = BufReader::new(data.take(limit));
    let result = read(&mut reader);
    let decoded = limit - reader.get_ref().limit();
    *budget = budget.saturating_sub(length.max(decoded));
    ensure!(
        decoded < limit,
        "Decoded session exceeds the remaining byte limit."
    );
    let value = result?;
    ensure!(
        compressed(path) || decoded == length,
        "Session was truncated."
    );
    Ok(value)
}
