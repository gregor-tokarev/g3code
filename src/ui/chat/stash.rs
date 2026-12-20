use super::*;
use unicode_segmentation::UnicodeSegmentation;

#[derive(Default)]
pub(in crate::ui) struct StashDrawer {
    main_shelf: std::cell::OnceCell<FocusHandle>,
    pub(in crate::ui) open: Option<Id>,
    pub(in crate::ui) restoring: HashMap<u64, Id>,
    pub(in crate::ui) held: Option<Keystroke>,
    selected: Option<Id>,
    scroll: ScrollHandle,
    pulse: Option<(Id, Task<()>)>,
}

fn snippet(prompt: &api::Prompt, images: usize) -> String {
    let text = api::prompt_label(&prompt.text)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if text.is_empty() {
        let n = prompt.files.len();
        if n == 0 {
            return "(empty)".into();
        }
        let kind = if images == 0 {
            "file"
        } else if images == n {
            "image"
        } else {
            "attachment"
        };
        return format!("({n} {kind}{})", if n == 1 { "" } else { "s" });
    }
    let mut units = 0;
    for (offset, grapheme) in text.grapheme_indices(true) {
        units += grapheme.encode_utf16().count();
        if units > 90 {
            return format!("{}…", text[..offset].trim_end());
        }
    }
    text
}

impl Workspace {
    pub(super) fn main_shelf_focus(&self, cx: &App) -> &FocusHandle {
        self.stash_drawer
            .main_shelf
            .get_or_init(|| cx.focus_handle().tab_stop(false))
    }

    pub(in crate::ui) fn available_stash(&self) -> impl Iterator<Item = &api::StashedPrompt> {
        self.state
            .stash
            .iter()
            .filter(|entry| !self.queue.restoring(entry.prompt.id))
    }

    pub(in crate::ui) fn pulse_stash(&mut self, thread: Id, cx: &mut Context<Self>) {
        self.stash_drawer.pulse = Some((
            thread,
            cx.spawn(async move |weak, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(1200))
                    .await;
                let _ = weak.update(cx, |this, cx| {
                    this.stash_drawer.pulse = None;
                    cx.notify();
                });
            }),
        ));
    }

    pub(in crate::ui) fn toggle_stash(
        &mut self,
        id: Id,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.stash_drawer.open == Some(id) {
            self.stash_drawer.open = None;
        } else {
            self.stash_drawer.open = Some(id);
            self.completion = None;
            let first = self.available_stash().next().map(|e| e.prompt.id);
            self.stash_drawer.selected = first;
            self.stash_drawer.scroll = ScrollHandle::new();
        }
        if self.selected == Some(id) {
            self.focus_composer(window, cx);
        } else {
            self.focus_side(id, window, cx);
        }
        cx.notify();
    }

    pub(in crate::ui) fn restore_stash(
        &mut self,
        id: Id,
        key: Id,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let owner = self.queue_owner(id);
        let Some((_, _, input)) = self.reply_context(owner) else {
            return;
        };
        let input = input.clone();
        if self.queue_saving(id)
            || self.queue.restoring(key)
            || self.waiting_for_rewind(id, cx)
            || self.submissions.values().any(|s| s.0 == id)
            || self.stash_drawer.restoring.values().any(|v| *v == key)
        {
            return;
        }
        if self.questions.contains_key(&id) {
            self.toast = Some("Answer the pending question before restoring a prompt.".into());
            cx.notify();
            return;
        }
        let Some(entry) = self.state.stash.iter().find(|e| e.prompt.id == key) else {
            return;
        };
        let mut text = self.reply_prompt(owner, &input.read(cx).value());
        let mut files = self.attachments.get(&owner).cloned().unwrap_or_default();
        entry.prompt.append_to_draft(id, &mut text, &mut files);
        if files.len() > 100 {
            self.toast = Some("Restoring this prompt would exceed 100 attachments.".into());
            cx.notify();
            return;
        }
        if owner != id {
            self.queue.reserve_stash(id, key);
            self.stash_drawer.open = None;
            self.attachments.insert(owner, files);
            let body = self.load_reply(owner, text);
            input.update(cx, |input, cx| {
                let end = body.len();
                input.set_value(self.draft_content(body), window, cx);
                input.set_selected_range(end..end, cx);
                input.focus(window, cx);
            });
            if input == self.composer {
                self.sync_composer_text_state(cx);
            }
            self.draft_generation += 1;
            cx.notify();
            return;
        }
        // Flush preceding edits before the server compares the proposed
        // combined draft and takes the corresponding stash entry atomically.
        self.save_draft_for(id);
        let result = self
            .client
            .send(Request::RestoreStash(id, key, text.clone(), files.clone()));
        match result {
            Err(error) => self.toast = Some(error.to_string()),
            Ok(serial) => {
                self.stash_drawer.open = None;
                self.stash_drawer.restoring.insert(serial, key);
                self.attachments.insert(id, files);
                let body = self.load_reply(id, text.clone());
                input.update(cx, |input, cx| {
                    let end = body.len();
                    input.set_value(self.draft_content(body), window, cx);
                    input.set_selected_range(end..end, cx);
                    input.focus(window, cx);
                });
                if input == self.composer {
                    self.sync_composer_text_state(cx);
                }
                self.completion = None;
                self.draft_generation += 1;
                self.drafts.insert(
                    id,
                    LocalDraft {
                        text,
                        saving: Some(serial),
                    },
                );
            }
        }
        cx.notify();
    }

    fn stash_index(&self) -> usize {
        self.available_stash()
            .position(|e| Some(e.prompt.id) == self.stash_drawer.selected)
            .unwrap_or(0)
    }

    pub(in crate::ui) fn stash_key(
        &mut self,
        key: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(id) = self.stash_drawer.open else {
            return false;
        };
        if self.menu.is_some()
            || self.settings.is_some()
            || self.completion.is_some()
            || !self
                .reply_context(self.queue_owner(id))
                .is_some_and(|(_, _, input)| input.read(cx).focus_handle(cx).is_focused(window))
        {
            return false;
        }
        let mods = key.modifiers;
        let plain = !mods.modified();
        let index = self.stash_index();
        let entries = self
            .available_stash()
            .map(|entry| entry.prompt.id)
            .collect::<Vec<_>>();
        let count = entries.len();
        match key.key.as_str() {
            "escape" => self.stash_drawer.open = None,
            "up" | "down" if plain && count > 0 => {
                let delta = if key.key == "up" { count - 1 } else { 1 };
                let next = (index + delta) % count;
                self.stash_drawer.selected = Some(entries[next]);
                self.stash_drawer.scroll.scroll_to_item(next);
            }
            "enter" if plain && count > 0 => {
                self.stash_drawer.held = Some(key.clone());
                self.restore_stash(id, entries[index], window, cx)
            }
            "backspace"
                if (mods.control || mods.platform) && !mods.alt && !mods.shift && count > 0 =>
            {
                self.stash_drawer.held = Some(key.clone());
                self.request(Request::RemoveStash(entries[index]));
            }
            _ => return false,
        }
        true
    }

    pub(in crate::ui) fn composer_shelf(
        &self,
        thread: Id,
        width: f32,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let count = self.available_stash().count();
        let owner = self.queue_owner(thread);
        if count == 0 {
            return self.reply_bar(owner, 0., width, window, cx);
        }
        let compact = window.viewport_size().width < px(640.);
        let size = if compact { 28. } else { 24. };
        let badge = 2. * size + 48.;
        let height = size + 10.;
        let pulsing = self
            .stash_drawer
            .pulse
            .as_ref()
            .is_some_and(|(id, _)| *id == thread);
        let reply = self
            .reply_bar(owner, 0., width - badge - 4., window, cx)
            .map(|bar| bar.mr(px(22. + badge + 4.)));
        let background = self.backdrop.menu_background();
        let surface = if background.is_some() {
            self.composer_glass()
        } else {
            self.surface()
        };
        Some(
            col()
                .relative()
                .w_full()
                .min_w_0()
                .flex_none()
                .h(px(height))
                .children(reply)
                .child(
                    row()
                        .id(format!("stash-badge-{thread}"))
                        .absolute()
                        .right(px(22.))
                        .bottom_0()
                        .w(px(badge))
                        .h(px(height))
                        .aria_label(format!("Stashed prompts: {count}. Open stash."))
                        .cursor_pointer()
                        .px(px(3.))
                        .bg(surface)
                        .text_color(if pulsing { self.fg() } else { self.dim() })
                        .border_1()
                        .border_b_0()
                        .border_color(self.edge())
                        .rounded_t(px(16.))
                        .text_size(px(12.))
                        .line_height(px(16.))
                        .when(
                            self.stash_drawer.open == Some(thread) && self.completion.is_none(),
                            |s| s.invisible(),
                        )
                        .child(
                            row()
                                .id(format!("stash-row-{thread}"))
                                .w_full()
                                .h(px(size))
                                .gap(px(4.))
                                .rounded(px(12.))
                                .hover(|s| s.bg(self.fg().opacity(0.05)).text_color(self.fg()))
                                .child(
                                    row().w(px(size)).justify_center().child(
                                        icon("bookmark").size(px(12.)).text_color(self.dim()),
                                    ),
                                )
                                .child("Stash")
                                .child(
                                    row()
                                        .flex_1()
                                        .justify_center()
                                        .font_weight(weight())
                                        .text_color(if pulsing {
                                            self.scheme_color("accent", rgb(0x346bf1))
                                        } else {
                                            self.dim()
                                        })
                                        .child(count.to_string()),
                                ),
                        )
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.toggle_stash(thread, window, cx)
                        })),
                ),
        )
    }

    pub(in crate::ui) fn stashed_prompts(
        &self,
        thread: Id,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let compact = window.viewport_size().width < px(640.);
        let size = if compact { 28. } else { 24. };
        let count = self.available_stash().count();
        let current = self.stash_index();
        let symbol = |name| {
            row()
                .size(px(size))
                .flex_none()
                .justify_center()
                .child(icon(name).size(px(12.)).text_color(self.dim()))
        };
        let mut entries = col()
            .id("stashed-prompts")
            .max_h(px(384.).min(window.viewport_size().height * 0.4))
            .track_scroll(&self.stash_drawer.scroll)
            .overflow_y_scroll()
            .min_h_0()
            .gap(px(1.));
        if count == 0 {
            let mut message = "Nothing stashed yet.".to_owned();
            let binding = self.binding("composer.stash");
            if !binding.is_empty() {
                let key = shortcuts::label(binding);
                message.push_str(&format!(
                    " Press {key} with a prompt in the composer to stash it."
                ));
            }
            entries = entries.child(
                div()
                    .pl(px(size + 4.))
                    .min_h(px(20.))
                    .text_color(self.dim())
                    .child(message),
            );
        }
        for (i, entry) in self.available_stash().enumerate() {
            let prompt = &entry.prompt;
            let key = prompt.id;
            let images: Vec<_> = prompt
                .files
                .iter()
                .filter(|p| self.image_attachment(p))
                .collect();
            let files = prompt.files.len() - images.len();
            let label = snippet(prompt, images.len());
            let item = row()
                .id(format!("stash-{key}"))
                .h(px(size))
                .min_w_0()
                .flex_none()
                .aria_label(format!("Restore stashed prompt: {label}"))
                .rounded(px(5.))
                .gap(px(4.))
                .cursor_pointer()
                .when(i == current, |s| {
                    s.bg(if self.state.options.light {
                        self.over()
                    } else {
                        self.scheme_color("over", rgb(0x171717))
                    })
                })
                .child(symbol("file-text"))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_weight(FontWeight::NORMAL)
                        .text_color(self.fg().opacity(0.8))
                        .child(label),
                )
                .children(images.iter().take(3).enumerate().map(|(i, path)| {
                    img((**path).clone())
                        .size(px(16.))
                        .rounded(px(4.))
                        .object_fit(ObjectFit::Cover)
                        .when(i > 0, |s| s.ml(px(-10.)))
                }))
                .when(files > 0, |s| {
                    s.child(icon("file").size(px(12.))).child(files.to_string())
                })
                .when_some(entry.stashed_at.filter(|_| !compact), |s, at| {
                    s.child(self.relative_time(at))
                })
                .child(
                    self.button_base(
                        format!("stash-delete-{key}"),
                        Act::Request(Request::RemoveStash(key)),
                        cx,
                    )
                    .aria_label("Delete stashed prompt")
                    .hover(|s| s.bg(self.fg().opacity(0.05)))
                    .p_0()
                    .size(px(size))
                    .child(icon("x").size(px(12.))),
                )
                .on_mouse_move(cx.listener(move |this, _, _, cx| {
                    if this.stash_drawer.selected != Some(key) {
                        this.stash_drawer.selected = Some(key);
                        cx.notify();
                    }
                }))
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.restore_stash(thread, key, window, cx);
                }));
            entries = entries.child(item);
        }
        let background = self.backdrop.menu_background();
        let surface = if background.is_some() {
            self.composer_glass()
        } else {
            self.surface()
        };
        col()
            .id("stash-drawer")
            .absolute()
            .bottom(relative(1.))
            .left(px(22.))
            .right(px(22.))
            .min_w_0()
            .occlude()
            .text_color(self.dim())
            .text_size(px(12.))
            .line_height(px(16.))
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
                col()
                    .relative()
                    .min_w_0()
                    .p(px(3.))
                    .pb(px(4.))
                    .child(
                        row()
                            .id("stash-close")
                            .aria_label("Close stash")
                            .h(px(size))
                            .gap(px(4.))
                            .cursor_pointer()
                            .rounded(px(12.))
                            .hover(|s| s.bg(self.fg().opacity(0.05)))
                            .child(symbol("bookmark"))
                            .child("Stash")
                            .child(spacer())
                            .child(
                                row()
                                    .w(px(size))
                                    .justify_center()
                                    .font_weight(weight())
                                    .child(count.to_string()),
                            )
                            .child(symbol("chevron-down"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.toggle_stash(thread, window, cx)
                            })),
                    )
                    .child(entries),
            )
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.stash_drawer.open = None;
                cx.notify();
            }))
    }
}
