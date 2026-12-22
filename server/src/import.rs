//! Import visible turns without borrowing or modifying the original agent session.
use crate::*;
use anyhow::bail;
use serde_json::Value;
pub(super) mod history;
mod transcript;
pub(super) mod usage;
use std::{
    collections::VecDeque,
    io::{BufRead, Read},
    path::Path,
};

fn content(value: &Value) -> String {
    if let Some(text) = value.as_str() {
        return text.to_owned();
    }
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter(|v| {
            matches!(
                v["type"].as_str(),
                Some("text" | "Text" | "input_text" | "output_text")
            )
        })
        .filter_map(|v| v["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

pub(super) struct Imported {
    source: Selection,
    messages: Vec<Message>,
    usage: Vec<UsageSample>,
}

const IMPORT_BUDGET: u64 = 4 << 30;

pub(super) fn read(path: &Path, id: Id) -> Result<Imported> {
    let mut budget = IMPORT_BUDGET;
    read_with_budget(path, id, &mut budget, None)
}

fn read_with_budget(
    path: &Path,
    id: Id,
    budget: &mut u64,
    expected: Option<&Path>,
) -> Result<Imported> {
    let input = transcript::open(path)?;
    let length = input.metadata()?.len();
    transcript::consume(path, input, length, budget, |reader| {
        read_messages(reader, path, id, expected)
    })
}

fn read_messages(
    file: &mut transcript::Reader,
    path: &Path,
    id: Id,
    mut expected: Option<&Path>,
) -> Result<Imported> {
    let mut bytes = Vec::new();
    let mut recent: VecDeque<Message> = VecDeque::new();
    let mut first: Option<Message> = None;
    let mut kept = 0;
    let mut provider = None;
    let mut model = String::new();
    let mut last_record = None;
    let mut rows = 0;
    let mut usage = usage::SessionUsage::default();
    loop {
        bytes.clear();
        if file
            .by_ref()
            .take(32 * 1024 * 1024 + 1)
            .read_until(b'\n', &mut bytes)?
            == 0
        {
            break;
        }
        rows += 1;
        ensure!(
            rows <= 100000 && bytes.len() <= 32 * 1024 * 1024,
            "Session exceeds import limits"
        );
        if bytes.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        let v: Value = serde_json::from_slice(&bytes)
            .with_context(|| format!("Invalid session record {rows}"))?;
        // Confirm the selected folder against this open file. Re-opening it
        // after parsing would allow a newer rollout to pass the comparison.
        if let Some(folder) = expected {
            ensure!(rows <= 16, "Session location changed.");
            let value = v["cwd"].as_str().or_else(|| v["payload"]["cwd"].as_str());
            if let Some(raw) = value
                .map(Path::new)
                .filter(|p| p.is_absolute() && p.is_dir())
            {
                ensure!(raw == folder, "Session location changed.");
                expected = None;
            }
        }
        let kind = v["type"].as_str();
        usage::update_model(&v, &mut model);
        usage.record(&v, &model);
        let (source, role, text) = match kind {
            Some("response_item") if v["payload"]["type"] == "message" => {
                let payload = &v["payload"];
                let role = match payload["role"].as_str() {
                    Some("user") => Role::User,
                    Some("assistant") => Role::Assistant,
                    _ => continue,
                };
                ("Codex", role, content(&payload["content"]))
            }
            Some("event_msg") => {
                let payload = &v["payload"];
                match payload["type"].as_str() {
                    Some("item_completed") => {
                        let item = &payload["item"];
                        match item["type"].as_str() {
                            Some("UserMessage") => ("Codex", Role::User, content(&item["content"])),
                            Some("AgentMessage") => {
                                ("Codex", Role::Assistant, content(&item["content"]))
                            }
                            _ => continue,
                        }
                    }
                    Some("user_message") => ("Codex", Role::User, content(&payload["message"])),
                    Some("agent_message") => {
                        ("Codex", Role::Assistant, content(&payload["message"]))
                    }
                    _ => continue,
                }
            }
            Some("user" | "assistant" | "message")
                if v["isMeta"] != true && v["isSidechain"] != true =>
            {
                let message = &v["message"];
                let role = match message["role"].as_str() {
                    Some("user") => Role::User,
                    Some("assistant") => Role::Assistant,
                    _ => continue,
                };
                (
                    if v["type"] == "message" {
                        "Pi"
                    } else {
                        "Claude"
                    },
                    role,
                    content(&message["content"]),
                )
            }
            _ => continue,
        };
        if text.trim().is_empty() {
            continue;
        }
        ensure!(
            *provider.get_or_insert(source) == source,
            "Mixed provider sessions"
        );
        // Rollouts can record a prompt or answer both as an event and
        // a response item. Preserve intentional repeats of the same kind.
        let response_item = kind == Some("response_item");
        if source == "Codex"
            && last_record == Some(!response_item)
            && let Some(previous) = recent.back().or(first.as_ref())
            && std::mem::discriminant(&previous.role) == std::mem::discriminant(&role)
            && previous.text.trim() == text.trim()
        {
            last_record = None;
            continue;
        }
        last_record = Some(response_item);
        let mut m = Message::new(id, role, text);
        m.imported = true;
        if let Some(time) = v["timestamp"]
            .as_str()
            .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
        {
            m.timestamp = time.timestamp();
        }
        kept += m.text.len();
        if first.is_none() {
            if !matches!(m.role, Role::User) {
                kept -= m.text.len();
                continue;
            }
            first = Some(m);
        } else {
            recent.push_back(m);
            if recent.len() > 199 {
                kept -= recent.pop_front().unwrap().text.len();
            }
        }
        if kept > 32 * 1024 * 1024 {
            bail!("Too much text for one import");
        }
    }
    ensure!(expected.is_none(), "Session location changed.");
    recent.push_front(first.context("No visible user messages in this session")?);
    // Match the bundled Codex default when an old rollout has no model metadata.
    let provider = provider.context("No supported messages in this session")?;
    if provider == "Codex" && model.is_empty() {
        model = "gpt-6.3-astra".into();
    }
    Ok(Imported {
        source: Selection {
            provider: provider.to_owned(),
            model,
            ..Default::default()
        },
        messages: recent.into(),
        usage: usage.finish(provider, path),
    })
}

#[derive(serde::Deserialize)]
struct Metadata {
    cwd: Option<PathBuf>,
    payload: Option<Location>,
}

#[derive(serde::Deserialize)]
struct Location {
    cwd: Option<PathBuf>,
}

// Agent histories stay local. Extract the session directory only; the importer
// reads the conversation only after the user confirms a selection.
fn session_folder_paths(input: &mut dyn BufRead) -> Result<Option<(PathBuf, PathBuf)>> {
    for line in input.split(b'\n').take(16) {
        let line = line?;
        let Ok(meta) = serde_json::from_slice::<Metadata>(&line) else {
            continue;
        };
        if let Some(path) = meta.cwd.or_else(|| meta.payload.and_then(|v| v.cwd))
            && path.is_absolute()
            && path.is_dir()
        {
            let canonical = path.canonicalize()?;
            return Ok(Some((path, canonical)));
        }
    }
    Ok(None)
}

impl Engine {
    pub(super) fn import_thread(
        &mut self,
        id: Id,
        project: Option<Id>,
        imported: Imported,
        history_time: Option<i64>,
    ) -> Result<Thread> {
        ensure!(self.thread(id).is_err(), "Thread already exists");
        let Imported {
            source,
            messages,
            mut usage,
        } = imported;
        // The same agent log can be imported repeatedly or belong to a
        // conversation already tracked by G3. Attribute it only once.
        if let Some(key) = usage.first().and_then(|u| u.imported_session)
            && self.state.threads.iter().any(|t| {
                t.usage_samples
                    .iter()
                    .any(|s| s.imported_session == Some(key) || s.native_session == Some(key))
                    || t.sessions.iter().any(|(name, id)| {
                        let driver = self
                            .state
                            .providers
                            .iter()
                            .find(|p| p.name == *name)
                            .map_or(name.as_str(), |p| p.driver_name());
                        usage::native_key(driver, id) == key
                    })
            })
        {
            usage.clear();
        }
        let mut totals = Usage::default();
        for sample in &usage {
            totals.accumulate(sample.usage);
        }
        let usage_by_provider = usage
            .first()
            .map(|s| (s.provider.clone(), totals))
            .into_iter()
            .collect();
        let selection = if self
            .state
            .providers
            .iter()
            .any(|p| p.name == source.provider && (history_time.is_some() || p.installed))
        {
            source
        } else {
            self.state.options.selection.clone()
        };
        let title = messages[0]
            .text
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(72)
            .collect();
        let thread = Thread {
            id,
            project,
            cwd: self.cwd(project, id)?,
            title,
            selection,
            usage_samples: usage,
            usage_by_provider,
            usage: totals,
            checkout_selected: Some(false),
            has_completed_run: Some(false),
            last_error: Some(
                messages
                    .last()
                    .is_some_and(|m| matches!(m.role, Role::Error)),
            ),
            created_at_ms: Some(messages[0].timestamp.saturating_mul(1000)),
            updated: history_time.unwrap_or_else(now),
            latest_user_at: messages.iter().rev().find_map(Message::user_timestamp),
            section: if history_time.is_some() {
                Section::Settled
            } else {
                Section::Active
            },
            settled_at: history_time,
            ..Default::default()
        };
        self.db
            .save_threads(std::slice::from_ref(&thread), &messages)?;
        self.publish(thread.clone(), None);
        Ok(thread)
    }
}

struct Session {
    id: Id,
    raw_folder: PathBuf,
    folder: PathBuf,
    source: &'static str,
    instance: String,
    file: PathBuf,
    modified_ms: i64,
}

// Session files and messages stay on the machine where the agent ran. Only
// the selected IDs are resolved to files on the second pass.
fn sessions(inner: &Arc<Mutex<Engine>>, sources: &[String]) -> Result<(Vec<Session>, bool)> {
    use sha2::{Digest, Sha256};
    let mut files = vec![];
    let mut limit = 50_000usize;
    let mut truncated = false;
    let mut seen = std::collections::HashSet::new();
    // Read configuration under the engine lock, then release it before
    // resolving directories, reading Pi settings or walking the filesystem.
    let mut instances = Vec::new();
    {
        let engine = inner.lock().unwrap();
        let settings = &engine.state.options.preferences;
        for name in ["Claude", "Codex", "Pi"] {
            if !sources.iter().any(|s| s == name) {
                continue;
            }
            for provider in &engine.state.providers {
                if provider.driver_name() != name
                    || settings
                        .get(&format!("agent.{}", provider.name))
                        .is_some_and(|on| on == "false")
                {
                    continue;
                }
                match provider::Runtime::load(&engine.db, provider) {
                    Ok(runtime) => instances.push((name, provider.name.clone(), runtime)),
                    Err(_) => truncated = true,
                }
            }
        }
    }
    // A built-in instance wins when several point to the same directory.
    instances.sort_by_key(|(driver, name, _)| name != driver);
    for (name, instance, runtime) in instances {
        let Ok(base) = history::session_directory(&runtime, name) else {
            truncated = true;
            continue;
        };
        if !seen.insert((name, base.clone())) {
            continue;
        }
        if !base.is_dir() {
            continue;
        }
        let entries = ignore::WalkBuilder::new(base)
            .standard_filters(false)
            .max_depth(Some(5))
            .follow_links(false)
            .filter_entry(|e| e.file_name() != "subagents")
            .build();
        for entry in entries {
            if limit == 0 {
                truncated = true;
                break;
            }
            limit -= 1;
            let Ok(entry) = entry else {
                truncated = true;
                continue;
            };
            if !entry.file_type().is_some_and(|t| t.is_file())
                || !transcript::supported(entry.path(), name)
            {
                continue;
            }
            if let Ok(time) = entry
                .metadata()
                .ok()
                .and_then(|m| m.modified().ok())
                .unwrap_or(std::time::UNIX_EPOCH)
                .duration_since(std::time::UNIX_EPOCH)
            {
                files.push((
                    time.as_millis() as i64,
                    name,
                    entry.into_path(),
                    instance.clone(),
                ));
            }
        }
    }
    files.sort_unstable_by(|a, b| b.cmp(a));
    truncated |= files.len() > 4096;
    let mut result = Vec::new();
    let mut identities = std::collections::HashSet::new();
    let mut budgets = HashMap::new();
    for (modified, source, file, instance) in files.into_iter().take(4096) {
        let budget = budgets.entry(source).or_insert(64 << 20);
        if *budget == 0 || !file.canonicalize().is_ok_and(|p| p == file) {
            truncated = true;
            continue;
        }
        let Ok(location) = transcript::header(&file, budget, session_folder_paths) else {
            truncated = true;
            continue;
        };
        let Some((raw_folder, folder)) = location else {
            continue;
        };
        let identity = transcript::identity(&file);
        let mut hasher = Sha256::new();
        for field in [
            source.as_bytes(),
            folder.as_os_str().as_encoded_bytes(),
            identity.as_os_str().as_encoded_bytes(),
        ] {
            hasher.update(field);
            hasher.update([0]);
        }
        let mut id = [0; 16];
        id.copy_from_slice(&hasher.finalize()[..16]);
        let id = Id::from_bytes(id);
        if !identities.insert(id) {
            continue;
        }
        result.push(Session {
            id,
            instance,
            raw_folder,
            folder,
            source,
            file,
            modified_ms: modified,
        });
    }
    // The picker and the landing project use the same ordering. Histories
    // copied together often tie to the millisecond, even across projects.
    result.sort_by(|a, b| {
        b.modified_ms
            .cmp(&a.modified_ms)
            .then_with(|| a.folder.cmp(&b.folder))
    });
    Ok((result, truncated))
}

fn normalize_lexical(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            other => normalized.push(other.as_os_str()),
        }
    }
    normalized
}

fn normalize_exact(path: &Path) -> String {
    let mut text = normalize_lexical(path).to_string_lossy().replace('\\', "/");
    while text.len() > 1 && text.ends_with('/') {
        text.pop();
    }
    if cfg!(windows) {
        text.make_ascii_lowercase();
    }
    text
}

fn normalize_prefix(path: &Path) -> String {
    let mut text = normalize_exact(path);
    if !text.ends_with('/') {
        text.push('/');
    }
    text
}

struct ScannerExclusions {
    exact_roots: std::collections::HashSet<String>,
    ancestors: Vec<String>,
}

impl ScannerExclusions {
    fn new(inner: &Arc<Mutex<Engine>>) -> Self {
        let mut exact_roots = std::collections::HashSet::new();
        let mut ancestors = Vec::new();
        let mut add_exact = |path: PathBuf| {
            exact_roots.insert(normalize_exact(&path));
            if let Ok(canonical) = path.canonicalize() {
                exact_roots.insert(normalize_exact(&canonical));
            }
        };
        let mut add_ancestor = |path: PathBuf| {
            let prefix = normalize_prefix(&path);
            if !ancestors.contains(&prefix) {
                ancestors.push(prefix);
            }
            if let Ok(canonical) = path.canonicalize() {
                let prefix = normalize_prefix(&canonical);
                if !ancestors.contains(&prefix) {
                    ancestors.push(prefix);
                }
            }
        };

        let home = dirs::home_dir();
        if let Some(ref home) = home {
            add_exact(home.clone());
            add_ancestor(home.join("Downloads"));
            add_ancestor(home.join("Documents").join("Codex"));
            add_ancestor(home.join(".t3"));
            add_ancestor(home.join(".g3"));
            add_ancestor(home.join(".g3code"));
        }
        add_exact(std::env::temp_dir());
        add_exact(PathBuf::from("/tmp"));
        add_exact(PathBuf::from("/private/tmp"));

        let (base_dir, custom_worktrees) = {
            let engine = inner.lock().unwrap();
            let custom = engine
                .state
                .options
                .preferences
                .get("worktree-directory")
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty());
            (engine.root.clone(), custom)
        };
        add_ancestor(base_dir.join("worktrees"));
        add_ancestor(base_dir);
        if let Some(custom) = custom_worktrees {
            let path = if let Some(rest) = custom.strip_prefix("~/") {
                home.as_ref().map(|h| h.join(rest))
            } else {
                Some(PathBuf::from(custom))
            };
            if let Some(path) =
                path.filter(|p| p.is_absolute() && !exact_roots.contains(&normalize_exact(p)))
            {
                add_ancestor(path);
            }
        }

        Self {
            exact_roots,
            ancestors,
        }
    }

    fn is_excluded(&self, path: &Path) -> bool {
        if self.exact_roots.contains(&normalize_exact(path)) {
            return true;
        }
        let prefix = normalize_prefix(path);
        self.ancestors.iter().any(|root| prefix.starts_with(root))
            || prefix.contains("/.t3/worktrees/")
            || prefix.contains("/.g3/worktrees/")
            || prefix.contains("/.g3code/worktrees/")
    }
}

enum GitKind {
    Repository,
    Worktree,
    NotGit,
}

fn is_linked_worktree_gitdir(path: &Path) -> bool {
    path.file_name().is_some()
        && path
            .parent()
            .and_then(Path::file_name)
            .is_some_and(|name| name.eq_ignore_ascii_case("worktrees"))
}

fn git_kind(folder: &Path) -> GitKind {
    let git_path = folder.join(".git");
    let Ok(meta) = std::fs::symlink_metadata(&git_path) else {
        return GitKind::NotGit;
    };
    if meta.is_dir() {
        return if git_path.join("HEAD").is_file() && git_path.join("objects").is_dir() {
            GitKind::Repository
        } else {
            GitKind::NotGit
        };
    }
    if !meta.is_file() {
        return GitKind::NotGit;
    }
    let Ok(file) = transcript::open(&git_path) else {
        return GitKind::NotGit;
    };
    let mut bytes = Vec::new();
    if file.take(4096).read_to_end(&mut bytes).is_err() {
        return GitKind::NotGit;
    }
    let pointer = String::from_utf8_lossy(&bytes);
    let Some(target) = pointer
        .lines()
        .find_map(|line| line.strip_prefix("gitdir:").map(str::trim))
        .filter(|target| !target.is_empty())
    else {
        return GitKind::NotGit;
    };
    let raw_target = Path::new(target);
    let git_dir = normalize_lexical(&if raw_target.is_absolute() {
        raw_target.to_path_buf()
    } else {
        folder.join(raw_target)
    });
    if is_linked_worktree_gitdir(&git_dir)
        || git_dir
            .canonicalize()
            .ok()
            .is_some_and(|canonical| is_linked_worktree_gitdir(&canonical))
    {
        return GitKind::Worktree;
    }
    if git_dir.join("HEAD").is_file() {
        GitKind::Repository
    } else {
        GitKind::NotGit
    }
}

pub(super) fn scan(inner: &Arc<Mutex<Engine>>, sources: &[String]) -> Result<Event> {
    let (found, mut truncated) = sessions(inner, sources)?;
    let exclusions = ScannerExclusions::new(inner);
    let mut projects = Vec::<HistoryProject>::new();
    let mut index = HashMap::new();
    let mut skipped = std::collections::HashSet::new();
    for item in found {
        if exclusions.is_excluded(&item.raw_folder) || exclusions.is_excluded(&item.folder) {
            continue;
        }
        let folder = item.folder;
        if skipped.contains(&folder) {
            continue;
        }
        let at = if let Some(&i) = index.get(&folder) {
            i
        } else {
            let git = match git_kind(&folder) {
                GitKind::Worktree => {
                    skipped.insert(folder);
                    continue;
                }
                GitKind::Repository => true,
                GitKind::NotGit => false,
            };
            if projects.len() == 512 {
                truncated = true;
                continue;
            }
            let repository = if git {
                repositories::identity(&folder)
            } else {
                None
            };
            let i = projects.len();
            index.insert(folder.clone(), i);
            projects.push(HistoryProject {
                folder,
                git,
                repository,
                latest: item.modified_ms / 1000,
                sources: Vec::new(),
                sessions: Vec::new(),
            });
            i
        };
        let project = &mut projects[at];
        project.sessions.push(item.id);
        if !project.sources.iter().any(|s| s == item.source) {
            project.sources.push(item.source.into());
        }
    }
    Ok(Event::SessionProjects(projects, truncated))
}

pub(super) fn selected(
    inner: &Arc<Mutex<Engine>>,
    sources: &[String],
    ids: Vec<Id>,
) -> Result<Event> {
    ensure!(
        !ids.is_empty() && ids.len() <= 4096,
        "Select projects to import."
    );
    let (found, _) = sessions(inner, sources)?;
    let exclusions = ScannerExclusions::new(inner);
    let mut found: HashMap<_, _> = found.into_iter().map(|item| (item.id, item)).collect();
    let mut selected = std::collections::HashSet::new();
    let mut imported = 0;
    let mut budget = IMPORT_BUDGET;
    let mut skipped = 0;
    let mut first = None;
    let mut existing = None;
    let mut projects = HashMap::new();
    for id in ids {
        if !selected.insert(id) {
            continue;
        }
        let Some(item) = found.remove(&id) else {
            skipped += 1;
            continue;
        };
        {
            let engine = inner.lock().unwrap();
            if engine.thread(item.id).is_ok() {
                if let Some(project) = engine.state.projects.iter().find(|p| p.path == item.folder)
                {
                    existing.get_or_insert(project.id);
                }
                continue;
            }
        }
        if exclusions.is_excluded(&item.raw_folder)
            || exclusions.is_excluded(&item.folder)
            || matches!(git_kind(&item.folder), GitKind::Worktree)
            || !item.file.canonicalize().is_ok_and(|p| p == item.file)
        {
            skipped += 1;
            continue;
        }
        let Ok(mut imported_thread) =
            read_with_budget(&item.file, item.id, &mut budget, Some(&item.raw_folder))
        else {
            skipped += 1;
            continue;
        };
        if item.source != imported_thread.source.provider
            || !item
                .raw_folder
                .canonicalize()
                .is_ok_and(|p| p == item.folder)
        {
            skipped += 1;
            continue;
        }
        imported_thread.source.provider = item.instance;
        let mut engine = inner.lock().unwrap();
        if engine.thread(item.id).is_ok() {
            continue;
        }
        let project = match projects.entry(item.folder.clone()) {
            std::collections::hash_map::Entry::Occupied(e) => *e.get(),
            std::collections::hash_map::Entry::Vacant(e) => {
                let added = engine.add_project(item.folder.clone(), None)?;
                *e.insert(added.id)
            }
        };
        ensure!(
            engine.cwd(Some(project), item.id)? == item.folder,
            "The import folder changed. Review projects again."
        );
        engine.import_thread(
            item.id,
            Some(project),
            imported_thread,
            Some(item.modified_ms / 1000),
        )?;
        first.get_or_insert(project);
        imported += 1;
    }
    Ok(Event::HistoryImported {
        first_project: first.or(existing),
        imported,
        skipped,
    })
}
