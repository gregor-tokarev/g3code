//! A detached thread owns its editor until its window is closed. The main
//! window keeps the authenticated connection and can browse other threads.
use super::*;
use g3_server::transport::Reply;

pub(super) struct Origin {
    pub thread: Id,
    pub selection: Option<Selection>,
    return_to_main: bool,
    parent: WeakEntity<Workspace>,
    window: AnyWindowHandle,
}

struct Child {
    channel: u64,
    events: async_channel::Sender<Reply>,
    window: Option<(AnyWindowHandle, WeakEntity<Workspace>)>,
}

pub(super) type Delivery = (async_channel::Sender<Reply>, Reply);

#[derive(Default)]
pub(super) struct Windows {
    open: HashMap<Id, Child>,
    // A pop-out can only take ownership of an acknowledged draft.
    pub(super) waiting: HashMap<u64, Id>,
}

impl Windows {
    pub(super) fn contains(&self, id: Id) -> bool {
        self.open.contains_key(&id)
    }
    pub(super) fn focused(&self, id: Id, cx: &App) -> bool {
        self.open
            .get(&id)
            .and_then(|child| child.window.as_ref())
            .is_some_and(|(handle, _)| cx.active_window() == Some(*handle))
    }
    pub(super) fn is_open(&self) -> bool {
        !self.open.is_empty() || !self.waiting.is_empty()
    }

    #[cfg(target_os = "macos")]
    pub(super) fn handles(&self) -> impl Iterator<Item = (u64, AnyWindowHandle)> + '_ {
        self.open
            .values()
            .filter_map(|entry| Some((entry.channel, entry.window.as_ref()?.0)))
    }

    /// Direct replies have just one caller. A reopened window must not
    /// receive a late reply meant for its predecessor.
    pub(super) fn forward(
        &self,
        reply: Reply,
        state: &api::Snapshot,
        delayed: &mut Vec<Delivery>,
    ) -> Option<Reply> {
        let deliver = |entry: &Child, reply: Reply, delayed: &mut Vec<Delivery>| {
            if let Err(async_channel::TrySendError::Full(reply)) = entry.events.try_send(reply) {
                delayed.push((entry.events.clone(), reply));
            }
        };
        if let Some(channel) = reply.serial.map(Client::window_number) {
            if channel == 0 {
                return Some(reply);
            }
            if let Some(child) = self.open.values().find(|child| child.channel == channel) {
                deliver(child, reply, delayed);
            }
            return None;
        }
        if self.open.is_empty() {
            return Some(reply);
        }
        // A busy terminal or streaming answer should not be copied to
        // every chat. A side chat belongs to its parent's window.
        use api::Event as E;
        let chat = |id: Id| {
            if self.open.contains_key(&id) {
                return id;
            }
            state
                .threads
                .iter()
                .find(|t| t.id == id && t.side_chat)
                .and_then(|t| t.parent)
                .unwrap_or(id)
        };
        let target = match &reply.event {
            E::Terminal(id, ..)
            | E::TerminalActivity(id, ..)
            | E::Closed(id, ..)
            | E::Terminals(id, ..) => Some(*id),
            E::Message(m) => Some(chat(m.thread)),
            E::Delta(id, ..) | E::History(id, ..) => Some(chat(*id)),
            _ => None,
        };
        for (&id, child) in &self.open {
            if target.is_none_or(|target| id == target) {
                deliver(
                    child,
                    Reply {
                        serial: None,
                        event: reply.event.clone(),
                    },
                    delayed,
                );
            }
        }
        Some(reply)
    }

    pub(super) fn workspace(&self, handle: AnyWindowHandle) -> Option<Entity<Workspace>> {
        self.open.values().find_map(|entry| {
            let (window, view) = entry.window.as_ref()?;
            (*window == handle).then(|| view.upgrade()).flatten()
        })
    }

    pub(super) fn reveal(&self, id: Id, cx: &mut App) {
        if let Some((handle, _)) = self.open.get(&id).and_then(|child| child.window.as_ref()) {
            let _ = handle.update(cx, |_, w, _| w.activate_window());
        }
    }

    pub(super) fn open_prompt(&self, id: Id, draft: InitialDraft, cx: &mut App) {
        let Some((handle, view)) = self.open.get(&id).and_then(|child| child.window.clone()) else {
            return;
        };
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                window.activate_window();
                let _ = view.update(cx, |popup, cx| {
                    popup.offer_linked_prompt(id, draft, window, cx)
                });
            });
        });
    }

    pub(super) fn bring_back(&self, id: Id, cx: &mut App) {
        let Some((handle, view)) = self.open.get(&id).and_then(|child| child.window.clone()) else {
            return;
        };
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, w, cx| {
                if view
                    .update(cx, |popup, cx| popup.request_return(w, cx))
                    .unwrap_or(true)
                {
                    w.remove_window();
                } else {
                    w.activate_window();
                }
            });
        });
    }

    fn pending(&self, cx: &App) -> Option<Id> {
        self.open.iter().find_map(|(&id, entry)| {
            let window = entry.window.as_ref().and_then(|(_, v)| v.upgrade());
            window
                .is_none_or(|view| {
                    let popup = view.read(cx);
                    !popup.loaded
                        || popup.needs_attention(cx)
                        || popup.has_edited_answers(cx)
                        || popup.docs.values().any(|doc| doc.saving.is_some())
                        || popup.attachment_transfers.pending(id)
                })
                .then_some(id)
        })
    }

    pub(super) fn needs_attention(&self, cx: &App) -> bool {
        self.pending(cx).is_some()
    }

    pub(super) fn show_pending(&self, cx: &mut App) -> bool {
        if let Some(id) = self.pending(cx) {
            self.reveal(id, cx);
            return true;
        }
        false
    }
}

impl Workspace {
    pub(super) fn can_pop_out(&self) -> bool {
        self.popout.is_none()
            && self.writable_host()
            && self.device_sidebar.enabled("thread-popout-windows")
    }

    pub(super) fn detached_chat(&self, id: Id, cx: &Context<Self>) -> Div {
        col()
            .relative()
            .size_full()
            .items_center()
            .justify_center()
            .gap(px(24.))
            .child(
                div()
                    .font_weight(weight())
                    .text_size(px(20.))
                    .child("This thread is in its own window"),
            )
            .child(
                row()
                    .gap(px(12.))
                    .child(
                        self.primary("bring-thread-back", Act::BringBack(id), cx)
                            .focusable()
                            .tab_stop(true)
                            .focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
                            .px(px(12.))
                            .child("Bring back here"),
                    )
                    .child(
                        self.border_button("show-thread-window", Act::PopOut(id), cx)
                            .focusable()
                            .tab_stop(true)
                            .focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
                            .px(px(12.))
                            .child("Show window"),
                    ),
            )
    }

    pub(super) fn pop_out(&mut self, id: Id, w: &mut Window, cx: &mut Context<Self>) {
        if self.popouts.contains(id) {
            self.popouts.reveal(id, cx);
            return;
        }
        if !self.can_pop_out() {
            return;
        }
        let Some(t) =
            self.state.threads.iter().find(|t| {
                t.id == id && !t.unsent && !t.side_chat && t.section != Section::Archived
            })
        else {
            return;
        };
        let title = broadcast::label(t.title.clone(), cx);
        if self.selected == Some(id)
            && (!self.finish_quote(w, cx) || self.pending_queue_edits(w, cx))
        {
            return;
        }
        if self.attachment_transfers.pending(id)
            || self.questions.get(&id).is_some_and(|q| {
                self.answer_drafts
                    .get(&q.id)
                    .is_some_and(|d| d.sending.is_some())
                    || self.attachment_transfers.pending(q.id)
            })
            || self.has_edited_answer_for(id, cx)
            || self.submissions.values().any(|s| s.0 == id)
            || self.rewinding.values().any(|t| *t == id)
            || self.queue.editing(id).is_some()
            || self.reviewed_threads(cx).contains(&id)
            || self
                .docs
                .get(&id)
                .is_some_and(|d| d.dirty(cx) || d.reviewing(cx) || d.saving.is_some())
        {
            self.toast = Some(
                "Finish editing or saving this thread before opening it in another window.".into(),
            );
            cx.notify();
            return;
        }
        self.save_draft_for(id);
        if let Some(draft) = self.drafts.get(&id) {
            if let Some(serial) = draft.saving {
                self.popouts.waiting.insert(serial, id);
            }
            return;
        }
        let selection = (self.selected == Some(id)).then(|| self.selection.clone());
        if self.selected == Some(id) {
            self.remember_panels();
            self.completion = None;
            if self.is_foreground(cx) {
                self.focus.focus(w, cx);
            }
        }
        let (client, events) = self.client.thread_window();
        let channel = Client::window_number(client.last_serial());
        self.popouts.open.insert(
            id,
            Child {
                channel,
                events,
                window: None,
            },
        );
        let parent = cx.weak_entity();
        let parent_window = w.window_handle();
        let origin = Origin {
            thread: id,
            return_to_main: false,
            parent: parent.clone(),
            window: parent_window,
            selection,
        };
        let bounds = Bounds::centered(
            w.display(cx).map(|d| d.id()),
            size(
                w.viewport_size().width.min(raw_px(1080.)),
                w.viewport_size().height.min(raw_px(810.)),
            ),
            cx,
        );
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(raw_px(400.), raw_px(360.))),
            titlebar: Some(TitlebarOptions {
                title: Some(title.into()),
                appears_transparent: true,
                traffic_light_position: Some(point(raw_px(16.), raw_px(19.))),
            }),
            window_decorations: Some(WindowDecorations::Client),
            app_id: Some("dev.g3code.Desktop".into()),
            ..Default::default()
        };
        let task = kit::open_window(options, cx, move |window, cx| {
            let view = cx.new(|cx| {
                let link = Some(PathBuf::from(composer::thread::url(id)));
                let ws = Workspace::new(client, true, link, Some(origin), window, cx);
                if let Some(owner) = parent.upgrade() {
                    cx.observe_release_in(&owner, window, |_, _, w, _| w.remove_window())
                        .detach();
                }
                let handle = window.window_handle();
                let close = cx.on_window_closed(move |cx, closed| {
                    if closed == parent_window.window_id() {
                        // Avoid recursively running the window-closed
                        // observers while they still handle the parent.
                        cx.defer(move |cx| {
                            let _ = handle.update(cx, |_, w, _| w.remove_window());
                        });
                    }
                });
                cx.on_release(move |_, _| drop(close)).detach();
                ws
            });
            let weak = view.downgrade();
            window.on_window_should_close(cx, move |w, cx| {
                weak.update(cx, |view, cx| view.can_close(w, cx))
                    .unwrap_or(true)
            });
            view
        });
        cx.spawn_in(w, async move |owner, cx| {
            let result = task.await;
            let _ = owner.update_in(cx, |this, w, cx| {
                match result {
                    Ok((handle, view)) => {
                        let Some(child) = this.popouts.open.get_mut(&id) else {
                            let _ = handle.update(cx, |_, w, _| w.remove_window());
                            return;
                        };
                        child.window = Some((handle, view.downgrade()));
                        cx.observe_release_in(&view, w, move |host, popup, w, cx| {
                            host.return_thread(id, popup, w, cx);
                        })
                        .detach();
                    }
                    Err(e) => {
                        this.popouts.open.remove(&id);
                        this.toast = Some(format!("Cannot open the thread window. {e}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn request_return(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        self.menu = None;
        let ready = self.can_close(w, cx);
        if let Some(origin) = &mut self.popout {
            origin.return_to_main = ready
                || self.closing.is_some()
                || matches!(self.menu, Some(Menu::ConfirmQuit { .. }));
        }
        cx.notify();
        ready
    }

    fn return_thread(&mut self, id: Id, popup: &mut Self, w: &mut Window, cx: &mut Context<Self>) {
        self.popouts.open.remove(&id);
        self.recovery.append(&mut popup.recovery);
        self.refresh_foreground(cx);
        cx.notify();
        if popup.selected != Some(id)
            || !popup.loaded
            || !self.state.threads.iter().any(|t| t.id == id)
        {
            return;
        }
        let Some(t) = popup.current() else {
            return;
        };
        let choice = popup.selection.clone();
        if popup.model_history.has_draft(id) {
            self.remember_window_model(Some(id), &choice);
        }
        let files = popup
            .attachments
            .get(&id)
            .cloned()
            .unwrap_or_else(|| t.draft_files.clone());
        let text = popup
            .drafts
            .get(&id)
            .map_or_else(|| t.draft.clone(), |draft| draft.text.clone());
        if let Some(thread) = self.state.threads.iter_mut().find(|t| t.id == id) {
            thread.draft.clone_from(&text);
            thread.draft_files.clone_from(&files);
        }
        self.docs.remove(&id);
        self.attachments.insert(id, files);
        if self.selected == Some(id) {
            // Restore from the acknowledged state including any changes made
            // to panels or attachments while the main chat was hidden.
            self.panel = None;
            self.console = None;
            self.selection = choice;
            let body = self.load_reply(id, text);
            let end = body.len();
            let content = self.draft_content(body);
            self.composer.update(cx, |s, cx| {
                s.set_value(content, w, cx);
                s.set_selected_range(end..end, cx);
            });
            self.sync_composer_text_state(cx);
            self.restore_panels(id);
            self.request(Request::History(id));
            self.request(Request::Terminals(id));
            self.workspace(WorkspaceAction::Status);
            if self.is_foreground(cx) {
                self.focus_composer(w, cx);
            }
        }
        if popup
            .popout
            .as_ref()
            .is_some_and(|origin| origin.return_to_main)
        {
            popup.open_in_parent(Act::Open(id), cx);
        }
    }

    pub(super) fn open_in_parent(&self, action: Act, cx: &mut Context<Self>) {
        let Some(origin) = self.popout.as_ref() else {
            return;
        };
        let parent = origin.parent.clone();
        let main = origin.window;
        cx.defer(move |cx| {
            let _ = main.update(cx, |_, window, cx| {
                let Some(host) = parent.upgrade() else {
                    return;
                };
                window.activate_window();
                let selected = settings::Desktop::foreground(cx);
                if selected != host {
                    if let Act::Open(id) = action {
                        selected.update(cx, |active, cx| {
                            active.act(Act::HostThread(host.entity_id(), id), window, cx)
                        });
                        return;
                    }
                    selected.update(cx, |active, cx| active.activate_other(&host, window, cx));
                }
                host.update(cx, |view, cx| view.act(action, window, cx));
            });
        });
    }

    pub(super) fn handle_popout_action(
        &mut self,
        action: &Act,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.popout.is_some() {
            match action {
                Act::BringBack(id)
                    if self
                        .popout
                        .as_ref()
                        .is_some_and(|origin| origin.thread == *id) =>
                {
                    if self.request_return(window, cx) {
                        window.remove_window();
                    }
                    return true;
                }
                Act::Sidebar
                | Act::Home
                | Act::New(..)
                | Act::NewDefault
                | Act::NewOnCheckout(..)
                | Act::Settings(_)
                | Act::ProjectSettings(_)
                | Act::Setting(..)
                | Act::Workflows
                | Act::Inbox(_)
                | Act::Welcome
                | Act::Start
                | Act::Back
                | Act::Forward
                | Act::OpenLink(_)
                | Act::Open(_)
                | Act::OpenMatch(_)
                | Act::Fork(..)
                | Act::Menu(Menu::Palette | Menu::NewThread | Menu::Projects | Menu::AddProject)
                | Act::RecentThread { .. }
                | Act::Quit => {
                    self.menu = None;
                    self.open_in_parent(action.clone(), cx);
                    cx.notify();
                    return true;
                }
                _ => return false,
            }
        }
        if let Act::Open(id) = action
            && self.popouts.contains(*id)
        {
            self.menu = None;
            self.popouts.reveal(*id, cx);
            cx.notify();
            return true;
        }
        let Some(id) = self.selected.filter(|id| self.popouts.contains(*id)) else {
            return false;
        };
        if self.settings.is_none()
            && self.inbox.is_none()
            && self.workflows.is_none()
            && matches!(
                action,
                Act::Send(_)
                    | Act::SendNext
                    | Act::Steer
                    | Act::Stash
                    | Act::Insert(_)
                    | Act::Panel(_)
                    | Act::Terminal
                    | Act::NewTerminal
                    | Act::NewSurface
                    | Act::Menu(
                        Menu::FindHere
                            | Menu::Models
                            | Menu::Effort
                            | Menu::Attachments
                            | Menu::Files
                            | Menu::Contents
                    )
            )
        {
            self.menu = None;
            self.focus.focus(window, cx);
            self.popouts.reveal(id, cx);
            cx.notify();
            return true;
        }
        false
    }
}
