use super::*;

impl Workspace {
    fn preview_button(
        &self,
        id: &'static str,
        name: &'static str,
        label: &'static str,
        enabled: bool,
        active: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let over = if self.state.options.light {
            self.over()
        } else {
            self.surface()
        };
        let button = row()
            .id(id)
            .aria_label(label)
            .flex_none()
            .size(px(24.))
            .rounded(px(6.))
            .justify_center()
            .when(active, |s| s.bg(self.surface()))
            .when(enabled, |s| s.cursor_pointer().hover(move |s| s.bg(over)))
            .when(!enabled, |s| s.opacity(0.48))
            .child(icon(name).size(px(14.)).text_color(if active {
                if id == "preview-shot" {
                    rgb(0xff424a)
                } else {
                    rgb(0x2675ee)
                }
            } else {
                self.dim()
            }));
        if enabled {
            self.with_hint(button, id, label.into(), false, cx)
        } else {
            button
        }
    }

    pub(super) fn browser_toolbar(
        &self,
        input: &Entity<InputState>,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let b = &self.panel_state.browser;
        let focused = input.read(cx).focus_handle(cx).is_focused(window);
        let over = if self.state.options.light {
            self.over()
        } else {
            rgba(0xffffff05)
        };
        let controls = row()
            .flex_none()
            .gap(px(2.))
            .child(
                self.preview_button(
                    "preview-back",
                    "arrow-left",
                    "Back",
                    b.previous.is_some(),
                    false,
                    cx,
                )
                .on_click(cx.listener(|this, _, _, _| {
                    let b = &this.panel_state.browser;
                    b.nav(b.previous);
                })),
            )
            .child(
                self.preview_button(
                    "preview-forward",
                    "arrow-right",
                    "Forward",
                    b.next.is_some(),
                    false,
                    cx,
                )
                .on_click(cx.listener(|this, _, _, _| {
                    let b = &this.panel_state.browser;
                    b.nav(b.next);
                })),
            )
            .child(
                self.preview_button(
                    "preview-reload",
                    if b.loading { "x" } else { "refresh-cw" },
                    if b.loading { "Stop" } else { "Refresh" },
                    !b.url.is_empty(),
                    false,
                    cx,
                )
                .on_click(
                    cx.listener(|this, _, window, cx| this.reload_preview(false, window, cx)),
                ),
            );
        let accent = self.scheme_color("accent", rgb(0x346bf1));
        let address = row()
            .group("preview-address")
            .relative()
            .flex_1()
            .min_w_0()
            .h(px(28.))
            .rounded(px(7.))
            .when(focused, |s| {
                s.child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(px(7.))
                        .border_1()
                        .border_color(accent)
                        .child(
                            div()
                                .size_full()
                                .rounded(px(6.))
                                .border(px(3.))
                                .border_color(accent.opacity(0.24)),
                        ),
                )
            })
            .when(!focused, |s| s.hover(move |s| s.bg(over)))
            .child(
                Input::new(input)
                    .appearance(false)
                    .bordered(false)
                    .flex_1()
                    .min_w_0()
                    .h(px(26.))
                    .text_size(px(14.)),
            )
            .when(!focused && b.file.is_none(), |s| {
                s.child(
                    self.preview_button(
                        "preview-external",
                        "external-link",
                        "Open in system browser",
                        true,
                        false,
                        cx,
                    )
                    .invisible()
                    .mr(px(6.))
                    .group_hover("preview-address", |s| s.visible())
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(url) = parse_address(&this.panel_state.browser.url) {
                            cx.open_url(&url);
                        }
                    })),
                )
            });
        let recording = b.recording.is_some();
        row()
            .flex_none()
            .h(px(28.))
            .px(px(8.))
            .gap(px(4.))
            .mb(px(12.))
            .child(controls)
            .when_some(
                b.chosen
                    .as_ref()
                    .filter(|(_, p)| *p != self.browser_profile_dir()),
                |s, (profile, _)| {
                    s.child(
                        self.with_hint(
                            row()
                                .id("preview-profile-badge")
                                .h(px(18.))
                                .max_w(px(112.))
                                .flex_none()
                                .rounded(px(4.))
                                .border_1()
                                .border_color(self.over())
                                .px(px(4.))
                                .text_size(px(12.))
                                .child(div().truncate().child(profile.clone())),
                            "preview-profile-badge",
                            profile.clone(),
                            false,
                            cx,
                        ),
                    )
                },
            )
            .child(address)
            .child(
                self.preview_button(
                    "preview-pick",
                    "mouse-pointer-click",
                    if b.annotating {
                        "Cancel annotation (Esc)"
                    } else {
                        "Annotate elements, regions, and drawings"
                    },
                    b.error.is_none(),
                    b.annotating,
                    cx,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    let b = &mut this.panel_state.browser;
                    if b.error.is_none() {
                        b.annotating = !b.annotating;
                        b.annotation_start = None;
                        cx.notify();
                    }
                })),
            )
            .child(
                self.preview_button(
                    "preview-shot",
                    "camera",
                    if recording {
                        "Stop recording"
                    } else {
                        "Screenshot · Shift-click to record"
                    },
                    b.error.is_none(),
                    recording,
                    cx,
                )
                .when(recording, |s| {
                    s.child(
                        div()
                            .absolute()
                            .top(px(2.))
                            .right(px(2.))
                            .rounded_full()
                            .size(px(6.))
                            .bg(rgb(0xff424a)),
                    )
                })
                .on_click(
                    cx.listener(|this, _, window, cx| this.camera(window.modifiers().shift, cx)),
                ),
            )
            .child(
                self.preview_button(
                    "preview-float",
                    "picture-in-picture-2",
                    "Float preview over chat",
                    b.error.is_none(),
                    false,
                    cx,
                )
                .on_click(cx.listener(|this, _, window, cx| this.float_preview(window, cx))),
            )
            .child(
                self.preview_button("preview-menu", "ellipsis-vertical", "More", true, false, cx)
                    .track_focus(b.more_focus.as_ref().unwrap())
                    .when(
                        b.more_focus.as_ref().is_some_and(|f| f.is_focused(window))
                            && self.panel_state.popup.is_none()
                            && (b.more_keyboard_focus || window.last_input_was_keyboard()),
                        |s| {
                            s.child(
                                div()
                                    .absolute()
                                    .size(px(20.))
                                    .rounded(px(5.))
                                    .border_2()
                                    .border_color(accent),
                            )
                        },
                    )
                    .when(
                        matches!(
                            self.panel_state.popup,
                            Some(Popup::Preview | Popup::Appearance)
                        ),
                        |s| s.bg(self.surface()),
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.panel_state.browser.more_keyboard_focus = false;
                        this.panel_state.browser.menu_cursor = None;
                        this.panel_state.browser.appearance_cursor = None;
                        this.panel_state.toggle(Popup::Preview);
                        if let Some(handle) = &this.panel_state.browser.more_focus {
                            handle.focus(window, cx);
                        }
                        cx.notify();
                    })),
            )
    }
}
