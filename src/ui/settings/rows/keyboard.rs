use super::*;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Control {
    Body,
    Mode(bool),
    Shuffle,
    Sample(usize),
    Action(usize, SampleAction),
    Resize,
    AddSpace,
    Token(Position),
    Menu(Item),
    Height(bool),
    Reset,
    Done,
    Close,
}

use Control::*;

impl Default for Control {
    fn default() -> Self {
        Self::Mode(false)
    }
}

impl Editor {
    fn tab(&mut self, layout: &RowLayout, backwards: bool) {
        let mut order = vec![Body, Mode(false), Mode(true), Shuffle];
        for i in self.order() {
            order.push(Sample(i));
            SampleAction::append_to(&mut order, layout, i);
        }
        order.push(Resize);
        order.push(AddSpace);
        for (n, line) in layout.lines.iter().enumerate() {
            for (i, &item) in line.iter().enumerate() {
                order.push(Token((n, i)));
                if item.form(layout).is_some() {
                    order.push(Menu(item));
                }
            }
        }
        order.push(Height(layout.fixed));
        if layout != &RowLayout::default() {
            order.push(Reset);
        }
        order.extend([Done, Close]);
        let current = order.iter().position(|&t| t == self.focus).unwrap_or(1);
        self.focus = order[if backwards {
            (current + order.len() - 1) % order.len()
        } else {
            (current + 1) % order.len()
        }];
    }

    pub(super) fn focused(&self, control: Control) -> bool {
        self.keyboard && self.focus == control && self.form.is_none() && self.snooze.is_none()
    }

    // Both the preview and the layout can scroll. Reveal the focused control
    // inside the preview first, then account for that move in the outer pane.
    pub(super) fn reveal_control(&self, control: Control) -> Option<AnyElement> {
        if !self.focused(control) || !self.reveal.replace(false) {
            return None;
        }
        let inner = matches!(control, Sample(_) | Action(..)).then(|| self.preview.clone());
        let outer = self.scroll.clone();
        Some(
            canvas(
                move |mut bounds, window, _| {
                    // Fast Tab presses can queue both an item and its menu
                    // before the frame that applies the first scroll.
                    // Leave the preview border and the editor's scroll fades clear.
                    let margin = if inner.is_some() { 24. } else { 0. };
                    let panes = [(inner, 1.), (Some(outer), margin)]
                        .map(|(pane, padding)| pane.map(|s| (s.offset().y, s, px(padding))));
                    window.on_next_frame(move |window, _| {
                        for (measured, scroll, padding) in panes.into_iter().flatten() {
                            let view = scroll.bounds();
                            let top = view.top() + padding;
                            let bottom = view.bottom() - padding;
                            let offset = scroll.offset();
                            bounds.origin.y += offset.y - measured;
                            if bounds.top() >= top && bounds.bottom() <= bottom {
                                continue;
                            }
                            // Keep partially visible cards against the nearest edge.
                            let shift = if padding > px(0.)
                                && bounds.top() < bottom
                                && bounds.bottom() > top
                            {
                                if bounds.top() < top {
                                    top - bounds.top()
                                } else {
                                    bottom - bounds.bottom()
                                }
                            } else {
                                view.center().y - bounds.center().y
                            };
                            let y = (offset.y + shift).clamp(-scroll.max_offset().y, px(0.));
                            if y != offset.y {
                                bounds.origin.y += y - offset.y;
                                scroll.set_offset(point(offset.x, y));
                                window.refresh();
                            }
                        }
                    });
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0()
            .into_any_element(),
        )
    }
}

impl Workspace {
    pub(super) fn row_button(
        &self,
        id: impl Into<SharedString>,
        control: Control,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let editor = &self.preferences.rows;
        let click = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            this.preferences.rows.keyboard = false;
            this.activate_row_control(control, window, cx);
        };
        let base = if matches!(control, Done) {
            self.settings_control(id, cx, click)
        } else {
            self.settings_click(id, cx, click)
        };
        base.relative()
        .when(
            editor.focused(control) && !matches!(control, Height(_)),
            |s| s.shadow(self.inset_focus_ring(2.)),
        )
        .when(!matches!(control, Done | Close | Reset), |s| {
            s.children(editor.reveal_control(control))
        })
    }

    pub(super) fn close_rows(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.preferences.dialog = None;
        self.preferences.rows.clear_hover_hint();
        // Restoring the opener must not move the page when it has reflowed
        // behind the dialog. The next Tab reveals the next setting normally.
        let opener = self
            .preferences
            .discovery
            .control(&"customize-rows".into(), cx);
        self.preferences.row_focus = Some(opener.clone());
        opener.focus(window, cx);
    }

    fn activate_row_control(
        &mut self,
        control: Control,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let editor = &mut self.preferences.rows;
        editor.focus = control;
        match control {
            Mode(multiple) => editor.multiple = multiple,
            Shuffle => {
                editor.shuffle = Id::new_v4().as_u128() as u64;
                editor.selected = None;
            }
            // Enter and Space only toggle the active example, even on a button.
            Sample(i) | Action(i, _) => editor.toggle_sample(i),
            Menu(item) => {
                editor.form = if editor.form.is_some_and(|(shown, _)| shown == item) {
                    None
                } else {
                    Some((item, editor.keyboard.then_some(false)))
                };
            }
            AddSpace => {
                let mut layout = RowLayout::read(self);
                layout.lines[2].push(Space);
                layout.save(self);
            }
            Height(fixed) => {
                let mut layout = RowLayout::read(self);
                if fixed != layout.fixed {
                    layout.fixed = fixed;
                    layout.save(self);
                }
            }
            Reset => {
                editor.focus = Done;
                editor.form = None;
                if RowLayout::read(self) != RowLayout::default() {
                    RowLayout::default().save(self);
                }
            }
            Done | Close => self.close_rows(window, cx),
            Body | Token(_) | Resize => {}
        }
    }

    pub(in crate::ui::settings) fn rows_key(
        &mut self,
        key: &str,
        shift: bool,
        win: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if key == "escape" && cx.stop_active_drag(win) {
            return true;
        }
        let layout = RowLayout::read(self);
        let editor = &mut self.preferences.rows;
        let focus = editor.focus;
        if key == "escape"
            && let Token((line, i)) = focus
            && editor.focused(focus)
            && !editor.hint_dismissed
            && layout.lines[line].get(i).is_some_and(|item| *item != Space)
        {
            editor.hint_dismissed = true;
            cx.notify();
            return true;
        }
        if key == "tab" {
            editor.form = None;
            editor.snooze = None;
            editor.tab(&layout, shift);
        } else if let Some(menu) = &mut editor.snooze {
            match key {
                "escape" => editor.snooze = None,
                "up" | "down" | "home" | "end" => menu.navigate(key),
                // The sample menu stays open and never schedules anything.
                "enter" | "space" => {}
                _ => return false,
            }
        } else if let Some((item, selected)) = editor.form {
            match key {
                "escape" => editor.form = None,
                "enter" | "space" => {
                    if let Some(choice) = selected {
                        self.choose_form(item, choice);
                    }
                }
                "up" | "down" => {
                    editor.form = Some((item, Some(selected.map_or(key == "up", |value| !value))))
                }
                "home" | "end" => editor.form = Some((item, Some(key == "end"))),
                _ => return false,
            }
        } else {
            match (focus, key) {
                (_, "escape") => self.close_rows(win, cx),
                (Action(i, SampleAction::Snooze), "up" | "down") => {
                    self.preview_snooze(i, Some(key));
                }
                (Resize, "left" | "right") => {
                    let limit = (unscale_px(win.viewport_size().width) - 118.).clamp(208., 684.);
                    let step = if key == "right" { 16. } else { -16. };
                    editor.width = (editor.width + step).clamp(208., limit);
                }
                (Resize, "home" | "end") => {
                    if key == "home" {
                        editor.preview.set_offset(Point::default());
                    } else {
                        editor.preview.scroll_to_bottom();
                    }
                }
                (Height(fixed), "left" | "right" | "up" | "down") => {
                    self.activate_row_control(Height(!fixed), win, cx)
                }
                (Menu(item), "up" | "down") => editor.form = Some((item, Some(key == "up"))),
                (Token((line, i)), "left" | "right" | "up" | "down") => {
                    let to = match key {
                        "left" if i > 0 => (line, i - 1),
                        "right" if i + 1 < layout.lines[line].len() => (line, i + 1),
                        "up" if line > 0 => (line - 1, i),
                        "down" if line < HIDDEN => (line + 1, i),
                        _ => return true,
                    };
                    self.move_item((line, i), to);
                }
                (Body, "up" | "down" | "pageup" | "pagedown" | "home" | "end") => {
                    let scroll = &editor.scroll;
                    let bottom = -scroll.max_offset().y;
                    let y = scroll.offset().y;
                    let page = scroll.bounds().size.height * 0.9;
                    let next = match key {
                        "home" => px(0.),
                        "end" => bottom,
                        "pageup" => y + page,
                        "pagedown" => y - page,
                        "up" => y + px(40.),
                        _ => y - px(40.),
                    };
                    scroll.set_offset(point(px(0.), next.clamp(bottom, px(0.))));
                }
                (_, "enter" | "space") => {
                    editor.keyboard = true;
                    self.activate_row_control(focus, win, cx);
                }
                _ => return false,
            }
        }
        let editor = &mut self.preferences.rows;
        if editor.focus != focus || key == "escape" {
            editor.hint_dismissed = false;
        }
        editor.clear_hover_hint();
        editor.keyboard = true;
        editor.reveal.set(true);
        cx.notify();
        true
    }
}
