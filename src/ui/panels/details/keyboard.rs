use super::*;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Stop {
    Grip(&'static str),
    Control(DetailMenu),
    Menu(DetailMenu),
    AddScript,
    Init,
    Pull,
    Changes,
    Usage,
    Tasks,
    Server(usize),
    ManageAutomations,
    RunAutomation(Id),
    ToggleAutomation(Id),
    Subagents,
    Relation(Id),
    Choose,
}

#[derive(Default)]
pub(super) struct Keyboard {
    pub stops: Vec<Stop>,
    pub active: Option<Stop>,
    pub moving_to: Option<&'static str>,
    pub visible: bool,
}

impl Keyboard {
    pub fn current(&self) -> Option<Stop> {
        self.active
            .filter(|s| self.stops.contains(s))
            .or_else(|| self.stops.first().copied())
    }

    pub fn highlighted(&self, stop: Stop) -> bool {
        self.visible && self.active == Some(stop)
    }
}

impl Workspace {
    // Walk only rendered blocks, in their saved order. The grip is a
    // separate focus target and the combined Git block has just one grip.
    pub(super) fn detail_stops(&self, blocks: &[(&'static str, Div)]) -> Vec<Stop> {
        use DetailMenu::*;
        use Stop::*;
        let has = |key| blocks.iter().any(|(id, _)| *id == key);
        let mut stops = Vec::new();
        for key in self.detail_order() {
            if !has(key) && !(key == "git" && has("changes")) {
                continue;
            }
            stops.push(Grip(key));
            match key {
                "environment" if self.detail_workspace_selectable() => {
                    stops.push(Control(Checkout))
                }
                "openIn" => stops.extend([Control(Files), Menu(Files)]),
                "scripts" if self.scripts.is_empty() => stops.push(AddScript),
                "scripts" => stops.extend([Control(Scripts), Menu(Scripts)]),
                "branch" => {
                    stops.push(Control(Branch));
                    if self.current_pull().is_some() {
                        stops.push(Pull);
                    }
                }
                "git" => {
                    if has("git") {
                        if self.status.branch.is_empty() {
                            stops.push(Init);
                        } else {
                            if self.git_blocked(self.quick_git()).is_none() {
                                stops.push(Control(Commit));
                            }
                            if self.git_menu_available() {
                                stops.push(Menu(Commit));
                            }
                        }
                    }
                    if has("changes") {
                        stops.push(Changes);
                    }
                }
                "usage" => stops.push(Usage),
                "tasks" => stops.push(Tasks),
                "servers" => {
                    let count = self.terminal_servers().len().min(4);
                    stops.extend((0..count).map(Server));
                }
                "automations" => {
                    if let Some(thread) = self.current()
                        && !thread.tasks.is_empty()
                    {
                        stops.push(ManageAutomations);
                        let now_ts = now();
                        for task in &thread.tasks {
                            let can_run = !self.disconnected
                                && thread.section != Section::Archived
                                && thread.active_turn != Some(task.prompt.id)
                                && !thread.has_live_provider()
                                && thread.queue.is_empty();
                            if can_run {
                                stops.push(RunAutomation(task.id));
                            }
                            let enabled = task.next.is_some();
                            let expired = !enabled
                                && matches!(task.schedule, Schedule::Once { .. })
                                && matches!(task.schedule.after(now_ts), Ok(None));
                            if !self.disconnected && !expired {
                                stops.push(ToggleAutomation(task.id));
                            }
                        }
                    }
                }
                "relationships" => {
                    let (subagents, relations) = self.detail_relationships();
                    if subagents {
                        stops.push(Subagents);
                    }
                    stops.extend(relations.into_iter().map(|(id, _)| Relation(id)));
                }
                _ => {}
            }
        }
        if stops.is_empty() {
            stops.push(Choose);
        }
        stops
    }

    pub(super) fn detail_keys(
        &mut self,
        k: &Keystroke,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if k.modifiers.platform || k.modifiers.control || k.modifiers.alt {
            return false;
        }
        let key = k.key.as_str();
        if let Some(menu) = self.panel_state.details.menu {
            return self.detail_menu_keys(menu, k, w, cx);
        }
        if self.panel_state.details.visibility.is_some() {
            return self.detail_visibility_keys(k, w, cx);
        }
        if !self.area_focus.details.is_focused(w) {
            return false;
        }
        let kb = &mut self.panel_state.details.keyboard;
        let Some(stop) = kb.current() else {
            return false;
        };
        if kb.active.is_none() && matches!(key, "space" | "enter") {
            return true;
        }
        if let Stop::Grip(from) = stop {
            let moving = kb.moving_to;
            match key {
                "space" | "enter" | "tab" if key != "tab" || moving.is_some() => {
                    if let Some(to) = kb.moving_to.take() {
                        self.move_detail(from, to);
                    } else {
                        kb.active = Some(stop);
                        kb.moving_to = Some(from);
                    }
                    cx.notify();
                    return true;
                }
                "up" | "down" if moving.is_some() => {
                    let grips: Vec<_> = kb
                        .stops
                        .iter()
                        .filter_map(|s| match s {
                            Stop::Grip(id) => Some(*id),
                            _ => None,
                        })
                        .collect();
                    let i = grips.iter().position(|&id| Some(id) == moving).unwrap_or(0);
                    let j = if key == "up" {
                        i.saturating_sub(1)
                    } else {
                        (i + 1).min(grips.len() - 1)
                    };
                    kb.moving_to = Some(grips[j]);
                    cx.notify();
                    return true;
                }
                "escape" if kb.moving_to.take().is_some() => {
                    cx.notify();
                    return true;
                }
                _ if moving.is_some() => return true,
                _ => {}
            }
        }
        if key == "tab" {
            let i = kb.stops.iter().position(|&s| s == stop).unwrap_or(0);
            let next = if k.modifiers.shift {
                i.checked_sub(1)
            } else {
                Some(i + 1)
            };
            if let Some(&next) = next.and_then(|i| kb.stops.get(i)) {
                kb.active = Some(next);
            } else if self.panel_state.inline {
                self.focus_area(!k.modifiers.shift, w, cx);
            } else if k.modifiers.shift {
                self.area_focus.navigation["square-menu"].focus(w, cx);
            } else {
                self.toggle_details();
                if self.panel.is_some() {
                    self.area_focus.panel.focus(w, cx);
                } else {
                    self.area_focus.navigation["panel-bottom"].focus(w, cx);
                }
            }
            cx.notify();
            return true;
        }
        if !matches!(key, "space" | "enter") {
            return false;
        }
        match stop {
            Stop::Control(DetailMenu::Files) => self.open_in_preferred_editor(w, cx),
            Stop::Control(DetailMenu::Scripts) => {
                self.detail_action(Act::Menu(Menu::ConfirmScript(0)), w, cx)
            }
            Stop::Control(DetailMenu::Commit) => self.run_git_control(self.quick_git(), w, cx),
            Stop::Control(menu) | Stop::Menu(menu) => {
                self.toggle_detail_menu(menu, w, cx);
                if menu != DetailMenu::Branch
                    && !(menu == DetailMenu::Checkout && self.current().is_some_and(|t| t.unsent))
                {
                    self.panel_state.details.menu_row =
                        self.detail_menu_indices(menu, cx).first().copied();
                }
            }
            Stop::AddScript => self.start_action(None, w, cx),
            Stop::Init => self.workspace(WorkspaceAction::Init),
            Stop::Pull => {
                if let Some(p) = self.current_pull() {
                    self.detail_action(Act::OpenPull(p.url.clone()), w, cx)
                }
            }
            Stop::Changes => self.open_git_preview(cx),
            Stop::Usage => self.detail_action(Act::Settings("Usage"), w, cx),
            Stop::Tasks => self.panel_state.details.tasks_expanded ^= true,
            Stop::Server(index) => {
                if let Some(url) = self.terminal_servers().into_iter().nth(index) {
                    if self.client.remote {
                        cx.write_to_clipboard(ClipboardItem::new_string(url));
                    } else {
                        cx.open_url(&url);
                    }
                }
            }
            Stop::ManageAutomations => {
                self.detail_action(Act::Settings("Scheduled tasks"), w, cx);
            }
            Stop::RunAutomation(id) => {
                if let Some(thread) = self.current()
                    && !self.disconnected
                    && thread.section != Section::Archived
                    && !thread.has_live_provider()
                    && thread.queue.is_empty()
                    && thread
                        .tasks
                        .iter()
                        .any(|t| t.id == id && thread.active_turn != Some(t.prompt.id))
                {
                    let thread_id = thread.id;
                    self.request(Request::Task(thread_id, TaskAction::Run(id)));
                }
            }
            Stop::ToggleAutomation(id) => {
                if let Some(thread) = self.current()
                    && !self.disconnected
                    && let Some(task) = thread.tasks.iter().find(|t| t.id == id)
                {
                    let enabled = task.next.is_some();
                    let expired = !enabled
                        && matches!(task.schedule, Schedule::Once { .. })
                        && matches!(task.schedule.after(now()), Ok(None));
                    if !expired {
                        let thread_id = thread.id;
                        self.request(Request::Task(thread_id, TaskAction::Pause(id, enabled)));
                    }
                }
            }
            Stop::Subagents => self.detail_action(Act::Panel(Panel::Agents), w, cx),
            Stop::Relation(id) => {
                let (_, relations) = self.detail_relationships();
                if let Some((_, side_or_agent)) = relations.into_iter().find(|(rid, _)| *rid == id)
                {
                    self.detail_action(
                        if side_or_agent {
                            Act::ShowSide(id)
                        } else {
                            Act::Open(id)
                        },
                        w,
                        cx,
                    );
                }
            }
            Stop::Choose => {
                self.panel_state.details.visibility = Some(w.mouse_position());
                self.panel_state.details.visibility_row = Some(0);
                self.panel_state.details.visibility_scroll = ScrollHandle::new();
                self.panel_state.details.visibility_typing = None;
            }
            Stop::Grip(_) => {}
        }
        cx.notify();
        true
    }

    fn detail_visibility_keys(
        &mut self,
        k: &Keystroke,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let key = k.key.as_str();
        if matches!(key, "escape" | "tab") {
            self.panel_state.details.visibility = None;
            self.panel_state.details.visibility_row = None;
            self.panel_state.details.visibility_typing = None;
            self.area_focus.details.focus(w, cx);
            cx.notify();
            return true;
        }
        let customized = self.details_is_customized();
        let count = VISIBILITY_ITEMS.len() + usize::from(customized);
        if count == 0 {
            return true;
        }
        if matches!(key, "up" | "down" | "home" | "end") {
            let current = self.panel_state.details.visibility_row;
            let next = match key {
                "home" => 0,
                "end" => count - 1,
                "up" => current.map_or(count - 1, |i| (i + count - 1) % count),
                _ => current.map_or(0, |i| (i + 1) % count),
            };
            self.panel_state.details.visibility_row = Some(next);
            self.panel_state.details.visibility_typing = None;
            let scroll_index = if next == 0 {
                0
            } else {
                next + 1 + usize::from(next == VISIBILITY_ITEMS.len())
            };
            self.panel_state
                .details
                .visibility_scroll
                .scroll_to_item(scroll_index);
            cx.notify();
            return true;
        }
        if matches!(key, "enter" | "space")
            && (key != "space"
                || !settings::TypedPrefix::accepts(
                    k,
                    self.panel_state.details.visibility_typing.as_ref(),
                ))
        {
            if let Some(index) = self.panel_state.details.visibility_row {
                if index < VISIBILITY_ITEMS.len() {
                    self.toggle_detail_visibility_item(VISIBILITY_ITEMS[index].0);
                } else if index == VISIBILITY_ITEMS.len() && customized {
                    self.toggle_detail_visibility_item("reset");
                    self.panel_state.details.visibility_row = Some(VISIBILITY_ITEMS.len() - 1);
                }
            } else {
                self.panel_state.details.visibility_row = Some(0);
            }
            cx.notify();
            return true;
        }
        if settings::TypedPrefix::accepts(k, self.panel_state.details.visibility_typing.as_ref()) {
            let mut labels: Vec<String> = VISIBILITY_ITEMS
                .iter()
                .map(|&(_, label, _)| label.to_owned())
                .collect();
            if customized {
                labels.push("Reset to default".to_owned());
            }
            let start = self
                .panel_state
                .details
                .visibility_row
                .map_or(0, |i| (i + 1) % labels.len());
            if let Some(found) = settings::TypedPrefix::find(
                &mut self.panel_state.details.visibility_typing,
                k,
                &labels,
                start,
            ) {
                self.panel_state.details.visibility_row = Some(found);
                let scroll_index = if found == 0 {
                    0
                } else {
                    found + 1 + usize::from(found == VISIBILITY_ITEMS.len())
                };
                self.panel_state
                    .details
                    .visibility_scroll
                    .scroll_to_item(scroll_index);
                cx.notify();
            }
            return true;
        }
        false
    }

    fn detail_menu_indices(&self, menu: DetailMenu, cx: &App) -> Vec<usize> {
        match menu {
            DetailMenu::Commit => self
                .git_choices()
                .into_iter()
                .enumerate()
                .filter_map(|(i, cmd)| self.git_blocked(cmd).is_none().then_some(i))
                .collect(),
            DetailMenu::Scripts => (0..=self.scripts.len()).collect(),
            DetailMenu::Files => (0..self.available_editors().len()).collect(),
            DetailMenu::Checkout => Vec::new(),
            DetailMenu::Branch => (0..self.branch_matches(cx).len()).collect(),
        }
    }

    fn detail_menu_keys(
        &mut self,
        menu: DetailMenu,
        k: &Keystroke,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let key = k.key.as_str();
        if menu == DetailMenu::Checkout {
            let rows = self.items_for(Menu::DraftWorkspace, cx);
            let labels = rows.iter().map(|i| i.title.as_str()).collect::<Vec<_>>();
            let index = self.panel_state.details.menu_row.unwrap_or_default();
            if let Some(next) = self.panel_state.details.navigation.next(k, index, &labels) {
                self.panel_state.details.menu_row = Some(next);
                cx.notify();
                return true;
            }
            if matches!(key, "space" | "enter") {
                if let Some(row) = rows.get(index) {
                    self.select_detail_ref(row.action.clone(), w, cx);
                }
                return true;
            }
        }
        if menu == DetailMenu::Branch
            && self
                .current()
                .is_some_and(|t| self.draft_worktree_plan(t).is_some())
        {
            let toggle = &self.area_focus.navigation["start-ref-toggle"];
            let focused = toggle.is_focused(w);
            match key {
                "tab" if focused && k.modifiers.shift => {
                    if let Some(refs) = &self.panel_state.details.refs {
                        refs.update(cx, |r, cx| r.focus(w, cx));
                    }
                    cx.notify();
                    return true;
                }
                "tab" if !focused && !k.modifiers.shift => {
                    toggle.focus(w, cx);
                    cx.notify();
                    return true;
                }
                "space" | "enter" if focused => {
                    self.toggle_start_from_remote();
                    return true;
                }
                "up" | "down" if focused => return true,
                _ => {}
            }
        }
        if matches!(key, "escape" | "tab") {
            self.panel_state.details.menu = None;
            self.panel_state.details.menu_row = None;
            self.area_focus.details.focus(w, cx);
            cx.notify();
            return true;
        }
        let branch = menu == DetailMenu::Branch;
        if !matches!(key, "up" | "down" | "enter")
            && (branch || !matches!(key, "space" | "home" | "end"))
        {
            return false;
        }
        let items = self.detail_menu_indices(menu, cx);
        if items.is_empty() {
            return true;
        }
        let pos = items
            .iter()
            .position(|i| Some(*i) == self.panel_state.details.menu_row);
        let len = items.len();
        if !matches!(key, "enter" | "space") {
            let next = match key {
                "up" => pos.map_or(len - 1, |i| (i + len - 1) % len),
                "down" => pos.map_or(0, |i| (i + 1) % len),
                "end" => len - 1,
                _ => 0,
            };
            self.panel_state.details.menu_row = Some(items[next]);
            self.panel_state
                .details
                .list_scroll
                .scroll_to_item(items[next]);
            cx.notify();
            return true;
        }
        let index = if branch && pos.is_none() {
            self.current()
                .and_then(|t| {
                    self.branch_matches(cx)
                        .iter()
                        .position(|i| i.title == self.draft_branch(t))
                })
                .unwrap_or(0)
        } else {
            items[pos.unwrap_or(0)]
        };
        self.panel_state.details.menu = None;
        self.area_focus.details.focus(w, cx);
        match menu {
            DetailMenu::Commit => self.run_git_control(self.git_choices()[index], w, cx),
            DetailMenu::Files => {
                if let Some(editor) = self.available_editors().get(index) {
                    self.open_in_editor(editor.id, w, cx);
                }
            }
            DetailMenu::Scripts if index == self.scripts.len() => self.start_action(None, w, cx),
            DetailMenu::Scripts => self.detail_action(Act::Menu(Menu::ConfirmScript(index)), w, cx),
            DetailMenu::Checkout => {}
            DetailMenu::Branch => {
                if let Some(item) = self.branch_matches(cx).into_iter().nth(index) {
                    self.select_detail_ref(item.action, w, cx);
                }
            }
        }
        cx.notify();
        true
    }
}

impl Workspace {
    pub(super) fn detail_ring(&self, right: f32, arrow: bool) -> Div {
        div()
            .absolute()
            .inset(px(2.))
            .right(px(right + 2.))
            .border_2()
            .rounded(px(6.))
            .when(arrow, |s| s.rounded_l_none())
            .when(right > 0., |s| s.rounded_r_none())
            .border_color(self.scheme_color("accent", rgb(0x3265f5)))
    }

    pub(in crate::ui) fn detail_keyboard_hint(&self, w: &Window) -> Option<&'static str> {
        let d = &self.panel_state.details;
        if !self.details_open()
            || (!w.last_input_was_keyboard() && self.panel_state.inline)
            || !self.area_focus.details.is_focused(w)
            || d.menu.is_some()
            || d.visibility.is_some()
            || self.hint.is_some()
        {
            return None;
        }
        use DetailMenu::*;
        match d.keyboard.current()? {
            Stop::Control(Files) => Some("details-open-in"),
            Stop::Menu(Files) => Some("Choose editor"),
            Stop::Control(Scripts) => Some("Run project script"),
            Stop::Menu(Scripts) => Some("Project scripts"),
            Stop::Control(Commit) => Some(self.quick_git().label()),
            Stop::Menu(Commit) => Some("Git action options"),
            Stop::AddScript => Some("Add project script"),
            _ => None,
        }
    }
}
