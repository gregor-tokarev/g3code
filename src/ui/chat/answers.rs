//! Agent questions temporarily take the place of the message editor. Their
//! text, choices and uploads are isolated from queued edits and normal drafts.
use super::*;

pub(in crate::ui) struct AnswerDraft {
    pub(in crate::ui) input: Entity<TextareaState>,
    pub(in crate::ui) sending: Option<u64>,
    thread: Id,
    choices: Vec<usize>,
    collapsed: bool,
}

impl Workspace {
    pub(super) fn extension_status(&self, t: &Thread, cx: &Context<Self>) -> Div {
        let id = t.id;
        let expanded = self.expanded_statuses.contains(&id);
        let summary = t
            .extension_statuses
            .values()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join(" · ");
        let header = row()
            .id("extension-status")
            .w_full()
            .min_w_0()
            .h(px(28.))
            .gap(px(6.))
            .cursor_pointer()
            .focusable()
            .tab_stop(true)
            .aria_expanded(expanded)
            .focus_visible(|s| s.shadow(self.inset_focus_ring(1.)))
            .child(
                icon(if expanded {
                    "chevron-down"
                } else {
                    "chevron-right"
                })
                .size(px(12.)),
            )
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .child(broadcast::label(format!("Pi · {summary}"), cx)),
            )
            .on_click(cx.listener(move |ws, _, _, cx| {
                if !ws.expanded_statuses.remove(&id) {
                    ws.expanded_statuses.insert(id);
                }
                cx.notify();
            }));
        let mut bar = col()
            .mx(px(12.))
            .px(px(10.))
            .bg(self.surface())
            .rounded_t(px(13.))
            .text_size(px(12.))
            .child(header);
        if expanded {
            let mut entries = col()
                .id("extension-statuses")
                .max_h(px(140.))
                .overflow_y_scroll()
                .gap(px(5.))
                .pb(px(6.));
            for (key, text) in &t.extension_statuses {
                entries = entries.child(
                    row()
                        .gap(px(8.))
                        .child(muted_label(broadcast::label(key.clone(), cx)))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(broadcast::label(text.clone(), cx)),
                        ),
                );
            }
            bar = bar.child(entries);
        }
        bar
    }
    pub(in crate::ui) fn open_question(
        &mut self,
        q: Question,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .questions
            .get(&q.thread)
            .is_some_and(|old| old.id != q.id)
        {
            self.forget_question(q.thread);
        }
        let thread = q.thread;
        let owner = q.id;
        let initial = q.form().map(|f| f.initial.clone());
        self.questions.insert(thread, q);
        let Some(initial) = initial else {
            return;
        };
        if self.answer_drafts.contains_key(&owner) {
            return;
        }
        let focused = self
            .queue_input()
            .read(cx)
            .focus_handle(cx)
            .is_focused(window);
        let input = cx.new(|cx| Self::composer_input(window, cx).default_value(initial));
        input.update(cx, |editor, cx| {
            let end = editor.value().len();
            editor.set_selected_range(end..end, cx);
        });
        cx.subscribe(&input, move |ws, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change)
                && let Some(draft) = ws.answer_drafts.get_mut(&owner)
            {
                draft.choices.clear();
                ws.draft_generation += 1;
                cx.notify();
            }
        })
        .detach();
        self.answer_drafts.insert(
            owner,
            AnswerDraft {
                thread,
                input,
                sending: None,
                choices: Vec::new(),
                collapsed: false,
            },
        );
        if self.selected == Some(thread)
            && self.is_foreground(cx)
            && self.settings.is_none()
            && self.menu.is_none()
        {
            self.completion = None;
            self.stash_drawer.open = None;
            if focused
                || window.focused(cx).is_none()
                || self.area_focus.conversation.is_focused(window)
                || self.focus.is_focused(window) && self.console.is_none()
            {
                self.focus_composer(window, cx);
            }
        }
    }

    pub(in crate::ui) fn forget_question(&mut self, thread: Id) {
        if let Some(q) = self.questions.remove(&thread) {
            self.answer_drafts.remove(&q.id);
            self.attachments.remove(&q.id);
        }
    }

    // Only ordinary form fields may become drafts. Approvals, private input,
    // unmodified editor prefills and selected options never leave the form.
    fn edited_answer(&self, q: &Question, cx: &App) -> Option<api::Prompt> {
        let form = q.form()?;
        let draft = self.answer_drafts.get(&q.id)?;
        let value = draft.input.read(cx).value();
        let text = if value.trim().is_empty() || form.initial == value.as_ref() {
            String::new()
        } else {
            value.to_string()
        };
        let files = self.attachments.get(&q.id).cloned().unwrap_or_default();
        (!text.is_empty() || !files.is_empty()).then(|| api::Prompt {
            text,
            files,
            ..Default::default()
        })
    }

    pub(in crate::ui) fn has_edited_answers(&self, cx: &App) -> bool {
        self.questions
            .values()
            .any(|q| self.edited_answer(q, cx).is_some())
    }

    pub(in crate::ui) fn has_edited_answer_for(&self, id: Id, cx: &App) -> bool {
        self.questions
            .get(&id)
            .is_some_and(|q| self.edited_answer(q, cx).is_some())
    }

    // A direct Thread reply or a resync can arrive before Answered. Recover
    // edits only when this particular turn was interrupted or failed.
    pub(in crate::ui) fn close_unanswered(
        &mut self,
        thread: &api::Thread,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = thread.id;
        let Some(q) = self.questions.get(&id) else {
            return;
        };
        let focused = self.answer_has_focus(q.id, window, cx);
        let answer = (thread.latest_turn == Some(q.turn)
            && (thread.running
                || thread.has_completed_run == Some(false)
                || thread.last_error == Some(true)))
        .then(|| self.edited_answer(q, cx))
        .flatten();
        self.forget_question(id);
        if let Some(answer) = answer
            && !self.merge_answer(thread, &answer, window, cx)
        {
            self.keep_failed_prompt(
                id,
                &answer.text,
                &answer.files,
                "The combined draft exceeds the message limit",
            );
        }
        if focused && self.selected == Some(id) && self.is_foreground(cx) {
            self.focus_composer(window, cx);
        }
    }

    pub(in crate::ui) fn save_answer_edits(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let answers: Vec<_> = self
            .questions
            .values()
            .filter_map(|q| Some((q.clone(), self.edited_answer(q, cx)?)))
            .collect();
        for (q, answer) in answers {
            if self.attachment_transfers.pending(q.id)
                || self
                    .answer_drafts
                    .get(&q.id)
                    .is_some_and(|d| d.sending.is_some())
                || self.submissions.values().any(|s| s.0 == q.thread)
            {
                self.toast =
                    Some("Wait for the current upload or send before saving answers.".into());
                return false;
            }
            let Some(t) = self
                .state
                .threads
                .iter()
                .find(|t| t.id == q.thread)
                .cloned()
            else {
                self.toast = Some(
                    "The conversation is unavailable. Copy your answer before quitting.".into(),
                );
                return false;
            };
            if !self.merge_answer(&t, &answer, window, cx) {
                self.toast = Some(
                    "The answer and draft exceed the message limit. Shorten one before quitting."
                        .into(),
                );
                return false;
            }
            // A failed save may leave the window open. Keep the live request
            // usable without adding these edits a second time on a later stop.
            self.forget_question(t.id);
            self.open_question(q, window, cx);
        }
        true
    }

    fn merge_answer(
        &mut self,
        thread: &api::Thread,
        answer: &api::Prompt,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let id = thread.id;
        // The regular draft belongs to the thread even when a queued
        // prompt is being edited, or a different thread is on screen.
        let mut text = self
            .drafts
            .get(&id)
            .map_or_else(|| thread.draft.clone(), |draft| draft.text.clone());
        let mut combined = self
            .attachments
            .get(&id)
            .unwrap_or(&thread.draft_files)
            .clone();
        answer.append_to_draft(id, &mut text, &mut combined);
        if combined.len() > 100 || !api::fits_message(&text) {
            return false;
        }
        self.attachments.insert(id, combined);
        let body = self.load_reply(id, text.clone());
        self.drafts.insert(id, LocalDraft { text, saving: None });
        self.draft_generation += 1;
        if self.selected == Some(id) {
            self.composer.update(cx, |input, cx| {
                let end = body.len();
                input.set_value(self.draft_content(body), window, cx);
                input.set_selected_range(end..end, cx);
            });
            self.sync_composer_text_state(cx);
        } else {
            self.restore_side_input(id, body, window, cx);
        }
        self.save_draft_for(id);
        true
    }

    pub(in crate::ui) fn receive_answer(&mut self, serial: Option<u64>, event: &api::Event) {
        if matches!(event, api::Event::Error(_) | api::Event::Disconnected(_)) {
            for draft in self.answer_drafts.values_mut() {
                if serial == draft.sending || matches!(event, api::Event::Disconnected(_)) {
                    draft.sending = None;
                }
            }
        }
    }

    pub(in crate::ui) fn answer_for(&self, thread: Id) -> Option<Id> {
        let id = self.questions.get(&thread)?.id;
        self.answer_drafts.contains_key(&id).then_some(id)
    }

    pub(in crate::ui) fn draft_thread(&self, owner: Id) -> Id {
        self.answer_drafts
            .get(&owner)
            .map(|d| d.thread)
            .or_else(|| self.queue.thread(owner))
            .unwrap_or(owner)
    }

    pub(in crate::ui) fn file_limit_for(&self, owner: Id) -> usize {
        self.answer_drafts.get(&owner).map_or(100, |d| {
            self.questions
                .get(&d.thread)
                .filter(|q| q.id == owner)
                .map_or(0, Question::attachment_limit)
        })
    }

    pub(in crate::ui) fn can_attach_answer(&self, owner: Id) -> bool {
        self.answer_drafts
            .get(&owner)
            .is_some_and(|d| d.sending.is_none())
            && self.can_upload_files()
            && self.file_limit_for(owner) > self.attachments.get(&owner).map_or(0, Vec::len)
    }

    pub(in crate::ui) fn answer_has_focus(&self, owner: Id, window: &Window, cx: &App) -> bool {
        self.answer_drafts
            .get(&owner)
            .is_some_and(|d| d.input.read(cx).focus_handle(cx).is_focused(window))
    }

    fn select_answer(
        &mut self,
        owner: Id,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(draft) = self.answer_drafts.get_mut(&owner) else {
            return;
        };
        if draft.sending.is_some() {
            return;
        }
        let Some(form) = self.questions.get(&draft.thread).and_then(Question::form) else {
            return;
        };
        let multiple = form.multiple;
        if let Some(pos) = draft.choices.iter().position(|i| *i == index) {
            draft.choices.remove(pos);
        } else {
            if !multiple {
                draft.choices.clear();
            }
            draft.choices.push(index);
            if !draft.input.read(cx).value().is_empty() {
                draft.input.update(cx, |s, cx| s.set_value("", window, cx));
            }
        }
        draft.input.update(cx, |s, cx| s.focus(window, cx));
        if !multiple && !draft.choices.is_empty() {
            cx.spawn(async move |weak, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(200))
                    .await;
                let _ = weak.update(cx, |ws, cx| {
                    if ws.menu.is_none()
                        && ws.settings.is_none()
                        && ws.is_foreground(cx)
                        && ws.answer_drafts.get(&owner).is_some_and(|d| {
                            d.choices.as_slice() == [index]
                                && d.input.read(cx).value().trim().is_empty()
                        })
                    {
                        ws.submit_answer(owner, cx);
                    }
                });
            })
            .detach();
        }
        cx.notify();
    }

    fn submit_answer(&mut self, owner: Id, cx: &mut Context<Self>) {
        if self.waiting_for_attachments(owner, cx) || !self.writable_host() {
            return;
        }
        let Some(draft) = self.answer_drafts.get(&owner) else {
            return;
        };
        let thread = draft.thread;
        if draft.sending.is_some()
            || self.selected != Some(thread)
            || self.answer_for(thread) != Some(owner)
        {
            return;
        }
        let q = &self.questions[&thread];
        let files = self.attachments.get(&owner).map_or(&[][..], Vec::as_slice);
        let custom = draft.input.read(cx).value();
        let text = if custom.trim().is_empty() {
            draft
                .choices
                .iter()
                .filter_map(|i| q.choices.get(*i).map(String::as_str))
                .collect::<Vec<_>>()
                .join(", ")
        } else {
            custom.to_string()
        };
        if text.is_empty() && files.is_empty() && !(!draft.choices.is_empty() && q.allows_empty()) {
            return;
        }
        let request = if files.is_empty() {
            Request::Answer(thread, owner, text)
        } else {
            let Some(files) = files
                .iter()
                .map(|p| StagedFile::from_path(p))
                .collect::<Option<Vec<_>>>()
            else {
                self.temporary_notice(
                    "An answer file is no longer available. Attach it again.".into(),
                    cx,
                );
                return;
            };
            Request::AnswerWithFiles {
                thread,
                question: owner,
                text,
                files,
            }
        };
        match self.client.send(request) {
            Ok(serial) => self.answer_drafts.get_mut(&owner).unwrap().sending = Some(serial),
            Err(error) => self.toast = Some(error.to_string()),
        }
        cx.notify();
    }

    pub(in crate::ui) fn answer_key(
        &mut self,
        key: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(owner) = self.selected.and_then(|t| self.answer_for(t)) else {
            return false;
        };
        if self.menu.is_some()
            || self.settings.is_some()
            || self.welcome
            || self.attachment_transfers.previewing()
            || !self.answer_has_focus(owner, window, cx)
        {
            return false;
        }
        let draft = &self.answer_drafts[&owner];
        if draft.input.read(cx).is_composing() {
            return false;
        }
        if !draft.collapsed
            && key.modifiers.alt
            && !key.modifiers.platform
            && !key.modifiers.control
            && !key.modifiers.shift
            && let Ok(index @ 1..=9) = key.key.parse::<usize>()
        {
            let q = &self.questions[&draft.thread];
            if index <= q.choices.len() + usize::from(q.allows_empty()) {
                self.select_answer(owner, index - 1, window, cx);
                return true;
            }
        }
        if key.key == "enter"
            && !key.modifiers.shift
            && !key.modifiers.alt
            && (!self.send_requires_modifier(window, cx)
                || key.modifiers.platform
                || key.modifiers.control)
        {
            self.submit_answer(owner, cx);
            return true;
        }
        false
    }

    pub(super) fn answer_composer(
        &self,
        thread: &api::Thread,
        available: f32,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let q = self.questions.get(&thread.id)?;
        let owner = q.id;
        let draft = self.answer_drafts.get(&owner)?;
        let files = self.attachments.get(&owner).map_or(&[][..], Vec::as_slice);
        let busy = draft.sending.is_some() || self.attachment_transfers.pending(owner);
        let empty = draft.input.read(cx).value().trim().is_empty();
        let writable = self.writable_host();
        let ready = !busy && writable && (!empty || !files.is_empty() || !draft.choices.is_empty());
        let narrow = available < 490.;
        let mut options = col()
            .id(format!("answer-options-{owner}"))
            .overflow_y_scroll()
            .max_h(px(175.))
            .gap(px(3.));
        if !draft.collapsed {
            let labels = q
                .choices
                .iter()
                .map(String::as_str)
                .chain(q.allows_empty().then_some("Submit empty value"));
            for (i, label) in labels.enumerate() {
                let selected = draft.choices.contains(&i);
                let form = q.form()?;
                let detail = form
                    .descriptions
                    .get(i)
                    .filter(|s| !s.is_empty() && *s != label);
                let symbol = match (form.multiple, selected) {
                    (true, true) => "square-check",
                    (true, false) => "square",
                    (false, true) => "circle-check",
                    (false, false) => "circle",
                };
                options = options.child(
                    row()
                        .id(format!("answer-{owner}-{i}"))
                        .focusable()
                        .tab_stop(true)
                        .cursor_pointer()
                        .rounded(px(7.))
                        .gap(px(7.))
                        .px(px(7.))
                        .py(px(6.))
                        .hover(|s| s.bg(self.over()))
                        .focus_visible(|s| s.shadow(self.inset_focus_ring(1.)))
                        .child(icon(symbol).size(px(16.)).text_color(if selected {
                            self.fg()
                        } else {
                            self.dim()
                        }))
                        .child(
                            col()
                                .flex_1()
                                .min_w_0()
                                .child(broadcast::label(label.to_string(), cx))
                                .when_some(detail, |s, d| {
                                    s.child(muted_label(broadcast::label(d.clone(), cx)))
                                }),
                        )
                        .when(i < 9, |s| {
                            s.child(muted_label(format!(
                                "{}{}",
                                if cfg!(target_os = "macos") {
                                    "⌥"
                                } else {
                                    "Alt+"
                                },
                                i + 1
                            )))
                        })
                        .on_click(
                            cx.listener(move |ws, _, w, cx| ws.select_answer(owner, i, w, cx)),
                        ),
                );
            }
        }
        let can_attach = self.can_attach_answer(owner);
        let field = Self::chat_textarea(&draft.input, can_attach, cx)
            .appearance(false)
            .bordered(false)
            .aria_label("Your answer")
            .disabled(draft.sending.is_some())
            .on_paste({
                let weak = cx.weak_entity();
                move |item, window, cx| {
                    if !item.entries().iter().any(|e| {
                        matches!(
                            e,
                            ClipboardEntry::ExternalPaths(_) | ClipboardEntry::Image(_)
                        )
                    }) {
                        return false;
                    }
                    if can_attach {
                        Self::paste_files(&weak, owner, item, window, cx);
                    }
                    true
                }
            })
            .w_full()
            .text_size(px(14.))
            .line_height(px(22.));
        let mut actions = row().gap(px(8.)).h(px(32.));
        if writable && self.can_upload_files() && q.attachment_limit() > 0 {
            actions = actions.child(
                self.button_base("answer-files", Act::Browse(false), cx)
                    .aria_label("Attach files")
                    .focusable()
                    .tab_stop(true)
                    .size(px(30.))
                    .rounded(px(7.))
                    .focus_visible(|s| s.shadow(self.inset_focus_ring(1.)))
                    .child(icon("paperclip").size(px(16.)).text_color(self.dim())),
            );
        }
        actions = actions
            .child(spacer())
            .when(!writable, |s| {
                s.child(muted_label(if self.disconnected {
                    "Environment disconnected"
                } else {
                    "Read-only"
                }))
            })
            .when(writable && !narrow, |s| {
                s.child(muted_label(self.composer_model_label(&thread.selection)))
            })
            .child(
                row()
                    .id("answer-submit")
                    .aria_label("Submit answer")
                    .focusable()
                    .tab_stop(ready)
                    .justify_center()
                    .rounded(px(15.))
                    .px(px(13.))
                    .h(px(29.))
                    .bg(rgb(0x346bf1))
                    .text_color(rgb(0xffffff))
                    .when(ready, |s| {
                        s.cursor_pointer()
                            .hover(|s| s.opacity(0.85))
                            .focus_visible(|s| s.shadow(self.inset_focus_ring(1.)))
                            .on_click(cx.listener(move |ws, _, _, cx| ws.submit_answer(owner, cx)))
                    })
                    .when(!ready, |s| s.opacity(0.5))
                    .child(if draft.sending.is_some() {
                        "Submitting…"
                    } else {
                        "Submit"
                    }),
            )
            .child(
                (if writable {
                    self.button_base("stop-question", Act::Stop, cx)
                        .focusable()
                        .tab_stop(true)
                } else {
                    row().id("stop-question").justify_center().opacity(0.5)
                })
                .aria_label("Stop")
                .rounded_full()
                .size(px(29.))
                .bg(rgb(0xe33c44))
                .text_color(rgb(0xffffff))
                .child(icon("square").size(px(12.))),
            );
        let card=self.composer_card(col().w_full().min_w_0().relative().border_1().rounded(px(16.))
            .gap(px(5.)).p(px(8.)).child(picker_anchor(&self.composer_bounds,false))
            .children(self.upload_progress(owner,cx)).children(self.attachment_row(owner,files,narrow,cx))
            .child(div().relative().min_h(px(48.)).child(field).when(empty && files.is_empty(),|s|s.child(
                div().absolute().left(px(9.)).top(px(7.)).text_size(px(14.)).text_color(self.dim())
                .child(if !q.choices.is_empty() || q.allows_empty(){"Type your own answer, or leave this blank to use the selected option"}else{"Type your answer"}))))
            .child(actions));
        let title = match &q.form()?.header {
            header if !header.is_empty() => header.as_str(),
            _ => "Question",
        };
        let header = row()
            .id("answer-toggle")
            .cursor_pointer()
            .focusable()
            .tab_stop(true)
            .rounded(px(6.))
            .bg(self.over())
            .gap(px(6.))
            .p(px(5.))
            .text_color(self.dim())
            .focus_visible(|s| s.shadow(self.inset_focus_ring(1.)))
            .child(div().flex_1().min_w_0().truncate().child(broadcast::label(
                if draft.collapsed {
                    q.prompt.clone()
                } else {
                    title.to_string()
                },
                cx,
            )))
            .child(
                icon(if draft.collapsed {
                    "chevron-up"
                } else {
                    "chevron-down"
                })
                .size(px(14.)),
            )
            .on_click(cx.listener(move |ws, _, _, cx| {
                if let Some(draft) = ws.answer_drafts.get_mut(&owner) {
                    draft.collapsed = !draft.collapsed;
                    cx.notify();
                }
            }));
        Some(
            col()
                .w_full()
                .min_w_0()
                .flex_none()
                .text_size(px(14.))
                .line_height(px(21.))
                .child(
                    col()
                        .mx(px(12.))
                        .bg(self.surface())
                        .rounded_t(px(15.))
                        .border_1()
                        .border_color(self.edge())
                        .p(px(10.))
                        .child(header)
                        .when(!draft.collapsed, |s| {
                            s.child(
                                div()
                                    .id("answer-question")
                                    .max_h(px(106.))
                                    .overflow_y_scroll()
                                    .p(px(7.))
                                    .child(broadcast::label(q.prompt.clone(), cx)),
                            )
                            .child(options)
                        }),
                )
                .child(card),
        )
    }
}
