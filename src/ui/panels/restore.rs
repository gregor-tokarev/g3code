//! Per-thread navigation state. Persist paths and IDs only. File contents and diff
//! text always come from the currently selected checkout or a live editor.
use super::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Component, Path};

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
pub(super) enum Tab {
    Side(Id),
    LinkedThread(Id, Id),
    Browser(Id),
    Terminal(Id),
    Device,
    Launcher,
    Diff,
    Files,
    Document,
    Linked,
    PullRequest,
    Agents,
    Changes,
}

impl Tab {
    fn saved(panel: Panel) -> Option<Self> {
        match panel {
            Panel::Side(id) => Some(Self::Side(id)),
            Panel::LinkedThread(machine, thread) => Some(Self::LinkedThread(machine, thread)),
            Panel::BrowserTab(id) => Some(Self::Browser(id)),
            Panel::TerminalTab(group) => Some(Self::Terminal(group)),
            Panel::Device => Some(Self::Device),
            Panel::Launcher => Some(Self::Launcher),
            Panel::Diff => Some(Self::Diff),
            Panel::Files => Some(Self::Files),
            Panel::Document => Some(Self::Document),
            Panel::Linked => Some(Self::Linked),
            Panel::PullRequest => Some(Self::PullRequest),
            Panel::Agents => Some(Self::Agents),
            Panel::Changes => Some(Self::Changes),
            _ => None,
        }
    }
    pub(super) fn panel(self) -> Panel {
        match self {
            Self::Side(id) => Panel::Side(id),
            Self::LinkedThread(machine, thread) => Panel::LinkedThread(machine, thread),
            Self::Browser(id) => Panel::BrowserTab(id),
            Self::Terminal(group) => Panel::TerminalTab(group),
            Self::Device => Panel::Device,
            Self::Launcher => Panel::Launcher,
            Self::Diff => Panel::Diff,
            Self::Files => Panel::Files,
            Self::Document => Panel::Document,
            Self::Linked => Panel::Linked,
            Self::PullRequest => Panel::PullRequest,
            Self::Agents => Panel::Agents,
            Self::Changes => Panel::Changes,
        }
    }
}

// Deliberately limit restoration to read operations. Never dispatch an
// arbitrary serialized WorkspaceAction from saved window state.
#[derive(Serialize, Deserialize)]
pub(super) enum Review {
    // Earlier versions saved Changes for every default review.
    Changes,
    BranchChanges,
    Uncommitted,
    Commit(String),
    Branch(String),
    Turn(Id),
    File(PathBuf, bool),
}

impl Review {
    fn source(&self, ignore: bool) -> WorkspaceAction {
        match self {
            Self::Uncommitted => WorkspaceAction::Uncommitted(ignore),
            Self::Commit(sha) => WorkspaceAction::ShowCommit(sha.clone()),
            Self::Branch(name) => WorkspaceAction::Compare(name.clone(), ignore),
            Self::Turn(turn) => WorkspaceAction::TurnDiff(*turn, ignore),
            Self::File(path, staged) => WorkspaceAction::Review {
                path: path.clone(),
                staged: *staged,
                ignore_space: ignore,
            },
            Self::Changes | Self::BranchChanges if ignore => {
                WorkspaceAction::DiffIgnoringSpace(None)
            }
            Self::Changes | Self::BranchChanges => WorkspaceAction::Diff(None),
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct SavedBrowser {
    id: Id,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    chosen: Option<(String, Option<PathBuf>)>,
}

#[derive(Clone, Serialize, Deserialize)]
struct SavedTerminal {
    group: Id,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    shells: Vec<Id>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    active: Option<Id>,
}

#[derive(Serialize, Deserialize)]
struct Layout {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pull: Option<(String, String)>,
    cwd: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    width: Option<f32>,
    tabs: Vec<Tab>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    order: Vec<(Tab, Option<PathBuf>)>,
    last: Option<Tab>,
    visible: bool,
    #[serde(default)]
    maximized: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    browsers: Vec<SavedBrowser>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    terminals: Vec<SavedTerminal>,
    paths: Vec<PathBuf>,
    temporary: Option<PathBuf>,
    document: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    folder: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    folders: BTreeMap<PathBuf, PathBuf>,
    #[serde(default, skip_serializing_if = "HashSet::is_empty")]
    local_parents: HashSet<PathBuf>,
    preview: bool,
    #[serde(default)]
    prefer_preview: Option<bool>,
    file_tree_hidden: bool,
    #[serde(default, skip_serializing)]
    expanded: HashSet<PathBuf>,
    #[serde(default)]
    visited: HashSet<PathBuf>,
    #[serde(default, skip_serializing)]
    diff_tree: bool,
    #[serde(default)]
    comparison_base: Option<String>,
    review: Review,
    repository: Option<PathBuf>,
}

// The local explorer can visit files beyond a registered project. Keep
// explicit selections separate from tab order and server-owned drafts.
// A received link or an added layout path cannot add a local selection.
#[derive(Serialize, Deserialize)]
struct LocalSelections {
    cwd: PathBuf,
    files: HashMap<PathBuf, PathBuf>,
    #[serde(default)]
    folders: HashSet<PathBuf>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::ui) enum FileOpenMode {
    Open {
        temporary: bool,
    },
    Reload {
        temporary: bool,
        editor: EntityId,
        revision: u64,
    },
    SilentRefresh,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::ui) enum FileOpenReply {
    Proceed(FileOpenMode),
    Handled,
    Ignore,
}

struct Opening {
    serial: u64,
    thread: Id,
    path: PathBuf,
    temporary: bool,
    origin: Option<Panel>,
}

#[derive(Default)]
pub(super) struct Navigation {
    directory: PathBuf,
    closed: Vec<ClosedView>,
    document: Option<PathBuf>,
    files: bool,
    review: Option<Review>,
    waiting: HashMap<u64, (Id, PathBuf, Panel)>,
    active: Option<u64>,
    // Only the most recent user selection can replace the active editor.
    opening: Option<Opening>,
    pub(super) returning: Option<(PathBuf, PathBuf)>,
    pub(super) from_tab: bool,
    reads: HashSet<u64>,
    pub(super) refreshing: HashMap<u64, (Id, PathBuf)>,
    pub(super) reloading: HashMap<u64, (Id, PathBuf, bool, EntityId, u64)>,
    pub(super) overwrite_reads: HashMap<u64, (Id, PathBuf, String, EntityId)>,
}

mod closed;
pub(super) use closed::ClosedTab;
use closed::{CLOSED_LIMIT, ClosedView};

fn relative_file(path: &Path) -> bool {
    !path.as_os_str().is_empty() && path.components().all(|p| matches!(p, Component::Normal(_)))
}

fn valid_folder(folder: &Path, trail: &Path) -> bool {
    (folder.as_os_str().is_empty() || relative_file(folder))
        && (trail.as_os_str().is_empty() || relative_file(trail))
        && trail.starts_with(folder)
}

impl Navigation {
    // Expansion belongs to the checkout on this endpoint. Open files, tab
    // order and the selected document remain specific to each conversation.
    fn expanded_roots(&self) -> Vec<(PathBuf, Vec<PathBuf>)> {
        std::fs::read(self.directory.join("expanded-folders.json"))
            .ok()
            .and_then(|data| serde_json::from_slice(&data).ok())
            .unwrap_or_default()
    }

    pub(super) fn expanded(&self, cwd: &Path) -> HashSet<PathBuf> {
        self.expanded_roots()
            .into_iter()
            .find(|(root, _)| root == cwd)
            .map(|(_, paths)| {
                paths
                    .into_iter()
                    .filter(|p| relative_file(p))
                    .take(100)
                    .collect()
            })
            .unwrap_or_default()
    }

    fn save_expanded(&self, cwd: &Path, expanded: &HashSet<PathBuf>) -> anyhow::Result<()> {
        let mut roots = self.expanded_roots();
        let mut paths: Vec<_> = expanded
            .iter()
            .filter(|p| relative_file(p))
            .cloned()
            .collect();
        paths.sort_by(|a, b| {
            a.components()
                .count()
                .cmp(&b.components().count())
                .then_with(|| a.cmp(b))
        });
        paths.truncate(100);
        let prior = roots.iter().find(|(root, _)| root == cwd);
        if prior.map_or(paths.is_empty(), |(_, old)| old == &paths) {
            return Ok(());
        }
        roots.retain(|(root, _)| root != cwd);
        if !paths.is_empty() {
            roots.insert(0, (cwd.to_owned(), paths));
        }
        roots.truncate(20);
        std::fs::create_dir_all(&self.directory)?;
        let tmp = tempfile::NamedTempFile::new_in(&self.directory)?;
        serde_json::to_writer(tmp.as_file(), &roots)?;
        tmp.persist(self.directory.join("expanded-folders.json"))?;
        Ok(())
    }

    pub(super) fn load(client: &Client) -> Self {
        let directory = client.local_state_path("panels");
        let mut closed: Vec<ClosedView> = std::fs::read(directory.join("recently-closed.json"))
            .ok()
            .and_then(|data| serde_json::from_slice(&data).ok())
            .unwrap_or_default();
        closed.retain(|entry| entry.tab.valid());
        closed.drain(..closed.len().saturating_sub(CLOSED_LIMIT));
        Self {
            directory,
            closed,
            ..Self::default()
        }
    }

    fn path(&self, id: Id) -> PathBuf {
        self.directory.join(format!("{id}.json"))
    }

    fn selection_path(&self, id: Id) -> PathBuf {
        self.directory.join(format!("{id}.selected.json"))
    }

    fn save_selections(&self, id: Id, selections: LocalSelections) -> anyhow::Result<()> {
        let path = self.selection_path(id);
        if selections.files.is_empty() && selections.folders.is_empty() {
            if path.exists() {
                std::fs::remove_file(path)?;
            }
            return Ok(());
        }
        std::fs::create_dir_all(&self.directory)?;
        let tmp = tempfile::NamedTempFile::new_in(&self.directory)?;
        serde_json::to_writer(tmp.as_file(), &selections)?;
        tmp.persist(path)?;
        Ok(())
    }

    pub(super) fn restoring_diff(&self) -> bool {
        self.review.is_some()
    }
    pub(super) fn loaded(&mut self, panel: Panel) {
        match panel {
            Panel::Document => self.document = None,
            Panel::Diff => self.review = None,
            _ => {}
        }
        if self
            .active
            .and_then(|serial| self.waiting.get(&serial))
            .is_some_and(|(_, _, target)| *target == panel)
        {
            self.active = None;
        }
    }

    fn save(&self, id: Id, layout: Layout) -> anyhow::Result<()> {
        if let Err(err) = self.save_expanded(&layout.cwd, &layout.expanded) {
            eprintln!("Could not save expanded folders: {err}");
        }
        let path = self.path(id);
        // Opening the surface chooser is a visible panel state in its own
        // right. It has no tab until a surface has been picked.
        if layout.tabs.is_empty()
            && layout.last != Some(Tab::Launcher)
            && !layout.maximized
            && layout.width.is_none()
        {
            if path.exists() {
                std::fs::remove_file(path)?;
            }
            return Ok(());
        }
        std::fs::create_dir_all(&self.directory)?;
        let tmp = tempfile::NamedTempFile::new_in(&self.directory)?;
        serde_json::to_writer(tmp.as_file(), &layout)?;
        tmp.persist(path)?;
        Ok(())
    }
}

impl Workspace {
    pub(in crate::ui) fn cancel_file_open(&mut self) {
        self.panel_state.navigation.opening = None;
        self.panel_state.navigation.returning = None;
        self.panel_state.navigation.from_tab = false;
        self.panel_state.files.tree_open = None;
        self.jump = None;
    }

    pub(in crate::ui) fn request_file(&mut self, id: Id, path: PathBuf, temporary: bool) {
        self.request_file_from(id, path, temporary, self.selection.provider.clone());
    }

    pub(in crate::ui) fn request_file_from(
        &mut self,
        id: Id,
        path: PathBuf,
        temporary: bool,
        provider: String,
    ) {
        let nav = &mut self.panel_state.navigation;
        nav.opening = None;
        nav.returning = None;
        nav.from_tab = false;
        let request = if self.client.local.is_some()
            && let Some(root) = self.panel_state.files.local_documents.get(&path)
        {
            Request::DesktopRead(id, root.clone(), path.clone())
        } else {
            Self::file_request(
                &self.state.projects,
                id,
                WorkspaceAction::Read(path.clone()),
                &provider,
            )
        };
        match self.client.send(request) {
            Ok(serial) => {
                nav.loaded(Panel::Document);
                nav.opening = Some(Opening {
                    serial,
                    thread: id,
                    path,
                    temporary,
                    origin: self.panel,
                });
                nav.reads.insert(serial);
            }
            Err(error) => {
                self.jump = None;
                self.toast = Some(format!("Cannot contact the server. {error}"));
            }
        }
    }

    pub(in crate::ui) fn clear_pending_file_actions(&mut self) {
        let nav = &mut self.panel_state.navigation;
        nav.refreshing.clear();
        nav.reloading.clear();
        nav.overwrite_reads.clear();
    }

    pub(in crate::ui) fn file_open_reply(
        &mut self,
        serial: Option<u64>,
        event: &mut api::Event,
        cx: &App,
    ) -> FileOpenReply {
        if let Some(serial) = serial
            && let Some((owner, path, local_text, editor)) =
                self.panel_state.navigation.overwrite_reads.remove(&serial)
        {
            match event {
                api::Event::Workspace(ev_id, WorkspaceResult::File(ev_path, _, fresh_hash))
                    if *ev_id == owner && *ev_path == path =>
                {
                    self.finish_overwrite_save(owner, path, local_text, editor, fresh_hash.clone());
                }
                api::Event::Error(reason) => {
                    if let Some(doc) = self.docs.get_mut(&owner)
                        && doc.editor.entity_id() == editor
                    {
                        doc.autosave.clear_overwriting();
                        if self.selected == Some(owner) {
                            self.toast = Some(reason.clone());
                        }
                    }
                }
                _ => {
                    if let Some(doc) = self.docs.get_mut(&owner)
                        && doc.editor.entity_id() == editor
                    {
                        doc.autosave.clear_overwriting();
                    }
                }
            }
            return FileOpenReply::Handled;
        }
        if let Some(serial) = serial
            && let Some((owner, path, temporary, editor, revision)) =
                self.panel_state.navigation.reloading.remove(&serial)
        {
            if self.selected != Some(owner) {
                return FileOpenReply::Ignore;
            }
            return match event {
                api::Event::Workspace(ev_id, WorkspaceResult::File(ev_path, _, _))
                    if *ev_id == owner && *ev_path == path =>
                {
                    FileOpenReply::Proceed(FileOpenMode::Reload {
                        temporary,
                        editor,
                        revision,
                    })
                }
                api::Event::Error(reason) => {
                    self.toast = Some(reason.clone());
                    FileOpenReply::Handled
                }
                _ => FileOpenReply::Ignore,
            };
        }
        if let Some(serial) = serial
            && let Some((owner, path)) = self.panel_state.navigation.refreshing.remove(&serial)
        {
            if self.selected == Some(owner)
                && let api::Event::Workspace(ev_id, WorkspaceResult::File(ev_path, _, _)) = event
                && *ev_id == owner
                && *ev_path == path
            {
                return FileOpenReply::Proceed(FileOpenMode::SilentRefresh);
            }
            return FileOpenReply::Ignore;
        }
        let nav = &mut self.panel_state.navigation;
        let Some(serial) = serial.filter(|s| nav.reads.remove(s)) else {
            return FileOpenReply::Proceed(FileOpenMode::Open { temporary: false });
        };
        let Some(Opening {
            thread,
            path,
            temporary,
            origin,
            ..
        }) = nav.opening.take_if(|request| request.serial == serial)
        else {
            return FileOpenReply::Ignore;
        };
        if self.selected != Some(thread)
            || origin != self.panel
            || nav
                .returning
                .as_ref()
                .is_some_and(|(folder, _)| folder != &self.panel_state.files.location)
        {
            self.jump = None;
            nav.returning = None;
            return FileOpenReply::Ignore;
        }
        if let api::Event::Error(reason) = &*event {
            if files::preview_reason(reason).is_some()
                && !self
                    .docs
                    .get(&thread)
                    .is_some_and(|doc| doc.dirty(cx) || doc.reviewing(cx))
                && let Some(cwd) = self.current().map(|t| t.cwd.clone())
            {
                self.jump = None;
                self.docs.remove(&thread);
                self.panel_state.set_owner((thread, cwd));
                self.finish_crumb(&path);
                if !self.panel_state.navigation.from_tab {
                    self.panel_state.remove_root_explorer();
                }
                self.panel_state.reveal_file(&path, false, temporary);
                self.panel_state.files.unavailable = Some((path, reason.clone()));
                self.panel_state.last = None;
                self.panel = Some(Panel::Document);
                self.remember_panels();
                return FileOpenReply::Handled;
            }
            let state = &mut self.panel_state.files;
            // A just-removed file may still be referenced by the breadcrumb.
            // Keep its original revision for the normal stale-save guard.
            if !self.client.remote
                && reason.contains("No such file or directory")
                && let Some((_, target)) = &self.panel_state.navigation.returning
                && let Some(id) = self.selected
                && let Some((path, text, hash)) = state.previous.take_if(|(p, ..)| p == target)
            {
                *event = api::Event::Workspace(id, WorkspaceResult::File(path, text, hash));
            } else {
                self.panel_state.navigation.returning = None;
            }
        }
        FileOpenReply::Proceed(FileOpenMode::Open { temporary })
    }

    pub(in crate::ui) fn files_restored(&mut self, cwd: PathBuf, cx: &mut Context<Self>) {
        // Reuse lazy tab restoration so a deleted file gets the normal
        // missing-file view, and background reads never steal composer focus.
        for thread in self.state.threads.iter().filter(|t| t.cwd == cwd) {
            let id = thread.id;
            if let Some(doc) = self.docs.get(&id)
                && (!doc.path.is_absolute() || doc.path.starts_with(&cwd))
                && !doc.dirty(cx)
                && !doc.reviewing(cx)
            {
                if self.selected == Some(id) {
                    self.panel_state.navigation.document = Some(doc.path.clone());
                }
                self.docs.remove(&id);
            }
        }
        let Some(id) = self.current().filter(|t| t.cwd == cwd).map(|t| t.id) else {
            return;
        };
        self.workspace(WorkspaceAction::Status);
        self.workspace(WorkspaceAction::Files(String::new()));
        if self.panel == Some(Panel::Document) {
            self.load_selected_tab(Panel::Document, id);
        }
        if self.unfinished_diff(cx) || !self.panel_state.tabs.contains(&Panel::Diff) {
            return;
        }
        self.pending_patch = None;
        self.shown_turn = None;
        self.prepare_diff("", cx);
        self.diff.clear();
        let review = self.current_review();
        if let Review::Turn(turn) = review
            && !self
                .current()
                .is_some_and(|t| t.checkpoints.iter().any(|c| c.turn == turn))
        {
            self.follow_turn = true;
        }
        if !self.follow_turn {
            self.panel_state.navigation.review = Some(review);
            if self.panel == Some(Panel::Diff) {
                self.load_selected_tab(Panel::Diff, id);
            }
        }
    }

    pub(in crate::ui) fn retry_missing_file(&mut self) {
        if let Some(id) = self.selected
            && self.panel == Some(Panel::Document)
            && !self.docs.contains_key(&id)
            && let Some((path, _)) = &self.panel_state.files.unavailable
        {
            self.panel_state.navigation.document = Some(path.clone());
            self.load_selected_tab(Panel::Document, id);
        }
    }

    pub(in crate::ui) fn forget_panels(&mut self, id: Id) {
        if self.selected == Some(id) {
            self.cancel_file_open();
        }
        let state = &mut self.panel_state;
        let dropped: Vec<Id> = state
            .browser_owners
            .iter()
            .filter_map(|(&bid, &owner)| (owner == id).then_some(bid))
            .collect();
        for bid in dropped {
            state.browser_owners.remove(&bid);
            state.background_browsers.remove(&bid);
            state.pending_browsers.remove(&bid);
            state.last_browser_url.remove(&bid);
        }
        let _ = std::fs::remove_file(state.navigation.path(id));
        let nav = &mut state.navigation;
        let old_count = nav.closed.len();
        nav.closed.retain(|v| {
            v.owner != id && !matches!(v.tab, ClosedTab::Tab(Tab::Side(side)) if side == id)
        });
        if nav.closed.len() != old_count {
            nav.persist_closed();
        }
        if state.owner.as_ref().is_some_and(|(owner, _)| *owner == id) {
            state.owner = None;
            state.navigation.active = None;
            state.navigation.document = None;
            state.navigation.review = None;
        }
    }

    fn current_review(&self) -> Review {
        if self.follow_turn {
            return Review::Changes;
        }
        match &self.diff_source {
            Some(WorkspaceAction::Review { path, staged, .. }) => {
                Review::File(path.clone(), *staged)
            }
            Some(WorkspaceAction::Compare(name, _)) => Review::Branch(name.clone()),
            Some(WorkspaceAction::Uncommitted(_)) => Review::Uncommitted,
            Some(WorkspaceAction::ShowCommit(sha)) => Review::Commit(sha.clone()),
            Some(WorkspaceAction::TurnDiff(id, _)) => Review::Turn(*id),
            _ => Review::BranchChanges,
        }
    }

    pub(in crate::ui) fn remember_panels(&self) {
        let state = &self.panel_state;
        let Some((id, cwd)) = &state.owner else {
            return;
        };
        if self.popouts.contains(*id) {
            return;
        }
        if self.selected != Some(*id) || self.current().is_none_or(|t| t.cwd != *cwd) {
            return;
        }
        // An external tree has its own expansion state. Persist relative
        // names with the same cap and validation as a checkout's tree.
        let active = state
            .files
            .project_root
            .as_ref()
            .map(|root| (root, &state.files.expanded));
        for (root, paths) in state.files.other_expansions.iter().chain(active) {
            if root == cwd || !state.files.folders.contains_key(root) {
                continue;
            }
            let relative = paths
                .iter()
                .filter_map(|p| p.strip_prefix(root).ok())
                .filter(|p| relative_file(p))
                .map(Path::to_owned)
                .collect();
            if let Err(err) = state.navigation.save_expanded(root, &relative) {
                eprintln!("Could not save expanded folders. {err}");
            }
        }
        if self.client.local.is_some() {
            let files = state
                .files
                .local_documents
                .iter()
                .filter(|(path, _)| {
                    state.files.tabs.contains(path)
                        || self
                            .attachments
                            .get(id)
                            .is_some_and(|files| files.contains(path))
                })
                .map(|(path, root)| (path.clone(), root.clone()))
                .collect();
            let selections = LocalSelections {
                cwd: cwd.clone(),
                files,
                folders: state
                    .files
                    .local_roots
                    .iter()
                    .filter(|path| {
                        state.files.folders.contains_key(*path)
                            || self
                                .attachments
                                .get(id)
                                .is_some_and(|files| files.contains(path))
                    })
                    .cloned()
                    .collect(),
            };
            if let Err(err) = state.navigation.save_selections(*id, selections) {
                eprintln!("Could not remember local file selections. {err}");
            }
        }
        let active_tab = self
            .panel
            .filter(|panel| *panel != Panel::Launcher)
            .map(|panel| state.tab(panel));
        let mut live_tabs = state.tabs.clone();
        if let Some(tab) = active_tab
            && !live_tabs.contains(&tab)
        {
            live_tabs.push(tab);
        }
        let mut live_order = state.tab_order.clone();
        if let Some(tab) = active_tab
            && !matches!(tab, Panel::Files | Panel::Document)
            && !live_order.iter().any(|(panel, _)| *panel == tab)
        {
            live_order.push((tab, None));
        }
        let browsers = live_tabs
            .iter()
            .filter_map(|panel| {
                let Panel::BrowserTab(bid) = *panel else {
                    return None;
                };
                let bookmark = state
                    .browser_tab(bid)
                    .map(browser::Browser::bookmark)
                    .or_else(|| {
                        state.pending_browsers.get(&bid).map(|b| browser::Bookmark {
                            chosen: b.chosen.clone(),
                            url: b.url.clone(),
                            file: None,
                        })
                    })
                    .unwrap_or_default();
                let url = if bookmark.file.is_some() {
                    String::new()
                } else {
                    bookmark.url
                };
                Some(SavedBrowser {
                    id: bid,
                    url,
                    chosen: bookmark.chosen,
                })
            })
            .collect();
        let terminals = live_tabs
            .iter()
            .filter_map(|panel| {
                let Panel::TerminalTab(group) = *panel else {
                    return None;
                };
                let mut shells: Vec<Id> = self
                    .consoles
                    .iter()
                    .filter(|c| c.thread == *id && c.in_panel && c.group == group)
                    .map(|c| c.id)
                    .collect();
                if shells.is_empty()
                    && let Some(saved) = state.restored_terminals.get(&group)
                {
                    shells = saved.clone();
                }
                Some(SavedTerminal {
                    group,
                    shells,
                    active: state.terminal_members.get(&group).copied(),
                })
            })
            .collect();
        let layout = Layout {
            pull: self
                .pull_preview
                .as_ref()
                .filter(|_| live_tabs.contains(&Panel::PullRequest))
                .map(|p| (p.url.clone(), p.tab.to_owned())),
            cwd: cwd.clone(),
            width: state.width,
            tabs: live_tabs.iter().copied().filter_map(Tab::saved).collect(),
            order: live_order
                .iter()
                .filter_map(|(panel, path)| Some((Tab::saved(*panel)?, path.clone())))
                .collect(),
            last: self
                .panel
                .or(state.last)
                .map(|panel| state.tab(panel))
                .and_then(Tab::saved),
            visible: self.panel.is_some(),
            maximized: state.maximized,
            browsers,
            terminals,
            paths: state.files.tabs.clone(),
            temporary: state.files.preview_tab.clone(),
            folder: state
                .files
                .folder_key()
                .filter(|p| state.files.folders.contains_key(*p))
                .map(Path::to_owned),
            folders: state.files.folders.clone(),
            local_parents: state
                .files
                .local_roots
                .iter()
                .filter(|path| state.files.folders.contains_key(*path))
                .cloned()
                .collect(),
            document: self
                .displayed_file_path()
                .map(Path::to_owned)
                .or_else(|| state.navigation.document.clone()),
            preview: state.files.preview,
            prefer_preview: Some(state.files.prefer_preview),
            file_tree_hidden: state.files.hidden,
            expanded: state.files.expanded.clone(),
            visited: state.files.visited.clone(),
            diff_tree: state.diff.show_tree,
            comparison_base: state.diff.remembered_base.clone(),
            review: self.current_review(),
            repository: self.review_repository.clone(),
        };
        if let Err(err) = state.navigation.save(*id, layout) {
            eprintln!("Could not remember right panel tabs. {err}");
        }
    }

    pub(in crate::ui) fn restore_panels(&mut self, id: Id) {
        let Some(thread) = self.current().filter(|t| t.id == id) else {
            return;
        };
        let cwd = thread.cwd.clone();
        // Absolute tabs use either a registered project or a skill file.
        // The latter is revalidated by the server against the live catalog.
        let known = |path: &Path, folder: bool| {
            relative_file(path)
                || (!folder
                    && self.state.client_scopes.is_none()
                    && path.is_absolute()
                    && path.ends_with("SKILL.md"))
                || path.is_absolute()
                    && self.state.projects.iter().any(|p| {
                        path.strip_prefix(&p.path).is_ok_and(|suffix| {
                            (folder && suffix.as_os_str().is_empty()) || relative_file(suffix)
                        })
                    })
        };
        let state = &mut self.panel_state;
        state.maximized = false;
        state.navigation.active = None;
        state.navigation.document = None;
        state.navigation.files = false;
        state.navigation.review = None;
        // Closing the last panel removes its layout, but an unsent
        // draft may still need the files chosen in that conversation.
        state.set_owner((id, cwd.clone()));
        if self.client.local.is_some()
            && let Ok(bytes) = std::fs::read(state.navigation.selection_path(id))
            && let Ok(selected) = serde_json::from_slice::<LocalSelections>(&bytes)
            && state
                .owner
                .as_ref()
                .is_some_and(|(_, cwd)| *cwd == selected.cwd)
        {
            state.files.local_roots = selected
                .folders
                .into_iter()
                .filter(|path| path.is_absolute() && !known(path, true))
                .collect();
            state.files.local_documents = selected
                .files
                .into_iter()
                .filter(|(path, root)| {
                    root.is_absolute() && path.strip_prefix(root).is_ok_and(relative_file)
                })
                .collect();
        }
        let Ok(data) = std::fs::read(state.navigation.path(id)) else {
            self.attach_live_panel_terminals(id);
            return;
        };
        let Ok(layout) = serde_json::from_slice::<Layout>(&data) else {
            self.attach_live_panel_terminals(id);
            return;
        };
        if layout.cwd != cwd {
            self.attach_live_panel_terminals(id);
            return;
        }
        self.review_repository = layout
            .repository
            .filter(|path| self.review_roots().contains(path));
        let state = &mut self.panel_state;
        state.width = layout.width.filter(|w| (360.0..=2400.0).contains(w));
        state.maximized = layout.maximized;
        state.files.tabs = layout
            .paths
            .into_iter()
            .filter(|path| known(path, false) || state.files.local_documents.contains_key(path))
            .collect();
        state.files.preview_tab = layout
            .temporary
            .filter(|path| state.files.tabs.contains(path));
        state.files.hidden = state.explorer_hidden.unwrap_or(layout.file_tree_hidden);
        // Migrate old per-thread storage only before the first shared save.
        if !state
            .navigation
            .directory
            .join("expanded-folders.json")
            .exists()
        {
            state.files.expanded = layout.expanded;
        }
        state.files.visited = layout.visited;
        state.files.folders = layout.folders;
        // Older layouts stored only the ancestor of a registered project.
        // A sibling directory needs an explicit local selection.
        if self.client.local.is_some() {
            state
                .files
                .local_roots
                .extend(layout.local_parents.into_iter().filter(|path| {
                    path.is_absolute()
                        && state.files.folders.contains_key(path)
                        && self.state.projects.iter().any(|p| p.path.starts_with(path))
                }));
        }
        state.files.folders.retain(|path, trail| {
            valid_folder(path, trail)
                || (path.is_absolute()
                    && (known(path, true) || state.files.local_roots.contains(path))
                    && (known(trail, true)
                        || trail == path
                        || state.files.local_documents.contains_key(trail))
                    && trail.starts_with(path))
        });
        if layout.tabs.contains(&Tab::Files) {
            let requested = layout
                .folder
                .filter(|path| known(path, true) || state.files.local_roots.contains(path))
                .unwrap_or_default();
            // Old layouts can name a folder which has since been replaced
            // by its document. Only restore tabs still in the saved list.
            let folders = &state.files.folders;
            let folder = if folders.contains_key(&requested) || folders.is_empty() {
                requested
            } else {
                folders.keys().next().cloned().unwrap_or_default()
            };
            state.files.show_folder(folder.clone(), folder);
        } else {
            state.files.refresh();
        }
        state.files.preview = layout.preview;
        state.files.prefer_preview = state
            .markdown_preference
            .or(layout.prefer_preview)
            .unwrap_or(layout.preview);
        if let Some(preference) = state.markdown_preference
            && let Some(doc) = self.docs.get(&id)
            && files::markdown_supported(&doc.path)
            && doc.review.is_none()
        {
            state.files.preview = preference;
        }
        if let Some(doc) = self.docs.get(&id)
            && doc.review.is_none()
        {
            if files::table_supported(&doc.path) {
                state.files.preview = state.render_table;
            } else if files::html_supported(&doc.path) {
                state.files.preview = state.render_html;
            } else if files::diagram_supported(&doc.path) {
                state.files.preview = state.render_diagram;
            }
        }
        if state.diff.tree_preference.is_none() && layout.diff_tree {
            state.diff.tree_preference = Some(true);
            if let Some(dir) = self.client.recovery_dir.parent() {
                let _ = std::fs::write(dir.join("diff-file-tree"), "true");
            }
        }
        state.diff.show_tree = state.diff.tree_preference.unwrap_or(false);
        state.diff.remembered_base = match &layout.review {
            Review::Branch(branch) => Some(branch.clone()),
            _ => layout.comparison_base,
        };
        state.tabs = layout
            .tabs
            .into_iter()
            .map(Tab::panel)
            .filter(|tab| match tab {
                Panel::Launcher => false,
                Panel::PullRequest => layout
                    .pull
                    .as_ref()
                    .is_some_and(|(url, _)| LinkedPull::reference(url, None).is_ok()),
                Panel::Side(child) => self.state.threads.iter().any(|thread| {
                    thread.id == *child && thread.side_chat && thread.parent == Some(id)
                }),
                _ => true,
            })
            .filter(|tab| *tab != Panel::Document || !state.files.tabs.is_empty())
            .collect();
        // Older layouts hid all document tabs when a folder was selected.
        if !state.files.tabs.is_empty() && !state.tabs.contains(&Panel::Document) {
            state.tabs.push(Panel::Document);
        }
        let saved_browsers: HashMap<Id, SavedBrowser> = layout
            .browsers
            .into_iter()
            .map(|entry| (entry.id, entry))
            .collect();
        for panel in &state.tabs {
            let Panel::BrowserTab(bid) = *panel else {
                continue;
            };
            state.browser_owners.insert(bid, id);
            if !state.background_browsers.contains_key(&bid) {
                let saved = saved_browsers.get(&bid);
                let url = saved.map_or_else(String::new, |entry| entry.url.clone());
                let chosen = saved.and_then(|entry| entry.chosen.clone());
                let mut browser = browser::Browser::default();
                browser.url = url.clone();
                state.background_browsers.insert(bid, browser);
                if !url.is_empty() {
                    state.pending_browsers.insert(
                        bid,
                        browser::Bookmark {
                            chosen,
                            url,
                            file: None,
                        },
                    );
                }
            }
        }
        for saved in layout.terminals {
            if let Some(active) = saved.active {
                state.terminal_members.insert(saved.group, active);
            }
            let mut matched = false;
            for console in self.consoles.iter_mut() {
                if console.thread == id
                    && (console.group == saved.group || saved.shells.contains(&console.id))
                {
                    console.in_panel = true;
                    console.group = saved.group;
                    matched = true;
                }
            }
            if !matched && !saved.shells.is_empty() {
                state.restored_terminals.insert(saved.group, saved.shells);
            }
        }
        // An ordering hint may reorder known tabs, never add an unknown file.
        state.tab_order = layout
            .order
            .into_iter()
            .map(|(tab, path)| (tab.panel(), path))
            .filter(|(panel, path)| {
                state.tabs.contains(panel)
                    && match panel {
                        Panel::Files => state
                            .files
                            .folders
                            .contains_key(path.as_deref().unwrap_or(Path::new(""))),
                        Panel::Document => {
                            path.as_ref().is_some_and(|p| state.files.tabs.contains(p))
                        }
                        _ => path.is_none(),
                    }
            })
            .collect();
        self.attach_live_panel_terminals(id);
        let state = &mut self.panel_state;
        let mut saved_last = layout
            .last
            .map(Tab::panel)
            .filter(|p| *p == Panel::Launcher || state.tabs.contains(p));
        if saved_last.is_none() && layout.visible {
            saved_last = state
                .tab_order
                .first()
                .map(|(p, _)| *p)
                .or_else(|| state.tabs.first().copied())
                .or(Some(Panel::Launcher));
        }
        state.last = match saved_last {
            Some(Panel::BrowserTab(bid)) => {
                state.activate_browser(bid);
                state.request_focus = false;
                Some(Panel::Browser)
            }
            Some(Panel::TerminalTab(group)) => {
                state.terminal_group = Some(group);
                Some(Panel::Terminal)
            }
            other => other,
        };
        state.navigation.files =
            state.tabs.contains(&Panel::Files) || state.tabs.contains(&Panel::Document);
        if state.tabs.contains(&Panel::Document) {
            state.navigation.document = layout
                .document
                .filter(|path| state.files.tabs.contains(path))
                .or_else(|| state.files.tabs.last().cloned());
        }
        if state.tabs.contains(&Panel::Diff) {
            self.follow_turn =
                matches!(layout.review, Review::Changes) && self.review_repository.is_none();
            if !self.follow_turn {
                self.diff_source = Some(layout.review.source(self.state.options.ignore_whitespace));
                state.navigation.review = Some(layout.review);
            }
        }
        if layout.visible {
            self.panel = state.last;
            if self.panel == Some(Panel::Terminal)
                && let Some(group) = self.panel_state.terminal_group
            {
                self.console = self.terminal_tab_member(group);
            }
        }
        if self.panel_state.tabs.contains(&Panel::PullRequest)
            && let Some((url, tab)) = layout.pull
        {
            self.restore_pull(&url, &tab);
        }
    }

    fn attach_live_panel_terminals(&mut self, id: Id) {
        let mut groups = Vec::new();
        for console in &self.consoles {
            if console.thread == id && console.in_panel && !groups.contains(&console.group) {
                groups.push(console.group);
            }
        }
        for group in groups {
            let tab = Panel::TerminalTab(group);
            if !self.panel_state.tabs.contains(&tab) {
                self.panel_state.tabs.push(tab);
                self.panel_state.tab_order.push((tab, None));
            }
        }
    }

    pub(super) fn drop_restored_path(&mut self, path: &Path) {
        let state = &mut self.panel_state;
        if state.navigation.document.as_deref() != Some(path) {
            return;
        }
        state.navigation.loaded(Panel::Document);
        state.navigation.document = state.files.tabs.last().cloned();
        if state.navigation.document.is_none() {
            state.tabs.retain(|tab| *tab != Panel::Document);
            if state.last == Some(Panel::Document) {
                state.last = state.tabs.last().copied();
            }
            if self.panel == Some(Panel::Document) {
                self.panel = state.last;
            }
        }
    }

    // Load tabs lazily. A restored background file must not take focus
    // from the composer or replace an editor containing newer local edits.
    pub(super) fn load_selected_tab(&mut self, panel: Panel, id: Id) {
        let state = &mut self.panel_state;
        let nav = &mut state.navigation;
        let Some((_, cwd)) = &state.owner else { return };
        if nav
            .active
            .and_then(|serial| nav.waiting.get(&serial))
            .is_some_and(|(_, _, target)| *target == panel)
        {
            return;
        }
        let request = match panel {
            Panel::Document if !self.docs.contains_key(&id) => {
                let Some(path) = nav.document.clone() else {
                    return;
                };
                nav.files = false;
                let temporary = state.files.preview_tab.as_ref() == Some(&path);
                if !self.client.remote && Self::picture_path(&path) {
                    self.open_file_picture(id, path, temporary, true);
                    return;
                }
                if self.client.local.is_some()
                    && let Some(root) = state.files.local_documents.get(&path)
                {
                    Request::DesktopRead(id, root.clone(), path)
                } else {
                    Self::file_request(
                        &self.state.projects,
                        id,
                        WorkspaceAction::Read(path),
                        &self.selection.provider,
                    )
                }
            }
            Panel::Files | Panel::Document if nav.files => {
                nav.files = false;
                self.workspace(WorkspaceAction::Files(String::new()));
                return;
            }
            Panel::Diff => {
                let Some(source) = &nav.review else {
                    return;
                };
                let action = source.source(self.state.options.ignore_whitespace);
                self.diff_source = Some(action.clone());
                match &self.review_repository {
                    Some(path) => Request::Repository(id, path.clone(), action),
                    None => Request::Workspace(id, action),
                }
            }
            _ => return,
        };
        match self.client.send(request) {
            Ok(serial) => {
                nav.active = Some(serial);
                if panel == Panel::Diff {
                    self.review_requests.insert(
                        serial,
                        ReviewRequest {
                            repository: self.review_repository.clone(),
                            patch: true,
                            visible: true,
                        },
                    );
                }
                nav.waiting.insert(serial, (id, cwd.clone(), panel));
            }
            Err(e) => {
                nav.loaded(panel);
                self.toast = Some(format!("Cannot reopen tab. {e}"));
            }
        }
    }

    pub(in crate::ui) fn restored_tab_reply(
        &mut self,
        serial: Option<u64>,
        error: Option<&str>,
    ) -> Option<bool> {
        let serial = serial?;
        let nav = &mut self.panel_state.navigation;
        let (id, cwd, panel) = nav.waiting.remove(&serial)?;
        let active = nav.active == Some(serial);
        let repository_ok = panel != Panel::Diff
            || self
                .review_requests
                .remove(&serial)
                .is_some_and(|r| r.repository == self.review_repository);
        if active {
            nav.active = None;
        }
        let current = active
            && repository_ok
            && self.panel == Some(panel)
            && self.current().is_some_and(|t| t.id == id && t.cwd == cwd);
        if current {
            if let Some(error) = error
                && panel == Panel::Document
                && let Some(path) = self.panel_state.navigation.document.take()
                && !self.docs.contains_key(&id)
            {
                let label = if files::preview_reason(error).is_some()
                    || error.contains("inside this project")
                {
                    error.to_owned()
                } else {
                    "The file could not be accessed or read. It may be missing or inaccessible."
                        .to_owned()
                };
                self.panel_state.files.unavailable = Some((path, label));
                self.panel_state.last = None;
                self.workspace(WorkspaceAction::Files(String::new()));
                return Some(false);
            }
            self.panel_state.navigation.loaded(panel);
        }
        Some(current)
    }
}
