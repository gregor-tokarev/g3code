use super::*;

const ACTIONS: [&str; 5] = [
    "Add to chat",
    "Copy",
    "Paste",
    "Select all",
    "Jump to latest",
];

pub(super) enum Popup {
    Actions {
        id: Id,
        _activation: Subscription,
        point: Point<Pixels>,
        selection: Option<TerminalExcerpt>,
        cursor: Option<usize>,
    },
    Selection {
        id: Id,
        _activation: Subscription,
        point: Point<Pixels>,
        selection: TerminalExcerpt,
    },
    Excerpt {
        thread: Id,
        anchor: Bounds<Pixels>,
        data: TerminalExcerpt,
        scroll: ScrollHandle,
    },
}

impl Workspace {
    pub(super) fn terminal_selection(&mut self) -> Option<TerminalExcerpt> {
        let id = self.console?;
        let Selection {
            start: (r1, c1),
            end: (r2, c2),
            ..
        } = *self.terminal_state.selections.get(&id)?;
        if (r1, c1) >= (r2, c2) {
            return None;
        }
        let index = self
            .consoles
            .iter()
            .filter(|t| Some(t.thread) == self.selected)
            .position(|t| t.id == id)?;
        let terminal = self.terminal_label(id, index);
        let screen = self
            .consoles
            .iter_mut()
            .find(|t| t.id == id)?
            .parser
            .screen_mut();
        let (rows, cols) = screen.size();
        if c1 > cols || c2 > cols {
            return None;
        }
        let saved = screen.scrollback();
        screen.set_scrollback(usize::MAX);
        let history = screen.scrollback();
        let start = usize::from(r1);
        let end = usize::from(r2);
        if end >= history + usize::from(rows) {
            screen.set_scrollback(saved);
            return None;
        }
        // Walk one viewport at a time, preserving hard line breaks and joining
        // soft wraps. Restore the user's viewport before returning the snapshot.
        let mut text = String::new();
        let mut first = None;
        let mut last = start;
        let mut soft = false;
        let mut top = 0;
        for row in start..=end {
            if row - top >= usize::from(rows) {
                top = row.min(history);
                screen.set_scrollback(history - top);
            }
            let r = (row - top) as u16;
            let from = if row == start { c1 } else { 0 };
            let to = if row == end { c2 } else { cols };
            let value = screen.contents_between(r, from, r, to);
            let wrapped = screen.row_wrapped(r);
            let value = if wrapped && row != end {
                value.as_str()
            } else {
                value.trim_end()
            };
            if !value.is_empty() {
                first.get_or_insert(row);
                last = row;
            }
            if row > start && !soft {
                text.push('\n');
            }
            text.push_str(value);
            soft = wrapped;
        }
        screen.set_scrollback(saved);
        Some(TerminalExcerpt {
            terminal,
            first: first? + 1,
            last: last + 1,
            text: text.trim_matches('\n').into(),
        })
    }

    pub(super) fn paste_terminal(&mut self, cx: &App) {
        let Some(text) = cx.read_from_clipboard().and_then(|i| i.text()) else {
            return;
        };
        let Some(term) = self
            .consoles
            .iter_mut()
            .find(|t| Some(t.id) == self.console)
        else {
            return;
        };
        let screen = term.parser.screen_mut();
        screen.set_scrollback(0);
        let text = text.replace("\r\n", "\n").replace('\n', "\r");
        let payload = if screen.bracketed_paste() {
            // An escape in clipboard data must not terminate bracketed paste.
            format!("\x1b[200~{}\x1b[201~", text.replace('\x1b', ""))
        } else {
            text
        };
        self.write_terminal(payload.into_bytes());
    }

    pub(super) fn open_terminal_menu(
        &mut self,
        id: Id,
        point: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.prevent_default();
        self.console = Some(id);
        // The menu moves focus to the terminal frame. A completed action
        // restores input, while Escape leaves the frame focused.
        let frame = cx.focus_handle();
        frame.focus(window, cx);
        self.terminal_state.menu_focus = Some(FrameFocus {
            id,
            handle: frame,
            outlined: false,
        });
        self.terminal_state.selecting = false;
        let activation = cx.observe_window_activation(window, |this, window, cx| {
            if !window.is_window_active() {
                this.terminal_state.popup = None;
                cx.notify();
            }
        });
        self.terminal_state.popup = Some(Popup::Actions {
            id,
            _activation: activation,
            point,
            selection: self.terminal_selection(),
            cursor: None,
        });
        cx.stop_propagation();
        cx.notify();
    }

    pub(super) fn dismiss_terminal_selection_pill(&mut self) {
        if matches!(self.terminal_state.popup, Some(Popup::Selection { .. })) {
            self.terminal_state.popup = None;
        }
    }

    pub(super) fn open_terminal_selection_pill(
        &mut self,
        id: Id,
        point: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.console != Some(id) {
            self.dismiss_terminal_selection_pill();
            return;
        }
        let Some(selection) = self
            .terminal_selection()
            .filter(|data| !data.text.trim().is_empty())
        else {
            self.dismiss_terminal_selection_pill();
            cx.notify();
            return;
        };
        let activation = cx.observe_window_activation(window, |this, window, cx| {
            if !window.is_window_active() {
                this.dismiss_terminal_selection_pill();
                cx.notify();
            }
        });
        self.terminal_state.popup = Some(Popup::Selection {
            id,
            _activation: activation,
            point,
            selection,
        });
        cx.notify();
    }

    fn add_terminal_selection_to_chat(
        &mut self,
        id: Id,
        data: TerminalExcerpt,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = self.queue_input().clone();
        let state = input.read(cx);
        if !state.is_editable() || state.is_composing() || state.selections().len() != 1 {
            return;
        }
        let text = state.value();
        let mut insert = data.marker();
        if state
            .tokens()
            .iter()
            .any(|span| span.token().text().as_ref() == insert)
        {
            return;
        }
        // Attach immediately before the selection and leave the
        // selected words intact. Reuse a space at the insertion point.
        let start = state.selected_range().start;
        let end = start + usize::from(text[start..].starts_with(' '));
        if start > 0 && !text[..start].ends_with(char::is_whitespace) {
            insert.insert(0, ' ');
        }
        insert.push(' ');
        let token = kit::component::input::InlineToken::new("terminal-insert", insert);
        input.update(cx, |input, cx| {
            if input
                .replace_range_with_token(start..end, token, window, cx)
                .is_ok()
            {
                input.focus(window, cx);
            }
        });
        self.terminal_state.selections.remove(&id);
    }

    fn terminal_selection_action(
        &mut self,
        add_to_chat: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(Popup::Selection { id, selection, .. }) = self.terminal_state.popup.take() else {
            return;
        };
        if Some(id) != self.console {
            return;
        }
        if add_to_chat {
            self.add_terminal_selection_to_chat(id, selection, window, cx);
        } else {
            cx.write_to_clipboard(ClipboardItem::new_string(selection.text));
            self.focus.focus(window, cx);
        }
        cx.notify();
    }

    fn select_terminal_contents(&mut self) {
        if let Some(term) = self
            .consoles
            .iter_mut()
            .find(|t| Some(t.id) == self.console)
        {
            self.terminal_state
                .selections
                .insert(term.id, term.select_all());
        }
    }

    // The terminal uses the workspace focus handle. Editable children handle
    // their own actions before these reach the workspace.
    pub(in crate::ui) fn terminal_menu_actions(
        &self,
        root: Stateful<Div>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        use kit::base::input::{Copy, Paste, SelectAll};
        root.on_action(cx.listener(|this, _: &Copy, window, cx| {
            if !this.terminal_focused(window) {
                cx.propagate();
            } else if let Some(data) = this.terminal_selection() {
                cx.write_to_clipboard(ClipboardItem::new_string(data.text));
            }
        }))
        .on_action(cx.listener(|this, _: &Paste, window, cx| {
            if this.terminal_focused(window) {
                this.paste_terminal(cx);
                cx.notify();
            } else {
                cx.propagate();
            }
        }))
        .on_action(cx.listener(|this, _: &SelectAll, window, cx| {
            if this.terminal_focused(window) {
                this.select_terminal_contents();
                cx.notify();
            } else {
                cx.propagate();
            }
        }))
    }

    fn terminal_action(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Popup::Actions { id, selection, .. }) = self.terminal_state.popup.take() else {
            return;
        };
        if Some(id) != self.console {
            return;
        }
        self.focus.focus(window, cx);
        match index {
            0 => {
                if let Some(data) = selection {
                    self.add_terminal_selection_to_chat(id, data, window, cx);
                }
            }
            1 => {
                if let Some(data) = selection {
                    cx.write_to_clipboard(ClipboardItem::new_string(data.text));
                }
            }
            2 => self.paste_terminal(cx),
            3 => self.select_terminal_contents(),
            4 => {
                if let Some(term) = self.consoles.iter_mut().find(|t| t.id == id) {
                    term.parser.screen_mut().set_scrollback(0);
                }
            }
            _ => {}
        }
        cx.notify();
    }

    pub(in crate::ui) fn terminal_popup_key(
        &mut self,
        k: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(popup) = self.terminal_state.popup.as_mut() else {
            if self.terminal_tab_key(k, window, cx) {
                return true;
            }
            if let Some(frame) = &mut self.terminal_state.menu_focus
                && self.console == Some(frame.id)
                && frame.handle.is_focused(window)
            {
                if k.key == "tab" && !k.modifiers.modified() {
                    self.focus.focus(window, cx);
                    cx.notify();
                    return true;
                }
                if !frame.outlined {
                    frame.outlined = true;
                    cx.notify();
                }
            }
            return false;
        };
        cx.notify();
        let Popup::Actions {
            cursor,
            selection,
            id,
            ..
        } = popup
        else {
            let visible = match popup {
                Popup::Selection { id, .. } => {
                    self.console == Some(*id)
                        && self
                            .terminal_state
                            .selections
                            .get(id)
                            .is_some_and(|s| s.start < s.end)
                }
                _ => true,
            };
            self.terminal_state.popup = None;
            return visible && k.key == "escape";
        };
        if self.console != Some(*id) {
            self.terminal_state.popup = None;
            return false;
        }
        let first = if selection.is_some() { 0 } else { 2 };
        let last = ACTIONS.len() - 1;
        match k.key.as_str() {
            "escape" => self.terminal_state.popup = None,
            "down" => *cursor = Some(cursor.filter(|i| *i < last).map_or(first, |i| i + 1)),
            "up" => *cursor = Some(cursor.filter(|i| *i > first).map_or(last, |i| i - 1)),
            "home" => *cursor = Some(first),
            "end" => *cursor = Some(last),
            "enter" => {
                if let Some(i) = *cursor {
                    self.terminal_action(i, window, cx);
                }
            }
            _ => {}
        }
        true
    }

    pub(in crate::ui) fn show_terminal_excerpt(
        &mut self,
        data: TerminalExcerpt,
        anchor: Bounds<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let Some(thread) = self.selected else { return };
        self.terminal_state.popup = Some(Popup::Excerpt {
            thread,
            data,
            anchor,
            scroll: ScrollHandle::new(),
        });
        cx.notify();
    }

    pub(in crate::ui) fn terminal_chip(label: SharedString, selected: bool, cx: &App) -> Div {
        let color = rgb(if Theme::global(cx).is_dark() {
            0x00bc86
        } else {
            0x007d5c
        });
        row()
            .gap(px(3.))
            .cursor_pointer()
            .text_color(color)
            .hover(|s| s.underline())
            .when(selected, |s| s.underline().bg(rgba(0x003cce38)))
            .child(icon("terminal").size(px(14.)).text_color(color))
            .child(div().min_w_0().truncate().child(label))
    }

    pub(in crate::ui) fn terminal_popup(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let popup = self.terminal_state.popup.as_ref()?;
        let viewport = window.viewport_size();
        let base = col()
            .id("terminal-popup")
            .absolute()
            .occlude()
            .shadow_lg()
            .on_mouse_down_out(cx.listener(|this, _, window, cx| {
                if let Some(Popup::Actions { .. }) = this.terminal_state.popup.take() {
                    window.prevent_default();
                    cx.stop_propagation();
                }
                cx.notify();
            }));
        match popup {
            Popup::Actions {
                id,
                point,
                selection,
                cursor,
                ..
            } if Some(*id) == self.console => {
                let over = self.over();
                let mut menu = base
                    .w(px(148.))
                    .p(px(4.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(if self.state.options.light {
                        self.edge()
                    } else {
                        rgb(0x282828)
                    })
                    .bg(self.surface())
                    .text_color(self.fg())
                    .left(point.x.min(viewport.width - px(156.)).max(px(8.)))
                    .top(point.y.min(viewport.height - px(176.)).max(px(8.)))
                    .text_size(px(13.))
                    .font_weight(FontWeight::NORMAL);
                for (index, label) in ACTIONS.into_iter().enumerate() {
                    let enabled = index >= 2 || selection.is_some();
                    menu = menu.child(
                        row()
                            .id(("terminal-action", index))
                            .h(px(28.))
                            .px(px(10.))
                            .rounded(px(4.))
                            .text_color(if enabled {
                                self.fg()
                            } else {
                                self.dim().opacity(0.55)
                            })
                            .child(label)
                            .when(enabled, |s| {
                                s.cursor_pointer()
                                    .when(*cursor == Some(index), |s| s.bg(over))
                                    .hover(move |s| s.bg(over))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.terminal_action(index, window, cx)
                                    }))
                            }),
                    );
                }
                Some(menu)
            }
            Popup::Selection { id, point, .. }
                if Some(*id) == self.console
                    && self
                        .terminal_state
                        .selections
                        .get(id)
                        .is_some_and(|s| s.start < s.end) =>
            {
                let over = self.over();
                let pill_width = px(188.);
                let pill_height = px(32.);
                let x = (point.x - pill_width / 2.)
                    .clamp(px(8.), (viewport.width - pill_width - px(8.)).max(px(8.)));
                let y = if point.y + px(10.) + pill_height <= viewport.height - px(8.) {
                    point.y + px(10.)
                } else {
                    (point.y - pill_height - px(10.)).max(px(8.))
                };
                let can_add = self.queue_input().read(cx).is_editable();
                let pill = row()
                    .h(pill_height)
                    .px(px(4.))
                    .gap(px(2.))
                    .items_center()
                    .whitespace_nowrap()
                    .child(
                        row()
                            .id("terminal-selection-add")
                            .h(px(24.))
                            .px(px(8.))
                            .gap(px(5.))
                            .rounded(px(5.))
                            .text_color(if can_add {
                                self.fg()
                            } else {
                                self.dim().opacity(0.55)
                            })
                            .child(icon("quote").size(px(12.)).text_color(if can_add {
                                self.dim()
                            } else {
                                self.dim().opacity(0.55)
                            }))
                            .child("Add to chat")
                            .when(can_add, |s| {
                                s.cursor_pointer()
                                    .hover(move |s| s.bg(over))
                                    .on_mouse_down(MouseButton::Left, |_, window, cx| {
                                        window.prevent_default();
                                        cx.stop_propagation();
                                    })
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.terminal_selection_action(true, window, cx);
                                    }))
                            }),
                    )
                    .child(div().w(px(1.)).h(px(14.)).bg(self.edge()))
                    .child(
                        row()
                            .id("terminal-selection-copy")
                            .h(px(24.))
                            .px(px(8.))
                            .gap(px(5.))
                            .rounded(px(5.))
                            .cursor_pointer()
                            .text_color(self.fg())
                            .hover(move |s| s.bg(over))
                            .child(icon("copy").size(px(12.)).text_color(self.dim()))
                            .child("Copy")
                            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                                window.prevent_default();
                                cx.stop_propagation();
                            })
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.terminal_selection_action(false, window, cx);
                            })),
                    );
                Some(
                    base.left(x)
                        .top(y)
                        .rounded(px(8.))
                        .border_1()
                        .border_color(if self.state.options.light {
                            self.edge()
                        } else {
                            rgb(0x282828)
                        })
                        .bg(self.surface())
                        .text_color(self.fg())
                        .text_size(px(12.))
                        .font_weight(FontWeight::NORMAL)
                        .child(pill),
                )
            }
            Popup::Excerpt {
                thread,
                anchor,
                data,
                scroll,
            } if Some(*thread) == self.selected => {
                use kit::component::scroll::{Scrollbar, ScrollbarMode};
                let width = px(384.).min(viewport.width - px(16.));
                let height = px(81. + 20. * data.text.lines().count() as f32)
                    .min(px(377.))
                    .min(viewport.height - px(16.));
                let y = if anchor.top() >= height + px(6.) {
                    anchor.top() - height - px(1.)
                } else {
                    (anchor.bottom() + px(2.)).min(viewport.height - height - px(8.))
                };
                let line = if data.first == data.last {
                    format!("Line {}", data.first)
                } else {
                    format!("Lines {}–{}", data.first, data.last)
                };
                Some(
                    base.left(
                        (anchor.center().x - width / 2.)
                            .clamp(px(8.), (viewport.width - width - px(8.)).max(px(8.))),
                    )
                    .top(y)
                    .w(width)
                    .h(height)
                    .rounded(px(8.))
                    .border_1()
                    .border_color(self.edge())
                    .bg(self.surface())
                    .px(px(12.))
                    .py(px(8.))
                    .child(
                        col()
                            .rounded(px(6.))
                            .min_h_0()
                            .overflow_hidden()
                            .bg(self.bg())
                            .border_1()
                            .border_color(self.edge())
                            .child(
                                row()
                                    .flex_none()
                                    .h(px(36.))
                                    .px(px(12.))
                                    .gap(px(8.))
                                    .border_b_1()
                                    .border_color(self.edge())
                                    .child(icon("terminal").size(px(16.)).text_color(rgb(0x00bc86)))
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(px(14.))
                                            .font_weight(weight())
                                            .child(data.terminal.clone()),
                                    )
                                    .child(spacer())
                                    .child(
                                        div().text_size(px(12.)).text_color(self.dim()).child(line),
                                    ),
                            )
                            .child(
                                col()
                                    .relative()
                                    .min_h_0()
                                    .child(
                                        div()
                                            .id("terminal-snapshot")
                                            .track_scroll(scroll)
                                            .min_h_0()
                                            .overflow_y_scroll()
                                            .overflow_x_scroll()
                                            .font_family(self.code_font().to_owned())
                                            .p(px(12.))
                                            .bg(self.surface().opacity(0.65))
                                            .text_size(px(12.))
                                            .line_height(px(19.5))
                                            .whitespace_nowrap()
                                            .child(broadcast::label(data.text.clone(), cx)),
                                    )
                                    .child(
                                        Scrollbar::vertical(scroll)
                                            .mode(ScrollbarMode::Always)
                                            .styles(|styles| {
                                                styles
                                                    .track(|s| {
                                                        s.width(px(6.)).bg(transparent_black())
                                                    })
                                                    .thumb(|s| {
                                                        s.width(px(6.))
                                                            .radius(px(3.))
                                                            .inset(px(0.))
                                                            .bg(rgba(0x99999999))
                                                    })
                                            }),
                                    ),
                            ),
                    ),
                )
            }
            _ => None,
        }
    }
}
