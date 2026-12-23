use super::*;
use crate::ui::chat::picker_anchor;
use kit::component::tooltip::Tooltip;

type Anchor = std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>;

pub(super) struct SideChat {
    id: Id,
    input: Entity<TextareaState>,
    messages: Vec<Message>,
    scroll: ScrollHandle,
    composer: Anchor,
    model: Anchor,
    permissions: Anchor,
    model_focus: FocusHandle,
    permission_focus: FocusHandle,
    attach_focus: FocusHandle,
}

impl Workspace {
    pub(in crate::ui) fn side_tab_open(&self, id: Id) -> bool {
        self.panel_state.tabs.contains(&Panel::Side(id))
    }

    pub(in crate::ui) fn side_chat_unavailable(&self) -> Option<&'static str> {
        match self.current() {
            Some(t) if t.side_chat => Some("Side chats cannot start side chats."),
            Some(t) if t.section == Section::Archived => Some("Reopen the parent thread first."),
            Some(t) if !t.unsent => None,
            _ => Some("Side chats start after the first message."),
        }
    }

    pub(in crate::ui) fn side_origin(
        &self,
        thread: &api::Thread,
        width: f32,
        compact: bool,
        cx: &Context<Self>,
    ) -> Div {
        let Some(parent) = self
            .state
            .threads
            .iter()
            .find(|p| Some(p.id) == thread.parent)
        else {
            return div();
        };
        let main = self.selected == Some(thread.id);
        let agent = thread.delegation.is_some();
        let stack = !self.fits_prompt_line(
            &parent.title,
            width - 136. - if main { 20. } else { 0. },
            11.,
            "",
            cx,
        );
        let rule = || {
            div()
                .h(px(1.))
                .bg(self.edge().opacity(0.7))
                .flex_1()
                .when(stack, |s| s.invisible())
        };
        row()
            .w_full()
            .max_w(px(width))
            .flex_none()
            .h(px(
                if stack { 54. } else { 32. } + if main { 2. } else { 0. }
            ))
            .pb(px(if compact { 16. } else { 8. }))
            .gap(px(if main { 8. } else { 16. }))
            .text_size(px(11.))
            .text_color(self.dim())
            .child(rule())
            .child(
                row()
                    .id("side-origin")
                    .min_w_0()
                    .gap(px(if stack { 2. } else { 6. }))
                    .when(stack, |s| s.flex_col())
                    .when(main, |s| {
                        let id = parent.id;
                        let side_id = thread.id;
                        self.with_hint(
                            s.px(px(10.))
                                .py(px(2.))
                                .border_1()
                                .border_color(self.edge().opacity(0.7))
                                .rounded_full()
                                .cursor_pointer()
                                .tab_index(0)
                                .aria_label("Open parent thread")
                                .focus_visible(|s| s.shadow(self.inset_focus_ring(1.)))
                                .hover(|s| s.bg(self.over().opacity(0.45)).text_color(self.fg()))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    if this.selected == Some(side_id) {
                                        this.side_choices.insert(side_id, this.selection.clone());
                                        this.persist_side_selection(side_id);
                                    }
                                    this.act(Act::Open(id), window, cx);
                                })),
                            "side-origin",
                            "Open parent thread".into(),
                            false,
                            cx,
                        )
                    })
                    .child(
                        row()
                            .gap(px(6.))
                            .child(
                                icon(if agent { "bot" } else { "messages-square" }).size(px(12.)),
                            )
                            .child(if agent { "Subagent of" } else { "Context from" }),
                    )
                    .child(
                        div()
                            .truncate()
                            .opacity(0.7)
                            .child(format!("· {}", parent.title)),
                    ),
            )
            .child(rule())
    }

    pub(in crate::ui) fn thread_drop_owner(&self, at: Point<Pixels>) -> Option<Id> {
        self.desktop_drop_owner(at)
            .filter(|owner| !self.answer_drafts.contains_key(owner))
    }

    pub(in crate::ui) fn desktop_drop_owner(&self, at: Point<Pixels>) -> Option<Id> {
        if !self.loaded
            || self.welcome
            || self.settings.is_some()
            || self.workflows.is_some()
            || self.inbox.is_some()
            || self.media.is_some()
            || self.removing_image.is_some()
            || self.attachment_transfers.previewing()
            || self.html_expanded.is_some()
            || self.sidebar_drawer
            || self.menu.is_some()
        {
            return None;
        }
        if self.panel.is_some()
            && (self.panel_maximized() || self.panel_state.panel_bounds.get().contains(&at))
        {
            let Panel::Side(id) = self.panel? else {
                return None;
            };
            let side = self.panel_state.side.as_ref()?;
            return (side.id == id && side.composer.get().contains(&at)).then_some(id);
        }
        let t = self.current()?;
        (t.section != Section::Archived
            && !self.popouts.contains(t.id)
            && !self.queue_saving(t.id)
            && self.composer_bounds.get().contains(&at))
        .then(|| {
            self.answer_for(t.id)
                .unwrap_or_else(|| self.queue_owner(t.id))
        })
    }

    pub(in crate::ui) fn reply_context(
        &self,
        id: Id,
    ) -> Option<(&[Message], &ScrollHandle, &Entity<TextareaState>)> {
        if self.selected == Some(id) {
            return Some((&self.messages, &self.timeline, &self.composer));
        }
        if let Some(draft) = self.answer_drafts.get(&id) {
            return Some((&self.messages, &self.timeline, &draft.input));
        }
        if let Some(input) = self.queue.input(id) {
            return Some((&self.messages, &self.timeline, input));
        }
        let side = self.panel_state.side.as_ref().filter(|s| s.id == id)?;
        Some((&side.messages, &side.scroll, &side.input))
    }

    pub(in crate::ui) fn side_selection(&self, id: Id) -> Option<&Selection> {
        let thread = self
            .state
            .threads
            .iter()
            .find(|t| t.id == id && t.side_chat && t.parent == self.selected)?;
        Some(self.side_choices.get(&id).unwrap_or(&thread.selection))
    }

    fn persist_side_selection(&mut self, id: Id) {
        let Some(choice) = self.side_choices.get(&id).cloned() else {
            return;
        };
        let Some(thread) = self
            .state
            .threads
            .iter()
            .find(|t| t.id == id && t.side_chat)
        else {
            return;
        };
        if choice != thread.selection
            || self.model_history.restore(id, thread.selection.clone()) != choice
        {
            self.model_history.reseed(id, &choice, false);
        }
        if thread.unsent
            && (choice.permission != thread.selection.permission
                || self.model_history.draft_permission(id).is_some())
        {
            self.model_history
                .remember_permission(id, &choice.permission, true);
        }
    }

    fn restore_side_selection(&mut self, id: Id) {
        if self.side_choices.contains_key(&id) {
            return;
        }
        let Some(thread) = self
            .state
            .threads
            .iter()
            .find(|t| t.id == id && t.side_chat && t.parent == self.selected)
        else {
            return;
        };
        let mut restored = self.model_history.restore(id, thread.selection.clone());
        if thread.unsent
            && let Some(saved) = self.model_history.draft_permission(id)
        {
            restored.permission = saved.permission.clone();
        }
        restored.resolve_model(&self.state.providers);
        if restored != thread.selection {
            self.side_choices.insert(id, restored);
        }
    }

    pub(in crate::ui) fn side_composer_bounds(&self, id: Id) -> Option<Bounds<Pixels>> {
        self.panel_state
            .side
            .as_ref()
            .filter(|s| s.id == id)
            .map(|s| s.composer.get())
    }

    pub(in crate::ui) fn side_menu_bounds(&self, menu: Menu) -> Option<Bounds<Pixels>> {
        let id = self.model_picker.side?;
        let side = self.panel_state.side.as_ref().filter(|s| s.id == id)?;
        Some(match menu {
            Menu::Permissions => side.permissions.get(),
            Menu::Attachments => side.composer.get(),
            _ => side.model.get(),
        })
    }

    pub(in crate::ui) fn side_menu_trigger(&self, id: Id, menu: Menu) -> Option<&FocusHandle> {
        let side = self
            .panel_state
            .side
            .as_ref()
            .filter(|side| side.id == id && self.panel == Some(Panel::Side(id)))?;
        Some(match menu {
            Menu::Models => &side.model_focus,
            Menu::Permissions => &side.permission_focus,
            Menu::Attachments => &side.attach_focus,
            _ => return None,
        })
    }

    pub(in crate::ui) fn focus_side(
        &self,
        id: Id,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(side) = self
            .panel_state
            .side
            .as_ref()
            .filter(|s| s.id == id && self.panel == Some(Panel::Side(id)))
        else {
            return false;
        };
        side.input.update(cx, |s, cx| s.focus(window, cx));
        true
    }

    pub(in crate::ui) fn new_side_chat(&mut self, parent: Id) {
        self.new_side_chat_with_quote(parent, String::new())
    }

    pub(in crate::ui) fn new_side_chat_with_quote(&mut self, parent: Id, draft: String) {
        self.start_side_draft(parent, draft);
    }

    pub(in crate::ui) fn start_side_draft(&mut self, parent: Id, draft: String) -> Option<u64> {
        if self.selected != Some(parent) || self.panel_state.creating_side.is_some() {
            return None;
        }
        if let Some(reason) = self.side_chat_unavailable() {
            self.toast = Some(reason.into());
            return None;
        }
        let id = Id::new_v4();
        match self.client.send(Request::SideChat(
            parent,
            id,
            Some(self.selection.clone()),
            draft,
        )) {
            Ok(n) => {
                self.panel_state.creating_side = Some((n, id));
                Some(n)
            }
            Err(error) => {
                self.toast = Some(error.to_string());
                None
            }
        }
    }

    pub(in crate::ui) fn side_ready(
        &mut self,
        id: Id,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .panel_state
            .creating_side
            .take_if(|(_, key)| *key == id)
            .is_some()
        {
            self.show_side_chat(id, window, cx);
        }
    }

    pub(in crate::ui) fn show_side_chat(
        &mut self,
        id: Id,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mods = window.modifiers();
        self.open_side_at(id, mods.control || mods.platform, window, cx);
    }

    pub(in crate::ui) fn open_alternate_side(
        &mut self,
        id: Id,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_side_at(id, true, window, cx);
    }

    fn open_side_at(
        &mut self,
        id: Id,
        alternate: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let main = self.preference("side-chat-view", "Side panel") == "Main view";
        if main != alternate
            || !self
                .state
                .threads
                .iter()
                .any(|t| t.id == id && t.side_chat && t.parent == self.selected)
        {
            self.persist_side_selection(id);
            self.select(id, true, window, cx);
            return;
        }
        self.restore_side_selection(id);
        if self.terminal_in_panel() {
            self.leave_side_terminal();
        }
        self.panel = Some(Panel::Side(id));
        self.panel_state.popup = None;
        self.panel_state.details = Default::default();
        self.panel_state.request_focus = true;
        cx.notify();
    }

    pub(in crate::ui) fn reset_side_panel(&mut self) {
        if self
            .panel_state
            .side
            .as_ref()
            .is_some_and(|s| self.completing(s.id))
        {
            self.completion = None;
        }
        self.panel_state.creating_side = None;
        self.panel_state.side = None;
    }

    fn activate_neighbor_tab(&mut self, next: Option<(Panel, Option<PathBuf>)>) {
        let target = next.or_else(|| {
            self.panel_state
                .tabs
                .last()
                .copied()
                .map(|panel| (panel, None))
        });
        match target {
            Some((Panel::BrowserTab(browser_id), _)) => {
                self.panel_state.activate_browser(browser_id);
                self.panel = Some(Panel::Browser);
                self.panel_state.last = self.panel;
                self.panel_state.request_focus = true;
            }
            Some((Panel::TerminalTab(group), _)) => {
                let last = self.panel_state.terminal_members.get(&group);
                let console = self
                    .consoles
                    .iter()
                    .filter(|t| t.in_panel && Some(t.thread) == self.selected && t.group == group)
                    .max_by_key(|t| Some(&t.id) == last)
                    .map(|t| t.id);
                if let Some(console_id) = console {
                    if !self.terminal_in_panel() {
                        self.show_side_terminal();
                    }
                    self.console = Some(console_id);
                    self.panel_state.terminal_group = Some(group);
                    self.panel = Some(Panel::Terminal);
                    self.panel_state.last = self.panel;
                    self.panel_state.request_focus = true;
                } else {
                    self.panel = None;
                    self.panel_state.last = None;
                    self.panel_state.maximized = false;
                }
            }
            Some((panel, path)) => {
                if panel == Panel::Terminal && !self.terminal_in_panel() {
                    self.show_side_terminal();
                }
                self.panel = Some(panel);
                self.panel_state.last = self.panel;
                self.panel_state.request_focus = true;
                if panel == Panel::Files {
                    self.panel_state
                        .files
                        .show_folder(path.unwrap_or_default(), PathBuf::new());
                }
            }
            None => {
                self.panel = None;
                self.panel_state.last = None;
                self.panel_state.maximized = false;
            }
        }
    }

    // Moving a tab keeps its draft alive, including an empty side chat.
    // Leave the parent's other tabs available when the user navigates back.
    pub(in crate::ui::panels) fn move_side_to_main(
        &mut self,
        id: Id,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.side_selection(id).is_none() || !self.finish_quote(window, cx) {
            return;
        }
        self.persist_side_selection(id);
        let tab = Panel::Side(id);
        let active = self.panel == Some(tab);
        let next = {
            let mut tabs = self
                .panel_state
                .visible_tabs()
                .into_iter()
                .map(|(panel, path)| (panel, path.map(std::path::Path::to_path_buf)))
                .collect::<Vec<_>>();
            tabs.iter()
                .position(|(panel, _)| *panel == tab)
                .and_then(|index| {
                    tabs.remove(index);
                    tabs.get(index).or_else(|| tabs.last()).cloned()
                })
        };
        self.panel_state.tabs.retain(|panel| *panel != tab);
        self.panel_state
            .tab_order
            .retain(|(panel, _)| *panel != tab);
        if active {
            self.activate_neighbor_tab(next);
        }
        self.select(id, true, window, cx);
    }

    pub(in crate::ui) fn forget_side(&mut self, id: Id) {
        if self.completing(id) {
            self.completion = None;
        }
        self.side_choices.remove(&id);
        if self.model_picker.side == Some(id) {
            self.menu = None;
            self.model_picker.side = None;
        }
        let tab = Panel::Side(id);
        let active = self.panel == Some(tab);
        let next = {
            let mut tabs = self
                .panel_state
                .visible_tabs()
                .into_iter()
                .map(|(panel, path)| (panel, path.map(std::path::Path::to_path_buf)))
                .collect::<Vec<_>>();
            tabs.iter()
                .position(|(panel, _)| *panel == tab)
                .and_then(|index| {
                    tabs.remove(index);
                    tabs.get(index).or_else(|| tabs.last()).cloned()
                })
        };
        self.panel_state.tabs.retain(|t| *t != tab);
        self.panel_state.tab_order.retain(|(t, _)| *t != tab);
        if self.panel_state.side.as_ref().is_some_and(|s| s.id == id) {
            self.panel_state.side = None;
        }
        if active {
            self.activate_neighbor_tab(next);
        } else if self.panel_state.last == Some(tab) {
            self.panel_state.last = next
                .map(|(panel, _)| match panel {
                    Panel::BrowserTab(_) => Panel::Browser,
                    Panel::TerminalTab(_) => Panel::Terminal,
                    other => other,
                })
                .or_else(|| self.panel_state.tabs.last().copied());
        }
    }

    pub(super) fn close_side_chat(&mut self, id: Id, window: &mut Window, cx: &mut Context<Self>) {
        if self.completing(id) {
            self.completion = None;
        }
        if self.panel_state.side.as_ref().is_some_and(|s| s.id == id) {
            self.panel_state.side = None;
            self.focus_composer(window, cx);
        }
        if !self.drafts.contains_key(&id)
            && !self.submissions.values().any(|s| s.0 == id)
            && self
                .state
                .threads
                .iter()
                .any(|t| t.id == id && t.side_chat && t.unsent && t.draft.is_empty())
        {
            self.request(Request::Edit(id, Edit::CloseUnusedSideChat));
        }
    }

    pub(in crate::ui) fn side_title(&self, id: Id) -> String {
        let Some(t) = self.state.threads.iter().find(|t| t.id == id) else {
            return "Side chat".to_owned();
        };
        if t.side_chat
            && t.unsent
            && let Some(preview) = self
                .draft_preview(t)
                .map(|text| text.trim().to_owned())
                .filter(|text| !text.is_empty())
        {
            return preview;
        }
        Self::chat_title(t).to_owned()
    }

    pub(in crate::ui) fn chat_title(t: &api::Thread) -> &str {
        if t.side_chat && t.unsent {
            "Side chat"
        } else {
            &t.title
        }
    }

    pub(in crate::ui) fn receive_side(
        &mut self,
        serial: Option<u64>,
        event: &api::Event,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use api::Event as E;
        if let E::Thread(child) = event
            && child.delegation.is_some()
            && child.parent == self.selected
            && !self.finding_thread()
            && self.near_bottom()
        {
            self.timeline.scroll_to_bottom();
        }
        if matches!(event, E::Error(_))
            && self
                .panel_state
                .creating_side
                .is_some_and(|p| Some(p.0) == serial)
        {
            self.panel_state.creating_side = None;
        }
        let Some(side) = &mut self.panel_state.side else {
            return;
        };
        let id = side.id;
        let follow = side.scroll.max_offset().y + side.scroll.offset().y < px(60.);
        match event {
            E::Question(q) if q.thread == id && follow => side.scroll.scroll_to_bottom(),
            E::History(key, history) if *key == id => {
                side.messages.clone_from(history);
                side.scroll.scroll_to_bottom();
            }
            E::Message(m) if m.thread == id => {
                if let Some(old) = side.messages.iter_mut().find(|old| old.id == m.id) {
                    old.clone_from(m)
                } else {
                    side.messages.push(m.clone())
                }
                if follow || matches!(m.role, api::Role::User) {
                    side.scroll.scroll_to_bottom()
                }
            }
            E::Delta(key, mid, offset, text) if *key == id => {
                if let Some(m) = side.messages.iter_mut().find(|m| m.id == *mid)
                    && *offset <= m.text.len()
                {
                    if *offset == m.text.len() {
                        m.text.push_str(text);
                        if follow {
                            side.scroll.scroll_to_bottom()
                        }
                    }
                } else {
                    self.request(Request::History(id))
                }
            }
            E::Resync(_, _) => self.request(Request::History(id)),
            E::Rewound(key, _) if *key == id => {
                self.forget_side(id);
                if self.panel.is_none() {
                    self.focus_composer(window, cx);
                }
            }
            _ => {}
        }
    }

    pub(in crate::ui) fn restore_side_input(
        &self,
        id: Id,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(side) = self.panel_state.side.as_ref().filter(|s| s.id == id) {
            side.input.update(cx, |s, cx| {
                let end = text.len();
                s.set_value(self.draft_content_for(Some(id), text, None), window, cx);
                s.set_selected_range(end..end, cx);
            });
        }
    }

    pub(in crate::ui) fn side_prompt_multiline(&self, cx: &App) -> bool {
        self.panel_state
            .side
            .as_ref()
            .is_some_and(|s| s.input.read(cx).value().contains('\n'))
    }

    pub(in crate::ui) fn side_input_focused(&self, window: &Window, cx: &App) -> bool {
        self.menu.is_none()
            && self.settings.is_none()
            && self.panel_state.side.as_ref().is_some_and(|s| {
                self.panel == Some(Panel::Side(s.id))
                    && s.input.read(cx).focus_handle(cx).is_focused(window)
            })
    }

    pub(in crate::ui) fn send_side(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.panel_state.side.as_ref().map(|side| side.id)
            && self.waiting_for_attachments(id, cx)
        {
            return;
        }
        let Some(side) = &self.panel_state.side else {
            return;
        };
        let id = side.id;
        let Some(t) = self
            .state
            .threads
            .iter()
            .find(|t| t.id == id && t.parent == self.selected)
        else {
            return;
        };
        let text = side.input.read(cx).value().to_string();
        if self.disconnected {
            return;
        }
        if self.submissions.values().any(|s| s.0 == id) {
            if !text.trim().is_empty() || self.attachments.get(&id).is_some_and(|v| !v.is_empty()) {
                self.still_sending(cx);
            }
            return;
        }
        if t.delegation.is_none() && self.questions.contains_key(&id) {
            self.act(Act::Open(id), window, cx);
            return;
        }
        let files = self.attachments.get(&id).cloned().unwrap_or_default();
        if text.trim().is_empty() && files.is_empty() {
            // Enter in an empty composer must not stop work. The explicit
            // button handles interruption, just as in the main chat.
            return;
        }
        let trimmed = text.trim();
        let (cmd, _) = trimmed
            .split_once(char::is_whitespace)
            .unwrap_or((trimmed, ""));
        if matches!(cmd, "/side" | "/btw") {
            self.toast = Some("Side chats cannot start side chats.".into());
            cx.notify();
            return;
        }
        if trimmed == "/clear" {
            self.toast = Some("Side chats cannot be cleared with /clear.".into());
            cx.notify();
            return;
        }
        let Some(selection) = self.side_selection(id) else {
            return;
        };
        if !self.has_composer_model(t, selection) {
            self.act(Act::Settings("Providers"), window, cx);
            return;
        }
        let files = match self.prepare_image_attachments(files) {
            Ok(files) => files,
            Err(error) => {
                self.toast = Some(error);
                cx.notify();
                return;
            }
        };
        let text = self.reply_prompt(id, &text);
        let prompt = api::Prompt {
            readable_threads: self.readable_threads(id, cx),
            agent_origin: false,
            id: Id::new_v4(),
            text: text.clone(),
            files: files.clone(),
            selection: selection.clone(),
        };
        self.save_draft_for(id);
        match self.client.send(Request::SubmitDraft(id, prompt)) {
            Ok(serial) => {
                self.submissions
                    .insert(serial, (id, text, files, actions::AfterSend::Stay));
                self.replies.remove(&id);
                self.attachments.remove(&id);
                self.drafts.insert(
                    id,
                    LocalDraft {
                        text: String::new(),
                        saving: None,
                    },
                );
                self.draft_generation += 1;
                self.restore_side_input(id, String::new(), window, cx);
            }
            Err(e) => self.toast = Some(e.to_string()),
        }
        cx.notify();
    }

    pub(in crate::ui) fn save_side_draft(&mut self, id: Id, text: &str) {
        let text = self.reply_prompt(id, text);
        self.draft_generation += 1;
        self.drafts.insert(id, LocalDraft { text, saving: None });
        self.save_draft_for(id);
    }

    fn load_side_chat(&mut self, id: Id, window: &mut Window, cx: &mut Context<Self>) {
        self.restore_side_selection(id);
        let Some(t) = self.state.threads.iter().find(|t| t.id == id) else {
            return;
        };
        if !self.submissions.values().any(|s| s.0 == id) && !self.drafts.contains_key(&id) {
            self.attachments.insert(id, t.draft_files.clone());
        }
        let draft = self.drafts.get(&id).map_or(&t.draft, |d| &d.text).clone();
        if composer::trigger::has_symbol(&draft)
            && self.skills_for(Some(id)).is_empty()
            && self
                .side_selection(id)
                .is_some_and(|s| self.has_composer_model(t, s))
        {
            self.discover_skills(id);
        }
        let draft = self.load_reply(id, draft);
        let input = cx.new(|cx| TextareaState::new(window, cx).auto_grow(2, 8));
        composer::rich::observe(&input, window, cx);
        input.update(cx, |s, cx| {
            let end = draft.len();
            s.set_value(self.draft_content_for(Some(id), draft, None), window, cx);
            s.set_selected_range(end..end, cx);
        });
        cx.subscribe(&input, move |this, input, event: &InputEvent, cx| {
            if !matches!(event, InputEvent::Change)
                || !this
                    .panel_state
                    .side
                    .as_ref()
                    .is_some_and(|s| s.input == input)
            {
                return;
            }
            this.model_preview = None;
            this.skill_preview = None;
            this.suggest_for(id, true, cx);
            this.save_side_draft(id, &input.read(cx).value());
            cx.notify();
        })
        .detach();
        self.panel_state.side = Some(SideChat {
            id,
            input,
            messages: Vec::new(),
            scroll: ScrollHandle::new(),
            model: Default::default(),
            permissions: Default::default(),
            composer: Default::default(),
            model_focus: cx.focus_handle().tab_stop(true),
            permission_focus: cx.focus_handle().tab_stop(true),
            attach_focus: cx.focus_handle().tab_stop(true),
        });
        self.request(Request::History(id));
    }

    fn subagent_header(
        &self,
        thread: &api::Thread,
        task: &api::Delegation,
        width: f32,
        cx: &Context<Self>,
    ) -> Div {
        let id = thread.id;
        let (label, color) = self.subagent_state(thread);
        let control = |name: &'static str, title: &'static str| {
            row()
                .id(name)
                .aria_label(title)
                .tab_index(0)
                .size(px(24.))
                .flex_none()
                .rounded(px(6.))
                .justify_center()
                .cursor_pointer()
                .focus_visible(|s| s.shadow(self.inset_focus_ring(1.)))
                .text_color(self.dim())
                .hover(|s| s.bg(self.over()).text_color(self.fg()))
                .tooltip(move |w, cx| Tooltip::new(title).build(w, cx))
        };
        row()
            .h(px(36.))
            .flex_none()
            .pl(px(8.))
            .pr(px(6.))
            .gap(px(6.))
            .text_size(px(12.))
            .border_b_1()
            .border_color(self.edge().opacity(0.6))
            .when(self.panel_state.tabs.contains(&Panel::Agents), |s| {
                s.child(
                    control("agent-back", "Back to subagents")
                        .child(icon("arrow-left").size(px(14.)))
                        .on_click(
                            cx.listener(|this, _, w, cx| {
                                this.act(Act::Panel(Panel::Agents), w, cx)
                            }),
                        ),
                )
            })
            .child(self.subagent_avatar(&thread.selection, Some(color)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .font_weight(weight())
                    .truncate()
                    .child(self.side_title(id)),
            )
            .child(
                row()
                    .flex_none()
                    .gap(px(4.))
                    .text_size(px(11.))
                    .text_color(self.dim())
                    .child(
                        div()
                            .when(
                                thread.running || task.status == DelegationStatus::Failed,
                                |s| s.text_color(color),
                            )
                            .child(label),
                    )
                    .when(
                        width > 390.
                            && (!thread.running || task.status == DelegationStatus::Running),
                        |s| {
                            let time = task.completed_at.unwrap_or_else(api::now) - task.started_at;
                            s.child("·").child(chat::elapsed(time))
                        },
                    ),
            )
            .when(thread.running && task.remote.is_none(), |s| {
                s.child(
                    control("agent-stop", "Stop subagent")
                        .child(
                            div()
                                .size(px(12.))
                                .rounded(px(2.))
                                .bg(self.scheme_color("destructive", rgb(0xfb2c36))),
                        )
                        .on_click(
                            cx.listener(move |this, _, _, _| this.request(Request::Interrupt(id))),
                        ),
                )
            })
            .child(
                control("agent-main", "Open in main view")
                    .child(icon("arrow-up-right").size(px(14.)))
                    .on_click(cx.listener(move |this, _, w, cx| this.move_side_to_main(id, w, cx))),
            )
            .child(
                control("agent-close", "Close")
                    .child(icon("x").size(px(14.)))
                    .on_click(
                        cx.listener(move |this, _, w, cx| this.close_tab(Panel::Side(id), w, cx)),
                    ),
            )
    }

    pub(super) fn side_view(
        &mut self,
        id: Id,
        width: f32,
        focus: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        if self.panel_state.side.as_ref().is_none_or(|s| s.id != id) {
            self.load_side_chat(id, window, cx);
        }
        let Some(side) = self.panel_state.side.as_ref().filter(|s| s.id == id) else {
            return div();
        };
        let Some(t) = self.state.threads.iter().find(|t| t.id == id) else {
            return div();
        };
        let phone = window.viewport_size().width < px(640.);
        let remote = t.delegation.as_ref().and_then(|task| task.remote.as_ref());
        if focus && self.menu.is_none() && self.settings.is_none() {
            if phone || remote.is_some() {
                self.area_focus.conversation.focus(window, cx);
            } else {
                side.input.update(cx, |s, cx| s.focus(window, cx));
            }
        }
        let header = if let Some(task) = &t.delegation {
            self.subagent_header(t, task, width, cx)
        } else {
            let can_reference = !t.unsent;
            let title = self.side_title(id);
            let header_control = |name: &'static str, label: &'static str| {
                row()
                    .id(name)
                    .aria_label(label)
                    .tab_index(0)
                    .size(px(if phone { 28. } else { 24. }))
                    .flex_none()
                    .rounded(px(7.))
                    .justify_center()
                    .cursor_pointer()
                    .focus_visible(|s| s.shadow(self.inset_focus_ring(1.)))
                    .text_color(self.dim())
                    .hover(|s| s.bg(self.over()).text_color(self.fg()))
                    .tooltip(move |w, cx| Tooltip::new(label).build(w, cx))
            };
            row()
                .h(px(36.))
                .flex_none()
                .pl(px(12.))
                .pr(px(4.))
                .gap(px(4.))
                .text_size(px(12.))
                .border_b_1()
                .border_color(self.edge())
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .font_weight(weight())
                        .truncate()
                        .child(title),
                )
                .child(
                    row()
                        .id("side-add-to-chat")
                        .px(px(8.))
                        .when(phone, |s| s.text_size(px(14.)))
                        .h(px(if phone { 28. } else { 24. }))
                        .rounded(px(7.))
                        .font_weight(weight())
                        .hover(|s| s.bg(self.over()))
                        .when(can_reference, |s| s.cursor_pointer())
                        .when(!can_reference, |s| s.cursor_not_allowed())
                        .child(
                            div()
                                .when(!can_reference, |s| s.opacity(0.64))
                                .child("Add to chat"),
                        )
                        .map(|s| {
                            self.with_hint(
                                s,
                                "side-add-to-chat",
                                if can_reference {
                                    "Adds this side chat to the main thread's next message."
                                } else {
                                    "Available after the first message."
                                }
                                .into(),
                                false,
                                cx,
                            )
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if !can_reference || this.side_selection(id).is_none() {
                                return;
                            }
                            let draft = this.composer.read(cx).value();
                            if api::side_links(&draft).any(|(_, other)| other == id) {
                                this.focus_composer(window, cx);
                                return;
                            }
                            let space = if draft.is_empty() || draft.ends_with(char::is_whitespace)
                            {
                                ""
                            } else {
                                " "
                            };
                            this.replace_draft(
                                format!("{draft}{space}{} ", api::side_link(id)),
                                window,
                                cx,
                            );
                            this.panel_state.maximized = false;
                            cx.notify();
                        })),
                )
                .child(
                    header_control("side-main", "Open in main view")
                        .child(icon("arrow-up-right").size(px(14.)))
                        .on_click(cx.listener(move |this, _, w, cx| {
                            cx.stop_propagation();
                            this.move_side_to_main(id, w, cx);
                        })),
                )
                .child(
                    header_control("side-delete", "Delete side chat")
                        .child(icon("trash").size(px(14.)))
                        .on_click(cx.listener(move |this, _, w, cx| {
                            cx.stop_propagation();
                            this.activate(Act::Menu(Menu::ConfirmDelete(id)), w, cx);
                        })),
                )
                .child(
                    header_control("side-close", "Close side chat")
                        .child(icon("x").size(px(14.)))
                        .on_click(cx.listener(move |this, _, w, cx| {
                            cx.stop_propagation();
                            this.close_tab(Panel::Side(id), w, cx);
                        })),
                )
        };
        let inset: f32 = if phone {
            12.
        } else if width >= 420. {
            48.
        } else {
            16.
        };
        let max_width = match self.preference("chat-width", "Default") {
            "Narrow" => 608.,
            "Wide" => 1152.,
            "Full width" => width,
            _ => 736.,
        };
        let inset = inset.max((width - max_width) / 2.);
        let messages = self.message_timeline(
            t,
            inset,
            (width - 2. * inset).max(0.).min(max_width),
            window,
            Some((&side.messages, &side.scroll)),
            cx,
        );
        if let Some(remote) = remote {
            return col()
                .flex_1()
                .min_h_0()
                .child(header)
                .child(messages)
                .child(self.linked_task_notice(t, remote, cx));
        }
        let files = self.attachments.get(&id).map_or(&[][..], Vec::as_slice);
        let visible = self.visible_attachments(id, files, cx);
        let files = visible.as_ref();
        let value = side.input.read(cx).value();
        let empty = value.trim().is_empty() && files.is_empty();
        let picker = self.model_picker.side == Some(id);
        let expanded = side.composer.get().size.height >= px(100.);
        let keep_expanded = expanded
            && (side.model_focus.is_focused(window) || side.permission_focus.is_focused(window));
        let collapsed = match self.menu {
            Some(Menu::Permissions | Menu::Models) if picker => self.model_picker.resting,
            Some(Menu::Attachments) if picker => false,
            _ => {
                !side.input.read(cx).focus_handle(cx).is_focused(window)
                    && !side.attach_focus.is_focused(window)
                    && !keep_expanded
                    && !self
                        .area_focus
                        .side_attachments
                        .contains_focused(window, cx)
            }
        };
        let editing_quote = self.citations.edited_token_span(id);
        let resting = phone
            && collapsed
            && editing_quote.is_none()
            && !self.questions.contains_key(&id)
            && !value.contains('\n')
            && files.iter().all(|p| self.image_attachment(p))
            && self.fits_prompt_line(
                &composer::reference::compact(side.input.read(cx)),
                width - 2. * inset - 34.,
                14.,
                "",
                cx,
            );
        let selection = self.side_selection(id).unwrap_or(&t.selection);
        // A new side chat inherits a concrete choice even if its CLI has
        // disappeared. Keep the picker's unavailable badge just like the
        // parent. send_side still checks the provider before submission.
        let show_model =
            self.has_composer_model(t, selection) || self.retained_unavailable_choice(t, selection);
        let input = composer::rich::editor(&side.input, self.state.environment_id)
            .relative()
            .min_h(px(50.))
            .mx(px(-2.))
            .text_size(px(14.))
            .line_height(px(21.))
            .when(
                side.input.read(cx).value().is_empty() && files.is_empty(),
                |s| {
                    s.child(
                        div()
                            .absolute()
                            .top(px(8.))
                            .left(px(10.))
                            .right(px(10.))
                            .text_color(self.dim())
                            .child(if show_model {
                                "Ask anything. @ files, $ skills, / commands"
                            } else {
                                "Enable a provider in Settings to send a message"
                            }),
                    )
                },
            )
            .child(
                Self::chat_textarea(&side.input, true, cx)
                    .appearance(false)
                    .bordered(false)
                    .aria_label("Side chat message")
                    .on_paste({
                        let weak = cx.weak_entity();
                        move |item, window, cx| Self::paste_files(&weak, id, item, window, cx)
                    })
                    .token({
                        let input = side.input.downgrade();
                        let hovered_skill = self.hovered_skill(id);
                        let context = cx.weak_entity();
                        let images = self.image_paths(files);
                        let root = (!self.client.remote).then(|| t.cwd.clone());
                        move |token, _, cx| {
                            if token.token().id().starts_with("skill:") {
                                return composer::skill::chip(token, hovered_skill, cx);
                            }
                            composer::reference::chip(token, root.as_deref(), &context, id, cx)
                                .or_else(|| Self::thread_token(token, &context, cx))
                                .or_else(|| Self::image_token(token, &images, cx))
                                .or_else(|| Self::quote_token(token, editing_quote.as_ref(), cx))
                                .unwrap_or_else(|| composer::rich::span(token, input.clone(), cx))
                        }
                    })
                    .on_token_hover(
                        cx.listener(move |this, event, _, cx| this.hover_skill(id, event, cx)),
                    )
                    .on_token_click({
                        let input = side.input.downgrade();
                        let weak = cx.weak_entity();
                        move |token, window, cx| {
                            if weak
                                .update(cx, |this, cx| {
                                    if let Some(name) = token.token().id().strip_prefix("skill:") {
                                        this.skill_preview =
                                            Some((id, name.to_owned(), token.bounds()));
                                        cx.notify();
                                        return true;
                                    }
                                    this.open_reference(id, token, window, cx)
                                        || this.open_image_token(id, token.token().id(), window, cx)
                                        || this.open_quote_token(id, token, window, cx)
                                })
                                .unwrap_or(false)
                            {
                                return;
                            }
                            if let Some(input) = input.upgrade() {
                                composer::rich::edit(&input, token, window, cx);
                            }
                        }
                    })
                    .text_size(px(14.))
                    .line_height(px(21.))
                    .w_full(),
            );
        let model = self.composer_model_label(selection);
        let unavailable = self.unavailable_model(selection);
        let effort = if unavailable {
            "Unavailable".into()
        } else {
            self.effort_label(selection)
        };
        let controls_color = self.scheme_color(
            "control",
            rgb(if self.state.options.light {
                0x383838
            } else {
                0xc4c4c4
            }),
        );
        let control_width = width - inset * 2.;
        let permission = selection.permission.label();
        // The two labeled buttons share space with the paperclip,
        // send button, glyphs, padding and gaps. Drop the permission text first.
        let text_system = cx.text_system();
        let mut face = window.text_style().font();
        face.weight = weight();
        let font_id = text_system.resolve_font(&face);
        let label_width: f32 = model
            .chars()
            .chain(effort.chars())
            .chain(permission.chars())
            .map(|ch| {
                text_system
                    .advance(font_id, px(14.), ch)
                    .map_or(7., |size| unscale_px(size.width))
            })
            .sum();
        let permission_text = control_width >= label_width + if phone { 173. } else { 177. };
        let trigger = |button: Stateful<Div>, menu: Menu, handle: &FocusHandle| {
            button
                .track_focus(handle)
                .focus_visible(|s| s.shadow(self.inset_focus_ring(if phone { 2. } else { 1. })))
                .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                    let key = &event.keystroke;
                    if matches!(key.key.as_str(), "enter" | "space")
                        && key.modifiers == gpui::Modifiers::default()
                    {
                        window.prevent_default();
                        cx.stop_propagation();
                        this.activate(Act::SideControl(id, menu), window, cx);
                    }
                }))
        };
        let config = self
            .button("side-config", Act::SideControl(id, Menu::Models), cx)
            .map(|s| trigger(s, Menu::Models, &side.model_focus))
            .relative()
            .flex_shrink(1.)
            .min_w_0()
            .gap(px(6.))
            .text_color(controls_color)
            .when(resting, |s| {
                s.h(px(28.))
                    .gap(px(4.))
                    .font_weight(FontWeight::NORMAL)
                    .text_size(px(12.))
                    .text_color(self.dim())
            })
            .when(phone && !resting, |s| s.text_size(px(16.)))
            .when(picker && self.menu == Some(Menu::Models), |s| {
                s.bg(self.over())
            })
            .child(picker_anchor(
                &side.model,
                picker && self.menu == Some(Menu::Models),
            ))
            .child(self.provider_badge(&selection.provider, provider_icon(&selection.provider)))
            .when(control_width >= 235., |s| {
                s.child(div().min_w_0().truncate().child(model))
                    .when(unavailable, |s| {
                        s.child(self.unavailable_badge(window.viewport_size().width < px(640.)))
                    })
                    .when(!unavailable && !effort.is_empty(), |s| {
                        s.child(
                            div()
                                .flex_none()
                                .ml(px(-2.))
                                .text_color(self.dim())
                                .child(effort),
                        )
                    })
                    .when(!unavailable, |s| {
                        s.children(self.model_trait_icons(selection))
                    })
            })
            .aria_label("Choose model and reasoning effort");
        let (glyph, description) = Self::permission_mode(&selection.permission);
        let permission_tip = self.permission_tooltip(&selection.permission);
        let permissions = self
            .button(
                "side-permission",
                Act::SideControl(id, Menu::Permissions),
                cx,
            )
            .map(|s| trigger(s, Menu::Permissions, &side.permission_focus))
            .relative()
            .gap(px(6.))
            .text_color(controls_color)
            .when(picker && self.menu == Some(Menu::Permissions), |s| {
                s.bg(self.over())
            })
            .child(picker_anchor(
                &side.permissions,
                picker && self.menu == Some(Menu::Permissions),
            ))
            .child(
                icon(if control_width >= 310. {
                    glyph
                } else {
                    "ellipsis"
                })
                .size(px(16.))
                .text_color(self.dim()),
            )
            .when(!resting && permission_text, |s| s.child(permission))
            .aria_label("Permissions")
            .aria_description(description)
            .tooltip(move |w, cx| Tooltip::new(permission_tip.clone()).build(w, cx));
        let mut composer = col()
            .relative()
            .child(picker_anchor(&side.composer, self.completing(id)))
            .flex_none()
            .p(px(8.))
            .gap(px(4.))
            .rounded(px(16.))
            .bg(self.composer_glass())
            .border_1()
            .border_color(self.edge())
            .map(|s| self.thread_drop_surface(s, id));
        if !resting {
            composer = composer
                .children(self.upload_progress(id, cx))
                .children(self.attachment_row(id, files, phone, cx));
            if phone {
                composer = composer.pt(px(6.));
            }
        }
        let question = t.delegation.is_none() && self.questions.contains_key(&id);
        let stop = !question && t.has_live_provider() && empty;
        let submitting = self.submissions.values().any(|s| s.0 == id);
        let enabled = !self.disconnected
            && (!submitting || !empty)
            && (stop || !empty && show_model || self.questions.contains_key(&id));
        let size = px(if phone && !resting { 36. } else { 32. });
        let settings = row()
            .min_w_0()
            .flex_1()
            .justify_end()
            .when(resting, |s| {
                s.flex_none().justify_start().h(px(28.)).ml(px(7.))
            })
            .gap(px(2.))
            .when(show_model, |s| {
                s.child(config)
                    .when(self.show_permission_chip(t, selection), |s| {
                        s.child(permissions)
                    })
            })
            .when(!show_model, |s| {
                s.child(
                    self.button("side-providers", Act::Settings("Providers"), cx)
                        .min_w_0()
                        .flex_shrink(1.)
                        .child(icon("circle-alert"))
                        .child(div().min_w_0().truncate().child("Open provider settings")),
                )
            });
        let action = if question {
            "Open question"
        } else if stop && t.background_only {
            "Stop background work"
        } else if stop {
            "Stop"
        } else if t.running {
            "Queue"
        } else {
            "Submit message"
        };
        let send = row()
            .id("side-send")
            .aria_label(action)
            .flex_none()
            .size(size)
            .rounded_full()
            .justify_center()
            .text_color(rgb(0xffffff))
            .bg(if !enabled {
                rgb(if self.state.options.light {
                    0xe7e7e7
                } else {
                    0x2a2a2a
                })
            } else if stop {
                rgb(0xe33c44)
            } else {
                self.scheme_color("accent", rgb(0x346bf1))
            })
            .when(stop, |s| {
                s.child(div().size(px(8.)).rounded(px(1.)).bg(rgb(0xffffff)))
            })
            .when(!stop, |s| {
                s.child(
                    if question {
                        icon("arrow-up-right")
                    } else if t.running {
                        icon("list-plus")
                    } else {
                        send_arrow()
                    }
                    .text_color(if enabled {
                        rgb(0xffffff)
                    } else {
                        self.dim()
                    }),
                )
            })
            .when(enabled, |s| {
                s.cursor_pointer()
                    .hover(|s| s.opacity(0.85))
                    .on_click(cx.listener(move |this, _, w, cx| {
                        if stop {
                            this.request(Request::Interrupt(id));
                        } else {
                            this.send_side(w, cx);
                        }
                    }))
            })
            .map(|s| crate::ui::chat::action_hint(s, self.tr(action)));
        composer = if resting {
            let placeholder = value.trim().is_empty();
            let body = if !placeholder {
                value.as_ref()
            } else if show_model {
                "Ask anything..."
            } else {
                "Enable a provider in Settings"
            };
            composer
                .child(
                    self.resting_prompt(id, body, placeholder, files, cx)
                        .child(send),
                )
                .child(settings)
        } else {
            let controls = row()
                .h(size)
                .gap(px(8.))
                .min_w_0()
                .child(
                    self.button("side-attach", Act::SideControl(id, Menu::Attachments), cx)
                        .map(|s| trigger(s, Menu::Attachments, &side.attach_focus))
                        .size(px(if phone { 32. } else { 28. }))
                        .p_0()
                        .text_color(self.dim())
                        .child(icon("paperclip"))
                        .when(picker && self.menu == Some(Menu::Attachments), |s| {
                            s.bg(self.over())
                        })
                        .map(|s| {
                            self.with_hint(
                                s,
                                "side-attach",
                                "Attach files or a folder".into(),
                                true,
                                cx,
                            )
                        }),
                )
                .child(settings)
                .child(send);
            composer.child(input).child(controls)
        };
        col()
            .flex_1()
            .min_h_0()
            .relative()
            .child(header)
            .child(messages)
            .child(
                col()
                    .flex_none()
                    .mx(px(inset))
                    .mb(px(if phone { 16. } else { 20. }))
                    .children(self.composer_shelf(id, control_width, window, cx))
                    .child(
                        col()
                            .relative()
                            .flex_none()
                            .when(
                                !self.completing(id) && self.stash_drawer.open == Some(id),
                                |s| s.child(self.stashed_prompts(id, window, cx)),
                            )
                            .child(composer),
                    ),
            )
            .child(self.prompt_markers(&side.messages, &side.scroll, inset, true, cx))
            .children(self.setup_alert(Some(id), phone, cx))
    }
}
