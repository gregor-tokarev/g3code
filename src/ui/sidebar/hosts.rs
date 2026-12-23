use super::*;
use actions::HostConfirmation;

impl Act {
    pub(in crate::ui) fn on_host(self, host: Option<EntityId>) -> Self {
        match host {
            Some(host) => Self::OnHost(host, Box::new(self)),
            None => self,
        }
    }
}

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
                    .filter(|card| self.in_owner_scope(card.owner, card.thread.project)),
            );
        }
        let hidden = moved_copies(cards.iter().map(|c| (c.owner, c.thread)));
        cards.retain(|c| !hidden.contains(&(c.owner.host_id, c.thread.id)));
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

    // Keep the parked workspace's existing notices, but surface errors from
    // this sidebar action here, including later failures on the owner's client.
    pub(in crate::ui) fn update_sidebar_owner(
        &mut self,
        view: &Entity<Self>,
        cx: &mut Context<Self>,
        action: impl FnOnce(&mut Self, &mut Context<Self>),
    ) {
        let notice = view.update(cx, |owner, cx| {
            let previous = owner.toast.take();
            let before = owner.client.last_serial();
            action(owner, cx);
            let after = owner.client.last_serial();
            owner.sidebar_requests.extend(before + 1..=after);
            cx.notify();
            std::mem::replace(&mut owner.toast, previous)
        });
        if let Some(message) = notice {
            self.toast = Some(message);
        }
    }

    // Dialogs belong to this window. Only the machine that owns the row
    // may apply a change, even after a disconnect or a delayed click.
    pub(in crate::ui) fn background_thread_action(
        &mut self,
        host: EntityId,
        action: Act,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(view) = self.other_host(host, cx) else {
            self.toast = Some("This machine is no longer connected.".into());
            return;
        };
        let owner = view.read(cx);
        let thread = |id| {
            owner
                .state
                .threads
                .iter()
                .find(|t| t.id == id && t.section != Section::Archived)
        };
        match action {
            Act::PopOut(id) => {
                self.update_sidebar_owner(&view, cx, |owner, cx| owner.pop_out(id, w, cx));
            }
            Act::BringBack(id) => view.update(cx, |owner, cx| owner.popouts.bring_back(id, cx)),
            Act::Menu(Menu::ConfirmDelete(id)) => {
                self.show_menu(Menu::ConfirmHost(host, id, HostConfirmation::Delete), w, cx)
            }
            Act::Menu(Menu::ConfirmOrganize(id, section)) => {
                let intent = if section == Section::Archived {
                    HostConfirmation::Archive
                } else {
                    HostConfirmation::Unpin
                };
                self.show_menu(Menu::ConfirmHost(host, id, intent), w, cx);
            }
            Act::Menu(Menu::Field(Field::Wake(id))) => {
                self.show_menu(Menu::Field(Field::Wake(id)), w, cx);
                self.custom_snooze.host = Some(host);
            }
            Act::Menu(Menu::Field(Field::Promote(_, id))) => {
                self.show_menu(Menu::Field(Field::Promote(Some(host), id)), w, cx)
            }
            Act::Menu(Menu::Move(id)) => {
                self.show_menu(Menu::Move(id), w, cx);
                self.move_thread.host = Some(host);
            }
            Act::Menu(Menu::Transfer(id)) => {
                self.switch_host(host, Some(Act::HostThread(host, id)), w, cx);
                w.defer(cx, move |w, cx| {
                    view.update(cx, |owner, cx| {
                        if owner.is_foreground(cx) && owner.selected == Some(id) && owner.links_on()
                        {
                            owner.act(Act::Menu(Menu::Transfer(id)), w, cx);
                        }
                    })
                });
            }
            Act::ProjectSettings(project) => {
                self.switch_host(host, Some(Act::ProjectSettings(project)), w, cx)
            }
            Act::Rename(id, false) => {
                let Some(t) = thread(id).filter(|t| !t.unsent) else {
                    return;
                };
                let title = t.title.clone();
                self.renaming = Some((id, false));
                self.rename_host = Some(host);
                self.rename_input.update(cx, |input, cx| {
                    input.set_value(title, w, cx);
                    input.focus(w, cx);
                    input.select_all(w, cx);
                });
            }
            Act::Group(op) => self.group_member_action(Some(host), op, w, cx),
            Act::SetUnread(id, unread) => {
                self.update_sidebar_owner(&view, cx, |owner, _| owner.set_unread(id, unread))
            }
            Act::DiscardDraft(id) => {
                if thread(id).is_some_and(|t| t.unsent)
                    && owner.consoles.iter().any(|c| c.thread == id)
                {
                    self.show_menu(Menu::ConfirmHost(host, id, HostConfirmation::Delete), w, cx);
                } else {
                    self.update_sidebar_owner(&view, cx, |owner, cx| {
                        owner.discard_draft(id, w, cx)
                    });
                }
            }
            Act::Settle(id, settle) => {
                let section = if settle {
                    Section::Settled
                } else {
                    Section::Active
                };
                self.background_thread_action(
                    host,
                    Act::Request(Request::Edit(id, Edit::Organize(section, None))),
                    w,
                    cx,
                );
            }
            Act::Request(Request::Edit(id, edit)) => {
                let Some(t) = thread(id) else {
                    self.toast = Some("This thread is no longer available.".into());
                    return;
                };
                if matches!(
                    edit,
                    Edit::Delete
                        | Edit::Organize(
                            Section::Archived | Section::Settled | Section::Snoozed,
                            _
                        )
                ) && owner
                    .docs
                    .get(&id)
                    .is_some_and(|d| d.dirty(cx) || d.reviewing(cx))
                {
                    self.toast =
                        Some("Save or discard the open file on that machine first.".into());
                    return;
                }
                if t.has_live_provider()
                    && matches!(
                        edit,
                        Edit::Organize(Section::Archived, _) | Edit::Promote(_)
                    )
                {
                    self.toast = Some("Wait for the thread to finish first.".into());
                    return;
                }
                if matches!(edit, Edit::Organize(Section::Snoozed, _))
                    && owner.questions.get(&id).is_some_and(chat::inline_approval)
                {
                    self.toast = Some("Respond to the pending approval before snoozing.".into());
                    return;
                }
                self.update_sidebar_owner(&view, cx, |owner, _| match edit {
                    Edit::Organize(..) | Edit::Unpin => owner.submit_organization(id, edit, false),
                    Edit::Delete | Edit::RegenerateTitle | Edit::Rename(_) | Edit::Promote(_) => {
                        owner.request(Request::Edit(id, edit))
                    }
                    _ => {}
                });
            }
            _ => return,
        }
        cx.notify();
    }

    pub(super) fn host_card_target(
        &self,
        element: Stateful<Div>,
        host: EntityId,
        t: &Thread,
        machine: &str,
        selected_bg: Rgba,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let id = t.id;
        let label = format!("{} · {machine}", t.title);
        element
            .when(self.thread_selection.contains((Some(host), id)), |s| {
                s.bg(selected_bg)
            })
            .aria_label(label)
            .focus_visible(|s| s.shadow(self.inset_focus_ring(1.)))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, _, w, cx| {
                    cx.stop_propagation();
                    this.act(Act::Menu(Menu::HostThread(host, id)), w, cx);
                }),
            )
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                cx.stop_propagation();
                if this.extend_thread_selection((Some(host), id), event.modifiers(), cx) {
                    this.focus_sidebar_thread(Some(host), id, window, cx);
                    this.thread_hint.clear();
                    cx.notify();
                    return;
                }
                this.thread_selection.clear();
                this.act(Act::HostThread(host, id), window, cx);
            }))
    }
}
