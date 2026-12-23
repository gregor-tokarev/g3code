use super::*;
mod browser;
mod details;
mod device;
pub(super) use details::tasks::{next_run_label, schedule_label};
pub(super) mod diff;
mod files;
pub(super) use files::{
    Autosave, FileReview, TablePreview, drag_file_icon, file_icon, markdown_supported,
    specific_file_icon, table_supported,
};
mod frame;
mod reader;
pub(super) use reader::read_only_markdown;
mod restore;
pub(super) use restore::{FileOpenMode, FileOpenReply};
mod side;
mod surfaces;
mod syntax;
pub(super) use syntax::{diff_highlighter, search_spans, supplement};

// Preserve the actual path for file operations. Desktop labels collapse
// line breaks and tabs so a filename cannot occupy the following row.
pub(super) fn path_label(text: &str) -> String {
    text.replace(['\n', '\r', '\t'], " ")
}

#[derive(Default)]
pub(super) struct PanelState {
    owner: Option<(Id, PathBuf)>,
    width: Option<f32>,
    shared_width: Option<f32>,
    resizing: bool,
    maximized: bool,
    popup: Option<Popup>,
    tabs: Vec<Panel>,
    tab_selection: Option<surfaces::TabSelection>,
    // Document is a single editor, but its tabs may straddle other panels.
    tab_order: Vec<surfaces::TabKey>,
    tab_drag: Option<surfaces::TabDrag>,
    tab_controls: Vec<FocusHandle>,
    focus_memory: HashMap<surfaces::TabKey, surfaces::TabFocus>,
    restore_surface_focus: bool,
    return_focus: Option<FocusHandle>,
    sheet_open: bool,
    initial_sheet_focus: bool,
    escaped_tab: Option<surfaces::TabKey>,
    restore_add_focus: bool,
    add_surface_bounds: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
    tab_scroll: ScrollHandle,
    tab_overflow: std::rc::Rc<std::cell::Cell<bool>>,
    reveal_tab: std::rc::Rc<std::cell::Cell<Option<usize>>>,
    last_tab_width: i32,
    side_tab_layout: Option<(Id, String, i32)>,
    last: Option<Panel>,
    focus: Option<FocusHandle>,
    pub(super) request_focus: bool,
    surface_cursor: Option<usize>,
    surface_menu_cursor: Option<usize>,
    profile_cursor: Option<usize>,
    profile_scroll: ScrollHandle,
    launcher_controls: Vec<FocusHandle>,
    launcher_scroll: ScrollHandle,
    surface_menu_scroll: ScrollHandle,
    profile_trigger: Option<FocusHandle>,
    profile_bounds: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
    panel_bounds: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
    submenu_bounds: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
    pub(super) link_cursor: usize,
    pub(super) link_scroll: ScrollHandle,
    browser: browser::Browser,
    browser_id: Id,
    browser_owners: HashMap<Id, Id>,
    pending_browsers: HashMap<Id, browser::Bookmark>,
    last_browser_url: HashMap<Id, String>,
    terminal_group: Option<Id>,
    terminal_members: HashMap<Id, Id>,
    restored_terminals: HashMap<Id, Vec<Id>>,
    spawning_terminals: HashSet<Id>,
    pub(super) terminal_close: Option<surfaces::TerminalClose>,
    background_browsers: HashMap<Id, browser::Browser>,
    devices: device::Devices,
    capture: Option<frame::Capture>,
    files: files::FileState,
    reveal_decorations: HashMap<Id, kit::component::input::LineDecorationCollection>,
    markdown_preference: Option<bool>,
    render_table: bool,
    render_html: bool,
    render_diagram: bool,
    explorer_hidden: Option<bool>,
    explorer_width: Option<f32>,
    details: details::DetailsState,
    detail_pulls: HashMap<u64, Id>,
    last_detail_focus: Option<details::LastFocus>,
    inline: bool,
    hidden_details: HashSet<Id>,
    readers: reader::Readers,
    side: Option<side::SideChat>,
    creating_side: Option<(u64, Id)>,
    diff: diff::DiffPanelState,
    navigation: restore::Navigation,
}

#[derive(Clone, Copy, PartialEq)]
enum Popup {
    Launcher,
    LauncherProfiles,
    Preview,
    Appearance,
    Profiles,
    File,
    Diff,
    Repository,
    Compare,
}

impl PanelState {
    pub(super) fn load(client: &Client) -> Self {
        let hidden_details = client
            .recovery_dir
            .parent()
            .and_then(|dir| std::fs::read(dir.join("hidden-details.json")).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        let mut state = Self {
            hidden_details,
            navigation: restore::Navigation::load(client),
            ..Self::default()
        };
        state.diff.tree_preference = client
            .recovery_dir
            .parent()
            .and_then(|dir| std::fs::read(dir.join("diff-file-tree")).ok())
            .map(|v| v == b"true");
        state.diff.show_tree = state.diff.tree_preference.unwrap_or(false);
        state.markdown_preference = client
            .recovery_dir
            .parent()
            .and_then(|dir| std::fs::read_to_string(dir.join("render-markdown")).ok())
            .and_then(|value| value.parse().ok());
        state.render_diagram = client
            .recovery_dir
            .parent()
            .and_then(|dir| std::fs::read(dir.join("render-mermaid")).ok())
            .is_none_or(|v| v != b"false");
        state.render_html = client
            .recovery_dir
            .parent()
            .and_then(|dir| std::fs::read(dir.join("render-html")).ok())
            .is_none_or(|v| v != b"false");
        state.render_table = client
            .recovery_dir
            .parent()
            .and_then(|dir| std::fs::read(dir.join("render-table")).ok())
            .is_none_or(|v| v != b"false");
        if let Some(dir) = client.recovery_dir.parent() {
            state.explorer_hidden = std::fs::read_to_string(dir.join("file-explorer-hidden"))
                .ok()
                .and_then(|value| value.parse().ok());
            state.explorer_width = std::fs::read_to_string(dir.join("file-explorer-width"))
                .ok()
                .and_then(|value| value.parse::<f32>().ok())
                .filter(|value| (160.0..=560.0).contains(value));
            state.shared_width = std::fs::read_to_string(dir.join("shared-panel-width"))
                .ok()
                .and_then(|value| value.parse::<f32>().ok())
                .filter(|value| (360.0..=2400.0).contains(value));
        }
        state
    }

    fn set_owner(&mut self, key: (Id, PathBuf)) {
        if self.owner.as_ref() != Some(&key) {
            if self.tabs.contains(&Panel::BrowserTab(self.browser_id)) {
                let old_id = self.browser_id;
                let old = std::mem::take(&mut self.browser);
                self.background_browsers.insert(old_id, old);
                if let Some((owner_id, _)) = &self.owner {
                    self.browser_owners.insert(old_id, *owner_id);
                }
            } else {
                self.browser = Default::default();
            }
            self.browser_id = Id::new_v4();
            self.diff.commits = None;
            self.diff.commit_subject = None;
            self.diff.remembered_base = None;
            self.diff.resolved_base = None;
            let expanded = self.navigation.expanded(&key.1);
            self.owner = Some(key);
            self.width = None;
            self.maximized = false;
            self.tabs.clear();
            self.readers.clear();
            self.tab_order.clear();
            self.tab_drag = None;
            self.tab_selection = None;
            self.tab_controls.clear();
            self.focus_memory.clear();
            self.restore_surface_focus = false;
            self.return_focus = None;
            self.sheet_open = false;
            self.initial_sheet_focus = false;
            self.tab_overflow.set(false);
            self.reveal_tab.set(None);
            self.escaped_tab = None;
            self.restore_add_focus = false;
            self.last_tab_width = 0;
            self.tab_scroll = ScrollHandle::new();
            self.side = None;
            self.last_browser_url.clear();
            self.terminal_group = None;
            self.terminal_members.clear();
            self.restored_terminals.clear();
            self.spawning_terminals.clear();
            self.terminal_close = None;
            self.devices = Default::default();
            self.capture = None;
            self.popup = None;
            self.last = None;
            self.link_cursor = 0;
            self.link_scroll = ScrollHandle::new();
            self.files = Default::default();
            self.files.expanded = expanded;
            self.files.prefer_preview = self.markdown_preference.unwrap_or(false);
            self.files.hidden = self.explorer_hidden.unwrap_or(false);
            self.files.tree_width = self.explorer_width;
        }
    }

    fn reveal_file(&mut self, path: &std::path::Path, at_line: bool, temporary: bool) {
        // Replace a preview in place even when a different surface was
        // opened after it. A newly opened file goes at the end of the strip.
        if temporary
            && let Some(old) = self.files.preview_tab.as_deref()
            && !self.files.tabs.iter().any(|p| p == path)
            && let Some((_, slot)) = self
                .tab_order
                .iter_mut()
                .find(|(panel, file)| *panel == Panel::Document && file.as_deref() == Some(old))
        {
            *slot = Some(path.to_owned());
        }
        self.files.reveal(path, at_line, temporary);
        if files::table_supported(path) {
            self.files.preview = self.render_table && !at_line;
        } else if files::html_supported(path) {
            self.files.preview = self.render_html && !at_line;
        } else if files::diagram_supported(path) {
            self.files.preview = self.render_diagram && !at_line;
        }
    }

    fn remove_root_explorer(&mut self) {
        self.files.folders.remove(std::path::Path::new(""));
        self.tab_order.retain(|key| *key != (Panel::Files, None));
        if self.files.folders.is_empty() {
            self.tabs.retain(|panel| *panel != Panel::Files);
        }
    }

    fn visible_tabs(&self) -> Vec<(Panel, Option<&std::path::Path>)> {
        let mut result = Vec::new();
        for &tab in &self.tabs {
            if tab == Panel::Document && !self.files.tabs.is_empty() {
                result.extend(
                    self.files
                        .tabs
                        .iter()
                        .map(|path| (tab, Some(path.as_path()))),
                );
            } else if tab == Panel::Files && !self.files.folders.is_empty() {
                result.extend(self.files.folders.keys().map(|path| {
                    (
                        tab,
                        (!path.as_os_str().is_empty()).then_some(path.as_path()),
                    )
                }));
            } else {
                result.push((tab, None));
            }
        }
        let ordered = self.tab_order.iter().map(|(p, path)| (*p, path.as_deref()));
        if !self.tab_order.is_empty() && !result.iter().copied().eq(ordered.clone()) {
            let positions = ordered
                .enumerate()
                .map(|(i, key)| (key, i))
                .collect::<HashMap<_, _>>();
            result.sort_by_cached_key(|tab| positions.get(tab).copied().unwrap_or(usize::MAX));
        }
        result
    }

    fn toggle(&mut self, popup: Popup) {
        self.popup = (self.popup != Some(popup)).then_some(popup);
    }
    fn tab(&self, panel: Panel) -> Panel {
        match panel {
            Panel::Browser => Panel::BrowserTab(self.browser_id),
            Panel::Terminal => self.terminal_group.map_or(panel, Panel::TerminalTab),
            other => other,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Panel {
    Side(Id),
    LinkedThread(Id, Id),
    Browser,
    // Tabs have stable identities even when several show the same profile.
    // The active view is always Panel::Browser.
    BrowserTab(Id),
    TerminalTab(Id),
    Device,
    Launcher,
    Linked,
    Agents,
    PullRequest,
    Terminal,
    Details,
    Files,
    Changes,
    Diff,
    Document,
    Output,
    Search,
}

impl Document {
    pub fn dirty(&self, cx: &App) -> bool {
        self.saving.is_some() || self.editor.read(cx).value().as_ref() != self.saved
    }
}
pub(super) const PAGE_LINES: usize = 500;

type LineContext<'a> = (&'a str, &'a str, usize);

// One parser supplies both the clickable rows and the quoted line numbers.
fn review_lines(diff: &str) -> impl Iterator<Item = (&str, Option<LineContext<'_>>)> {
    review_lines_on_side(diff, false)
}

fn review_lines_on_side(
    diff: &str,
    original: bool,
) -> impl Iterator<Item = (&str, Option<LineContext<'_>>)> {
    review_rows(diff).map(move |(line, row)| (line, row.map(|row| row.context(original))))
}

#[derive(Clone, Copy)]
struct ReviewRow<'a> {
    source: &'a str,
    path: &'a str,
    line: &'a str,
    old: usize,
    new: usize,
}

impl<'a> ReviewRow<'a> {
    fn context(&self, original: bool) -> LineContext<'a> {
        let old = self.line.starts_with('-') || (original && self.line.starts_with(' '));
        (
            self.source,
            self.path,
            if old { self.old } else { self.new },
        )
    }
}

fn review_rows(diff: &str) -> impl Iterator<Item = (&str, Option<ReviewRow<'_>>)> {
    let (mut before, mut after, mut source) = ("", "", "Diff");
    let (mut old, mut new) = (1usize, 1usize);
    let mut hunk = false;
    diff.lines().map(move |line| {
        let mut context = None;
        if matches!(line, "Staged for commit" | "Unstaged changes") {
            source = line;
            hunk = false;
        } else if line.starts_with("diff --git ") || line.is_empty() {
            hunk = false;
        } else if let Some(header) = line.strip_prefix("@@ -") {
            let start = |range: &str| {
                let mut fields = range.split([',', ' ']);
                let n = fields.next()?.parse::<usize>().ok()?;
                // For zero lines Git supplies the preceding line number.
                n.checked_add(usize::from(fields.next() == Some("0")))
            };
            hunk = false;
            if let Some((a, b)) = header.split_once(" +")
                && let (Some(a), Some(b)) = (start(a), start(b))
            {
                (old, new, hunk) = (a, b, true);
            }
        } else if !hunk && let Some(path) = line.strip_prefix("--- ") {
            before = path.strip_prefix("a/").unwrap_or(path);
        } else if !hunk && let Some(path) = line.strip_prefix("+++ ") {
            after = path.strip_prefix("b/").unwrap_or(path);
            old = 1;
            new = 1;
            hunk = true;
        } else if hunk && line.starts_with(['+', '-', ' ']) {
            let path = if line.starts_with('-') { before } else { after };
            context = Some(ReviewRow {
                source,
                path,
                line,
                old,
                new,
            });
            old = old.saturating_add(usize::from(!line.starts_with('+')));
            new = new.saturating_add(usize::from(!line.starts_with('-')));
        }
        (line, context)
    })
}

fn review_quote(text: &str, (source, path, number): LineContext<'_>) -> String {
    let quote = text.chars().take(500).collect::<String>();
    format!("Review {path}:{number} ({source})\n> {quote}")
}

impl Workspace {
    pub(super) fn refresh_diff_masks(&mut self, cx: &mut App) {
        self.panel_state.diff.refresh_syntax(cx);
    }

    pub(super) fn review_context(
        &self,
        id: Id,
        diff_row: Option<usize>,
        cx: &App,
    ) -> Option<String> {
        let Some(row) = diff_row else {
            let doc = self.docs.get(&id)?;
            let editor = doc.editor.read(cx);
            let text = editor.value();
            let offset = editor.selected_range().start;
            let line_no = text.get(..offset)?.bytes().filter(|&b| b == b'\n').count() + 1;
            let content = text
                .split('\n')
                .nth(line_no - 1)?
                .chars()
                .take(500)
                .collect::<String>();
            return Some(format!(
                "Review {}:{line_no}\n> {content}",
                doc.path.display()
            ));
        };
        let (text, context) = review_lines(&self.diff).nth(row)?;
        Some(review_quote(text, context?))
    }
    pub(super) fn can_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if let Some(id) = self.popout.as_ref().map(|o| o.thread)
            && self.waiting_for_attachments(id, cx)
        {
            return false;
        }
        self.prepare_quit(false, window, cx)
    }

    pub(super) fn prepare_quit(
        &mut self,
        restart: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.desktop_ready_to_close(window, cx) || self.workflow_quit(cx) {
            return false;
        }
        if self.closing.is_some() {
            return false;
        }
        if !self.finish_quote(window, cx) || self.pending_queue_edits(window, cx) {
            return false;
        }
        if (self.disconnected
            && (!self.uncertain.is_empty()
                || !self.drafts.is_empty()
                || self.has_unconfirmed_files()))
            || self.docs.values().any(|d| d.dirty(cx) || d.reviewing(cx))
            || self.unfinished_diff(cx)
            || self.has_edited_answers(cx)
            || self.desktop_running_agents(cx)
        {
            self.show_menu(Menu::ConfirmQuit { restart }, window, cx);
            cx.notify();
            return false;
        }
        self.flush_and_close(cx)
    }
    pub(super) fn flush_and_close(&mut self, cx: &mut Context<Self>) -> bool {
        self.remember_panels();
        if self.disconnected {
            if !self.can_operate_threads() && !self.drafts.is_empty() {
                self.save_draft();
                if self.drafts.values().any(|d| d.saving.is_some()) {
                    self.toast = Some("Please wait for the local draft to finish saving.".into());
                    return false;
                }
            }
            // Restored attachment chips are already part of the saved draft.
            // Do not detach or create recovery files for unchanged documents.
            let before = self.recovery.len();
            let affected = self
                .docs
                .iter()
                .filter_map(|(id, d)| (d.dirty(cx) || d.reviewing(cx)).then_some(id))
                .chain(self.drafts.keys())
                .chain(self.uncertain.keys())
                .chain(
                    self.attachments
                        .iter()
                        .filter_map(|(id, files)| self.unconfirmed_files(*id, files).then_some(id)),
                )
                .copied()
                .chain(self.reviewed_threads(cx))
                .collect::<HashSet<_>>();
            for id in affected {
                self.detach_workspace(id, true, cx);
            }
            cx.notify();
            return self.recovery.len() == before;
        }
        if !self.rewinding.is_empty()
            || self.unsaved_queue(cx).is_some()
            || !self.submissions.is_empty()
            || self.docs.values().any(|d| d.saving.is_some())
        {
            self.toast = Some("Please wait for the current save or send to finish.".into());
            cx.notify();
            return false;
        }
        self.save_draft();
        if !self.drafts.is_empty() {
            if self.drafts.values().any(|d| d.saving.is_none()) {
                self.toast = Some("A draft was not saved. Reopen its thread to retry.".into());
            } else {
                // A snapshot is an ordered barrier after every pending draft write.
                match self.client.send(Request::Snapshot) {
                    Ok(key) => {
                        self.closing = Some(PendingClose {
                            restart: false,
                            serial: key,
                            confirmed_running: self.desktop_running_agents(cx),
                            generation: self.draft_generation,
                            documents: self
                                .docs
                                .iter()
                                .map(|(id, doc)| (*id, doc.editor.read(cx).value()))
                                .collect(),
                        })
                    }
                    Err(e) => self.toast = Some(e.to_string()),
                }
            }
            cx.notify();
            return false;
        }
        true
    }
    fn unconfirmed_files(&self, id: Id, files: &[PathBuf]) -> bool {
        !files.is_empty()
            && !self
                .state
                .threads
                .iter()
                .any(|t| t.id == id && t.draft_files == files)
    }
    pub(super) fn has_unconfirmed_files(&self) -> bool {
        self.attachments
            .iter()
            .any(|(id, files)| self.unconfirmed_files(*id, files))
    }
    pub(super) fn guard_document(
        &mut self,
        id: Id,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self
            .docs
            .get(&id)
            .is_some_and(|d| d.dirty(cx) || d.reviewing(cx))
        {
            self.select(id, true, window, cx);
            self.settings = None;
            self.panel = Some(Panel::Document);
            self.toast = Some("Save or discard the open file first.".into());
            return false;
        }
        true
    }
    pub(super) fn hide_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.remember_panel_focus(window, cx);
        let returning = self.panel_state.return_focus.take();
        self.cancel_file_open();
        self.panel_state.tab_selection = None;
        let panel_focused = self.area_focus.panel.contains_focused(window, cx)
            || self.panel_state.sheet_open
            || self.side_input_focused(window, cx)
            || self.terminal_in_panel();
        if self.terminal_in_panel() {
            self.leave_side_terminal();
        }
        self.panel = None;
        self.panel_state.sheet_open = false;
        self.panel_state.maximized = false;
        self.panel_state.request_focus = false;
        self.panel_state.restore_surface_focus = false;
        self.panel_state.popup = None;
        if panel_focused {
            if let Some(focus) = returning.filter(|f| f.is_rendered(window)) {
                focus.focus(window, cx);
            } else if self.current().is_some() {
                // The originating control can disappear while switching
                // conversations. The panel toggle moves back to the header.
                self.area_focus.navigation["panel-right"].focus(window, cx);
            } else {
                self.focus_composer(window, cx);
            }
        }
        self.remember_panels();
        cx.notify();
    }

    pub(super) fn cancel_restored_diff(&mut self) {
        self.panel_state.navigation.loaded(Panel::Diff);
    }

    pub(super) fn has_git_checkout(&self) -> bool {
        if self.status_loaded {
            !self.status.branch.is_empty()
        } else {
            self.current()
                .is_some_and(|t| t.project.is_some() || t.has_checkout_selection())
        }
    }

    fn default_diff_action(&self) -> WorkspaceAction {
        self.panel_state
            .diff
            .remembered_base
            .clone()
            .map_or(WorkspaceAction::Diff(None), |branch| {
                WorkspaceAction::Compare(branch, false)
            })
    }

    pub(in crate::ui) fn open_changes_diff(&mut self) {
        self.panel_state.popup = None;
        self.cancel_file_open();
        if self.terminal_in_panel() {
            self.leave_side_terminal();
        }
        if let Some(thread) = self.current() {
            self.panel_state.set_owner((thread.id, thread.cwd.clone()));
        }
        self.panel_state.restore_surface_focus = false;
        self.panel_state.request_focus = true;
        self.panel_state.surface_cursor = None;
        self.panel = Some(Panel::Diff);
        self.cancel_restored_diff();
        self.review_repository = None;
        self.follow_turn = false;
        self.shown_turn = None;
        if self.has_git_checkout() {
            let action = self.default_diff_action();
            self.workspace(action);
        } else {
            self.open_turn_review();
        }
        self.remember_panels();
    }

    pub(super) fn open_panel(&mut self, panel: Panel) {
        self.panel_state.popup = None;
        if panel == Panel::Details {
            self.toggle_details();
            return;
        }
        self.cancel_file_open();
        if self.terminal_in_panel() {
            self.leave_side_terminal();
        }
        if let Some(thread) = self.current() {
            self.panel_state.set_owner((thread.id, thread.cwd.clone()));
        }
        if self.panel == Some(panel) || panel == Panel::Launcher && self.panel.is_some() {
            self.panel = None;
            self.panel_state.maximized = false;
            self.panel_state.sheet_open = false;
            self.panel_state.tab_selection = None;
            self.remember_panels();
            return;
        }
        let reopening = self.panel.is_none() && panel == Panel::Launcher;
        let panel = if panel == Panel::Launcher
            && self.current().is_some_and(|thread| {
                self.panel_state
                    .owner
                    .as_ref()
                    .is_some_and(|(id, cwd)| *id == thread.id && *cwd == thread.cwd)
            }) {
            self.panel_state.last.unwrap_or(panel)
        } else {
            panel
        };
        self.panel_state.restore_surface_focus = reopening;
        self.panel_state.request_focus =
            reopening || matches!(panel, Panel::Launcher | Panel::Linked | Panel::Agents);
        self.panel_state.surface_cursor = None;
        self.panel = Some(panel);
        if panel == Panel::Terminal {
            self.show_side_terminal();
            if let Some(group) = self.panel_state.terminal_group
                && let Some(member) = self.terminal_tab_member(group)
            {
                self.console = Some(member);
            }
        }
        if panel == Panel::Diff {
            if self.panel_state.navigation.restoring_diff() {
                self.remember_panels();
                return;
            }
            if self.panel_state.tabs.contains(&Panel::Diff)
                && let Some(source) = self.diff_source.clone()
            {
                if matches!(source, WorkspaceAction::TurnDiff(..))
                    && self.follow_turn
                    && self.has_git_checkout()
                    && self
                        .current()
                        .is_none_or(|t| t.checkpoints.is_empty() && !t.has_live_provider())
                {
                    self.cancel_restored_diff();
                    self.review_repository = None;
                    self.follow_turn = false;
                    self.shown_turn = None;
                    let action = self.default_diff_action();
                    self.workspace(action);
                } else if !matches!(source, WorkspaceAction::TurnDiff(..)) {
                    self.workspace(source);
                } else {
                    self.shown_turn = None;
                }
                self.remember_panels();
                return;
            }
            if self.has_git_checkout() {
                self.cancel_restored_diff();
                self.review_repository = None;
                self.follow_turn = false;
                self.shown_turn = None;
                let action = self.default_diff_action();
                self.workspace(action);
            } else {
                self.open_turn_review();
            }
            self.remember_panels();
            return;
        }
        match panel {
            Panel::Files => self.workspace(WorkspaceAction::Files(String::new())),
            Panel::Changes => self.workspace(WorkspaceAction::Status),
            _ => {}
        }
        self.remember_panels();
    }
    pub(super) fn save_file(&mut self, cx: &App) {
        if let Some(id) = self.selected {
            self.write_document(id, false, cx);
        }
    }
    pub(super) fn result(
        &mut self,
        id: Id,
        result: WorkspaceResult,
        file_mode: FileOpenMode,
        restoring: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use WorkspaceResult as R;
        match result {
            R::Contents(_)
            | R::Linked(_)
            | R::BranchSummary(_)
            | R::BranchPull(_)
            | R::PullChanged(_) => {}
            R::CommitList(entries) => self.panel_state.diff.commits = Some(entries),
            R::ComparisonRefs {
                head,
                local,
                remote,
            } => self.panel_state.diff.comparison.update(head, local, remote),
            R::Matches(results) => {
                self.matches = results;
                self.panel = Some(Panel::Search);
            }
            R::Status(status) => {
                let changed = self.status != status;
                self.status = status;
                self.status_loaded = true;
                if self.status.missing && self.completing(id) {
                    self.completion = None;
                }
                self.discover_branch_pull();
                if self.details_open() {
                    self.update_git_preview(true);
                }
                if changed && !self.status.missing && self.selected == Some(id) {
                    self.refresh_clean_document(id, cx);
                }
            }
            R::Paths { files, directories } => {
                self.files = files;
                if let Some(thread) = self.current() {
                    self.panel_state.set_owner((id, thread.cwd.clone()));
                }
                self.panel_state.files.directories = directories;
                self.panel_state.files.ignored.clear();
                self.panel_state.files.refresh();
            }
            R::ExplorerPaths {
                files,
                directories,
                ignored,
            } => {
                if let Some(thread) = self.current() {
                    self.panel_state.set_owner((id, thread.cwd.clone()));
                }
                let expected_root = self.panel_state.files.project_root.as_deref();
                let matches_root = files.iter().chain(&directories).all(|path| {
                    expected_root.map_or_else(|| !path.is_absolute(), |root| path.starts_with(root))
                });
                if !matches_root {
                    return;
                }
                self.files = files;
                self.panel_state.files.directories = directories;
                self.panel_state.files.ignored = ignored.into_iter().collect();
                self.panel_state.files.refresh();
            }
            // The composer consumes matching lookups by serial. A late
            // response after a checkout change must not replace its catalog.
            R::RecentFiles(_) | R::MentionPaths(_) | R::Skills(_) | R::SkillCatalog(_) => {}
            R::Branches(mut branches) => {
                // The two pickers and the initial keyboard cursor must all use
                // the same order. Keep Git's order inside each group.
                branches.sort_by_key(|b| (b.name != self.status.branch, !b.is_default));
                for branch in &branches {
                    if let Some(dir) = branch.checkout.as_ref() {
                        self.checkout_branches
                            .insert(dir.clone(), branch.name.clone());
                    }
                }
                if self.menu == Some(Menu::Branches)
                    && !self.menu_navigated
                    && self.query.read(cx).value().is_empty()
                    && let Some(plan) = self.current().and_then(|t| self.draft_worktree_plan(t))
                    && let Some(base) = plan.start_ref.as_deref()
                {
                    self.cursor = branches
                        .iter()
                        .position(|b| b.name == base)
                        .unwrap_or_default();
                }
                self.branches = branches;
            }
            R::File(path, text, hash) => {
                self.panel_state.navigation.loaded(Panel::Document);
                let silent = matches!(file_mode, FileOpenMode::SilentRefresh);
                let reload = matches!(file_mode, FileOpenMode::Reload { .. });
                let file_preview = match file_mode {
                    FileOpenMode::Open { temporary } | FileOpenMode::Reload { temporary, .. } => {
                        temporary
                    }
                    FileOpenMode::SilentRefresh => {
                        self.panel_state.files.preview_tab.as_ref() == Some(&path)
                    }
                };
                let silent_panel = self.panel;
                let silent_preview = self.panel_state.files.preview;
                let silent_editor_focused = self.docs.get(&id).is_some_and(|doc| {
                    doc.path == path && doc.editor.read(cx).focus_handle(cx).is_focused(window)
                });
                if silent {
                    let Some(doc) = self.docs.get(&id) else {
                        return;
                    };
                    if doc.path != path
                        || doc.hash == hash
                        || doc.dirty(cx)
                        || doc.reviewing(cx)
                        || doc.saving.is_some()
                    {
                        return;
                    }
                } else if let FileOpenMode::Reload {
                    editor, revision, ..
                } = file_mode
                {
                    if self.docs.get(&id).is_none_or(|doc| {
                        doc.path != path
                            || doc.saving.is_some()
                            || doc.reviewing(cx)
                            || doc.autosave.overwriting()
                            || doc.editor.entity_id() != editor
                            || doc.autosave.revision() != revision
                    }) {
                        return;
                    }
                } else if let Some(doc) = self.docs.get(&id)
                    && doc.path == path
                    && doc.hash == hash
                    && !doc.dirty(cx)
                    && !doc.reviewing(cx)
                    && self.jump.as_ref() != Some(&path)
                {
                    if !file_preview {
                        self.panel_state.files.keep_tab(&path);
                    }
                    self.panel = Some(Panel::Document);
                    self.remember_panels();
                    return;
                }
                let tab_activation = self.panel_state.files.tabs.contains(&path)
                    && self
                        .panel_state
                        .tab_controls
                        .iter()
                        .any(|h| h.is_focused(window));
                // The file picker can reopen the hidden tab without going
                // through the panel toggle. Keep its last keyboard stop.
                let reopening =
                    self.panel.is_none() && self.docs.get(&id).is_some_and(|doc| doc.path == path);
                let first_file = !self.docs.contains_key(&id);
                // Opening a search result, mention or link can be the first
                // interaction with the files panel in this workspace, or reveal a
                // newly created file not yet present in the cached file tree.
                if self.selected == Some(id)
                    && (self.files.is_empty()
                        || (!path.is_absolute()
                            && self.panel_state.files.project_root.is_none()
                            && !self.files.contains(&path)))
                {
                    self.workspace(WorkspaceAction::Files(String::new()));
                }
                if !reload
                    && let Some(doc) = self.docs.get(&id)
                    && doc.path == path
                    && self.jump.as_ref() == Some(&path)
                    && (doc.dirty(cx) || doc.reviewing(cx) || doc.hash == hash)
                {
                    let line = self.jump_line;
                    self.jump_in_open_document(id, &path, line, window, cx);
                    return;
                }
                if !reload && self.docs.get(&id).is_some_and(|d| d.reviewing(cx)) {
                    self.jump = None;
                    self.toast = Some("Finish your file comment before switching files.".into());
                    self.panel_state.files.preview = false;
                    self.panel = Some(Panel::Document);
                    return;
                }
                if !reload
                    && let Some(doc) = self.docs.get(&id)
                    && doc.dirty(cx)
                {
                    self.jump = None;
                    self.toast = Some("Save the open file before switching files.".into());
                    self.panel = Some(Panel::Document);
                    return;
                }
                let lang = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("text")
                    .to_string();
                let editor = cx.new(|cx| {
                    EditorState::new(window, cx)
                        .language(lang)
                        // The Files surface owns Find and Replace. Disable
                        // the second search bar supplied by the input kit.
                        .searchable(false)
                        .scroll_beyond_last_line(Some(0))
                        .folding(false)
                        .indent_guides(false)
                        .active_line_only_when_focused(true)
                        .wrapping_indent(kit::component::input::WrappingIndent::None)
                        .soft_wrap(self.pref_on("word-wrap", true))
                        .default_value(text.clone())
                });
                if let Some(thread) = self.current() {
                    self.panel_state.set_owner((id, thread.cwd.clone()));
                }
                // A result can open the editor before the panel's first
                // render. Remember where the search dialog returned focus
                // before the editor takes it, even if we resize into a sheet.
                if !restoring
                    && !silent
                    && self.panel.is_none()
                    && self.menu.is_none()
                    && let Some(origin) = window.focused(cx)
                    && origin != self.focus
                    && origin.is_rendered(window)
                {
                    self.panel_state.return_focus = Some(origin);
                }
                self.finish_crumb(&path);
                if !restoring && !silent && !self.panel_state.navigation.from_tab {
                    self.panel_state.remove_root_explorer();
                }
                self.panel_state.reveal_file(
                    &path,
                    self.jump.as_ref() == Some(&path),
                    file_preview
                        || (restoring
                            && self.panel_state.files.preview_tab.as_ref() == Some(&path)),
                );
                if silent {
                    self.panel_state.files.preview = silent_preview;
                }
                // Finishing a lazy read must not scroll the first focused
                // control of a newly opened sheet out of view.
                if !silent && (!restoring || !self.panel_state.sheet_open) {
                    self.panel_state.last = None;
                }
                if silent {
                    if silent_editor_focused && !self.panel_state.files.preview {
                        editor.update(cx, |s, cx| s.focus(window, cx));
                    }
                } else if restoring || self.panel_state.files.return_crumb.is_some() {
                    // The user may already be typing in the composer.
                    // A breadcrumb return restores the path control when it renders.
                } else if self.panel_state.files.follow_link.take().as_ref() == Some(&path) {
                    self.panel_state.files.show_search = false;
                    self.focus.focus(window, cx);
                } else if (tab_activation || reopening)
                    && self
                        .panel_state
                        .focus_memory
                        .contains_key(&(Panel::Document, Some(path.clone())))
                {
                    self.request_panel_focus();
                } else if self.panel.is_none()
                    && self.panel_sheet(window)
                    && !path.is_absolute()
                    && !self.panel_state.files.hidden
                    && !self.panel_state.files.preview
                {
                    // Opening a document directly in a sheet starts in
                    // Search files. Resizing an existing dock has its own
                    // focus path through the tab strip.
                    self.panel_state.files.show_search = true;
                } else if tab_activation
                    && first_file
                    && self.panel_state.files.preview
                    && self.panel_sheet(window)
                    && self.area_focus.navigation["panel-tabs-viewport"].is_rendered(window)
                {
                    // A restored sheet initially has only the tab strip.
                    // Do not transfer its keyboard focus into Search files
                    // when the first Markdown preview finishes loading.
                    self.area_focus.navigation["panel-tabs-viewport"].focus(window, cx);
                } else if !path.is_absolute()
                    && self
                        .panel_state
                        .files
                        .crumb_controls
                        .iter()
                        .skip(1)
                        .step_by(2)
                        .take(path.components().count())
                        .any(|h| h.is_focused(window))
                {
                    // Menu selection returned to a surviving breadcrumb.
                    // Loading the document must not steal its next Tab press.
                    self.panel_state.files.show_search = false;
                } else if self.panel_state.files.preview
                    && self
                        .panel_state
                        .files
                        .tree_focus
                        .as_ref()
                        .is_some_and(|h| h.is_focused(window))
                {
                    self.panel_state.files.show_search = false;
                } else if self.panel_state.files.preview || self.panel == Some(Panel::Diff) {
                    self.panel_state.files.show_search = false;
                    self.focus.focus(window, cx);
                } else {
                    editor.update(cx, |s, cx| s.focus(window, cx));
                }
                let initial_marks = if syntax::needs_async_highlight(&path, &text) {
                    Vec::new()
                } else {
                    syntax::supplement(&path, &text, cx)
                };
                let syntax = editor.update(cx, |state, cx| {
                    state.create_decorations_collection(initial_marks, cx)
                });
                if let Some(old) = self.panel_state.reveal_decorations.remove(&id) {
                    old.dispose(cx);
                }
                if self.jump.take().as_ref() == Some(&path) {
                    let row = self
                        .jump_line
                        .saturating_sub(1)
                        .min(text.matches('\n').count());
                    self.panel_state.files.revealed_row = Some(row);
                    let reveal = editor.update(cx, |s, cx| {
                        let offset = text.split_inclusive('\n').take(row).map(str::len).sum();
                        s.set_selected_range(offset..offset, cx);
                        s.focus(window, cx);
                        s.create_line_decorations_collection(
                            std::rc::Rc::new(files::RevealedLine(row)),
                            cx,
                        )
                    });
                    self.panel_state.reveal_decorations.insert(id, reveal);
                }
                cx.subscribe(&editor, move |this, editor, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change)
                        && let Some(doc) = this.docs.get(&id).filter(|d| d.editor == editor)
                    {
                        if let Some(reveal) = this.panel_state.reveal_decorations.remove(&id) {
                            reveal.dispose(cx);
                        }
                        doc.refresh_syntax(cx);
                        this.file_edited(id, cx);
                        if this.selected == Some(id) {
                            this.panel_state.files.revealed_row = None;
                            this.refresh_file_find(cx);
                        }
                    }
                    cx.notify();
                })
                .detach();
                let needs_async = syntax::needs_async_highlight(&path, &text);
                let doc = Document {
                    path,
                    editor,
                    syntax,
                    syntax_task: std::cell::RefCell::new(None),
                    syntax_rev: std::cell::Cell::new(0),
                    hash,
                    saved: text,
                    saving: None,
                    autosave: Autosave::default(),
                    review: None,
                };
                if needs_async {
                    doc.refresh_syntax(cx);
                }
                let previous = self.docs.insert(id, doc);
                let files = &mut self.panel_state.files;
                if !self.client.remote
                    && let Some(doc) = previous
                    && files.folders.values().any(|p| p == &doc.path)
                {
                    files.previous = Some((doc.path, doc.saved, doc.hash));
                } else if files
                    .previous
                    .as_ref()
                    .is_some_and(|(p, ..)| !files.folders.values().any(|trail| p == trail))
                {
                    files.previous = None;
                }
                if !silent {
                    self.panel = Some(Panel::Document);
                    if self.selected == Some(id) {
                        self.remember_panels();
                    }
                } else {
                    self.panel = silent_panel;
                }
            }
            R::Saved(..) => {}
            R::BranchDiff { head, base, text } => {
                self.panel_state.diff.comparison.head = head;
                self.display_patch(text, base, cx);
            }
            R::CommitDiff {
                hash,
                subject,
                text,
            } => {
                if matches!(&self.diff_source, Some(WorkspaceAction::ShowCommit(sha)) if hash.starts_with(sha))
                {
                    self.panel_state.diff.commit_subject = Some((hash, subject));
                    self.display_patch(text, None, cx);
                }
            }
            R::Diff(diff) => {
                if !self.follow_turn || self.diff != diff {
                    self.display_patch(diff, None, cx);
                }
            }
            R::Output(title, text) => {
                self.output = (title, text);
                self.panel = Some(Panel::Output);
                self.workspace(WorkspaceAction::Status);
            }
            R::SelectedCheckout(_) | R::Worktree(_) => self.workspace(WorkspaceAction::Status),
            R::WorktreeWarning(path, err) => {
                self.output = (
                    "Worktree created".into(),
                    format!(
                        "Working in {}. Submodule setup failed.\n{err}",
                        path.display()
                    ),
                );
                self.panel = Some(Panel::Output);
                self.workspace(WorkspaceAction::Status);
            }
            R::Scripts(scripts) => self.load_project_actions(scripts),
        }
    }
    pub(super) fn jump_in_open_document(
        &mut self,
        id: Id,
        path: &std::path::Path,
        line: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(editor) = self
            .docs
            .get(&id)
            .filter(|doc| doc.path == path)
            .map(|doc| doc.editor.clone())
        else {
            return false;
        };
        self.jump = None;
        if let Some(old) = self.panel_state.reveal_decorations.remove(&id) {
            old.dispose(cx);
        }
        self.finish_crumb(path);
        self.panel_state.remove_root_explorer();
        self.panel_state.reveal_file(path, true, false);
        self.panel_state.files.show_search = false;
        self.panel = Some(Panel::Document);
        let current_text = editor.read(cx).value();
        let row = line
            .saturating_sub(1)
            .min(current_text.matches('\n').count());
        self.panel_state.files.revealed_row = Some(row);
        let offset: usize = current_text
            .split_inclusive('\n')
            .take(row)
            .map(str::len)
            .sum();
        let reveal = editor.update(cx, |s, cx| {
            s.set_selected_range(offset..offset, cx);
            s.focus(window, cx);
            s.create_line_decorations_collection(std::rc::Rc::new(files::RevealedLine(row)), cx)
        });
        self.panel_state.reveal_decorations.insert(id, reveal);
        if self.selected == Some(id) {
            self.remember_panels();
        }
        true
    }

    fn display_patch(&mut self, diff: String, base: Option<String>, cx: &mut Context<Self>) {
        self.panel_state.navigation.loaded(Panel::Diff);
        self.panel_state.diff.resolved_base = base;
        self.highlight_line = None;
        self.diff_page = 0;
        self.diff_scroll.scroll_to_top_of_item(0);
        self.prepare_diff(&diff, cx);
        self.diff = diff;
        self.panel = Some(Panel::Diff);
        self.remember_panels();
    }

    fn legacy_panel(&self, panel: Panel, cx: &Context<Self>) -> Div {
        let mut body = col()
            .id("panel-body")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px(px(12.))
            .gap(px(5.));
        match panel {
            Panel::Launcher
            | Panel::Terminal
            | Panel::Browser
            | Panel::BrowserTab(_)
            | Panel::TerminalTab(_)
            | Panel::Device
            | Panel::PullRequest
            | Panel::Linked
            | Panel::Agents
            | Panel::LinkedThread(..)
            | Panel::Side(_) => {}
            Panel::Search => {
                body = body.child(
                    row()
                        .child(title(if self.matches.len() == 1 {
                            "1 match".into()
                        } else {
                            format!("{} matches", self.matches.len())
                        }))
                        .child(spacer())
                        .child(self.tool("search", Act::Menu(Menu::Contents), cx)),
                );
                if self.matches.len() == 500 {
                    body = body.child(muted_label("Showing first 500 results"));
                }
                for (i, (path, line, preview)) in self.matches.iter().enumerate() {
                    body = body.child(
                        self.button(format!("match-{i}"), Act::Jump(path.clone(), *line), cx)
                            .h(px(48.))
                            .justify_start()
                            .child(
                                col()
                                    .min_w_0()
                                    .child(
                                        muted_label(format!("{}:{line}", path.display()))
                                            .truncate(),
                                    )
                                    .child(div().truncate().child(preview.clone())),
                            ),
                    );
                }
            }
            Panel::Files | Panel::Document | Panel::Details => {}
            Panel::Changes => {
                body = body.child(
                    row()
                        .child(title("Changes"))
                        .child(spacer())
                        .child(self.tool("refresh-cw", Act::Work(WorkspaceAction::Status), cx))
                        .child(self.tool("ellipsis", Act::Menu(Menu::Git), cx)),
                );
                if self.status.changes.is_empty() {
                    body = body.child(muted_label("No changes"));
                }
                for staged in [true, false] {
                    let mut header = false;
                    for (i, change) in self.status.changes.iter().enumerate() {
                        let status = if staged {
                            change.status.chars().next()
                        } else {
                            change.status.chars().nth(1)
                        }
                        .unwrap_or(' ');
                        if status == ' ' || (staged && status == '?') {
                            continue;
                        }
                        if !header {
                            body = body.child(muted_label(if staged {
                                "Staged for commit"
                            } else {
                                "Unstaged changes"
                            }));
                            header = true;
                        }
                        let path = change.path.clone();
                        let job = if staged {
                            WorkspaceAction::Unstage(path.clone())
                        } else {
                            WorkspaceAction::Stage(path.clone())
                        };
                        let review = WorkspaceAction::Review {
                            path,
                            staged,
                            ignore_space: self.state.options.ignore_whitespace,
                        };
                        body = body.child(
                            row()
                                .flex_none()
                                .child(
                                    self.button(
                                        format!("change-{staged}-{i}"),
                                        Act::Work(review),
                                        cx,
                                    )
                                    .justify_start()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(12.))
                                    .child(muted_label(status.to_string()))
                                    .child(
                                        div().truncate().child(change.path.display().to_string()),
                                    ),
                                )
                                .child(
                                    self.button(format!("stage-{staged}-{i}"), Act::Work(job), cx)
                                        .child(if staged { "Unstage" } else { "Stage" }),
                                ),
                        );
                    }
                }
                body = body.child(
                    self.border_button("commit", Act::Menu(Menu::Field(Field::Commit)), cx)
                        .mt(px(8.))
                        .child("Commit staged changes…"),
                );
            }
            Panel::Diff => {
                let pages = self.diff.lines().count().div_ceil(PAGE_LINES).max(1);
                let page = self.diff_page.min(pages - 1);
                let mut heading = row().flex_none().child(title("Diff")).child(spacer());
                if pages > 1 {
                    if page > 0 {
                        heading =
                            heading.child(self.tool("chevron-left", Act::DiffPage(page - 1), cx));
                    }
                    heading = heading.child(muted_label(format!("{} / {pages}", page + 1)));
                    if page + 1 < pages {
                        heading =
                            heading.child(self.tool("chevron-right", Act::DiffPage(page + 1), cx));
                    }
                } else {
                    heading = heading.child(muted_label("Click a line to comment"));
                }
                let source = self
                    .diff_source
                    .clone()
                    .unwrap_or(WorkspaceAction::Diff(None));
                body = body
                    .track_scroll(&self.diff_scroll)
                    .child(heading.child(self.tool("refresh-cw", Act::Work(source), cx)));
                for (index, (line, context)) in review_lines(&self.diff)
                    .enumerate()
                    .skip(page * PAGE_LINES)
                    .take(PAGE_LINES)
                {
                    let mut line_view = div().flex_none().min_h(px(18.)).child(line.to_owned());
                    if line.starts_with('+') {
                        line_view = line_view.bg(rgba(0x22b86222)).text_color(rgb(
                            if self.state.options.accessible_diff {
                                0x458eff
                            } else {
                                0x42bc78
                            },
                        ));
                    } else if line.starts_with('-') {
                        line_view = line_view.bg(rgba(0xfe424222)).text_color(rgb(
                            if self.state.options.accessible_diff {
                                0xfd9e28
                            } else {
                                0xe36161
                            },
                        ));
                    }
                    if self.highlight_line == Some(index) {
                        line_view = line_view.bg(rgba(0xe4b33055));
                    }
                    let line_view = line_view
                        .font_family(self.code_font().to_owned())
                        .text_size(px(self.code_size()))
                        .line_height(px(self.code_line_height()));
                    if context.is_some() {
                        body = body.child(
                            line_view
                                .id(("diff-line", index))
                                .cursor_pointer()
                                .hover(|s| s.bg(rgba(0x387fff44)))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.act(Act::Comment(Some(index)), window, cx)
                                })),
                        );
                    } else {
                        body = body.child(line_view);
                    }
                }
                if page + 1 < pages {
                    body = body.child(
                        self.border_button("next-page", Act::DiffPage(page + 1), cx)
                            .child("Next page"),
                    );
                }
            }
            Panel::Output => {
                body = body.child(title(self.output.0.clone())).child(
                    div()
                        .font_family(self.code_font().to_owned())
                        .text_size(px(self.code_size()))
                        .line_height(px(self.code_line_height()))
                        .child(self.output.1.clone()),
                );
            }
        }
        col().flex_1().min_w_0().min_h_0().child(body)
    }
}
