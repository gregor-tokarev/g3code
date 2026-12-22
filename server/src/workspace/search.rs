use super::*;
use crate::protocol::{ContentMatch, ContentResults, SearchOptions};
use crate::search_filter::{Filters, MAX_QUERY};

fn excluded_name(name: &std::ffi::OsStr) -> bool {
    matches!(name.to_str(), Some(".git" | "node_modules" | ".convex"))
}

fn excluded_entry(entry: &ignore::DirEntry) -> bool {
    entry.depth() != 0 && excluded_name(entry.file_name())
}

/// Use workspace ignore files only. In particular a linked worktree can
/// point its Git exclude file at a different repository outside this root.
fn workspace_walk(cwd: &Path) -> ignore::WalkBuilder {
    let mut builder = ignore::WalkBuilder::new(cwd);
    builder
        .hidden(false)
        .parents(false)
        .git_global(false)
        .git_exclude(false)
        .filter_entry(|e| !excluded_entry(e));
    builder
}

pub(super) fn walk(cwd: &Path) -> impl Iterator<Item = Result<ignore::DirEntry, ignore::Error>> {
    let mut builder = workspace_walk(cwd);
    // Explicit ignore files have lower priority than .gitignore, but the
    // walker applies them across Git boundaries. Give nested repositories
    // a separate walk without the outer checkout's private exclusions.
    let (send, nested) = std::sync::mpsc::channel();
    if let Ok(exclude) = cwd.join(".git/info/exclude").canonicalize()
        && exclude.starts_with(cwd)
        && exclude.is_file()
    {
        builder.current_dir(cwd).add_ignore(exclude);
        builder.filter_entry(move |entry| {
            if excluded_entry(entry) {
                return false;
            }
            if entry.depth() != 0
                && entry.file_type().is_some_and(|t| t.is_dir())
                && entry.path().join(".git").symlink_metadata().is_ok()
            {
                let _ = send.send(entry.path().to_owned());
                return false;
            }
            true
        });
    }
    let roots = std::iter::from_fn(move || nested.try_recv().ok());
    builder
        .build()
        .chain(roots.flat_map(|root| workspace_walk(&root).build()))
}

/// Walk workspace files and folders for the Files explorer without hiding
/// gitignored entries (such as `.env` or local logs), while still excluding
/// `.git`, `node_modules`, and `.convex`. Breadth-first order keeps shallow
/// project files visible even when a large gitignored build directory exists.
pub(super) fn explorer_entries(cwd: &Path, needle: &str, limit: usize) -> Vec<(PathBuf, bool)> {
    const MAX_VISITED: usize = 100_000;
    let mut queue = std::collections::VecDeque::from([PathBuf::new()]);
    let mut results = Vec::new();
    let mut visited = 0usize;
    while let Some(rel_dir) = queue.pop_front() {
        if results.len() >= limit || visited >= MAX_VISITED {
            break;
        }
        let abs_dir = if rel_dir.as_os_str().is_empty() {
            cwd.to_path_buf()
        } else {
            cwd.join(&rel_dir)
        };
        let Ok(entries) = fs::read_dir(&abs_dir) else {
            continue;
        };
        let mut children = Vec::new();
        for entry in entries.flatten() {
            let name = entry.file_name();
            if excluded_name(&name) {
                continue;
            }
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if !(kind.is_file() || kind.is_dir()) {
                continue;
            }
            children.push((name, kind.is_dir()));
        }
        children.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        for (name, is_dir) in children {
            visited += 1;
            let rel = if rel_dir.as_os_str().is_empty() {
                PathBuf::from(&name)
            } else {
                rel_dir.join(&name)
            };
            if is_dir {
                queue.push_back(rel.clone());
            }
            if needle.is_empty() || rel.to_string_lossy().to_lowercase().contains(needle) {
                results.push((rel, is_dir));
                if results.len() >= limit {
                    break;
                }
            }
            if visited >= MAX_VISITED {
                break;
            }
        }
    }
    results
}

/// Metadata comes from the workspace host, including for a remote desktop.
pub(super) struct File {
    path: PathBuf,
    modified: u64,
    indexable: bool,
}

impl File {
    pub(super) fn new(path: PathBuf, meta: Option<&fs::Metadata>) -> Self {
        let modified = meta
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .unwrap_or_default()
            .as_secs();
        // Ties are common after a checkout. Rank probable text before empty,
        // oversized and common binary files without reading file contents.
        const BINARY: &[&str] = &[
            "png", "jpeg", "jpg", "webp", "gif", "ico", "pdf", "mp3", "wav", "mov", "mp4", "zip",
            "gz", "tar", "so", "o", "exe", "bin", "ttf", "woff", "woff2",
        ];
        let binary = path
            .extension()
            .and_then(|s| s.to_str())
            .is_some_and(|ext| BINARY.contains(&ext));
        let indexable = !binary && meta.is_some_and(|m| m.len() > 0 && m.len() <= 2 * 1024 * 1024);
        Self {
            path,
            modified,
            indexable,
        }
    }
}

/// The file picker favors files touched in recent, small commits. Use the
/// history as a ranking signal only, never to add paths to the workspace
/// walk. In particular, a previously tracked file may now be ignored.
pub(super) fn picker_files(cwd: &Path, files: impl Iterator<Item = File>) -> Vec<(PathBuf, u64)> {
    let mut files = recent_first(files);
    if files.len() < 2 || locate_git_dirs(cwd).is_none() {
        return files;
    }
    // A NUL-delimited list preserves embedded tabs and newlines. Git emits
    // three NUL bytes and a line feed before each commit's paths.
    let Ok(Some(log)) = run_with_timeout(
        cwd,
        "git",
        &[
            "log",
            "--no-merges",
            "--no-show-signature",
            "--no-notes",
            "--no-textconv",
            "--no-ext-diff",
            "--no-renames",
            "--format=%x00%x00",
            "--name-only",
            "--relative",
            "-z",
            "-n",
            "64",
            "--",
            ".",
        ],
        Some(512 * 1024),
        1,
    ) else {
        return files;
    };
    let mut touches = HashMap::<&Path, u8>::new();
    for paths in log
        .split("\0\0\0\n")
        .map(|s| s.trim_end_matches('\0'))
        .filter(|s| !s.is_empty() && s.split('\0').take(51).count() <= 50)
        .take(10)
    {
        for name in paths.split('\0') {
            *touches.entry(Path::new(name)).or_default() += 1;
        }
    }
    if !touches.is_empty() {
        files.sort_by(|(a, _), (b, _)| {
            touches
                .get(b.as_path())
                .cmp(&touches.get(a.as_path()))
                .then_with(|| a.as_os_str().cmp(b.as_os_str()))
        });
    }
    files
}

fn recent_first(files: impl Iterator<Item = File>) -> Vec<(PathBuf, u64)> {
    let mut files = files.collect::<Vec<_>>();
    files.sort_unstable_by(|a, b| {
        b.modified
            .cmp(&a.modified)
            .then_with(|| b.indexable.cmp(&a.indexable))
            .then_with(|| a.path.parent().cmp(&b.path.parent()))
            .then_with(|| a.path.file_name().cmp(&b.path.file_name()))
    });
    files.into_iter().map(|f| (f.path, f.modified)).collect()
}

pub(super) fn contents(cwd: &Path, query: &str, options: SearchOptions) -> Result<ContentResults> {
    ensure!(!query.trim().is_empty(), "Enter a search term");
    ensure!(
        query.encode_utf16().count() <= MAX_QUERY,
        "Search is limited to {MAX_QUERY} characters."
    );
    let (needle, filters) = Filters::contents(query, options.regex);
    let query = needle.as_str();
    let mut results = ContentResults::default();
    let compile = |s: &str| {
        regex::RegexBuilder::new(s)
            .case_insensitive(!options.case_sensitive)
            .build()
    };
    // An incomplete regular expression still searches for the literal text.
    let pattern = if options.regex {
        compile(query).or_else(|_| {
            results.invalid_regex = true;
            compile(&regex::escape(query))
        })?
    } else {
        compile(&regex::escape(query))?
    };
    let word = |c: char| {
        c.is_alphanumeric() || c == '_' || unicode_normalization::char::is_combining_mark(c)
    };
    // Punctuation is itself a word boundary. Requiring the neighbouring
    // character to be punctuation as well would miss "[" in "[example]".
    let boundary = |line: &str, i: usize| {
        !line[..i].chars().next_back().is_some_and(word)
            || !line[i..].chars().next().is_some_and(word)
    };
    let entries = walk(cwd).flatten().filter_map(|entry| {
        if !entry.file_type()?.is_file() {
            return None;
        }
        let path = entry.path().strip_prefix(cwd).ok()?;
        if !filters.accepts(&path.to_string_lossy()) {
            return None;
        }
        let meta = entry.metadata().ok()?;
        if meta.len() > 2_000_000 || meta.len() == 0 {
            return None;
        }
        Some(File::new(path.to_owned(), Some(&meta)))
    });
    for (path, _) in recent_first(entries) {
        let Ok((_, text)) = read_text(cwd, &path) else {
            continue;
        };
        let mut count = 0;
        for (index, line) in text.lines().enumerate() {
            let mut hits = pattern
                .find_iter(line)
                .filter(|m| {
                    !options.whole_word
                        || (!m.is_empty() && boundary(line, m.start()) && boundary(line, m.end()))
                })
                .peekable();
            if hits.peek().is_none() {
                continue;
            }
            if results.matches.len() == 500 {
                results.truncated = true;
                return Ok(results);
            }
            // The host caps each file separately from the client's rendering batch.
            if count == 100 {
                results.truncated = true;
                break;
            }
            count += 1;
            // Like fff, keep the first 512 bytes and omit ranges beyond them.
            let preview = &line[..line.floor_char_boundary(512)];
            let ranges = hits
                .take_while(|m| m.end() <= preview.len())
                .filter(|m| !m.is_empty())
                .map(|m| m.range())
                .collect();
            results.matches.push(ContentMatch {
                path: path.to_owned(),
                line: index + 1,
                text: preview.to_owned(),
                ranges,
            });
        }
    }
    Ok(results)
}
