use super::*;

#[derive(Clone, Copy, PartialEq)]
pub(in crate::ui) enum Operation {
    Settle,
    Snooze(Option<i64>),
    Unpin,
    Regenerate,
    SetUnread(bool),
    Delete,
}

impl Operation {
    pub(in crate::ui) fn applies(self, t: &Thread) -> bool {
        match self {
            Self::Settle => t.section != Section::Settled,
            Self::Unpin => t.underlying_section() == Section::Pinned,
            Self::SetUnread(_) => t.can_mark_read(),
            _ => true,
        }
    }
}

pub(in crate::ui) type ThreadKey = (Option<EntityId>, Id);

#[derive(Default)]
pub(in crate::ui) struct Selection {
    anchor: Option<ThreadKey>,
    // A drop into an editor follows selection order, even when the user
    // selected the bottom row first. Keep membership cheap for row paint.
    marked: HashMap<ThreadKey, usize>,
    next: usize,
    pub(super) pointer_row: Option<Id>,
    pub(super) pointer_focus: Option<Id>,
    pub(super) keyboard_row: Option<Id>,
    // Keep the exact IDs the menu was opened on. Neither scrolling nor an
    // incoming row should change the targets of a destructive confirmation.
    targets: Vec<ThreadKey>,
    pub(in crate::ui) menu_row: Option<ThreadKey>,
    // Keep the full drop destination while confirming an unpin.
    pub(in crate::ui) pending_drop: Option<(Id, Box<Request>)>,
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
        self.pending_drop = None;
        self.menu_row = None;
        self.targets.clear();
    }

    pub(in crate::ui) fn remove(&mut self, id: Id) {
        self.marked.remove(&(None, id));
        self.anchor.take_if(|a| *a == (None, id));
        // Leave any open confirmation's targets frozen. The action will
        // reject the whole list if a thread has disappeared.
    }

    pub(in crate::ui) fn is_empty(&self) -> bool {
        self.marked.is_empty()
    }

    pub(in crate::ui) fn fingerprint(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.next.hash(&mut h);
        self.marked.len().hash(&mut h);
        self.anchor.hash(&mut h);
        self.pointer_row.hash(&mut h);
        self.pointer_focus.hash(&mut h);
        self.keyboard_row.hash(&mut h);
        self.menu_row.hash(&mut h);
        self.targets.hash(&mut h);
        h.finish()
    }

    pub(super) fn contains(&self, key: ThreadKey) -> bool {
        self.marked.contains_key(&key)
    }

    pub(super) fn context_threads(&self, source: ThreadKey) -> Vec<ThreadKey> {
        if !self.contains(source) {
            return vec![source];
        }
        let mut ids = self.marked.keys().copied().collect::<Vec<_>>();
        ids.sort_unstable_by_key(|id| self.marked[id]);
        ids
    }

    fn mark(&mut self, id: ThreadKey) {
        self.marked.entry(id).or_insert_with(|| {
            self.next += 1;
            self.next
        });
    }

    pub(in crate::ui) fn is_bulk_menu(&self, menu: Menu) -> bool {
        if self.targets.is_empty() {
            return false;
        }
        match menu {
            Menu::Thread(id) => self.menu_row == Some((None, id)),
            Menu::HostThread(host, id) => self.menu_row == Some((Some(host), id)),
            Menu::Field(Field::Wake(id)) => self.menu_row.is_some_and(|(_, thread)| thread == id),
            _ => false,
        }
    }

    pub(in crate::ui) fn target_count(&self) -> usize {
        self.targets.len()
    }

    fn toggle(&mut self, id: ThreadKey, open: Option<ThreadKey>) {
        if self.is_empty()
            && let Some(open) = open.filter(|other| *other != id)
        {
            self.mark(open);
        }
        if !self.contains(id) {
            self.mark(id);
            self.anchor = Some(id);
        } else {
            self.marked.remove(&id);
            self.anchor.take_if(|a| *a == id);
        }
    }

    fn range(&mut self, id: ThreadKey, open: Option<ThreadKey>, order: &[ThreadKey]) {
        let anchor = self
            .anchor
            .or_else(|| self.is_empty().then_some(open).flatten());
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
    pub(in crate::ui) fn is_unread(&self, id: Id) -> bool {
        self.state
            .threads
            .iter()
            .find(|t| t.id == id)
            .is_some_and(|t| self.thread_unread(t))
    }

    pub(super) fn thread_unread(&self, t: &Thread) -> bool {
        t.can_mark_read()
            && t.unread
                .unwrap_or_else(|| self.pref_on(&format!("unread.{}", t.id), false))
    }

    pub(in crate::ui) fn set_unread(&mut self, id: Id, unread: bool) {
        if self.is_unread(id) == unread
            || self.disconnected
            || self
                .state
                .client_scopes
                .as_ref()
                .is_some_and(|s| !s.contains(&g3_server::transport::pairing::Scope::Operate))
        {
            return;
        }
        let Some(t) = self
            .state
            .threads
            .iter()
            .find(|t| t.id == id && t.can_mark_read())
        else {
            return;
        };
        if t.unread.is_some() {
            self.request(Request::Edit(
                id,
                Edit::SetUnread {
                    turn: t.latest_turn,
                    unread,
                },
            ));
        } else {
            let key = format!("unread.{id}");
            if unread {
                self.state.options.preferences.insert(key, "true".into());
            } else {
                self.state.options.preferences.remove(&key);
            }
            self.save_settings();
        }
    }

    fn selectable_order(&self, cx: &App) -> Vec<ThreadKey> {
        let others = self.other_hosts(cx);
        let drafts = self
            .sidebar_cards(others.iter().copied())
            .into_iter()
            .filter(|c| c.thread.unsent)
            .map(|c| c.row())
            .collect::<HashSet<_>>();
        self.ordered_rows(&others)
            .into_iter()
            .filter(|row| !drafts.contains(row))
            .filter_map(Row::thread_key)
            .collect()
    }

    pub(super) fn extend_thread_selection(
        &mut self,
        key: ThreadKey,
        mods: Modifiers,
        cx: &App,
    ) -> bool {
        let toggle = if cfg!(target_os = "macos") {
            mods.platform
        } else {
            mods.control
        };
        if !(toggle || mods.shift) || self.thread_search.active(cx) {
            return false;
        }
        let order = self.selectable_order(cx);
        if !order.contains(&key) {
            return false;
        }
        let open = self
            .selected
            .map(|id| (None, id))
            .filter(|key| order.contains(key));
        self.thread_selection.dismiss();
        self.thread_selection.pointer_focus = None;
        self.thread_selection.keyboard_row = None;
        self.thread_selection.pointer_row = key.0.is_none().then_some(key.1);
        if toggle {
            self.thread_selection.toggle(key, open);
        } else {
            self.thread_selection.range(key, open, &order);
        }
        true
    }

    pub(in crate::ui) fn prepare_thread_menu(&mut self, menu: Menu, cx: &App) {
        match menu {
            Menu::Thread(id) | Menu::HostThread(_, id) => {
                self.thread_selection.dismiss();
                let host = if let Menu::HostThread(host, _) = menu {
                    Some(host)
                } else {
                    None
                };
                let key = (host, id);
                self.thread_selection.menu_row = Some(key);
                if self.thread_selection.contains(key) && !self.thread_search.active(cx) {
                    let visible = self
                        .selectable_order(cx)
                        .into_iter()
                        .collect::<HashSet<_>>();
                    self.thread_selection.targets = self
                        .thread_selection
                        .context_threads(key)
                        .into_iter()
                        .filter(|key| visible.contains(key))
                        .collect();
                }
            }
            Menu::ConfirmSelection(_) => {}
            Menu::Field(Field::Wake(_)) if self.thread_selection.is_bulk_menu(menu) => {}
            _ => self.thread_selection.dismiss(),
        }
    }

    // Resolve a frozen list only against its original clients. A reconnect or
    // a removed conversation invalidates the entire action before any writes.
    pub(super) fn resolve_threads<'a>(
        &'a self,
        keys: &[ThreadKey],
        cx: &'a App,
    ) -> Option<Vec<Card<'a>>> {
        let targets = keys.iter().copied().collect::<HashSet<_>>();
        let mut found = HashMap::new();
        let owners = std::iter::once((None, self)).chain(
            self.other_hosts(cx)
                .into_iter()
                .map(|(host, owner)| (Some(host), owner)),
        );
        for (host, owner) in owners.filter(|(_, owner)| owner.writable_host()) {
            for thread in &owner.state.threads {
                let key = (host, thread.id);
                if !thread.unsent && thread.section != Section::Archived && targets.contains(&key) {
                    found.insert(
                        key,
                        Card {
                            owner,
                            thread,
                            host,
                        },
                    );
                }
            }
        }
        keys.iter().map(|key| found.remove(key)).collect()
    }

    pub(in crate::ui) fn selection_count(&self, op: Operation, cx: &App) -> usize {
        if op == Operation::Delete {
            return self.thread_selection.target_count();
        }
        self.resolve_threads(&self.thread_selection.targets, cx)
            .unwrap_or_default()
            .iter()
            .filter(|c| op.applies(c.thread))
            .count()
    }

    fn joinable_groups(&self, cx: &App) -> Vec<ThreadGroup> {
        let Some(targets) = self.resolve_threads(&self.thread_selection.targets, cx) else {
            return vec![];
        };
        self.listed_groups(cx)
            .into_iter()
            .filter(|group| targets.iter().any(|c| c.group_id() != Some(group.id)))
            .collect()
    }

    pub(in crate::ui) fn selection_groups(
        &self,
        cx: &App,
        mut add: impl FnMut(&'static str, &str, &str, Act),
    ) {
        let ids = self.thread_selection.targets.clone();
        for group in self.joinable_groups(cx) {
            add(
                "list-tree",
                &group.name,
                "",
                GroupAction::Join(ids.clone(), group.clone()).into(),
            );
        }
        add("plus", "New group…", "", GroupAction::Choose(ids).into());
    }

    pub(in crate::ui) fn selection_menu(
        &self,
        id: Id,
        cx: &App,
        mut add: impl FnMut(&'static str, &str, &str, Act),
    ) {
        use Operation::*;
        let Some(targets) = self.resolve_threads(&self.thread_selection.targets, cx) else {
            add(
                "triangle-alert",
                "Selection no longer available",
                "",
                Act::Unavailable,
            );
            return;
        };
        let count = |op: Operation| targets.iter().filter(|c| op.applies(c.thread)).count();
        let action = |op| match op {
            Delete
                if targets
                    .iter()
                    .any(|c| c.owner.pref_on("confirm-delete", true)) =>
            {
                Act::Menu(Menu::ConfirmSelection(op))
            }
            Unpin
                if targets
                    .iter()
                    .any(|c| op.applies(c.thread) && c.owner.pref_on("confirm-unpin", false)) =>
            {
                Act::Menu(Menu::ConfirmSelection(op))
            }
            _ => Act::ApplySelection(op),
        };
        let n = self.thread_selection.target_count();
        let pinned = count(Unpin);
        if pinned > 0 {
            add("pin-off", &format!("Unpin ({pinned})"), "", action(Unpin));
        }
        if targets.iter().all(|c| {
            !c.owner
                .questions
                .get(&c.thread.id)
                .is_some_and(chat::inline_approval)
        }) {
            add(
                "clock",
                &format!("Snooze ({n})"),
                "›",
                Act::Menu(Menu::Snooze(id)),
            );
        }
        if count(Settle) != 0 {
            add(
                "check",
                &format!("Settle ({})", count(Settle)),
                "",
                action(Settle),
            );
        }
        add(
            "refresh-cw",
            &format!("Regenerate titles ({n})"),
            "",
            action(Regenerate),
        );
        let eligible = count(SetUnread(true));
        if eligible > 0 {
            let mark_read = targets.iter().any(|c| c.owner.thread_unread(c.thread));
            let label = if mark_read {
                "Mark read"
            } else {
                "Mark unread"
            };
            add(
                "circle",
                &format!("{label} ({eligible})"),
                "",
                action(SetUnread(!mark_read)),
            );
        }
        if targets
            .iter()
            .all(|c| c.owner.groups_enabled() && c.thread.can_group())
        {
            let grouped = targets.iter().any(|c| c.group_id().is_some());
            let ids = self.thread_selection.targets.clone();
            if self.joinable_groups(cx).is_empty() {
                add(
                    "list-tree",
                    if grouped {
                        "Move to group…"
                    } else {
                        "Add to group…"
                    },
                    "",
                    GroupAction::Choose(ids.clone()).into(),
                );
            } else {
                add(
                    "list-tree",
                    if grouped {
                        "Move to group"
                    } else {
                        "Add to group"
                    },
                    "›",
                    Act::Menu(Menu::SelectionGroups),
                );
            }
            if grouped {
                add(
                    "ungroup",
                    "Remove from group",
                    "",
                    GroupAction::Remove(ids).into(),
                );
            }
        }
        add("trash", &format!("Delete ({n})"), "", action(Delete));
    }

    pub(in crate::ui) fn apply_thread_selection(
        &mut self,
        op: Operation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use Operation::*;
        let Some(cards) = self.resolve_threads(&self.thread_selection.targets, cx) else {
            self.toast = Some("The thread list changed. Select the threads again.".into());
            return;
        };
        let mut targets = Vec::new();
        for card in cards {
            let owner = card.owner;
            let id = card.thread.id;
            if !op.applies(card.thread) {
                continue;
            }
            if (op == Delete
                && (card.thread.has_live_provider()
                    || owner.submissions.values().any(|s| s.0 == id)
                    || owner.rewinding.values().any(|t| *t == id)
                    || owner.drafts.contains_key(&id)))
                || (matches!(op, Snooze(_))
                    && owner.questions.get(&id).is_some_and(chat::inline_approval))
            {
                self.toast = Some("Wait for pending thread activity to finish.".into());
                return;
            }
            if card.host.is_some()
                && matches!(op, Delete | Settle | Snooze(_))
                && owner
                    .docs
                    .get(&id)
                    .is_some_and(|d| d.dirty(cx) || d.reviewing(cx))
            {
                self.toast = Some("Save or discard the open file on that machine first.".into());
                return;
            }
            targets.push((card.host, id));
        }
        if matches!(op, Delete | Settle | Snooze(_))
            && !targets
                .iter()
                .all(|(host, id)| host.is_some() || self.guard_document(*id, window, cx))
        {
            return;
        }
        self.thread_selection.clear();
        // Process the open thread last so advancing skips the other moved rows.
        targets.sort_by_key(|&(host, id)| host.is_none() && Some(id) == self.selected);
        let exclude = targets.iter().copied().collect::<HashSet<_>>();
        for (host, id) in targets {
            if let Some(host) = host {
                if let Some(view) = self.other_host(host, cx) {
                    self.update_sidebar_owner(&view, cx, |owner, _| {
                        owner.apply_member_operation(id, op, false, &exclude)
                    });
                }
            } else {
                self.apply_member_operation(id, op, true, &exclude);
            }
        }
    }

    fn apply_member_operation(
        &mut self,
        id: Id,
        op: Operation,
        leave: bool,
        exclude: &HashSet<ThreadKey>,
    ) {
        use Operation::*;
        match op {
            Settle => self.submit_organization_excluding(
                id,
                Edit::Organize(Section::Settled, None),
                leave,
                exclude,
            ),
            Snooze(wake) => self.submit_organization_excluding(
                id,
                Edit::Organize(Section::Snoozed, wake),
                leave,
                exclude,
            ),
            Unpin => self.submit_organization(id, Edit::Unpin, false),
            Regenerate => self.request(Request::Edit(id, Edit::RegenerateTitle)),
            Delete => self.request(Request::Edit(id, Edit::Delete)),
            SetUnread(unread) => self.set_unread(id, unread),
        }
    }
}
