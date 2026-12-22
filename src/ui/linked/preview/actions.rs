use super::*;

#[derive(Clone)]
enum Command {
    Thread(Id),
    Checkout(bool),
    Link(bool),
    Refresh,
    Ask,
    Explain,
    Fix,
    Change(PullAction),
    Github,
    Copy,
    Number,
    Commit(Option<String>),
    Filter(Option<&'static str>),
}

impl Workspace {
    pub(super) fn can_change_pull(&self, p: &PullPreview) -> bool {
        self.state.pull_actions
            && self.selected.is_some()
            && self.offer_github()
            && self.state.client_scopes.is_none()
            && p.controls.mutation.is_none()
            && p.serial.is_none()
            && p.error.is_none()
    }

    pub(super) fn set_pr_popup(
        &mut self,
        inbox: bool,
        popup: Option<Popup>,
        cx: &mut Context<Self>,
    ) {
        if let Some(p) = self.preview_mut(inbox) {
            p.controls.popup = popup;
        }
        cx.notify();
    }

    pub(super) fn edit_pr_metadata(
        &mut self,
        inbox: bool,
        labels: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = cx.new(|cx| {
            InputState::new(w, cx).placeholder(if labels {
                "Label name"
            } else {
                "GitHub username"
            })
        });
        input.update(cx, |q, cx| q.focus(w, cx));
        self.set_pr_popup(inbox, Some(Popup::Edit { labels, input }), cx);
    }

    fn pr_command(&mut self, inbox: bool, cmd: Command, w: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.preview_mut(inbox) else {
            return;
        };
        p.controls.popup = None;
        let url = p.url.clone();
        let number = LinkedPull::reference(&url, None)
            .map(|(_, n)| n)
            .unwrap_or_default();
        match cmd {
            Command::Thread(id) => {
                self.act(Act::InboxBack, w, cx);
                self.select(id, true, w, cx);
                self.inspect_pull(url);
            }
            Command::Checkout(separate) => {
                if self.pr_checkout.is_some() {
                    return;
                }
                let Some(project) = self.inbox.as_ref().and_then(|i| {
                    i.rows
                        .iter()
                        .find(|(_, v)| v["url"] == url)
                        .map(|(id, _)| *id)
                }) else {
                    return;
                };
                let Some(data) = self.preview(inbox).and_then(|p| p.data.as_ref()) else {
                    return;
                };
                let head = field(data, "headRefOid");
                let selection = self.selection_for_new_thread(Some(project));
                match self.client.send(Request::CheckoutPull {
                    project,
                    url: url.clone(),
                    head,
                    separate,
                    selection,
                }) {
                    Ok(key) => self.pr_checkout = Some((key, url)),
                    Err(e) => self.toast = Some(e.to_string()),
                }
            }
            Command::Link(_) if inbox => self.open_pull_target(w, cx),
            Command::Link(link) => {
                let Some(id) = self.selected else { return };
                let request = if link {
                    Request::Workspace(id, WorkspaceAction::LinkPull(url))
                } else {
                    Request::Edit(id, Edit::UnlinkPull(url))
                };
                self.pr_request(inbox, request, cx);
            }
            Command::Refresh => self.fetch_pull(&url, inbox),
            Command::Ask | Command::Explain | Command::Fix => {
                let text = match cmd {
                    Command::Ask => url.clone(),
                    Command::Explain => format!(
                        "Explain this pull request and walk me through the diff. Point out what to read closely.\n{url}"
                    ),
                    _ => format!(
                        "Review the findings on this pull request and fix them in this thread.\n{url}"
                    ),
                };
                if inbox {
                    let Some(project) = self.inbox.as_ref().and_then(|i| {
                        i.rows
                            .iter()
                            .find(|(_, v)| v["url"] == url)
                            .map(|(id, _)| *id)
                    }) else {
                        return;
                    };
                    self.act(Act::InboxBack, w, cx);
                    self.create_draft(
                        Some(project),
                        None,
                        Some(InitialDraft {
                            text,
                            source: None,
                            pull: Some(url),
                            ..Default::default()
                        }),
                    );
                    cx.notify();
                    return;
                }
                self.act(Act::AppendComment(text), w, cx);
                self.focus_composer(w, cx);
            }
            Command::Change(action) => self.set_pr_popup(inbox, Some(Popup::Confirm(action)), cx),
            Command::Github => cx.open_url(&url),
            Command::Copy | Command::Number => {
                cx.write_to_clipboard(ClipboardItem::new_string(if matches!(cmd, Command::Copy) {
                    url
                } else {
                    number.to_string()
                }));
                self.temporary_notice("Copied to clipboard".into(), cx);
            }
            Command::Filter(filter) => p.controls.filter = filter,
            Command::Commit(sha) => self.select_pr_commit(inbox, sha, cx),
        }
        cx.notify();
    }

    fn pr_request(&mut self, inbox: bool, request: Request, cx: &mut Context<Self>) {
        let result = self.client.send(request);
        if let Some(p) = self.preview_mut(inbox) {
            p.controls.popup = None;
            p.controls.mutation = result.as_ref().ok().copied();
            p.error = result.err().map(|e| e.to_string());
        }
        cx.notify();
    }

    pub(super) fn pull_mutation_response(
        &mut self,
        serial: u64,
        event: &api::Event,
        cx: &mut Context<Self>,
    ) -> bool {
        for inbox in [false, true] {
            let Some(p) = self
                .preview_mut(inbox)
                .filter(|p| p.controls.mutation == Some(serial))
            else {
                continue;
            };
            p.controls.mutation = None;
            let url = p.url.clone();
            match event {
                api::Event::Workspace(_, WorkspaceResult::PullChanged(link)) if *link == url => {
                    self.fetch_pull(&url, inbox);
                    self.branch_pull = None;
                    self.discover_branch_pull();
                }
                api::Event::Workspace(_, WorkspaceResult::Linked(_)) => {
                    self.temporary_notice("Linked to this thread".into(), cx)
                }
                api::Event::Thread(_) => {
                    self.temporary_notice("Unlinked from this thread".into(), cx);
                    return false;
                }
                api::Event::Error(e) => p.error = Some(e.clone()),
                _ => return false,
            }
            cx.notify();
            return true;
        }
        false
    }

    pub(in crate::ui) fn pull_popup_key(
        &mut self,
        k: &Keystroke,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.inbox.as_ref().is_some_and(|i| i.target.is_some())
            && self.menu.is_none()
            && self.settings.is_none()
        {
            return self.pull_target_key(k, w, cx);
        }
        if self.menu.is_some() || self.settings.is_some() {
            return false;
        }
        let inbox = self.inbox.is_some();
        if !inbox && self.panel != Some(Panel::PullRequest) {
            return false;
        }
        let Some(p) = self.preview(inbox) else {
            return false;
        };
        if k.key == "escape" && p.controls.popup.is_some() {
            self.set_pr_popup(inbox, None, cx);
            return true;
        }
        if k.key == "enter"
            && let Some(Popup::Edit { labels, input }) = &p.controls.popup
        {
            let name = input.read(cx).value().trim().to_owned();
            if !name.is_empty() {
                let action = if *labels {
                    PullAction::AddLabel(name)
                } else {
                    PullAction::RequestReview(name)
                };
                self.set_pr_popup(inbox, Some(Popup::Confirm(action)), cx);
            }
            return true;
        }
        if k.modifiers.shift
            && (k.modifiers.control || k.modifiers.platform)
            && !k.modifiers.alt
            && matches!(k.key.as_str(), "c" | "k")
        {
            self.pr_command(
                inbox,
                if k.key == "c" {
                    Command::Copy
                } else {
                    Command::Number
                },
                w,
                cx,
            );
            return true;
        }
        false
    }

    fn confirm_pr_change(&mut self, inbox: bool, action: PullAction, cx: &mut Context<Self>) {
        let Some(p) = self.preview(inbox).filter(|p| self.can_change_pull(p)) else {
            return;
        };
        let Some(id) = self.selected else { return };
        let Some(data) = p.data.as_ref() else { return };
        let url = p.url.clone();
        let head = field(data, "headRefOid");
        self.remember_merge_action(&action);
        let request = WorkspaceAction::ChangePull { url, head, action };
        self.pr_request(inbox, Request::Workspace(id, request), cx);
    }

    pub(super) fn pr_popup(
        &self,
        p: &PullPreview,
        popup: &Popup,
        inbox: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let (repo, number) = LinkedPull::reference(&p.url, None).unwrap_or_default();
        let mut top = 30.;
        let mut card = col()
            .id("pr-popup")
            .absolute()
            .w(px(318.))
            .max_w_full()
            .max_h(relative(0.80))
            .p(px(4.))
            .rounded(px(9.))
            .shadow_xl()
            .bg(self.surface())
            .border_1()
            .border_color(self.edge())
            .occlude()
            .overflow_y_scroll()
            .text_color(self.fg())
            .text_size(px(14.))
            .line_height(px(20.))
            .on_mouse_down_out(
                cx.listener(move |this, _, _, cx| this.set_pr_popup(inbox, None, cx)),
            )
            .on_click(|_, _, cx| cx.stop_propagation());
        let data = p.data.as_ref().unwrap_or(&Value::Null);
        let over = self.over();
        let item = |name: String, glyph: &'static str, hint: &'static str, cmd: Command| {
            let color = if matches!(cmd, Command::Change(PullAction::Close)) {
                self.pr_red()
            } else {
                self.fg()
            };
            let shortcut = match cmd {
                Command::Number => {
                    if cfg!(target_os = "macos") {
                        "⇧⌘K"
                    } else {
                        "Ctrl+Shift+K"
                    }
                }
                Command::Copy => {
                    if cfg!(target_os = "macos") {
                        "⇧⌘C"
                    } else {
                        "Ctrl+Shift+C"
                    }
                }
                _ => "",
            };
            row()
                .id(SharedString::from(format!("pr-menu-{}-{name}", glyph)))
                .cursor_pointer()
                .min_h(px(28.))
                .flex_none()
                .items_start()
                .rounded(px(5.))
                .px(px(6.))
                .py(px(4.))
                .gap(px(6.))
                .hover(move |s| s.bg(over))
                .child(
                    icon(glyph)
                        .mt(px(3.))
                        .size(px(14.))
                        .text_color(if color == self.fg() {
                            self.dim()
                        } else {
                            color
                        }),
                )
                .child(
                    col()
                        .min_w_0()
                        .flex_1()
                        .text_color(color)
                        .child(div().truncate().child(name))
                        .when(!hint.is_empty(), |s| {
                            s.child(small().text_color(self.dim()).child(hint))
                        }),
                )
                .when(!shortcut.is_empty(), |s| {
                    s.child(small().text_color(self.dim()).child(shortcut))
                })
                .on_click(
                    cx.listener(move |this, _, w, cx| this.pr_command(inbox, cmd.clone(), w, cx)),
                )
        };
        let divider = || {
            div()
                .h(px(1.))
                .my(px(4.))
                .mx(px(8.))
                .flex_none()
                .bg(self.edge())
        };
        match popup {
            Popup::Threads => {
                for t in self.state.threads.iter().filter(|t| {
                    t.linked_pulls
                        .iter()
                        .any(|q| q.url.eq_ignore_ascii_case(&p.url))
                }) {
                    card = card.child(item(
                        t.title.clone(),
                        "message-square",
                        "",
                        Command::Thread(t.id),
                    ));
                }
            }
            Popup::Checkout => {
                card = card
                    .w(px(368.))
                    .child(item(
                        "In a separate worktree".into(),
                        "git-branch",
                        "Its own folder and thread. Nothing you have open moves.",
                        Command::Checkout(true),
                    ))
                    .child(item(
                        "In this repository".into(),
                        "folder-git-2",
                        "Switches the branch you are working in.",
                        Command::Checkout(false),
                    ));
            }
            Popup::Actions => {
                let linked = self.current().is_some_and(|t| {
                    t.linked_pulls
                        .iter()
                        .any(|q| q.url.eq_ignore_ascii_case(&p.url))
                });
                if inbox {
                    card = card.w(px(366.)).child(item(
                        "Link to thread".into(),
                        "link-2",
                        "",
                        Command::Link(true),
                    ));
                } else if self.selected.is_some() && p.controls.mutation.is_none() {
                    card = card.child(item(
                        if linked {
                            "Unlink from this thread"
                        } else {
                            "Link to this thread"
                        }
                        .into(),
                        if linked { "unlink-2" } else { "link-2" },
                        "",
                        Command::Link(!linked),
                    ));
                }
                card = card.child(item("Refresh".into(), "refresh-cw", "", Command::Refresh));
                if inbox || self.selected.is_some() {
                    card = card
                        .child(item(
                            "Ask a question".into(),
                            "message-circle-question-mark",
                            if inbox {
                                "Opens a thread that knows which pull request you mean."
                            } else {
                                "Adds the pull request to this thread's composer."
                            },
                            Command::Ask,
                        ))
                        .child(item(
                            "Explain this PR".into(),
                            "book-open",
                            "A walk through the diff and what to read closely.",
                            Command::Explain,
                        ))
                        .child(item(
                            if inbox {
                                "Fix findings in a thread"
                            } else {
                                "Fix findings in this thread"
                            }
                            .into(),
                            "hammer",
                            "",
                            Command::Fix,
                        ));
                }
                let write = self.can_change_pull(p);
                let open = data["state"] == "OPEN";
                if write && open {
                    let draft = if data["isDraft"] == true {
                        PullAction::Ready
                    } else {
                        PullAction::Draft
                    };
                    card = card.child(divider()).child(item(
                        draft.label().into(),
                        "git-pull-request-draft",
                        "",
                        Command::Change(draft),
                    ));
                    if data["isDraft"] != true && data["mergeable"] != "CONFLICTING" {
                        card = card.child(divider());
                        for action in [PullAction::Merge, PullAction::Squash, PullAction::Rebase] {
                            card = card.child(item(
                                action.label().into(),
                                "git-merge",
                                "",
                                Command::Change(action),
                            ));
                        }
                    }
                }
                card = card
                    .child(divider())
                    .child(item(
                        "Open on GitHub".into(),
                        "arrow-up-right",
                        "",
                        Command::Github,
                    ))
                    .child(item("Copy link".into(), "link", "", Command::Copy))
                    .child(item("Copy PR number".into(), "copy", "", Command::Number));
                if write && (open || data["state"] == "CLOSED") {
                    let action = if open {
                        PullAction::Close
                    } else {
                        PullAction::Reopen
                    };
                    card = card.child(divider()).child(item(
                        action.label().into(),
                        "git-pull-request-closed",
                        "",
                        Command::Change(action),
                    ));
                }
            }
            Popup::Confirm(action) => {
                let label = action.label();
                let action = action.clone();
                let details = match &action {
                    PullAction::Merge | PullAction::Rebase | PullAction::Squash => format!(
                        "{} → {} · {}",
                        field(data, "headRefName"),
                        field(data, "baseRefName"),
                        field(data, "headRefOid")
                            .chars()
                            .take(7)
                            .collect::<String>()
                    ),
                    PullAction::AddLabel(v)
                    | PullAction::RemoveLabel(v)
                    | PullAction::RequestReview(v)
                    | PullAction::RemoveReviewer(v) => v.clone(),
                    _ => field(data, "title"),
                };
                card = card
                    .p(px(14.))
                    .gap(px(10.))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(format!("{label} on GitHub?")),
                    )
                    .child(format!("{repo} #{number}"))
                    .child(small().text_color(self.dim()).child(details))
                    .child(
                        row()
                            .justify_end()
                            .gap(px(8.))
                            .child(
                                self.pr_button("pr-cancel", "Cancel")
                                    .px(px(9.))
                                    .child("Cancel")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.set_pr_popup(inbox, None, cx)
                                    })),
                            )
                            .child(
                                self.pr_button("pr-confirm", label)
                                    .px(px(9.))
                                    .text_color(rgb(0xffffff))
                                    .bg(if matches!(action, PullAction::Close) {
                                        rgb(0xdc2626)
                                    } else {
                                        rgb(0x1c4fe3)
                                    })
                                    .child(label)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.confirm_pr_change(inbox, action.clone(), cx)
                                    })),
                            ),
                    );
            }
            Popup::Filter => {
                top = 195.;
                card = card.w(px(180.));
                for filter in [None, Some("Comments"), Some("Reviews")] {
                    card = card.child(item(
                        filter.unwrap_or("All").into(),
                        if filter == p.controls.filter {
                            "check"
                        } else {
                            "message-square"
                        },
                        "",
                        Command::Filter(filter),
                    ));
                }
            }
            Popup::Edit { labels, input } => {
                top = if *labels { 254. } else { 222. };
                card = card
                    .p(px(10.))
                    .gap(px(5.))
                    .child(div().font_weight(weight()).child(if *labels {
                        "Edit labels"
                    } else {
                        "Edit reviewers"
                    }));
                let labels = *labels;
                for entry in items(data, if labels { "labels" } else { "reviewRequests" }) {
                    let name = field(entry, if labels { "name" } else { "login" });
                    if name.is_empty() {
                        continue;
                    }
                    let cmd = if labels {
                        PullAction::RemoveLabel(name.clone())
                    } else {
                        PullAction::RemoveReviewer(name.clone())
                    };
                    card = card.child(item(name, "x", "", Command::Change(cmd)));
                }
                let copy = input.clone();
                card = card.child(
                    row().gap(px(4.)).child(Input::new(input).flex_1()).child(
                        self.pr_button("add-name", "Add")
                            .px(px(7.))
                            .child("Add")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let name = copy.read(cx).value().trim().to_owned();
                                if !name.is_empty() {
                                    this.set_pr_popup(
                                        inbox,
                                        Some(Popup::Confirm(if labels {
                                            PullAction::AddLabel(name)
                                        } else {
                                            PullAction::RequestReview(name)
                                        })),
                                        cx,
                                    );
                                }
                            })),
                    ),
                );
            }
            Popup::Commits => {
                top = 222.;
                card = card.child(item(
                    "All commits".into(),
                    "git-branch",
                    "",
                    Command::Commit(None),
                ));
                for commit in items(data, "commits").iter().rev() {
                    let sha = field(commit, "oid");
                    card = card.child(item(
                        format!(
                            "{}  {}",
                            sha.chars().take(7).collect::<String>(),
                            field(commit, "messageHeadline")
                        ),
                        "git-commit-horizontal",
                        "",
                        Command::Commit(Some(sha)),
                    ));
                }
            }
        }
        card.top(px(top)).bottom_auto().when_else(
            matches!(popup, Popup::Commits | Popup::Edit { .. }),
            |s| s.left(px(16.)),
            |s| s.right(px(16.)),
        )
    }
}
