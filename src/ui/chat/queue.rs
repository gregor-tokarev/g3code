use super::api::Prompt;
use super::*;

mod notices;

// The built-in dashed border alternates individual pixels at this width.
// Match the three-pixel dashes of a queued prompt, including its corners.
fn queue_outline(color: Rgba) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let bounds = bounds.dilate(px(0.5));
            let radius = px(15.5)
                .min(bounds.size.width / 2.)
                .min(bounds.size.height / 2.);
            if radius <= px(0.) {
                return;
            }
            // Never tessellate an entire multi-page message outside the viewport.
            let extra = radius + px(1.);
            let top = bounds.top().max(-extra);
            let bottom = bounds.bottom().min(window.viewport_size().height + extra);
            if top >= bottom {
                return;
            }
            let left = bounds.left();
            let right = bounds.right();
            let arc = point(radius, radius);
            let mut path = PathBuilder::stroke(px(1.)).dash_array(&[px(3.), px(2.)]);
            path.move_to(point(left + radius, top));
            path.line_to(point(right - radius, top));
            path.arc_to(arc, px(0.), false, true, point(right, top + radius));
            path.line_to(point(right, bottom - radius));
            path.arc_to(arc, px(0.), false, true, point(right - radius, bottom));
            path.line_to(point(left + radius, bottom));
            path.arc_to(arc, px(0.), false, true, point(left, bottom - radius));
            path.line_to(point(left, top + radius));
            path.arc_to(arc, px(0.), false, true, point(left + radius, top));
            path.close();
            if let Ok(path) = path.build() {
                window.paint_path(path, color);
            }
        },
    )
    .absolute()
    .inset_0()
}

#[derive(Default)]
pub(in crate::ui) struct Queue {
    pub(in crate::ui) landed: Option<(Id, std::time::Instant)>,
    edits: HashMap<Id, QueuedEdit>,
    expanded: HashSet<Id>,
    opened: HashSet<Id>,
    notices: notices::SendNotices,
    pending: HashMap<u64, PendingFollowUp>,
    controls: std::cell::RefCell<HashMap<(Id, &'static str), FocusHandle>>,
}

pub(in crate::ui) struct PendingFollowUp {
    thread: Id,
    turn: Id,
    existing: HashSet<Id>,
    prompt: Prompt,
}

struct QueuedEdit {
    original: Prompt,
    input: Entity<TextareaState>,
    selection: Selection,
    restored: HashSet<Id>,
    restored_images: HashSet<Id>,
    from_history: bool,
    pending: Option<QueueSave>,
}

struct QueueSave {
    serial: u64,
    submitted: Prompt,
    prompt: Prompt,
    stash: bool,
    steer_into: Option<Id>,
}

#[derive(PartialEq)]
enum QueueIntent {
    Update,
    Alternate,
    Stash,
}

impl Queue {
    pub(in crate::ui) fn fingerprint(&self, thread: Id, window: &Window, cx: &App) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.landed.map(|(id, _)| id).hash(&mut h);
        if let Some(edit) = self.edits.get(&thread) {
            true.hash(&mut h);
            edit.original.id.hash(&mut h);
            edit.input.read(cx).value().hash(&mut h);
            edit.selection.provider.hash(&mut h);
            edit.selection.model.hash(&mut h);
            edit.selection.effort.hash(&mut h);
            edit.selection.plan.hash(&mut h);
            edit.from_history.hash(&mut h);
            edit.pending.as_ref().map(|p| p.serial).hash(&mut h);
        } else {
            false.hash(&mut h);
        }
        self.expanded.len().hash(&mut h);
        let mut expanded_xor = 0u64;
        for id in &self.expanded {
            let mut eh = std::collections::hash_map::DefaultHasher::new();
            id.hash(&mut eh);
            expanded_xor ^= eh.finish();
        }
        expanded_xor.hash(&mut h);
        self.opened.len().hash(&mut h);
        let mut opened_xor = 0u64;
        for id in &self.opened {
            let mut oh = std::collections::hash_map::DefaultHasher::new();
            id.hash(&mut oh);
            opened_xor ^= oh.finish();
        }
        opened_xor.hash(&mut h);
        self.notices.fingerprint().hash(&mut h);
        let mut pending_count = 0usize;
        let mut pending_xor = 0u64;
        for (serial, item) in &self.pending {
            if item.thread == thread {
                pending_count += 1;
                let mut ph = std::collections::hash_map::DefaultHasher::new();
                serial.hash(&mut ph);
                item.turn.hash(&mut ph);
                item.prompt.id.hash(&mut ph);
                item.prompt.text.hash(&mut ph);
                item.prompt.files.len().hash(&mut ph);
                pending_xor ^= ph.finish();
            }
        }
        pending_count.hash(&mut h);
        pending_xor.hash(&mut h);
        let mut focused_control_xor = 0u64;
        for (key, handle) in self.controls.borrow().iter() {
            if handle.is_focused(window) {
                let mut fh = std::collections::hash_map::DefaultHasher::new();
                key.hash(&mut fh);
                focused_control_xor ^= fh.finish();
            }
        }
        focused_control_xor.hash(&mut h);
        h.finish()
    }

    pub(super) fn restoring(&self, key: Id) -> bool {
        self.edits.values().any(|edit| edit.restored.contains(&key))
    }

    pub(super) fn reserve_stash(&mut self, id: Id, key: Id) {
        if let Some(edit) = self.edits.get_mut(&id) {
            edit.restored.insert(key);
        }
    }
    pub(in crate::ui) fn editing(&self, thread: Id) -> Option<Id> {
        Some(self.edits.get(&thread)?.original.id)
    }

    pub(in crate::ui) fn input(&self, key: Id) -> Option<&Entity<TextareaState>> {
        self.edits
            .values()
            .find(|edit| edit.original.id == key)
            .map(|edit| &edit.input)
    }

    pub(in crate::ui) fn thread(&self, key: Id) -> Option<Id> {
        self.edits
            .iter()
            .find_map(|(&thread, edit)| (edit.original.id == key).then_some(thread))
    }

    pub(in crate::ui) fn has_saved_attachment(&self, key: Id, path: &PathBuf) -> bool {
        self.edits
            .values()
            .any(|edit| edit.original.id == key && edit.original.files.contains(path))
    }
}

impl Workspace {
    pub(in crate::ui) fn pending_follow_up(&self, request: &Request) -> Option<PendingFollowUp> {
        let Request::SubmitDraft(thread, prompt) = request else {
            return None;
        };
        let current = self
            .current()
            .filter(|t| t.id == *thread && t.has_live_provider())?;
        Some(PendingFollowUp {
            thread: *thread,
            turn: current.active_turn?,
            existing: current.queue.iter().map(|p| p.id).collect(),
            prompt: prompt.clone(),
        })
    }

    pub(in crate::ui) fn show_pending_follow_up(&mut self, serial: u64, pending: PendingFollowUp) {
        self.queue.pending.insert(serial, pending);
        self.timeline.scroll_to_bottom();
    }

    pub(super) fn saving_follow_up(&self, thread: &api::Thread) -> Option<&Prompt> {
        let pending = self
            .queue
            .pending
            .values()
            .find(|p| p.thread == thread.id && Some(p.turn) == thread.active_turn)?;
        // Only the server can assign a queue ID. A broadcast can arrive
        // before the direct reply. Suppress the preview if the same prompt
        // was appended, retaining identical messages that predated this send.
        let saved = thread.queue.iter().any(|p| {
            !pending.existing.contains(&p.id)
                && p.text == pending.prompt.text
                && p.files == pending.prompt.files
                && p.selection == pending.prompt.selection
        });
        (!saved).then_some(&pending.prompt)
    }

    pub(super) fn resume_action(&self, thread: &api::Thread) -> Option<Edit> {
        if thread.has_live_provider()
            || (self.status.missing && !self.status.restore_worktree)
            || self.disconnected
            || self.queue.editing(thread.id).is_some()
            || self.questions.contains_key(&thread.id)
            || self.setting_up.contains_key(&thread.id)
            || self.submissions.values().any(|p| p.0 == thread.id)
            || self.rewinding.values().any(|id| *id == thread.id)
        {
            return None;
        }
        if let Some(notice) = self.messages.last()
            && matches!(notice.role, api::Role::Notice)
            && notice.text == "Turn interrupted"
            && self.selection.provider == thread.selection.provider
            && (thread.sessions.contains_key(&self.selection.provider)
                || thread
                    .startup_prompt(&self.messages, &self.selection)
                    .is_some())
            && matches!(
                self.driver_for(&self.selection.provider),
                "Codex" | "Claude"
            )
            && self.has_composer_model(thread, &self.selection)
        {
            return Some(Edit::ContinueInterrupted(
                notice.id,
                Box::new(self.selection.clone()),
            ));
        }
        thread.queue.first().map(|p| Edit::ResumeQueued(p.id))
    }

    pub(super) fn resume_thread(&mut self, id: Id, action: Edit, cx: &mut Context<Self>) {
        if self.status.missing && !self.status.restore_worktree {
            return;
        }
        // A second click intended for Stop must not start a new turn.
        if self.queue.landed.is_some_and(|(thread, at)| {
            thread == id && at.elapsed() < std::time::Duration::from_millis(500)
        }) {
            return;
        }
        self.request(Request::Edit(id, action));
        self.timeline.scroll_to_bottom();
        cx.notify();
    }

    pub(in crate::ui) fn queue_owner(&self, id: Id) -> Id {
        self.queue.editing(id).unwrap_or(id)
    }

    pub(in crate::ui) fn queue_input(&self) -> &Entity<TextareaState> {
        self.selected
            .and_then(|id| self.queue.edits.get(&id))
            .map_or(&self.composer, |edit| &edit.input)
    }

    pub(in crate::ui) fn composer_selection(&self) -> &Selection {
        self.selected
            .and_then(|id| self.queue.edits.get(&id))
            .map_or(&self.selection, |edit| &edit.selection)
    }

    pub(in crate::ui) fn choose_queued(&mut self, selection: &Selection) -> bool {
        let Some(edit) = self.selected.and_then(|id| self.queue.edits.get_mut(&id)) else {
            return false;
        };
        edit.selection = selection.clone();
        self.draft_generation += 1;
        true
    }
}

impl Workspace {
    // The original composer, its reply and persisted draft keep their own
    // lifetimes. Each edit uses the queued prompt's ID for files and chips.
    fn begin_queue_edit(&mut self, id: Id, key: Id, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected != Some(id)
            || self.queue.editing(id).is_some()
            || self.questions.contains_key(&id)
            || self.disconnected
            || self.submissions.values().any(|p| p.0 == id)
            || !self.finish_quote(window, cx)
        {
            return;
        }
        let Some(original) = self
            .current()
            .and_then(|t| t.queue.iter().find(|p| p.id == key))
            .cloned()
        else {
            return;
        };
        let input = cx.new(|cx| Self::composer_input(window, cx));
        composer::rich::observe(&input, window, cx);
        let text = if let Some((reply, body)) = ReplyTo::split(&original.text) {
            self.replies.insert(key, reply);
            body
        } else {
            &original.text
        };
        input.update(cx, |state, cx| {
            state.set_value(self.draft_content(text.to_owned()), window, cx);
            state.set_selected_range(text.len()..text.len(), cx);
            state.focus(window, cx);
        });
        cx.subscribe(&input, move |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.draft_generation += 1;
                this.reconcile_queued_images(id, cx);
                if this.selected == Some(id) && this.queue.editing(id) == Some(key) {
                    this.suggest_for(key, true, cx);
                }
                if this.selected == Some(id) && this.near_bottom() && !this.finding_thread() {
                    this.timeline.scroll_to_bottom();
                }
            }
            cx.notify()
        })
        .detach();
        self.attachments.insert(key, original.files.clone());
        self.queue.edits.insert(
            id,
            QueuedEdit {
                selection: original.selection.clone(),
                original,
                input,
                restored: Default::default(),
                restored_images: Default::default(),
                from_history: false,
                pending: None,
            },
        );
        self.completion = None;
        self.stash_drawer.open = None;
        if self.near_bottom() && !self.finding_thread() {
            self.timeline.scroll_to_bottom();
        }
        self.save_draft_for(id);
        cx.notify();
    }

    fn reconcile_queued_images(&mut self, id: Id, cx: &App) {
        let Some(edit) = self.queue.edits.get(&id) else {
            return;
        };
        if edit.original.files.is_empty() {
            return;
        }
        // Only an attachment already owned by this queued message can be
        // restored by an inline reference. A pasted URL grants no new access.
        let images = self.image_paths(&edit.original.files);
        let edit = self.queue.edits.get_mut(&id).unwrap();
        let from_history = std::mem::take(&mut edit.from_history);
        let text = edit.input.read(cx).value();
        let linked: HashSet<_> = api::message_links(&text)
            .into_iter()
            .filter_map(|(_, link)| {
                if let MessageLink::Image(id, _) = link {
                    Some(id)
                } else {
                    None
                }
            })
            .collect();
        let files = self.attachments.entry(edit.original.id).or_default();
        for (id, path) in images {
            if linked.contains(&id) {
                if files.len() < 100 && !files.contains(&path) {
                    files.push(path);
                    edit.restored_images.insert(id);
                }
            } else if edit.restored_images.remove(&id) && from_history {
                // Ordinary typing can remove a chip without losing its file.
                // Redo of a removal reverses the preceding Undo completely.
                files.retain(|file| file != &path);
            }
        }
        if !edit.restored_images.is_empty() {
            files.sort_by_key(|path| {
                edit.original
                    .files
                    .iter()
                    .position(|p| p == path)
                    .unwrap_or(usize::MAX)
            });
        }
    }

    fn edited_prompt(&self, edit: &QueuedEdit, cx: &App) -> Prompt {
        let id = edit.original.id;
        Prompt {
            id,
            readable_threads: self.readable_threads(id, cx),
            agent_origin: edit.original.agent_origin,
            text: self.reply_prompt(id, &edit.input.read(cx).value()),
            files: self.attachments.get(&id).cloned().unwrap_or_default(),
            selection: edit.selection.clone(),
        }
    }

    fn forget_queued(&mut self, id: Id) {
        let Some(edit) = self.queue.edits.remove(&id) else {
            return;
        };
        if self.completing(edit.original.id) {
            self.completion = None;
        }
        self.catalogs.remove(&edit.original.id);
        self.attachments.remove(&edit.original.id);
        self.replies.remove(&edit.original.id);
        self.drafts.remove(&edit.original.id);
        if self.editing_quote(edit.original.id) {
            self.citations = Default::default();
        }
    }

    fn end_queue_edit(&mut self, id: Id, window: &mut Window, cx: &mut Context<Self>) {
        // A queued edit lives locally until Update succeeds. Only consume
        // its restored prompts after that acknowledgement or an explicit
        // Cancel. A disconnect leaves the server's recovery copies intact.
        if let Some(edit) = self.queue.edits.get_mut(&id) {
            for key in std::mem::take(&mut edit.restored) {
                self.request(Request::RemoveStash(key));
            }
        }
        if self.stash_drawer.open == Some(id) {
            self.stash_drawer.open = None;
        }
        self.forget_queued(id);
        if self.selected == Some(id) {
            self.focus_composer(window, cx);
        }
        cx.notify();
    }

    fn cancel_queue_edit(&mut self, id: Id, window: &mut Window, cx: &mut Context<Self>) {
        if !self.queue_saving(id) {
            self.end_queue_edit(id, window, cx);
        }
    }

    pub(in crate::ui) fn queue_saving(&self, id: Id) -> bool {
        self.queue
            .edits
            .get(&id)
            .is_some_and(|edit| edit.pending.is_some())
    }

    pub(in crate::ui) fn save_queue_edit(
        &mut self,
        id: Id,
        stash: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let intent = if stash {
            QueueIntent::Stash
        } else {
            QueueIntent::Update
        };
        self.submit_queue_edit(id, intent, window, cx);
    }

    pub(in crate::ui) fn can_steer_queued(&self, thread: &api::Thread, prompt: &Prompt) -> bool {
        thread.running
            && thread.active_turn.is_some()
            && !self.disconnected
            && !self.questions.contains_key(&thread.id)
            && self.driver_for(&thread.selection.provider) == "Codex"
            && prompt.selection == thread.selection
            && prompt.files.is_empty()
            && api::side_links(&prompt.text).next().is_none()
            && api::reviews(&prompt.text).next().is_none()
            && (!prompt.text.trim_start().starts_with('/')
                || ProviderCommand::parse(&prompt.text, &[])
                    .is_some_and(ProviderCommand::during_turn))
    }

    fn submit_queue_edit(
        &mut self,
        id: Id,
        intent: QueueIntent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.queue_saving(id)
            || self.waiting_for_attachments(self.queue_owner(id), cx)
            || !self.finish_quote(window, cx)
        {
            return;
        }
        let Some(edit) = self.queue.edits.get(&id) else {
            return;
        };
        let submitted = self.edited_prompt(edit, cx);
        let mut prompt = submitted.clone();
        if intent == QueueIntent::Stash
            && prompt
                .files
                .iter()
                .any(|file| edit.original.files.contains(file))
        {
            // Existing attachments belong to the queued message. Stash is
            // available after those are removed, including with new uploads.
            return;
        }
        if edit.input.read(cx).value().trim().is_empty() && prompt.files.is_empty() {
            return;
        }
        let original_files = edit.original.files.clone();
        let mut prepared = Vec::with_capacity(prompt.files.len());
        for path in prompt.files {
            if original_files.contains(&path) {
                prepared.push(path);
            } else {
                match self.prepare_image_attachment(path) {
                    Ok(path) => prepared.push(path),
                    Err(error) => {
                        self.toast = Some(error);
                        cx.notify();
                        return;
                    }
                }
            }
        }
        prompt.files = prepared;
        let Some(edit) = self.queue.edits.get(&id) else {
            return;
        };
        let Some(thread) = self
            .current()
            .filter(|t| t.id == id && t.queue.contains(&edit.original))
        else {
            self.toast = Some(
                "The queued message changed. Review your edit before moving it to the draft."
                    .into(),
            );
            cx.notify();
            return;
        };
        let stash = intent == QueueIntent::Stash;
        // Updating a queued message normally leaves it in place, even when
        // steering is the default for new messages. Only an explicit opposite
        // action with Queue as the default sends the saved edit immediately.
        let steer_into = thread.active_turn.filter(|_| {
            intent == QueueIntent::Alternate
                && self.preference("follow-up", "Steer") == "Queue"
                && self.can_steer_queued(thread, &prompt)
        });
        let request = Request::Edit(
            id,
            Edit::UpdateQueued {
                expected: Box::new(edit.original.clone()),
                replacement: Box::new(prompt.clone()),
                stash,
            },
        );
        match self.client.send(request) {
            Ok(serial) => {
                self.queue.edits.get_mut(&id).unwrap().pending = Some(QueueSave {
                    serial,
                    submitted,
                    prompt,
                    stash,
                    steer_into,
                });
            }
            Err(error) => self.toast = Some(error.to_string()),
        }
        cx.notify();
    }

    pub(in crate::ui) fn queue_response(
        &mut self,
        serial: Option<u64>,
        event: &api::Event,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(event, api::Event::Disconnected(_)) {
            self.queue.pending.clear();
            for id in self.queue.edits.keys().copied().collect::<Vec<_>>() {
                self.preserve_queue_edit(id, cx);
            }
            return;
        }
        let Some(serial) = serial else { return };
        self.queue.pending.remove(&serial);
        let Some((&id, edit)) = self
            .queue
            .edits
            .iter_mut()
            .find(|(_, e)| e.pending.as_ref().is_some_and(|p| p.serial == serial))
        else {
            return;
        };
        let Some(QueueSave {
            submitted,
            prompt: saved,
            stash,
            steer_into,
            ..
        }) = edit.pending.take()
        else {
            return;
        };
        let api::Event::Thread(thread) = event else {
            return;
        };
        if thread.id != id {
            return;
        }
        // Keep changes typed after Save separate from what the server acknowledged.
        if self.edited_prompt(&self.queue.edits[&id], cx) != submitted {
            let edit_id = self.queue.edits[&id].original.id;
            if let Some(files) = self.attachments.get_mut(&edit_id) {
                for (raw, prepared) in submitted.files.iter().zip(&saved.files) {
                    if raw != prepared
                        && let Some(slot) = files.iter_mut().find(|path| *path == raw)
                    {
                        *slot = prepared.clone();
                    }
                }
            }
            self.queue.edits.get_mut(&id).unwrap().original = saved;
            self.toast = Some(
                "The earlier edit was saved. Review your newer changes and save again.".into(),
            );
            cx.notify();
            return;
        }
        self.end_queue_edit(id, window, cx);
        if stash {
            self.pulse_stash(id, cx);
        } else if let Some(turn) = steer_into
            && thread.active_turn == Some(turn)
            && thread.queue.contains(&saved)
            && self.can_steer_queued(thread, &saved)
        {
            self.request(Request::SteerQueued(id, turn, saved.id));
        }
    }

    // A run may start or be cancelled by another client. Recover a changed
    // edit when the regular composer is empty. Otherwise let the user choose
    // whether to append the edit to that draft or cancel it.
    pub(in crate::ui) fn reconcile_queue(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(thread) = self.current() else { return };
        let id = thread.id;
        let Some(edit) = self.queue.edits.get(&id) else {
            return;
        };
        if edit.pending.is_some() || thread.queue.contains(&edit.original) {
            return;
        }
        if self.edited_prompt(edit, cx) == edit.original {
            self.forget_queued(id);
            self.focus_composer(window, cx);
            cx.notify();
        } else if thread.draft.is_empty()
            && thread.draft_files.is_empty()
            && self.composer.read(cx).value().is_empty()
            && !self.replies.contains_key(&id)
            && self.attachments.get(&id).is_none_or(Vec::is_empty)
            && !self.drafts.contains_key(&id)
            && !self.submissions.values().any(|s| s.0 == id)
        {
            self.recover_queued(id, window, cx);
        }
    }

    fn recover_queued(&mut self, id: Id, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected != Some(id) || !self.finish_quote(window, cx) {
            return;
        }
        let Some(edit) = self.queue.edits.get(&id) else {
            return;
        };
        if edit.pending.is_some() {
            return;
        }
        let prompt = self.edited_prompt(edit, cx);
        let mut text = self.reply_prompt(id, &self.composer.read(cx).value());
        let mut files = self.attachments.get(&id).cloned().unwrap_or_default();
        prompt.append_to_draft(id, &mut text, &mut files);
        if files.len() > 100 {
            self.toast = Some("The combined draft would have more than 100 attachments.".into());
            cx.notify();
            return;
        }
        self.forget_queued(id);
        self.attachments.insert(id, files);
        let body = self.load_reply(id, text);
        self.replace_draft(body, window, cx);
        self.toast = Some(
            "Queued message changed or left the queue. Your unsaved edit was kept in the composer."
                .into(),
        );
        cx.notify();
    }

    pub(in crate::ui) fn preserve_queue_edit(&mut self, id: Id, cx: &App) {
        if let Some(edit) = self.queue.edits.get(&id) {
            let prompt = self.edited_prompt(edit, cx);
            if prompt != edit.original || edit.pending.is_some() {
                self.uncertain
                    .entry(id)
                    .or_default()
                    .push(serde_json::json!({
                        "queuedEdit": prompt,
                        "unacknowledgedUpdate": edit.pending.as_ref().map(|save| serde_json::json!({"prompt": save.prompt, "stash": save.stash, "steerInto": save.steer_into})),
                    }));
            }
            self.forget_queued(id);
        }
        self.queue.expanded.remove(&id);
    }

    pub(in crate::ui) fn unsaved_queue(&self, cx: &App) -> Option<Id> {
        self.queue.edits.iter().find_map(|(&id, e)| {
            (e.pending.is_some()
                || self.editing_quote(e.original.id)
                || self.edited_prompt(e, cx) != e.original)
                .then_some(id)
        })
    }

    pub(in crate::ui) fn pending_queue_edits(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.disconnected {
            return false;
        }
        if let Some(id) = self.unsaved_queue(cx) {
            self.select(id, false, window, cx);
            self.toast =
                Some("Save, stash or cancel the queued message edit before closing.".into());
            cx.notify();
            return true;
        }
        false
    }

    pub(in crate::ui) fn queue_key(
        &mut self,
        key: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(id) = self.selected else {
            return false;
        };
        if self.menu.is_some()
            || self.settings.is_some()
            || self.media.is_some()
            || self.removing_image.is_some()
            || self.attachment_transfers.previewing()
            || self.stash_drawer.open == Some(id)
            || !self
                .queue_input()
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
        {
            return false;
        }
        if self.completion.is_some() {
            return self
                .queue
                .editing(id)
                .is_some_and(|edit| self.completing(edit))
                && !key.modifiers.modified()
                && self.completion_key(&key.key, window, cx);
        }
        let command = self.bound_command(&shortcuts::chord(key), window, cx);
        if self.queue.editing(id).is_none() {
            if key.key == "enter"
                && command.is_none()
                && !key.modifiers.shift
                && !key.modifiers.alt
                && (!self.send_requires_modifier(window, cx)
                    || key.modifiers.control
                    || key.modifiers.platform)
                && self.composer.read(cx).value().trim().is_empty()
                && self.attachments.get(&id).is_none_or(Vec::is_empty)
                && let Some(action) = self.current().and_then(|t| self.resume_action(t))
            {
                self.resume_thread(id, action, cx);
                return true;
            }
            if command == Some("thread.editQueuedMessage")
                && self.composer.read(cx).selected_range() == (0..0)
                && !self.questions.contains_key(&id)
                && let Some(last) = self.current().and_then(|t| t.queue.last())
            {
                let key = last.id;
                self.begin_queue_edit(id, key, window, cx);
                if self.queue.editing(id) == Some(key) {
                    self.queue.expanded.insert(id);
                    self.timeline.scroll_to_bottom();
                }
                return true;
            }
            return false;
        }
        if command == Some("composer.stash") {
            self.stash_drawer.held = Some(key.clone());
            self.save_queue_edit(id, true, window, cx);
            return true;
        }
        if let Some(edit) = self.queue.edits.get_mut(&id) {
            edit.from_history = (key.modifiers.control || key.modifiers.platform)
                && matches!(key.key.as_str(), "z" | "y");
        }
        if command == Some("composer.sendAlternate") {
            self.submit_queue_edit(id, QueueIntent::Alternate, window, cx);
            return true;
        }
        if command.is_some_and(|cmd| cmd.starts_with("thread.steerQueuedMessage")) {
            return false;
        }
        if key.key == "enter"
            && !key.modifiers.shift
            && !key.modifiers.alt
            && (!self.send_requires_modifier(window, cx)
                || key.modifiers.control
                || key.modifiers.platform)
        {
            self.save_queue_edit(id, false, window, cx);
            return true;
        }
        false
    }
}

impl Workspace {
    pub(super) fn queued_save_button(
        &self,
        thread: &api::Thread,
        empty: bool,
        size: Pixels,
        cx: &Context<Self>,
    ) -> AnyElement {
        let id = thread.id;
        let saving = self.queue_saving(id);
        let enabled = !empty
            && !saving
            && !self.disconnected
            && self
                .queue
                .edits
                .get(&id)
                .is_some_and(|edit| thread.queue.contains(&edit.original));
        let label = if saving {
            "Updating queued message"
        } else {
            "Update queued message"
        };
        let button = row()
            .id("save-queued")
            .aria_label(label)
            .size(size)
            .rounded_full()
            .flex_none()
            .justify_center()
            .bg(if enabled {
                self.scheme_color("accent", rgb(0x346bf1))
            } else {
                self.over()
            })
            .when(enabled, |s| {
                s.cursor_pointer()
                    .hover(|s| s.opacity(0.85))
                    .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                        let mods = event.modifiers();
                        let alternate = if cfg!(target_os = "macos") {
                            mods.platform
                        } else {
                            mods.control
                        };
                        let intent = if alternate {
                            QueueIntent::Alternate
                        } else {
                            QueueIntent::Update
                        };
                        this.submit_queue_edit(id, intent, window, cx)
                    }))
            })
            .child(
                icon(if saving { "loader" } else { "check" })
                    .size(px(16.))
                    .text_color(if enabled { rgb(0xffffff) } else { self.dim() }),
            );
        action_hint(button, label).into_any_element()
    }
}

impl Workspace {
    pub(super) fn queued_messages(
        &self,
        thread: &api::Thread,
        compact: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let id = thread.id;
        let pending = self.saving_follow_up(thread);
        let count = thread.queue.len() + usize::from(pending.is_some());
        let editing = self.queue.editing(id);
        let expanded = self.queue.expanded.contains(&id);
        let blocked =
            self.disconnected || self.questions.contains_key(&id) || self.queue_saving(id);
        let mut list = col().w_full().flex_none().gap(px(12.));
        if thread.background_only
            && thread
                .queue
                .first()
                .is_some_and(|p| p.selection != thread.selection)
        {
            list = list.child(muted_label("The next message uses different settings. Stop background work, then resume the queue."));
        }
        let visible = if count > 3 && !expanded { 2 } else { count };
        let mut handles = self.queue.controls.borrow_mut();
        let mut previous = std::mem::take(&mut *handles);
        for (i, p) in thread.queue.iter().chain(pending).take(visible).enumerate() {
            let saving = i == thread.queue.len();
            let blocked = blocked || saving;
            let key = p.id;
            let active = editing == Some(key);
            let dim = self.dim();
            let text = api::prompt_label(&p.text);
            let opened = self.queue.opened.contains(&key);
            let mut bubble = col()
                .relative()
                .min_w_0()
                .max_w(relative(0.8))
                .self_end()
                .rounded(px(16.))
                .border_1()
                .border_color(transparent_black())
                .child(queue_outline(if active {
                    self.scheme_color("accent", rgb(0x346bf1)).opacity(0.6)
                } else {
                    dim.opacity(0.4)
                }))
                .text_color(if active { self.fg() } else { dim })
                .text_size(px(14.))
                .line_height(px(20.))
                .when(p.agent_origin && opened, |s| s.w_full())
                .when(!p.agent_origin, |s| s.px(px(12.)).py(px(8.)));
            if p.agent_origin {
                bubble = bubble.child(
                    row()
                        .id(format!("queued-agent-{key}"))
                        .cursor_pointer()
                        .min_w_0()
                        .h(px(36.))
                        .px(px(12.))
                        .gap(px(6.))
                        .aria_expanded(opened)
                        .child(icon("messages-square").size(px(16.)))
                        .child("Agent")
                        .child(
                            div().min_w_0().truncate().child(
                                text.lines()
                                    .find(|s| !s.trim().is_empty())
                                    .unwrap_or_default()
                                    .trim()
                                    .to_owned(),
                            ),
                        )
                        .when(opened, |s| s.child(spacer()))
                        .child(
                            icon(if opened { "chevron-up" } else { "chevron-down" }).size(px(14.)),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if !this.queue.opened.remove(&key) {
                                this.queue.opened.insert(key);
                            }
                            if this.near_bottom() && !this.finding_thread() {
                                this.timeline.scroll_to_bottom();
                            }
                            cx.notify();
                        })),
                );
            }
            if !p.agent_origin || opened {
                let mut contents = col()
                    .gap(px(8.))
                    .min_w_0()
                    .when(p.agent_origin, |s| s.px(px(12.)).pb(px(8.)));
                let mut images = row().gap(px(4.)).flex_wrap();
                let mut any = false;
                for (index, path) in p.files.iter().enumerate() {
                    if self.image_attachment(path) {
                        images = images.child(
                            div()
                                .size(px(32.))
                                .rounded(px(6.))
                                .border_1()
                                .border_color(self.edge().opacity(0.7))
                                .child(self.image_chip(
                                    format!("queued-image-{key}-{index}"),
                                    path.clone(),
                                    None,
                                    30.,
                                    cx,
                                )),
                        );
                        any = true;
                    } else if let Some(file) = StagedFile::from_path(path) {
                        let file_path = path.clone();
                        images = images.child(
                            row()
                                .id(format!("queued-paste-{key}-{index}"))
                                .cursor_pointer()
                                .gap(px(4.))
                                .min_w_0()
                                .hover(|s| s.underline())
                                .child(icon("paperclip").size(px(13.)))
                                .child(file.name)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.preview_staged_file(None, &file_path, window, cx);
                                    cx.stop_propagation();
                                })),
                        );
                        any = true;
                    } else {
                        images = images.child(
                            row()
                                .gap(px(4.))
                                .min_w_0()
                                .child(icon("paperclip").size(px(13.)))
                                .child(
                                    div().truncate().child(
                                        path.file_name()
                                            .unwrap_or_default()
                                            .to_string_lossy()
                                            .to_string(),
                                    ),
                                ),
                        );
                        any = true;
                    }
                }
                if any {
                    contents = contents.child(images);
                }
                if !text.trim().is_empty() {
                    contents = contents.child(text.trim_end().to_owned());
                }
                bubble = if p.agent_origin {
                    bubble.child(
                        div()
                            .id(format!("queued-body-{key}"))
                            .max_h(px(384.))
                            .overflow_y_scroll()
                            .child(contents),
                    )
                } else {
                    bubble.child(contents)
                };
            }
            let height = if compact { 28. } else { 24. };
            let icon_size = px(if compact { 16. } else { 14. });
            let mut controls = row()
                .self_end()
                .pr(px(4.))
                .gap(px(2.))
                .text_size(px(12.))
                .line_height(px(16.))
                .text_color(dim);
            if let Some(&timestamp) = thread.queued_at.get(&key) {
                controls = controls.child(
                    self.timestamp_label("queue", key, timestamp)
                        .mx(px(4.))
                        .mr(px(12.))
                        .opacity(0.)
                        .group_hover("queued", |s| s.opacity(1.)),
                );
            }
            let mut control =
                |name: &'static str, label: &'static str, enabled: bool, hint: &str| {
                    let button = row()
                        .id(format!("queue-{name}-{key}"))
                        .aria_label(label)
                        .h(px(height))
                        .min_w(px(height))
                        .rounded(px(8.))
                        .justify_center()
                        .gap(px(6.))
                        .when(compact, |s| s.text_size(px(14.)).line_height(px(20.)));
                    if !enabled {
                        return button.opacity(0.64);
                    }
                    let handle = previous
                        .remove(&(key, name))
                        .unwrap_or_else(|| cx.focus_handle().tab_stop(true));
                    let focused = window.last_input_was_keyboard() && handle.is_focused(window);
                    let button = button
                        .track_focus(&handle)
                        .group("queue-action")
                        .cursor_pointer()
                        .focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
                        .hover(|s| s.bg(self.over().opacity(0.89)).text_color(self.fg()));
                    handles.insert((key, name), handle);
                    button.when(focused && !hint.is_empty(), |s| {
                        s.child(
                            deferred(
                                div().absolute().left(relative(0.5)).top(px(-3.)).child(
                                    anchored()
                                        .anchor(Anchor::BottomCenter)
                                        .snap_to_window_with_margin(px(5.))
                                        .child(hint_card(hint.to_owned().into(), cx)),
                                ),
                            )
                            .priority(6),
                        )
                    })
                };
            let action_icon = |name| {
                icon(name)
                    .size(icon_size)
                    .text_color(dim)
                    .group_hover("queue-action", |s| s.text_color(self.fg()))
            };
            if active {
                controls = controls
                    .child(
                        div()
                            .px(px(4.))
                            .text_color(self.fg())
                            .child("Editing in the composer"),
                    )
                    .child(
                        control(
                            "cancel",
                            "Cancel editing queued message",
                            !self.queue_saving(id),
                            "",
                        )
                        .px(px(8.))
                        .font_weight(weight())
                        .text_color(self.fg())
                        .child("Cancel")
                        .when(!self.queue_saving(id), |s| {
                            s.on_click(cx.listener(move |this, _, window, cx| {
                                this.cancel_queue_edit(id, window, cx)
                            }))
                        }),
                    );
            } else {
                let promote = self.can_steer_queued(thread, p);
                if !thread.has_live_provider() || promote {
                    let title = if promote {
                        "Send into the current turn"
                    } else {
                        "Start a turn with this message"
                    };
                    let binding = if self.binding("thread.steerQueuedMessage") == "Mod+Shift+Enter"
                        && self.binding("thread.steerQueuedMessageAlternate") == "Ctrl+Enter"
                    {
                        "thread.steerQueuedMessageAlternate"
                    } else {
                        "thread.steerQueuedMessage"
                    };
                    let hint = if !saving && i == 0 {
                        self.shortcut_hint(title, binding)
                    } else {
                        title.to_owned()
                    };
                    let mut send = control("send", "Send now", !blocked, &hint)
                        .px(px(8.))
                        .font_weight(weight())
                        .child(action_icon("arrow-up").mx(px(-2.)))
                        .child("Send now");
                    let chord = self.binding(binding);
                    if !saving && i == 0 && !chord.is_empty() {
                        let mut keys = row().gap(px(4.)).text_color(dim);
                        for part in shortcuts::label(chord).split('+') {
                            keys = keys.child(
                                row()
                                    .min_w(px(20.))
                                    .h(px(20.))
                                    .px(px(4.))
                                    .rounded(px(4.))
                                    .justify_center()
                                    .text_size(px(if part == "Enter" { 9. } else { 12. }))
                                    .line_height(px(16.))
                                    .bg(self.fg().opacity(0.07))
                                    .child(if part == "Enter" { "↵" } else { part }.to_owned()),
                            );
                        }
                        send = send.child(keys);
                    }
                    let turn = thread.active_turn;
                    controls = controls.child(action_hint(
                        send.when(!blocked, |s| {
                            s.on_click(cx.listener(move |this, _, _, _| {
                                let request = if promote && let Some(turn) = turn {
                                    Request::SteerQueued(id, turn, key)
                                } else {
                                    Request::Edit(id, Edit::ResumeQueued(key))
                                };
                                this.request(request)
                            }))
                        }),
                        hint,
                    ));
                }
                if saving {
                    controls = controls.child(
                        row()
                            .px(px(4.))
                            .gap(px(4.))
                            .child(icon("clock").size(px(12.)).text_color(dim))
                            .child("Saving"),
                    );
                }
                let hint = if editing.is_some() {
                    "Finish editing the current queued message first".into()
                } else if self.questions.contains_key(&id) {
                    "Answer the pending question first".into()
                } else if i + 1 == thread.queue.len() {
                    self.shortcut_hint("Edit in the composer", "thread.editQueuedMessage")
                } else {
                    "Edit in the composer".into()
                };
                let disabled = blocked || editing.is_some();
                let removable = !saving && !self.queue_saving(id);
                controls = controls
                    .child(action_hint(
                        control("edit", "Edit queued message", !disabled, &hint)
                            .child(action_icon("pencil"))
                            .when(!disabled, |s| {
                                s.on_click(cx.listener(move |this, _, window, cx| {
                                    this.begin_queue_edit(id, key, window, cx)
                                }))
                            }),
                        hint,
                    ))
                    .child(action_hint(
                        control(
                            "remove",
                            "Remove queued message",
                            removable,
                            "Remove from queue",
                        )
                        .child(action_icon("x"))
                        .when(removable, |s| {
                            s.on_click(cx.listener(move |this, _, window, cx| {
                                this.request(Request::Edit(id, Edit::RemoveQueued(key)));
                                // The focused button leaves the timeline with its row.
                                // Give typing back to the draft unless another input owns it.
                                if !blocked && editing.is_none() && this.selected == Some(id) {
                                    this.focus_composer(window, cx);
                                    if this.near_bottom() && !this.finding_thread() {
                                        this.timeline.scroll_to_bottom();
                                    }
                                    cx.notify();
                                }
                            }))
                        }),
                        "Remove from queue",
                    ));
            }
            list = list.child(
                col()
                    .id(format!("queued-{key}"))
                    .group("queued")
                    .w_full()
                    .min_w_0()
                    .flex_none()
                    .gap(px(4.))
                    .aria_label(format!("Queued message {} of {count}, not sent", i + 1))
                    .child(bubble)
                    .child(controls),
            );
        }
        let mut result = col()
            .min_w_0()
            .w_full()
            .flex_none()
            .gap(px(8.))
            .pb(px(16.))
            .child(list);
        if count > 3 {
            result = result.child(
                row()
                    .id("queue-expand")
                    .focusable()
                    .tab_stop(true)
                    .focus_visible(|s| s.shadow(self.inset_focus_ring(0.)))
                    .self_end()
                    .pr(px(4.))
                    .cursor_pointer()
                    .aria_expanded(expanded)
                    .gap(px(3.))
                    .text_size(px(12.))
                    .line_height(px(16.))
                    .text_color(self.dim())
                    .hover(|s| s.text_color(self.fg()))
                    .child(if expanded {
                        "Show fewer".to_owned()
                    } else {
                        format!("Show all {count} queued")
                    })
                    .child(
                        icon(if expanded {
                            "chevron-up"
                        } else {
                            "chevron-down"
                        })
                        .size(px(14.)),
                    )
                    .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.queue.expanded.remove(&id) {
                            this.queue.expanded.insert(id);
                            this.timeline.scroll_to_bottom();
                        }
                        cx.notify();
                    })),
            );
        }
        if let Some(edit) = self.queue.edits.get(&id)
            && edit.pending.is_none()
            && !thread.queue.contains(&edit.original)
        {
            result = result.child(
                row()
                    .gap(px(6.))
                    .text_size(px(12.))
                    .text_color(self.dim())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child("Queued message changed or left the queue."),
                    )
                    .child(
                        row()
                            .id("recover-queue-edit")
                            .cursor_pointer()
                            .text_color(self.fg())
                            .child("Add to draft")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.recover_queued(id, window, cx)
                            })),
                    )
                    .child(
                        row()
                            .id("discard-queue-edit")
                            .cursor_pointer()
                            .child("Cancel")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.cancel_queue_edit(id, window, cx)
                            })),
                    ),
            );
        }
        result
    }
}
