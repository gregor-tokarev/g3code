use crate::{
    checkpoints::{self, FileState},
    protocol::*,
};
use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Serialize, de::DeserializeOwned};
use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
};

fn take_setting<T: DeserializeOwned>(
    settings: &mut HashMap<String, String>,
    key: &str,
) -> Result<Option<T>> {
    settings
        .remove(key)
        .map(|raw| serde_json::from_str(&raw).context("Reading workspace data"))
        .transpose()
}

// Fast-path check for whether `root` sits inside a Git work tree without
// spawning a synchronous `git` subprocess on startup. Only fall back to
// `scratch::workspace_root` (which handles GIT_CEILING_DIRECTORIES, bare
// repos and worktree `.git` files) when an ancestor actually has a `.git`.
fn fast_scratch_workspace_root(root: &Path) -> Option<PathBuf> {
    if root
        .ancestors()
        .any(|dir| std::fs::symlink_metadata(dir.join(".git")).is_ok())
    {
        super::scratch::workspace_root(root)
    } else {
        Some(root.join("scratch"))
    }
}

#[cfg(unix)]
fn ensure_private_dir(root: &Path, purpose: &str) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mode = root.metadata()?.permissions().mode();
    anyhow::ensure!(
        mode & 0o077 == 0,
        "Your server data folder ({}) must be private (run `chmod 700 {}`) before you can store {purpose}.",
        root.display(),
        root.display(),
    );
    Ok(())
}

pub struct Store(Connection);
mod attachments;
mod usage;
impl Store {
    pub fn open(root: &Path) -> Result<Self> {
        let mut dir = std::fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut dir, 0o700);
        dir.recursive(true).create(root)?;
        let db = Connection::open(root.join("workspace.sqlite3"))?;
        db.execute_batch(
            "PRAGMA foreign_keys=ON;
             PRAGMA synchronous=NORMAL;
             PRAGMA mmap_size=67108864;
             PRAGMA temp_store=MEMORY;",
        )?;
        let version: i64 = db.query_row("PRAGMA user_version;", [], |row| row.get(0))?;
        if version < 1 {
            db.execute_batch(
                "PRAGMA journal_mode=WAL;
                 CREATE TABLE IF NOT EXISTS projects(id TEXT PRIMARY KEY, data TEXT NOT NULL);
                 CREATE TABLE IF NOT EXISTS managed_worktrees(id TEXT PRIMARY KEY, data TEXT NOT NULL);
                 CREATE TABLE IF NOT EXISTS threads(id TEXT PRIMARY KEY, data TEXT NOT NULL);
                 CREATE TABLE IF NOT EXISTS messages(id TEXT PRIMARY KEY, thread TEXT NOT NULL REFERENCES threads(id) ON DELETE CASCADE, data TEXT NOT NULL);
                 CREATE INDEX IF NOT EXISTS timeline ON messages(thread);
                 CREATE TABLE IF NOT EXISTS turn_diffs(
                     turn TEXT PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
                     patch TEXT NOT NULL, ignore_space TEXT
                 );
                 CREATE TABLE IF NOT EXISTS settings(id TEXT PRIMARY KEY, data TEXT NOT NULL);
                 PRAGMA user_version=1;",
            )?;
        }
        if version < 2 {
            db.execute_batch(
                "BEGIN;
                 CREATE TABLE turn_snapshots(
                     turn TEXT PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
                     cwd TEXT NOT NULL, pending TEXT
                 );
                 CREATE TABLE turn_files(
                     turn TEXT NOT NULL REFERENCES turn_snapshots(turn) ON DELETE CASCADE,
                     path TEXT NOT NULL, bytes BLOB, mode INTEGER,
                     PRIMARY KEY(turn, path)
                 ) WITHOUT ROWID;
                 PRAGMA user_version=2;
                 COMMIT;",
            )?;
        }
        if version < 3 {
            usage::migrate(&db)?;
        }
        db.execute_batch(
            "CREATE INDEX IF NOT EXISTS managed_worktree_path ON managed_worktrees(json_extract(data,'$.candidate.path'));
             CREATE TABLE IF NOT EXISTS native_points(
                 message TEXT PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
                 provider TEXT NOT NULL, driver TEXT NOT NULL, cwd TEXT NOT NULL,
                 session TEXT NOT NULL, cursor TEXT NOT NULL
             ) WITHOUT ROWID;",
        )?;
        Ok(Self(db))
    }

    fn list<T: DeserializeOwned>(
        &self,
        query: &str,
        args: impl rusqlite::Params,
    ) -> Result<Vec<T>> {
        let mut stmt = self.0.prepare(query)?;
        stmt.query_map(args, |row| row.get::<_, String>(0))?
            .map(|row| serde_json::from_str(&row?).context("Reading workspace data"))
            .collect()
    }

    pub fn load(&self, root: &Path) -> Result<Snapshot> {
        let mut settings = HashMap::<String, String>::with_capacity(5);
        {
            let mut stmt = self.0.prepare(
                "SELECT id, data FROM settings WHERE id IN ('global','stash','text-generators','quota-sources','agents','environment-id')",
            )?;
            for row in stmt.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })? {
                let (id, data) = row?;
                settings.insert(id, data);
            }
        }
        let quota_sources =
            take_setting::<Vec<crate::quota::Config>>(&mut settings, "quota-sources")?
                .unwrap_or_default()
                .into_iter()
                .map(|q| q.public)
                .collect();
        let generators = take_setting(&mut settings, "text-generators")?.unwrap_or_default();
        let options = take_setting(&mut settings, "global")?.unwrap_or_else(|| Options {
            // Settings can be edited before setup finishes.
            ignore_whitespace: true,
            ..Default::default()
        });
        let stash = take_setting(&mut settings, "stash")?.unwrap_or_default();
        let custom_agents = take_setting(&mut settings, "agents")?.unwrap_or_default();
        let providers = crate::provider::discover(custom_agents, self)?;
        let environment_id = match take_setting(&mut settings, "environment-id")? {
            Some(id) => id,
            None => {
                let id = Id::new_v4();
                self.put("settings", "environment-id", &id)?;
                id
            }
        };
        let mut state = Snapshot {
            environment_id,
            multiple_models: true,
            thread_transcripts: true,
            model_prices: true,
            usage_history: Some(self.usage_permissions(&providers)?),
            project_view: true,
            file_uploads: true,
            direct_upload_bytes: MAX_DIRECT_FILE_BYTES,
            triage_version: Some(env!("CARGO_PKG_VERSION").into()),
            thread_groups: true,
            live_turn_diff: true,
            pull_actions: true,
            suggestions: Default::default(),
            links: vec![],
            quota_sources,
            generators,
            client_scopes: None,
            exhausted_until: Default::default(),
            machine: String::new(),
            machine_kind: crate::resources::machine::detect(),
            server_os: std::env::consts::OS.into(),
            time_zone: std::env::var("TZ")
                .ok()
                .filter(|tz| !tz.starts_with('/') && tz.contains('/'))
                .or_else(|| iana_time_zone::get_timezone().ok())
                .unwrap_or_default(),
            server_arch: std::env::consts::ARCH.into(),
            server_version: env!("CARGO_PKG_VERSION").into(),
            local_protocol: crate::LOCAL_PROTOCOL_VERSION,
            cancel_git: true,
            scratch_workspace_root: fast_scratch_workspace_root(root),
            projects: self.list("SELECT data FROM projects ORDER BY rowid", [])?,
            threads: self.list(
                "SELECT data FROM threads ORDER BY json_extract(data,'$.updated') DESC, rowid DESC",
                [],
            )?,
            options,
            providers,
            stash,
        };
        // The timeline index locates one row without reading a conversation into memory.
        // Imported conversations start at their first user message, forks at the fork.
        let mut first_message = self.0.prepare_cached(
            "SELECT json_extract(data, '$.timestamp') FROM messages WHERE thread=?1 ORDER BY rowid LIMIT 1"
        )?;
        for t in &mut state.threads {
            if t.created_at_ms.is_none() {
                let first = if t.unsent || t.parent.is_some() {
                    None
                } else {
                    first_message
                        .query_row([t.id.to_string()], |row| row.get::<_, Option<i64>>(0))
                        .optional()?
                        .flatten()
                };
                t.created_at_ms = Some(first.unwrap_or(t.updated).saturating_mul(1000));
            }
            if !t.unsent && t.latest_user_at.is_none() {
                t.latest_user_at = self.latest_user_at(t.id)?;
            }
            if t.has_completed_run.is_none() {
                let (imported, finished) = self.latest_run(t.id)?;
                t.has_completed_run = Some(!t.has_live_provider() && finished);
                if imported && t.checkout_selected.is_none() {
                    t.checkout_selected = Some(false);
                }
            }
            if t.last_error.is_none() {
                t.last_error = Some(self.last_message_failed(t.id)?);
            }
            if t.unread.is_none() {
                t.unread = Some(
                    t.can_mark_read()
                        && state
                            .options
                            .preferences
                            .get(&format!("unread.{}", t.id))
                            .is_some_and(|v| v == "true"),
                );
            }
            if t.usage_by_provider.is_empty() {
                t.usage_by_provider
                    .insert(t.selection.provider.clone(), t.usage);
            }
            if t.has_live_provider() {
                if let Some(turn) = t.active_turn {
                    self.recover_checkpoint(t, turn, root)?;
                }
                let notice = if t.background_only {
                    "Background work stopped when the server closed."
                } else {
                    "The server stopped during this turn. Resume the queue or send a message to continue."
                };
                t.running = false;
                t.background_only = false;
                t.background_edits = false;
                t.active_turn = None;
                t.last_error = Some(true);
                t.has_completed_run = Some(true);
                t.unread = Some(!t.side_chat);
                t.pause_active_goal();
                // A background activity can belong to an earlier prompt.
                // Repair all live rows in the same transaction as the notice.
                let mut rows: Vec<Message> = self.list(
                    "SELECT data FROM messages WHERE thread=?1
                     AND json_extract(data,'$.activity_status')='Pending'
                     AND json_extract(data,'$.role')='Activity'
                     AND NOT coalesce(json_extract(data,'$.imported'),0)",
                    [t.id.to_string()],
                )?;
                for row in &mut rows {
                    row.mark_interrupted();
                }
                rows.push(Message::new(t.id, Role::Notice, notice));
                self.save_threads(std::slice::from_ref(t), &rows)?;
            }
        }
        Ok(state)
    }

    fn latest_user_at(&self, id: Id) -> Result<Option<i64>> {
        let mut query = self.0.prepare_cached(
            "SELECT json_extract(data, '$.timestamp') FROM messages WHERE thread=?1
             AND json_extract(data, '$.role') = 'User'
             AND NOT coalesce(json_extract(data, '$.agent_origin'), 0)
             ORDER BY rowid DESC LIMIT 1",
        )?;
        Ok(query
            .query_row([id.to_string()], |row| row.get(0))
            .optional()?)
    }

    // Older profiles have no summary. An imported answer can look like a
    // completed run, but no live provider has run behind that transcript yet.
    fn latest_run(&self, id: Id) -> Result<(bool, bool)> {
        let mut query = self.0.prepare_cached(
            "SELECT coalesce(json_extract(data,'$.imported'),0), json_extract(data,'$.role')
             FROM messages WHERE thread=?1 ORDER BY rowid DESC LIMIT 1",
        )?;
        let last = query
            .query_row([id.to_string()], |row| {
                Ok((row.get::<_, bool>(0)?, row.get::<_, String>(1)?))
            })
            .optional()?;
        Ok(match last {
            Some((imported, role)) => (
                imported,
                !imported && matches!(role.as_str(), "Assistant" | "Activity" | "Error" | "Plan"),
            ),
            None => (false, false),
        })
    }

    // Use the timeline index to recover an older thread's status without
    // deserializing its history or copying the response text into a snapshot.
    fn last_message_failed(&self, id: Id) -> Result<bool> {
        let mut query = self.0.prepare_cached(
            "SELECT COALESCE((SELECT json_extract(data, '$.role') = 'Error'
             FROM messages WHERE thread = ?1 ORDER BY rowid DESC LIMIT 1), 0)",
        )?;
        Ok(query.query_row([id.to_string()], |row| row.get(0))?)
    }

    pub(super) fn activity(&self, id: Id, waiting: bool) -> Result<ThreadActivity> {
        let mut statement = self.0.prepare_cached(
            "SELECT COUNT(*), COALESCE((SELECT json_extract(data,'$.agent_origin')
             FROM messages WHERE thread=?1 AND json_extract(data,'$.role')='User'
             ORDER BY rowid LIMIT 1),0) FROM messages WHERE thread=?1",
        )?;
        Ok(statement.query_row([id.to_string()], |row| {
            Ok(ThreadActivity {
                item_count: row.get(0)?,
                agent_origin: row.get(1)?,
                waiting,
            })
        })?)
    }

    pub fn history(&self, id: Id) -> Result<Vec<Message>> {
        self.list(
            "SELECT data FROM messages WHERE thread=?1 ORDER BY rowid",
            [id.to_string()],
        )
    }

    pub(super) fn reference_items(
        &self,
        id: Id,
        before: Option<i64>,
        limit: usize,
        chars: usize,
        mut remaining: usize,
    ) -> Result<(Vec<ThreadItem>, Option<i64>)> {
        // Keyset pagination stays stable when a running thread appends a
        // message. Never deserialize file lists, HTML renders or activity.
        let mut query=self.0.prepare_cached("SELECT rowid,json_extract(data,'$.timestamp'),
            json_extract(data,'$.role'),json_extract(data,'$.text') FROM messages
            WHERE thread=?1 AND rowid<?2 AND json_extract(data,'$.role') IN ('User','Assistant','Plan')
            ORDER BY rowid DESC LIMIT ?3")?;
        let mut rows = query.query(params![
            id.to_string(),
            before.unwrap_or(i64::MAX),
            i64::try_from(limit + 1)?
        ])?;
        let mut items: Vec<ThreadItem> = vec![];
        let mut cursor = None;
        while let Some(row) = rows.next()? {
            if items.len() == limit {
                cursor = items.last().map(|item| item.position);
                break;
            }
            let role = match row.get_ref(2)?.as_str()? {
                "User" => Role::User,
                "Assistant" => Role::Assistant,
                "Plan" => Role::Plan,
                _ => continue,
            };
            let raw = row.get_ref(3)?.as_str()?;
            let mut text = if matches!(role, Role::User) {
                prompt_label(raw)
            } else {
                raw.to_owned()
            };
            let truncated = if let Some((offset, _)) = text.char_indices().nth(chars) {
                text.truncate(offset);
                true
            } else {
                false
            };
            let Some(left) = remaining.checked_sub(text.len()) else {
                cursor = items.last().map(|item| item.position);
                break;
            };
            remaining = left;
            items.push(ThreadItem {
                position: row.get(0)?,
                timestamp: row.get(1)?,
                role,
                text,
                truncated,
            });
        }
        items.reverse();
        Ok((items, cursor))
    }

    pub fn transcript_entries(&self, id: Id, limit: usize) -> Result<Vec<TranscriptEntry>> {
        let mut query = self
            .0
            .prepare_cached("SELECT data FROM messages WHERE thread=?1 ORDER BY rowid")?;
        let mut rows = query.query([id.to_string()])?;
        let mut entries = Vec::new();
        let mut remaining = limit;
        while let Some(row) = rows.next()? {
            let json = row.get_ref(0)?.as_bytes()?;
            remaining = remaining
                .checked_sub(json.len())
                .context("This thread exceeds the attachment size limit. Try a shorter thread.")?;
            entries.push(serde_json::from_slice(json)?);
        }
        Ok(entries)
    }

    pub fn latest_interruption(&self, thread: Id, notice: Id) -> Result<Vec<Message>> {
        let mut rows: Vec<Message> = self.list(
            "SELECT data FROM messages WHERE thread = ?1 ORDER BY rowid DESC LIMIT 2",
            [thread.to_string()],
        )?;
        anyhow::ensure!(
            rows.first().is_some_and(|m| m.id == notice
                && matches!(m.role, Role::Notice)
                && m.text == "Turn interrupted"),
            "The interrupted turn is no longer the latest turn."
        );
        rows.reverse();
        Ok(rows)
    }

    pub fn search(&self, text: &str) -> Result<Vec<Id>> {
        let mut stmt = self.0.prepare("SELECT id FROM threads WHERE instr(lower(json_extract(data,'$.title')),lower(?1))
            UNION SELECT thread FROM messages WHERE instr(lower(json_extract(data,'$.text')),lower(?1))")?;
        stmt.query_map([text], |row| row.get::<_, String>(0))?
            .map(|r| Ok(r?.parse()?))
            .collect()
    }

    pub fn promote(&self, thread: &Thread, project: &Project) -> Result<()> {
        self.save_workspace(std::slice::from_ref(thread), Some(project))
    }
    pub(super) fn save_workspace(
        &self,
        threads: &[Thread],
        project: Option<&Project>,
    ) -> Result<()> {
        let tx = self.0.unchecked_transaction()?;
        if let Some(project) = project {
            self.project(project)?;
        }
        for thread in threads {
            self.put("threads", &thread.id.to_string(), thread)?;
        }
        tx.commit()?;
        Ok(())
    }
    pub fn project(&self, p: &Project) -> Result<()> {
        self.put("projects", &p.id.to_string(), p)
    }
    pub(super) fn quota_sources(&self) -> Result<Vec<crate::quota::Config>> {
        Ok(self
            .list("SELECT data FROM settings WHERE id='quota-sources'", [])?
            .pop()
            .unwrap_or_default())
    }
    pub(super) fn save_quota_sources(&self, sources: &[crate::quota::Config]) -> Result<()> {
        self.put("settings", "quota-sources", &sources)
    }
    pub fn providers(&self) -> Result<Vec<Provider>> {
        crate::provider::discover(
            self.list("SELECT data FROM settings WHERE id='agents'", [])?
                .pop()
                .unwrap_or_default(),
            self,
        )
    }
    // The private environment never participates in Snapshots, public Options or
    // provider manifests. Only the owning server can read a value back for launch.
    pub fn provider_runtime(&self, name: &str) -> Result<BTreeMap<String, String>> {
        Ok(self
            .list(
                "SELECT data FROM settings WHERE id=?1",
                [format!("runtime.{name}")],
            )?
            .pop()
            .unwrap_or_default())
    }
    pub fn save_provider_runtime(
        &self,
        name: &str,
        fields: &BTreeMap<String, String>,
    ) -> Result<()> {
        self.put("settings", &format!("runtime.{name}"), fields)
    }
    pub fn clear_provider_runtime(&self, name: &str) -> Result<()> {
        self.0.execute(
            "DELETE FROM settings WHERE id=?1",
            [format!("runtime.{name}")],
        )?;
        Ok(())
    }

    pub fn reset_provider(&self, name: &str, options: &Options) -> Result<Vec<Provider>> {
        let tx = self.0.unchecked_transaction()?;
        self.clear_provider_runtime(name)?;
        self.save_provider_variables(name, &BTreeMap::new())?;
        self.options(options)?;
        let providers = self.providers()?;
        tx.commit()?;
        Ok(providers)
    }

    pub fn provider_variables(&self, name: &str) -> Result<BTreeMap<String, String>> {
        Ok(self
            .list(
                "SELECT data FROM settings WHERE id=?1",
                [format!("private-provider.{name}")],
            )?
            .pop()
            .unwrap_or_default())
    }

    pub fn save_provider_variables(
        &self,
        name: &str,
        variables: &BTreeMap<String, String>,
    ) -> Result<()> {
        let id = format!("private-provider.{name}");
        if variables.is_empty() {
            self.0.execute("DELETE FROM settings WHERE id=?1", [&id])?;
            return Ok(());
        }
        #[cfg(unix)]
        {
            let root = self
                .0
                .path()
                .and_then(|p| Path::new(p).parent())
                .context("Missing private storage directory")?;
            ensure_private_dir(root, "environment variables")?;
        }
        anyhow::ensure!(
            variables.len() <= 256,
            "Use at most 256 environment variables."
        );
        for (key, value) in variables {
            anyhow::ensure!(
                valid_provider_variable(key),
                "Use a valid environment variable name."
            );
            anyhow::ensure!(
                !value.contains('\0') && value.len() <= 65536,
                "Variable values must be at most 64 KiB and have no NUL characters."
            );
        }
        self.put("settings", &id, variables)
    }

    pub fn activate_provider(
        &self,
        provider: &Provider,
        variables: &BTreeMap<String, String>,
        runtime: BTreeMap<String, String>,
    ) -> Result<()> {
        let tx = self.0.unchecked_transaction()?;
        let name = &provider.name;
        anyhow::ensure!(
            self.provider_variables(name)?.is_empty() && self.provider_runtime(name)?.is_empty(),
            "This provider already has saved settings. Choose a different instance ID."
        );
        self.save_provider_variables(name, variables)?;
        for (key, value) in runtime {
            crate::provider::Runtime::save(self, provider, key, value)?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn agents(
        &self,
        agents: &[Provider],
        name: &str,
        variables: &BTreeMap<String, String>,
        mut runtime: BTreeMap<String, String>,
    ) -> Result<()> {
        let tx = self.0.unchecked_transaction()?;
        self.put("settings", "agents", &agents)?;
        self.clear_provider_runtime(name)?;
        self.save_provider_variables(name, variables)?;
        if let Some(instance) = agents.iter().find(|p| p.name == name) {
            for key in ["binary", "args", "compact", "home", "shadow"] {
                if let Some(value) = runtime.remove(key) {
                    crate::provider::Runtime::save(self, instance, key.to_owned(), value)?;
                }
            }
        }
        tx.commit()?;
        Ok(())
    }
    pub fn stash(&self, stash: &[StashedPrompt], thread: Option<&Thread>) -> Result<()> {
        let tx = self.0.unchecked_transaction()?;
        self.put("settings", "stash", &stash)?;
        if let Some(t) = thread {
            self.put("threads", &t.id.to_string(), t)?;
        }
        tx.commit()?;
        Ok(())
    }
    // A pending row holds the dispatch baseline. Finishing replaces it with
    // just the original bytes of changed files. SQL NULL means absent, unlike
    // a zero-length blob. Deleting a message cascades through both tables.
    fn snapshot_files<'a>(
        &self,
        turn: Id,
        cwd: &Path,
        pending: Option<String>,
        files: impl Iterator<Item = (&'a PathBuf, Option<&'a FileState>)>,
    ) -> Result<()> {
        let turn = turn.to_string();
        self.0.execute(
            "INSERT OR REPLACE INTO turn_snapshots(turn,cwd,pending) VALUES(?1,?2,?3)",
            params![
                turn,
                cwd.to_str().context("Invalid workspace path")?,
                pending
            ],
        )?;
        let mut insert = self
            .0
            .prepare("INSERT INTO turn_files(turn,path,bytes,mode) VALUES(?1,?2,?3,?4)")?;
        for (path, state) in files {
            insert.execute(params![
                turn,
                path.to_str().context("Invalid file path")?,
                state.map(|f| &f.bytes),
                state.map(|f| f.mode)
            ])?;
        }
        Ok(())
    }

    pub fn baseline(&self, turn: Id, before: &checkpoints::Snapshot) -> Result<()> {
        let tx = self.0.unchecked_transaction()?;
        self.snapshot_files(
            turn,
            &before.cwd,
            Some(serde_json::to_string(&before.checkout)?),
            before.files.iter().map(|(p, f)| (p, Some(f))),
        )?;
        Ok(tx.commit()?)
    }

    pub fn discard_baseline(&self, turn: Id) -> Result<()> {
        self.0.execute(
            "DELETE FROM turn_snapshots WHERE turn=?1 AND pending IS NOT NULL",
            [turn.to_string()],
        )?;
        Ok(())
    }

    fn recover_checkpoint(&self, t: &mut Thread, turn: Id, root: &Path) -> Result<()> {
        let pending: Option<(String, String)> = self
            .0
            .query_row(
                "SELECT cwd,pending FROM turn_snapshots WHERE turn=?1 AND pending IS NOT NULL",
                [turn.to_string()],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let Some((cwd, checkout)) = pending else {
            return Ok(());
        };
        let cwd = PathBuf::from(cwd);
        if t.cwd.canonicalize().ok().as_ref() == Some(&cwd) {
            let files = self
                .0
                .prepare("SELECT path,bytes,mode FROM turn_files WHERE turn=?1")?
                .query_map([turn.to_string()], |row| {
                    Ok((
                        PathBuf::from(row.get::<_, String>(0)?),
                        FileState {
                            bytes: row.get(1)?,
                            mode: row.get(2)?,
                        },
                    ))
                })?
                .collect::<rusqlite::Result<_>>()?;
            let before = checkpoints::Snapshot {
                cwd,
                data_dir: root.to_owned(),
                checkout: serde_json::from_str(&checkout)?,
                files,
            };
            if let Some(patch) = std::sync::Arc::new(before).interrupted() {
                let tx = self.0.unchecked_transaction()?;
                self.checkpoint(t, turn, &patch)?;
                self.put("threads", &t.id.to_string(), t)?;
                return Ok(tx.commit()?);
            }
        }
        self.discard_baseline(turn)
    }

    // Always called inside the transaction that publishes the thread.
    fn checkpoint(&self, t: &mut Thread, turn: Id, patch: &checkpoints::Patch) -> Result<()> {
        self.snapshot_files(
            turn,
            &patch.cwd,
            None,
            patch.restore.iter().map(|(p, f)| (p, f.as_ref())),
        )?;
        self.0.execute(
            "INSERT INTO turn_diffs(turn,patch,ignore_space) VALUES(?1,?2,?3)
             ON CONFLICT(turn) DO UPDATE SET patch=excluded.patch,ignore_space=excluded.ignore_space",
            params![turn.to_string(), patch.full, patch.ignore_space],
        )?;
        // Replace the provisional foreground diff, never add a second turn.
        if t.checkpoints.last().is_some_and(|c| c.turn == turn) {
            t.checkpoints.pop();
        }
        t.checkpoints.push(TurnCheckpoint {
            turn,
            background: t.background_edits,
            can_rollback: !t.background_edits
                && !patch.checkout_changed
                && (t.project.is_none() || patch.branch.as_ref().is_some_and(|b| !b.is_empty())),
            branch: patch.branch.clone(),
            changes: Some(patch.summary()),
            number: t.checkpoints.last().map_or(1, |c| c.number + 1),
            completed: now(),
        });
        Ok(())
    }

    pub(crate) fn native_point(
        &self,
        thread: &Thread,
        through: Id,
        provider: &Provider,
    ) -> Result<Option<crate::handoff::Point>> {
        let row: Option<(String, String)> = self
            .0
            .query_row(
                "SELECT n.session,n.cursor FROM native_points n JOIN messages m ON n.message=m.id
             WHERE m.thread=?1 AND m.id=?2 AND n.provider=?3 AND n.driver=?4 AND n.cwd=?5",
                params![
                    thread.id.to_string(),
                    through.to_string(),
                    provider.name,
                    provider.driver_name(),
                    thread.cwd.to_str()
                ],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        Ok(row.and_then(|(session, cursor)| {
            Some(crate::handoff::Point {
                session: session.parse().ok()?,
                through: cursor.parse().ok()?,
            })
        }))
    }

    pub fn finish_turn<'a>(
        &self,
        thread: &mut Thread,
        turn: Id,
        partial: impl Iterator<Item = &'a Message>,
        notice: Option<&Message>,
        patch: Option<&checkpoints::Patch>,
        native: Option<(&str, crate::handoff::Point)>,
    ) -> Result<()> {
        let tx = self.0.unchecked_transaction()?;
        for message in partial {
            self.message(message)?;
        }
        if let Some(patch) = patch {
            self.checkpoint(thread, turn, patch)?;
        } else {
            self.discard_baseline(turn)?;
        }
        if thread.active_turn.is_none() {
            thread.background_edits = false;
        }
        if let Some(message) = notice {
            self.message(message)?;
        } else if let Some((driver, point)) = native
            && let Some(cwd) = thread.cwd.to_str()
            && thread
                .sessions
                .get(&thread.selection.provider)
                .and_then(|id| id.parse().ok())
                == Some(point.session)
        {
            // Rewind retains the very last row. "Fork from this response"
            // retains the reply before any trailing notices or background
            // status rows. Never step over a user answer or foreground work.
            self.0.execute(
                "INSERT OR REPLACE INTO native_points(message,provider,driver,cwd,session,cursor)
                 SELECT id,?1,?2,?3,?4,?5 FROM messages
                 WHERE thread=?6 AND rowid > (SELECT rowid FROM messages WHERE id=?7 AND thread=?6)
                   AND (rowid=(SELECT max(rowid) FROM messages WHERE thread=?6)
                     OR (rowid=(SELECT max(rowid) FROM messages WHERE thread=?6
                                  AND (json_extract(data,'$.question') IS NOT NULL
                                    OR (json_extract(data,'$.role')!='Notice'
                                      AND NOT (json_extract(data,'$.role')='Activity'
                                        AND json_extract(data,'$.activity_kind') IS 'Background'))))
                         AND json_extract(data,'$.role') IN ('Assistant','Plan')))",
                params![
                    thread.selection.provider,
                    driver,
                    cwd,
                    point.session.to_string(),
                    point.through.to_string(),
                    thread.id.to_string(),
                    turn.to_string()
                ],
            )?;
        }
        self.put("threads", &thread.id.to_string(), thread)?;
        Ok(tx.commit()?)
    }

    fn restore_files(&self, t: &Thread, turns: &[Id], root: &Path) -> Result<()> {
        let cwd = t
            .cwd
            .canonicalize()
            .context("Workspace folder is missing")?;
        let mut files = BTreeMap::new();
        let mut read = self
            .0
            .prepare("SELECT path,bytes,mode FROM turn_files WHERE turn=?1")?;
        // Newest first. Only the earliest preimage of each path needs to
        // reach disk, including paths created and then deleted across turns.
        for turn in turns {
            let turn = turn.to_string();
            let saved: Option<String> = self
                .0
                .query_row(
                    "SELECT s.cwd FROM turn_snapshots s JOIN messages m ON m.id=s.turn
                 WHERE s.turn=?1 AND m.thread=?2 AND s.pending IS NULL",
                    params![turn, t.id.to_string()],
                    |row| row.get(0),
                )
                .optional()?;
            anyhow::ensure!(
                saved.as_deref().map(Path::new) == Some(&cwd),
                "A file snapshot is missing or belongs to another workspace."
            );
            let mut rows = read.query([turn])?;
            while let Some(row) = rows.next()? {
                let path = PathBuf::from(row.get::<_, String>(0)?);
                let state = match row.get(1)? {
                    Some(bytes) => Some(FileState {
                        bytes,
                        mode: row.get(2)?,
                    }),
                    None => None,
                };
                files.insert(path, state);
            }
        }
        checkpoints::restore(&cwd, root, files)
    }

    pub fn turn_diff(&self, id: Id, turn: Id, ignore: bool) -> Result<String> {
        let raw = self.0.query_row(
            "SELECT CASE WHEN ?3 THEN COALESCE(d.ignore_space,d.patch) ELSE d.patch END
             FROM turn_diffs d JOIN messages m ON m.id=d.turn WHERE d.turn=?1 AND m.thread=?2",
            params![turn.to_string(), id.to_string(), ignore],
            |row| row.get(0),
        )?;
        Ok(crate::checkpoints::review_path_headers(raw))
    }

    pub fn rewind(&self, t: &mut Thread, key: Id, turns: Option<&[Id]>, root: &Path) -> Result<()> {
        let tx = self.0.unchecked_transaction()?;
        if let Some(turns) = turns {
            self.restore_files(t, turns, root)?;
            t.last_file_rewind = Some(key);
        }
        self.0.execute("DELETE FROM messages WHERE thread=?1 AND rowid>=(SELECT rowid FROM messages WHERE thread=?1 AND id=?2)",params![t.id.to_string(),key.to_string()])?;
        let remaining = self
            .0
            .prepare(
                "SELECT d.turn FROM turn_diffs d JOIN messages m ON m.id=d.turn WHERE m.thread=?1",
            )?
            .query_map([t.id.to_string()], |row| row.get::<_, String>(0))?
            .collect::<rusqlite::Result<std::collections::HashSet<_>>>()?;
        t.checkpoints
            .retain(|c| remaining.contains(&c.turn.to_string()));
        t.latest_turn = t.checkpoints.last().map(|c| c.turn);
        t.last_error = Some(self.last_message_failed(t.id)?);
        t.has_completed_run = Some(self.latest_run(t.id)?.1);
        t.unread = Some(false);
        t.latest_user_at = self.latest_user_at(t.id)?;
        self.put("threads", &t.id.to_string(), t)?;
        tx.commit()?;
        Ok(())
    }
    pub fn options(&self, s: &Options) -> Result<()> {
        self.put("settings", "global", s)
    }
    pub(crate) fn saved_links(&self) -> Result<Vec<crate::transport::pairing::peers::SavedLink>> {
        Ok(self
            .list("SELECT data FROM settings WHERE id='linked-machines'", [])?
            .pop()
            .unwrap_or_default())
    }
    pub(crate) fn save_links(
        &self,
        links: &[crate::transport::pairing::peers::SavedLink],
    ) -> Result<()> {
        self.put("settings", "linked-machines", &links)
    }
    pub fn generator_key(&self, id: Id) -> Result<String> {
        Ok(self
            .list(
                "SELECT data FROM settings WHERE id=?1",
                [format!("private-generator.{id}")],
            )?
            .pop()
            .unwrap_or_default())
    }

    pub fn save_generators(
        &self,
        generators: &[TextGenerator],
        id: Id,
        key: &str,
        options: &Options,
    ) -> Result<()> {
        let tx = self.0.unchecked_transaction()?;
        let name = format!("private-generator.{id}");
        if key.is_empty() {
            self.0.execute("DELETE FROM settings WHERE id=?1", [name])?;
        } else {
            #[cfg(unix)]
            {
                let root = self
                    .0
                    .path()
                    .and_then(|p| Path::new(p).parent())
                    .context("Missing private storage directory")?;
                ensure_private_dir(root, "API keys")?;
            }
            self.put("settings", &name, &key)?;
        }
        self.put("settings", "text-generators", &generators)?;
        self.options(options)?;
        tx.commit()?;
        Ok(())
    }
    pub fn worktrees(&self) -> Result<Vec<crate::worktree_cleanup::Record>> {
        self.list("SELECT data FROM managed_worktrees ORDER BY rowid", [])
    }
    pub(super) fn worktree_at(
        &self,
        path: &Path,
    ) -> Result<Option<crate::worktree_cleanup::Record>> {
        Ok(self.list(
            "SELECT data FROM managed_worktrees WHERE json_extract(data,'$.candidate.path')=?1 ORDER BY rowid DESC LIMIT 1",
            [path.to_str()],
        )?.pop())
    }
    pub fn remember_worktree(&self, record: &crate::worktree_cleanup::Record) -> Result<()> {
        self.put(
            "managed_worktrees",
            &record.candidate.id.to_string(),
            record,
        )
    }
    pub fn forget_worktree(&self, id: Id) -> Result<()> {
        self.0.execute(
            "DELETE FROM managed_worktrees WHERE id=?1",
            [id.to_string()],
        )?;
        Ok(())
    }
    fn put(&self, table: &str, id: &str, value: &impl Serialize) -> Result<()> {
        self.0.execute(&format!("INSERT INTO {table}(id,data) VALUES(?1,?2) ON CONFLICT(id) DO UPDATE SET data=excluded.data"),params![id,serde_json::to_string(value)?])?;
        Ok(())
    }

    pub fn remove_project_and_threads(
        &self,
        plans: &[ProjectRemoval],
        worktrees: &[Id],
        options: &Options,
    ) -> Result<()> {
        let tx = self.0.unchecked_transaction()?;
        for plan in plans {
            for &id in plan.threads.keys() {
                self.remove(id, false)?;
            }
            if !plan.id.is_nil() {
                self.remove(plan.id, true)?;
            }
        }
        // Detached checkouts must not become automatic cleanup candidates.
        for &id in worktrees {
            self.forget_worktree(id)?;
        }
        self.options(options)?;
        tx.commit()?;
        Ok(())
    }

    pub fn remove(&self, id: Id, project: bool) -> Result<()> {
        self.0.execute(
            if project {
                "DELETE FROM projects WHERE id=?1"
            } else {
                "DELETE FROM threads WHERE id=?1"
            },
            [id.to_string()],
        )?;
        Ok(())
    }

    pub fn message(&self, m: &Message) -> Result<()> {
        self.keep_attachments(&m.files)?;
        self.0.execute("INSERT INTO messages(id,thread,data) VALUES(?1,?2,?3) ON CONFLICT(id) DO UPDATE SET data=excluded.data",params![m.id.to_string(),m.thread.to_string(),serde_json::to_string(m)?])?;
        Ok(())
    }

    pub fn save_threads(&self, threads: &[Thread], messages: &[Message]) -> Result<()> {
        let transaction = self.0.unchecked_transaction()?;
        self.write_threads(threads, messages)?;
        Ok(transaction.commit()?)
    }

    fn write_threads(&self, threads: &[Thread], messages: &[Message]) -> Result<()> {
        for t in threads {
            self.put("threads", &t.id.to_string(), t)?;
        }
        for m in messages {
            self.message(m)?;
        }
        Ok(())
    }

    /// Copy only the native boundaries belonging to the retained prefix.
    /// Transfers and imported transcripts deliberately use a different path.
    pub(super) fn save_fork(
        &self,
        threads: &[Thread],
        messages: &[Message],
        remapped: &HashMap<Id, Id>,
    ) -> Result<()> {
        let tx = self.0.unchecked_transaction()?;
        self.write_threads(threads, messages)?;
        let mut copy = tx.prepare(
            "INSERT INTO native_points SELECT ?1,provider,driver,cwd,session,cursor
             FROM native_points WHERE message=?2",
        )?;
        for (original, new) in remapped {
            copy.execute(params![new.to_string(), original.to_string()])?;
        }
        drop(copy);
        Ok(tx.commit()?)
    }
    /// Committing a received thread and ruling out a late import compete for
    /// the same key. A missing receipt can only be reported after fencing it.
    pub(super) fn finish_move(
        &self,
        source: Id,
        transfer: Id,
        incoming: Option<(&Thread, &[Message])>,
    ) -> Result<Option<Id>> {
        let key = format!("move.{source}.{transfer}");
        let tx = self.0.unchecked_transaction()?;
        let changed = tx.execute(
            "INSERT OR IGNORE INTO settings(id,data) VALUES(?1,?2)",
            params![
                key,
                serde_json::to_string(&incoming.map(|(thread, _)| thread.id))?
            ],
        )?;
        if changed == 1
            && let Some((thread, messages)) = incoming
        {
            self.put("threads", &thread.id.to_string(), thread)?;
            for message in messages {
                self.message(message)?;
            }
        }
        let recorded: String =
            tx.query_row("SELECT data FROM settings WHERE id=?1", [key], |row| {
                row.get(0)
            })?;
        let id = serde_json::from_str(&recorded)?;
        tx.commit()?;
        Ok(id)
    }
    pub fn commit(&self, t: &Thread, message: Option<&Message>) -> Result<()> {
        self.commit_with_previous(t, message, None)
    }
    pub fn commit_with_previous(
        &self,
        t: &Thread,
        message: Option<&Message>,
        previous: Option<&Thread>,
    ) -> Result<()> {
        let transaction = self.0.unchecked_transaction()?;
        if let Some(old) = previous {
            self.put("threads", &old.id.to_string(), old)?;
        }
        self.put("threads", &t.id.to_string(), t)?;
        if let Some(m) = message {
            self.message(m)?;
        }
        transaction.commit()?;
        Ok(())
    }
}
