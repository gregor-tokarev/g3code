//! Import visible turns without borrowing or modifying the original agent session.
use crate::*;
use anyhow::bail;
use serde_json::Value;
use std::{
    collections::VecDeque,
    io::{BufRead, BufReader, Read},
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

pub(super) fn read(path: &Path, id: Id) -> Result<(Selection, Vec<Message>)> {
    let metadata = path.metadata()?;
    ensure!(
        metadata.is_file() && metadata.len() <= 4 * 1024 * 1024 * 1024,
        "Choose a JSONL file up to 4 GiB"
    );
    let mut file = BufReader::new(std::fs::File::open(path)?);
    let mut bytes = Vec::new();
    let mut recent: VecDeque<Message> = VecDeque::new();
    let mut first: Option<Message> = None;
    let mut kept = 0;
    let mut provider = None;
    let mut model = String::new();
    let mut last_record = None;
    let mut rows = 0;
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
        let kind = v["type"].as_str();
        let model_id = match kind {
            Some("turn_context") => v["payload"]["model"].as_str(),
            Some("assistant" | "message") if v["message"]["role"] == "assistant" => {
                v["message"]["model"].as_str()
            }
            _ => None,
        };
        if let Some(name) = model_id.map(str::trim).filter(|s| {
            !matches!(*s, "" | "<synthetic>" | "default")
                && !s.starts_with('-')
                && s.len() <= 512
                && !s.contains(char::is_control)
        }) {
            model = name.to_owned();
        }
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
    recent.push_front(first.context("No visible user messages in this session")?);
    // T3 Code 0.1.15 fills missing Codex history metadata with its bundled
    // model. Keep the choice stable across later provider catalog refreshes.
    let provider = provider.context("No supported messages in this session")?;
    if provider == "Codex" && model.is_empty() {
        model = "gpt-6-astra".into();
    }
    Ok((
        Selection {
            provider: provider.to_owned(),
            model,
            ..Default::default()
        },
        recent.into(),
    ))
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
fn session_folder(file: &Path) -> Option<PathBuf> {
    let input = BufReader::new(std::fs::File::open(file).ok()?.take(256 * 1024));
    for line in input.split(b'\n').take(16).flatten() {
        let Ok(meta) = serde_json::from_slice::<Metadata>(&line) else {
            continue;
        };
        if let Some(path) = meta.cwd.or_else(|| meta.payload.and_then(|v| v.cwd))
            && path.is_absolute()
            && path.is_dir()
        {
            return path.canonicalize().ok();
        }
    }
    None
}

impl Engine {
    pub(super) fn import_thread(
        &mut self,
        id: Id,
        project: Option<Id>,
        source: Selection,
        messages: Vec<Message>,
        history_time: Option<i64>,
    ) -> Result<Thread> {
        ensure!(self.thread(id).is_err(), "Thread already exists");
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
            checkout_selected: Some(false),
            has_completed_run: Some(false),
            last_error: Some(
                messages
                    .last()
                    .is_some_and(|m| matches!(m.role, Role::Error)),
            ),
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
        self.db.fork(&thread, &messages)?;
        self.publish(thread.clone(), None);
        Ok(thread)
    }
}

struct Session {
    id: Id,
    folder: PathBuf,
    source: &'static str,
    file: PathBuf,
    modified: i64,
}

// Session files and messages stay on the machine where the agent ran. Only
// the selected IDs are resolved to files on the second pass.
fn sessions(inner: &Arc<Mutex<Engine>>, sources: &[String]) -> Result<(Vec<Session>, bool)> {
    use sha2::{Digest, Sha256};
    let home = dirs::home_dir().context("Cannot locate home directory")?;
    let mut files = vec![];
    let mut limit = 50_000usize;
    let mut truncated = false;
    for (name, env, default, subdir) in [
        ("Claude", "CLAUDE_CONFIG_DIR", ".claude", "projects"),
        ("Codex", "CODEX_HOME", ".codex", "sessions"),
        ("Pi", "PI_CODING_AGENT_DIR", ".pi/agent", "sessions"),
    ] {
        if !sources.iter().any(|s| s == name) {
            continue;
        }
        let enabled = {
            let engine = inner.lock().unwrap();
            let settings = &engine.state.options.preferences;
            engine.state.providers.iter().any(|p| {
                p.driver_name() == name
                    && settings
                        .get(&format!("agent.{}", p.name))
                        .is_none_or(|on| on != "false")
            })
        };
        if !enabled {
            continue;
        }
        let base = std::env::var_os(env)
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(default))
            .join(subdir);
        if !base.is_dir() {
            continue;
        }
        let entries = ignore::WalkBuilder::new(base)
            .standard_filters(false)
            .max_depth(Some(5))
            .follow_links(false)
            .filter_entry(|e| e.file_name() != "subagents")
            .build();
        for entry in entries.flatten() {
            if limit == 0 {
                truncated = true;
                break;
            }
            limit -= 1;
            if !entry.file_type().is_some_and(|t| t.is_file())
                || entry.path().extension().is_none_or(|s| s != "jsonl")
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
                files.push((time.as_secs() as i64, name, entry.into_path()));
            }
        }
    }
    files.sort_unstable_by(|a, b| b.cmp(a));
    truncated |= files.len() > 4096;
    let mut result = Vec::new();
    for (modified, source, file) in files.into_iter().take(4096) {
        let Some(folder) = session_folder(&file) else {
            continue;
        };
        let mut hasher = Sha256::new();
        for field in [
            source.as_bytes(),
            folder.as_os_str().as_encoded_bytes(),
            file.as_os_str().as_encoded_bytes(),
        ] {
            hasher.update(field);
            hasher.update([0]);
        }
        let mut id = [0; 16];
        id.copy_from_slice(&hasher.finalize()[..16]);
        result.push(Session {
            id: Id::from_bytes(id),
            folder,
            source,
            file,
            modified,
        });
    }
    Ok((result, truncated))
}

pub(super) fn scan(inner: &Arc<Mutex<Engine>>, sources: &[String]) -> Result<Event> {
    let (found, mut truncated) = sessions(inner, sources)?;
    let mut projects = Vec::<HistoryProject>::new();
    let mut index = HashMap::new();
    for item in found {
        let folder = item.folder;
        let at = if let Some(&i) = index.get(&folder) {
            i
        } else {
            if projects.len() == 512 {
                truncated = true;
                continue;
            }
            // An empty .git directory is not a checkout, and a worktree's
            // .git can be a file. Let Git validate the working directory.
            let git = folder.ancestors().any(|p| p.join(".git").exists())
                && workspace::run_with_timeout(
                    &folder,
                    "git",
                    &["rev-parse", "--is-inside-work-tree"],
                    Some(1024),
                    3,
                )
                .ok()
                .flatten()
                .is_some_and(|out| out.trim() == "true");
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
                latest: item.modified,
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
    let mut selected: std::collections::HashSet<_> = ids.into_iter().collect();
    let mut imported = 0;
    let mut skipped = 0;
    let mut first = None;
    let mut existing = None;
    let mut projects = HashMap::new();
    for item in found {
        if !selected.remove(&item.id) {
            continue;
        }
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
        let Ok((source, messages)) = read(&item.file, item.id) else {
            skipped += 1;
            continue;
        };
        if item.source != source.provider
            || session_folder(&item.file).as_ref() != Some(&item.folder)
        {
            skipped += 1;
            continue;
        }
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
            source,
            messages,
            Some(item.modified),
        )?;
        first.get_or_insert(project);
        imported += 1;
    }
    Ok(Event::HistoryImported {
        first_project: first.or(existing),
        imported,
        skipped: skipped + selected.len(),
    })
}
