use super::*;

impl Menu {
    pub(in crate::ui) fn asks_confirmation(self) -> bool {
        matches!(
            self,
            Self::ConfirmTerminal(_)
                | Self::Group(GroupMenu::Ungroup)
                | Self::ConfirmDelete(_)
                | Self::ConfirmHost(..)
                | Self::ConfirmOrganize(..)
                | Self::ConfirmSelection(_)
                | Self::ConfirmInstallUpdate
                | Self::ConfirmRewind(..)
        )
    }
}

impl Workspace {
    pub(in crate::ui) fn confirmation_key(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let items = self.items(cx);
        let count = items.len();
        match key {
            "escape" => self.act(Act::Dismiss, window, cx),
            "tab" if count > 0 => {
                let backward = window.modifiers().shift;
                self.cursor = if self.cursor >= count {
                    if backward { count - 1 } else { 0 }
                } else if backward {
                    (self.cursor + count - 1) % count
                } else {
                    (self.cursor + 1) % count
                };
                self.menu_navigated = true;
            }
            "left" | "up" if count > 0 => {
                self.cursor = if self.cursor >= count {
                    count - 1
                } else {
                    (self.cursor + count - 1) % count
                };
                self.menu_navigated = true;
            }
            "right" | "down" if count > 0 => {
                self.cursor = if self.cursor >= count {
                    0
                } else {
                    (self.cursor + 1) % count
                };
                self.menu_navigated = true;
            }
            "space" | "enter" => {
                let selected = items
                    .get(self.cursor)
                    .map_or(Act::Dismiss, |i| i.action.clone());
                self.act(selected, window, cx);
            }
            _ => return,
        }
        cx.notify();
    }

    pub(super) fn confirmation_view(&self, menu: Menu, cx: &Context<Self>) -> Stateful<Div> {
        let remote = if let Menu::ConfirmHost(host, ..) = menu {
            self.other_host(host, cx)
        } else {
            None
        };
        let thread_name = |id| {
            if matches!(menu, Menu::ConfirmHost(..)) && remote.is_none() {
                return "disconnected thread";
            }
            remote
                .as_ref()
                .map_or(self, |view| view.read(cx))
                .state
                .threads
                .iter()
                .find(|t| t.id == id)
                .map_or("this thread", |t| t.title.as_str())
        };
        let terminal_detail;
        let (heading, detail, destructive) = match menu {
            Menu::Group(GroupMenu::Ungroup) => (
                "Ungroup threads".into(),
                "Threads stay in their current lists.",
                false,
            ),
            Menu::ConfirmTerminal(id)
                if self
                    .panel_state
                    .terminal_close
                    .as_ref()
                    .is_some_and(|close| close.token == id) =>
            {
                let (heading, detail) = self.terminal_close_text(id).unwrap();
                terminal_detail = detail;
                (heading, terminal_detail.as_str(), true)
            }
            Menu::ConfirmTerminal(id) => {
                let number = self
                    .consoles
                    .iter()
                    .find(|c| c.id == id)
                    .and_then(|active| {
                        self.consoles
                            .iter()
                            .filter(|c| c.thread == active.thread)
                            .position(|c| c.id == id)
                    });
                (
                    number.map_or_else(
                        || "Terminal closed".into(),
                        |n| format!("Close terminal \"{}\"?", self.terminal_label(id, n)),
                    ),
                    "This stops the running process and clears its history.",
                    true,
                )
            }
            Menu::ConfirmSelection(op) => {
                let delete = op == sidebar::selection::Operation::Delete;
                let count = self.selection_count(op, cx);
                let action = if delete { "Delete" } else { "Unpin" };
                (
                    format!(
                        "{action} {count} thread{}?",
                        if count == 1 { "" } else { "s" }
                    ),
                    if delete {
                        "This permanently clears conversation history for these threads."
                    } else {
                        "This will move these threads out of your pinned section."
                    },
                    delete,
                )
            }
            Menu::ConfirmDelete(id) if self.panel == Some(Panel::Side(id)) => (
                format!("Delete side chat \"{}\"?", self.side_title(id)),
                "This permanently clears its conversation history.",
                true,
            ),
            Menu::ConfirmDelete(id)
            | Menu::ConfirmHost(_, id, actions::HostConfirmation::Delete) => (
                format!("Delete thread \"{}\"?", thread_name(id)),
                "This permanently clears conversation history for this thread.",
                true,
            ),
            Menu::ConfirmOrganize(id, Section::Archived)
            | Menu::ConfirmHost(_, id, actions::HostConfirmation::Archive) => (
                format!("Archive thread \"{}\"?", thread_name(id)),
                "This moves the thread to your archive.",
                false,
            ),
            Menu::ConfirmOrganize(id, _)
            | Menu::ConfirmHost(_, id, actions::HostConfirmation::Unpin) => (
                format!("Unpin thread \"{}\"?", thread_name(id)),
                "This will move the thread out of your pinned section.",
                false,
            ),
            Menu::ConfirmInstallUpdate => (
                match cx.global::<Updates>().state.version() {
                    Some(v) => format!("Install update {v} and restart G3 Code?"),
                    None => "Install update and restart G3 Code?".into(),
                },
                "Any running tasks will be interrupted. Make sure you're ready before continuing.",
                false,
            ),
            Menu::ConfirmRewind(id, key) => (
                "Edit from here?".into(),
                self.rewind_description(id, key),
                false,
            ),
            _ => unreachable!(),
        };
        let rewind = matches!(menu, Menu::ConfirmRewind(..));
        let actions = self.items(cx);
        let mut buttons = row()
            .flex_wrap()
            .justify_end()
            .gap(px(8.))
            .py(px(16.))
            .px(px(24.))
            .bg(rgba(0x8888880b))
            .border_t_1()
            .border_color(self.edge());
        for (index, item) in actions.into_iter().enumerate() {
            let label = if index == 0 {
                "Cancel".to_owned()
            } else if rewind || menu == Menu::Group(GroupMenu::Ungroup) {
                item.title.clone()
            } else {
                "Confirm".to_owned()
            };
            let is_destructive = if rewind {
                matches!(
                    item.action,
                    Act::Request(Request::Edit(
                        _,
                        Edit::RewindWithFiles {
                            rollback_files: true,
                            ..
                        }
                    ))
                )
            } else {
                destructive
            };
            buttons = buttons.child(
                self.button_base(format!("confirm-{index}"), item.action, cx)
                    .aria_label(label.clone())
                    .relative()
                    .px(px(11.))
                    .h(px(32.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(self.fg().opacity(0.14))
                    .when(index == 0, |s| s.bg(self.surface()))
                    .when(index != 0, |s| {
                        s.bg(if is_destructive {
                            rgb(0xff4149)
                        } else {
                            self.scheme_color("accent", rgb(0x346bf1))
                        })
                        .text_color(rgb(0xffffff))
                    })
                    .when(self.menu_navigated && self.cursor == index, |s| {
                        s.child(
                            div()
                                .absolute()
                                .inset_0()
                                .rounded(px(7.))
                                .border_2()
                                .border_color(self.scheme_color("accent", rgb(0x346bf1))),
                        )
                    })
                    .hover(|s| s.opacity(0.84))
                    .child(label),
            );
        }
        col()
            .id("confirm-overlay")
            .absolute()
            .inset_0()
            .occlude()
            .items_center()
            .justify_center()
            .bg(self.dialog_tint(false, 0x000000c0))
            .on_click(cx.listener(|this, _, w, cx| this.act(Act::Dismiss, w, cx)))
            .child(
                col()
                    .id("confirmation")
                    .w(px(512.))
                    .max_w(relative(0.95))
                    .max_h(relative(0.95))
                    .rounded(px(16.))
                    .border_1()
                    .border_color(self.edge())
                    .bg(self.bg())
                    .overflow_hidden()
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(
                        col()
                            .id("confirm-copy")
                            .min_h_0()
                            .overflow_y_scroll()
                            .p(px(24.))
                            .gap(px(8.))
                            .child(title(heading).text_size(px(20.)).line_height(px(28.)))
                            .child(
                                div()
                                    .line_height(px(20.))
                                    .text_color(self.dim())
                                    .child(detail.to_owned()),
                            ),
                    )
                    .child(buttons.flex_none()),
            )
    }
}
