use super::*;
use kit::component::tooltip::Tooltip;

use restore::ClosedTab;
mod drag;
pub(super) use drag::TabDrag;

// Keep identities instead of offsets. Replacing a preview tab must never
// silently select the new document for a subsequent group close.
pub(super) type TabKey = (Panel, Option<PathBuf>);

// A confirmation snapshots the exact shells and tabs the user saw.
// Tabs can be reordered and shells can exit while the prompt is open.
pub(in crate::ui) struct TerminalClose {
    pub(in crate::ui) token: Id,
    thread: Id,
    shells: Vec<Id>,
    tabs: Vec<TabKey>,
    focus: Option<FocusHandle>,
}

pub(super) struct TabFocus {
    pub(super) handle: FocusHandle,
    // The explorer rows share one GPUI handle. Remember the path so the
    // keyboard cursor survives insertions and folder expansion in other tabs.
    pub(super) tree_path: Option<PathBuf>,
}

pub(super) struct TabSelection {
    anchor: TabKey,
    end: TabKey,
}

pub(super) fn draw_scroll_edges(scroll: &ScrollHandle, fade: Rgba, window: &mut Window) {
    let max = scroll.max_offset().x;
    let bounds = scroll.bounds();
    let offset = scroll.offset().x;
    for (left, hidden) in [(true, -offset), (false, max + offset)] {
        let width = hidden.min(px(24.)).min(bounds.size.width / 2.);
        if width <= px(0.) {
            continue;
        }
        let x = if left {
            bounds.left()
        } else {
            bounds.right() - width
        };
        window.paint_quad(fill(
            Bounds::new(point(x, bounds.top()), size(width, bounds.size.height)),
            linear_gradient(
                if left { 90. } else { 270. },
                linear_color_stop(fade, 0.),
                linear_color_stop(fade.opacity(0.), 1.),
            ),
        ));
    }
}

impl Workspace {
    pub(super) fn terminal_tab_member(&self, group: Id) -> Option<Id> {
        let last = self.panel_state.terminal_members.get(&group);
        self.consoles
            .iter()
            .filter(|t| t.in_panel && Some(t.thread) == self.selected && t.group == group)
            .max_by_key(|t| Some(&t.id) == last)
            .map(|t| t.id)
    }

    pub(super) fn reconcile_restored_terminals(&mut self, thread: Id) {
        if self.panel_state.restored_terminals.is_empty() {
            return;
        }
        let mut matched_groups = Vec::new();
        for (&group, shells) in &self.panel_state.restored_terminals {
            let mut found = false;
            for console in self.consoles.iter_mut() {
                if console.thread == thread && shells.contains(&console.id) {
                    console.in_panel = true;
                    console.group = group;
                    found = true;
                }
            }
            if found {
                matched_groups.push(group);
            }
        }
        for group in matched_groups {
            self.panel_state.restored_terminals.remove(&group);
            self.panel_state.spawning_terminals.remove(&group);
        }
        if self.panel == Some(Panel::Terminal)
            && self.console.is_none()
            && let Some(group) = self.panel_state.terminal_group
            && let Some(member) = self.terminal_tab_member(group)
        {
            self.console = Some(member);
        }
    }

    fn open_terminal_in_group(&mut self, group: Id, window: &mut Window, cx: &mut Context<Self>) {
        if !self.terminal_in_panel() {
            self.show_side_terminal();
        }
        self.panel = Some(Panel::Terminal);
        self.panel_state.terminal_group = Some(group);
        self.panel_state.restored_terminals.remove(&group);
        self.panel_state.spawning_terminals.remove(&group);
        self.toggle_terminal(true, window, cx);
        if let Some(id) = self.console {
            if let Some(term) = self.consoles.iter_mut().find(|t| t.id == id) {
                term.group = group;
                term.in_panel = true;
            }
            self.panel_state.terminal_members.insert(group, id);
        }
    }

    pub(super) fn close_terminal_tabs(
        &mut self,
        targets: &[TabKey],
        active_pane_first: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.can_use_terminal() {
            return false;
        }
        let Some(thread) = self.selected else {
            return false;
        };
        let mut shells = Vec::new();
        for (tab, _) in targets {
            if let Panel::TerminalTab(group) = *tab
                && let Some(first) = self.terminal_tab_member(group)
            {
                // A single-tab prompt starts with its active pane. Bulk
                // operations enumerate the panes in each tab's visual order.
                if active_pane_first {
                    shells.push(first);
                }
                shells.extend(
                    self.consoles
                        .iter()
                        .filter(|c| {
                            c.thread == thread
                                && c.in_panel
                                && c.group == group
                                && (!active_pane_first || c.id != first)
                        })
                        .map(|c| c.id),
                );
            }
        }
        if shells.is_empty() {
            return false;
        }
        let token = Id::new_v4();
        self.panel_state.terminal_close = Some(TerminalClose {
            token,
            thread,
            shells,
            tabs: targets
                .iter()
                .filter(|(p, _)| !matches!(p, Panel::TerminalTab(_)))
                .cloned()
                .collect(),
            focus: window.focused(cx),
        });
        if self.pref_on("confirm-terminal", true) {
            self.show_menu(Menu::ConfirmTerminal(token), window, cx);
        } else {
            self.finish_terminal_tabs(token, true, window, cx);
        }
        true
    }

    pub(in crate::ui) fn terminal_close_text(&self, token: Id) -> Option<(String, String)> {
        let close = self
            .panel_state
            .terminal_close
            .as_ref()
            .filter(|c| c.token == token)?;
        let labels = close
            .shells
            .iter()
            .filter(|id| self.consoles.iter().any(|c| c.id == **id))
            .map(|id| format!("\"{}\"", self.terminal_label(*id, 0)))
            .collect::<Vec<_>>();
        Some(match labels.as_slice() {
            [] => (
                "Terminal closed".into(),
                "No running terminals remain.".into(),
            ),
            [label] => (
                format!("Close terminal {label}?"),
                "This stops the running process and clears its history.".into(),
            ),
            _ => (
                format!("Close {} terminals?", labels.len()),
                format!(
                    "This stops their running processes and clears their histories: {}.",
                    labels.join(", ")
                ),
            ),
        })
    }

    pub(in crate::ui) fn finish_terminal_tabs(
        &mut self,
        token: Id,
        confirm: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(close) = self
            .panel_state
            .terminal_close
            .take_if(|c| c.token == token)
        else {
            return;
        };
        if self.selected != Some(close.thread) {
            return;
        }
        if !confirm {
            if let Some(focus) = close.focus.filter(|f| f.is_rendered(window)) {
                focus.focus(window, cx);
            }
            return;
        }
        for id in close.shells {
            if self
                .consoles
                .iter()
                .any(|c| c.id == id && c.in_panel && c.thread == close.thread)
            {
                self.request(Request::Terminal(close.thread, id, TerminalAction::Close));
            }
        }
        if !close.tabs.is_empty() {
            let order = self.panel_state.tab_keys();
            self.close_tab_range(
                (0..order.len()).filter(|i| close.tabs.contains(&order[*i])),
                window,
                cx,
            );
        }
    }

    pub(super) fn active_tab_key(&self) -> Option<TabKey> {
        let tab = self.panel_state.tab(self.panel?);
        let path = if tab == Panel::Document {
            Some(self.displayed_file_path()?.to_owned())
        } else if tab == Panel::Files {
            self.panel_state.files.folder_key().map(ToOwned::to_owned)
        } else {
            None
        };
        Some((tab, path))
    }

    pub(in crate::ui::panels) fn selected_tabs(&self) -> Option<std::ops::RangeInclusive<usize>> {
        let selection = self.panel_state.tab_selection.as_ref()?;
        if self.active_tab_key()? != selection.anchor {
            return None;
        }
        let tabs = self.panel_state.visible_tabs();
        let index = |key: &TabKey| tabs.iter().position(|t| *t == (key.0, key.1.as_deref()));
        let (a, b) = (index(&selection.anchor)?, index(&selection.end)?);
        Some(a.min(b)..=a.max(b))
    }
}

#[derive(Clone, Copy)]
enum Surface {
    Side,
    Browser,
    Device,
    Terminal,
    Files,
    Diff,
    PullRequests,
    Linked,
    Agents,
}

type SurfaceChoice = (&'static str, &'static str, &'static str, Option<Surface>);
const SURFACES: [SurfaceChoice; 9] = [
    ("earth", "Browser", "B", Some(Surface::Browser)),
    ("square-terminal", "Terminal", "T", Some(Surface::Terminal)),
    ("files", "Files", "F", Some(Surface::Files)),
    ("file-diff", "Diff", "D", Some(Surface::Diff)),
    (
        PULL_REQUEST_ICON,
        "Pull request",
        "P",
        Some(Surface::PullRequests),
    ),
    ("link-2", "Linked items", "L", Some(Surface::Linked)),
    ("smartphone", "Device", "M", Some(Surface::Device)),
    ("bot", "Subagents", "A", Some(Surface::Agents)),
    ("messages-square", "Side chat", "S", Some(Surface::Side)),
];
const DRAFT_SURFACES: [SurfaceChoice; 8] = [
    SURFACES[0],
    SURFACES[1],
    SURFACES[2],
    SURFACES[3],
    SURFACES[4],
    SURFACES[5],
    SURFACES[6],
    SURFACES[8],
];

impl Surface {
    fn disabled_hint(self, workspace: &Workspace) -> Option<(&'static str, &'static str)> {
        match self {
            Self::Diff => Some(("disabled-diff", "Available for Git repositories.")),
            Self::Linked => Some(("disabled-linked", "No linked items available.")),
            Self::Agents => Some(("disabled-agents", "No subagents in this thread yet.")),
            Self::PullRequests => Some(("disabled-pr", "No pull request on this branch yet.")),
            Self::Side => Some(("disabled-side", workspace.side_chat_unavailable()?)),
            _ => None,
        }
    }
}

impl Workspace {
    // A child cannot start another side chat or delegate a nested task.
    fn surface_options(&self) -> &'static [SurfaceChoice] {
        if self.current().is_some_and(|thread| thread.side_chat) {
            &SURFACES[..SURFACES.len() - 2]
        } else if self.current().is_none_or(|thread| thread.unsent) {
            &DRAFT_SURFACES
        } else {
            &SURFACES
        }
    }

    pub(in crate::ui) fn launcher_keyboard_hint(&self, w: &Window) -> Option<&'static str> {
        if self.panel != Some(Panel::Launcher)
            || self.panel_state.popup.is_some()
            || !w.last_input_was_keyboard()
        {
            return None;
        }
        let i = self
            .panel_state
            .launcher_controls
            .iter()
            .position(|h| h.is_focused(w))?;
        let action = self.surface_options().get(i)?.3?;
        action.disabled_hint(self).map(|(id, _)| id)
    }

    // The active file and the other surfaces share a header. Keep focus by
    // surface identity so opening Diff cannot reuse the file explorer stop.
    pub(super) fn remember_panel_focus(&mut self, window: &Window, cx: &App) {
        if self.panel.is_none()
            || self.panel_state.last != self.panel
            || self.panel_state.popup.is_some()
            || !self.area_focus.panel.contains_focused(window, cx)
        {
            return;
        }
        let Some(handle) = window.focused(cx) else {
            return;
        };
        if handle == self.area_focus.panel
            || !self.panel_state.sheet_open
                && [
                    "maximize-panel",
                    "panel-bottom",
                    "panel-right",
                    "square-menu",
                ]
                .iter()
                .any(|key| self.area_focus.navigation[key] == handle)
        {
            return;
        }
        if let Some(key) = self.active_tab_key() {
            let files = &self.panel_state.files;
            let tree_path = (files.tree_focus.as_ref() == Some(&handle))
                .then(|| files.focused_entry())
                .flatten();
            self.panel_state
                .focus_memory
                .insert(key, TabFocus { handle, tree_path });
        }
    }

    pub(in crate::ui) fn request_panel_focus(&mut self) {
        self.panel_state.request_focus = true;
        self.panel_state.restore_surface_focus = true;
    }

    pub(in crate::ui) fn toggle_panel_maximized(&mut self) {
        let maximize = !self.panel_maximized();
        if self.panel.is_none() {
            let Some(t) = self.current() else { return };
            self.panel_state.set_owner((t.id, t.cwd.clone()));
            self.open_panel(Panel::Launcher);
        }
        self.panel_state.maximized = maximize;
        if maximize && !self.terminal_in_panel() {
            self.request_panel_focus();
        }
        self.remember_panels();
    }

    pub(in crate::ui) fn toggle_surface_launcher(&mut self) {
        self.hint = None;
        let closing = matches!(
            self.panel_state.popup,
            Some(Popup::Launcher | Popup::LauncherProfiles)
        );
        self.panel_state.surface_menu_cursor = None;
        self.panel_state
            .surface_menu_scroll
            .set_offset(Point::default());
        self.panel_state.profile_cursor = None;
        self.panel_state.popup = (!closing).then_some(Popup::Launcher);
    }

    pub(in crate::ui) fn surface_menu_open(&self) -> bool {
        self.panel.is_some()
            && matches!(
                self.panel_state.popup,
                Some(Popup::Launcher | Popup::LauncherProfiles | Popup::Profiles)
            )
    }

    pub(super) fn move_launcher_highlight(&mut self, back: bool) {
        let surfaces = self.surface_options();
        let n = surfaces.len();
        let start = self
            .panel_state
            .surface_cursor
            .unwrap_or(if back { 0 } else { n - 1 });
        self.panel_state.surface_cursor = (1..=n)
            .map(|d| (start + if back { n - d } else { d }) % n)
            .find(|&i| surfaces[i].3.is_some_and(|s| self.surface_enabled(s)));
    }

    fn surface_enabled(&self, surface: Surface) -> bool {
        match surface {
            Surface::Side => self.side_chat_unavailable().is_none(),
            Surface::Linked => self.has_links(),
            Surface::Agents => self.has_subagents(),
            Surface::Diff => !self.status.branch.is_empty(),
            Surface::PullRequests => self.current_pull().is_some(),
            Surface::Terminal | Surface::Files | Surface::Browser | Surface::Device => true,
        }
    }
    pub(in crate::ui) fn panel_sheet(&self, window: &Window) -> bool {
        !self.panel_maximized() && unscale_px(window.viewport_size().width) <= 980.
    }
    pub(in crate::ui) fn panel_content_height(&self, window: &Window) -> f32 {
        let sheet_offset = if self.panel_sheet(window) {
            unscale_px(scale::titlebar_height())
        } else {
            0.
        };
        (unscale_px(window.viewport_size().height - app_menu::height()) - sheet_offset - 52.)
            .max(0.)
    }
    pub(in crate::ui) fn panel_maximized(&self) -> bool {
        self.panel_state.maximized && self.panel.is_some()
    }
    fn max_width(&self, window: &Window) -> f32 {
        let viewport = unscale_px(window.viewport_size().width);
        let main = viewport - self.sidebar_space(window);
        (main - 360.).min((viewport * 0.7).floor()).max(360.)
    }
    pub(in crate::ui) fn panel_width(&self, window: &Window) -> f32 {
        let viewport = unscale_px(window.viewport_size().width);
        if self.panel_sheet(window) {
            if viewport <= 760. {
                (viewport * 0.88).min(384.)
            } else {
                (viewport * 0.42).clamp(320., 448.)
            }
        } else if self.panel_maximized() {
            viewport - self.sidebar_space(window)
        } else {
            let saved = if self.pref_on("shared-panel-width", false) {
                self.panel_state.shared_width
            } else {
                self.panel_state.width
            };
            saved.unwrap_or(540.).clamp(360., self.max_width(window))
        }
    }
    pub(in crate::ui) fn save_shared_panel_width(&mut self) {
        let Some(dir) = self.client.recovery_dir.parent() else {
            return;
        };
        let path = dir.join("shared-panel-width");
        if let Some(width) = self.panel_state.shared_width {
            if let Err(error) = std::fs::write(&path, width.to_string()) {
                self.toast = Some(format!("Could not save the panel width. {error}"));
            }
        } else if path.exists() {
            let _ = std::fs::remove_file(&path);
        }
    }
    pub(in crate::ui) fn seed_shared_panel_width(&mut self) {
        if self.panel_state.shared_width.is_none()
            && let Some(width) = self.panel_state.width
        {
            self.panel_state.shared_width = Some(width);
            self.save_shared_panel_width();
        }
    }
    pub(in crate::ui) fn drag_panels(
        &mut self,
        e: &MouseMoveEvent,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if !e.dragging() {
            self.end_panel_drag();
            return;
        }
        if self.move_tab_drag(e.position, cx) {
            return;
        }
        self.drag_preview(e.position, cx);
        if self.panel_state.resizing {
            let resized = unscale_px(window.viewport_size().width - e.position.x)
                .round()
                .clamp(360., self.max_width(window));
            if self.pref_on("shared-panel-width", false) {
                self.panel_state.shared_width = Some(resized);
            }
            self.panel_state.width = Some(resized);
            cx.notify();
        } else if self.panel_state.files.resizing {
            let limit = files::FileState::width_limit(self.panel_width(window));
            self.panel_state.files.tree_width = Some(
                unscale_px(window.viewport_size().width - e.position.x)
                    .round()
                    .clamp(160., limit),
            );
            cx.notify();
        } else if self.terminal_state.scroll_drag.is_some() {
            self.drag_terminal_scroll(e.position.y, cx);
        } else if self.terminal_state.resizing {
            if self.near_bottom() {
                self.timeline.scroll_to_bottom();
            }
            self.terminal_state.height = Some(
                (unscale_px(window.viewport_size().height - e.position.y)
                    + self.terminal_state.drag_offset)
                    .round(),
            );
            self.terminal_state.height = Some(self.terminal_height(window));
            cx.notify();
        }
    }
    pub(in crate::ui) fn end_panel_drag(&mut self) {
        self.panel_state.tab_drag = None;
        self.end_preview_drag();
        let resized_panel = self.panel_state.resizing;
        self.panel_state.resizing = false;
        if resized_panel {
            if self.pref_on("shared-panel-width", false) {
                self.save_shared_panel_width();
            }
            self.remember_panels();
        }
        if self.panel_state.files.resizing {
            self.save_file_tree_width();
        }
        self.panel_state.files.resizing = false;
        let resized_terminal = self.terminal_state.resizing;
        self.terminal_state.resizing = false;
        if resized_terminal {
            self.sync_terminal_layout();
        }
        self.terminal_state.scroll_drag = None;
        self.terminal_state.selecting = false;
    }

    pub(in crate::ui) fn panel_popup_open(&self) -> bool {
        self.panel_state.popup.is_some()
    }
    // Shrinking a docked panel can mount a sheet after a search dialog.
    // Opening the dialog in an existing sheet, or clicking its input,
    // leaves focus in the dialog instead.
    pub(in crate::ui) fn sheet_over_query(&self, window: &Window, cx: &App) -> bool {
        self.panel_state.sheet_open
            && self.menu.is_some()
            && self.settings.is_none()
            && self.area_focus.panel.contains_focused(window, cx)
            && self.query.read(cx).focus_handle(cx).is_rendered(window)
    }

    pub(in crate::ui) fn sheet_dialog_key(
        &mut self,
        k: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.sheet_over_query(window, cx) || self.move_thread.pending.is_some() {
            return false;
        }
        match k.key.as_str() {
            "escape" if matches!(self.menu, Some(Menu::Files | Menu::Contents)) => {
                // Escape goes back a level within the palette first.
                let focus = window.focused(cx);
                self.search_shortcut(k, window, cx);
                if let Some(focus) = focus {
                    focus.focus(window, cx);
                }
            }
            "escape" => {
                self.hide_panel(window, cx);
                self.query.update(cx, |q, cx| q.focus(window, cx));
            }
            "tab" => return self.panel_tab_key(k, window, cx),
            // Navigation in the sheet must not change the destination or
            // submit the dialog that was open before the resize.
            "up" | "down" | "left" | "right" | "enter" | "space" => {}
            _ => return false,
        }
        true
    }

    // Inline layout controls are in the window header. In a sheet they
    // belong to the tab bar, immediately before the surface contents.
    fn panel_tab_key(
        &mut self,
        k: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if k.key != "tab"
            || k.modifiers.control
            || k.modifiers.platform
            || k.modifiers.alt
            || self.panel_state.popup.is_some()
        {
            return false;
        }
        let handles = &self.panel_state.tab_controls;
        let nav = &self.area_focus.navigation;
        let sheet = self.panel_sheet(window);
        let mut path = Vec::with_capacity(handles.len() + 2);
        if !sheet && !self.panel_maximized() && self.current().is_some() {
            let last = if self.area_focus.rest_permission.is_rendered(window) {
                &self.area_focus.rest_permission
            } else {
                &self.area_focus.rest_model
            };
            path.push((None, last));
            if k.modifiers.shift
                && ["panel-left-close", "panel-left"]
                    .iter()
                    .any(|key| nav[*key].is_focused(window))
            {
                if self.panel == Some(Panel::Diff) {
                    return self.panel_state.diff.focus_last(window, cx);
                }
                if matches!(self.panel, Some(Panel::Files | Panel::Document)) {
                    return self.focus_last_tree_control(window, cx);
                }
            }
        }
        path.push((None, &nav["panel-tabs-viewport"]));
        path.extend(
            handles
                .iter()
                .enumerate()
                .map(|(i, handle)| (Some(i), handle)),
        );
        path.extend(
            ["panel-tabs-chevron-left", "panel-tabs-chevron-right"].map(|key| (None, &nav[key])),
        );
        if sheet {
            path.extend(
                [
                    "maximize-panel",
                    "square-menu",
                    "panel-bottom",
                    "panel-right",
                ]
                .map(|key| (None, &nav[key])),
            );
        }
        if self.panel == Some(Panel::Launcher) {
            if let Some(root) = &self.panel_state.focus {
                path.push((None, root));
            }
            for (index, handle) in self.panel_state.launcher_controls.iter().enumerate() {
                path.push((None, handle));
                if index == 0
                    && let Some(trigger) = &self.panel_state.profile_trigger
                {
                    path.push((None, trigger));
                }
            }
        } else if self.panel == Some(Panel::Diff)
            && let Some(scope) = self.panel_state.diff.scope_focus()
        {
            path.push((None, scope));
        } else if matches!(self.panel, Some(Panel::Files | Panel::Document)) {
            // The editor sits between the toolbar and the tree divider.
            // Once inside, Tab and Shift+Tab belong to the editor itself.
            if self.panel == Some(Panel::Document)
                && !self.panel_state.files.preview
                && ((!k.modifiers.shift && nav["file-explorer"].is_focused(window))
                    || (k.modifiers.shift && nav["file-divider"].is_focused(window)))
                && let Some(doc) = self.selected.and_then(|id| self.docs.get(&id))
                && doc.editor.read(cx).focus_handle(cx).is_rendered(window)
            {
                self.hint = None;
                doc.editor.update(cx, |editor, cx| editor.focus(window, cx));
                cx.notify();
                return true;
            }
            path.push((None, &nav["file-crumbs"]));
            path.extend(
                self.panel_state
                    .files
                    .crumb_controls
                    .iter()
                    .map(|h| (None, h)),
            );
            path.extend(
                [
                    "file-open",
                    "file-editor-picker",
                    "file-wrap",
                    "file-markdown",
                    "file-copy",
                    "file-browser",
                    "file-download",
                    "file-explorer",
                    "picture-zoom-out",
                    "picture-zoom-in",
                    "picture-fit",
                    "picture-actual",
                    "file-table",
                ]
                .map(|key| (None, &self.area_focus.navigation[key])),
            );
            let files = &self.panel_state.files;
            if let Some(preview) = files.scrollable_preview(window)
                && !(sheet
                    && files.hidden
                    && k.modifiers.shift
                    && handles.first().is_some_and(|tab| tab.is_focused(window)))
            {
                path.push((None, preview));
            }
            path.push((None, &nav["file-divider"]));
            path.push((None, &nav["refresh-files"]));
        }
        path.retain(|(_, focus)| focus.is_rendered(window));
        // A hidden explorer removes the tree, divider and search field.
        // Rendered Markdown, images and unavailable files have no editor.
        if sheet
            && (self.panel == Some(Panel::Launcher)
                || self.panel == Some(Panel::Document)
                    && self.panel_state.files.hidden
                    && (self.panel_state.files.preview
                        || self.selected.is_none_or(|id| !self.docs.contains_key(&id))))
            && let (Some((_, first)), Some((_, last))) = (path.first(), path.last())
        {
            let (from, to) = if k.modifiers.shift {
                (first, last)
            } else {
                (last, first)
            };
            if from.is_focused(window) {
                to.focus(window, cx);
                return true;
            }
        }
        if sheet && k.modifiers.shift && path.first().is_some_and(|p| p.1.is_focused(window)) {
            if self.panel == Some(Panel::Diff) {
                return self.panel_state.diff.focus_last(window, cx);
            }
            if matches!(self.panel, Some(Panel::Files | Panel::Document)) {
                return self.focus_last_tree_control(window, cx);
            }
        }
        if sheet
            && !k.modifiers.shift
            && matches!(self.panel, Some(Panel::Files | Panel::Document))
            && self
                .last_tree_control(window, cx)
                .is_some_and(|t| t.is_focused(window))
            && let Some((_, first)) = path.first()
        {
            first.focus(window, cx);
            return true;
        }
        if k.modifiers.shift {
            path.reverse();
        }
        let Some(pair) = path.windows(2).find(|pair| pair[0].1.is_focused(window)) else {
            return false;
        };
        let (index, focus) = pair[1];
        if self.panel == Some(Panel::Launcher)
            && let Some(row) = self
                .panel_state
                .launcher_controls
                .iter()
                .position(|h| h == focus)
                .or_else(|| (self.panel_state.profile_trigger.as_ref() == Some(focus)).then_some(0))
        {
            let scroll = &self.panel_state.launcher_scroll;
            if let Some(content) = scroll.bounds_for_item(0) {
                let view = scroll.bounds();
                let center = content.bottom()
                    - px(24. + 16. + (self.surface_options().len() - 1 - row) as f32 * 34.);
                let pos = center + scroll.offset().y;
                if pos + px(16.) <= view.top() || pos - px(16.) >= view.bottom() {
                    let y = (view.center().y - center).clamp(-scroll.max_offset().y, px(0.));
                    scroll.set_offset(point(px(0.), y));
                }
            }
        }
        if let Some(i) = index {
            let scroll = &self.panel_state.tab_scroll;
            // Chromium scrolls a newly focused control into the middle
            // only once that control falls outside the visible strip.
            if let Some(rect) = scroll.bounds_for_item(i / 2) {
                let viewport = scroll.bounds();
                let (left, right) = if i + 1 == handles.len() {
                    (rect.left(), rect.right())
                } else if i % 2 == 0 {
                    (rect.left() + px(6.), rect.left() + px(22.))
                } else {
                    (rect.left() + px(24.), rect.right() - px(8.))
                };
                let offset = scroll.offset().x;
                if left + offset >= viewport.right()
                    || right + offset <= viewport.left()
                    || i == 0 && left + offset < viewport.left()
                {
                    let delta = viewport.center().x - (left + right) / 2.;
                    let x = delta.clamp(-scroll.max_offset().x, px(0.));
                    scroll.set_offset(point(x, px(0.)));
                }
            }
        }
        let files = &self.panel_state.files;
        if let Some(i) = files
            .crumb_controls
            .iter()
            .position(|handle| handle == focus)
            && let Some(item) = files.crumb_scroll.bounds_for_item(i)
        {
            let scroll = &files.crumb_scroll;
            let viewport = scroll.bounds();
            let offset = scroll.offset().x;
            if item.left() + offset >= viewport.right() || item.right() + offset <= viewport.left()
            {
                let x =
                    (viewport.center().x - item.center().x).clamp(-scroll.max_offset().x, px(0.));
                scroll.set_offset(point(x, px(0.)));
            }
        }
        self.hint = None;
        focus.focus(window, cx);
        cx.notify();
        true
    }

    pub(in crate::ui) fn panel_shortcut(
        &mut self,
        k: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.menu.is_some() || self.settings.is_some() || self.welcome {
            return false;
        }
        self.panel_state.escaped_tab = None;
        self.panel_state.initial_sheet_focus = false;
        if k.key == "escape" && (self.cancel_tab_drag(cx) || cx.stop_active_drag(window)) {
            return true;
        }
        let command = self.bound_command(&shortcuts::chord(k), window, cx);
        // Keep the panel and drawer in place while a floating menu is
        // active. The panel sheet itself still accepts these shortcuts.
        if self.panel_state.popup.is_some()
            && matches!(
                command,
                Some(
                    "rightPanel.close"
                        | "rightPanel.toggle"
                        | "rightPanel.toggleMaximized"
                        | "terminal.toggle"
                )
            )
        {
            return true;
        }
        if command == Some("view.reopenClosed") {
            return self.reopen_tab(window, cx);
        }
        if self.details_shortcut(k, window, cx) {
            return true;
        }
        let Some(current) = self.panel else {
            return false;
        };
        if self.panel_state.popup == Some(Popup::Profiles)
            && k.key == "tab"
            && !k.modifiers.control
            && !k.modifiers.alt
            && !k.modifiers.platform
        {
            self.panel_state.popup = None;
            if let Some(trigger) = &self.panel_state.profile_trigger {
                trigger.focus(window, cx);
            }
            if k.modifiers.shift {
                cx.notify();
                return true;
            }
            // Tab enters Terminal from the floating menu, which is gone
            // by the time the panel closes. Fall back to the header toggle.
            // Shift+Tab and Escape return through the original trigger.
            self.panel_state.return_focus = None;
        }
        if self.panel_tab_key(k, window, cx) {
            return true;
        }
        if self.panel_state.popup.is_none()
            && !k.modifiers.modified()
            && matches!(k.key.as_str(), "up" | "down")
            && self
                .panel_state
                .tab_controls
                .last()
                .is_some_and(|add| add.is_focused(window))
        {
            self.toggle_surface_launcher();
            // Opening with an arrow starts on an available action. Once
            // inside the menu all rows, including unavailable ones, are stops.
            let available = |entry: &(_, _, _, Option<Surface>)| {
                entry.3.is_some_and(|s| self.surface_enabled(s))
            };
            self.panel_state.surface_menu_cursor = if k.key == "up" {
                self.surface_options().iter().rposition(available)
            } else {
                self.surface_options().iter().position(available)
            };
            cx.notify();
            return true;
        }
        let add_menu = matches!(
            self.panel_state.popup,
            Some(Popup::Launcher | Popup::LauncherProfiles)
        );
        let file_menu = self.panel_state.popup == Some(Popup::File) && !self.file_context_menu();
        if (add_menu || file_menu)
            && k.key == "tab"
            && !k.modifiers.control
            && !k.modifiers.alt
            && !k.modifiers.platform
        {
            self.panel_state.popup = None;
            if add_menu && let Some(add) = self.panel_state.tab_controls.last() {
                add.focus(window, cx);
            }
            if !k.modifiers.shift && !self.panel_tab_key(k, window, cx) {
                window.focus_next(cx);
            }
            cx.notify();
            return true;
        }
        if command == Some("rightPanel.close") {
            if self.panel_state.popup.is_none() && current != Panel::Launcher {
                if let Some(range) = self.selected_tabs() {
                    self.close_tab_range(range, window, cx);
                } else {
                    self.close_tab(current, window, cx);
                }
            }
            return true;
        }
        if command == Some("rightPanel.new") {
            if matches!(
                self.panel_state.popup,
                Some(Popup::Launcher | Popup::LauncherProfiles)
            ) {
                self.panel_state.popup = None;
                self.panel_state.surface_menu_cursor = None;
                self.panel_state.profile_cursor = None;
                cx.notify();
            } else if self.panel_state.popup.is_none() {
                if self.panel_state.visible_tabs().is_empty() && current == Panel::Launcher {
                    if let Some(focus) = &self.panel_state.focus {
                        focus.focus(window, cx);
                    }
                    self.panel_state.surface_cursor = self
                        .surface_options()
                        .iter()
                        .position(|entry| entry.3.is_some_and(|s| self.surface_enabled(s)))
                        .or(Some(0));
                    cx.notify();
                } else {
                    if let Some(focus) = self.panel_state.tab_controls.last() {
                        focus.focus(window, cx);
                        self.panel_state
                            .tab_scroll
                            .scroll_to_item(self.panel_state.tab_controls.len() / 2);
                    }
                    self.remember_panel_focus(window, cx);
                    self.toggle_surface_launcher();
                    if self.panel_state.popup.is_some() {
                        self.panel_state.surface_menu_cursor = self
                            .surface_options()
                            .iter()
                            .position(|entry| entry.3.is_some_and(|s| self.surface_enabled(s)))
                            .or(Some(0));
                    }
                    cx.notify();
                }
            }
            return true;
        }
        if matches!(
            self.panel_state.popup,
            Some(Popup::Preview | Popup::Appearance)
        ) {
            return self.preview_menu_key(k, window, cx);
        }
        if matches!(
            self.panel_state.popup,
            Some(Popup::LauncherProfiles | Popup::Profiles)
        ) && self.profile_shortcut(k, window, cx)
        {
            return true;
        }
        if current == Panel::Diff && self.diff_menu_key(k, window, cx) {
            return true;
        }
        if k.key == "escape"
            && let Some(popup) = self.panel_state.popup.take()
        {
            if popup == Popup::Compare
                && let Some(button) = &self.panel_state.diff.comparison.button_focus
            {
                button.focus(window, cx);
            }
            cx.notify();
            return true;
        }
        if self.panel_state.popup == Some(Popup::Compare) {
            return self.comparison_key(k, window, cx);
        }
        if self.panel_state.popup == Some(Popup::Repository) {
            return self.repository_key(k, cx);
        }
        if self.panel_state.popup == Some(Popup::File) {
            return self.file_shortcut(k, window, cx);
        }
        let focused = self
            .panel_state
            .focus
            .as_ref()
            .is_some_and(|h| h.is_focused(window));
        let popup = matches!(
            self.panel_state.popup,
            Some(Popup::Launcher | Popup::LauncherProfiles)
        );
        let launcher = current == Panel::Launcher && self.panel_state.popup.is_none();
        let trigger = launcher
            && self
                .panel_state
                .profile_trigger
                .as_ref()
                .is_some_and(|h| h.is_focused(window));
        let row = self
            .panel_state
            .launcher_controls
            .iter()
            .position(|h| h.is_focused(window));
        // A sheet initially focuses its header. Surface letters are available
        // there too, but must never consume text entered in the composer.
        let panel_letter = k.key.len() == 1 && self.area_focus.panel.contains_focused(window, cx);
        if (popup || launcher && (focused || trigger || row.is_some() || panel_letter))
            && !k.modifiers.modified()
        {
            // The menu and the list behind it can both have a highlight.
            // Moving through the menu must not change the list's selection.
            let surfaces = self.surface_options();
            let highlight = if popup {
                &mut self.panel_state.surface_menu_cursor
            } else {
                &mut self.panel_state.surface_cursor
            };
            let cursor = *highlight;
            let n = surfaces.len();
            match k.key.as_str() {
                "space" | "enter" | "up" | "down" if trigger => {
                    self.open_profile_choices(Some(k.key == "up"), window, cx);
                }
                "home" | "end" if popup => {
                    *highlight = Some(if k.key == "home" { 0 } else { n - 1 });
                    cx.notify();
                }
                "left" | "right" if popup => {
                    if k.key == "right" && cursor == Some(0) {
                        self.panel_state
                            .surface_menu_scroll
                            .set_offset(Point::default());
                        self.panel_state.popup = Some(Popup::LauncherProfiles);
                        self.panel_state.profile_cursor = Some(0);
                        self.panel_state.profile_scroll.scroll_to_item(0);
                        cx.notify();
                    }
                }
                "left" | "up" | "down" | "right" => {
                    let back = matches!(k.key.as_str(), "left" | "up");
                    if popup {
                        let start = cursor.unwrap_or(if back { 0 } else { n - 1 });
                        *highlight = Some((start + if back { n - 1 } else { 1 }) % n);
                    } else {
                        self.move_launcher_highlight(back);
                    }
                    cx.notify();
                }
                "space" if !popup && row.is_none() => return false,
                "enter" | "space" => {
                    let active = if popup { cursor } else { row.or(cursor) };
                    if let Some(surface) = active.and_then(|i| surfaces.get(i)?.3) {
                        self.launch_surface(surface, window, cx);
                    }
                }
                key => {
                    if let Some((i, (_, _, _, surface))) = surfaces
                        .iter()
                        .enumerate()
                        .find(|(_, (_, _, shortcut, _))| shortcut.eq_ignore_ascii_case(key))
                    {
                        if let Some(surface) = surface {
                            if self.panel_state.popup == Some(Popup::Launcher)
                                && !self.surface_enabled(*surface)
                            {
                                // Unavailable rows are still keyboard stops in Add.
                                self.panel_state.surface_menu_cursor = Some(i);
                                cx.notify();
                            } else {
                                self.launch_surface(*surface, window, cx);
                            }
                        }
                    } else {
                        return popup;
                    }
                }
            }
            if popup && let Some(index) = self.panel_state.surface_menu_cursor {
                let list = &self.panel_state.surface_menu_scroll;
                if let Some(item) = list.bounds_for_item(index) {
                    let view = list.bounds();
                    let y = list.offset().y;
                    let next = if index == 0 {
                        px(0.)
                    } else if item.bottom() + y > view.bottom() + px(4.) {
                        view.bottom() + px(4.) - item.bottom()
                    } else if item.top() + y < view.top() - px(4.) {
                        view.top() - px(4.) - item.top()
                    } else {
                        y
                    };
                    list.set_offset(point(px(0.), next.clamp(-list.max_offset().y, px(0.))));
                }
            }
            return true;
        }
        if focused
            && self.panel == Some(Panel::Linked)
            && self.panel_state.popup.is_none()
            && !k.modifiers.modified()
            && let Some(thread) = self.current()
        {
            let n = thread.linked_pulls.len();
            let cursor = self.panel_state.link_cursor.min(n.saturating_sub(1));
            match k.key.as_str() {
                "enter" | "space" => {
                    let action = thread.linked_pulls.get(cursor).map_or_else(
                        || Act::Menu(Menu::Field(Field::LinkPull(thread.id))),
                        |p| Act::OpenPull(p.url.clone()),
                    );
                    self.act(action, window, cx);
                }
                key @ ("up" | "down") if n > 0 => {
                    let next = if key == "up" {
                        cursor.saturating_sub(1)
                    } else {
                        (cursor + 1).min(n - 1)
                    };
                    self.panel_state.link_cursor = next;
                    self.panel_state.link_scroll.scroll_to_item(next);
                    cx.notify();
                }
                _ => return false,
            }
            return true;
        }
        if self.panel == Some(Panel::Browser) {
            return self.browser_shortcut(k, window, cx);
        }
        if self.panel == Some(Panel::Diff) {
            return self.diff_shortcut(k, window, cx);
        }
        if matches!(self.panel, Some(Panel::Files | Panel::Document)) {
            return self.file_shortcut(k, window, cx);
        }
        false
    }
    fn launch_surface(&mut self, surface: Surface, window: &mut Window, cx: &mut Context<Self>) {
        if !self.surface_enabled(surface) {
            return;
        }
        let from_menu = matches!(
            self.panel_state.popup,
            Some(Popup::Launcher | Popup::LauncherProfiles)
        );
        self.panel_state.popup = None;
        if matches!(surface, Surface::Device) && self.device_needs_setup() {
            // M opens setup without moving focus or the arrow-key highlight.
            // A pointer click and the add menu each have their own return target.
            let origin = if from_menu {
                self.panel_state.tab_controls.last().cloned()
            } else if window.last_input_was_keyboard()
                && self.area_focus.panel.contains_focused(window, cx)
            {
                window.focused(cx)
            } else {
                self.panel_state.surface_cursor = None;
                self.surface_options()
                    .iter()
                    .position(|s| matches!(s.3, Some(Surface::Device)))
                    .and_then(|index| self.panel_state.launcher_controls.get(index).cloned())
            };
            self.open_device_setup(origin, window, cx);
            return;
        }
        self.panel_state.surface_cursor = None;
        if self.terminal_in_panel() && !matches!(surface, Surface::Terminal) {
            self.leave_side_terminal();
            self.panel = Some(Panel::Launcher);
            self.focus_composer(window, cx);
        }
        match surface {
            Surface::Device => self.panel = Some(Panel::Device),
            Surface::Browser => self.new_browser(Default::default(), window, cx),
            Surface::Side => {
                if let Some(id) = self.selected {
                    self.new_side_chat(id);
                }
            }
            Surface::Terminal => {
                if !self.terminal_in_panel() {
                    self.show_side_terminal();
                }
                self.panel = Some(Panel::Terminal);
                self.toggle_terminal(true, window, cx);
                if let Some(term) = self
                    .consoles
                    .iter()
                    .find(|t| Some(t.id) == self.console && t.in_panel)
                {
                    self.panel_state.terminal_group = Some(term.group);
                    self.panel_state
                        .terminal_members
                        .insert(term.group, term.id);
                }
            }
            Surface::Files => {
                self.panel = Some(Panel::Files);
                self.panel_state
                    .files
                    .show_folder(PathBuf::new(), PathBuf::new());
                self.panel_state.request_focus = false;
                self.panel_state.restore_add_focus = false;
                self.panel_state.files.show_search = true;
                self.workspace(WorkspaceAction::Files(String::new()));
            }
            Surface::Diff => {
                if self.has_git_checkout() {
                    self.open_changes_diff();
                } else {
                    self.open_turn_review();
                }
            }
            Surface::PullRequests => {
                if let Some(pull) = self.current_pull() {
                    self.inspect_pull(pull.url.clone());
                }
            }
            Surface::Linked => self.panel = Some(Panel::Linked),
            Surface::Agents => self.panel = Some(Panel::Agents),
        }
        self.remember_panels();
        cx.notify();
    }
    fn surface_choices(&self, menu: bool, compact: bool, cx: &Context<Self>) -> Div {
        let mut choices = col().w_full();
        if !menu {
            choices = choices.gap(px(2.)).child(
                div()
                    .text_center()
                    .font_weight(weight())
                    .mb(px(10.))
                    .child("Open a surface"),
            );
        }
        // The menu can be open on top of the launcher, so its rows need their own click state.
        let row_id = if menu {
            "surface-menu-option"
        } else {
            "surface-option"
        };
        for (i, &(name, label, key, action)) in self.surface_options().iter().enumerate() {
            let over = if self.state.options.light {
                self.over()
            } else if menu {
                self.scheme_color("over", rgb(0x181818))
            } else {
                self.scheme_color("over", rgb(0x060606))
            };
            let disabled = action.is_some_and(|surface| !self.surface_enabled(surface));
            let option = row()
                .id((row_id, i))
                .when(!menu, |s| {
                    s.track_focus(&self.panel_state.launcher_controls[i])
                        .focus_visible(|s| {
                            let accent = self.settings_accent().opacity(0.5);
                            let edge = self.bg().blend(self.fg().opacity(0.065));
                            s.shadow(
                                [
                                    (3., self.bg().blend(accent)),
                                    (2., edge.blend(accent)),
                                    (1., edge),
                                ]
                                .into_iter()
                                .map(|(width, color)| BoxShadow {
                                    color: color.into(),
                                    spread_radius: px(width),
                                    offset: Point::default(),
                                    blur_radius: px(0.),
                                    inset: true,
                                })
                                .collect(),
                            )
                        })
                })
                .w_full()
                .flex_none()
                .rounded(px(if menu { 4. } else { 8. }))
                .h(px(if menu && !compact { 28. } else { 32. }))
                .when(menu && compact, |s| s.text_size(px(16.)))
                .px(px(if menu { 8. } else { 10. }))
                .gap(px(if menu { 6. } else { 10. }))
                .child(icon(name).size(px(16.)).text_color(if menu {
                    self.dim()
                } else {
                    self.fg()
                }))
                .child(label)
                .child(spacer())
                .when(key == "B" && !menu, |s| {
                    s.child(self.profile_arrow(compact, cx))
                })
                .child(
                    row()
                        .justify_center()
                        .text_size(px(12.))
                        .text_color(self.dim())
                        .when(!menu, |s| {
                            s.size(px(20.))
                                .rounded(px(4.))
                                .bg(if self.state.options.light {
                                    self.over()
                                } else {
                                    self.scheme_color("surface", rgb(0x101010))
                                })
                        })
                        .child(key),
                )
                .when(menu && key == "B", |s| {
                    s.child(icon("chevron-right").size(px(14.)).text_color(self.dim()))
                })
                .when(
                    if menu {
                        self.panel_state.surface_menu_cursor == Some(i)
                    } else {
                        self.panel_state.surface_cursor == Some(i)
                            || i == 0
                                && self.panel_state.popup == Some(Popup::Profiles)
                                && self.panel_state.surface_cursor.is_none()
                    },
                    |s| s.bg(over),
                )
                .when(!menu && !disabled, |s| s.hover(move |s| s.bg(over)))
                .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                    if *hovered && (menu || !disabled) {
                        if menu {
                            this.panel_state.surface_menu_cursor = Some(i);
                            this.panel_state.profile_cursor = None;
                            this.panel_state.popup = Some(if i == 0 {
                                Popup::LauncherProfiles
                            } else {
                                Popup::Launcher
                            });
                        } else {
                            this.panel_state.surface_cursor = Some(i);
                        }
                    } else if !menu && this.panel_state.surface_cursor == Some(i) {
                        this.panel_state.surface_cursor = None;
                    }
                    cx.notify();
                }));
            choices = choices.child(if disabled {
                if !menu
                    && let Some((id, reason)) = action.and_then(|action| action.disabled_hint(self))
                {
                    self.with_hint(
                        div().id(id).w_full().child(option.opacity(0.5)),
                        id,
                        reason.into(),
                        true,
                        cx,
                    )
                } else {
                    option.opacity(if menu { 0.65 } else { 0.5 })
                }
            } else if let Some(surface) = action {
                option.cursor_pointer().on_click(
                    cx.listener(move |this, _, window, cx| {
                        this.launch_surface(surface, window, cx)
                    }),
                )
            } else {
                option.opacity(0.65).tooltip(|window, cx| {
                    Tooltip::new("Unavailable in this build").build(window, cx)
                })
            });
        }
        choices
    }
    fn switch_tab(&mut self, panel: Panel, window: &mut Window, cx: &mut Context<Self>) {
        self.cancel_file_open();
        self.panel_state.popup = None;
        let panel = match panel {
            Panel::BrowserTab(id) => {
                self.panel_state.activate_browser(id);
                Panel::Browser
            }
            Panel::TerminalTab(group) => {
                if let Some(thread) = self.selected {
                    self.reconcile_restored_terminals(thread);
                }
                if let Some(id) = self.terminal_tab_member(group) {
                    if !self.terminal_in_panel() {
                        self.show_side_terminal();
                    }
                    self.console = Some(id);
                    self.panel_state.terminal_group = Some(group);
                    self.panel = Some(Panel::Terminal);
                } else {
                    self.open_terminal_in_group(group, window, cx);
                }
                Panel::Terminal
            }
            other => other,
        };
        if self.terminal_in_panel() && panel != Panel::Terminal {
            self.leave_side_terminal();
            self.focus_composer(window, cx);
        } else if !self.terminal_in_panel() && panel == Panel::Terminal {
            self.show_side_terminal();
        }
        self.panel = Some(panel);
        match panel {
            Panel::Terminal if self.console.is_none() => self.toggle_terminal(false, window, cx),
            Panel::Terminal => self.focus.focus(window, cx),
            Panel::Files => self.focus.focus(window, cx),
            _ => {}
        }
        self.remember_panels();
        cx.notify();
    }

    pub(super) fn close_background_file(&mut self, path: &std::path::Path) {
        self.remember_tab(ClosedTab::File(path.to_owned()));
        self.panel_state.files.close_tab(path);
        self.drop_restored_path(path);
        self.panel_state.request_focus = true;
        self.remember_panels();
    }

    pub(super) fn close_folder_tab(&mut self, path: PathBuf) {
        let files = &mut self.panel_state.files;
        if let Some(trail) = files.folders.remove(&path) {
            if files.location == path {
                files.location = files.folders.keys().next().cloned().unwrap_or_default();
            }
            self.remember_tab(ClosedTab::Folder(path, trail));
        }
        if self.panel_state.files.folders.is_empty() {
            self.panel_state.tabs.retain(|p| *p != Panel::Files);
        }
        self.remember_panels();
    }

    fn reopen_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if let Some(closed) = self.next_closed_tab(window, cx) {
            self.panel_state.popup = None;
            match closed {
                ClosedTab::Browser(bookmark) => self.new_browser(bookmark, window, cx),
                ClosedTab::File(path) => {
                    if self.terminal_in_panel() {
                        self.leave_side_terminal();
                    }
                    self.choose_file(path, false, cx);
                }
                ClosedTab::Folder(path, trail) => {
                    let first = self.panel_state.files.seen_folders.insert(path.clone());
                    self.panel_state.files.show_folder(path, trail);
                    self.switch_tab(Panel::Files, window, cx);
                    self.panel_state.request_focus = first;
                    self.panel_state.restore_surface_focus = true;
                    self.workspace(WorkspaceAction::Files(String::new()));
                }
                ClosedTab::Diff {
                    source,
                    base,
                    repository,
                } => {
                    self.switch_tab(Panel::Diff, window, cx);
                    self.restore_closed_diff(source, base, repository);
                    self.request_panel_focus();
                }
                ClosedTab::Tab(tab) => {
                    let panel = tab.panel();
                    self.switch_tab(panel, window, cx);
                    if panel == Panel::Files {
                        self.panel_state
                            .files
                            .show_folder(PathBuf::new(), PathBuf::new());
                        self.panel_state.request_focus = true;
                        self.workspace(WorkspaceAction::Files(String::new()));
                    }
                }
            }
            self.remember_panels();
            return true;
        }
        false
    }

    pub(in crate::ui) fn close_tab(
        &mut self,
        panel: Panel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let panel = self.panel_state.tab(panel);
        if let Panel::TerminalTab(group) = panel {
            if self.close_terminal_tabs(&[(panel, None)], true, window, cx) {
                return;
            }
            self.panel_state.terminal_members.remove(&group);
            self.panel_state.restored_terminals.remove(&group);
            self.panel_state.spawning_terminals.remove(&group);
        }
        let active = self.panel.is_some_and(|p| self.panel_state.tab(p) == panel);
        if active {
            self.cancel_file_open();
        }
        // One editor backs several tabs. Find the neighbor in the visible
        // strip before removing a file or the editor's index changes.
        let next = self.active_tab_key().filter(|_| active).and_then(|key| {
            let mut tabs = self.panel_state.tab_keys();
            let i = tabs.iter().position(|t| *t == key)?;
            tabs.remove(i);
            tabs.get(i).or_else(|| tabs.last()).cloned()
        });
        if let Panel::BrowserTab(id) = panel {
            self.panel_state.browser_owners.remove(&id);
            self.panel_state.pending_browsers.remove(&id);
            self.panel_state.last_browser_url.remove(&id);
            let browser = if id == self.panel_state.browser_id {
                std::mem::take(&mut self.panel_state.browser)
            } else if let Some(browser) = self.panel_state.background_browsers.remove(&id) {
                browser
            } else {
                return;
            };
            self.remember_tab(ClosedTab::Browser(browser.bookmark()));
        } else if panel == Panel::Files {
            self.close_folder_tab(self.panel_state.files.location.clone());
        } else if !matches!(panel, Panel::Document | Panel::Launcher) {
            self.remember_surface(panel);
        }
        if panel == Panel::Device {
            self.panel_state.devices = Default::default();
        }
        if let Panel::LinkedThread(machine, thread) = panel {
            self.panel_state.readers.close((machine, thread));
        }
        if let Panel::Side(id) = panel {
            self.close_side_chat(id, window, cx);
        }
        if panel == Panel::Document
            && let Some(id) = self.selected
        {
            if self.flush_document(files::AfterSave::Close, cx) {
                return;
            }
            if !self.guard_document(id, window, cx) {
                self.show_menu(Menu::ConfirmReload(id), window, cx);
                return;
            }
            if let Some(path) = self.displayed_file_path().map(ToOwned::to_owned) {
                self.docs.remove(&id);
                self.panel_state.files.close_tab(&path);
                self.remember_tab(ClosedTab::File(path));
            }
        }
        if panel != Panel::Files
            && (panel != Panel::Document || self.panel_state.files.tabs.is_empty())
        {
            self.panel_state.tabs.retain(|tab| *tab != panel);
        }
        if self.panel_state.tabs.is_empty() {
            // Reopening the panel after closing the last tab shows the launcher.
            self.panel_state.last = None;
            self.panel_state.request_focus = false;
            self.hide_panel(window, cx);
            self.focus_composer(window, cx);
        } else if active {
            let (target, path) = next.unwrap_or_else(|| {
                (
                    self.panel_state
                        .tabs
                        .last()
                        .copied()
                        .unwrap_or(Panel::Launcher),
                    None,
                )
            });
            self.switch_tab(target, window, cx);
            if target == Panel::Files {
                self.panel_state
                    .files
                    .show_folder(path.unwrap_or_default(), PathBuf::new());
            } else if let Some(path) = path {
                let temporary = self.panel_state.files.preview_tab.as_ref() == Some(&path);
                self.visit_file(path, temporary, true, cx);
            }
        }
        // Tab controls are indexed by position. After a removal the same
        // handle may point to a different close button. Move focus into
        // the surviving surface before another Space can close it too.
        if self.panel.is_some() {
            self.request_panel_focus();
        }
        self.remember_panels();
        cx.notify();
    }
    fn panel_header(&self, panel: Panel, sheet: bool, window: &Window, cx: &Context<Self>) -> Div {
        let scroll = self.panel_state.tab_scroll.clone();
        let overflow = self.panel_state.tab_overflow.clone();
        let reveal = self.panel_state.reveal_tab.clone();
        let arrows = overflow.get();
        let compact = window.viewport_size().width < px(640.);
        let arrow_size = if compact { 28. } else { 24. };
        let fade = self.bg();
        let show_fade = !window.last_input_was_keyboard()
            || !self.area_focus.navigation["panel-tabs-viewport"].is_focused(window);
        // Count both arrows and the gaps when measuring the strip without them.
        let arrow_width = if arrows { 2. * arrow_size + 6. } else { 0. };
        let edges = canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                let max = scroll.max_offset().x;
                let needed = max > px(arrow_width + 1.);
                if overflow.replace(needed) != needed {
                    window.on_next_frame(|window, _| window.refresh());
                } else if let Some(i) = reveal.take()
                    && needed
                    && let Some(tab) = scroll.bounds_for_item(i)
                {
                    // Measure after the strip has reserved room for its
                    // arrow buttons. A new tab may have caused the overflow.
                    let view = scroll.bounds();
                    let gap = px(24.).min((view.size.width - tab.size.width).max(px(0.)));
                    let offset = scroll.offset().x;
                    let left = view.left() + gap - tab.left();
                    let right = view.right() - gap - tab.right();
                    let x = offset
                        .clamp(left.min(right), left.max(right))
                        .clamp(-max, px(0.));
                    if (x - offset).abs() > px(0.1) {
                        scroll.set_offset(point(x, px(0.)));
                        window.on_next_frame(|window, _| window.refresh());
                    }
                }
                if !show_fade || !needed {
                    return;
                }
                draw_scroll_edges(&scroll, fade, window);
            },
        )
        .absolute()
        .inset_0();
        let mut tabs = row()
            .id("panel-tabs")
            .track_scroll(&self.panel_state.tab_scroll)
            .h(px(48.))
            .when(cfg!(target_os = "linux"), |s| s.line_height(px(40.)))
            .when(arrows, |s| {
                s.track_focus(&self.area_focus.navigation["panel-tabs-viewport"])
                    .tab_index(0)
                    .focus_visible(|s| s.shadow(self.inset_focus_ring(0.)))
            })
            .min_w_0()
            .gap(px(4.))
            .overflow_x_scroll();
        let id = self.selected.unwrap();
        let pressed = if self.state.options.light {
            self.surface()
        } else {
            self.scheme_color("surface", rgb(0x0a0a0a))
        };
        let controls = &self.panel_state.tab_controls;
        let selection = self.selected_tabs();
        let keyboard = window.last_input_was_keyboard() && self.panel_state.popup.is_none();
        let hovered_text = self.fg();
        let outline = self.scheme_color("accent", rgb(0x346bf1)).opacity(0.55);
        for (i, (tab, path)) in self.panel_state.visible_tabs().into_iter().enumerate() {
            let current = if tab == Panel::Files {
                path == self.panel_state.files.folder_key()
            } else {
                path.is_none_or(|path| self.displayed_file_path() == Some(path))
            };
            let (name, title) = match tab {
                Panel::Side(id) => {
                    let delegated = self
                        .state
                        .threads
                        .iter()
                        .any(|t| t.id == id && t.delegation.is_some());
                    (
                        if delegated { "bot" } else { "messages-square" },
                        self.side_title(id),
                    )
                }
                Panel::Launcher => continue,
                Panel::Device => ("smartphone", "Device".into()),
                Panel::Browser => continue,
                Panel::BrowserTab(id) => (
                    "earth",
                    self.panel_state
                        .browser_tab(id)
                        .and_then(|b| {
                            b.file.as_ref().map(|f| f.title.clone()).or_else(|| {
                                url::Url::parse(&b.url).ok()?.host_str().map(str::to_owned)
                            })
                        })
                        .unwrap_or_else(|| "Browser".into()),
                ),
                Panel::PullRequest => (self.pull_indicator().0, self.pull_title()),
                Panel::LinkedThread(machine, thread) => {
                    ("messages-square", self.reader_title((machine, thread), cx))
                }
                Panel::Linked => ("link-2", "Linked items".to_owned()),
                Panel::Agents => ("bot", "Subagents".to_owned()),
                Panel::Files => (
                    "files",
                    path.and_then(|p| p.file_name())
                        .map(|n| path_label(&n.to_string_lossy()))
                        .unwrap_or_else(|| "Files".into()),
                ),
                Panel::TerminalTab(group) => (
                    "square-terminal",
                    self.terminal_tab_member(group)
                        .map(|id| self.terminal_label(id, 0))
                        .unwrap_or_else(|| "Terminal".into()),
                ),
                Panel::Terminal => ("square-terminal", "Terminal".into()),
                Panel::Document => (
                    "file",
                    path.and_then(|p| p.file_name())
                        .map(|name| path_label(&name.to_string_lossy()))
                        .unwrap_or_else(|| "Files".into()),
                ),
                Panel::Diff => ("file-diff", "Diff".into()),
                Panel::Changes => ("git-branch", "Changes".into()),
                Panel::Details => ("info", "Details".into()),
                Panel::Output => ("square-terminal", self.output.0.clone()),
                Panel::Search => ("search", "Search".into()),
            };
            let active = tab == self.panel_state.tab(panel) && current;
            let selected = selection.as_ref().is_some_and(|r| r.contains(&i));
            let color = if active || selected {
                self.fg()
            } else {
                self.dim()
            };
            let over = self.over();
            let closing = path.map(|p| p.to_owned());
            let close =
                move |this: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| {
                    cx.stop_propagation();
                    if tab == Panel::Files && !current {
                        this.close_folder_tab(closing.clone().unwrap_or_default());
                        cx.notify();
                    } else if let Some(path) = &closing
                        && !current
                    {
                        this.close_background_file(path);
                        cx.notify();
                    } else {
                        this.close_tab(tab, window, cx);
                    }
                };
            let close_icon = close.clone();
            let close_focus = &controls[i * 2];
            let title_focus = &controls[i * 2 + 1];
            // Dismissing the context menu leaves keyboard navigation on
            // the exact control that opened it, including background tabs.
            let context_menu = |focus: &FocusHandle| {
                let focus = focus.clone();
                let path = path.map(|p| p.to_owned());
                cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    focus.focus(window, cx);
                    this.show_file_tab_menu(tab, path.clone(), e.position, cx);
                })
            };
            let close_focused =
                keyboard && !self.panel_state.initial_sheet_focus && close_focus.is_focused(window);
            let escaped = self
                .panel_state
                .escaped_tab
                .as_ref()
                .is_some_and(|key| (key.0, key.1.as_deref()) == (tab, path));
            let title_focused = (keyboard || escaped) && title_focus.is_focused(window);
            let mut glyph = row()
                .id(("close-panel-tab", i))
                .aria_label(format!("Close {title}"))
                .track_focus(close_focus)
                .relative()
                .size(px(16.))
                .flex_none()
                .rounded(px(4.))
                .hover(move |s| s.bg(over))
                .justify_center()
                .on_mouse_down(MouseButton::Right, context_menu(close_focus))
                .on_click(cx.listener(move |this, _, window, cx| close_icon(this, window, cx)));
            let icon_view = if let Some(path) = path {
                files::file_icon(path, 12., !self.state.options.light)
            } else {
                row().child(
                    icon(name)
                        .size(px(12.))
                        .text_color(if tab == Panel::PullRequest {
                            self.pull_indicator().1
                        } else {
                            color
                        }),
                )
            };
            glyph = glyph
                .child(
                    icon_view
                        .when(close_focused, |s| s.opacity(0.))
                        .group_hover("surface-tab", |s| s.opacity(0.)),
                )
                .when(
                    tab == Panel::Document
                        && current
                        && !close_focused
                        && self.docs.get(&id).is_some_and(|doc| doc.dirty(cx)),
                    |s| {
                        s.child(
                            div()
                                .absolute()
                                .right_0()
                                .bottom_0()
                                .size(px(6.))
                                .rounded_full()
                                .bg(color)
                                .group_hover("surface-tab", |s| s.opacity(0.)),
                        )
                    },
                )
                .child(
                    icon("x")
                        .size(px(12.))
                        .absolute()
                        .opacity(if close_focused { 1. } else { 0. })
                        .text_color(hovered_text)
                        .group_hover("surface-tab", |s| s.opacity(1.)),
                )
                .when(close_focused, |s| {
                    s.child(
                        div()
                            .absolute()
                            .inset(px(1.))
                            .rounded(px(3.))
                            .border_2()
                            .border_color(outline),
                    )
                });
            let opening = path.map(|p| p.to_owned());
            let preview = path.is_some() && path == self.panel_state.files.preview_tab.as_deref();
            let activate = move |this: &mut Workspace,
                                 event: &ClickEvent,
                                 window: &mut Window,
                                 cx: &mut Context<Workspace>| {
                cx.stop_propagation();

                this.panel_state.tab_selection = None;
                if event.modifiers().shift {
                    let end = (tab, opening.clone());
                    if let Some(anchor) = this.active_tab_key()
                        && anchor != end
                    {
                        this.panel_state.tab_selection = Some(TabSelection { anchor, end });
                    }
                    cx.notify();
                    return;
                }
                if let Some(path) = &opening
                    && event.click_count() >= 2
                {
                    this.panel_state.files.keep_tab(path);
                    this.remember_panels();
                    cx.notify();
                }
                // The click focuses the shared title before activating the
                // destination. Save it under the surface we are leaving.
                if let Some(previous) = this.active_tab_key()
                    && previous != (tab, opening.clone())
                    && let Some(handle) = this.panel_state.tab_controls.get(2 * i + 1)
                {
                    this.panel_state.focus_memory.insert(
                        previous,
                        TabFocus {
                            handle: handle.clone(),
                            tree_path: None,
                        },
                    );
                }
                if tab == Panel::Files {
                    let folder = opening.clone().unwrap_or_default();
                    this.panel_state.files.show_folder(folder, PathBuf::new());
                    this.switch_tab(tab, window, cx);
                    if !active {
                        this.request_panel_focus();
                    }
                } else if let Some(path) = &opening
                    && this.displayed_file_path() != Some(path.as_path())
                {
                    if this.flush_document(files::AfterSave::Open(path.clone(), preview, true), cx)
                    {
                        return;
                    }
                    if this.guard_document(id, window, cx) {
                        this.panel_state.popup = None;
                        if this.terminal_in_panel() {
                            this.leave_side_terminal();
                            this.focus_composer(window, cx);
                        }
                        this.visit_file(path.clone(), preview, true, cx);
                    }
                } else {
                    this.switch_tab(tab, window, cx);
                    if matches!(tab, Panel::Diff | Panel::Document | Panel::Files) && !active {
                        this.request_panel_focus();
                    }
                }
            };
            tabs = tabs.child(
                row()
                    .id(("surface-tab", i))
                    .group("surface-tab")
                    .h(px(24.))
                    .max_w(px(144.))
                    .when_some(self.panel_state.tab_drag.as_ref(), |s, drag| {
                        s.relative().left(drag.displacement(i))
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, e: &MouseDownEvent, _, _| {
                            this.begin_tab_drag(i, e.position);
                        }),
                    )
                    .flex_none()
                    .pl(px(6.))
                    .pr(px(8.))
                    .rounded(px(6.))
                    .gap(px(2.))
                    .cursor_pointer()
                    .text_size(px(12.))
                    .line_height(px(20.))
                    .text_color(color)
                    .when(active, |s| s.bg(pressed))
                    .when(!active && !selected, |s| {
                        s.hover(move |s| s.text_color(hovered_text).bg(pressed))
                    })
                    .when(selected, |s| {
                        let accent = self.scheme_color(
                            "accent",
                            rgb(if self.state.options.light {
                                0x1b4ed8
                            } else {
                                0x346bf1
                            }),
                        );
                        s.bg(accent.opacity(0.15))
                            .shadow(vec![BoxShadow {
                                color: accent.opacity(0.5).into(),
                                spread_radius: px(1.),
                                offset: Point::default(),
                                blur_radius: px(0.),
                                inset: true,
                            }])
                            .hover(move |s| s.bg(accent.opacity(0.2)))
                    })
                    .on_mouse_down(MouseButton::Right, context_menu(title_focus))
                    .on_mouse_up(
                        MouseButton::Middle,
                        cx.listener(move |this, _, window, cx| close(this, window, cx)),
                    )
                    .child(glyph)
                    .child(
                        self.with_hint(
                            row()
                                .id(("panel-tab-title", i))
                                .track_focus(title_focus)
                                .on_click(cx.listener(activate.clone()))
                                .aria_label(title.clone())
                                .min_w_0()
                                .h(px(16.))
                                .child(
                                    div()
                                        .truncate()
                                        .when(preview, |s| s.italic())
                                        .child(title.clone()),
                                )
                                .when(title_focused, |s| {
                                    s.child(
                                        div()
                                            .absolute()
                                            .inset(px(1.))
                                            .rounded(px(3.))
                                            .border_2()
                                            .border_color(outline),
                                    )
                                    .when(!escaped, |s| s.child(diff::control_hint(&title, None)))
                                }),
                            format!("panel-tab-title-{i}"),
                            title,
                            false,
                            cx,
                        ),
                    )
                    .on_click(cx.listener(activate)),
            );
        }
        let over = self.over();
        let maximize = self.panel_maximized();
        let has_tabs = !self.panel_state.visible_tabs().is_empty();
        let tool_size = px(if compact && sheet { 32. } else { 28. });
        let new_surface = row()
            .id("new-surface")
            .relative()
            .child(chat::picker_anchor(
                &self.panel_state.add_surface_bounds,
                matches!(
                    self.panel_state.popup,
                    Some(Popup::Launcher | Popup::LauncherProfiles)
                ),
            ))
            .track_focus(controls.last().unwrap())
            .aria_label("Add panel surface")
            .flex_none()
            .size(px(if compact { 28. } else { 24. }))
            .rounded(px(6.))
            .when(self.panel_state.popup.is_none(), |s| {
                s.focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
            })
            .justify_center()
            .when(
                matches!(
                    self.panel_state.popup,
                    Some(Popup::Launcher | Popup::LauncherProfiles)
                ),
                |s| s.bg(pressed),
            )
            .cursor_pointer()
            .hover(move |s| s.bg(pressed))
            .child(icon("plus").size(px(14.)))
            .on_click(cx.listener(|this, event: &ClickEvent, window, cx| {
                // Capture the trigger before popup focus hides the active tab.
                this.remember_panel_focus(window, cx);
                this.toggle_surface_launcher();
                if matches!(event, ClickEvent::Keyboard(_)) && this.panel_state.popup.is_some() {
                    this.panel_state.surface_menu_cursor = this
                        .surface_options()
                        .iter()
                        .position(|entry| entry.3.is_some_and(|s| this.surface_enabled(s)))
                        .or(Some(0));
                }
                cx.notify();
            }));
        let show_sidebar = maximize && self.sidebar_space(window) == 0.;
        let mut header = row()
            .relative()
            .h(px(52.))
            .flex_none()
            .pl(px(8.))
            .gap(px(4.))
            .when(show_sidebar, |s| {
                s.child(self.tool("panel-left", Act::Sidebar, cx).mr(px(12.)))
            })
            .child(tabs.when(has_tabs, |s| s.child(new_surface)));
        if arrows {
            let mut buttons = row().flex_none().gap(px(2.));
            for (name, direction) in [("chevron-left", 1.), ("chevron-right", -1.)] {
                let handle = &self.panel_state.tab_scroll;
                let enabled = if direction > 0. {
                    handle.offset().x < -px(1.)
                } else {
                    handle.offset().x + handle.max_offset().x > px(1.)
                };
                let label = if direction > 0. {
                    "Scroll tabs left"
                } else {
                    "Scroll tabs right"
                };
                let key = if direction > 0. {
                    "panel-tabs-chevron-left"
                } else {
                    "panel-tabs-chevron-right"
                };
                let button = row()
                    .id(name)
                    .aria_label(label)
                    .flex_none()
                    .justify_center()
                    .rounded(px(6.))
                    .size(px(arrow_size))
                    .child(
                        icon(name)
                            .size(px(if compact { 16. } else { 12. }))
                            .text_color(if enabled {
                                self.dim()
                            } else {
                                self.dim().opacity(0.55)
                            }),
                    )
                    .when(enabled, |s| {
                        s.track_focus(&self.area_focus.navigation[key])
                            .tab_index(0)
                            .focus_visible(|s| s.shadow(self.inset_focus_ring(1.)))
                            .cursor_pointer()
                            .hover(move |s| s.bg(pressed))
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if !enabled {
                            return;
                        }
                        this.hint = None;
                        let handle = &this.panel_state.tab_scroll;
                        let step = (handle.bounds().size.width * 0.75).max(px(120.));
                        let x = (handle.offset().x + step * direction)
                            .clamp(-handle.max_offset().x, px(0.));
                        handle.set_offset(point(x, px(0.)));
                        // At the end of the strip the button loses its tab
                        // stop. Move focus into the active view without
                        // revealing its tab and undoing the scroll.
                        let at_end = if direction > 0. {
                            x >= -px(1.)
                        } else {
                            x + handle.max_offset().x <= px(1.)
                        };
                        if at_end {
                            match this.panel {
                                Some(Panel::Files | Panel::Document)
                                    if !this.panel_state.files.hidden =>
                                {
                                    this.panel_state.files.show_search = true;
                                }
                                Some(Panel::Diff) => this.panel_state.diff.focus_scope(window, cx),
                                Some(Panel::Terminal) => this.focus.focus(window, cx),
                                _ => this.area_focus.panel.focus(window, cx),
                            }
                        }
                        cx.notify();
                    }));
                buttons = buttons.child(self.with_hint(button, key, label.into(), false, cx));
            }
            header = header.child(buttons);
        }
        header = header.child(edges).child(drag_region(cx));
        let label = if maximize {
            "Restore panel size"
        } else {
            "Maximize panel"
        };
        header = header
            .child(
                self.with_hint(
                    row()
                        .id("maximize-panel")
                        .aria_label(label)
                        .track_focus(&self.area_focus.navigation["maximize-panel"])
                        .tab_index(0)
                        .focus_visible(|s| s.shadow(self.inset_focus_ring(1.)))
                        .flex_none()
                        .size(tool_size)
                        .rounded(px(7.))
                        .when(maximize, |s| s.bg(pressed))
                        .justify_center()
                        .cursor_pointer()
                        .hover(move |s| s.bg(over))
                        .child(
                            icon(if maximize { "minimize-2" } else { "maximize-2" })
                                .text_color(self.dim()),
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.toggle_panel_maximized();
                            cx.notify();
                        })),
                    "maximize-panel",
                    self.shortcut_hint(label, "rightPanel.toggleMaximized"),
                    false,
                    cx,
                ),
            )
            .when(sheet, |s| {
                s.child(
                    self.tool("square-menu", Act::Panel(Panel::Details), cx)
                        .size(tool_size)
                        .when(self.details_open(), |s| s.bg(pressed)),
                )
            })
            .child(
                self.tool("panel-bottom", Act::Terminal, cx)
                    .size(tool_size)
                    .when(self.console.is_some() && !self.terminal_in_panel(), |s| {
                        s.bg(pressed)
                    }),
            )
            .child(
                self.tool("panel-right", Act::HidePanel, cx)
                    .size(tool_size)
                    .bg(pressed),
            );
        if sheet {
            header.pr(px(12.))
        } else {
            header.child(self.controls(cx))
        }
    }
    pub(in crate::ui) fn panel_view(
        &mut self,
        panel: Panel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let sheet = self.panel_sheet(window);
        let width = self.panel_width(window);
        // Opening or widening a docked panel rewraps the parent transcript.
        // Its scroll handle still has the previous frame's width here. Keep
        // following the last message only while that lane is narrowing.
        if !sheet
            && !self.panel_maximized()
            && !self.finding_thread()
            && self.near_bottom()
            && self.timeline.bounds().size.width
                > window.viewport_size().width - px(width + self.sidebar_space(window)) + px(1.)
        {
            self.timeline.scroll_to_bottom();
        }
        let compact = window.viewport_size().width < px(640.);
        let Some(thread) = self.current() else {
            return div();
        };
        let key = (thread.id, thread.cwd.clone());
        self.panel_state.set_owner(key.clone());
        self.reconcile_restored_terminals(key.0);
        if panel == Panel::Terminal
            && self.console.is_none()
            && let Some(group) = self.panel_state.terminal_group
            && self.panel_state.tabs.contains(&Panel::TerminalTab(group))
            && self.panel_state.spawning_terminals.insert(group)
        {
            let target_thread = key.0;
            cx.spawn_in(window, async move |weak, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(250))
                    .await;
                let _ = weak.update_in(cx, |this, window, cx| {
                    if this.selected == Some(target_thread) {
                        this.reconcile_restored_terminals(target_thread);
                        if this.panel == Some(Panel::Terminal)
                            && this.panel_state.terminal_group == Some(group)
                            && this.console.is_none()
                            && this.terminal_tab_member(group).is_none()
                        {
                            this.open_terminal_in_group(group, window, cx);
                            this.remember_panels();
                            cx.notify();
                        }
                    }
                });
            })
            .detach();
        }
        if panel == Panel::Browser {
            let bid = self.panel_state.browser_id;
            self.panel_state.browser_owners.insert(bid, key.0);
            if let Some(bookmark) = self.panel_state.pending_browsers.remove(&bid)
                && !bookmark.url.is_empty()
            {
                self.navigate_preview(bookmark.url, window, cx);
            }
        }
        let mut switched_group = false;
        if panel == Panel::Terminal
            && let Some(term) = self
                .consoles
                .iter()
                .find(|t| Some(t.id) == self.console && t.in_panel)
        {
            switched_group = self.panel_state.terminal_group != Some(term.group);
            self.panel_state.terminal_group = Some(term.group);
            self.panel_state
                .terminal_members
                .insert(term.group, term.id);
        }
        let entering_sheet = sheet && !self.panel_state.sheet_open;
        if sheet != self.panel_state.sheet_open && self.panel_state.popup == Some(Popup::Profiles) {
            self.panel_state.popup = None;
        }
        let file_layout_changed =
            sheet != self.panel_state.sheet_open && matches!(panel, Panel::Files | Panel::Document);
        let resizing_files = file_layout_changed
            && self.panel_state.last == Some(panel)
            && self.area_focus.panel.is_rendered(window)
            && !self.panel_maximized();
        if file_layout_changed {
            if self.panel_state.popup == Some(Popup::File) {
                self.panel_state.popup = None;
            }
            self.reset_tree_layout(resizing_files, window, cx);
        }
        if !sheet && self.sheet_over_query(window, cx) {
            self.query.update(cx, |q, cx| q.focus(window, cx));
        }
        self.panel_state.sheet_open = sheet;
        if self.settings.is_none()
            && self.menu.is_none()
            && !self.area_focus.panel.contains_focused(window, cx)
            && let Some(focus) = window.focused(cx)
            && focus != self.focus
            && focus.is_rendered(window)
        {
            self.panel_state.return_focus = Some(focus);
        }
        if !self.panel_state.request_focus {
            self.remember_panel_focus(window, cx);
        }
        self.load_selected_tab(panel, key.0);
        if panel == Panel::Document
            && self.panel_state.files.tabs.is_empty()
            && let Some(doc) = self.selected.and_then(|id| self.docs.get(&id))
        {
            self.panel_state.reveal_file(&doc.path, false, false);
        }
        // Choosing Files in the empty launcher focuses Search files instead
        // of the new tab's close button.
        let launched_files = self.panel_state.last == Some(Panel::Launcher)
            && panel == Panel::Files
            && !self.panel_state.restore_add_focus
            && !self.panel_state.restore_surface_focus
            && !self.panel_state.request_focus;
        if launched_files {
            self.panel_state.files.show_search = true;
        }
        let changed = self.panel_state.last != Some(panel);
        if self.panel_state.tab_selection.is_some() && self.selected_tabs().is_none() {
            self.panel_state.tab_selection = None;
        }
        if changed {
            self.panel_state.last = Some(panel);
            self.panel_state.popup = None;
            self.panel_state.surface_cursor = None;
        }
        let active_tab = self.panel_state.tab(panel);
        let tabs = &mut self.panel_state.tabs;
        if panel == Panel::Files && self.panel_state.files.folders.is_empty() {
            self.panel_state
                .files
                .show_folder(PathBuf::new(), PathBuf::new());
        }
        let tabs_changed = !tabs.contains(&active_tab) && panel != Panel::Launcher;
        if tabs_changed {
            tabs.push(active_tab);
        }
        // Track the visual order from the first tab onward, even before a
        // drag. Multiple files share one backing Document entry in tabs.
        let order = self.panel_state.tab_keys();
        let order_changed = order != self.panel_state.tab_order;
        if order_changed {
            // An indexed close button must never be restored for another file.
            let state = &mut self.panel_state;
            let controls = &state.tab_controls[..state.tab_controls.len().saturating_sub(1)];
            state.focus_memory.retain(|tab, focus| {
                !controls.contains(&focus.handle)
                    && (order.contains(tab) || state.navigation.remembers_surface(key.0, tab))
            });
            self.panel_state.tab_order = order;
        }
        let browser_url_changed = if panel == Panel::Browser {
            let bid = self.panel_state.browser_id;
            let url = self.panel_state.browser.url.clone();
            self.panel_state.last_browser_url.insert(bid, url.clone()) != Some(url)
        } else {
            false
        };
        if changed || switched_group || tabs_changed || order_changed || browser_url_changed {
            self.remember_panels();
        }
        // The first prompt and generated title can widen a tab after we
        // scrolled to the shorter "Side chat" title on creation.
        let side_layout = match panel {
            Panel::Side(id) => Some((id, self.side_title(id), width as i32)),
            Panel::LinkedThread(machine, id) => {
                Some((id, self.reader_title((machine, id), cx), width as i32))
            }
            _ => None,
        };
        let reveal_tab = changed
            || switched_group
            || self.panel_state.request_focus
            || side_layout != self.panel_state.side_tab_layout
            || self.panel_state.last_tab_width != width as i32;
        self.panel_state.last_tab_width = width as i32;
        self.panel_state.side_tab_layout = side_layout;
        if reveal_tab {
            let active = self.active_tab_key();
            let visible = self.panel_state.visible_tabs();
            if let Some(i) = visible.iter().position(|(tab, path)| {
                active
                    .as_ref()
                    .is_some_and(|key| key.0 == *tab && key.1.as_deref() == *path)
            }) {
                self.panel_state.reveal_tab.set(Some(i));
            }
        }
        let mut request_focus = std::mem::take(&mut self.panel_state.request_focus);
        // A docked tree hands focus back to the document or folder input.
        // Keep a focused search box, editor or tab in place.
        if resizing_files
            && !sheet
            && self.menu.is_none()
            && self.settings.is_none()
            && self.panel_state.popup.is_none()
            && self
                .panel_state
                .files
                .tree_focus
                .as_ref()
                .is_some_and(|tree| tree.is_focused(window))
        {
            if panel == Panel::Document && self.panel_state.files.preview {
                // The preview has no editor to accept focus when the
                // sheet unmounts. Return to the original workspace input.
                if let Some(focus) = self
                    .panel_state
                    .return_focus
                    .as_ref()
                    .filter(|handle| handle.is_rendered(window))
                {
                    focus.focus(window, cx);
                } else {
                    self.focus_composer(window, cx);
                }
                request_focus = false;
            } else {
                request_focus = true;
            }
        }
        let from_toggle = entering_sheet
            && panel == Panel::Launcher
            && request_focus
            && !window.last_input_was_keyboard();
        if from_toggle {
            self.panel_state.restore_surface_focus = false;
            self.area_focus.navigation["panel-right"].focus(window, cx);
        }
        let first_tab = entering_sheet
            && !from_toggle
            && !self.panel_state.visible_tabs().is_empty()
            && (panel != Panel::Document || resizing_files || !self.panel_state.files.show_search)
            && matches!(
                panel,
                Panel::Diff | Panel::Document | Panel::Files | Panel::Launcher
            )
            && (!self.panel_state.restore_surface_focus
                || self
                    .active_tab_key()
                    .is_none_or(|key| !self.panel_state.focus_memory.contains_key(&key)));
        if first_tab {
            self.panel_state.restore_surface_focus = false;
            request_focus = false;
            // A resize reuses the existing strip. Transfer focus before
            // the tree reads it so only one outline is drawn.
            if resizing_files && let Some(focus) = self.panel_state.tab_controls.first() {
                focus.focus(window, cx);
            }
        }
        if std::mem::take(&mut self.panel_state.restore_surface_focus)
            && let Some(key) = self.active_tab_key()
            && let Some(focus) = self.panel_state.focus_memory.get(&key)
        {
            // On the first frame after reopening, the previous frame has
            // no panel. Check membership again once the new tree is live.
            if !self.area_focus.panel.is_rendered(window)
                || changed && !focus.handle.is_rendered(window)
            {
                self.request_panel_focus();
                cx.notify();
                request_focus = false;
            } else if self.panel_state.tab_controls.last() == Some(&focus.handle) {
                self.panel_state.restore_add_focus = true;
                request_focus = false;
            } else if focus.handle.is_rendered(window)
                && self.area_focus.panel.contains(&focus.handle, window)
            {
                focus.handle.focus(window, cx);
                if matches!(panel, Panel::Files | Panel::Document) {
                    self.panel_state.files.show_search = false;
                    self.panel_state.files.return_row = focus.tree_path.clone();
                }
                request_focus = false;
            }
        }
        if request_focus {
            match panel {
                Panel::Files => self.panel_state.files.show_search = true,
                Panel::Document => {
                    let files = &mut self.panel_state.files;
                    if !files.preview
                        && let Some(doc) = self.selected.and_then(|id| self.docs.get(&id))
                    {
                        doc.editor.update(cx, |editor, cx| editor.focus(window, cx));
                    } else if files.preview {
                        self.area_focus.panel.focus(window, cx);
                    } else if !files.hidden {
                        files.show_search = true;
                    } else {
                        self.area_focus.panel.focus(window, cx);
                    }
                }
                Panel::Diff => {
                    self.panel_state.diff.focus_scope(window, cx);
                }
                _ => {}
            }
        }
        let body = match panel {
            Panel::Side(id) => self.side_view(id, width, changed || request_focus, window, cx),
            Panel::LinkedThread(machine, thread) => self.reader_panel((machine, thread), width, cx),
            Panel::Launcher | Panel::Linked | Panel::Agents => {
                let focus = self
                    .panel_state
                    .focus
                    .get_or_insert_with(|| cx.focus_handle())
                    .clone();
                if !first_tab
                    && !from_toggle
                    && (changed || request_focus)
                    && self.menu.is_none()
                    && self.settings.is_none()
                {
                    focus.focus(window, cx);
                }
                if panel == Panel::Agents {
                    self.subagent_panel(&focus, cx)
                } else if panel == Panel::Linked {
                    self.linked_view(&focus, self.panel_state.popup.is_none(), cx)
                } else {
                    let count = self.surface_options().len();
                    self.panel_state
                        .launcher_controls
                        .resize_with(count, || cx.focus_handle().tab_stop(true));
                    self.panel_state
                        .profile_trigger
                        .get_or_insert_with(|| cx.focus_handle().tab_stop(true));
                    let scroll = &self.panel_state.launcher_scroll;
                    if changed || entering_sheet {
                        scroll.set_offset(Point::default());
                    }
                    // The centered list overflows equally at both ends in a
                    // small pane. Only the part below the viewport is scrollable.
                    let list_height = 48. + 32. + 34. * count as f32 - 2.;
                    let pane_height = self.panel_content_height(window);
                    let leading = ((pane_height - list_height - 52.) / 2.).min(0.);
                    col()
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .child(
                            col()
                                .id("surface-launcher")
                                .track_focus(&focus)
                                .track_scroll(scroll)
                                .overflow_y_scroll()
                                .when(cfg!(target_os = "linux"), |s| s.line_height(px(40.)))
                                .items_center()
                                .when(leading == 0., |s| s.justify_center())
                                .size_full()
                                .min_h_0()
                                .pl(px(33.))
                                .pr(px(31.))
                                .pt(px(1.))
                                .pb(px(52.))
                                .child(
                                    col()
                                        .flex_none()
                                        .line_height(px(20.))
                                        .h(px(list_height + leading))
                                        .justify_end()
                                        .w(px(320.))
                                        .max_w_full()
                                        .py(px(24.))
                                        .child(
                                            self.surface_choices(false, compact, cx).flex_none(),
                                        ),
                                ),
                        )
                        .child(settings::settings_scrollbar(scroll))
                }
            }
            Panel::Browser => self.browser_view(changed || request_focus, window, cx),
            Panel::Device => self.device_view(window, cx),
            Panel::Terminal => self.terminal_view(window, cx),
            Panel::Files | Panel::Document => self.files_view(panel, width, window, cx),
            Panel::Diff => self.diff_view(width, sheet, window, cx),
            Panel::PullRequest => self.pull_panel(cx),
            _ => self.legacy_panel(panel, cx),
        };
        let count = self.panel_state.visible_tabs().len();
        // The final Add button survives insertion and removal. Its old
        // index may otherwise become the close button of a new tab.
        let controls = &mut self.panel_state.tab_controls;
        if controls.len() != count * 2 + 1 {
            let add = controls
                .pop()
                .unwrap_or_else(|| cx.focus_handle().tab_stop(true));
            controls.resize_with(count * 2, || cx.focus_handle().tab_stop(true));
            controls.push(add);
        }
        if first_tab && let Some(focus) = self.panel_state.tab_controls.first() {
            self.panel_state.initial_sheet_focus = !resizing_files;
            focus.focus(window, cx);
            self.panel_state.tab_scroll.scroll_to_item(0);
            self.panel_state.reveal_tab.set(Some(0));
        }
        if std::mem::take(&mut self.panel_state.restore_add_focus) {
            self.panel_state.tab_controls[count * 2].focus(window, cx);
            self.panel_state.tab_scroll.scroll_to_item(count);
            self.panel_state.reveal_tab.set(Some(count));
        }
        let mut content = col()
            .relative()
            .w(px(width))
            .flex_none()
            .h_full()
            .overflow_hidden()
            .border_l_1()
            .border_color(self.edge())
            .bg(self.bg())
            .when(sheet || self.panel_maximized(), |s| {
                // An occluding sheet excludes the workspace hitbox. Keep
                // drag tracking inside it as well as outside its edges.
                s.absolute()
                    .top_0()
                    .right_0()
                    .occlude()
                    .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, w, cx| {
                        this.drag_panels(event, w, cx);
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _, _, _| {
                            this.end_panel_drag();
                        }),
                    )
            })
            .child(chat::picker_anchor(
                &self.panel_state.panel_bounds,
                matches!(
                    self.panel_state.popup,
                    Some(Popup::Launcher | Popup::LauncherProfiles | Popup::Profiles)
                ),
            ))
            .child(self.panel_header(panel, sheet, window, cx))
            // File actions share glyphs with the sidebar (refresh and folder).
            // Scope their GPUI IDs so a click cannot hit Check for updates.
            .child(body.id("panel-content"));
        if !sheet && !self.panel_maximized() {
            content = content.child(
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .bottom_0()
                    .w(px(5.))
                    .cursor_col_resize()
                    .hover(|s| s.bg(rgba(0x448aff66)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, e: &MouseDownEvent, _, cx| {
                            if e.click_count == 2 {
                                this.panel_state.width = None;
                                if this.pref_on("shared-panel-width", false) {
                                    this.panel_state.shared_width = None;
                                    this.save_shared_panel_width();
                                }
                                this.remember_panels();
                            } else {
                                this.panel_state.resizing = true;
                            }
                            cx.notify();
                        }),
                    ),
            );
        }
        if let Some(popup) = self.panel_state.popup {
            let menu_edge = if self.state.options.light {
                self.edge()
            } else {
                self.scheme_color("edge", rgb(0x252525))
            };
            let mut menu_width = if popup == Popup::File {
                let natural = self.file_menu_width(window, cx);
                if self.file_context_menu() {
                    natural.min((width - 12.).max(1.))
                } else {
                    natural
                }
            } else if matches!(popup, Popup::Preview | Popup::Appearance) {
                self.preview_choices_width()
            } else {
                160.
            };
            let (top, left, child) = match popup {
                Popup::Preview | Popup::Appearance => {
                    (84., width - 8. - menu_width, self.preview_choices(cx))
                }
                Popup::Launcher | Popup::LauncherProfiles => {
                    let anchor = self.panel_state.add_surface_bounds.get();
                    let pane = self.panel_state.panel_bounds.get();
                    let top = unscale_px(anchor.bottom() - pane.top()) + 6.;
                    let left = unscale_px(anchor.left() - pane.left());
                    let available = (unscale_px(pane.size.height) - top - 13.).max(1.);
                    let height =
                        self.surface_options().len() as f32 * if compact { 32. } else { 28. };
                    let overflow = height > available;
                    if overflow {
                        menu_width += 5.;
                    }
                    let scroll = &self.panel_state.surface_menu_scroll;
                    let rows = self
                        .surface_choices(true, compact, cx)
                        .id("surface-menu-rows")
                        .track_scroll(scroll)
                        .overflow_y_scroll()
                        .max_h(px(available))
                        .when(overflow, |s| s.pr(px(5.)));
                    (
                        top,
                        left.clamp(4., (width - menu_width - 6.).max(4.)),
                        col().relative().child(rows).when(overflow, |s| {
                            s.child(
                                div()
                                    .absolute()
                                    .top(px(-4.))
                                    .bottom(px(-4.))
                                    .right(px(-4.))
                                    .w(px(6.))
                                    .child(settings::settings_scrollbar(scroll)),
                            )
                        }),
                    )
                }
                Popup::Profiles => {
                    // The launcher may live in a sheet or an inline pane. Both
                    // rectangles use window coordinates and follow live resizing.
                    let anchor = self.panel_state.profile_bounds.get();
                    let pane = self.panel_state.panel_bounds.get();
                    let (desired_width, desired_height) = self.profile_dimensions(compact, cx);
                    menu_width = desired_width.min((width - 12.).max(1.));
                    let below = unscale_px(anchor.bottom() - pane.top()) + 6.;
                    let above = unscale_px(anchor.top() - pane.top()) - 6.;
                    let room = unscale_px(pane.size.height) - below - 6.;
                    let flip = room < desired_height && above - 6. > room;
                    let height = desired_height
                        .min(if flip { above - 6. } else { room })
                        .max(10.);
                    let x = unscale_px(anchor.right() - pane.left()) - menu_width;
                    (
                        if flip { above - height } else { below },
                        x.clamp(6., (width - menu_width - 6.).max(6.)),
                        self.browser_profiles(compact, height, cx),
                    )
                }
                Popup::Diff => (82., 8., self.diff_choices(width, window, cx)),
                Popup::Repository => (82., 103., self.repository_choices(cx)),
                Popup::Compare => {
                    let bounds = self.panel_state.diff.comparison.anchor.bounds();
                    let left = width - unscale_px(window.viewport_size().width - bounds.origin.x);
                    (
                        82.,
                        left.clamp(8., (width - 296.).max(8.)),
                        self.comparison_choices(window, cx),
                    )
                }
                Popup::File => self.file_choices(width, menu_width, window, cx),
            };
            let pane = self.panel_state.panel_bounds.get();
            let viewport = window.viewport_size();
            let menu_background = |left: f32, top: f32| {
                self.backdrop.picker_region(
                    unscale_px(pane.left()) + left + 1.,
                    unscale_px(pane.top()) + top + 1.,
                    unscale_px(viewport.width),
                    unscale_px(viewport.height),
                    self.picker_tint(if self.state.options.light {
                        self.surface()
                    } else {
                        self.scheme_color("surface", rgb(0x111111))
                    }),
                )
            };
            let has_submenu = matches!(popup, Popup::LauncherProfiles | Popup::Appearance);
            if !has_submenu {
                self.panel_state.submenu_bounds.set(Bounds::default());
            }
            // File menus can extend beyond the panel. Listen on the actual
            // popup so presses in the conversation also dismiss the menu.
            if popup != Popup::File {
                content = content.child(div().absolute().inset_0().occlude().on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.panel_state.popup = None;
                        cx.stop_propagation();
                        cx.notify();
                    }),
                ));
            }
            content = content.child(
                col()
                    .absolute()
                    .occlude()
                    .when(popup == Popup::File, |menu| {
                        menu.on_mouse_down_out(cx.listener(Self::dismiss_file_menu))
                    })
                    .when(popup != Popup::File && popup != Popup::Diff, |menu| {
                        menu.on_mouse_down_out(cx.listener(
                            move |this, e: &MouseDownEvent, _, cx| {
                                if has_submenu
                                    && this.panel_state.submenu_bounds.get().contains(&e.position)
                                {
                                    return;
                                }
                                if this.panel_state.popup == Some(popup) {
                                    this.panel_state.popup = None;
                                    this.panel_state.surface_menu_cursor = None;
                                    this.panel_state.profile_cursor = None;
                                    cx.notify();
                                }
                            },
                        ))
                    })
                    .top(px(top))
                    .left(px(left))
                    .w(px(menu_width))
                    .p(px(4.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(self.over())
                    .bg(self.surface())
                    .shadow_lg()
                    .when(
                        matches!(
                            popup,
                            Popup::Profiles | Popup::Launcher | Popup::LauncherProfiles
                        ) || popup == Popup::File && !self.file_context_menu(),
                        |s| {
                            s.border_color(menu_edge)
                                .children(menu_background(left, top))
                        },
                    )
                    .when(popup == Popup::Compare, |s| {
                        s.w(px((width - 16.).min(288.))).p_0()
                    })
                    .when(popup == Popup::File && !self.file_context_menu(), |s| {
                        s.p_0()
                    })
                    .when(popup == Popup::File && self.file_context_menu(), |s| {
                        let light = self.file_menu_light(window);
                        s.border_0()
                            .rounded_none()
                            .px_0()
                            .font_family(if cfg!(target_os = "linux") {
                                "Noto Sans"
                            } else if cfg!(target_os = "macos") {
                                ".SystemUIFont"
                            } else {
                                "Segoe UI"
                            })
                            .font_weight(FontWeight::NORMAL)
                            .text_size(px(14.))
                            .text_color(rgb(if light { 0x3d3d3d } else { 0xffffff }))
                            .bg(rgb(if light { 0xfafafa } else { 0x1d1d1d }))
                    })
                    .child(child)
                    .map(|menu| {
                        // Draw over deferred diff rows and outside the pane
                        // when a nested menu extends over the transcript.
                        if matches!(popup, Popup::Diff | Popup::Compare | Popup::Repository)
                            || popup == Popup::File && left < 0.
                        {
                            deferred(menu).priority(2).into_any_element()
                        } else {
                            menu.into_any_element()
                        }
                    }),
            );
            if matches!(popup, Popup::LauncherProfiles | Popup::Appearance) {
                let appearance = popup == Popup::Appearance;
                let (submenu_width, submenu_height) = if appearance {
                    (160., 0.)
                } else {
                    self.profile_dimensions(compact, cx)
                };
                let top = if appearance {
                    top + 112.
                } else {
                    top + unscale_px(self.panel_state.surface_menu_scroll.offset().y)
                };
                let left = if !appearance && left + 155. + submenu_width < width {
                    left + 155.
                } else {
                    (left - submenu_width + 5.).max(4.)
                };
                content = content.child(
                    col()
                        .absolute()
                        .occlude()
                        .left(px(left))
                        .top(px(top))
                        .w(px(submenu_width))
                        .p(px(4.))
                        .rounded(px(8.))
                        .border_1()
                        .border_color(if appearance { self.over() } else { menu_edge })
                        .bg(self.surface())
                        .shadow_lg()
                        .child(chat::capture_bounds(&self.panel_state.submenu_bounds))
                        .when(!appearance, |s| s.children(menu_background(left, top)))
                        .child(if appearance {
                            self.appearance_choices(cx)
                        } else {
                            self.browser_profiles(compact, submenu_height, cx)
                        }),
                );
            }
        }
        if let Some(capture) = self.capture_notice(cx) {
            content = content.child(capture);
        }
        if sheet {
            div()
                .absolute()
                .left_0()
                .right_0()
                .top(scale::titlebar_height())
                .bottom_0()
                .occlude()
                .child(div().absolute().inset_0().on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| this.act(Act::HidePanel, window, cx)),
                ))
                .child(content)
        } else {
            content
        }
    }
}
