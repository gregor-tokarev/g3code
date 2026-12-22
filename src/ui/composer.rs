use super::*;
mod goal;
mod image;
mod mentions;
pub(super) use image::ImageRemoval;
mod attachments;
mod paste;
mod prediction;
pub(super) mod reference;
mod review;
pub(super) mod rich;
pub(super) mod skill;
pub(super) mod thread;
pub(super) use attachments::AttachmentTransfers;
pub(super) mod trigger;
pub(super) use paste::save_image;

fn fits_draft(before: &str, range: &std::ops::Range<usize>, replacement: &str) -> bool {
    const LIMIT: usize = api::MESSAGE_LIMIT;
    if before.len() - range.len() + replacement.len() <= LIMIT {
        return true;
    }
    before[..range.start]
        .encode_utf16()
        .chain(before[range.end..].encode_utf16())
        .chain(replacement.encode_utf16())
        .take(LIMIT + 1)
        .count()
        <= LIMIT
}

pub(super) struct Completion {
    owner: Id,
    range: std::ops::Range<usize>,
    rows: Vec<(String, String, Choice)>,
    cursor: usize,
    pub(super) prefix: char,
    scroll: ScrollHandle,
    hovered: bool,
    hide_scrollbar: Option<Task<()>>,
}

impl Completion {
    fn show_scrollbar(&mut self, cx: &mut Context<Workspace>) {
        self.hide_scrollbar = Some(cx.spawn(async move |view, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(550))
                .await;
            let _ = view.update(cx, |view, cx| {
                if let Some(menu) = &mut view.completion {
                    menu.hide_scrollbar = None;
                    cx.notify();
                }
            });
        }));
    }
}
enum Choice {
    Command(Act),
    Thread(ThreadReference),
    Machine(Id),
    Project(PathBuf),
    Model { driver: String, source: String },
    Path(PathBuf, bool),
}
pub(super) fn format_skill_label(skill: &SkillInfo) -> String {
    let label = skill.label.trim();
    if !label.is_empty() && label != skill.name {
        return label.to_owned();
    }
    let source = if label.is_empty() {
        skill.name.as_str()
    } else {
        label
    };
    source
        .split(|c: char| c.is_whitespace() || matches!(c, ':' | '_' | '-'))
        .filter(|segment| !segment.is_empty())
        .map(|segment| {
            let mut chars = segment.chars();
            match chars.next() {
                Some(first) => {
                    let mut word = first.to_uppercase().collect::<String>();
                    word.push_str(chars.as_str());
                    word
                }
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

impl Workspace {
    pub(super) fn formatted_skills(&self, owner: Option<Id>) -> Vec<SkillInfo> {
        self.skills_for(owner)
            .iter()
            .map(|skill| SkillInfo {
                label: format_skill_label(skill),
                ..skill.clone()
            })
            .collect()
    }

    pub(super) fn draft_content(&self, text: String) -> kit::component::input::InputContent {
        self.draft_content_for(self.selected, text, None)
    }

    pub(super) fn draft_content_for(
        &self,
        owner: Option<Id>,
        text: String,
        editing: Option<(&TextareaState, &str)>,
    ) -> kit::component::input::InputContent {
        use kit::component::input::{InlineToken, InputContent};
        let text = SharedString::from(text);
        let mut content = InputContent::new(text.clone());
        for (span, link) in api::message_links(&text) {
            let (id, label) = match link {
                MessageLink::Quote(quote) => (format!("citation:{}", span.start), quote.label()),
                MessageLink::Image(id, name) => (format!("image:{id}"), name),
                MessageLink::UnboundThread(id, title) => {
                    // Leave hand-typed URLs editable. A pasted or reopened URL
                    // lacks the binding that accompanies an actual drop.
                    if let Some((input, previous)) = editing
                        && !input.tokens().iter().any(|t| t.range() == span)
                        && (previous.contains(&text[span.clone()])
                            || text.len() == previous.len() + 1)
                    {
                        continue;
                    }
                    (format!("unbound-thread:{id}"), title)
                }
                MessageLink::Thread(reference, title) => (thread::token_id(reference), title),
                MessageLink::Machine(id, title) => (format!("machine:{id}"), title),
                MessageLink::Terminal(data) => (format!("terminal:{}", span.start), data.label()),
                MessageLink::Review(note) => (format!("review:{}", note.id), note.label()),
                MessageLink::Side(id) => {
                    let Some(thread) = self
                        .state
                        .threads
                        .iter()
                        .find(|t| t.id == id && t.side_chat && t.parent == self.selected)
                    else {
                        continue;
                    };
                    (
                        id.to_string(),
                        thread
                            .title
                            .split_whitespace()
                            .collect::<Vec<_>>()
                            .join(" "),
                    )
                }
            };
            let token = InlineToken::new(id, text[span.clone()].to_owned()).with_label(label);
            let Ok(updated) = content.with_token(span, token) else {
                return InputContent::new(text.clone());
            };
            content = updated;
        }
        let content = self.mention_tokens(content);
        let skills = self.formatted_skills(owner);
        skill::tokens(content, &skills, true)
    }

    pub(super) fn replace_draft(
        &mut self,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.composer.update(cx, |input, cx| {
            let end = text.len();
            input.set_value(self.draft_content(text), window, cx);
            input.set_selected_range(end..end, cx);
            input.focus(window, cx);
        });
        self.sync_composer_text_state(cx);
        self.completion = None;
        self.stash_drawer.open = None;
        self.edited_draft(cx);
        self.save_draft();
    }
    pub(in crate::ui) fn recallable_prompts(&self) -> Vec<(usize, &str)> {
        let mut entries: Vec<(usize, &str)> = Vec::new();
        for (i, m) in self
            .messages
            .iter()
            .rev()
            .filter(|m| matches!(m.role, api::Role::User) && m.resumed_from.is_none())
            .enumerate()
        {
            let trimmed = m.text.trim();
            if trimmed.is_empty() {
                continue;
            }
            if entries
                .last()
                .is_some_and(|(_, prev)| prev.trim() == trimmed)
            {
                continue;
            }
            entries.push((i + 1, m.text.as_str()));
        }
        entries
    }
    pub(super) fn recall(&mut self, older: bool, window: &mut Window, cx: &mut Context<Self>) {
        let prompts = self.recallable_prompts();
        let next = if older {
            if self.recall == 0 {
                prompts.first().copied()
            } else {
                prompts
                    .iter()
                    .find(|(raw, _)| *raw > self.recall)
                    .or_else(|| prompts.last())
                    .copied()
            }
        } else if self.recall == 0 {
            None
        } else {
            prompts
                .iter()
                .rev()
                .find(|(raw, _)| *raw < self.recall)
                .copied()
        };
        let (index, value) = match next {
            Some((raw, text)) => (raw, text.to_owned()),
            None => (0, String::new()),
        };
        self.recall = index;
        let value = if let Some(id) = self.selected {
            self.load_reply(id, value)
        } else {
            value
        };
        self.replace_draft(value, window, cx);
    }
    pub(super) fn stash(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = match self.panel {
            Some(Panel::Side(id)) if self.side_input_focused(window, cx) => id,
            _ => match self.selected {
                Some(id) => id,
                None => return,
            },
        };
        if self.waiting_for_attachments(self.queue_owner(id), cx) {
            return;
        }
        if self.queue.editing(id).is_some() {
            return self.save_queue_edit(id, true, window, cx);
        }
        if self.questions.contains_key(&id) {
            return self.toggle_stash(id, window, cx);
        }
        let Some((_, _, input)) = self.reply_context(id) else {
            return;
        };
        let text = input.read(cx).value().to_string();
        let files = self.attachments.get(&id).cloned().unwrap_or_default();
        if text.trim().is_empty() && files.is_empty() {
            let restore = self
                .available_stash()
                .take(2)
                .map(|p| p.prompt.id)
                .collect::<Vec<_>>();
            match restore.as_slice() {
                [key] => self.restore_stash(id, *key, window, cx),
                _ => self.toggle_stash(id, window, cx),
            }
        } else {
            self.stash_drawer.open = None;
            let prompt = api::Prompt {
                readable_threads: Vec::new(),
                agent_origin: false,
                id: Id::new_v4(),
                text: self.reply_prompt(id, &text),
                files,
                selection: self.side_selection(id).unwrap_or(&self.selection).clone(),
            };
            self.act(Act::Request(Request::Stash(id, prompt)), window, cx);
        }
    }
    pub(super) fn suggest(&mut self, changed: bool, cx: &mut Context<Self>) {
        let owner = if changed {
            self.selected
        } else {
            self.completion.as_ref().map(|list| list.owner)
        };
        if let Some(owner) = owner {
            self.suggest_for(owner, changed, cx);
        }
    }

    pub(super) fn completing(&self, id: Id) -> bool {
        self.completion
            .as_ref()
            .is_some_and(|list| list.owner == id)
    }

    pub(super) fn suggest_for(&mut self, owner: Id, changed: bool, cx: &mut Context<Self>) {
        // Typing in the composer dismisses the transient stash drawer so
        // subsequent keys (Enter, Ctrl+Backspace, Up/Down) belong to the editor.
        if changed
            && self
                .stash_drawer
                .open
                .is_some_and(|open| open == owner || self.queue_owner(open) == owner)
        {
            self.stash_drawer.open = None;
            cx.notify();
        }
        // A late skill or file listing must not reopen a menu dismissed with
        // Escape and consume the next Enter intended for the composer.
        let dismissed = self.completion_dismissed.take();
        let previous = self.completion.take();
        let thread_id = self.queue.thread(owner).unwrap_or(owner);
        let queued = thread_id != owner;
        let side = self.selected != Some(thread_id);
        // An ordinary slash draft can still be present behind an answer.
        // Its completion menu must not cover the question or intercept Enter.
        if !queued && self.answer_for(thread_id).is_some() {
            return;
        }
        // Suggestions are anchored above the editor, over the recovery actions.
        if self.status.missing && !side && !queued {
            return;
        }
        let Some((messages, _, editor)) = self.reply_context(owner) else {
            return;
        };
        let session_start = messages
            .iter()
            .rposition(|m| matches!(m.role, api::Role::Divider))
            .map_or(0, |pos| pos + 1);
        let has_compactable_history = messages[session_start..].iter().any(|m| {
            matches!(m.role, api::Role::User)
                && m.resumed_from.is_none()
                && !m.text.trim().eq_ignore_ascii_case("/compact")
        });
        let input = editor.read(cx);
        let selection = input.selected_range();
        let text = input.value();
        // A pending list may finish loading behind another overlay. Keep it
        // current while hidden, but don't start a new list in a modal editor.
        if changed && (self.menu.is_some() || self.settings.is_some()) {
            return;
        }
        let Some((prefix, start, query)) = trigger::at(&text, selection.start) else {
            return;
        };
        // A queue editor has no standalone thread commands of its own.
        if queued && !matches!(prefix, '$' | ':' | '/') {
            return;
        }
        let range = start..selection.start;
        if dismissed == Some((owner, prefix, start)) {
            self.completion_dismissed = dismissed;
            return;
        }
        // Moving the cursor can close or narrow the current suggestion, but
        // jumping to another word doesn't start a fresh menu.
        let same = previous.as_ref().is_some_and(|old| {
            old.owner == owner && old.prefix == prefix && old.range.start == start
        });
        if !selection.is_empty() || (!changed && !same) {
            return;
        }
        let needle = query.to_lowercase();
        if prefix == '@'
            && changed
            && !same
            && self.pending_paths.is_none()
            && let Some(id) = self.selected
        {
            match self
                .client
                .send(Request::Workspace(id, WorkspaceAction::MentionPaths))
            {
                Ok(serial) => self.pending_paths = Some(serial),
                Err(e) => self.toast = Some(e.to_string()),
            }
        }
        if prefix == '$'
            && input
                .tokens()
                .iter()
                .any(|s| s.range() == range && s.token().id().starts_with("skill:"))
        {
            return;
        }
        if !side && !queued {
            self.resolve_unsent_provider();
        }
        let Some(thread) = self.state.threads.iter().find(|t| t.id == thread_id) else {
            return;
        };
        let model = self
            .side_selection(owner)
            .unwrap_or_else(|| self.composer_selection())
            .clone();
        let ready = self.has_composer_model(thread, &model);
        let driver = self.driver_for(&model.provider);
        let codex = ready && driver == "Codex";
        let claude = ready && driver == "Claude";
        if ready && matches!(prefix, '$' | ':' | '/') && changed && !same {
            self.discover_skills(owner);
        }
        let Some(thread) = self.state.threads.iter().find(|t| t.id == thread_id) else {
            return;
        };
        let mut rows = Vec::new();
        if prefix == '/' && !queued {
            let standalone = ready
                && !thread.unsent
                && !self.questions.contains_key(&thread.id)
                && !self.replies.contains_key(&thread.id)
                && self.attachments.get(&thread.id).is_none_or(Vec::is_empty)
                && text[..range.start].trim().is_empty()
                && text[range.end..].trim().is_empty();
            let mut plan_mode = model.clone();
            plan_mode.plan = true;
            let mut default_mode = model.clone();
            default_mode.plan = false;
            for (label, help, action) in [
                (
                    "/model",
                    "Switch response model for this thread",
                    if side {
                        Act::SideControl(owner, Menu::Models)
                    } else {
                        Act::Menu(Menu::Models)
                    },
                ),
                (
                    "/plan",
                    "Switch this thread into plan mode",
                    Act::Choose(plan_mode),
                ),
                (
                    "/default",
                    "Switch this thread back to normal build mode",
                    Act::Choose(default_mode),
                ),
                (
                    "/side",
                    "Ask a side question in a new side chat",
                    Act::Insert("/side".into()),
                ),
                ("/btw", "Same as /side", Act::Insert("/btw".into())),
                (
                    "/clear",
                    "Start a fresh session. Earlier messages stay visible",
                    Act::Insert("/clear".into()),
                ),
                (
                    "/compact",
                    "Summarize the conversation and reduce context usage",
                    Act::Insert("/compact".into()),
                ),
                (
                    "/goal",
                    if claude {
                        "Set a goal — keep working until the condition is met"
                    } else {
                        "Set a goal Codex keeps working toward until it is done"
                    },
                    Act::Insert("/goal".into()),
                ),
                (
                    "/feedback",
                    "Send this thread and Codex logs to OpenAI",
                    Act::Insert("/feedback".into()),
                ),
                (
                    "/usage-limits",
                    "Show this provider's usage limits",
                    Act::Settings("Usage"),
                ),
            ] {
                if (matches!(label, "/model" | "/plan" | "/default")
                    || text[..range.start].trim().is_empty())
                    && match label {
                        "/model" => true,
                        "/plan" | "/default" => !side,
                        "/side" | "/btw" => {
                            standalone && !side && self.side_chat_unavailable().is_none()
                        }
                        "/clear" => standalone && !side,
                        "/compact" => {
                            standalone
                                && !thread.running
                                && has_compactable_history
                                && (codex
                                    || claude
                                    || ready && self.driver_for(&model.provider) == "Pi")
                        }
                        "/goal" => codex || claude,
                        "/feedback" => codex,
                        "/usage-limits" => ready,
                        _ => false,
                    }
                {
                    rows.push((label.into(), help.to_owned(), Choice::Command(action)));
                }
            }
        }
        if prefix == '/'
            && ready
            && text[..range.start].trim().is_empty()
            && let Some(provider) = self
                .state
                .providers
                .iter()
                .find(|p| p.name == model.provider)
        {
            for (name, help) in &provider.health.commands {
                let label = format!("/{name}");
                if rows.iter().any(|(old, _, _)| old == &label) {
                    continue;
                }
                rows.push((
                    label.clone(),
                    help.clone(),
                    Choice::Command(Act::Insert(label)),
                ));
            }
        }
        if prefix == '@' {
            rows = self.mention_choices(thread, &needle, cx);
        } else if prefix == '#' {
            for pull in &thread.linked_pulls {
                if format!("#{} {}", pull.number, pull.title)
                    .to_lowercase()
                    .contains(&needle)
                {
                    rows.push((
                        format!("#{}", pull.number),
                        pull.title.clone(),
                        Choice::Command(Act::Insert(format!("[#{}]({})", pull.number, pull.url))),
                    ));
                }
            }
        } else {
            let skills = if ready && (prefix != '/' || !self.state.options.hide_skills) {
                self.formatted_skills(Some(owner))
            } else {
                Vec::new()
            };
            skill::suggestions(&mut rows, &skills, prefix, &needle);
        }
        let mut cursor = 0;
        let mut scroll = ScrollHandle::new();
        let mut hovered = false;
        let mut hide_scrollbar = None;
        if !changed
            && let Some(old) = previous
            && old.owner == owner
            && old.prefix == prefix
            && old.range == range
        {
            cursor = old.cursor.min(rows.len().saturating_sub(1));
            scroll = old.scroll;
            hovered = old.hovered;
            hide_scrollbar = old.hide_scrollbar;
        }
        // Opening completion permanently closes any open stash drawer so
        // dismissing completion never pops the stash drawer back open.
        if self.stash_drawer.open.take().is_some() {
            cx.notify();
        }
        let list = Completion {
            owner,
            rows,
            range,
            cursor,
            prefix,
            scroll,
            hovered,
            hide_scrollbar,
        };
        self.completion = Some(list);
    }
    pub(super) fn completion_key(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let main = self.selected.map(|id| self.queue_owner(id));
        let Some(list) = self.completion.as_mut() else {
            return false;
        };
        let owner = list.owner;
        if main != Some(owner) && self.panel != Some(Panel::Side(owner)) {
            return false;
        }
        let len = list.rows.len();
        match key {
            "escape" => {
                self.completion_dismissed = Some((owner, list.prefix, list.range.start));
                self.completion = None;
            }
            _ if len == 0 => return false,
            "down" | "up" => {
                list.cursor = (list.cursor + if key == "down" { 1 } else { len - 1 }) % len;
                list.show_scrollbar(cx);
                if list.cursor == 0 {
                    list.scroll.set_offset(Point::default());
                } else if list.cursor == len - 1 {
                    list.scroll.scroll_to_bottom();
                } else {
                    list.scroll.scroll_to_item(list.cursor);
                }
            }
            "tab" | "enter" => {
                let index = list.cursor;
                self.complete(index, window, cx);
            }
            _ => return false,
        }
        cx.notify();
        true
    }
    pub(super) fn complete(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(list) = self.completion.take() else {
            return;
        };
        let Some((_, _, choice)) = list.rows.get(index) else {
            return;
        };
        let Some((_, _, editor)) = self.reply_context(list.owner) else {
            return;
        };
        let editor = editor.clone();
        let state = editor.read(cx);
        if state.selected_range() != (list.range.end..list.range.end)
            || !state.value().get(list.range.clone()).is_some_and(|s| {
                s.starts_with(list.prefix)
                    || list.prefix == '$'
                        && trigger::skill_symbols(s)
                            .next()
                            .is_some_and(|(start, _)| start == 0)
            })
        {
            return;
        }
        if self.selected.map(|id| self.queue_owner(id)) != Some(list.owner)
            && self.panel != Some(Panel::Side(list.owner))
        {
            return;
        }
        if list.prefix == ':' {
            if let Choice::Command(Act::Insert(value)) = choice
                && let Some(name) = value.strip_prefix('$')
            {
                self.expand_skill(list.owner, name, list.range, window, cx);
            }
            return;
        }
        let mut text = state.value().to_string();
        let mut value = match choice {
            Choice::Path(path, folder) => {
                self.insert_reference(list.owner, path, *folder, list.range, window, cx);
                return;
            }
            Choice::Thread(reference) => {
                let Some(owner) = self.reference_host(*reference, cx) else {
                    return;
                };
                let Some(target) = owner.state.threads.iter().find(|t| {
                    t.id == reference.thread && !t.unsent && t.section != Section::Archived
                }) else {
                    return;
                };
                thread::marker(
                    *reference,
                    &target.title,
                    rich::inside_code(&text, list.range.start),
                )
            }
            Choice::Machine(id) => {
                let Some(link) = self.reference_machine(*id) else {
                    return;
                };
                format!(
                    "[{}](g3-context://v1/environment/environment_{id})",
                    thread::title(&link.name)
                )
            }
            Choice::Model { source, .. } => source.clone(),
            Choice::Project(path) => reference::mention(path),
            Choice::Command(Act::Insert(value)) => value.clone(),
            Choice::Command(_) => String::new(),
        };
        if !value.is_empty() && !text[list.range.end..].starts_with(char::is_whitespace) {
            value.push(' ');
        }
        let end = list.range.start + value.len();
        text.replace_range(list.range, &value);
        editor.update(cx, |s, cx| {
            // Preserve the old caret in the undo record, not a selection of
            // the whole word. Typing after Undo should continue the query.
            s.replace_all(text.clone(), window, cx);
            s.set_selected_range(end..end, cx);
            let _ = s.set_tokens(self.draft_content_for(Some(list.owner), text, None), cx);
            s.focus(window, cx);
        });
        if editor == self.composer {
            self.sync_composer_text_state(cx);
        }
        if let Choice::Command(action) = choice
            && !matches!(action, Act::Insert(_))
        {
            self.act(action.clone(), window, cx);
        }
    }
    // A drawer is positioned against the actual editor surface, including
    // side chat and compact layouts. Drawing above the chat column lets it
    // extend over the title bar when there is little vertical room.
    pub(super) fn suggestions(&self, window: &Window, cx: &Context<Self>) -> Option<Div> {
        let list = self.completion.as_ref()?;
        if self.settings.is_some()
            || self.welcome
            || self.workflows.is_some()
            || self.inbox.is_some()
            || self.sidebar_drawer
            || self.media.is_some()
            || self.html_expanded.is_some()
        {
            return None;
        }
        let bounds = if self.selected.map(|id| self.queue_owner(id)) == Some(list.owner) {
            if self.current()?.section == Section::Archived || self.panel_maximized() {
                return None;
            }
            self.composer_bounds.get()
        } else if self.panel == Some(Panel::Side(list.owner)) {
            self.side_composer_bounds(list.owner)?
        } else {
            return None;
        };
        // The anchor covers the inside of the 1px composer border. The
        // drawer is inset 22px from the outside of that border.
        let inset = px(21.);
        let width = bounds.size.width - inset * 2.;
        if width <= px(0.) {
            return None;
        }
        let height = window.viewport_size().height;
        let compact = window.viewport_size().width < px(640.);
        let above = bounds.top() + px(17.);
        let available = (above - px(24.)).max(px(96.)).min(height);
        let bottom = height - above.max(available) + px(18.);
        let max_height = (available - px(17.)).min(px(288.));
        let mut menu = col()
            .id("composer-menu")
            .track_scroll(&list.scroll)
            .on_scroll(cx.listener(|this, _, _, cx| {
                if let Some(list) = &mut this.completion {
                    list.show_scrollbar(cx);
                    cx.notify();
                }
            }))
            .overflow_y_scroll()
            .p(px(8.))
            .max_h(max_height);
        if list.rows.is_empty() {
            menu = menu.child(
                div()
                    .h(px(42.))
                    .px(px(12.))
                    .pt(px(3.))
                    .text_size(px(12.))
                    .text_color(self.dim())
                    .child(match list.prefix {
                        '@' if self.pending_paths.is_some() => "Searching workspace files...",
                        '$' | ':'
                            if self.skills_pending(list.owner)
                                && self.skills_for(Some(list.owner)).is_empty() =>
                        {
                            "Searching workspace skills..."
                        }
                        '@' => "No matching files or folders.",
                        '/' => "No matching command.",
                        '#' if self.status.github.is_none()
                            && self.current().is_none_or(|t| t.linked_pulls.is_empty()) =>
                        {
                            "Pull requests are not available for this project."
                        }
                        '#' => "No matching pull requests.",
                        _ => "No skills found. Try / to browse provider commands.",
                    }),
            );
        }
        for (i, (label, hint, action)) in list.rows.iter().enumerate() {
            let mut item = self
                .button_base(format!("suggest-{i}"), Act::Complete(i), cx)
                .when(i == list.cursor, |s| s.bg(self.over().opacity(0.8)))
                .justify_start()
                .gap(px(8.))
                .text_size(px(12.))
                .line_height(px(16.))
                .rounded(px(8.))
                .min_h(px(if compact { 32. } else { 28. }))
                .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                .on_mouse_move(cx.listener(move |this, _, _, cx| {
                    if let Some(menu) = this.completion.as_mut()
                        && menu.cursor != i
                        && i < menu.rows.len()
                    {
                        menu.cursor = i;
                        cx.notify();
                    }
                }));
            if list.prefix == '@' {
                let glyph = match action {
                    Choice::Thread(_) => icon("messages-square")
                        .size(px(16.))
                        .text_color(self.dim())
                        .into_any_element(),
                    Choice::Machine(_) => icon("monitor")
                        .size(px(16.))
                        .text_color(self.dim())
                        .into_any_element(),
                    Choice::Model { driver, .. } => provider_icon(driver).into_any_element(),
                    Choice::Path(path, false) => {
                        panels::file_icon(path, 16., !self.state.options.light).into_any_element()
                    }
                    _ => icon("folder")
                        .size(px(16.))
                        .text_color(self.dim())
                        .into_any_element(),
                };
                item = item.child(glyph);
            }
            let title = if let Some(skill) = label.strip_prefix("/skill:") {
                row()
                    .child(div().text_color(self.dim()).child("/skill:"))
                    .child(div().min_w_0().truncate().child(skill.to_owned()))
            } else {
                row().child(div().min_w_0().truncate().child(label.clone()))
            };
            let mut contents = row()
                .min_w_0()
                .flex_1()
                .gap(px(8.))
                .child(
                    title
                        .min_w_0()
                        .max_w(relative(0.45))
                        .flex_none()
                        .overflow_hidden(),
                )
                .child(
                    div().flex_1().min_w_0().child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::NORMAL)
                            .text_color(self.dim())
                            .child(hint.clone()),
                    ),
                );
            if let Choice::Command(Act::Insert(name)) = action
                && let Some(skill) = name.strip_prefix('$')
            {
                let source = self
                    .skills_for(Some(list.owner))
                    .iter()
                    .find(|s| s.name == skill)
                    .map_or("Provider", |s| s.source.as_str());
                let glyph = match source {
                    "Repo" | "Project" => "folder",
                    "App" => "blocks",
                    "Personal" => "user-round",
                    "System" => "settings",
                    _ => "package",
                };
                let badge = if matches!(list.prefix, '$' | ':') {
                    format!("{source} Skill")
                } else {
                    source.to_owned()
                };
                item = item.h(px(if compact { 34. } else { 30. }));
                contents = contents.child(
                    row()
                        .flex_none()
                        .rounded(px(4.))
                        .bg(self.over())
                        .px(px(4.))
                        .h(px(if compact { 22. } else { 18. }))
                        .text_size(px(if compact { 14. } else { 12. }))
                        .gap(px(4.))
                        .child(
                            icon(glyph)
                                .size(px(if compact { 14. } else { 12. }))
                                .text_color(self.fg().opacity(0.8)),
                        )
                        .child(badge),
                );
            }
            menu = menu.child(item.child(contents));
        }
        let background = self.backdrop.menu_background();
        let surface = if background.is_some() {
            self.composer_glass()
        } else {
            self.surface()
        };
        let drawer = col()
            .absolute()
            .occlude()
            .left(bounds.left() + inset)
            .w(width)
            .bottom(bottom)
            .rounded_t(px(16.))
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded_t(px(16.))
                    .overflow_hidden()
                    .children(background)
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .bg(surface)
                            .rounded_t(px(16.))
                            .border_x_1()
                            .border_t_1()
                            .border_color(self.edge()),
                    ),
            )
            .child(
                div()
                    .id("composer-drawer")
                    .relative()
                    .min_h_0()
                    .hover_listener_mode(HoverListenerMode::InputModalityIndependent)
                    .on_hover(cx.listener(|this, inside: &bool, _, cx| {
                        if let Some(list) = &mut this.completion {
                            list.hovered = *inside;
                            if !inside {
                                list.show_scrollbar(cx);
                            }
                            cx.notify();
                        }
                    }))
                    .child(menu)
                    .child(settings::rounded_scroll_fade(
                        list.scroll.clone(),
                        self.surface(),
                        px(16.),
                    ))
                    .when(list.hovered || list.hide_scrollbar.is_some(), |s| {
                        // The track is inset from both rounded ends. Remove
                        // the same space from its content extent so the
                        // thumb spans the full range of actual scroll offsets.
                        let mut content = kit::base::ScrollbarHandle::content_size(&list.scroll);
                        content.height = (content.height - px(34.)).max(px(0.));
                        s.child(
                            div()
                                .absolute()
                                .top(px(16.))
                                .bottom(px(16.))
                                .right(px(1.))
                                .w(px(6.))
                                .child(
                                    settings::settings_scrollbar(&list.scroll)
                                        .scroll_size(content)
                                        .viewport_from_layout(),
                                ),
                        )
                    }),
            );
        Some(drawer)
    }
}
