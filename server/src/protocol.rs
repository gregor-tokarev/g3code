use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::PathBuf};
use uuid::Uuid;

mod generators;
mod review;
pub(crate) use review::provider_reviews;
pub use review::{
    AssistantQuote, MessageLink, ReplyTo, ReviewNote, TerminalExcerpt, ThreadReference,
    assistant_quotes, markdown_code_ranges, message_links, prompt_label, readable_reviews, reviews,
};
mod workflows;
pub use workflows::*;
mod attachments;
mod goals;
pub use attachments::*;
pub use generators::*;
pub use goals::{GoalStatus, ProviderCommand, ThreadGoal};

pub type Id = Uuid;

pub fn valid_provider_variable(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 256
        && !key.as_bytes()[0].is_ascii_digit()
        && key.bytes().all(|c| c == b'_' || c.is_ascii_alphanumeric())
        && !matches!(key, "G3_TOKEN" | "G3_READ_TOKEN" | "G3_HOME")
}

// Persist the source in the ordinary draft text so restore, recovery and queueing
// never depend on an in-memory side panel or a particular tab order.
pub fn side_link(id: Id) -> String {
    format!("[[side-chat:{id}]]")
}

pub fn side_links(text: &str) -> impl Iterator<Item = (std::ops::Range<usize>, Id)> + '_ {
    const PREFIX: &str = "[[side-chat:";
    text.match_indices(PREFIX).filter_map(move |(at, _)| {
        let start = at + PREFIX.len();
        let end = start + 36;
        let id = text.get(start..end)?.parse::<Id>().ok()?;
        (text.get(end..end + 2)? == "]]").then_some((at..end + 2, id))
    })
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Project {
    pub id: Id,
    pub name: String,
    pub path: PathBuf,
    #[serde(default)]
    pub updated: i64,
    #[serde(default)]
    pub badge: Option<ProjectBadge>,
    #[serde(default)]
    pub file_defaults: ProjectFileDefaults,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<ProjectRepository>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub folders: Vec<ProjectFolder>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProjectFolder {
    pub path: PathBuf,
    pub discovered: bool,
    pub git: bool,
    pub missing: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProjectRepository {
    pub key: String,
    pub label: String,
    pub relative_path: String,
}

/// Older gh versions cannot report structured sign-in status. The project
/// picker and Settings must both distinguish that from being signed out.
pub fn legacy_github_version(version: &str) -> bool {
    let Some(version) = version.strip_prefix("gh version ") else {
        return false;
    };
    let mut parts = version.split('.');
    matches!(
        (
            parts.next().and_then(|v| v.parse::<u32>().ok()),
            parts.next().and_then(|v| v.parse::<u32>().ok())
        ),
        (Some(0..=1), Some(_)) | (Some(2), Some(0..=80))
    )
}

/// The scanner returns opaque session IDs. The host resolves them again when
/// Start is pressed, never accepting session paths from the review list.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HistoryProject {
    pub folder: PathBuf,
    pub repository: Option<ProjectRepository>,
    pub git: bool,
    pub latest: i64,
    pub sessions: Vec<Id>,
    pub sources: Vec<String>,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProjectFileDefaults {
    #[serde(default)]
    pub legacy_config: bool,
    pub worktree: Option<bool>,
    pub submodules: Option<Submodules>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProjectBadge {
    pub initials: String,
    pub background: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProjectWarning {
    pub title: String,
    pub detail: String,
}

/// Shared by the palette preview and the server's atomic folder allocation.
pub fn new_project_folder(name: &str) -> String {
    use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};
    let mut slug = String::new();
    for c in name.nfkd().filter(|c| !is_combining_mark(*c)) {
        if c.is_ascii_alphanumeric() {
            slug.push(c.to_ascii_lowercase());
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
        if slug.len() == 64 {
            break;
        }
    }
    let slug = slug.trim_end_matches('-');
    if slug.is_empty() {
        "project".into()
    } else if matches!(slug, "con" | "prn" | "aux" | "nul")
        || (slug.len() == 4
            && (slug.starts_with("com") || slug.starts_with("lpt"))
            && matches!(slug.as_bytes()[3], b'1'..=b'9'))
    {
        format!("{slug}-project")
    } else {
        slug.into()
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Permission {
    #[default]
    Supervised,
    AcceptEdits,
    Auto,
    FullAccess,
}

impl Permission {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Supervised => "Supervised",
            Self::AcceptEdits => "Auto-accept edits",
            Self::Auto => "Auto",
            Self::FullAccess => "Full access",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Selection {
    pub provider: String,
    pub model: String,
    pub effort: String,
    pub permission: Permission,
    pub plan: bool,
    pub fast: bool,
    pub ultrafast: bool,
    pub ultracode: bool,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub model_options: BTreeMap<String, String>,
}

impl Default for Selection {
    fn default() -> Self {
        Self {
            provider: "Codex".into(),
            model: String::new(),
            effort: String::new(),
            permission: Permission::default(),
            plan: false,
            fast: false,
            ultrafast: false,
            ultracode: false,
            model_options: BTreeMap::new(),
        }
    }
}

impl Prompt {
    pub fn preview_title(&self) -> String {
        let text = prompt_label(&self.text)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if text.is_empty() {
            "Attachments".into()
        } else {
            text.chars().take(72).collect()
        }
    }
}

impl Selection {
    /// Claude's Ultracode toggle is independent of its reasoning level.
    pub fn supports_ultracode(&self, driver: &str) -> bool {
        driver == "Claude"
            && matches!(
                self.model.as_str(),
                "claude-opus-5-5"
                    | "claude-sonnet-5-5"
                    | "claude-haiku-5-5"
                    | "claude-fable-5-2"
                    | "claude-fable-5-1"
                    | "claude-fable-5"
                    | "claude-opus-5"
                    | "claude-opus-4-8"
            )
    }

    pub fn supports_fast(&self, driver: &str) -> bool {
        driver == "Codex"
            || (driver == "Claude" && self.model_options.contains_key("fastMode"))
            || (driver == "Claude"
                && matches!(
                    self.model.as_str(),
                    "claude-opus-5-5"
                        | "claude-fable-5-2"
                        | "claude-opus-5"
                        | "claude-opus-4-8"
                        | "claude-opus-4-7"
                        | "claude-opus-4-6"
                        | "claude-opus-4-5"
                ))
    }

    /// Older desktop profiles left the model and reasoning level to the CLI.
    /// Resolve only omissions here, preserving custom model IDs and explicit choices.
    pub fn resolve_model(&mut self, providers: &[Provider]) {
        let Some(provider) = providers.iter().find(|p| p.name == self.provider) else {
            return;
        };
        if self.model.is_empty() || self.model == "default" {
            self.model = provider.preferred_model().unwrap_or_default().to_owned();
        }
        if self.effort.is_empty() || self.effort == "default" {
            self.effort = provider.preferred_effort(&self.model).to_owned();
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ShortcutRule {
    pub command: String,
    pub key: String,
    pub when: String,
    /// Zero replaces a built-in binding. Additional bindings have distinct IDs.
    pub slot: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Options {
    pub preferences: BTreeMap<String, String>,
    pub keybindings: BTreeMap<String, String>,
    pub shortcut_rules: Vec<ShortcutRule>,
    pub selection: Selection,
    pub light: bool,
    pub onboarded: bool,
    pub send_with_modifier: bool,
    pub show_timestamps: bool,
    pub group_by_project: bool,
    pub font_size: u8,
    pub in_app_notifications: bool,
    pub system_notifications: bool,
    pub hide_working: bool,
    pub hide_activity: bool,
    pub hide_skills: bool,
    pub accessible_diff: bool,
    pub hide_navigation: bool,
    pub ignore_whitespace: bool,
    pub sort_projects_by_name: bool,
}

impl Options {
    pub fn thread_groups_enabled(&self) -> bool {
        self.preferences
            .get("thread-groups")
            .is_some_and(|v| v == "true")
    }

    pub fn auto_pull_seconds(&self) -> u64 {
        let preset = match self.project_setting(None, "background-activity") {
            Some("Battery saver") => 0,
            Some("Performance") => 15,
            _ => 30,
        };
        match self
            .project_setting(None, "power.git-interval")
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(preset)
        {
            0 => 0,
            n => n.clamp(5, 86400),
        }
    }

    pub fn suggest_next_prompt(&self, project: Option<Id>) -> bool {
        self.project_setting(project, "promptSuggestionsEnabled") == Some("true")
    }

    pub fn idle_compaction(&self, provider: &str) -> &str {
        self.preferences
            .get(&format!("idle-compaction.{provider}"))
            .or_else(|| self.preferences.get("idle-compaction"))
            .map_or("When you return", String::as_str)
    }

    pub fn cleanup_setting<'a>(
        &'a self,
        project: Option<Id>,
        key: &str,
        fallback: &'a str,
    ) -> &'a str {
        let mode = self.project_setting(project, "cleanup-mode");
        match (project, mode, key) {
            (_, _, "cleanup-mode") => mode.unwrap_or("Inherit"),
            (Some(_), Some("Off"), _) => fallback,
            (Some(_), Some("Custom"), _) => self.project_setting(project, key).unwrap_or(fallback),
            _ => self.project_setting(None, key).unwrap_or(fallback),
        }
    }

    /// A nil project is the scratch scope. Missing values inherit the server preference.
    pub fn project_setting(&self, project: Option<Id>, key: &str) -> Option<&str> {
        project
            .and_then(|id| self.preferences.get(&format!("{key}.{id}")))
            .or_else(|| self.preferences.get(key))
            .map(String::as_str)
    }
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum Section {
    Pinned,
    #[default]
    Active,
    Settled,
    Snoozed,
    Archived,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TurnCheckpoint {
    #[serde(default)]
    pub can_rollback: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub background: bool,
    /// A path may still exist after switching the underlying branch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    pub turn: Id,
    pub completed: i64,
    pub number: usize,
    #[serde(default)]
    pub changes: Option<TurnChanges>,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct TurnChanges {
    pub files: usize,
    pub added: u64,
    pub removed: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DelegationStatus {
    Running,
    Completed,
    Failed,
    Cancelled,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Isolation {
    #[default]
    Shared,
    Worktree,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RemoteTask {
    pub environment_id: Id,
    pub name: String,
    pub child_thread_id: Id,
    #[serde(default)]
    pub child_run_id: Option<Id>,
    pub question: Option<Question>,
}

/// The task's initial run stays identifiable even when the user subsequently
/// continues working in its child thread.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Delegation {
    pub parent_turn: Id,
    pub turn: Id,
    pub status: DelegationStatus,
    pub started_at: i64,
    pub completed_at: Option<i64>,
    pub notification: Option<Id>,
    pub result: Option<String>,
    pub selection: Selection,
    pub(crate) client_request_id: Option<String>,
    #[serde(default)]
    pub isolation: Isolation,
    #[serde(default)]
    pub worktree_path: Option<PathBuf>,
    #[serde(default)]
    pub branch: Option<String>,
    #[serde(default)]
    pub remote: Option<RemoteTask>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum GroupIcon {
    Lucide(String, usize),
    Emoji(String),
    Monogram(String, usize),
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub struct ThreadGroup {
    pub id: Id,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<GroupIcon>,
}

/// One row of a sidebar drop. Different hosts share the same ordering space.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ThreadPlacement {
    pub id: Id,
    pub from: Section,
    pub expected: Option<ThreadGroup>,
    pub section: Section,
    pub group: Option<ThreadGroup>,
    pub order: Vec<u8>,
    pub member_order: Option<Vec<u8>>,
}

/// Choose a key strictly between adjacent positions without renumbering the list.
/// The empty slice on either side denotes the edge of the list.
pub fn sidebar_key_between(lower: &[u8], mut upper: &[u8]) -> Vec<u8> {
    let mut key = Vec::new();
    for i in 0.. {
        let low = lower.get(i).copied().unwrap_or(0) as u16;
        let high = upper.get(i).map_or(256, |n| *n as u16);
        if high > low + 1 {
            key.push(((low + high) / 2) as u8);
            break;
        }
        key.push(low as u8);
        if high > low {
            upper = &[];
        }
    }
    key
}

/// Reserve space above manually placed Active rows for new and returning
/// conversations. Split a block around its midpoint so each extra byte can
/// accommodate many more rows, even when two existing positions are close.
pub fn sidebar_keys(
    section: Section,
    lower: &[u8],
    upper: &[u8],
    count: usize,
) -> Option<Vec<Vec<u8>>> {
    fn fill(rows: &mut [Vec<u8>], lower: &[u8], upper: &[u8]) -> Option<()> {
        let (left, right) = rows.split_at_mut(rows.len() / 2);
        if let Some((mid, right)) = right.split_first_mut() {
            *mid = sidebar_key_between(lower, upper);
            if mid.len() > 256 {
                return None;
            }
            fill(left, lower, mid)?;
            fill(right, mid, upper)?;
        }
        Some(())
    }
    if !upper.is_empty() && lower >= upper {
        return None;
    }
    let now = (!chrono::Utc::now().timestamp_millis()).to_be_bytes();
    let lower = if section == Section::Active
        && lower.is_empty()
        && (upper.is_empty() || now.as_slice() < upper)
    {
        &now
    } else {
        lower
    };
    let mut keys = vec![Vec::new(); count];
    fill(&mut keys, lower, upper)?;
    Some(keys)
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Thread {
    /// Orders direct replies and broadcasts for this thread within a server session.
    pub revision: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transfer: Option<ThreadTransfer>,
    pub id: Id,
    pub project: Option<Id>,
    pub cwd: PathBuf,
    pub title: String,
    pub unsent: bool,
    /// Moving a conversation resets its branch until the next selection or turn.
    /// Older conversations derive the initial value from their draft state.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checkout_selected: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub planned_worktree: Option<WorktreePlan>,
    pub never_settle: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<ThreadGroup>,
    /// Group order is independent of recent activity and the thread's individual pin.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group_order: Option<Vec<u8>>,
    pub section: Section,
    /// Snooze temporarily hides the underlying shelf. Older saved snoozes
    /// didn't retain it and wake into the active list.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snoozed_from: Option<Section>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pin_order: Option<Vec<u8>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_order: Option<Vec<u8>>,
    pub settled_at: Option<i64>,
    /// Inbox order after restoring a thread. Its displayed message age stays unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub returned_at_ms: Option<i64>,
    /// Stable sidebar anchor. Editing a title or finishing a turn cannot reorder a group.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_at_ms: Option<i64>,
    pub updated: i64,
    /// Project activity is based on what the person sent. Imports, provider
    /// replies and agent-authored prompts have independent timestamps.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latest_user_at: Option<i64>,
    pub wake: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit_resume: Option<i64>,
    /// Whether the latest message was an error. Older workspaces have no
    /// summary yet. Keep the message itself out of sidebar snapshots.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<bool>,
    /// Imports and cancelled runs have no completed provider turn to mark unread.
    pub has_completed_run: Option<bool>,
    /// None on hosts that still store manual marks in preferences.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unread: Option<bool>,
    pub selection: Selection,
    pub running: bool,
    /// A reply is complete, but Claude still owns background tasks. The
    /// composer accepts a new prompt while checkout mutations stay guarded.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub background_only: bool,
    /// Persists across a handoff or crash while edits may overlap.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub background_edits: bool,
    pub active_turn: Option<Id>,
    /// Keep a missing or interrupted checkpoint distinct from the preceding turn.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latest_turn: Option<Id>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub checkpoints: Vec<TurnCheckpoint>,
    /// Notify all attached clients through the existing Thread broadcast.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_file_rewind: Option<Id>,
    pub sessions: BTreeMap<String, String>,
    /// Only the server can resolve this local message to a native cursor.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resume_through: Option<Id>,
    /// Claude reports the lifetime cost again on every result and resume.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub claude_cost: Option<(Id, f64)>,
    /// The current provider's compact status display, keyed by extension.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub extension_statuses: BTreeMap<String, String>,
    /// Startup notice eligible for a manual retry in the same checkout.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub startup_retry: Option<Id>,
    pub draft: String,
    pub draft_files: Vec<PathBuf>,
    pub queue: Vec<Prompt>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub queued_at: BTreeMap<Id, i64>,
    pub tasks: Vec<ScheduledTask>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub agent_tasks: Vec<AgentTask>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub goal: Option<Box<ThreadGoal>>,
    pub parent: Option<Id>,
    pub side_chat: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delegation: Option<Box<Delegation>>,
    pub labels: Vec<String>,
    pub linked_pulls: Vec<LinkedPull>,
    pub usage: Usage,
    pub usage_by_provider: BTreeMap<String, Usage>,
    pub usage_samples: Vec<UsageSample>,
    /// Latest provider context snapshot, distinct from cumulative token usage.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_window: Option<Box<ContextWindow>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_cache_expires: Option<i64>,
}

impl Thread {
    pub fn has_live_provider(&self) -> bool {
        self.running || self.background_only
    }

    pub fn conversation_locked(&self) -> bool {
        matches!(
            self.transfer,
            Some(
                ThreadTransfer::Sending { .. }
                    | ThreadTransfer::Moved { .. }
                    | ThreadTransfer::Received {
                        needs_review: true,
                        ..
                    }
            )
        )
    }

    /// Imported chats can have a newer file modification time than their
    /// conversation. Only live runs add activity beyond the last prompt.
    pub fn activity_at(&self) -> i64 {
        let sent = self.latest_user_at.unwrap_or(self.updated);
        let sent = if matches!(self.transfer, Some(ThreadTransfer::Received { .. })) {
            sent.max(self.created_at_ms.unwrap_or_default() / 1000)
        } else {
            sent
        };
        if self.latest_turn.is_some() {
            sent.max(self.updated)
        } else {
            sent
        }
    }

    pub fn can_mark_read(&self) -> bool {
        !self.unsent
            && !self.running
            && self.section != Section::Archived
            && self.has_completed_run == Some(true)
    }

    /// A steered follow-up shares its originating turn's snapshot.
    pub fn rollback_turns(&self, history: &[Message], key: Id) -> Option<Vec<Id>> {
        let start = history.iter().position(|m| {
            m.id == key && matches!(m.role, Role::User) && m.steered_turn.is_none()
        })?;
        let mut checkpoints = self.checkpoints.iter().rev();
        let mut turns = Vec::new();
        for message in history[start..]
            .iter()
            .rev()
            .filter(|m| matches!(m.role, Role::User) && m.steered_turn.is_none())
        {
            let checkpoint = checkpoints.next()?;
            if message.imported || checkpoint.turn != message.id || !checkpoint.can_rollback {
                return None;
            }
            turns.push(message.id);
        }
        Some(turns)
    }

    pub fn rollback_matches_branch(&self, turns: &[Id], branch: &str) -> bool {
        // Older checkpoints only recorded a path. It may now point at a
        // different branch. Keep messages-only rewind available in that case.
        self.project.is_none()
            || (!branch.is_empty()
                && self
                    .checkpoints
                    .iter()
                    .rev()
                    .take(turns.len())
                    .all(|c| c.branch.as_deref() == Some(branch)))
    }

    pub fn review_turn(&self) -> Option<Id> {
        self.active_turn
            .or(self.latest_turn)
            .or_else(|| self.checkpoints.last().map(|c| c.turn))
    }

    pub fn is_running_delegation(&self, parent: Id) -> bool {
        self.parent == Some(parent)
            && self.running
            && self.delegation.as_ref().is_some_and(|task| {
                task.status == DelegationStatus::Running && Some(task.turn) == self.active_turn
            })
    }

    /// Only a prompt stopped before the provider opened a session can be
    /// replayed. Never infer this from a missing session after a move or reset.
    pub fn startup_prompt<'a>(
        &self,
        history: &'a [Message],
        selection: &Selection,
    ) -> Option<(&'a Message, &'a Selection)> {
        let [.., prompt, notice] = history else {
            return None;
        };
        let original = prompt.selection.as_deref()?;
        (self.startup_retry == Some(notice.id)
            && self.selection.provider == selection.provider
            && self.sessions.is_empty()
            && notice.interrupted_prompt == Some(prompt.id)
            && prompt.thread == self.id
            && matches!(prompt.role, Role::User)
            && !prompt.imported
            && !prompt.agent_origin
            && prompt.steered_turn.is_none()
            && original.provider == selection.provider
            && original.permission == selection.permission
            && original.plan == selection.plan)
            .then_some((prompt, original))
    }

    /// Smaller keys appear higher in the sidebar. A thread without an explicit
    /// position uses its usual return time and ID as a stable tie breaker.
    pub fn sidebar_order(&self, section: Section) -> Vec<u8> {
        let key = if section == Section::Pinned {
            &self.pin_order
        } else {
            &self.active_order
        };
        key.clone().unwrap_or_else(|| {
            let time = self
                .created_at_ms
                .unwrap_or_else(|| self.updated.saturating_mul(1000))
                .max(self.returned_at_ms.unwrap_or_default());
            let mut order = (!time).to_be_bytes().to_vec();
            order.extend_from_slice(self.id.as_bytes());
            order.push(128);
            order
        })
    }

    pub fn underlying_section(&self) -> Section {
        match (self.section, self.snoozed_from) {
            (Section::Snoozed, Some(s @ (Section::Settled | Section::Pinned))) => s,
            (Section::Snoozed, _) => Section::Active,
            (s, _) => s,
        }
    }

    pub(crate) fn snooze(&mut self, wake: Option<i64>) {
        self.snoozed_from = Some(self.underlying_section());
        self.section = Section::Snoozed;
        self.wake = wake;
    }

    pub(crate) fn activate(&mut self) {
        self.section = if self.underlying_section() == Section::Pinned {
            Section::Pinned
        } else {
            Section::Active
        };
        self.wake = None;
        self.snoozed_from = None;
        self.settled_at = None;
    }

    pub fn has_checkout_selection(&self) -> bool {
        self.checkout_selected.unwrap_or(!self.unsent)
    }

    pub(crate) fn clear_sessions(&mut self) {
        self.limit_resume = None;
        self.startup_retry = None;
        self.sessions.clear();
        self.resume_through = None;
        self.claude_cost = None;
        self.extension_statuses.clear();
        self.agent_tasks.clear();
        self.goal = None;
        self.context_window = None;
        self.prompt_cache_expires = None;
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct AgentTask {
    pub step: String,
    pub status: AgentTaskStatus,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum AgentTaskStatus {
    Pending,
    InProgress,
    Completed,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct ContextWindow {
    pub used_tokens: u64,
    pub max_tokens: Option<u64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkedPull {
    #[serde(default = "Id::new_v4")]
    pub key: Id,
    pub url: String,
    pub number: u64,
    pub title: String,
    pub state: String,
    pub additions: u64,
    pub deletions: u64,
    pub head_ref_name: String,
    #[serde(default)]
    pub head_ref_oid: String,
    pub base_ref_name: String,
    pub author: serde_json::Value,
    pub updated_at: String,
    #[serde(default)]
    pub synced: i64,
    #[serde(default)]
    pub is_draft: bool,
    #[serde(default)]
    pub checks: String,
    #[serde(default)]
    pub mergeable: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum PullAction {
    Merge,
    Squash,
    Rebase,
    Draft,
    Ready,
    Close,
    Reopen,
    AddLabel(String),
    RemoveLabel(String),
    RequestReview(String),
    RemoveReviewer(String),
}

impl PullAction {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Merge => "Merge",
            Self::Squash => "Squash and merge",
            Self::Rebase => "Rebase and merge",
            Self::Draft => "Convert to draft",
            Self::Ready => "Mark ready for review",
            Self::Close => "Close pull request",
            Self::Reopen => "Reopen pull request",
            Self::AddLabel(_) => "Add label",
            Self::RemoveLabel(_) => "Remove label",
            Self::RequestReview(_) => "Request review",
            Self::RemoveReviewer(_) => "Remove reviewer",
        }
    }
}

impl Question {
    pub fn allows_text(&self) -> bool {
        !matches!(self.input, Some(QuestionInput::Choice))
    }

    pub fn attachment_limit(&self) -> usize {
        self.form().map_or(0, |form| form.remaining.min(100))
    }

    pub fn form(&self) -> Option<&QuestionForm> {
        if let Some(QuestionInput::Text(form)) = &self.input {
            Some(form)
        } else {
            None
        }
    }

    pub fn allows_empty(&self) -> bool {
        self.form().is_some_and(|form| form.allow_empty)
    }

    pub fn is_approval(&self) -> bool {
        matches!(self.input, None | Some(QuestionInput::Choice))
            && !self.choices.is_empty()
            && self.choices.iter().all(|label| {
                matches!(
                    label.as_str(),
                    "Allow once"
                        | "Allow for this turn"
                        | "Decline"
                        | "Cancel"
                        | "Always allow this session"
                )
            })
            && self.choices.iter().any(|s| s != "Cancel")
    }

    pub fn can_redirect(&self) -> bool {
        self.is_approval() && self.choices.iter().any(|s| s == "Decline")
    }

    pub(crate) fn expired(&self) -> bool {
        self.deadline
            .is_some_and(|end| tokio::time::Instant::now() >= end)
    }
}

impl LinkedPull {
    pub fn review_branch(&self, thread: Id) -> String {
        format!("pr-{}-{}", self.number, &thread.simple().to_string()[..8])
    }
    pub fn pending(repo: &str, number: u64) -> Self {
        Self {
            key: Id::new_v4(),
            url: format!("https://github.com/{repo}/pull/{number}"),
            number,
            title: format!("{repo}#{number}"),
            state: "UNKNOWN".into(),
            additions: 0,
            deletions: 0,
            head_ref_name: String::new(),
            head_ref_oid: String::new(),
            base_ref_name: String::new(),
            author: serde_json::Value::Null,
            updated_at: String::new(),
            synced: 0,
            is_draft: false,
            checks: String::new(),
            mergeable: String::new(),
        }
    }

    pub fn from_github(data: &serde_json::Value) -> serde_json::Result<Self> {
        let mut pr: Self = serde_json::from_value(data.clone())?;
        for check in data["statusCheckRollup"].as_array().into_iter().flatten() {
            let state = check["conclusion"]
                .as_str()
                .or_else(|| check["state"].as_str());
            match state {
                Some("ERROR" | "FAILURE" | "TIMED_OUT" | "ACTION_REQUIRED" | "CANCELLED") => {
                    pr.checks = "failure".into();
                    break;
                }
                Some("SUCCESS" | "NEUTRAL" | "SKIPPED") if pr.checks.is_empty() => {
                    pr.checks = "success".into()
                }
                Some("SUCCESS" | "NEUTRAL" | "SKIPPED") => (),
                _ => pr.checks = "pending".into(),
            }
        }
        pr.synced = now();
        Ok(pr)
    }

    pub fn update_links(mut self, links: &mut Vec<Self>) {
        if let Some(old) = links
            .iter_mut()
            .find(|p| p.url.eq_ignore_ascii_case(&self.url))
        {
            if self.synced != 0 {
                self.key = old.key;
                *old = self;
            }
        } else {
            links.insert(0, self);
        }
    }

    pub fn reference(text: &str, repo: Option<&str>) -> Result<(String, u64), &'static str> {
        let invalid = "Use a pull request URL, 123, or #123.";
        let input = text.trim();
        let (repo, number) = if let Some(url) = input.strip_prefix("https://github.com/") {
            let (repo, number) = url.split_once("/pull/").ok_or(invalid)?;
            (
                repo,
                number.split(['/', '#', '?']).next().unwrap_or_default(),
            )
        } else {
            let number = input.strip_prefix('#').unwrap_or(input);
            if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
                return Err(invalid);
            }
            (repo.ok_or("Paste the full pull request URL. This thread has no repository to resolve the number against.")?, number)
        };
        let number = number
            .parse::<u64>()
            .ok()
            .filter(|n| *n > 0)
            .ok_or(invalid)?;
        if repo.split('/').count() != 2
            || repo.split('/').any(|s| {
                s.is_empty()
                    || matches!(s, "." | "..")
                    || s.starts_with('-')
                    || !s
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-._".contains(&b))
            })
        {
            return Err(invalid);
        }
        Ok((repo.to_string(), number))
    }
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Usage {
    pub input: u64,
    pub output: u64,
    /// Informational subset of output. Never add it to the token total.
    #[serde(default)]
    pub reasoning: u64,
    pub cached: u64,
    pub cache_write: u64,
    /// One-hour writes are already included in cache_write.
    pub cache_write_hour: u64,
}

impl Usage {
    pub fn accumulate(&mut self, other: Self) {
        self.input = self.input.saturating_add(other.input);
        self.output = self.output.saturating_add(other.output);
        self.reasoning = self.reasoning.saturating_add(other.reasoning);
        self.cached = self.cached.saturating_add(other.cached);
        self.cache_write = self.cache_write.saturating_add(other.cache_write);
        self.cache_write_hour = self.cache_write_hour.saturating_add(other.cache_write_hour);
    }
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum UsageSpeed {
    #[default]
    Standard,
    Fast,
    Ultrafast,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct UsageSample {
    pub calls: u64,
    pub speed: UsageSpeed,
    /// The same imported session can appear in several projects.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub imported_session: Option<Id>,
    /// Non-reversible attribution for a native sample, even after /clear.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_session: Option<Id>,
    pub timestamp: i64,
    pub provider: String,
    pub model: String,
    pub usage: Usage,
    pub cost_usd: Option<f64>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct UsageHistory {
    pub samples: Vec<UsageSample>,
    pub notices: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PromptSuggestion {
    pub turn: Id,
    pub text: String,
}

/// Only the machine category is shared. Hardware names stay on the host.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MachineKind {
    Server,
    Cloud,
    Linux,
    Desktop,
    Laptop,
    MacMini,
    MacStudio,
    #[default]
    #[serde(other)]
    Unknown,
}

/// Increment only when local sockets and SSH can no longer safely share
/// commands across releases. Additive capabilities are negotiated below.
pub const LOCAL_PROTOCOL_VERSION: u32 = 1;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Snapshot {
    #[serde(default)]
    pub local_protocol: u32,
    /// Stable per server data directory. Older servers cannot accept a move.
    #[serde(default)]
    pub environment_id: Id,
    #[serde(default)]
    pub multiple_models: bool,
    #[serde(default)]
    pub thread_transcripts: bool,
    #[serde(default)]
    pub model_prices: bool,
    /// Present on hosts supporting opt-in session file accounting. Each
    /// permission has its own revision so stale scans cannot repopulate it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage_history: Option<BTreeMap<String, Id>>,
    /// A read-only desktop may browse a registered project before there
    /// is a thread on the server.
    #[serde(default)]
    pub project_view: bool,
    #[serde(default)]
    pub file_uploads: bool,
    #[serde(default)]
    pub direct_upload_bytes: usize,
    #[serde(default)]
    pub triage_version: Option<String>,
    #[serde(default)]
    pub thread_groups: bool,
    #[serde(default)]
    pub live_turn_diff: bool,
    #[serde(default)]
    pub cancel_git: bool,
    #[serde(default)]
    pub pull_actions: bool,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub suggestions: BTreeMap<Id, PromptSuggestion>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<EnvironmentLink>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub quota_sources: Vec<QuotaSource>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub generators: Vec<TextGenerator>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_scopes: Option<Vec<crate::transport::pairing::Scope>>,
    /// Unix seconds until a provider-reported hard usage limit resets.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub exhausted_until: BTreeMap<String, i64>,
    #[serde(default)]
    pub machine: String,
    #[serde(default)]
    pub machine_kind: MachineKind,
    #[serde(default)]
    pub server_os: String,
    #[serde(default)]
    pub time_zone: String,
    #[serde(default)]
    pub server_arch: String,
    #[serde(default)]
    pub server_version: String,
    /// Shared by new drafts until a thread gets its own working folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scratch_workspace_root: Option<PathBuf>,
    pub threads: Vec<Thread>,
    pub projects: Vec<Project>,
    pub providers: Vec<Provider>,
    pub options: Options,
    #[serde(default)]
    pub stash: Vec<StashedPrompt>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct QuotaSource {
    pub id: Id,
    pub hub: bool,
    pub endpoint: String,
    pub label: String,
    pub enabled: bool,
    pub readings: Vec<QuotaReading>,
    pub status: String,
    #[serde(default)]
    pub checked_at: i64,
    #[serde(default)]
    pub revision: Id,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum QuotaProvider {
    Claude,
    Codex,
    Grok,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HubAccount {
    pub provider: QuotaProvider,
    pub id: Id,
    pub plan: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct QuotaReading {
    pub account: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hub_account: Option<HubAccount>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_seconds: Option<i64>,
    pub label: String,
    pub used: f64,
    pub reset: Option<String>,
}

/// Optional controls advertised by a model in the agent's local catalog.
/// Keep an empty entry for models that explicitly offer no speed tiers.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ModelControls {
    pub fast: bool,
    pub ultrafast: bool,
    pub standard_access: bool,
    pub priority: bool,
    pub fast_default: bool,
    pub fast_description: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ProviderHealth {
    /// Slash commands reported by the provider, without any local source paths.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub commands: BTreeMap<String, String>,
    pub checked_at: i64,
    pub checking: bool,
    pub auth_unknown: bool,
    /// A local model catalog can be usable without a signed-in account.
    pub ready_without_account: bool,
    /// A failed startup is actionable even if no account status was read.
    /// Never send the provider's stderr or server-local home path to clients.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub probe_exit: Option<i32>,
    pub missing_codex_home: bool,
    pub custom_endpoint: bool,
    /// An embedded desktop must not suggest its inherited home when the
    /// provider has a different one. Keep the setting itself server-local.
    #[serde(skip)]
    pub overrides_codex_home: bool,
    #[serde(skip)]
    pub overrides_claude_home: bool,
    pub latest: Option<String>,
    #[serde(skip)]
    pub(crate) generation: Id,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Provider {
    /// The stock driver has no private launch settings. A legacy server never
    /// advertises this, so its clients continue to pick numbered instance IDs.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unconfigured: bool,
    #[serde(default)]
    pub health: ProviderHealth,
    pub name: String,
    /// Only additional instances have a distinct built-in driver.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub driver: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth_method: Option<String>,
    pub executable: String,
    #[serde(default)]
    pub custom: bool,
    #[serde(default)]
    pub arguments: Vec<String>,
    pub installed: bool,
    #[serde(default)]
    pub ready: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    pub models: Vec<String>,
    #[serde(default)]
    pub efforts: BTreeMap<String, Vec<String>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub default_efforts: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub model_labels: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub controls: BTreeMap<String, ModelControls>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub effort_descriptions: BTreeMap<String, BTreeMap<String, String>>,
}

impl Provider {
    pub fn driver_name(&self) -> &str {
        self.driver.as_deref().unwrap_or(&self.name)
    }

    pub fn preferred_model(&self) -> Option<&str> {
        // Match T3's preference order, intersected with the active agent's catalog.
        let preferred: &[&str] = match self.driver_name() {
            "Codex" => &[
                "gpt-6.3-astra",
                "gpt-6-astra",
                "gpt-5.6-sol",
                "gpt-5.6-terra",
            ],
            "Claude" => &["claude-opus-5-5"],
            "Antigravity" => &["gemini-3.8-flash-high"],
            _ => &[],
        };
        preferred
            .iter()
            .find_map(|id| self.models.iter().find(|m| m == id))
            .or_else(|| {
                self.models
                    .iter()
                    .find(|m| !m.is_empty() && *m != "default")
            })
            .map(String::as_str)
    }

    pub fn efforts_for(&self, model: &str) -> Vec<&str> {
        if let Some(levels) = self.efforts.get(model) {
            return levels.iter().map(String::as_str).collect();
        }
        // A custom ID doesn't necessarily accept a reasoning option.
        if !self.models.iter().any(|m| m == model) {
            return Vec::new();
        }
        match self.driver_name() {
            "Codex" => vec!["low", "medium", "high", "xhigh"],
            "Claude" => vec!["low", "medium", "high", "max"],
            _ => Vec::new(),
        }
    }

    fn preferred_effort(&self, model: &str) -> &str {
        let levels = self.efforts_for(model);
        let preferred = self.default_efforts.get(model).map_or_else(
            || match (self.driver_name(), model) {
                ("Codex", "gpt-6-astra" | "gpt-6-luna") | ("Claude", _) => "medium",
                _ => "low",
            },
            String::as_str,
        );
        if levels.contains(&preferred) {
            preferred
        } else {
            levels.first().copied().unwrap_or_default()
        }
    }

    pub fn selection_for(&self, model: &str, previous: &Selection) -> Selection {
        let model = if model.is_empty() || model == "default" {
            self.preferred_model().unwrap_or_default()
        } else {
            model
        };
        let same = previous.provider == self.name && previous.model == model;
        let codex = self.driver_name() == "Codex" && previous.provider == self.name;
        let controls = self.controls.get(model);
        Selection {
            provider: self.name.clone(),
            model: model.to_owned(),
            model_options: if same {
                previous.model_options.clone()
            } else {
                BTreeMap::new()
            },
            effort: if same && !previous.effort.is_empty() && previous.effort != "default" {
                previous.effort.clone()
            } else {
                self.preferred_effort(model).to_owned()
            },
            fast: previous.fast
                && (if codex {
                    controls.is_none_or(|c| c.fast)
                } else {
                    same && previous.supports_fast(self.driver_name())
                }),
            ultrafast: codex && previous.ultrafast && controls.is_some_and(|c| c.ultrafast),
            ultracode: same
                && previous.ultracode
                && previous.supports_ultracode(self.driver_name()),
            ..previous.clone()
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Role {
    User,
    Assistant,
    Activity,
    Error,
    Notice,
    Compaction,
    Divider,
    Plan,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HtmlRender {
    pub title: String,
    pub height: u32,
    pub html: String,
}

/// Visible timeline data for an explicit cross-environment drop. Runtime
/// sessions, approvals, unsent drafts and attachment contents are excluded.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ThreadTranscript {
    pub thread: Id,
    pub title: String,
    pub updated: i64,
    pub entries: Vec<TranscriptEntry>,
}

/// A page of visible conversation text. Positions are opaque, exclusive
/// cursors on this machine. The page never includes files or tool output.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ThreadRead {
    pub thread_id: Id,
    pub environment_id: Option<Id>,
    pub limit: Option<u8>,
    pub before_position: Option<i64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadPage {
    pub environment_id: Id,
    pub thread_id: Id,
    pub title: String,
    #[serde(default)]
    pub working: bool,
    pub items: Vec<ThreadItem>,
    pub before_position: Option<i64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ThreadItem {
    pub position: i64,
    pub timestamp: i64,
    pub role: Role,
    pub text: String,
    pub truncated: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TranscriptEntry {
    pub id: Id,
    pub role: Role,
    pub text: String,
    pub timestamp: i64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<PathBuf>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Message {
    /// The answer belongs to the active turn and has no independent checkpoint.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub question: Option<Box<str>>,
    /// Imported transcript rows have no live turn or checkpoint behind them.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub imported: bool,
    /// Presentation metadata for a prompt sent through an agent or the CLI.
    /// It does not confer capabilities and is absent in older histories.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub agent_origin: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub html: Option<std::sync::Arc<HtmlRender>>,
    /// Record the selection for each independent prompt so the timeline can
    /// show where the model or reasoning level changed, including after reload.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selection: Option<Box<Selection>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steered_turn: Option<Id>,
    /// The interruption notice a manual continuation followed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resumed_from: Option<Id>,
    /// On an interruption notice, the prompt stopped before session startup.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interrupted_prompt: Option<Id>,
    /// The command and working directory the user was asked to approve.
    /// Keep this separate from stdout, which may itself contain a "cwd" line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approval_summary: Option<Box<str>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activity_status: Option<ActivityStatus>,
    /// Long-running tasks have their own summary outside the folded tool log.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activity_kind: Option<ActivityKind>,
    pub id: Id,
    pub thread: Id,
    pub role: Role,
    pub text: String,
    pub timestamp: i64,
    pub files: Vec<PathBuf>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ActivityKind {
    Agent,
    Background,
}

/// Older rows only stored a display prefix. Keep reading those rows while
/// new providers report lifecycle separately from arbitrary tool text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ActivityStatus {
    Pending,
    Completed,
    Failed,
    Declined,
    Notification,
}

impl ActivityStatus {
    pub fn prefix(self) -> &'static str {
        match self {
            Self::Pending => "Pending · ",
            Self::Failed => "Failed · ",
            Self::Declined => "Declined · ",
            _ => "",
        }
    }
}

impl Message {
    pub(crate) fn mark_interrupted(&mut self) {
        self.activity_status = Some(ActivityStatus::Failed);
        let label = self
            .text
            .strip_prefix(ActivityStatus::Pending.prefix())
            .unwrap_or(&self.text);
        let prefix = ActivityStatus::Failed.prefix();
        self.text = if self.activity_kind == Some(ActivityKind::Agent) {
            let (title, details) = label.split_at(label.find('\n').unwrap_or(label.len()));
            let name = title.rsplit_once(" · ").map_or(title, |(name, _)| name);
            format!("{prefix}{name} · interrupted{details}")
        } else {
            format!("{prefix}{label}")
        };
    }

    pub fn activity_status(&self) -> ActivityStatus {
        self.activity_status.unwrap_or_else(|| {
            use ActivityStatus::*;
            if self.text.starts_with("Provider retry · ")
                || self.text.starts_with("Subagents unavailable.")
            {
                return Notification;
            }
            [Pending, Failed, Declined]
                .into_iter()
                .find(|s| self.text.starts_with(s.prefix()))
                .unwrap_or(Completed)
        })
    }
    pub(crate) fn user_timestamp(&self) -> Option<i64> {
        (matches!(self.role, Role::User) && !self.agent_origin).then_some(self.timestamp)
    }

    pub fn new(thread: Id, role: Role, text: impl Into<String>) -> Self {
        Self {
            question: None,
            id: Id::new_v4(),
            thread,
            imported: false,
            agent_origin: false,
            selection: None,
            steered_turn: None,
            resumed_from: None,
            interrupted_prompt: None,
            approval_summary: None,
            activity_status: None,
            activity_kind: None,
            html: None,
            role,
            text: text.into(),
            timestamp: now(),
            files: Vec::new(),
        }
    }
}

pub fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

pub const MESSAGE_LIMIT: usize = 120_000;

/// Match the composer and JavaScript's length for astral Unicode characters.
pub fn fits_message(text: &str) -> bool {
    text.len() <= MESSAGE_LIMIT || text.encode_utf16().nth(MESSAGE_LIMIT).is_none()
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Prompt {
    /// The desktop supplies only visible, resolved references on submission.
    /// Replaying a Markdown marker or an old message grants no access.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub readable_threads: Vec<ThreadReference>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub agent_origin: bool,
    #[serde(default = "Id::new_v4")]
    pub id: Id,
    pub text: String,
    #[serde(default)]
    pub files: Vec<PathBuf>,
    #[serde(default)]
    pub selection: Selection,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StashedPrompt {
    // Older versions stored just a Prompt. Keep those entries readable.
    #[serde(flatten)]
    pub prompt: Prompt,
    #[serde(default)]
    pub stashed_at: Option<i64>,
}

impl Prompt {
    /// Append to any existing text. A stashed response reference belongs
    /// only to its original thread and never replaces a newer reply.
    pub fn append_to_draft(&self, thread: Id, draft: &mut String, files: &mut Vec<PathBuf>) {
        let (reply, text) =
            ReplyTo::split(draft).map_or((None, draft.as_str()), |(r, t)| (Some(r), t));
        let (saved, body) =
            ReplyTo::split(&self.text).map_or((None, self.text.as_str()), |(r, t)| (Some(r), t));
        let next = if body.is_empty() {
            text.to_owned()
        } else if text.trim().is_empty() {
            body.to_owned()
        } else {
            format!("{}\n\n{body}", text.trim_end())
        };
        *draft = match reply.or_else(|| saved.filter(|r| r.thread == thread)) {
            Some(reply) => reply.with_prompt(&next),
            None => next,
        };
        for path in &self.files {
            if !files.contains(path) {
                files.push(path.clone());
            }
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Edit {
    ConfigureModel {
        revision: u64,
        selection: Box<Selection>,
    },
    LeaveMissing(PathBuf),
    AdoptThread,
    SetUnread {
        turn: Option<Id>,
        unread: bool,
    },
    CloseUnusedSideChat,
    UnlinkPull(String),
    RegenerateTitle,
    CancelResume(i64),
    PlanWorktree(Option<WorktreePlan>),
    Promote(String),
    NeverSettle(bool),
    Rename(String),
    Organize(Section, Option<i64>),
    /// Changing a pin and waking a sleeping conversation are independent.
    Unpin,
    /// Restore the original ordering key only if the destination still matches.
    RestorePin {
        from: Section,
        wake: Option<i64>,
    },
    Place {
        from: Section,
        section: Section,
        before: Option<Id>,
    },
    Label(Vec<String>),
    SetDraft(String),
    Compose(String, Vec<PathBuf>),
    ReplaceUnsent {
        revision: u64,
        text: String,
        files: Vec<PathBuf>,
    },
    RemoveQueued(Id),
    /// Only replace the exact queued item the user started editing.
    UpdateQueued {
        expected: Box<Prompt>,
        replacement: Box<Prompt>,
        #[serde(default)]
        stash: bool,
    },
    ResumeQueued(Id),
    ContinueInterrupted(Id, Box<Selection>),
    ResumeQueue,
    ClearSession,
    Rewind(Id),
    RewindWithFiles {
        key: Id,
        rollback_files: bool,
    },
    Move(Option<Id>),
    Delete,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct SearchOptions {
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub regex: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ContentMatch {
    pub path: PathBuf,
    pub line: usize,
    pub text: String,
    pub ranges: Vec<std::ops::Range<usize>>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ContentResults {
    pub matches: Vec<ContentMatch>,
    pub invalid_regex: bool,
    pub truncated: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum WorkspaceAction {
    LinkPull(String),
    BranchPull,
    ChangePull {
        url: String,
        head: String,
        action: PullAction,
    },
    Status,
    BranchSummary {
        base: Option<String>,
        ignore_space: bool,
        untracked: bool,
    },
    Files(String),
    RecentFiles,
    MentionPaths,
    Find(String),
    SearchContents(String, SearchOptions),
    Compare(String, bool),
    ShowCommit(String),
    TurnDiff(Id, bool),
    Uncommitted(bool),
    CommitList,
    CommitsSince(String),
    ComparisonRefs,
    DiffIgnoringSpace(Option<PathBuf>),
    Read(PathBuf),
    Save(PathBuf, String, String),
    Diff(Option<PathBuf>),
    Review {
        path: PathBuf,
        staged: bool,
        ignore_space: bool,
    },
    Branches,
    UseCheckout(String),
    UsePreviousCheckout(PathBuf),
    Switch(String),
    SwitchRemote(String),
    Branch(String),
    Commit(String),
    CommitChanges {
        branch: String,
        files: Vec<PathBuf>,
        message: String,
        feature: bool,
        #[serde(default)]
        generated_revision: Option<String>,
    },
    Stage(PathBuf),
    Unstage(PathBuf),
    Pull,
    Push,
    PushReviewed(PushTarget),
    Publish(PublishRepository),
    History,
    PullRequests,
    Issues,
    NewPullRequest(String, String),
    Worktree(WorktreeRequest),
    Init,
    Scripts,
    Skills,
    SkillCatalog,
    /// The desktop can choose a provider before its first prompt is sent.
    /// A specific instruction file must still belong to that provider.
    ProviderSkills {
        provider: String,
        instructions: Option<PathBuf>,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PublishRepository {
    pub account: String,
    pub branch: String,
    pub repository: String,
    pub private: bool,
    pub remote: String,
    pub ssh: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SkillInfo {
    pub name: String,
    pub label: String,
    pub description: String,
    pub source: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub details: String,
    /// Project-relative or a provider-verified read-only SKILL.md file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instructions: Option<PathBuf>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct WorktreePlan {
    pub start_ref: Option<String>,
    #[serde(default)]
    pub start_remote: Option<String>,
    pub from_remote: bool,
}

/// One new conversation and checkout per model. The draft's original paths
/// let the server compare the saved draft even when images were resized.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ModelBatch {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub readable_threads: Vec<ThreadReference>,
    pub project: Id,
    pub group: Option<ThreadGroup>,
    pub worktree: WorktreeRequest,
    pub selections: Vec<Selection>,
    pub text: String,
    pub files: Vec<PathBuf>,
    pub draft_files: Vec<PathBuf>,
}

/// Older clients send just a branch name and always start at local HEAD.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum WorktreeRequest {
    Manual(String),
    Create {
        cwd: PathBuf,
        branch: String,
        directory: String,
        from_remote: bool,
        base_branch: String,
        /// Only explicit CLI bases may resolve to a tag or a commit. A
        /// branch chosen in the desktop must still exist when submitted.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        allow_revision: bool,
        #[serde(default)]
        start_ref: Option<String>,
        #[serde(default)]
        start_remote: Option<String>,
        #[serde(default)]
        submodules: Submodules,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UnusedWorktree {
    pub id: Id,
    #[serde(default)]
    pub project: Option<Id>,
    pub path: PathBuf,
    pub branch: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Submodules {
    #[default]
    Skip,
    TopLevel,
    Recursive,
    Inherit,
}

impl WorktreeRequest {
    pub fn valid_directory(directory: &str) -> bool {
        use std::path::{Component, Path};
        let path = Path::new(directory.trim());
        path.as_os_str().is_empty()
            || ((path.starts_with("~") || path.is_absolute() && path.parent().is_some())
                && path
                    .components()
                    .all(|c| c != Component::ParentDir && c.as_os_str() != ".git"))
    }

    /// The desktop previews the same relative path the server will create.
    pub fn folder(cwd: &std::path::Path, branch: &str) -> PathBuf {
        use sha2::{Digest, Sha256};
        let mut hash = Sha256::new();
        hash.update(cwd.as_os_str().as_encoded_bytes());
        hash.update([0]);
        hash.update(branch.as_bytes());
        let id = format!("{:x}", hash.finalize());
        let mut label = branch.replace(['/', '\\'], "-");
        label.truncate(label.floor_char_boundary(23));
        PathBuf::from(cwd.file_name().unwrap_or_else(|| "repository".as_ref()))
            .join(format!("{label}-{}", &id[..16]))
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LocalRef {
    pub name: String,
    pub checkout: Option<PathBuf>,
    #[serde(default)]
    pub remote: Option<String>,
    #[serde(default)]
    pub is_default: bool,
}

impl WorkspaceAction {
    pub(crate) fn concurrent_read(&self) -> bool {
        self.can_view_project() || matches!(self, Self::TurnDiff(..))
    }

    pub fn writes_git(&self) -> bool {
        matches!(
            self,
            Self::Switch(_)
                | Self::SwitchRemote(_)
                | Self::Branch(_)
                | Self::Commit(_)
                | Self::CommitChanges { .. }
                | Self::Stage(_)
                | Self::Unstage(_)
                | Self::Pull
                | Self::Push
                | Self::PushReviewed(_)
                | Self::Publish(_)
                | Self::Worktree(_)
                | Self::NewPullRequest(..)
                | Self::ChangePull { .. }
                | Self::Init
        )
    }

    /// The device can supply a draft id, never a workspace path or a write.
    pub(crate) fn can_view_project(&self) -> bool {
        use WorkspaceAction as A;
        matches!(
            self,
            A::Status
                | A::BranchSummary { .. }
                | A::Files(_)
                | A::Read(_)
                | A::RecentFiles
                | A::MentionPaths
                | A::Find(_)
                | A::SearchContents(..)
                | A::Branches
                | A::History
                | A::CommitList
                | A::ShowCommit(_)
                | A::ComparisonRefs
                | A::CommitsSince(_)
                | A::Compare(..)
                | A::Uncommitted(_)
                | A::Review { .. }
                | A::Diff(_)
                | A::DiffIgnoringSpace(_)
                | A::Scripts
                | A::Skills
                | A::SkillCatalog
        )
    }
}

#[derive(PartialEq, Clone, Debug, Default, Serialize, Deserialize)]
pub struct GitStatus {
    /// A confirmed missing directory is distinct from an ordinary non-Git folder.
    #[serde(default)]
    pub missing: bool,
    /// A managed worktree can be checked out again on an explicit send or terminal open.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub restore_worktree: bool,
    #[serde(default)]
    pub head: String,
    #[serde(default)]
    pub push_target: Option<PushTarget>,
    #[serde(default)]
    pub has_remote: bool,
    #[serde(default)]
    pub has_origin: bool,
    #[serde(default)]
    pub ahead: u64,
    #[serde(default)]
    pub behind: u64,
    #[serde(default)]
    pub default_branch: bool,
    #[serde(default)]
    pub github: Option<String>,
    pub branch: String,
    pub upstream: String,
    pub changes: Vec<Change>,
    pub added: u64,
    pub removed: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PushTarget {
    pub remote: String,
    pub branch: String,
    pub local: String,
    // Includes the local tip and configured push URLs. Never send URLs
    // containing credentials to the desktop.
    pub revision: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BranchSummary {
    pub branch: String,
    pub base: Option<String>,
    pub added: u64,
    pub removed: u64,
    pub ahead_of_default: Option<bool>,
}

#[derive(PartialEq, Clone, Debug, Serialize, Deserialize)]
pub struct Change {
    #[serde(default)]
    pub added: u64,
    #[serde(default)]
    pub removed: u64,
    pub path: PathBuf,
    pub status: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum WorkspaceResult {
    Linked(LinkedPull),
    BranchPull(Option<LinkedPull>),
    PullChanged(String),
    Status(GitStatus),
    BranchSummary(Option<BranchSummary>),
    Paths {
        files: Vec<PathBuf>,
        directories: Vec<PathBuf>,
    },
    ExplorerPaths {
        files: Vec<PathBuf>,
        directories: Vec<PathBuf>,
        #[serde(default)]
        ignored: Vec<PathBuf>,
    },
    CommitList(Vec<(String, String, String)>),
    ComparisonRefs {
        head: String,
        local: Vec<String>,
        remote: Vec<String>,
    },
    RecentFiles(Vec<(PathBuf, u64)>),
    MentionPaths(Vec<(PathBuf, bool)>),
    Matches(Vec<(PathBuf, usize, String)>),
    Contents(ContentResults),
    File(PathBuf, String, String),
    Diff(String),
    CommitDiff {
        hash: String,
        subject: String,
        text: String,
    },
    BranchDiff {
        head: String,
        base: Option<String>,
        text: String,
    },
    Branches(Vec<LocalRef>),
    Output(String, String),
    Saved(PathBuf, String),
    SelectedCheckout(PathBuf),
    Worktree(PathBuf),
    WorktreeWarning(PathBuf, String),
    Scripts(Vec<(String, String)>),
    Skills(Vec<String>),
    SkillCatalog(Vec<SkillInfo>),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ActionHooks {
    pub on_create: bool,
    pub wait_for_setup: bool,
    pub on_settle: bool,
    pub stop_on_settle: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum TerminalAction {
    Open {
        rows: u16,
        cols: u16,
        #[serde(default)]
        stop_on_settle: bool,
    },
    Write(Vec<u8>),
    Resize {
        rows: u16,
        cols: u16,
    },
    Close,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct HostResources {
    pub cpu_count: usize,
    pub cpu_percent: Option<u8>,
    pub memory: Option<ResourceBytes>,
    pub disk: Option<ResourceBytes>,
    pub cpu_pressure: Pressure,
    pub io_pressure: Pressure,
    pub memory_pressure: Pressure,
    pub disk_pressure: Pressure,
    /// Onset in epoch milliseconds, in the same order as pressure_levels.
    /// Older servers don't identify individual periods of severe pressure.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub severe_since: Option<[Option<i64>; 4]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub processes: Option<Box<ProcessSnapshot>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cleanup: Option<CleanupReport>,
}

impl HostResources {
    pub fn pressure_levels(&self) -> [Pressure; 4] {
        [
            self.memory_pressure,
            self.disk_pressure,
            self.cpu_pressure,
            self.io_pressure,
        ]
    }
}

/// Only the server and its descendants. No argv, environment or paths.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ProcessSnapshot {
    pub at_ms: i64,
    pub rows: Vec<ProcessCounters>,
    pub elapsed_us: u64,
    pub proc_reads: u32,
    pub proc_bytes: u64,
    pub proc_read_us: u64,
    pub skipped: u32,
    pub limited: bool,
    pub on_battery: Option<bool>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProcessCounters {
    pub pid: u32,
    pub parent: Option<u32>,
    /// Distinguishes reused PIDs on the same host.
    pub start_ticks: u64,
    pub name: String,
    pub cpu_us: u64,
    pub resident: Option<u64>,
    pub peak: Option<u64>,
    pub read_bytes: Option<u64>,
    pub write_bytes: Option<u64>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct CleanupReport {
    pub finished: i64,
    pub removed: usize,
    pub incomplete: usize,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct ResourceBytes {
    pub available: u64,
    pub total: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Pressure {
    #[default]
    Normal,
    Elevated,
    Severe,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EnvironmentLink {
    pub status: String,
    pub linked: i64,
    pub reached: i64,
    pub id: Id,
    pub name: String,
    pub address: String,
    pub permission: Option<Permission>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum ThreadTransfer {
    /// Persisted before the destination can accept anything. A lost reply
    /// must be reconciled against the destination's durable receipt.
    Sending {
        id: Id,
        environment: Id,
        label: String,
    },
    Moved {
        environment: Id,
        label: String,
        thread: Id,
    },
    Received {
        label: String,
        needs_review: bool,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MoveProject {
    pub id: Id,
    pub name: String,
    pub root: PathBuf,
    pub repository: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MoveDestination {
    pub environment: Id,
    pub label: String,
    pub unavailable: Option<String>,
    pub projects: Vec<MoveProject>,
    pub matched: Option<Id>,
}

#[derive(Clone, Serialize, Deserialize)]
pub enum LinkRequest {
    ReadThread(ThreadRead),
    /// Only handled by the same-user socket. Never accepted over WebSocket or MCP.
    Access(AccessRequest),
    Name(Option<String>),
    MoveOptions(Id),
    MoveThread {
        thread: Id,
        revision: u64,
        environment: Id,
        project: Option<Id>,
    },
    ResolveMove(Id),
    Refresh,
    Enable(bool),
    Connect {
        address: String,
        code: String,
        permission: Option<Permission>,
        #[serde(default)]
        remember: bool,
    },
    Forget(Id),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum AccessRequest {
    Pair {
        label: String,
        seconds: u64,
        scopes: Vec<crate::transport::pairing::Scope>,
        allow_reconnect: bool,
    },
    ListPairings,
    RevokePairing(Id),
    ListSessions,
    RevokeSession(Id),
}

/// Public management data only. The ID is generated independently from the
/// one-time code and any access granted after redemption.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccessRecord {
    pub id: Id,
    pub label: String,
    pub kind: String,
    pub scopes: Vec<String>,
    pub connected: Option<bool>,
    pub expires_at: Option<String>,
}

/// Small, point-in-time fields for CLI listings. Do not broadcast these
/// or load every conversation's history into the desktop snapshot.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ThreadActivity {
    pub item_count: i64,
    pub agent_origin: bool,
    pub waiting: bool,
}

// Removal is conditional on the project and conversations the user saw when
// opening the confirmation. A later draft or a second client's new thread
// invalidates the request, even if the number of threads stayed the same.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectRemoval {
    pub id: Id,
    pub name: String,
    pub path: PathBuf,
    pub threads: BTreeMap<Id, u64>,
    pub listed: usize,
    pub drafts: usize,
}

impl Snapshot {
    pub fn active_history_sources(&self) -> BTreeMap<String, Id> {
        let settings = &self.options.preferences;
        let enabled = |key: &str, default| settings.get(key).map_or(default, |v| v == "true");
        self.usage_history
            .iter()
            .flatten()
            .filter(|(name, _)| {
                enabled(&format!("usage.show.{name}"), false)
                    && enabled(
                        &format!("agent.{name}"),
                        !enabled("agents.configured", false),
                    )
                    && self
                        .providers
                        .iter()
                        .any(|p| p.name == **name && p.driver_name() == p.name)
            })
            .map(|(name, revision)| (name.clone(), *revision))
            .collect()
    }

    /// Activating a hidden driver is a first-time setup only. A disabled or
    /// previously used account must keep its own identity and launcher.
    pub fn can_activate(&self, p: &Provider) -> bool {
        let prefs = &self.options.preferences;
        let name = &p.name;
        p.unconfigured
            && !p.custom
            && !matches!(name.as_str(), "Codex" | "Claude")
            && prefs.get("agents.configured").is_some_and(|v| v == "true")
            && ![
                "agent",
                "provider-label",
                "provider-color",
                "provider-modified",
            ]
            .iter()
            .any(|prefix| prefs.contains_key(&format!("{prefix}.{name}")))
            && self.options.selection.provider != *name
            && !self.threads.iter().any(|t| {
                t.selection.provider == *name
                    || t.sessions.contains_key(name)
                    || t.usage_by_provider.contains_key(name)
                    || t.queue.iter().any(|q| q.selection.provider == *name)
                    || t.tasks
                        .iter()
                        .any(|task| task.prompt.selection.provider == *name)
            })
            && !self
                .stash
                .iter()
                .any(|s| s.prompt.selection.provider == *name)
    }

    pub fn project_removal(&self, id: Id) -> Option<ProjectRemoval> {
        let (name, path) = if id.is_nil() {
            let name = self
                .options
                .preferences
                .get("project.scratch-name")
                .cloned()
                .unwrap_or_else(|| "No project".into());
            (name, self.scratch_workspace_root.clone()?)
        } else {
            let p = self.projects.iter().find(|p| p.id == id)?;
            (p.name.clone(), p.path.clone())
        };
        let mut removal = ProjectRemoval {
            id,
            name,
            path,
            threads: BTreeMap::new(),
            listed: 0,
            drafts: 0,
        };
        for t in self
            .threads
            .iter()
            .filter(|t| t.project.unwrap_or_default() == id)
        {
            removal.threads.insert(t.id, t.revision);
            if !t.side_chat && !t.unsent && t.section != Section::Archived {
                removal.listed += 1;
            }
            if !t.draft.is_empty() || !t.draft_files.is_empty() {
                removal.drafts += 1;
            }
        }
        Some(removal)
    }
}

// Requests can carry private provider credentials. Don't expose their values in Debug.
#[derive(Clone, Serialize, Deserialize)]
pub enum Request {
    Workflow(WorkflowRequest),
    Link(LinkRequest),
    Generator(GeneratorRequest),
    HostResources,
    ListUnusedWorktrees,
    RemoveUnusedWorktree(Id),
    Snapshot,
    AddProject(PathBuf),
    /// Only repair a still-missing path. A project id updates all conversations
    /// using its root. A detached checkout is local to the named thread.
    RecoverWorkspace {
        thread: Id,
        previous: PathBuf,
        project: Option<Id>,
        path: String,
    },
    ProjectSources,
    ScanHistory(Vec<String>),
    ImportHistory {
        sources: Vec<String>,
        sessions: Vec<Id>,
    },
    SourceTools,
    RefreshProjectFile(Id),
    GithubRepository(String),
    PullDetail(String),
    CheckoutPull {
        project: Id,
        url: String,
        head: String,
        separate: bool,
        selection: Selection,
    },
    PullDiff(String),
    BrowseFolders(String),
    TrackFolder {
        project: Id,
        path: String,
        add: bool,
    },
    Repository(Id, PathBuf, WorkspaceAction),
    /// Browse another registered project without changing the conversation checkout.
    ProjectFile(Id, Id, WorkspaceAction),
    /// An editor on a read-only desktop has a draft ID, no server thread
    /// and no authority to choose the filesystem root.
    ViewProject(Id, Id, WorkspaceAction),
    /// In-process desktop navigation only. Never accept a filesystem root
    /// from a serialized command (including a local socket or paired viewer).
    #[serde(skip)]
    DesktopTree(Id, PathBuf, Vec<PathBuf>),
    #[serde(skip)]
    DesktopRead(Id, PathBuf, PathBuf),
    OpenProjectFolder {
        path: String,
        create: bool,
        origin: Option<String>,
    },
    Inbox {
        project: Id,
        pull_requests: bool,
    },
    CreateProject {
        name: String,
        origin: Option<String>,
        #[serde(default)]
        publish: Option<String>,
    },
    Import {
        id: Id,
        project: Option<Id>,
        path: PathBuf,
    },
    RenameProject(Id, String),
    RemoveProject(Id),
    RemoveProjectAndThreads(Vec<ProjectRemoval>),
    New {
        id: Id,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        project: Option<Id>,
        selection: Selection,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        group: Option<ThreadGroup>,
        #[serde(default)]
        planned_worktree: Option<WorktreePlan>,
        /// Start an empty conversation in an existing project checkout.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        checkout_from: Option<Id>,
    },
    Edit(Id, Edit),
    PlaceThreads(Vec<ThreadPlacement>),
    SetThreadGroup {
        /// Membership as seen when the menu was opened. Check the whole batch before writing.
        threads: Vec<(Id, Option<ThreadGroup>)>,
        group: Option<ThreadGroup>,
    },
    Fork(Id, Id, Option<Id>),
    SideChat(
        Id,
        Id,
        #[serde(default)] Option<Selection>,
        #[serde(default, skip_serializing_if = "String::is_empty")] String,
    ),
    History(Id),
    InspectThread(Id),
    ThreadActivity(Id),
    /// Validate a CLI send against the model and permissions just displayed.
    PostMessage {
        thread: Id,
        selection: Selection,
        text: String,
    },
    ReadTranscript(Id),
    PrepareTriage,
    StageAttachment(FileUpload),
    CancelUpload(Id),
    ReadAttachment(StagedFile, usize),
    AttachTranscript {
        destination: Id,
        source: String,
        transcript: Box<ThreadTranscript>,
    },
    Search(String),
    SearchMessages(String),
    Send(Id, Prompt),
    SubmitDraft(Id, Prompt),
    SubmitInWorktree(Id, Box<WorktreeRequest>, Prompt),
    SubmitModels(Id, Box<ModelBatch>),
    CancelWorktree(Id, Id),
    /// Only the originating connection can cancel its outstanding command.
    CancelGit(u64),
    Redirect(Id, Id, Prompt),
    Steer(Id, Id, String),
    SteerQueued(Id, Id, Id),
    Interrupt(Id),
    Answer(Id, Id, String),
    /// Text typed into a private field, even when it equals a button label.
    AnswerText(Id, Id, String),
    AnswerWithFiles {
        thread: Id,
        question: Id,
        text: String,
        files: Vec<StagedFile>,
    },
    Settings(Options),
    SetUsageHistory {
        provider: String,
        allowed: bool,
    },
    ReadUsageHistory,
    SetModelPrices {
        previous: Option<String>,
        prices: crate::usage_rates::Prices,
    },
    SetActions {
        key: String,
        previous: Option<String>,
        actions: String,
    },
    SetCleanup(Option<Id>, String, Option<String>),
    SetAutoPull(Option<Id>, Option<bool>),
    AddQuotaSource {
        hub: bool,
        url: String,
        token: String,
        label: String,
    },
    RemoveQuotaSource(Id),
    RefreshQuotas,
    Workspace(Id, WorkspaceAction),
    Terminal(Id, Id, TerminalAction),
    Terminals(Id),
    Scrollback(Id, Id),
    RefreshProviders,
    ProviderEnvironment(String),
    ResetProvider(String),
    SetProviderRuntime {
        name: String,
        key: String,
        value: String,
    },
    SetProviderVariable {
        name: String,
        key: String,
        value: Option<String>,
    },
    AddAgent {
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        activate_builtin: bool,
        name: String,
        executable: String,
        arguments: Vec<String>,
        #[serde(default)]
        driver: Option<String>,
        #[serde(default)]
        auth_method: Option<String>,
        #[serde(default)]
        variables: BTreeMap<String, String>,
        #[serde(default)]
        runtime: BTreeMap<String, String>,
    },
    RemoveAgent(String),
    Stash(Id, Prompt),
    RestoreStash(Id, Id, String, Vec<PathBuf>),
    RemoveStash(Id),
    Task(Id, TaskAction),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Question {
    /// Monotonic provider deadline. Only meaningful on the originating server.
    #[serde(skip)]
    pub(crate) deadline: Option<tokio::time::Instant>,
    #[serde(default)]
    pub turn: Id,
    pub id: Id,
    pub thread: Id,
    pub prompt: String,
    pub choices: Vec<String>,
    /// Only new servers can distinguish literal private text from a choice.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub literal_text: bool,
    /// Absent when a client is talking to an earlier server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<QuestionInput>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum QuestionInput {
    Choice,
    Private,
    Text(QuestionForm),
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct QuestionForm {
    pub remaining: usize,
    pub allow_empty: bool,
    pub multiple: bool,
    pub header: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub initial: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub descriptions: Vec<String>,
}

#[derive(Default, Clone, Debug, Serialize, Deserialize)]
pub struct SetupDetails {
    pub base: String,
    pub branch: String,
    pub path: Option<PathBuf>,
}

/// The strongest matching message in one conversation. `query` preserves
/// the spelling visible in the message for the client's Find action.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MessageMatch {
    pub thread: Id,
    pub message: Id,
    pub role: Role,
    pub excerpt: String,
    pub query: String,
    /// Older servers returned preordered rows without ranking metadata.
    #[serde(default)]
    pub quality: u16,
    #[serde(default)]
    pub hits: usize,
    #[serde(default)]
    pub timestamp: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Event {
    ThreadPage(ThreadPage),
    PairingUrl(String, AccessRecord),
    AccessList(Vec<AccessRecord>),
    MoveOptions {
        thread: Id,
        scratch: bool,
        destinations: Vec<MoveDestination>,
    },
    Workflows(Box<WorkflowPage>),
    WorkflowFile {
        file: String,
        source: String,
    },
    WorkflowChanged,
    WorkflowResult(serde_json::Value),
    SettingUp {
        thread: Id,
        prompt: Id,
        stage: usize,
        labels: [String; 5],
        #[serde(default)]
        details: SetupDetails,
    },
    ProviderEnvironment {
        name: String,
        keys: Vec<String>,
        runtime: BTreeMap<String, String>,
    },
    HostResources(Option<HostResources>),
    UnusedWorktrees(Vec<UnusedWorktree>),
    RemovedWorktree(Id),
    Snapshot(Snapshot),
    Resync(Snapshot, Vec<Question>),
    Accepted(Id),
    /// Failed indexes refer to the original selection order.
    SubmittedModels {
        failed: Vec<(usize, String)>,
    },
    QueuedBehindQuestion(Id, Question),
    TurnEnded(Id, Option<String>),
    PromptSuggestion(Id, Option<PromptSuggestion>),
    Stash(Vec<StashedPrompt>),
    Rewound(Id, Prompt),
    Project(Project),
    SessionProjects(Vec<HistoryProject>, bool),
    HistoryImported {
        first_project: Option<Id>,
        imported: usize,
        skipped: usize,
    },
    AutoPulled(Id),
    ProjectSources {
        root: PathBuf,
        github: Option<String>,
        #[serde(default)]
        github_unknown: bool,
    },
    SourceTools {
        git_version: Option<String>,
        github_version: Option<String>,
        github: Option<String>,
    },
    GithubRepository {
        name: String,
        url: String,
    },
    CreatedProject(Project, Option<ProjectWarning>),
    /// A missing directory can be created. An empty directory is already usable.
    Folders(Option<Vec<String>>),
    Inbox(Id, Vec<serde_json::Value>),
    PullDetail(serde_json::Value),
    PullDiff(String),
    Thread(Box<Thread>),
    Removed(Id),
    History(Id, Vec<Message>),
    ThreadState(Box<Thread>, Option<Box<Question>>),
    ThreadActivity(BTreeMap<Id, ThreadActivity>),
    UsageHistory(UsageHistory),
    Posted {
        environment: Id,
        message: Id,
        queued: bool,
    },
    Transcript(Box<ThreadTranscript>),
    TriageReady(PathBuf),
    AttachmentStaged(Id, PathBuf),
    AttachmentChunk {
        size: usize,
        base64: String,
        #[serde(default)]
        modified: Option<std::time::SystemTime>,
    },
    TranscriptAttached(Id, PathBuf),
    Message(Message),
    Delta(Id, Id, usize, String),
    Question(Question),
    Answered(Id, Id),
    QuestionExpired(Id, Id),
    Search(String, Vec<Id>),
    MessageMatches(String, Vec<MessageMatch>),
    Workspace(Id, WorkspaceResult),
    Terminals(Id, Vec<Id>, #[serde(default)] Vec<(Id, String)>),
    TerminalActivity(Id, Id, Option<String>),
    ActionStarted {
        thread: Id,
        terminal: Id,
        action: Id,
    },
    Terminal(Id, Id, u64, Vec<u8>),
    Closed(Id, Id),
    RefreshTerminals,
    Disconnected(String),
    Error(String),
    Ok,
}

pub use crate::schedule::{Schedule, ScheduledTask, TaskDefinition, TaskMode, TaskWorkspace};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum TaskAction {
    Create(Box<Schedule>, Prompt),
    Save(Box<TaskDefinition>),
    Run(Id),
    Remove(Id),
    Pause(Id, bool),
}
