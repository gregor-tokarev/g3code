use super::*;
use Item::*;
use kit::component::tooltip::Tooltip;
use sidebar::layout::{HIDDEN, Item, PREF, RowLayout};

mod keyboard;
mod preview;
mod sample;
use keyboard::Control;
use sample::Action as SampleAction;

type Position = (usize, usize);

#[derive(Default)]
pub(super) struct Editor {
    focus: Control,
    reveal: std::cell::Cell<bool>,
    preview: ScrollHandle,
    trigger: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
    details: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
    keyboard: bool,
    hint_dismissed: bool,
    form: Option<(Item, Option<bool>)>,
    multiple: bool,
    selected: Option<usize>,
    hovered: Option<usize>,
    hover_action: Option<Control>,
    hover_delay: Option<Task<()>>,
    snooze: Option<sample::Snooze>,
    shuffle: u64,
    width: f32,
    resizing: bool,
    scroll: ScrollHandle,
}

#[derive(Clone)]
struct Moving {
    from: Position,
    item: Item,
}

impl Render for Moving {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let (name, glyph) = self.item.label();
        row()
            .gap(px(6.))
            .h(px(28.))
            .px(px(8.))
            .rounded(px(6.))
            .bg(rgb(0x141414))
            .text_color(rgb(0xffffff))
            .text_size(px(12.))
            .shadow_md()
            .child(icon(glyph).size(px(14.)))
            .child(name)
    }
}

impl Item {
    fn label(self) -> (&'static str, &'static str) {
        match self {
            Mark => ("Project icon", "square-dashed"),
            Project => ("Project name", "folder"),
            Time => ("Time and status", "clock"),
            Title => ("Thread title", "type"),
            Host => ("Environment", "laptop"),
            Branch => ("Branch and worktree", "git-branch"),
            Terminals => ("Running terminals", "terminal"),
            Subagents => ("Running subagents", "bot"),
            Pull => ("Pull request", PULL_REQUEST_ICON),
            Issues => ("Linked issues", "circle-dot"),
            Provider => ("Provider", "cpu"),
            Space => ("Spacer", "plus"),
        }
    }
    fn form(self, layout: &RowLayout) -> Option<bool> {
        match self {
            Title => Some(layout.wrap),
            Host => Some(layout.compact_host),
            Branch => Some(layout.compact_branch),
            _ => None,
        }
    }
    fn option(self, second: bool) -> &'static str {
        match (self == Title, second) {
            (true, true) => "Wrap to two lines",
            (true, false) => "One line",
            (false, true) => "Icon only",
            (false, false) => "Icon and name",
        }
    }
}

impl Workspace {
    pub(super) fn rows_setting(&self, cx: &Context<Self>) -> Div {
        let customize = self
            .settings_button("customize-rows", cx, |this, w, cx| {
                this.preferences.rows = Editor {
                    width: this.sidebar_width,
                    keyboard: w.last_input_was_keyboard(),
                    ..Default::default()
                };
                this.preferences.dialog = Some(Dialog::Rows);
                this.focus.focus(w, cx);
            })
            .w(px(160.))
            .bg(self.scheme_color("outline-fill", self.outline_fill()))
            .when(self.preferences.phone, |s| {
                s.h(px(32.)).text_size(px(16.)).w_full()
            })
            .child("Customize");
        self.settings_row_with_reset(
            "Sidebar thread rows",
            "Choose what sidebar thread cards show, and where.",
            customize,
            self.reset_general(
                PREF,
                self.state.options.preferences.contains_key(PREF),
                "sidebar thread rows",
                cx,
            ),
        )
    }

    fn choose_form(&mut self, item: Item, second: bool) {
        let mut layout = RowLayout::read(self);
        match item {
            Title => layout.wrap = second,
            Host => layout.compact_host = second,
            Branch => layout.compact_branch = second,
            _ => return,
        }
        self.preferences.rows.form = None;
        layout.save(self);
    }

    fn move_item(&mut self, from: Position, to: Position) {
        let mut layout = RowLayout::read(self);
        let (line, i) = from;
        let (dest, index) = to;
        let Some(&item) = layout.lines[line].get(i) else {
            return;
        };
        if dest == HIDDEN && item == Title {
            return;
        }
        layout.lines[line].remove(i);
        let focus = if dest == HIDDEN && item == Space {
            layout.lines[line]
                .len()
                .checked_sub(1)
                .map(|last| (line, i.min(last)))
        } else {
            let pos = index.min(layout.lines[dest].len());
            layout.lines[dest].insert(pos, item);
            Some((dest, pos))
        };
        self.preferences.rows.focus = focus.map_or(Control::AddSpace, Control::Token);
        self.preferences.rows.form = None;
        layout.save(self);
    }

    fn item_menu(
        &self,
        item: Item,
        selected: Option<bool>,
        picked: bool,
        cx: &Context<Self>,
    ) -> Div {
        let name = item.label().0;
        let phone = self.preferences.phone;
        let side = px(if phone { 28. } else { 24. });
        let width = match (item, phone) {
            (Title, false) => 167.,
            (Title, true) => 183.,
            (Host, _) => 164.,
            (Branch, _) => 196.,
            _ => unreachable!(),
        };
        let trigger = self.preferences.rows.trigger.clone();
        let mut menu = col()
            .id("row-form-menu")
            .w(px(width))
            .border_1()
            .border_color(self.edge())
            .rounded(px(8.))
            .shadow_lg()
            .bg(self.settings_menu_glass(self.surface()))
            .p(px(4.))
            .occlude()
            .on_mouse_down_out(cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                if !trigger.get().contains(&e.position) {
                    this.preferences.rows.form = None;
                    this.preferences.rows.keyboard = false;
                    cx.notify()
                }
            }))
            .child(
                small()
                    .px(px(8.))
                    .py(px(5.5))
                    .text_color(self.dim())
                    .child(format!("Show {name} as")),
            );
        for second in [false, true] {
            menu = menu.child(
                self.settings_click(format!("row-variant-{second}"), cx, move |this, _, _| {
                    this.preferences.rows.keyboard = false;
                    this.choose_form(item, second)
                })
                .px(px(8.))
                .justify_between()
                .rounded(px(4.))
                .h(px(if phone { 32. } else { 28. }))
                .text_size(px(if phone { 16. } else { 14. }))
                .font_weight(FontWeight::NORMAL)
                .when(second == picked, |s| s.bg(self.over()))
                .when(Some(second) == selected && second != picked, |s| {
                    s.bg(self.fg().opacity(0.04))
                })
                .on_mouse_move(cx.listener(move |this, _, _, cx| {
                    let editor = &mut this.preferences.rows;
                    if editor.form.is_some() && editor.form != Some((item, Some(second))) {
                        editor.form = Some((item, Some(second)));
                        cx.notify();
                    }
                }))
                .child(item.option(second))
                .when(second == picked, |s| {
                    s.child(icon("check").size(px(14.)).text_color(self.fg()))
                }),
            );
        }
        div().absolute().inset_0().child(
            deferred(
                div().absolute().left_0().top_0().child(
                    anchored()
                        .position_mode(AnchoredPositionMode::Local)
                        .anchor(if phone {
                            Anchor::TopRight
                        } else {
                            Anchor::TopLeft
                        })
                        .attach(
                            Bounds::new(Point::default(), size(side, side)),
                            if phone {
                                Anchor::BottomRight
                            } else {
                                Anchor::BottomLeft
                            },
                        )
                        .offset(point(px(0.), px(4.)))
                        .snap_to_window_with_margin(px(8.))
                        .child(menu),
                ),
            )
            .priority(6),
        )
    }

    fn token_chip(
        &self,
        layout: &RowLayout,
        item: Item,
        pos: Position,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let (name, glyph) = item.label();
        let form = item.form(layout);
        let accent = self.settings_accent();
        let mut chip = row()
            .id(format!("row-item-{}-{}", pos.0, pos.1))
            .flex_none()
            .h(px(28.))
            .rounded(px(6.))
            .border_1()
            .border_color(self.settings_line())
            .bg(self.bg())
            .text_size(px(12.))
            .cursor(CursorStyle::OpenHand)
            .aria_label(format!("Move {name}"))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.preferences.rows.keyboard = false;
                    this.preferences.rows.focus = Control::Token(pos);
                    cx.notify()
                }),
            )
            .on_drag(Moving { from: pos, item }, |drag, _, _, cx| {
                cx.new(|_| drag.clone())
            })
            .drag_over::<Moving>(move |s, drag, _, _| {
                if drag.from != pos {
                    s.border_color(accent)
                } else {
                    s
                }
            })
            .on_drop(cx.listener(move |this, drag: &Moving, _, cx| {
                this.move_item(drag.from, pos);
                cx.notify();
                cx.stop_propagation()
            }));
        if item == Space {
            chip = chip
                .flex_1()
                .min_w(px(64.))
                .border_dashed()
                .justify_center()
                .border_color(self.dim().opacity(0.35))
                .text_color(self.dim().opacity(0.65))
                .child("space");
        } else {
            chip = chip
                .pl(px(4.))
                .pr(px(if form.is_some() { 2. } else { 8. }))
                .gap(px(6.))
                .child(
                    icon("grip-vertical")
                        .size(px(12.))
                        .text_color(self.dim().opacity(0.5)),
                )
                .child(icon(glyph).size(px(14.)).text_color(self.dim()))
                .child(
                    div()
                        .max_w(px(if item == Branch { 90. } else { 150. }))
                        .truncate()
                        .child(name),
                )
                .tooltip(move |win, cx| Tooltip::new(name).build(win, cx));
            if let Some(picked) = form {
                let mut button = self
                    .row_button(format!("option-{name}"), Control::Menu(item), cx)
                    .size(px(if self.preferences.phone { 28. } else { 24. }))
                    .ml(px(-4.))
                    .aria_label(format!("Show {name} as"))
                    .child(icon("chevron-down").size(px(13.)));
                if let Some((show, sel)) = self.preferences.rows.form
                    && show == item
                {
                    button = button
                        .bg(self.surface())
                        .child(chat::capture_bounds(&self.preferences.rows.trigger))
                        .child(self.item_menu(item, sel, picked, cx));
                }
                chip = chip
                    .child(
                        div()
                            .text_color(self.dim().opacity(0.72))
                            .child(item.option(picked)),
                    )
                    .child(button);
            }
        }
        let control = Control::Token(pos);
        chip.relative()
            .when(self.preferences.rows.focused(control), |s| {
                s.shadow(self.inset_focus_ring(0.)).when(
                    item != Space && !self.preferences.rows.hint_dismissed,
                    |s| self.usage_hint(s, format!("row-item-{}-{}", pos.0, pos.1), name, true, cx),
                )
            })
            .children(self.preferences.rows.reveal_control(control))
    }

    fn lanes(&self, layout: &RowLayout, cx: &Context<Self>) -> Div {
        let mut lanes = col().line_height(px(20.)).gap(px(6.)).flex_none();
        for (n, label) in ["Top", "Middle", "Bottom", "Hidden"]
            .iter()
            .copied()
            .enumerate()
        {
            let line = &layout.lines[n];
            let mut items = row().flex_1().min_w_0().gap(px(6.)).flex_wrap();
            for (i, &item) in line.iter().enumerate() {
                items = items.child(self.token_chip(layout, item, (n, i), cx));
            }
            if n == HIDDEN && line.is_empty() {
                items = items.child(muted_label("Drop an item here to hide it."));
            }
            let accent = self.settings_accent();
            lanes = lanes.child(
                row()
                    .id(("row-lane", n))
                    .flex_none()
                    .min_h(px(44.))
                    .rounded(px(8.))
                    .px(px(12.))
                    .py(px(6.))
                    .when(n == HIDDEN, |s| {
                        s.border_dashed()
                            .border_1()
                            .border_color(self.settings_line())
                    })
                    .when(n != HIDDEN, |s| s.bg(self.surface().opacity(0.5)))
                    .drag_over::<Moving>(move |s, drag, _, _| {
                        if n != HIDDEN || drag.item != Title {
                            s.bg(accent.opacity(0.12))
                        } else {
                            s
                        }
                    })
                    .on_drop(cx.listener(move |this, drag: &Moving, _, cx| {
                        this.move_item(drag.from, (n, usize::MAX));
                        cx.stop_propagation();
                        cx.notify()
                    }))
                    .child(
                        small()
                            .w(px(68.))
                            .flex_none()
                            .text_color(self.dim())
                            .child(label),
                    )
                    .child(items),
            );
        }
        lanes
    }

    fn height_choice(&self, fixed: bool, chosen: bool, cx: &Context<Self>) -> Stateful<Div> {
        let phone = self.preferences.phone;
        let mut sketch = col()
            .flex_none()
            .w(px(96.))
            .gap(px(3.))
            .p(px(6.))
            .rounded(px(6.))
            .bg(self.surface())
            .border_1()
            .border_color(self.edge());
        for n in 0..3 {
            let mut card = col()
                .gap(px(4.))
                .px(px(8.))
                .py(px(5.))
                .rounded(px(4.))
                .border_1()
                .border_color(self.settings_line())
                .bg(self.bg());
            for (i, width) in [41., 68., 54.].into_iter().enumerate() {
                let empty = matches!((n, i), (1, 0 | 2) | (2, 2));
                if fixed || !empty {
                    card = card.child(div().rounded_full().w(px(width)).h(px(4.)).when(
                        !empty,
                        |s| {
                            s.bg(if i == 1 {
                                self.fg().opacity(0.7)
                            } else {
                                self.dim().opacity(0.5)
                            })
                        },
                    ))
                }
            }
            sketch = sketch.child(card);
        }
        self.row_button(format!("row-height-{fixed}"), Control::Height(fixed), cx)
            .justify_start()
            .line_height(px(20.))
            .gap(px(12.))
            .p(px(10.))
            .h(px(if phone && !fixed { 114. } else { 138. }))
            .when_else(phone, |s| s.w_full(), |s| s.flex_1())
            .border_1()
            .border_color(self.settings_line())
            .when(chosen, |s| {
                s.border_color(self.settings_accent().opacity(0.6))
                    .bg(self.surface().opacity(0.4))
            })
            .font_weight(FontWeight::NORMAL)
            .child(sketch)
            .child(
                row()
                    .size(px(if phone { 18. } else { 16. }))
                    .justify_center()
                    .rounded_full()
                    .border_1()
                    .border_color(self.dim())
                    .when(chosen, |s| {
                        s.bg(self.settings_accent())
                            .border_color(self.settings_accent())
                            .child(div().size(px(6.)).rounded_full().bg(rgb(0xffffff)))
                    })
                    .when(self.preferences.rows.focused(Control::Height(fixed)), |s| {
                        s.relative().child(
                            div()
                                .absolute()
                                .inset(px(1.))
                                .rounded_full()
                                .border_1()
                                .border_color(self.bg()),
                        )
                    }),
            )
            .child(if fixed {
                "Same height"
            } else {
                "Fit each thread"
            })
    }

    pub(super) fn rows_dialog(&self, cx: &Context<Self>) -> Stateful<Div> {
        let layout = RowLayout::read(self);
        let phone = self.preferences.phone;
        let spacer = self
            .row_button("row-add-space", Control::AddSpace, cx)
            .line_height(px(20.))
            .h(px(if phone { 28. } else { 24. }))
            .px(px(8.))
            .text_size(px(if phone { 14. } else { 12. }))
            .text_color(self.dim())
            .child(icon("plus").size(px(14.)))
            .child("Spacer");
        let layout_heading = row()
            .flex_none()
            .mt(px(12.))
            .justify_between()
            .child(
                small()
                    .text_color(self.dim())
                    .child("Layout · drag items to move them"),
            )
            .child(spacer);
        let caption = || {
            small()
                .flex_none()
                .line_height(px(16.))
                .text_color(self.dim())
        };
        let status = caption().child("A thread's status, such as Working or Done, shows in place of its time. With the time hidden, the status stays at the end of the top line.");
        let content = col()
            .id("layout-editor")
            .h_full()
            .overflow_y_scroll()
            .track_scroll(&self.preferences.rows.scroll)
            .when(cfg!(target_os = "linux"), |s| s.line_height(px(40.)))
            .when(self.preferences.rows.focused(Control::Body), |s| {
                s.shadow(self.inset_focus_ring(0.))
            })
            .px(px(24.))
            .pb(px(19.))
            .gap(px(8.))
            .child(self.preview_toolbar(cx))
            .child(self.preview_cards(&layout, cx))
            .child(layout_heading)
            .child(self.lanes(&layout, cx))
            .child(status)
            .child(caption().mt(px(12.)).child("Row height"))
            .child(
                (if phone { col() } else { row() })
                    .flex_none()
                    .gap(px(12.))
                    .child(self.height_choice(false, !layout.fixed, cx))
                    .child(self.height_choice(true, layout.fixed, cx)),
            );
        let reset = self
            .row_button("rows-reset", Control::Reset, cx)
            .px(px(12.))
            .h(px(32.))
            .when(phone, |s| s.h(px(36.)).w_full().text_size(px(16.)))
            .when(layout == RowLayout::default(), |s| {
                s.opacity(0.6).cursor_default()
            })
            .child("Reset");
        let done = self
            .row_button("rows-done", Control::Done, cx)
            .px(px(12.))
            .h(px(32.))
            .when(phone, |s| s.h(px(36.)).w_full().text_size(px(16.)))
            .text_color(rgb(0xffffff))
            .bg(self.settings_accent())
            .hover(|s| s.bg(self.settings_accent().opacity(0.9)))
            .child("Done");
        let footer = if phone {
            col().child(done).child(reset)
        } else {
            row().justify_end().child(reset).child(done)
        };
        let panel = col()
            .id("customize-sidebar")
            .relative()
            .w(px(768.))
            .max_w_full()
            .max_h_full()
            .h_full()
            .rounded(px(16.))
            .overflow_hidden()
            .border_1()
            .when(phone, |s| s.w_full().rounded_none().border_0().border_t_1())
            .border_color(self.settings_line())
            .bg(self.bg())
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                col()
                    .px(px(24.))
                    .pt(px(24.))
                    .pb(px(if phone { 20. } else { 16. }))
                    .gap(px(8.))
                    .flex_none()
                    .child(
                        title("Sidebar thread rows")
                            .text_size(px(20.))
                            .line_height(px(28.)),
                    )
                    .child(
                        div()
                            .line_height(px(20.))
                            .text_color(self.dim())
                            .child("Choose what each thread row shows, and where."),
                    ),
            )
            .child(
                self.row_button("rows-x", Control::Close, cx)
                    .absolute()
                    .top(px(if phone { 12. } else { 10. }))
                    .right(px(if phone { 12. } else { 10. }))
                    .size(px(28.))
                    .text_color(self.dim())
                    .child(icon("x").size(px(16.))),
            )
            .child(
                div()
                    .flex_1()
                    .relative()
                    .min_h_0()
                    .child(content)
                    .overflow_hidden()
                    .child(scroll_fade(self.preferences.rows.scroll.clone(), self.bg()))
                    .child(
                        settings_scrollbar(&self.preferences.rows.scroll)
                            .mode(kit::component::scroll::ScrollbarMode::Scrolling),
                    ),
            )
            .child(footer.px(px(24.)).py(px(16.)).gap(px(8.)).flex_none());
        col()
            .id("rows-overlay")
            .absolute()
            .inset_0()
            .p(px(16.))
            .when(phone, |s| s.p_0().pt(px(48.)))
            .occlude()
            .items_center()
            .justify_center()
            .bg(self.dialog_tint(true, 0x000000d9))
            .on_click(cx.listener(|this, _, window, cx| {
                this.close_rows(window, cx);
                cx.stop_propagation();
                cx.notify()
            }))
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, w, cx| {
                if this.preferences.rows.resizing {
                    this.preferences.rows.width =
                        (unscale_px(e.position.x) * 2. - unscale_px(w.viewport_size().width)).clamp(
                            208.,
                            (unscale_px(w.viewport_size().width) - 118.).clamp(208., 684.),
                        );
                    cx.notify()
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.preferences.rows.resizing = false),
            )
            .child(panel)
    }
}
