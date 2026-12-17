use super::*;

pub(super) const TITLES: [&str; 8] = [
    "Add dynamic workflows to mobile",
    "Rename the settings sections",
    "Fix the flaky deploy check",
    "Upgrade the editor to the new API",
    "Review the onboarding copy",
    "Speed up the build cache",
    "Find out why the sidebar jumps when the window is resized in split view",
    "Quick question about the sidebar",
];
const BRANCHES: [&str; 8] = [
    "g3/mobile-workflows",
    "feature/settings-rename",
    "fix/deploy-check",
    "perf/build-cache",
    "",
    "perf/build-cache",
    "fix/sidebar-jumps-when-the-window-is-resized-in-split-view",
    "",
];

impl Editor {
    pub(super) fn toggle_sample(&mut self, i: usize) {
        self.selected = (self.selected != Some(i)).then_some(i);
    }

    pub(super) fn order(&self) -> [usize; 8] {
        let mut order = [0, 1, 2, 3, 4, 5, 6, 7];
        let mut seed = self.shuffle;
        if seed != 0 {
            for j in (1..8).rev() {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                order.swap(j, ((seed >> 32) as usize) % (j + 1));
            }
        }
        order
    }
}

impl Workspace {
    pub(super) fn preview_toolbar(&self, cx: &Context<Self>) -> Div {
        let phone = self.preferences.phone;
        let height = px(if phone { 28. } else { 24. });
        let mut bar = row()
            .flex_none()
            .max_w_full()
            .flex_wrap()
            .gap(px(4.))
            .text_size(px(if phone { 14. } else { 12. }))
            .line_height(px(20.))
            .text_color(self.dim());
        for multiple in [false, true] {
            bar = bar.child(
                self.row_button(
                    format!("sample-mode-{multiple}"),
                    Control::Mode(multiple),
                    cx,
                )
                .px(px(8.))
                .h(height)
                .when(self.preferences.rows.multiple == multiple, |s| {
                    s.bg(self.surface()).text_color(self.fg())
                })
                .child(if multiple {
                    "Multiple environments"
                } else {
                    "One environment"
                }),
            );
        }
        let controls = bar.child(
            self.row_button("shuffle-cards", Control::Shuffle, cx)
                .h(height)
                .px(px(8.))
                .gap(px(4.))
                .child(icon("shuffle").size(px(14.)))
                .child("Randomize"),
        );
        row()
            .w_full()
            .flex_none()
            .flex_wrap()
            .justify_between()
            .gap(px(8.))
            .child(
                small()
                    .line_height(px(16.))
                    .text_color(self.dim())
                    .child("Preview"),
            )
            .child(controls)
    }

    pub(super) fn preview_cards(&self, layout: &RowLayout, cx: &Context<Self>) -> Stateful<Div> {
        let editor = &self.preferences.rows;
        let light = self.state.options.light;
        let hover = self.sidebar_hover();
        let selected = self.scheme_color(
            "sidebarRowActive",
            self.scheme_color(
                "sidebar-selected",
                if light { self.surface() } else { rgb(0x1e1e1e) },
            ),
        );
        let mut cards = col()
            .relative()
            .rounded(px(6.))
            .px(px(4.))
            .py(px(4.))
            .w(px(editor.width))
            .max_w_full()
            .flex_none()
            .bg(if self.state.options.light {
                rgb(0xfafafa)
            } else {
                self.scheme_color("sidebar", rgb(0x101010))
            });
        for i in editor.order() {
            let active = editor.selected == Some(i);
            let sample = layout.draw(self.dim(), None, |item| {
                self.sample_part(layout, item, i, cx)
            });
            cards = cards.child(
                col()
                    .id(("sample-card", i))
                    .relative()
                    .children(editor.reveal_control(Control::Sample(i)))
                    .px(px(10.))
                    .my(px(2.))
                    .pt(px(10.))
                    .pb(px(8.))
                    .w_full()
                    .flex_none()
                    .rounded(px(6.))
                    .when_else(
                        active,
                        |s| {
                            s.bg(selected).when(light, |s| {
                                s.shadow(vec![BoxShadow {
                                    inset: true,
                                    color: self.edge().opacity(0.7).into(),
                                    offset: Point::default(),
                                    blur_radius: px(0.),
                                    spread_radius: px(1.),
                                }])
                            })
                        },
                        |s| s.hover(|s| s.bg(hover)),
                    )
                    .when(editor.focused(Control::Sample(i)), |s| {
                        s.shadow(self.inset_focus_ring(0.))
                    })
                    .cursor_pointer()
                    .on_hover(cx.listener(move |this, hover: &bool, _, cx| {
                        let row = &mut this.preferences.rows.hovered;
                        if *hover || *row == Some(i) {
                            *row = hover.then_some(i);
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.preferences.rows.keyboard = false;
                        this.preferences.rows.focus = Control::Sample(i);
                        this.preferences.rows.toggle_sample(i);
                        cx.stop_propagation();
                        cx.notify()
                    }))
                    .child(sample),
            );
        }
        let accent = self.settings_accent();
        cards = cards.child(
            row()
                .id("preview-width")
                .absolute()
                .top_0()
                .bottom_0()
                .right(px(-8.))
                .w(px(12.))
                .cursor_col_resize()
                .aria_label("Resize preview")
                .justify_center()
                .py(px(8.))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, event: &MouseDownEvent, _, cx| {
                        this.preferences.rows.resizing = event.click_count == 1;
                        this.preferences.rows.focus = Control::Resize;
                        this.preferences.rows.keyboard = false;
                        if event.click_count == 2 {
                            this.preferences.rows.width = this.sidebar_width;
                        }
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .w(px(2.))
                        .h_full()
                        .bg(if editor.focused(Control::Resize) {
                            accent
                        } else {
                            self.edge()
                        })
                        .hover(move |s| s.bg(accent)),
                ),
        );
        row()
            .id("row-previews")
            .track_scroll(&editor.preview)
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .w_full()
            .flex_none()
            .max_h(px(384.))
            .overflow_y_scroll()
            .items_start()
            .justify_center()
            .rounded(px(8.))
            .border_1()
            .border_color(self.settings_line())
            .bg(self.surface().opacity(0.6))
            .px(px(16.))
            .py(px(12.))
            .child(cards)
    }

    fn sample_part(
        &self,
        layout: &RowLayout,
        item: Item,
        i: usize,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let editor = &self.preferences.rows;
        let active = editor.selected == Some(i)
            || editor.hovered == Some(i)
            || editor.focused(Control::Sample(i));
        let actions = editor.hovered == Some(i)
            || editor.focused(Control::Action(i, SampleAction::Snooze))
            || editor.focused(Control::Action(i, SampleAction::Settle))
            || editor.snooze.as_ref().is_some_and(|menu| menu.sample == i);
        let web = matches!(i, 1 | 3 | 4);
        let remote = self.preferences.rows.multiple && matches!(i, 1 | 3 | 5);
        let tint = if self.state.options.light {
            rgb(0x0084d1)
        } else {
            rgb(0x51a2ff)
        };
        let element = match item {
            Mark => {
                let color = if web { rgb(0x00d492) } else { tint };
                row()
                    .gap(px(6.))
                    .flex_none()
                    .child(
                        row()
                            .justify_center()
                            .size(px(16.))
                            .rounded(px(3.))
                            .text_size(px(7.5))
                            .font_weight(FontWeight::BOLD)
                            .bg(color.opacity(0.13))
                            .text_color(color)
                            .child(if web { "WS" } else { "G3" }),
                    )
                    .when(i == 0, |s| {
                        s.child(
                            self.sample_button(i, SampleAction::Unpin, cx)
                                .size(px(12.))
                                .rounded(px(2.)),
                        )
                    })
                    .into_any_element()
            }
            Project => div()
                .min_w_0()
                .truncate()
                .child(if web { "website" } else { "g3code" })
                .into_any_element(),
            Title => layout
                .title(
                    TITLES[i].into(),
                    if active || matches!(i, 1 | 2 | 4 | 6) {
                        self.fg()
                    } else if i == 0 {
                        self.dim()
                    } else {
                        self.fg().opacity(0.76)
                    },
                )
                .when(i == 0 || i == 3, |s| s.font_weight(FontWeight::NORMAL))
                .into_any_element(),
            Host => layout
                .label(
                    item,
                    if remote { "laptop" } else { "monitor" },
                    if remote { "Studio Mac" } else { self.machine() }.into(),
                )
                .into_any_element(),
            Branch if !BRANCHES[i].is_empty() => layout
                .label(item, "git-branch", BRANCHES[i].into())
                .into_any_element(),
            Provider => provider_icon("Codex")
                .size(px(14.))
                .opacity(0.55)
                .into_any_element(),
            Pull if matches!(i, 0 | 2 | 3 | 6) => {
                let (n, color) = self.sample_pull(i);
                self.sample_button(i, SampleAction::Pull, cx)
                    .gap(px(2.))
                    .text_color(color)
                    .child(icon(PULL_REQUEST_ICON).size(px(12.)).text_color(color))
                    .child(n)
                    .into_any_element()
            }
            Issues if Self::sample_issues(i) > 0 => {
                let count = Self::sample_issues(i);
                self.sample_button(i, SampleAction::Issues, cx)
                    .gap(px(2.))
                    .child(icon("circle-dot").size(px(12.)))
                    .child(if count == 1 {
                        "41".to_owned()
                    } else {
                        format!("+{count}")
                    })
                    .into_any_element()
            }
            Subagents if i == 5 => row()
                .flex_none()
                .gap(px(2.))
                .child(icon("bot").size(px(12.)))
                .child("2")
                .into_any_element(),
            Time if actions || i == 4 => {
                let mut strip = row().flex_none().h(px(16.));
                if i == 4 {
                    let amber = rgb(0xffb900);
                    strip = strip.child(
                        self.sample_button(i, SampleAction::Wake, cx)
                            .text_color(amber)
                            .gap(px(4.))
                            .rounded(px(4.))
                            .child(icon("alarm-clock").size(px(16.)).text_color(amber))
                            .child("Woke"),
                    );
                }
                if actions {
                    strip = strip.mr(px(-3.)).gap(px(2.));
                    if i != 3 {
                        strip = strip.child(
                            self.sample_button(i, SampleAction::Snooze, cx)
                                .h(px(18.))
                                .w(px(22.))
                                .rounded(px(5.))
                                .hover(|s| s.bg(self.over()).text_color(self.fg()))
                                .child(icon("clock").size(px(12.))),
                        );
                    }
                    strip = strip.child(
                        self.sample_button(i, SampleAction::Settle, cx)
                            .h(px(18.))
                            .w(px(60.))
                            .gap(px(4.))
                            .rounded(px(5.))
                            .hover(|s| s.bg(self.over()).text_color(self.fg()))
                            .child(icon("check").size(px(12.)))
                            .child("Settle"),
                    );
                }
                strip.into_any_element()
            }
            Time if i < 7 => {
                let (glyph, name, color) = match i {
                    0 => ("circle-dashed", "Working 4m", tint),
                    1 => ("message-circle-question-mark", "Input", rgb(0xa3b3ff)),
                    2 => ("circle-check", "Done", rgb(0x00d492)),
                    3 => ("shield-question-mark", "Approval", rgb(0xffb900)),
                    5 => ("circle-dashed", "Waiting 9m", self.dim()),
                    _ => ("circle-alert", "Failed", rgb(0xff6467)),
                };
                row()
                    .flex_none()
                    .gap(px(4.))
                    .text_color(color)
                    .child(icon(glyph).size(px(16.)).text_color(color))
                    .child(name)
                    .into_any_element()
            }
            Time if !layout.lines[HIDDEN].contains(&Time) => div().child("2d").into_any_element(),
            _ => return None,
        };
        Some(element)
    }
}
