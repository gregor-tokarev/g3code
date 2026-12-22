use super::*;

struct Change {
    host: EntityId,
    thread: Id,
    prior: (Section, Option<i64>),
    next: (Section, Option<i64>),
    leave: bool,
    following: Vec<selection::ThreadKey>,
    label: &'static str,
    discarded: Option<Discarded>,
}

struct Discarded {
    revision: u64,
    text: String,
    files: Vec<PathBuf>,
    restoring: bool,
}

// Request serials are local to a client. Acknowledged sidebar actions
// belong to the window and may cover several machines in the same group.
#[derive(Default)]
pub(in crate::ui) struct ThreadUndo {
    pending: HashMap<u64, Change>,
    history: UndoHistory,
}

#[derive(Default, Clone)]
pub(in crate::ui) struct UndoHistory(std::rc::Rc<std::cell::RefCell<Recent>>);
impl Global for UndoHistory {}

#[derive(Default)]
struct Recent {
    changes: Vec<Change>,
    revision: u64,
    claimed: bool,
}

impl ThreadUndo {
    pub(in crate::ui) fn for_window(cx: &App) -> Self {
        Self {
            pending: Default::default(),
            history: cx.global::<UndoHistory>().clone(),
        }
    }

    pub(in crate::ui) fn claimed(&self) -> bool {
        let history = self.history.0.borrow();
        history.claimed && !history.changes.is_empty()
    }

    pub(in crate::ui) fn release_claim(&self) {
        self.history.0.borrow_mut().claimed = false;
    }

    pub(in crate::ui) fn fingerprint(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.history.0.borrow().revision.hash(&mut h);
        self.claimed().hash(&mut h);
        self.pending.len().hash(&mut h);
        self.latest_group().hash(&mut h);
        h.finish()
    }

    pub(in crate::ui) fn active(&self) -> bool {
        !self.history.0.borrow().changes.is_empty()
    }

    pub(in crate::ui) fn changed(
        &mut self,
        host: EntityId,
        id: Id,
        section: Section,
        wake: Option<i64>,
    ) {
        self.history.0.borrow_mut().changes.retain(|entry| {
            entry.host != host || entry.thread != id || entry.next == (section, wake)
        });
    }

    fn latest_group(&self) -> Option<(&'static str, usize)> {
        let history = self.history.0.borrow();
        let latest = history.changes.last()?.label;
        Some((
            latest,
            history
                .changes
                .iter()
                .rev()
                .take_while(|entry| entry.label == latest)
                .count(),
        ))
    }
}

impl Workspace {
    pub(in crate::ui) fn discard_draft(
        &mut self,
        id: Id,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(t) = self.state.threads.iter().find(|t| t.id == id) else {
            return;
        };
        // Only a new terminal-only card needs the thread deletion dialog.
        // The X on an existing conversation discards just its follow-up.
        if t.unsent && self.consoles.iter().any(|console| console.thread == id) {
            self.act(Act::Menu(Menu::ConfirmDelete(id)), window, cx);
            return;
        }
        if !t.unsent
            && ((self.selected == Some(id) && self.is_foreground(cx))
                || (t.draft.is_empty() && t.draft_files.is_empty()))
        {
            return;
        }
        if self.drafts.contains_key(&id)
            || self.submissions.values().any(|send| send.0 == id)
            || self
                .thread_undo
                .pending
                .values()
                .any(|change| change.thread == id)
        {
            self.toast = Some("Wait for the draft to finish saving.".into());
            self.save_draft_for(id);
            return;
        }
        let edit = Edit::ReplaceUnsent {
            revision: t.revision,
            text: String::new(),
            files: Vec::new(),
        };
        match self.client.send(Request::Edit(id, edit)) {
            Ok(serial) => {
                self.thread_undo.pending.insert(
                    serial,
                    Change {
                        host: self.host_id,
                        thread: id,
                        prior: (t.section, t.wake),
                        next: (t.section, t.wake),
                        leave: false,
                        following: vec![],
                        label: "Discarded",
                        discarded: Some(Discarded {
                            revision: t.revision,
                            text: t.draft.clone(),
                            files: t.draft_files.clone(),
                            restoring: false,
                        }),
                    },
                );
            }
            Err(e) => self.toast = Some(e.to_string()),
        }
    }

    pub(in crate::ui) fn organize_thread(
        &mut self,
        id: Id,
        section: Section,
        wake: Option<i64>,
        leave: bool,
    ) {
        self.submit_organization(id, Edit::Organize(section, wake), leave);
    }

    pub(in crate::ui) fn submit_organization(&mut self, id: Id, edit: Edit, leave: bool) {
        self.submit_organization_excluding(id, edit, leave, &HashSet::new());
    }

    pub(super) fn submit_organization_excluding(
        &mut self,
        id: Id,
        edit: Edit,
        leave: bool,
        exclude: &HashSet<selection::ThreadKey>,
    ) {
        let Some(thread) = self.state.threads.iter().find(|thread| thread.id == id) else {
            return;
        };
        let prior = (thread.section, thread.wake);
        let (section, wake) = match edit {
            Edit::Organize(section, wake) => (section, wake),
            Edit::Unpin if thread.section == Section::Snoozed => prior,
            Edit::Unpin => (Section::Active, None),
            Edit::Place { section, .. } => (section, None),
            _ => return,
        };
        let unpin = matches!(edit, Edit::Unpin);
        let label = match section {
            _ if unpin => "Unpinned",
            Section::Settled => "Settled",
            Section::Archived => "Archived",
            Section::Snoozed => "Snoozed",
            Section::Active if prior.0 == Section::Pinned => "Unpinned",
            _ => "",
        };
        let req = Request::Edit(id, edit);
        if label.is_empty() || (!unpin && prior == (section, wake)) {
            self.request(req);
            return;
        }
        if self
            .thread_undo
            .pending
            .values()
            .any(|change| change.thread == id)
        {
            return;
        }
        let leave = leave && self.selected == Some(id);
        let following = if leave {
            self.following_sidebar_threads(id)
                .into_iter()
                .filter(|key| !exclude.contains(key))
                .collect()
        } else {
            vec![]
        };
        match self.client.send(req) {
            Ok(serial) => {
                self.thread_undo.pending.insert(
                    serial,
                    Change {
                        host: self.host_id,
                        thread: id,
                        prior,
                        next: (section, wake),
                        leave,
                        following,
                        label,
                        discarded: None,
                    },
                );
            }
            Err(e) => self.toast = Some(e.to_string()),
        }
    }

    pub(in crate::ui) fn organization_reply(
        &mut self,
        serial: u64,
        event: &api::Event,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(mut change) = self.thread_undo.pending.remove(&serial) else {
            return;
        };
        let id = change.thread;
        if let Some(discarded) = &mut change.discarded {
            let api::Event::Thread(updated) = event else {
                return;
            };
            discarded.revision = updated.revision;
            if !self.drafts.contains_key(&id)
                && !self.submissions.values().any(|send| send.0 == id)
                && !self
                    .state
                    .threads
                    .iter()
                    .any(|t| t.id == id && t.revision > updated.revision)
            {
                self.attachments.insert(id, updated.draft_files.clone());
                if self.selected == Some(id) && self.queue.input(id).is_none() {
                    if updated.unsent {
                        self.selected_draft_preview =
                            self.draft_preview(updated).map(|text| (id, text));
                    }
                    self.composer.update(cx, |input, cx| {
                        input.set_value(self.draft_content(updated.draft.clone()), window, cx)
                    });
                    self.sync_composer_text_state(cx);
                    self.completion = None;
                }
            }
            if discarded.restoring {
                return;
            }
        } else if !matches!(event, api::Event::Ok) {
            return;
        }
        if change.leave
            && self.is_foreground(cx)
            && self.selected == Some(id)
            && self.pending.is_none()
        {
            // A second client may have archived or parked the next row while
            // this request was in flight. Advance only after a successful reply.
            let visible = self
                .sidebar_cards(self.other_hosts(cx))
                .into_iter()
                .filter(|card| {
                    !card.thread.unsent
                        && matches!(card.thread.section, Section::Active | Section::Pinned)
                })
                .map(|card| (card.host, card.thread.id))
                .collect::<HashSet<_>>();
            let next = change
                .following
                .iter()
                .copied()
                .find(|key| visible.contains(key));
            if let Some((host, id)) = next {
                if let Some(host) = host {
                    self.act(Act::HostThread(host, id), window, cx);
                } else {
                    self.select(id, true, window, cx);
                }
            } else {
                self.new_thread(self.current().and_then(|thread| thread.project), window, cx);
            }
        }
        change.following.clear();
        let shared = self.thread_undo.history.clone();
        let revision = {
            let mut history = shared.0.borrow_mut();
            history
                .changes
                .retain(|entry| entry.host != self.host_id || entry.thread != id);
            history.changes.push(change);
            history.claimed = true;
            history.revision += 1;
            history.revision
        };
        self.refresh_foreground(cx);
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(5))
                .await;
            if shared.0.borrow().revision == revision {
                shared.0.borrow_mut().changes.clear();
                let _ = this.update(cx, |this, cx| this.refresh_foreground(cx));
            }
        })
        .detach();
    }

    pub(in crate::ui) fn undo_thread_action(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((_, count)) = self.thread_undo.latest_group() else {
            return;
        };
        let group = {
            let mut history = self.thread_undo.history.0.borrow_mut();
            let first = history.changes.len() - count;
            history.changes.split_off(first)
        };
        let mut restore = None;
        for change in group {
            if change.host == self.host_id {
                if let Some(id) = self.restore_change(change) {
                    restore = Some(id);
                }
            } else if let Some(view) = self.other_host(change.host, cx) {
                self.update_sidebar_owner(&view, cx, |owner, _| {
                    owner.restore_change(change);
                });
            } else {
                self.toast = Some("Reconnect the machine to view this thread.".into());
            }
        }
        if let Some(id) = restore {
            self.select(id, true, window, cx);
        }
    }

    fn restore_change(&mut self, mut change: Change) -> Option<Id> {
        if let Some(draft) = &mut change.discarded {
            if self.drafts.contains_key(&change.thread)
                || self
                    .submissions
                    .values()
                    .any(|send| send.0 == change.thread)
            {
                self.toast = Some("The draft has new content.".into());
                return None;
            }
            let edit = Edit::ReplaceUnsent {
                revision: draft.revision,
                text: std::mem::take(&mut draft.text),
                files: std::mem::take(&mut draft.files),
            };
            match self.client.send(Request::Edit(change.thread, edit)) {
                Ok(serial) => {
                    draft.restoring = true;
                    self.thread_undo.pending.insert(serial, change);
                }
                Err(e) => self.toast = Some(e.to_string()),
            }
            return None;
        }
        if self.state.threads.iter().any(|thread| {
            thread.id == change.thread && (thread.section, thread.wake) == change.next
        }) {
            // Returning each pin to the front would reverse a batch and
            // move a single unpinned thread ahead of its former neighbours.
            let edit = if change.label == "Unpinned"
                || change.prior.0 == Section::Pinned && change.next.0 != Section::Snoozed
            {
                Edit::RestorePin {
                    from: change.next.0,
                    wake: change.next.1,
                }
            } else {
                Edit::Organize(change.prior.0, change.prior.1)
            };
            self.request(Request::Edit(change.thread, edit));
            if change.leave && change.next.0 == Section::Archived {
                return Some(change.thread);
            }
        }
        None
    }

    pub(in crate::ui) fn thread_undo_notice(&self, cx: &Context<Self>) -> Option<Div> {
        let (label, count) = self.thread_undo.latest_group()?;
        let key = self.binding("thread.undo");
        let action = if key.is_empty() {
            "Undo".to_owned()
        } else {
            let label = shortcuts::label(key);
            let compact = if cfg!(target_os = "macos") {
                label.replace("Cmd+", "⌘")
            } else {
                label
            };
            format!("{compact} to undo")
        };
        let noun = match (label == "Discarded", count == 1) {
            (true, true) => "draft",
            (true, false) => "drafts",
            (false, true) => "thread",
            (false, false) => "threads",
        };
        let summary = format!("{label} {count} {noun},");
        let aria = format!("{summary} {action}");
        Some(
            div().flex_none().px(px(8.)).pt(px(6.)).child(
                row()
                    .id("thread-undo-notice")
                    .w_full()
                    .min_w_0()
                    .flex_wrap()
                    .gap_x(px(4.))
                    .px(px(8.))
                    .py(px(6.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(self.edge())
                    .bg(self.sidebar_control_surface())
                    .text_size(px(11.))
                    .line_height(px(16.))
                    .child(div().text_color(self.dim()).child(summary))
                    .child(
                        self.button_base("undo-thread", Act::UndoThread, cx)
                            .aria_label(aria)
                            .h_auto()
                            .p_0()
                            .rounded(px(3.))
                            .text_size(px(11.))
                            .line_height(px(16.))
                            .text_color(self.fg())
                            .hover(|s| s.underline())
                            .child(action),
                    ),
            ),
        )
    }
}
