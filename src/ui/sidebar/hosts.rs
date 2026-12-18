use super::*;

/// A thread ID is meaningful only to its own server. The foreground workspace
/// provides presentation and navigation, while the owner supplies live data.
#[derive(Clone, Copy)]
pub(super) struct Card<'a> {
    pub owner: &'a Workspace,
    pub thread: &'a Thread,
    pub host: Option<EntityId>,
}

impl<'a> Card<'a> {
    pub fn local(owner: &'a Workspace, thread: &'a Thread) -> Self {
        Self {
            owner,
            thread,
            host: None,
        }
    }

    pub fn row(self) -> Row {
        Row::thread(self.host, self.thread.id)
    }

    pub fn draft(self) -> bool {
        self.thread.unsent && !self.owner.setting_up.contains_key(&self.thread.id)
    }

    pub fn selected(self) -> bool {
        self.host.is_none() && self.owner.selected == Some(self.thread.id)
    }

    // Match a repository on the active machine by its grouping key. A
    // similarly named project, or a folder with no remote, stays separate.
    pub fn group(self, active: &Workspace) -> (Option<EntityId>, Option<Id>) {
        let Some(id) = self.thread.project else {
            return (None, None);
        };
        if self.host.is_some()
            && let Some(key) = self
                .owner
                .state
                .projects
                .iter()
                .find(|p| p.id == id)
                .and_then(|p| self.owner.project_group_key(p))
            && let Some(project) = active
                .state
                .projects
                .iter()
                .find(|p| active.project_group_key(p) == Some(key))
        {
            return (None, Some(active.project_group_id(project.id)));
        }
        (self.host, Some(self.owner.project_group_id(id)))
    }
}

impl Workspace {
    pub(super) fn sidebar_cards<'a>(
        &'a self,
        others: impl IntoIterator<Item = (EntityId, &'a Workspace)>,
    ) -> Vec<Card<'a>> {
        let others: Vec<_> = others.into_iter().collect();
        let suppressed = |host: EntityId, owner: &Workspace, thread: &Thread| {
            thread.unsent
                && thread.draft_files.is_empty()
                && owner.attachments.get(&thread.id).is_none_or(Vec::is_empty)
                && thread.linked_pulls.is_empty()
                && !owner.consoles.iter().any(|c| c.thread == thread.id)
                && (self.has_transfer_source(host, thread.id)
                    || others
                        .iter()
                        .any(|(_, ws)| ws.has_transfer_source(host, thread.id)))
        };
        let mut cards = self
            .sidebar_candidates(false)
            .filter(|t| {
                self.in_project_scope(t.project)
                    && (self.selected == Some(t.id) || !suppressed(self.host_id, self, t))
            })
            .map(|thread| Card::local(self, thread))
            .collect::<Vec<_>>();
        for &(host, owner) in &others {
            // A parked workspace's selected conversation and project filter
            // must not hide an unsent prompt or change this sidebar's scope.
            cards.extend(
                owner
                    .sidebar_candidates(true)
                    .filter(|thread| !suppressed(host, owner, thread))
                    .map(|thread| Card {
                        owner,
                        thread,
                        host: Some(host),
                    })
                    .filter(|card| {
                        if self.project_filter.is_empty() {
                            return true;
                        }
                        let (machine, project) = card.group(self);
                        machine.is_none()
                            && self.project_filter.contains(&project.unwrap_or_default())
                    }),
            );
        }
        cards
    }

    pub(super) fn sidebar_candidates(&self, background: bool) -> impl Iterator<Item = &Thread> {
        let parents: HashSet<_> = self
            .state
            .threads
            .iter()
            .filter(|t| t.section != Section::Archived && !t.side_chat)
            .map(|t| t.id)
            .collect();
        self.state.threads.iter().filter(move |t| {
            let selected = !background && self.selected == Some(t.id);
            t.section != Section::Archived
                && (!t.side_chat
                    || selected
                    || self.questions.contains_key(&t.id)
                    || !self.detail_enabled("sideChats")
                    || !t.parent.is_some_and(|id| parents.contains(&id)))
                && (!t.unsent
                    || !t.linked_pulls.is_empty()
                    || self.setting_up.contains_key(&t.id)
                    || (selected
                        && self
                            .selected_draft_preview
                            .as_ref()
                            .is_some_and(|(id, _)| *id == t.id))
                    || self.consoles.iter().any(|c| c.thread == t.id)
                    || (!selected
                        && self.sidebar_has_draft(t)
                        && !(t.draft_files.is_empty()
                            && self.attachments.get(&t.id).is_none_or(Vec::is_empty)
                            && (self.retire_drafts.contains_key(&t.id)
                                || self.retiring_drafts.values().any(|id| *id == t.id)))))
        })
    }

    pub(super) fn sidebar_has_draft(&self, t: &Thread) -> bool {
        !self
            .drafts
            .get(&t.id)
            .map_or(t.draft.as_str(), |d| &d.text)
            .trim()
            .is_empty()
            || !self
                .attachments
                .get(&t.id)
                .unwrap_or(&t.draft_files)
                .is_empty()
    }

    // Background rows are navigation targets. Commands that mutate a thread,
    // including drag and bulk selection, are bound only after opening its host.
    pub(super) fn host_card_target(
        &self,
        element: Stateful<Div>,
        host: EntityId,
        t: &Thread,
        machine: &str,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let id = t.id;
        let label = format!("{} · {machine}", t.title);
        let key = format!("host-{}-{id}", host.as_u64());
        let element = element
            .aria_label(label.clone())
            .focus_visible(|s| s.shadow(self.inset_focus_ring(1.)))
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.act(Act::HostThread(host, id), window, cx);
            }));
        self.placed_hint(element, key.into(), label, Anchor::LeftCenter, cx)
    }

    pub(super) fn compact_host_card(
        &self,
        card: Card<'_>,
        host: EntityId,
        time: String,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let t = card.thread;
        let machine = card.owner.desktop_host_name(cx);
        let snoozed = t.section == Section::Snoozed;
        let element = row()
            .id(format!("host-settled-{}-{}", host.as_u64(), t.id))
            .w_full()
            .flex_none()
            .h(px(36.))
            .px(px(10.))
            .rounded(px(6.))
            .gap(px(10.))
            .cursor_pointer()
            .text_color(self.dim())
            .hover(|s| s.bg(self.sidebar_hover()).text_color(self.fg()))
            .child(card.owner.badge_variant(t.project, 16., true).opacity(0.4))
            .child(div().flex_1().min_w_0().truncate().child(t.title.clone()))
            .child(
                row()
                    .gap(px(4.))
                    .flex_none()
                    .text_size(px(12.))
                    .when(snoozed, |r| r.child(icon("alarm-clock").size(px(12.))))
                    .child(if snoozed {
                        snooze_remaining(t.wake)
                    } else {
                        time
                    }),
            );
        self.host_card_target(element, host, t, &machine, cx)
    }
}
