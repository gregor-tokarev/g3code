use super::*;

// These controls belong to the examples. None carry a thread ID or dispatch
// sidebar commands, even when a real snooze preset is visible.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Action {
    Unpin,
    Snooze,
    Settle,
    Wake,
    Pull,
    Issues,
}

impl Action {
    pub(super) fn append_to(order: &mut Vec<Control>, layout: &RowLayout, i: usize) {
        let mut add = |action| order.push(Control::Action(i, action));
        for (n, line) in layout.lines[..HIDDEN].iter().enumerate() {
            // RowLayout draws the status at the end of Top when Time is hidden.
            let fallback = (n == 0 && layout.lines[HIDDEN].contains(&Time)).then_some(Time);
            for token in line.iter().copied().chain(fallback) {
                match token {
                    Mark if i == 0 => add(Self::Unpin),
                    Time => {
                        if i == 4 {
                            add(Self::Wake);
                        }
                        if i != 3 {
                            add(Self::Snooze);
                        }
                        add(Self::Settle);
                    }
                    Pull if matches!(i, 0 | 2 | 3 | 6) => add(Self::Pull),
                    Issues if matches!(i, 0 | 2 | 5) => add(Self::Issues),
                    _ => {}
                }
            }
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Unpin => "Unpin thread",
            Self::Snooze => "Snooze thread",
            Self::Settle => "Settle thread",
            Self::Wake => "Dismiss Woke notification",
            Self::Pull => "Pull request",
            Self::Issues => "Linked issues",
        }
    }
}

pub(super) struct Snooze {
    pub(super) sample: usize,
    entries: Vec<(String, String)>,
    selected: Option<usize>,
}

impl Snooze {
    pub(super) fn navigate(&mut self, key: &str) {
        let n = self.entries.len();
        self.selected = Some(match key {
            "home" => 0,
            "end" => n - 1,
            "up" => (self.selected.unwrap_or(0) + n - 1) % n,
            _ => (self.selected.unwrap_or(n - 1) + 1) % n,
        });
    }
}

impl Editor {
    pub(super) fn clear_hover_hint(&mut self) {
        self.hover_action = None;
        self.hover_delay = None;
    }
}

impl Workspace {
    fn sample_hover(&mut self, control: Control, hover: bool, cx: &mut Context<Self>) {
        let editor = &mut self.preferences.rows;
        if !hover {
            if editor.hover_action == Some(control) {
                editor.clear_hover_hint();
                cx.notify();
            }
            return;
        }
        if editor.snooze.is_some() || editor.hover_action == Some(control) {
            return;
        }
        // A pointer can take over a keyboard hint without taking focus.
        let immediate = editor.focused(control) && !editor.hint_dismissed;
        editor.hint_dismissed = true;
        editor.hover_action = Some(control);
        editor.hover_delay = (!immediate).then(|| {
            cx.spawn(async move |weak, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(350))
                    .await;
                let _ = weak.update(cx, |this, cx| {
                    this.preferences.rows.hover_delay = None;
                    cx.notify();
                });
            })
        });
        cx.notify();
    }

    pub(super) fn preview_snooze(&mut self, sample: usize, key: Option<&str>) {
        let mut menu = Snooze {
            sample,
            entries: self
                .snooze_options()
                .into_iter()
                .map(|(name, time, _)| (name, time))
                .collect(),
            selected: None,
        };
        menu.entries.push(("Custom…".into(), String::new()));
        if let Some(key) = key {
            menu.navigate(key);
        }
        self.preferences.rows.clear_hover_hint();
        self.preferences.rows.snooze = Some(menu);
    }

    fn sample_menu(&self, menu: &Snooze, cx: &Context<Self>) -> Div {
        let phone = self.preferences.phone;
        let trigger = self.preferences.rows.trigger.clone();
        let mut panel = col()
            .id("sample-presets")
            .w(px(if phone { 233. } else { 210. }))
            .max_h(px(380.))
            .overflow_y_scroll()
            .text_color(self.fg())
            .text_size(px(if phone { 16. } else { 14. }))
            .line_height(px(20.))
            .border_1()
            .border_color(self.edge())
            .rounded(px(8.))
            .shadow_lg()
            .bg(self.settings_menu_glass(self.surface()))
            .p(px(4.))
            .occlude()
            .cursor_default()
            .on_click(|_, _, cx| cx.stop_propagation())
            .on_mouse_down_out(cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                if !trigger.get().contains(&e.position) {
                    this.preferences.rows.snooze = None;
                    this.preferences.rows.keyboard = false;
                    cx.notify();
                }
            }));
        for (index, (name, when)) in menu.entries.iter().enumerate() {
            if index + 1 == menu.entries.len() {
                panel = panel.child(
                    div()
                        .flex_none()
                        .h(px(1.))
                        .mx(px(8.))
                        .my(px(4.))
                        .bg(self.edge()),
                );
            }
            panel = panel.child(
                row()
                    .flex_none()
                    .px(px(8.))
                    .h(px(if phone { 32. } else { 28. }))
                    .justify_between()
                    .rounded(px(4.))
                    .when(menu.selected == Some(index), |s| s.bg(self.over()))
                    .on_mouse_move(cx.listener(move |this, _, _, cx| {
                        if let Some(menu) = &mut this.preferences.rows.snooze
                            && menu.selected != Some(index)
                        {
                            menu.selected = Some(index);
                            cx.notify();
                        }
                    }))
                    .child(name.clone())
                    .child(div().text_color(self.dim()).child(when.clone())),
            );
        }
        div().absolute().inset_0().child(
            deferred(
                div().absolute().left_0().top_0().child(
                    anchored()
                        .position_mode(AnchoredPositionMode::Local)
                        .anchor(Anchor::TopRight)
                        .attach(
                            Bounds::new(Point::default(), size(px(22.), px(18.))),
                            Anchor::BottomRight,
                        )
                        .offset(point(px(0.), px(5.)))
                        .snap_to_window_with_margin(px(8.))
                        .child(panel),
                ),
            )
            .priority(7),
        )
    }

    pub(super) fn sample_button(
        &self,
        i: usize,
        action: Action,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let editor = &self.preferences.rows;
        let control = Control::Action(i, action);
        let focused = editor.focused(control);
        let label = action.label();
        let details = matches!(action, Action::Pull | Action::Issues);
        let mut button = row()
            .id(format!("example-{i}-{label}"))
            .aria_label(label)
            .relative()
            .flex_none()
            .justify_center()
            .when(focused, |s| s.shadow(self.inset_focus_ring(0.)))
            .children(editor.reveal_control(control))
            .on_click(cx.listener(move |this, _, _, cx| {
                let editor = &mut this.preferences.rows;
                editor.keyboard &= editor.focus == control;
                editor.focus = control;
                editor.hint_dismissed = true;
                editor.clear_hover_hint();
                match action {
                    Action::Snooze => {
                        if editor.snooze.take().is_none() {
                            this.preview_snooze(i, None);
                        }
                    }
                    Action::Unpin | Action::Settle | Action::Wake => editor.toggle_sample(i),
                    Action::Pull | Action::Issues => {}
                }
                cx.stop_propagation();
                cx.notify();
            }));
        if action == Action::Snooze
            && let Some(menu) = &editor.snooze
            && menu.sample == i
        {
            return button
                .child(chat::capture_bounds(&editor.trigger))
                .child(self.sample_menu(menu, cx));
        }
        let hover = editor.hover_action == Some(control);
        let show = (focused && !editor.hint_dismissed) || (hover && editor.hover_delay.is_none());
        if action == Action::Unpin {
            button =
                button.child(icon(if focused || hover { "pin-off" } else { "pin" }).size(px(12.)));
        }
        button = button.on_hover(cx.listener(move |this, over: &bool, win, cx| {
            // The details overlap the next badge. Keep them open while the
            // pointer crosses from the trigger into its own panel.
            if !*over
                && show
                && details
                && this
                    .preferences
                    .rows
                    .details
                    .get()
                    .contains(&win.mouse_position())
            {
                return;
            }
            this.sample_hover(control, *over, cx);
        }));
        if show && editor.snooze.is_none() {
            let mut hint = self.sample_hint(i, action);
            if details {
                hint = hint.child(chat::capture_bounds(&editor.details));
            }
            let panel = hint.id("row-preview-hint").when(details, |p| {
                p.occlude()
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                        this.sample_hover(control, *over, cx);
                    }))
            });
            let compact = self.preferences.phone;
            let (anchor, pos) = match (compact, action) {
                (true, Action::Settle) => {
                    (Anchor::RightCenter, div().left(px(-6.)).top(relative(0.5)))
                }
                (false, Action::Settle) => {
                    (Anchor::LeftCenter, div().right(px(-6.)).top(relative(0.5)))
                }
                (true, Action::Pull | Action::Issues) => {
                    (Anchor::TopRight, div().right_0().top(relative(1.)))
                }
                (false, Action::Pull | Action::Issues) => {
                    (Anchor::TopLeft, div().right_0().top_0())
                }
                _ => (Anchor::BottomCenter, div().left(relative(0.5)).top(px(-4.))),
            };
            let popup = pos.absolute().child(
                anchored()
                    .anchor(anchor)
                    .snap_to_window_with_margin(px(5.))
                    .child(panel),
            );
            // Deferred hints can cross the scroll view's edges. Only draw one
            // while its trigger is visible in both nested scroll views.
            button = button.child(
                canvas(
                    move |bounds, window, cx| {
                        if !window.content_mask().bounds.intersects(&bounds) {
                            return;
                        }
                        let mut layer = deferred(
                            div()
                                .w(bounds.size.width)
                                .h(bounds.size.height)
                                .child(popup),
                        )
                        .priority(6)
                        .into_any_element();
                        layer.layout_as_root(bounds.size.map(AvailableSpace::Definite), window, cx);
                        layer.prepaint_at(bounds.origin, window, cx);
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            );
        }
        button
    }

    fn sample_hint(&self, i: usize, action: Action) -> Div {
        let mut hint = col()
            .relative()
            .rounded(px(6.))
            .shadow_lg()
            .border_1()
            .border_color(self.edge())
            .bg(self.surface())
            .text_color(self.fg())
            .text_size(px(12.))
            .line_height(px(17.))
            .py(px(4.))
            .px(px(8.));
        if !matches!(action, Action::Pull | Action::Issues) {
            return hint.child(action.label());
        }
        let title = preview::TITLES[i];
        hint = hint.w(px(320.));
        if action == Action::Pull {
            let (number, color) = self.sample_pull(i);
            return hint.child(
                row()
                    .h(px(25.))
                    .gap(px(8.))
                    .child(
                        icon(PULL_REQUEST_ICON)
                            .size(px(12.))
                            .text_color(color)
                            .flex_none(),
                    )
                    .child(format!("#{number}"))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_color(self.fg().opacity(0.76))
                            .child(title),
                    ),
            );
        }
        let elapsed = match i {
            0 => "4m ago",
            2 => "35m ago",
            _ => "9m ago",
        };
        for issue in 0..Self::sample_issues(i) {
            hint = hint.child(
                row()
                    .h(px(44.))
                    .px(px(4.))
                    .gap(px(8.))
                    .child(icon("circle-dot").size(px(14.)).text_color(self.dim()))
                    .child(
                        col()
                            .gap(px(2.))
                            .child(
                                row()
                                    .gap(px(6.))
                                    .child(
                                        div()
                                            .text_color(self.dim())
                                            .child(format!("#{}", 41 + issue)),
                                    )
                                    .child(div().text_size(px(14.)).child(title)),
                            )
                            .child(
                                row()
                                    .gap(px(6.))
                                    .text_color(self.dim())
                                    .text_size(px(11.))
                                    .child(icon("github").size(px(12.)))
                                    .child("gregor-tokarev/g3code")
                                    .child(spacer())
                                    .child(elapsed),
                            ),
                    ),
            );
        }
        hint
    }
    pub(super) fn sample_pull(&self, i: usize) -> (&'static str, Rgba) {
        match i {
            0 => ("18642", rgb(0x00bc7d)),
            2 => ("18630", rgb(0xc4b4ff)),
            3 => ("18660", self.dim()),
            _ => ("18501", rgb(0xff6467)),
        }
    }

    pub(super) fn sample_issues(i: usize) -> usize {
        match i {
            0 => 2,
            2 => 1,
            5 => 3,
            _ => 0,
        }
    }
}
