use super::*;
use kit::component::tooltip::Tooltip;

mod blocks;
mod editor;
mod git;
mod keyboard;
use keyboard::Stop;
mod publish;
mod resources;
pub(in crate::ui) mod tasks;
use editor::{ActionEditor, ProjectAction};

pub(super) struct LastFocus(Id, Stop);

#[derive(Default)]
pub(super) struct DetailsState {
    thread: Option<Id>,
    git: git::GitPreview,
    git_dialog: bool,
    git_refresh: Option<(std::time::Instant, Option<u64>)>,
    git_success: Option<(String, std::time::Instant)>,
    tasks_expanded: bool,
    anchors: [std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>; 5],
    menu: Option<DetailMenu>,
    menu_row: Option<usize>,
    navigation: menus::MenuNavigation,
    keyboard: keyboard::Keyboard,
    list_scroll: ScrollHandle,
    visibility: Option<Point<Pixels>>,
    refs: Option<Entity<InputState>>,
    editor: Option<ActionEditor>,
    publish: Option<publish::Wizard>,
}

#[derive(Clone, Copy, PartialEq)]
enum DetailMenu {
    Checkout,
    Files,
    Scripts,
    Branch,
    Commit,
}

fn context_tokens(tokens: u64) -> String {
    match tokens {
        ..1000 => tokens.to_string(),
        1000..10000 => format!("{}k", (tokens as f64 / 100.).round() / 10.),
        10000..999500 => format!("{}k", (tokens as f64 / 1000.).round()),
        _ => format!("{}m", (tokens as f64 / 100_000.).round() / 10.),
    }
}

impl Workspace {
    pub(in crate::ui) fn details_open(&self) -> bool {
        !self.welcome && self.selected.is_some() && self.panel_state.details.thread == self.selected
    }

    pub(in crate::ui) fn take_detail_git_dialog(&mut self) -> bool {
        std::mem::take(&mut self.panel_state.details.git_dialog) && self.details_open()
    }

    pub(in crate::ui) fn floating_details(&self, window: &Window) -> bool {
        self.details_open() && !self.inline_details_fit(window)
    }

    fn inline_details_fit(&self, window: &Window) -> bool {
        self.details_canvas(window) >= 1012.
            && window.viewport_size().height >= px(236.)
            && !self.panel_maximized()
    }

    /// Inline cards are on by default. The floating card at narrower widths
    /// is independent and doesn't change the saved per-thread choice.
    pub(in crate::ui) fn sync_details(&mut self, window: &Window) {
        let inline = self.inline_details_fit(window);
        let changed = self.panel_state.inline != inline;
        self.panel_state.inline = inline;
        if self.details_editing() {
            return;
        }
        if self.panel_state.details.thread != self.selected || changed {
            // This decision belongs to the card that opened it. Its source
            // disappears when the layout crosses the inline threshold.
            if self.panel_state.details.git_dialog
                && (self.default_ref_warning().is_some()
                    || changed
                        && self.menu == Some(Menu::Field(Field::CommitChanges))
                        && self
                            .change_draft
                            .as_mut()
                            .is_some_and(|draft| draft.dismiss_on_resize()))
            {
                self.menu = None;
                self.push_review = None;
            }
            self.panel_state.details = DetailsState::default();
        }
        if inline
            && !self.details_open()
            && !self.welcome
            && self.inbox.is_none()
            && self.workflows.is_none()
            && self
                .current()
                .is_some_and(|t| !self.panel_state.hidden_details.contains(&t.id))
        {
            self.show_details();
        }
    }

    fn save_detail_visibility(&mut self, thread: Id, hidden: bool) {
        let Some(dir) = self.client.recovery_dir.parent() else {
            return;
        };
        let path = dir.join("hidden-details.json");
        // Other connected windows share these client-side preferences.
        if let Ok(bytes) = std::fs::read(&path)
            && let Ok(fresh) = serde_json::from_slice(&bytes)
        {
            self.panel_state.hidden_details = fresh;
        }
        let closed = &mut self.panel_state.hidden_details;
        if hidden {
            closed.insert(thread);
        } else {
            closed.remove(&thread);
        }
        let tmp = path.with_extension(format!("{}.tmp", Id::new_v4()));
        if let Ok(data) = serde_json::to_vec(closed)
            && (std::fs::write(&tmp, data).is_err() || std::fs::rename(&tmp, path).is_err())
        {
            let _ = std::fs::remove_file(tmp);
            self.toast = Some("Could not save thread details visibility.".into());
        }
    }

    pub(in crate::ui) fn details_editing(&self) -> bool {
        self.details_open()
            && (self.panel_state.details.editor.is_some()
                || self.panel_state.details.publish.is_some()
                || self.panel_state.details.menu == Some(DetailMenu::Branch))
    }

    fn details_panel_width(&self, window: &Window) -> f32 {
        if self.panel.is_some() && !self.panel_sheet(window) {
            self.panel_width(window)
        } else {
            0.
        }
    }

    fn details_canvas(&self, window: &Window) -> f32 {
        unscale_px(window.viewport_size().width)
            - self.details_panel_width(window)
            - self.sidebar_space(window)
    }

    // Upstream reserves a 640px chat lane, 48px outer padding and 32px
    // clearance from the card. On narrower canvases the card floats instead.
    pub(in crate::ui) fn details_inset(&self, window: &Window) -> f32 {
        let width = self.details_canvas(window);
        if !self.details_open() || width < 1012. {
            return 0.;
        }
        let lane = match self.preference("chat-width", "Default") {
            "Narrow" => 608.,
            "Wide" => 1152.,
            "Full width" => width,
            _ => 736.,
        };
        (2. * (280. + 12. + 32.) + lane - width).clamp(0., 276.)
    }

    pub(super) fn toggle_details(&mut self) {
        if self.panel_state.inline
            && let Some(thread) = self.selected
        {
            self.save_detail_visibility(thread, self.details_open());
        }
        if self.details_open() {
            self.panel_state.details = DetailsState::default();
            return;
        }
        self.show_details();
    }

    pub(in crate::ui) fn restore_detail_stop(&self, window: &mut Window, cx: &mut Context<Self>) {
        // Reopening the floating card restores its last control. On the
        // first mouse open the composer retains focus.
        if self.floating_details(window) && self.panel_state.details.keyboard.active.is_some() {
            self.area_focus.details.focus(window, cx);
        }
    }

    fn show_details(&mut self) {
        self.panel_state.details = DetailsState {
            thread: self.selected,
            ..Default::default()
        };
        if let Some(LastFocus(id, stop)) = self.panel_state.last_detail_focus
            && self.selected == Some(id)
        {
            self.panel_state.details.keyboard.active = Some(stop);
        }
        self.workspace(WorkspaceAction::Status);
        if self.current().is_some() {
            self.workspace(WorkspaceAction::Scripts);
        }
    }

    pub(in crate::ui) fn load_project_actions(&mut self, scripts: Vec<(String, String)>) {
        self.scripts = self
            .project_actions()
            .into_iter()
            .map(|s| (s.name, s.command))
            .chain(scripts)
            .collect();
    }

    pub(super) fn details_shortcut(
        &mut self,
        k: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let nav = &self.area_focus.navigation;
        if !k.modifiers.control
            && !k.modifiers.platform
            && !k.modifiers.alt
            && self.selected.is_some()
        {
            if nav["square-menu"].is_focused(window) {
                match k.key.as_str() {
                    "enter" | "space" => {
                        self.toggle_details();
                        if self.details_open() {
                            self.area_focus.details.focus(window, cx);
                        }
                        cx.notify();
                        return true;
                    }
                    "tab" if self.floating_details(window) => {
                        if k.modifiers.shift {
                            self.toggle_details();
                            window.focus_prev(cx);
                        } else {
                            let kb = &mut self.panel_state.details.keyboard;
                            kb.active = kb.stops.first().copied();
                            self.area_focus.details.focus(window, cx);
                        }
                        cx.notify();
                        return true;
                    }
                    _ => {}
                }
            }
            if matches!(k.key.as_str(), "enter" | "space") {
                if nav["panel-bottom"].is_focused(window) {
                    self.activate(Act::Terminal, window, cx);
                    return true;
                }
                if nav["panel-right"].is_focused(window) {
                    let action = if self.panel.is_some() {
                        Act::HidePanel
                    } else {
                        Act::Panel(Panel::Launcher)
                    };
                    self.activate(action, window, cx);
                    return true;
                }
            }
        }
        if self.details_open() {
            if self.panel_state.details.publish.is_some() {
                return self.publish_key(k, window, cx);
            }
            if self.panel_state.details.editor.is_some() {
                return self.editor_key(k, window, cx);
            }
            if self.detail_keys(k, window, cx) {
                return true;
            }
            if k.key == "escape" {
                if self.panel_state.details.visibility.take().is_none()
                    && self.panel_state.details.menu.take().is_none()
                {
                    if self.panel_state.inline {
                        return false;
                    }
                    self.toggle_details();
                    self.area_focus.navigation["square-menu"].focus(window, cx);
                } else {
                    self.focus_composer(window, cx);
                }
                cx.notify();
                return true;
            }
            if self.panel_state.details.menu == Some(DetailMenu::Branch) {
                return false;
            }
        }
        if self.console.is_some() && self.focus.is_focused(window) {
            return false;
        }
        if !k.modifiers.control && !k.modifiers.alt && !k.modifiers.platform {
            // Match the focus handle itself. A descendant can be an editor,
            // a search field or a terminal and must keep ordinary typing.
            let area = &self.area_focus;
            let button = self.focused_thread_row(window).is_some();
            if self.current().is_none()
                || self.panel_state.popup.is_some()
                || self.panel_state.details.menu.is_some()
                || (button && matches!(k.key.as_str(), "space" | "enter"))
                || !(button
                    || self.focus.is_focused(window)
                    || area.conversation.is_focused(window)
                    || area.details.is_focused(window)
                    || (area.panel.is_focused(window)
                        && !self.terminal_in_panel()
                        && !matches!(self.panel, Some(Panel::Browser | Panel::Launcher))))
            {
                return false;
            }
        }
        let chord = shortcuts::chord(k);
        if chord == "Mod+O" && self.current().is_some() {
            self.detail_action(Act::OpenFolder, window, cx);
            return true;
        }
        // The application's own accelerators take precedence if a later
        // keybinding change introduces a conflict.
        if self
            .state
            .options
            .keybindings
            .iter()
            .any(|(id, key)| id.starts_with("project-action.") && key == &chord)
            && !shortcuts::COMMANDS
                .iter()
                .any(|c| self.binding(c.0) == chord)
            && let Some(index) = self.project_actions().iter().position(|s| s.chord == chord)
        {
            // The shortcut is available before the first server script listing.
            self.load_project_actions(Vec::new());
            self.detail_action(Act::Menu(Menu::ConfirmScript(index)), window, cx);
            return true;
        }
        false
    }

    fn detail_action(&mut self, action: Act, window: &mut Window, cx: &mut Context<Self>) {
        self.panel_state.details = Default::default();
        self.act(action, window, cx);
    }

    fn toggle_detail_menu(
        &mut self,
        menu: DetailMenu,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if menu == DetailMenu::Checkout && !self.detail_workspace_selectable() {
            return;
        }
        if menu == DetailMenu::Commit && self.panel_state.details.menu != Some(menu) {
            self.workspace(WorkspaceAction::Status);
            if !self.git_menu_available() {
                return;
            }
        }
        self.hint = None;
        let workspace_index = self.draft_selection(Menu::DraftWorkspace, cx);
        let state = &mut self.panel_state.details;
        state.visibility = None;
        state.navigation = Default::default();
        state.menu_row = None;
        state.list_scroll = ScrollHandle::new();
        state.keyboard.active = Some(
            if matches!(
                menu,
                DetailMenu::Files | DetailMenu::Scripts | DetailMenu::Commit
            ) {
                Stop::Menu(menu)
            } else {
                Stop::Control(menu)
            },
        );
        state.menu = (state.menu != Some(menu)).then_some(menu);
        if state.menu == Some(DetailMenu::Checkout) {
            state.menu_row = Some(workspace_index);
            self.area_focus.details.focus(window, cx);
            if self.previous_worktree().is_some() {
                self.workspace(WorkspaceAction::Branches);
            }
        } else if state.menu == Some(DetailMenu::Branch) {
            let refs = cx.new(|cx| InputState::new(window, cx).placeholder("Search refs..."));
            state.menu_row = None;
            cx.subscribe(&refs, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.panel_state.details.menu_row = Some(0);
                    this.panel_state.details.list_scroll.scroll_to_item(0);
                }
                cx.notify()
            })
            .detach();
            refs.update(cx, |r, cx| r.focus(window, cx));
            state.refs = Some(refs);
            self.workspace(WorkspaceAction::Branches);
        }
        cx.notify();
    }

    fn select_detail_ref(&mut self, action: Act, window: &mut Window, cx: &mut Context<Self>) {
        self.panel_state.details.menu = None;
        self.panel_state.details.menu_row = None;
        self.act(action, window, cx);
        if self.menu.is_none() {
            self.focus_composer(window, cx);
        }
        cx.notify();
    }

    fn branch_matches(&self, cx: &App) -> Vec<menus::Item> {
        self.panel_state
            .details
            .refs
            .as_ref()
            .map(|r| self.branch_items(&r.read(cx).value()))
            .unwrap_or_default()
    }

    fn detail_workspace_selectable(&self) -> bool {
        self.current().is_some_and(|t| {
            t.unsent
                && t.project.is_some()
                && (!self.status.branch.is_empty() || t.planned_worktree.is_some())
        })
    }

    fn checkout_content(
        &self,
        control: Stateful<Div>,
        label: String,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let Some(thread) = self.current() else {
            return control;
        };
        let planned = thread.planned_worktree.is_some();
        let identified = thread.project.is_some() || !thread.unsent;
        let linked = self
            .state
            .projects
            .iter()
            .any(|p| Some(p.id) == thread.project && p.path != thread.cwd);
        let folder = if planned {
            "folder-git-2"
        } else if linked {
            "folder-git"
        } else {
            "folder"
        };
        let path = thread.cwd.to_string_lossy().to_string();
        let tip = if planned {
            "New worktree".to_owned()
        } else if identified {
            path.clone()
        } else {
            "Current checkout".to_owned()
        };
        let control = control
            .child(
                self.with_hint(
                    row()
                        .id("details-machine")
                        .justify_center()
                        .size(px(16.))
                        .child(icon("monitor").size(px(18.)).text_color(self.dim())),
                    "details-machine",
                    label.clone(),
                    false,
                    cx,
                ),
            )
            .child(div().truncate().flex_1().child(self.desktop_label(label)))
            .child(
                self.with_hint(
                    row()
                        .id("details-folder")
                        .justify_center()
                        .size(px(16.))
                        .child(icon(folder).size(px(16.)).text_color(self.dim())),
                    "details-folder",
                    tip,
                    false,
                    cx,
                ),
            );
        if identified && !planned {
            self.with_ref_copy(control, "Copy full path", path, cx)
        } else {
            control
        }
    }

    fn details_control(
        &self,
        menu: DetailMenu,
        name: &'static str,
        label: String,
        action: Option<Act>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let (over, hover) = if self.state.options.light {
            (self.over(), self.fg().opacity(0.1))
        } else {
            (rgb(0x212121), rgb(0x313131))
        };
        let state = &self.panel_state.details;
        let active = state.menu == Some(menu);
        let kb = &state.keyboard;
        let blocked = (menu == DetailMenu::Commit)
            .then(|| self.git_blocked(self.quick_git()))
            .flatten();
        let disabled_menu = menu == DetailMenu::Commit && !self.git_menu_available();
        let hints = match menu {
            DetailMenu::Scripts => Some(("Run project script", "Project scripts")),
            DetailMenu::Files => Some((
                if cfg!(target_os = "macos") {
                    "Open in Finder"
                } else {
                    "Open in Files"
                },
                "Choose editor",
            )),
            DetailMenu::Commit => Some((
                blocked.unwrap_or_else(|| self.quick_git().label()),
                "Git action options",
            )),
            _ => None,
        };
        let locked = menu == DetailMenu::Checkout && !self.detail_workspace_selectable();
        let anchor = state.anchors[menu as usize].clone();
        let mut control = row()
            .relative()
            .child(
                canvas(move |b, _, _| anchor.set(b), |_, _, _, _| {})
                    .absolute()
                    .inset_0(),
            )
            .id(("detail-menu", menu as usize))
            .h(px(32.))
            .flex_none()
            .rounded(px(8.))
            .when(!locked, |s| {
                s.cursor_pointer()
                    .when(active, |s| s.bg(over))
                    .hover(move |s| s.bg(over))
            });
        let mut primary = row()
            .id(("detail-primary", menu as usize))
            .h_full()
            .flex_1()
            .min_w_0()
            .rounded_l(px(8.))
            .pl(px(11.))
            .pr(px(10.))
            .gap(px(10.))
            .when(!locked, |s| s.hover(move |s| s.bg(hover)));
        if menu == DetailMenu::Checkout {
            primary = self.checkout_content(primary, label, cx);
            if locked {
                return control.text_color(self.dim()).child(primary);
            }
        } else {
            primary = primary
                .when(blocked.is_some(), |s| {
                    s.cursor(CursorStyle::OperationNotAllowed)
                })
                .child(icon(name).size(px(16.)).text_color(
                    if menu == DetailMenu::Commit && name == "check" {
                        rgb(0x00bc7d)
                    } else if blocked.is_some() {
                        self.dim().opacity(0.6)
                    } else {
                        self.dim()
                    },
                ))
                .child(
                    div()
                        .truncate()
                        .flex_1()
                        .when(blocked.is_some(), |s| s.opacity(0.55))
                        .child(self.desktop_label(label)),
                );
        }
        if menu == DetailMenu::Branch
            && let Some(t) = self.current()
        {
            control = self.with_branch_copy(control, self.draft_branch(t).into(), cx);
        }
        let mut arrow = row()
            .id(("detail-chevron", menu as usize))
            .justify_center()
            .size(px(32.))
            .flex_none()
            .relative()
            .rounded_r(px(8.))
            .when(active && hints.is_some(), |s| s.bg(hover))
            .when(!disabled_menu, |s| s.hover(move |s| s.bg(hover)))
            .when(disabled_menu, |s| s.opacity(0.5).cursor_default())
            .child(icon("chevron-down").text_color(self.dim()))
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.toggle_detail_menu(menu, window, cx);
            }));
        if let Some((main, chooser)) = hints
            && state.menu.is_none()
        {
            let trigger = if blocked.is_some() {
                "details-git-blocked"
            } else {
                main
            };
            primary = self.with_hint(primary, trigger, main.into(), blocked.is_none(), cx);
            if !disabled_menu {
                arrow = self.with_hint(arrow, chooser, chooser.into(), true, cx);
            }
        }
        control
            .child(primary)
            .child(arrow.when(kb.highlighted(Stop::Menu(menu)), |s| {
                s.child(self.detail_ring(0., true))
            }))
            .when(kb.highlighted(Stop::Control(menu)), |s| {
                s.child(self.detail_ring(if hints.is_some() { 32. } else { 0. }, false))
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                if menu == DetailMenu::Commit {
                    if blocked.is_some() {
                        this.workspace(WorkspaceAction::Status);
                        return;
                    }
                    this.panel_state.details.keyboard.active = Some(Stop::Control(menu));
                    this.run_git_control(this.quick_git(), window, cx);
                } else if let Some(act) = &action {
                    this.detail_action(act.clone(), window, cx);
                } else {
                    this.toggle_detail_menu(menu, window, cx);
                }
            }))
    }

    fn detail_item(
        &self,
        id: usize,
        name: &'static str,
        title: &str,
        action: Option<Act>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let over = self.over();
        row()
            .id(("detail-item", id))
            .when(
                self.panel_state.details.menu_row == Some(id)
                    && self.panel_state.details.menu.is_some()
                    && title != "Initialize Git",
                |s| s.bg(over),
            )
            .cursor_pointer()
            .rounded(px(4.))
            .h(px(28.))
            .flex_none()
            .px(px(6.))
            .gap(px(6.))
            .hover(move |s| s.bg(over))
            .child(icon(name).text_color(self.dim()))
            .child(div().truncate().child(title.to_owned()))
            .on_click(cx.listener(move |this, _, window, cx| {
                if let Some(act) = &action {
                    this.detail_action(act.clone(), window, cx);
                } else {
                    this.panel_state.details.menu = None;
                    cx.notify();
                }
            }))
    }

    fn details_menu_view(
        &self,
        choice: DetailMenu,
        local: &[ProjectAction],
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let mut body = col()
            .w(px(262.))
            .occlude()
            .bg(self.surface())
            .text_color(self.fg())
            .font_weight(FontWeight::NORMAL)
            .shadow_lg()
            .p(px(4.))
            .border_1()
            .border_color(if self.state.options.light {
                self.edge()
            } else {
                rgb(0x282828)
            })
            .rounded(px(8.))
            .text_size(px(14.));
        match choice {
            DetailMenu::Checkout => {
                body = body.child(
                    row()
                        .h(px(28.))
                        .px(px(8.))
                        .text_size(px(12.))
                        .text_color(self.dim())
                        .child("Workspace"),
                );
                let selected = self.draft_selection(Menu::DraftWorkspace, cx);
                for (index, item) in self
                    .items_for(Menu::DraftWorkspace, cx)
                    .into_iter()
                    .enumerate()
                {
                    let hint = !item.hint.is_empty();
                    let over = self.fg().opacity(0.08);
                    body = body.child(
                        row()
                            .id(("detail-workspace", index))
                            .flex_none()
                            .h(px(if hint { 46. } else { 28. }))
                            .px(px(6.))
                            .gap(px(5.))
                            .rounded(px(4.))
                            .cursor_pointer()
                            .when(selected == index, |s| s.bg(over))
                            .when(
                                selected != index
                                    && self.panel_state.details.menu_row == Some(index),
                                |s| s.bg(self.over()),
                            )
                            .on_mouse_move(cx.listener(move |this, _, _, cx| {
                                if this.panel_state.details.menu_row != Some(index) {
                                    this.panel_state.details.menu_row = Some(index);
                                    cx.notify();
                                }
                            }))
                            .child(
                                icon(item.icon)
                                    .size(px(12.))
                                    .text_color(self.dim())
                                    .when(hint, |s| s.mb(px(17.))),
                            )
                            .child(
                                col()
                                    .flex_1()
                                    .min_w_0()
                                    .child(div().truncate().child(item.title))
                                    .when(hint, |s| {
                                        s.child(
                                            small()
                                                .truncate()
                                                .text_color(self.dim())
                                                .child(item.hint),
                                        )
                                    }),
                            )
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.select_detail_ref(item.action.clone(), window, cx)
                            })),
                    );
                }
            }
            DetailMenu::Files => {
                body = body.child(
                    self.detail_item(
                        0,
                        "folder-closed",
                        if cfg!(target_os = "macos") {
                            "Finder"
                        } else {
                            "Files"
                        },
                        Some(Act::OpenFolder),
                        cx,
                    )
                        .child(spacer())
                        .child(
                            small()
                                .text_color(self.dim())
                                .child(shortcuts::label("Mod+O")),
                        ),
                )
            }
            DetailMenu::Commit => {
                let compact = window.viewport_size().width < px(640.);
                body = body
                    .when(compact, |s| s.text_size(px(16.)))
                    .children(self.git_items(compact, cx));
            }
            DetailMenu::Scripts => {
                let mut scripts = col()
                    .id("action-list")
                    .track_scroll(&self.panel_state.details.list_scroll)
                    .max_h(px(
                        (unscale_px(window.viewport_size().height) - 220.).clamp(80., 320.)
                    ))
                    .overflow_y_scroll();
                for (i, (name, _)) in self.scripts.iter().enumerate() {
                    let script = local.get(i);
                    let label = script.map(ProjectAction::menu_label);
                    let mut item = self
                        .detail_item(
                            i,
                            script.map_or("play", ProjectAction::icon_name),
                            label.as_deref().unwrap_or(name),
                            Some(Act::Menu(Menu::ConfirmScript(i))),
                            cx,
                        )
                        .group("detail-script")
                        .relative()
                        .h(px(32.))
                        .when(self.panel_state.details.menu_row.unwrap_or(0) == i, |s| {
                            s.bg(self.over())
                        })
                        .child(spacer());
                    if let Some(script) = script {
                        if !script.chord.is_empty() {
                            item = item.child(
                                small()
                                    .text_color(self.dim())
                                    .child(shortcuts::label(&script.chord))
                                    .group_hover("detail-script", |s| s.opacity(0.)),
                            );
                        }
                        item = item.child(
                            row()
                                .id(("edit-script", i))
                                .absolute()
                                .right(px(8.))
                                .opacity(0.)
                                .group_hover("detail-script", |s| s.opacity(1.))
                                .size(px(24.))
                                .justify_center()
                                .child(icon("settings").size(px(14.)))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.start_action(Some(i), window, cx);
                                })),
                        );
                    }
                    scripts = scripts.child(item);
                }
                body = body.child(scripts).child(self.add_script_row(false, cx));
            }
            DetailMenu::Branch => {
                let Some(refs) = self.panel_state.details.refs.as_ref() else {
                    return body;
                };
                let mut list = col()
                    .id("branch-list")
                    .track_scroll(&self.panel_state.details.list_scroll)
                    .max_h(px(
                        (unscale_px(window.viewport_size().height) - 294.).clamp(50., 300.)
                    ))
                    .overflow_y_scroll();
                let matches = self.branch_matches(cx);
                if matches.is_empty() {
                    list = list.child(
                        div()
                            .h(px(36.))
                            .text_center()
                            .text_color(self.dim())
                            .child("No refs found."),
                    );
                }
                let active = self.current().map(|t| self.draft_branch(t));
                for (index, item) in matches.into_iter().enumerate() {
                    let over = self.over();
                    let mut entry = row().id(("detail-branch", index));
                    if item.icon == "git-branch" {
                        entry = self.with_branch_copy(entry, item.title.clone(), cx);
                    }
                    list = list.child(
                        entry
                            .h(px(28.))
                            .rounded(px(4.))
                            .flex_none()
                            .px(px(8.))
                            .cursor_pointer()
                            .when(Some(index) == self.panel_state.details.menu_row, |s| {
                                s.bg(over)
                            })
                            .when(active == Some(item.title.as_str()), |s| {
                                s.bg(self.fg().opacity(0.07))
                            })
                            .hover(move |s| s.bg(over))
                            .on_mouse_move(cx.listener(move |this, _, _, cx| {
                                if this.panel_state.details.menu_row != Some(index) {
                                    this.panel_state.details.menu_row = Some(index);
                                    cx.notify();
                                }
                            }))
                            .child(menus::branch_label(item.title))
                            .when(!item.hint.is_empty(), |s| {
                                s.child(
                                    small()
                                        .ml(px(4.))
                                        .text_size(px(11.))
                                        .text_color(self.dim().opacity(0.45))
                                        .child(item.hint),
                                )
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.select_detail_ref(item.action.clone(), window, cx);
                                cx.notify();
                            })),
                    );
                }
                body = body
                    .px(px(8.))
                    .pt(px(3.))
                    .pb(px(12.))
                    .child(
                        row()
                            .h(px(39.))
                            .mx(px(4.))
                            .mb(px(13.))
                            .border_b_1()
                            .border_color(if refs.read(cx).focus_handle(cx).is_focused(window) {
                                self.settings_accent()
                            } else {
                                self.edge()
                            })
                            .child(icon("search").size(px(14.)).opacity(0.65))
                            .child(
                                div().flex_1().ml(px(-4.)).child(
                                    self.editable_input(refs, cx)
                                        .appearance(false)
                                        .bordered(false)
                                        .w_full(),
                                ),
                            ),
                    )
                    .child(list);
                if let Some(plan) = self.current().and_then(|t| t.planned_worktree.as_ref()) {
                    body = body.pb(px(0.)).child(
                        div()
                            .mx(px(-8.))
                            .mt(px(12.))
                            .child(self.start_ref_toggle(plan.from_remote, cx)),
                    );
                }
            }
        }
        body
    }

    fn add_script_row(&self, first: bool, cx: &Context<Self>) -> Stateful<Div> {
        let over = if first && !self.state.options.light {
            rgb(0x212121)
        } else {
            self.over()
        };
        row()
            .id("add-project-script")
            .relative()
            .when(
                first
                    && self
                        .panel_state
                        .details
                        .keyboard
                        .highlighted(Stop::AddScript),
                |s| s.child(self.detail_ring(0., false)),
            )
            .when(
                !first && self.panel_state.details.menu_row == Some(self.scripts.len()),
                |s| s.bg(over),
            )
            .cursor_pointer()
            .flex_none()
            .h(px(if first { 32. } else { 28. }))
            .px(px(if first { 11. } else { 6. }))
            .rounded(px(6.))
            .gap(px(if first { 10. } else { 6. }))
            .hover(move |s| s.bg(over))
            .child(icon("plus").size(px(16.)).text_color(self.dim()))
            .child(self.desktop_label("Add project script"))
            .when(first && self.panel_state.details.menu.is_none(), |s| {
                self.with_hint(
                    s,
                    "Add project script",
                    "Add project script".into(),
                    true,
                    cx,
                )
            })
            .on_click(cx.listener(|this, _, window, cx| this.start_action(None, window, cx)))
    }

    fn context_row(&self, context: &api::ContextWindow) -> Stateful<Div> {
        let used = context.used_tokens;
        let limit = context.max_tokens.filter(|&n| n > 0);
        let fill = limit.map(|n| (used as f32 * 100. / n as f32).round().min(100.));
        let color = match fill {
            Some(percent) if percent >= 90. => rgb(0xff5353),
            Some(percent) if percent >= 80. => rgb(0xfd9e28),
            _ => self.dim(),
        };
        let tip = match limit {
            Some(n) => format!("{} of {n} tokens used", used),
            None => format!("{used} tokens used"),
        };
        let over = self.over();
        row()
            .id("details-context")
            .flex_none()
            .h(px(24.))
            .px(px(10.))
            .gap(px(12.))
            .rounded(px(8.))
            .text_size(px(12.))
            .text_color(self.dim())
            .hover(move |s| s.bg(over))
            .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            .child(div().font_weight(FontWeight::NORMAL).child("Context"))
            .child(match fill {
                Some(percent) => div()
                    .flex_1()
                    .h(px(3.))
                    .rounded_full()
                    .bg(self.dim().opacity(0.2))
                    .when(percent > 0., |s| {
                        s.child(
                            div()
                                .h_full()
                                .w(relative(percent / 100.))
                                .min_w(px(6.))
                                .rounded_full()
                                .bg(color),
                        )
                    }),
                None => spacer(),
            })
            .child(div().text_color(color).child(match limit {
                Some(n) => format!("{} / {}", context_tokens(used), context_tokens(n)),
                None => context_tokens(used),
            }))
    }

    pub(in crate::ui) fn details_overlay(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let covered = self.settings.is_some() || self.menu.is_some();
        if !self.details_open() || covered || self.panel_maximized() {
            if !self.details_open()
                || (!self.panel_state.inline && !self.panel_state.details.git_dialog)
            {
                self.panel_state.details = Default::default();
            } else {
                self.panel_state.details.menu = None;
                self.panel_state.details.visibility = None;
            }
            // The inline card belongs to the workspace behind the menu.
            // Only the floating card competes with other popovers.
            if !self.details_open() || !self.panel_state.inline || self.panel_maximized() {
                return None;
            }
        }
        self.poll_resources(window);
        self.update_git_preview(false);
        let d = &mut self.panel_state.details;
        if !covered {
            d.git_dialog = false;
        }
        d.keyboard.visible = !covered
            && d.visibility.is_none()
            && d.menu.is_none()
            && self.area_focus.details.is_focused(window);
        if !d.keyboard.visible {
            d.keyboard.moving_to = None;
        }
        let thread = self.current()?;
        let context = thread.context_window.as_deref().filter(|_| {
            self.detail_enabled("context")
                && thread.selection.provider == self.selection.provider
                && thread.selection.model == self.selection.model
        });
        // Profiles can move while an existing thread still points at its
        // previous workspace. Only the current scratch root and its children
        // are shared scratch storage. A fresh draft has no workspace yet.
        let offers_git = thread.project.is_some()
            || (!thread.unsent
                && self
                    .state
                    .scratch_workspace_root
                    .as_ref()
                    .is_some_and(|root| !thread.cwd.starts_with(root)));
        let repo = offers_git && !self.status.branch.is_empty();
        let quiet = thread.unsent
            || (!thread.running
                && thread.has_completed_run == Some(false)
                && self.messages.iter().all(|m| m.imported));
        let summary = self.panel_state.details.git.summary.as_ref();
        let (added, removed) = summary
            .map(|s| (s.added, s.removed))
            .unwrap_or((self.status.added, self.status.removed));
        let quick = self.quick_git();
        let show_git = repo
            && (!quiet
                || added > 0
                || removed > 0
                || quick == git::GitCommand::Pulling
                || self.git_blocked(quick).is_none());
        let usage = self.detail_enabled("usage");
        let state = &self.panel_state.details;
        let local = self.project_actions();
        let inline = self.inline_details_fit(window);
        let over = self.over();
        let mut card = col()
            .id("thread-details-card")
            // Only the card owns keyboard focus. The full-window overlay
            // would also take focus from right-clicks inside the composer.
            .track_focus(&self.area_focus.details)
            .max_h((window.viewport_size().height - px(78.)).max(px(120.)))
            .overflow_y_scroll()
            .absolute()
            .occlude()
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, e: &MouseDownEvent, _, cx| {
                    this.panel_state.details.menu = None;
                    this.panel_state.details.visibility = Some(e.position);
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .right(px(12. + self.details_panel_width(window)))
            .top(px(if inline { 64. } else { 60. }))
            .w(px(280.))
            .p(px(8.))
            .rounded(px(16.))
            .border_1()
            .border_color(if self.state.options.light {
                self.edge()
            } else {
                rgb(0x282828)
            })
            .bg(self.surface())
            .shadow_lg()
            .text_color(if self.state.options.light {
                self.fg()
            } else {
                rgb(0xc4c4c4)
            })
            .text_size(px(13.))
            .font_weight(weight());
        if !inline {
            let size = window.viewport_size();
            let left = unscale_px(size.width) - self.details_panel_width(window) - 292.;
            if let Some(background) = self.backdrop.picker_region(
                left,
                60.,
                unscale_px(size.width),
                unscale_px(size.height),
                self.picker_tint(self.surface()),
            ) {
                card = card.child(background.rounded(px(15.)));
            }
        }
        let mut blocks = Vec::new();
        if self.detail_enabled("environment") {
            blocks.push((
                "environment",
                col().child(self.details_control(
                    DetailMenu::Checkout,
                    "monitor",
                    self.machine().to_owned(),
                    None,
                    cx,
                )),
            ));
        }
        if self.detail_enabled("openIn") {
            blocks.push((
                "openIn",
                col().child(self.details_control(
                    DetailMenu::Files,
                    "folder-closed",
                    if cfg!(target_os = "macos") {
                        "Open in Finder"
                    } else {
                        "Open in Files"
                    }
                    .into(),
                    Some(Act::OpenFolder),
                    cx,
                )),
            ));
        }
        if self.detail_enabled("scripts") {
            blocks.push((
                "scripts",
                col().child(if let Some((name, _)) = self.scripts.first() {
                    self.details_control(
                        DetailMenu::Scripts,
                        local.first().map_or("play", ProjectAction::icon_name),
                        name.clone(),
                        Some(Act::Menu(Menu::ConfirmScript(0))),
                        cx,
                    )
                } else {
                    self.add_script_row(true, cx)
                }),
            ));
        }

        if repo && self.detail_enabled("branch") {
            blocks.push((
                "branch",
                col()
                    .child(self.details_control(
                        DetailMenu::Branch,
                        "git-branch",
                        self.draft_branch_label(thread),
                        None,
                        cx,
                    ))
                    .when_some(self.current_pull(), |block, p| {
                        let (glyph, color) = linked::indicator(p);
                        let url = p.url.clone();
                        let (status_icon, status_color) = match p.checks.as_str() {
                            "success" => ("circle-check", rgb(0x16a34a)),
                            "failure" => ("circle-x", rgb(0xef4444)),
                            _ => ("clock", rgb(0xd97706)),
                        };
                        let label = match p.state.as_str() {
                            "CLOSED" => "Closed",
                            "MERGED" => "Merged",
                            "UNKNOWN" => "",
                            _ if p.is_draft => "Draft",
                            _ if p.mergeable == "CONFLICTING" => "Conflicts",
                            _ if p.checks == "failure" => "Checks failed",
                            _ if p.checks == "pending" => "Checks pending",
                            _ => "Merge",
                        };
                        block.child(
                            row()
                                .id("detail-pr")
                                .relative()
                                .items_start()
                                .flex_none()
                                .when(state.keyboard.highlighted(Stop::Pull), |s| {
                                    s.child(self.detail_ring(0., false))
                                })
                                .rounded(px(8.))
                                .px(px(11.))
                                .py(px(6.))
                                .gap(px(10.))
                                .cursor_pointer()
                                .hover(move |s| s.bg(over))
                                .child(icon(glyph).mt(px(2.)).text_color(color))
                                .child(
                                    col()
                                        .flex_1()
                                        .min_w_0()
                                        .child(
                                            div()
                                                .line_height(px(18.))
                                                .line_clamp(2)
                                                .child(self.desktop_label(p.title.clone())),
                                        )
                                        .child(
                                            row()
                                                .h(px(20.))
                                                .gap(px(5.))
                                                .text_size(px(12.))
                                                .text_color(self.dim())
                                                .child(format!("#{}", p.number))
                                                .when(!p.checks.is_empty(), |s| {
                                                    s.child(
                                                        icon(status_icon)
                                                            .size(px(12.))
                                                            .text_color(status_color),
                                                    )
                                                })
                                                .child(spacer())
                                                .when(!label.is_empty(), |s| {
                                                    s.child(
                                                        div()
                                                            .rounded(px(6.))
                                                            .bg(over)
                                                            .px(px(7.))
                                                            .text_color(self.fg())
                                                            .child(label),
                                                    )
                                                }),
                                        ),
                                )
                                .on_click(cx.listener(move |this, _, w, cx| {
                                    this.detail_action(Act::OpenPull(url.clone()), w, cx)
                                })),
                        )
                    }),
            ));
        }
        if show_git && self.detail_enabled("gitActions") {
            let (icon, label) = state.git_success.as_ref().map_or_else(
                || (quick.icon(), quick.label().into()),
                |(label, _)| ("check", label.clone()),
            );
            blocks.push((
                "git",
                col().child(self.details_control(DetailMenu::Commit, icon, label, None, cx)),
            ));
        }
        if show_git && self.detail_enabled("changes") {
            let (comparison, added, removed, has_counts) = if let Some(s) = summary {
                let label = match s.base.as_deref() {
                    Some(base) if !base.is_empty() && s.ahead_of_default == Some(true) => {
                        format!("vs {base}")
                    }
                    _ => "Uncommitted".to_owned(),
                };
                (label, s.added, s.removed, true)
            } else if self.status.added > 0 || self.status.removed > 0 || self.status_loaded {
                (
                    "Uncommitted".to_owned(),
                    self.status.added,
                    self.status.removed,
                    true,
                )
            } else {
                (String::new(), 0, 0, false)
            };
            blocks.push((
                "changes",
                col().child(
                    row()
                        .id("details-changes")
                        .relative()
                        .when(state.keyboard.highlighted(Stop::Changes), |s| {
                            s.child(self.detail_ring(0., false))
                        })
                        .cursor_pointer()
                        .flex_none()
                        .h(px(32.))
                        .rounded(px(8.))
                        .px(px(11.))
                        .gap(px(6.))
                        .hover(move |s| s.bg(over))
                        .child(icon("file-diff").mr(px(4.)).text_color(self.dim()))
                        .child(self.desktop_label("Changes"))
                        .child(
                            div()
                                .font_weight(FontWeight::NORMAL)
                                .text_color(self.dim())
                                .min_w_0()
                                .truncate()
                                .child(self.desktop_label(comparison)),
                        )
                        .child(spacer())
                        .child(
                            row()
                                .flex_none()
                                .when(!has_counts, |s| s.hidden())
                                .font_family("monospace")
                                .text_size(px(12.))
                                .gap(px(8.))
                                .child(
                                    div()
                                        .text_color(if added == 0 {
                                            self.dim()
                                        } else {
                                            rgb(0x00d697)
                                        })
                                        .child(self.desktop_label(format!("+{added}"))),
                                )
                                .child(
                                    div()
                                        .text_color(if removed == 0 {
                                            self.dim()
                                        } else {
                                            rgb(0xff5353)
                                        })
                                        .child(self.desktop_label(format!("-{removed}"))),
                                ),
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.open_git_preview(cx))),
                ),
            ));
        } else if offers_git && !repo && self.status_loaded && self.detail_enabled("gitActions") {
            blocks.push((
                "git",
                col().child(
                    self.detail_item(
                        0,
                        "git-branch-plus",
                        "Initialize Git",
                        Some(Act::Work(WorkspaceAction::Init)),
                        cx,
                    )
                    .relative()
                    .when(state.keyboard.highlighted(Stop::Init), |s| {
                        s.child(self.detail_ring(0., false))
                    })
                    .h(px(32.))
                    .px(px(11.))
                    .gap(px(10.)),
                ),
            ));
        }

        if usage {
            blocks.push((
                "usage",
                col().child(
                    row()
                        .id("details-limits")
                        .relative()
                        .when(state.keyboard.highlighted(Stop::Usage), |s| {
                            s.child(self.detail_ring(0., false))
                        })
                        .h(px(24.))
                        .px(px(10.))
                        .rounded(px(8.))
                        .text_size(px(12.))
                        .text_color(self.dim())
                        .cursor_pointer()
                        .hover(move |s| s.bg(over))
                        .tooltip(|window, cx| Tooltip::new("Open usage").build(window, cx))
                        .child(div().font_weight(FontWeight::NORMAL).child("Limits"))
                        .child(spacer())
                        .child("Unavailable")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.detail_action(Act::Settings("Usage"), window, cx);
                        })),
                ),
            ));
        }
        if let Some(context) = context {
            blocks.push(("context", col().child(self.context_row(context))));
        }
        if let Some(load) = self.resource_rows() {
            blocks.push(("machineLoad", load));
        }
        if let Some(tasks) = self.agent_tasks_row(cx) {
            blocks.push(("tasks", tasks));
        }
        if let Some(automations) = self.automations_row(cx) {
            blocks.push(("automations", automations));
        }
        if let Some(links) = self.relationships_row(cx) {
            blocks.push(("relationships", links));
        }
        if let Some(servers) = self.server_rows() {
            blocks.push(("servers", servers));
        }

        let stops = self.detail_stops(&blocks);
        if blocks.is_empty() {
            card = card.child(
                row()
                    .id("details-choose")
                    .relative()
                    .when(state.keyboard.highlighted(Stop::Choose), |s| {
                        s.child(self.detail_ring(0., false))
                    })
                    .h(px(32.))
                    .px(px(11.))
                    .gap(px(10.))
                    .rounded(px(8.))
                    .cursor_pointer()
                    .hover(move |s| s.bg(over))
                    .child(icon("sliders-horizontal").text_color(self.dim()))
                    .child("Choose what to show")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.panel_state.details.visibility = Some(window.mouse_position());
                        cx.notify();
                    })),
            );
        } else {
            card = card.children(self.ordered_details(
                blocks,
                state.visibility.is_none()
                    && state.menu.is_none()
                    && self.area_focus.details.is_focused(window),
                cx,
            ));
        }
        let mut overlay = div().absolute().inset_0();
        if !inline || state.menu.is_some() {
            overlay = overlay.child(div().absolute().inset_0().occlude().on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    if this.panel_state.details.menu.take().is_none() {
                        this.panel_state.details = Default::default();
                    }
                    this.focus_composer(window, cx);
                    cx.stop_propagation();
                    cx.notify();
                }),
            ));
        }
        overlay = overlay.child(card.pb(px(10.)));
        if let Some(position) = state.visibility {
            overlay = overlay
                .child(div().absolute().inset_0().occlude().on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.panel_state.details.visibility = None;
                        cx.stop_propagation();
                        cx.notify();
                    }),
                ))
                .child(
                    deferred(
                        anchored()
                            .position(position + point(px(0.), px(4.)))
                            .anchor(if position.x + px(240.) > window.viewport_size().width {
                                Anchor::TopRight
                            } else {
                                Anchor::TopLeft
                            })
                            .snap_to_window_with_margin(px(8.))
                            .child(
                                self.detail_items(cx)
                                    .max_h(window.viewport_size().height - px(16.))
                                    .text_size(px(14.)),
                            ),
                    )
                    .priority(4),
                );
        }
        if let Some(menu) = state.menu {
            let bounds = state.anchors[menu as usize].get();
            overlay = overlay.child(
                deferred(
                    anchored()
                        .position(point(bounds.origin.x, bounds.bottom() + px(4.)))
                        .snap_to_window_with_margin(px(8.))
                        .child(self.details_menu_view(menu, &local, window, cx)),
                )
                .priority(3),
            );
        }
        if let Some(editor) = &state.editor {
            overlay = overlay.child(self.action_dialog(editor, window, cx));
        }
        if let Some(form) = &state.publish {
            overlay = overlay.child(self.publish_dialog(form, window, cx));
        }
        let keyboard = &mut self.panel_state.details.keyboard;
        // An initial keyboard open focuses the card without highlighting
        // a control. Tab moves from the first grip to the checkout, or to
        // the next grip on a started thread. Restore only an actual visit.
        keyboard.active = keyboard.active.filter(|s| stops.contains(s));
        keyboard.stops = stops;
        if let Some(id) = self.selected
            && let Some(stop) = keyboard.active
            && keyboard.stops.contains(&stop)
        {
            self.panel_state.last_detail_focus = Some(LastFocus(id, stop));
        }
        Some(overlay)
    }
}
