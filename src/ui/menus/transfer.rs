use super::*;
use g3_server::transport::pairing::Scope;

#[derive(Clone, Copy, Default, PartialEq)]
enum Focus {
    Machine,
    Project,
    Link,
    #[default]
    Cancel,
    Move,
    Close,
}

#[derive(Default)]
pub(in crate::ui) struct TransferDialog {
    pending: Option<u64>,
    sending: bool,
    destinations: Vec<MoveDestination>,
    machine: Option<usize>,
    project: Option<usize>,
    scratch: bool,
    error: Option<String>,
    focus: Focus,
    expanded: bool,
    cursor: usize,
    project_scroll: ScrollHandle,
    arrival: Option<Task<()>>,
}

impl TransferDialog {
    pub(in crate::ui) fn sending(&self) -> bool {
        self.sending
    }
    fn selected(&self) -> Option<&MoveDestination> {
        self.machine
            .and_then(|i| self.destinations.get(i))
            .filter(|d| d.unavailable.is_none())
    }
    fn choice(&self) -> Option<&MoveProject> {
        self.project.and_then(|i| self.selected()?.projects.get(i))
    }
    fn needs_choice(&self) -> bool {
        !self.scratch && self.selected().is_some_and(|d| d.matched.is_none())
    }
    fn select_machine(&mut self, index: usize) {
        if self.machine != Some(index) {
            self.project = None;
            self.expanded = false;
            self.machine = Some(index);
            self.error = None;
        }
        self.focus = Focus::Machine;
    }
    fn choose_project(&mut self, index: usize) {
        self.expanded = false;
        self.project = Some(index);
        self.focus = Focus::Project;
        self.error = None;
    }
    fn ready(&self) -> bool {
        self.pending.is_none()
            && self.selected().is_some()
            && (!self.needs_choice() || self.choice().is_some())
    }
    fn toggle_projects(&mut self) {
        self.expanded = !self.expanded;
        self.focus = Focus::Project;
        self.cursor = self.project.unwrap_or_default();
        self.project_scroll.scroll_to_item(self.cursor);
    }
}

impl Workspace {
    pub(super) fn transfer_dialog(&self, window: &Window, cx: &Context<Self>) -> Stateful<Div> {
        let s = &self.transfer;
        let accent = self.scheme_color("accent", rgb(0x3265f5));
        let narrow = window.viewport_size().width < px(640.);
        let focused = |f| s.focus == f && window.last_input_was_keyboard() && !s.sending;
        let mut body = col()
            .id("move-machines")
            .min_h_0()
            .px(px(24.))
            .py(px(12.))
            .gap(px(12.))
            .overflow_y_scroll()
            .track_scroll(&self.menu_scroll);
        if s.destinations.is_empty() {
            if s.pending.is_some() {
                body = body.child(
                    div()
                        .text_color(self.dim())
                        .child("Asking linked machines…"),
                );
            } else {
                body = body.child(
                    div()
                        .text_color(self.dim())
                        .when(s.error.is_none(), |r| {
                            r.child("This machine has no linked machines. ")
                        })
                        .child(
                            div()
                                .id("link-machine")
                                .cursor_pointer()
                                .underline()
                                .child("Link one in Settings")
                                .when(focused(Focus::Link), |r| r.text_color(accent))
                                .on_click(cx.listener(|this, _, w, cx| {
                                    this.act(Act::Settings("Environments"), w, cx)
                                })),
                        ),
                );
            }
        }
        for (i, d) in s.destinations.iter().enumerate() {
            let checked = s.machine == Some(i);
            let available = d.unavailable.is_none();
            let label = broadcast::label(d.label.clone(), cx);
            let detail = d.unavailable.clone().or_else(|| {
                (checked && s.needs_choice())
                    .then(|| "Choose the destination project for this thread.".to_string())
            });
            body = body.child(
                row()
                    .id(("transfer-machine", i))
                    .w_full()
                    .gap(px(10.))
                    .flex_none()
                    .aria_label(label.clone())
                    .when(!available, |r| r.opacity(0.65))
                    .when(available && !s.sending, |r| {
                        r.cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.transfer.select_machine(i);
                                cx.notify();
                            }))
                    })
                    .child(
                        row()
                            .flex_none()
                            .justify_center()
                            .size(px(16.))
                            .rounded_full()
                            .border_1()
                            .border_color(if checked { accent } else { self.dim() })
                            .when(checked, |r| {
                                r.bg(accent)
                                    .child(div().size(px(7.)).rounded_full().bg(rgb(0xffffff)))
                            })
                            .when(checked && focused(Focus::Machine), |r| {
                                r.border_2().border_color(self.fg())
                            }),
                    )
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(3.))
                            .child(
                                row()
                                    .gap(px(6.))
                                    .child(icon("monitor").size(px(14.)))
                                    .child(div().truncate().font_weight(weight()).child(label)),
                            )
                            .when_some(detail, |r, text| {
                                r.child(
                                    small()
                                        .text_color(self.dim())
                                        .child(broadcast::label(text, cx)),
                                )
                            }),
                    ),
            );
        }
        if s.needs_choice()
            && let Some(d) = s.selected()
        {
            let title = s
                .choice()
                .map_or_else(|| "Choose a project".to_owned(), |p| p.name.clone());
            body = body.child(
                row()
                    .id("choose-transfer-project")
                    .h(px(30.))
                    .w_full()
                    .flex_none()
                    .rounded(px(8.))
                    .px(px(10.))
                    .gap(px(6.))
                    .border_1()
                    .border_color(if focused(Focus::Project) {
                        accent
                    } else {
                        self.edge()
                    })
                    .bg(self.surface())
                    .child(div().flex_1().truncate().child(broadcast::label(title, cx)))
                    .child(icon("chevron-down"))
                    .when(!s.sending, |r| {
                        r.cursor_pointer().on_click(cx.listener(|this, _, _, cx| {
                            this.transfer.toggle_projects();
                            this.menu_scroll.scroll_to_bottom();
                            cx.notify();
                        }))
                    }),
            );
            if s.expanded {
                let mut list = col()
                    .id("transfer-projects")
                    .w_full()
                    .flex_none()
                    .p(px(4.))
                    .max_h(px(168.))
                    .overflow_y_scroll()
                    .track_scroll(&s.project_scroll)
                    .bg(self.surface())
                    .border_1()
                    .border_color(self.edge())
                    .rounded(px(8.));
                for (i, p) in d.projects.iter().enumerate() {
                    let label = broadcast::label(format!("{} · {}", p.name, p.root.display()), cx);
                    list = list.child(
                        row()
                            .id(("transfer-project", i))
                            .rounded(px(6.))
                            .px(px(8.))
                            .h(px(28.))
                            .w_full()
                            .flex_none()
                            .cursor_pointer()
                            .hover(|r| r.bg(self.over()))
                            .when(i == s.cursor, |r| r.bg(self.over()))
                            .child(div().truncate().child(label))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.transfer.choose_project(i);
                                cx.notify();
                            })),
                    );
                }
                body = body.child(list);
            }
        }
        if let Some(message) = &s.error {
            body = body.child(
                div()
                    .text_color(rgb(0xe25d55))
                    .child(broadcast::label(message.clone(), cx)),
            );
        }
        let submit = if s.sending {
            "Moving thread…".to_string()
        } else {
            s.selected()
                .map_or_else(|| "Move thread".into(), |d| format!("Move to {}", d.label))
        };
        let button = if s.ready() {
            self.button_base("confirm-transfer", Act::Submit, cx)
                .hover(|r| r.opacity(0.85))
        } else {
            row()
                .id("confirm-transfer")
                .justify_center()
                .cursor_default()
                .opacity(0.52)
        };
        let intro = if s.scratch {
            "Move the conversation and its No project files. Ignored files, .env files and node_modules stay here."
        } else {
            "Move conversation text, Git history, local edits and untracked files. Untracked files ignored by Git stay here. Check for private files before moving."
        };
        col()
            .id("transfer-thread")
            .relative()
            .w(px(512.))
            .max_w(relative(0.96))
            .max_h(relative(0.9))
            .rounded(px(16.))
            .border_1()
            .border_color(self.edge())
            .bg(self.bg())
            .overflow_hidden()
            .text_size(px(14.))
            .line_height(px(20.))
            .text_color(self.fg())
            .shadow_xl()
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                col()
                    .px(px(24.))
                    .pt(px(24.))
                    .pb(px(6.))
                    .gap(px(8.))
                    .flex_none()
                    .child(
                        title("Continue on another machine")
                            .mr(px(16.))
                            .text_size(px(if narrow { 17. } else { 20. }))
                            .line_height(px(28.)),
                    )
                    .child(div().text_color(self.dim()).child(format!(
                        "{intro} This copy becomes read-only. No agent starts automatically."
                    ))),
            )
            .child(body)
            .child(
                row()
                    .w_full()
                    .flex_none()
                    .mt(px(12.))
                    .px(px(24.))
                    .py(px(16.))
                    .gap(px(8.))
                    .justify_end()
                    .border_t_1()
                    .border_color(self.edge())
                    .bg(rgba(0x8888880b))
                    .when(narrow, |r| r.flex_col_reverse())
                    .when(!s.sending, |r| {
                        r.child(
                            self.border_button("cancel-transfer", Act::Dismiss, cx)
                                .px(px(11.))
                                .h(px(30.))
                                .child("Cancel")
                                .when(narrow, |r| r.w_full())
                                .when(focused(Focus::Cancel), |r| r.border_color(accent)),
                        )
                    })
                    .child(
                        button
                            .bg(accent)
                            .rounded(px(8.))
                            .text_color(rgb(0xffffff))
                            .px(px(11.))
                            .h(px(30.))
                            .max_w(relative(0.75))
                            .when(narrow, |r| r.w_full().max_w_full())
                            .when(focused(Focus::Move), |r| {
                                r.border_2().border_color(self.fg())
                            })
                            .child(div().truncate().child(broadcast::label(submit, cx))),
                    ),
            )
            .when(!s.sending, |r| {
                r.child(
                    self.tool("x", Act::Dismiss, cx)
                        .absolute()
                        .right(px(10.))
                        .top(px(10.))
                        .aria_label("Close")
                        .when(focused(Focus::Close), |r| r.border_1().border_color(accent)),
                )
            })
    }

    pub(in crate::ui) fn begin_transfer(&mut self, id: Id, w: &mut Window, cx: &mut Context<Self>) {
        self.transfer = TransferDialog::default();
        self.menu_scroll.set_offset(Default::default());
        self.focus.focus(w, cx);
        if !self.links_on() || self.state.environment_id.is_nil() || self.popouts.contains(id) {
            self.menu = None;
            return;
        }
        match self
            .client
            .send(Request::Link(LinkRequest::MoveOptions(id)))
        {
            Ok(n) => self.transfer.pending = Some(n),
            Err(error) => self.transfer.error = Some(error.to_string()),
        }
    }

    pub(in crate::ui) fn submit_transfer(
        &mut self,
        id: Id,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.transfer.ready() || !self.links_on() {
            return;
        }
        let Some(target) = self.transfer.selected() else {
            return;
        };
        let Some(thread) = self.state.threads.iter().find(|t| t.id == id) else {
            return;
        };
        if thread.conversation_locked() || self.popouts.contains(id) || self.popout.is_some() {
            self.transfer.error =
                Some("Return to the main window and review the thread first.".into());
        } else if self.drafts.contains_key(&id)
            || !thread.draft.is_empty()
            || !thread.draft_files.is_empty()
            || self.selected == Some(id) && !self.composer.read(cx).value().is_empty()
            || self
                .attachments
                .get(&id)
                .is_some_and(|files| !files.is_empty())
            || self.attachment_transfers.pending(id)
        {
            self.transfer.error = Some("Stash or send the draft before moving this thread.".into());
        } else if self.docs.iter().any(|(other, doc)| {
            (doc.dirty(cx) || doc.reviewing(cx) || doc.saving.is_some())
                && self
                    .state
                    .threads
                    .iter()
                    .any(|t| t.id == *other && t.cwd == thread.cwd)
        }) {
            self.transfer.error =
                Some("Save or discard pending file edits in this checkout first.".into());
        } else {
            let req = LinkRequest::MoveThread {
                thread: id,
                revision: thread.revision,
                environment: target.environment,
                project: target
                    .matched
                    .or_else(|| self.transfer.choice().map(|p| p.id)),
            };
            match self.client.send(Request::Link(req)) {
                Ok(n) => {
                    self.transfer.pending = Some(n);
                    self.transfer.error = None;
                    self.transfer.expanded = false;
                    self.transfer.sending = true;
                    self.focus.focus(w, cx);
                }
                Err(error) => self.transfer.error = Some(error.to_string()),
            }
        }
        cx.notify();
    }

    pub(in crate::ui) fn transfer_reply(
        &mut self,
        serial: Option<u64>,
        event: &api::Event,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(Menu::Transfer(id)) = self.menu else {
            return false;
        };
        let state = &mut self.transfer;
        if state.pending.is_none() {
            return false;
        }
        if matches!(event, api::Event::Disconnected(_)) {
            state.pending = None;
            state.sending = false;
            state.error =
                Some("Disconnected. Reconnect and check this thread before trying again.".into());
            return false;
        }
        if serial != state.pending {
            return false;
        }
        state.pending = None;
        state.sending = false;
        match event {
            api::Event::MoveOptions {
                thread,
                scratch,
                destinations,
            } if *thread == id => {
                state.scratch = *scratch;
                state.destinations = destinations.clone();
                if let Some(index) = state
                    .destinations
                    .iter()
                    .position(|d| d.unavailable.is_none())
                {
                    state.select_machine(index);
                }
            }
            api::Event::Error(reason) => state.error = Some(reason.clone()),
            api::Event::Thread(t) if t.id == id => {
                self.act(Act::Dismiss, w, cx);
                if let Some(ThreadTransfer::Moved {
                    environment,
                    thread,
                    label,
                }) = &t.transfer
                    && !self.follow_transfer(id, *environment, *thread, w, cx)
                {
                    self.temporary_notice(format!("Thread moved to {label}"), cx);
                }
                // Also apply this response as a normal thread update. A
                // broadcast and the initiating client's reply can cross.
                return false;
            }
            _ => {
                state.error = Some("Check the thread on both machines before trying again.".into())
            }
        }
        cx.notify();
        true
    }

    fn arrival_action(&self, environment: Id, id: Id, cx: &App) -> Option<Act> {
        self.other_hosts(cx).into_iter().find_map(|(key, owner)| {
            (owner.state.environment_id == environment
                && owner
                    .state
                    .threads
                    .iter()
                    .any(|t| t.id == id && t.section != Section::Archived))
            .then_some(Act::HostThread(key, id))
        })
    }

    // The acknowledgement comes through the source. The new thread arrives
    // separately through the desktop connection to the destination.
    fn follow_transfer(
        &mut self,
        source: Id,
        environment: Id,
        thread: Id,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.selected != Some(source) || !self.is_foreground(cx) {
            return false;
        }
        if let Some(open) = self.arrival_action(environment, thread, cx) {
            self.act(open, w, cx);
            return true;
        }
        let Some(owner) = self
            .other_hosts(cx)
            .into_iter()
            .find(|(_, other)| other.state.environment_id == environment)
            .and_then(|(key, _)| self.other_host(key, cx))
        else {
            return self.open_reader(environment, thread, w, cx);
        };
        let watch = cx.observe_in(&owner, w, move |this, _, w, cx| {
            if this.selected != Some(source)
                || !this.is_foreground(cx)
                || this.settings.is_some()
                || this.menu.is_some()
                || this.thread_search.active(cx)
            {
                this.transfer.arrival = None;
            } else if let Some(open) = this.arrival_action(environment, thread, cx) {
                this.transfer.arrival = None;
                this.act(open, w, cx);
            }
        });
        self.transfer.arrival = Some(cx.spawn(async move |_, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(3))
                .await;
            drop(watch);
        }));
        true
    }

    pub(in crate::ui) fn transfer_notice(
        &self,
        t: &Thread,
        available: f32,
        cx: &Context<Self>,
    ) -> Div {
        let (heading, detail, button) = match &t.transfer {
            Some(ThreadTransfer::Sending {
                label, environment, ..
            }) => {
                let linked = self.links_on()
                    && self
                        .state
                        .links
                        .iter()
                        .any(|link| link.id == *environment && link.permission.is_some());
                let button = if self.transfer.sending() {
                    None
                } else if linked {
                    Some((
                        "Check move".into(),
                        Act::Request(Request::Link(LinkRequest::ResolveMove(t.id))),
                    ))
                } else if self.state.client_scopes.is_none() {
                    Some(("Connections".into(), Act::Settings("Environments")))
                } else {
                    None
                };
                (
                    format!("Moving to {label}"),
                    if linked {
                        "Waiting for confirmation."
                    } else {
                        "Reconnect the link to check delivery."
                    },
                    button,
                )
            }
            Some(ThreadTransfer::Moved {
                environment,
                thread,
                label,
            }) => {
                let open = self.arrival_action(*environment, *thread, cx).or_else(|| {
                    self.reference_machine(*environment)
                        .map(|_| Act::OpenLink(format!("g3code://threads/{environment}/{thread}")))
                });
                (
                    format!("This thread continues on {label}"),
                    "This copy is read-only.",
                    Some(
                        open.map(|act| (format!("Open on {label}"), act))
                            .unwrap_or_else(|| {
                                ("Connections".into(), Act::Settings("Environments"))
                            }),
                    ),
                )
            }
            Some(ThreadTransfer::Received {
                label,
                needs_review: true,
            }) => {
                let allowed =
                    self.state.client_scopes.as_ref().is_none_or(|list| {
                        Scope::STANDARD.iter().all(|scope| list.contains(scope))
                    });
                (
                    format!("This thread was moved here from {label} over a limited link"),
                    "Review the conversation and files before allowing an agent to work here.",
                    allowed.then(|| {
                        (
                            "Make it a normal thread".into(),
                            Act::Request(Request::Edit(t.id, Edit::AdoptThread)),
                        )
                    }),
                )
            }
            _ => return div(),
        };
        let compact = available < 480.;
        row()
            .w_full()
            .gap(px(10.))
            .p(px(12.))
            .rounded(px(14.))
            .border_1()
            .border_color(self.edge())
            .bg(self.surface())
            .when(compact, |r| r.flex_col().items_start())
            .when(!compact, |r| r.child(icon("monitor-up")))
            .child(
                col()
                    .min_w_0()
                    .gap(px(3.))
                    .when(compact, |r| r.w_full())
                    .when(!compact, |r| r.flex_1())
                    .child(
                        div()
                            .font_weight(weight())
                            .child(broadcast::label(heading, cx)),
                    )
                    .child(small().text_color(self.dim()).child(detail)),
            )
            .when_some(button, |r, (label, act)| {
                r.child(
                    self.border_button("transfer-action", act, cx)
                        .flex_none()
                        .max_w(relative(if compact { 1. } else { 0.45 }))
                        .when(compact, |r| r.w_full())
                        .child(div().truncate().child(broadcast::label(label, cx))),
                )
            })
    }

    pub(in crate::ui) fn transfer_key(
        &mut self,
        id: Id,
        k: &Keystroke,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let s = &mut self.transfer;
        if s.sending {
            return;
        }
        let key = k.key.as_str();
        let backwards = matches!(key, "up" | "left");
        if s.expanded {
            let n = s.selected().map_or(0, |d| d.projects.len());
            match key {
                "tab" | "escape" => s.expanded = false,
                "enter" | "space" if n > 0 => s.choose_project(s.cursor),
                "up" | "down" | "home" | "end" if n > 0 => {
                    s.cursor = match key {
                        "home" => 0,
                        "end" => n - 1,
                        _ => (s.cursor + if backwards { n - 1 } else { 1 }) % n,
                    };
                    s.project_scroll.scroll_to_item(s.cursor);
                }
                _ => {}
            }
            return;
        }
        match key {
            "escape" => self.act(Act::Dismiss, w, cx),
            "tab" => {
                let mut stops = vec![];
                if s.selected().is_some() {
                    stops.push(Focus::Machine);
                }
                if s.needs_choice() {
                    stops.push(Focus::Project);
                }
                if s.destinations.is_empty() && s.pending.is_none() {
                    stops.push(Focus::Link);
                }
                stops.push(Focus::Cancel);
                if s.ready() {
                    stops.push(Focus::Move);
                }
                stops.push(Focus::Close);
                let index = stops.iter().position(|f| *f == s.focus).unwrap_or_default();
                s.focus = stops[(index
                    + if k.modifiers.shift {
                        stops.len() - 1
                    } else {
                        1
                    })
                    % stops.len()];
                if s.focus == Focus::Machine {
                    self.menu_scroll
                        .scroll_to_item(s.machine.unwrap_or_default());
                }
                if s.focus == Focus::Project {
                    self.menu_scroll.scroll_to_bottom();
                }
            }
            "up" | "down" | "left" | "right" if s.focus == Focus::Machine => {
                let n = s.destinations.len();
                let start = s.machine.unwrap_or(0);
                for offset in 1..=n {
                    let next = (start + if backwards { n - offset } else { offset }) % n;
                    if s.destinations[next].unavailable.is_none() {
                        s.select_machine(next);
                        self.menu_scroll.scroll_to_item(next);
                        break;
                    }
                }
            }
            "enter" | "space" | "down" | "up" if s.focus == Focus::Project => s.toggle_projects(),
            "enter" | "space" => match s.focus {
                Focus::Cancel | Focus::Close => self.act(Act::Dismiss, w, cx),
                Focus::Link => self.act(Act::Settings("Environments"), w, cx),
                Focus::Move => self.submit_transfer(id, w, cx),
                _ => {}
            },
            _ => {}
        }
    }
}
