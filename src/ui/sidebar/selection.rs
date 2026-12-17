use super::*;

#[derive(Clone, Copy, PartialEq)]
pub(in crate::ui) enum Operation {
    Settle,
    Snooze(Option<i64>),
    Unpin,
    Regenerate,
    MarkUnread,
    Delete,
}

impl Operation {
    pub(in crate::ui) fn applies(self, t: &Thread) -> bool {
        match self {
            Self::Settle => t.underlying_section() != Section::Settled,
            Self::Unpin => t.underlying_section() == Section::Pinned,
            Self::MarkUnread => !t.running && t.has_completed_run == Some(true),
            _ => true,
        }
    }
}

#[derive(Default)]
pub(in crate::ui) struct Selection {
    anchor: Option<Id>,
    // A drop into an editor follows selection order, even when the user
    // selected the bottom row first. Keep membership cheap for row paint.
    marked: HashMap<Id, usize>,
    next: usize,
    pub(super) pointer_row: Option<Id>,
    pub(super) pointer_focus: Option<Id>,
    pub(super) keyboard_row: Option<Id>,
    // Keep the exact IDs the menu was opened on. Neither scrolling nor an
    // incoming row should change the targets of a destructive confirmation.
    targets: Vec<Id>,
    pub(in crate::ui) menu_row: Option<Id>,
}

impl Selection {
    pub(in crate::ui) fn clear(&mut self) {
        self.marked.clear();
        self.next = 0;
        self.anchor = None;
        self.pointer_row = None;
        self.pointer_focus = None;
        self.keyboard_row = None;
        self.dismiss();
    }

    pub(in crate::ui) fn dismiss(&mut self) {
        self.menu_row = None;
        self.targets.clear();
    }

    pub(in crate::ui) fn remove(&mut self, id: Id) {
        self.marked.remove(&id);
        self.anchor.take_if(|a| *a == id);
        // Leave any open confirmation's targets frozen. The action will
        // reject the whole list if a thread has disappeared.
    }

    pub(in crate::ui) fn is_empty(&self) -> bool {
        self.marked.is_empty()
    }

    pub(in crate::ui) fn fingerprint(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.marked.len().hash(&mut h);
        self.anchor.hash(&mut h);
        self.pointer_row.hash(&mut h);
        self.pointer_focus.hash(&mut h);
        self.keyboard_row.hash(&mut h);
        self.menu_row.hash(&mut h);
        self.targets.len().hash(&mut h);
        h.finish()
    }

    pub(super) fn contains(&self, id: Id) -> bool {
        self.marked.contains_key(&id)
    }

    pub(super) fn context_threads(&self, source: Id) -> Vec<Id> {
        if !self.contains(source) {
            return vec![source];
        }
        let mut ids = self.marked.keys().copied().collect::<Vec<_>>();
        ids.sort_unstable_by_key(|id| self.marked[id]);
        ids
    }

    fn mark(&mut self, id: Id) {
        self.marked.entry(id).or_insert_with(|| {
            self.next += 1;
            self.next
        });
    }

    pub(in crate::ui) fn has_targets(&self, id: Id) -> bool {
        self.targets.contains(&id)
    }

    pub(in crate::ui) fn target_count(&self) -> usize {
        self.targets.len()
    }

    fn toggle(&mut self, id: Id, open: Option<Id>) {
        if self.marked.is_empty()
            && let Some(other) = open.filter(|current| *current != id)
        {
            self.mark(other);
        }
        if !self.contains(id) {
            self.mark(id);
            self.anchor = Some(id);
        } else {
            self.marked.remove(&id);
            self.anchor.take_if(|a| *a == id);
        }
    }

    fn range(&mut self, id: Id, open: Option<Id>, order: &[Id]) {
        let anchor = if self.is_empty() { open } else { self.anchor };
        let index = |id| order.iter().position(|row| *row == id);
        if let (Some(a), Some(b)) = (anchor.and_then(index), index(id)) {
            for &row in &order[a.min(b)..=a.max(b)] {
                self.mark(row);
            }
            self.anchor = anchor;
        } else {
            self.anchor = Some(id);
            self.mark(id);
        }
    }
}

impl Workspace {
    pub(super) fn extend_thread_selection(&mut self, id: Id, mods: Modifiers) -> bool {
        let toggle = if cfg!(target_os = "macos") {
            mods.platform
        } else {
            mods.control
        };
        if !(toggle || mods.shift) {
            return false;
        }
        let drafts = self
            .state
            .threads
            .iter()
            .filter(|t| t.unsent)
            .map(|t| t.id)
            .collect::<HashSet<_>>();
        if drafts.contains(&id) {
            return false;
        }
        let mut order = self.shortcut_rows();
        order.retain(|row| !drafts.contains(row));
        let open = self.selected.filter(|id| order.contains(id));
        self.thread_selection.dismiss();
        self.thread_selection.pointer_focus = None;
        self.thread_selection.keyboard_row = None;
        self.thread_selection.pointer_row = Some(id);
        if toggle {
            self.thread_selection.toggle(id, open);
        } else {
            self.thread_selection.range(id, open, &order);
        }
        true
    }

    pub(in crate::ui) fn prepare_thread_menu(&mut self, menu: Menu, cx: &App) {
        let selection = &mut self.thread_selection;
        match menu {
            Menu::Thread(id) => {
                selection.dismiss();
                selection.menu_row = Some(id);
                if selection.contains(id) && !self.thread_search.active(cx) {
                    selection.targets = self
                        .state
                        .threads
                        .iter()
                        .filter(|t| {
                            !t.unsent && t.section != Section::Archived && selection.contains(t.id)
                        })
                        .map(|t| t.id)
                        .collect();
                }
            }
            Menu::ConfirmSelection(_) => {}
            Menu::Field(Field::Wake(id)) if selection.menu_row == Some(id) => {}
            _ => selection.dismiss(),
        }
    }

    pub(in crate::ui) fn selection_menu(
        &self,
        id: Id,
        mut add: impl FnMut(&'static str, &str, &str, Act),
    ) {
        use Operation::*;
        let targets: Vec<_> = self
            .state
            .threads
            .iter()
            .filter(|t| self.thread_selection.has_targets(t.id))
            .collect();
        let count = |op: Operation| targets.iter().filter(|t| op.applies(t)).count();
        let action = |op| match op {
            Delete if self.pref_on("confirm-delete", true) => Act::Menu(Menu::ConfirmSelection(op)),
            Unpin if self.pref_on("confirm-unpin", false) => Act::Menu(Menu::ConfirmSelection(op)),
            _ => Act::ApplySelection(op),
        };
        let n = self.thread_selection.target_count();
        let pinned = count(Unpin);
        if pinned > 0 {
            add("pin-off", &format!("Unpin ({pinned})"), "", action(Unpin));
        }
        add(
            "check",
            &format!("Settle ({})", count(Settle)),
            "",
            action(Settle),
        );
        if targets
            .iter()
            .all(|t| !self.questions.get(&t.id).is_some_and(chat::inline_approval))
        {
            add(
                "clock",
                &format!("Snooze ({n})"),
                "›",
                Act::Menu(Menu::Snooze(id)),
            );
        }
        let unread = count(MarkUnread);
        if unread > 0 {
            add(
                "circle",
                &format!("Mark unread ({unread})"),
                "",
                action(MarkUnread),
            );
        }
        add(
            "refresh-cw",
            &format!("Regenerate titles ({n})"),
            "",
            action(Regenerate),
        );
        add("trash", &format!("Delete ({n})"), "", action(Delete));
    }

    pub(in crate::ui) fn apply_thread_selection(
        &mut self,
        op: Operation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use Operation::*;
        let mut ids = Vec::new();
        for id in &self.thread_selection.targets {
            let valid = self
                .state
                .threads
                .iter()
                .find(|t| t.id == *id && !t.unsent && t.section != Section::Archived);
            let Some(thread) = valid else {
                self.toast = Some("The thread list changed. Select the threads again.".into());
                return;
            };
            if !op.applies(thread) {
                continue;
            }
            if (op == Delete
                && (thread.running
                    || self.submissions.values().any(|send| send.0 == *id)
                    || self.rewinding.values().any(|t| t == id)
                    || self.drafts.contains_key(id)))
                || (matches!(op, Snooze(_))
                    && self.questions.get(id).is_some_and(chat::inline_approval))
            {
                self.toast = Some("Wait for pending thread activity to finish.".into());
                return;
            }
            ids.push(*id);
        }
        if matches!(op, Delete | Settle | Snooze(_))
            && !ids.iter().all(|id| self.guard_document(*id, window, cx))
        {
            return;
        }
        self.thread_selection.clear();
        // Process the open thread last so advancing skips the other moved rows.
        ids.sort_by_key(|id| Some(*id) == self.selected);
        for id in ids {
            match op {
                Settle => self.organize_thread(id, Section::Settled, None, true),
                Snooze(wake) => self.organize_thread(id, Section::Snoozed, wake, true),
                Unpin => self.submit_organization(id, Edit::Unpin, false),
                Regenerate => self.request(Request::Edit(id, Edit::RegenerateTitle)),
                Delete => self.request(Request::Edit(id, Edit::Delete)),
                MarkUnread => {
                    self.state
                        .options
                        .preferences
                        .insert(format!("unread.{id}"), "true".into());
                }
            }
        }
        if op == MarkUnread {
            self.save_settings();
        }
    }
}
