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
        let device_open = self.active_preview_size().is_some();
        row()
            .flex_none()
            .h(px(28.))
            .px(px(8.))
            .gap(px(4.))
            .mb(px(if device_open { 4. } else { 12. }))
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
                        this.panel_state.browser.device_menu_open = false;
                        this.panel_state.toggle(Popup::Preview);
                        if let Some(handle) = &this.panel_state.browser.more_focus {
                            handle.focus(window, cx);
                        }
                        cx.notify();
                    })),
            )
    }

    pub(super) fn browser_device_toolbar(
        &self,
        size: (u32, u32),
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let b = &self.panel_state.browser;
        let over = if self.state.options.light {
            self.over()
        } else {
            self.surface()
        };
        let preset_label = self.active_device_preset();
        let preset_trigger = row()
            .id("preview-device-preset")
            .aria_label("Browser device preset")
            .flex_none()
            .h(px(24.))
            .px(px(7.))
            .gap(px(5.))
            .rounded(px(6.))
            .border_1()
            .border_color(self.edge())
            .when(b.device_menu_open, |s| s.bg(over))
            .cursor_pointer()
            .hover(move |s| s.bg(over))
            .text_size(px(12.))
            .text_color(self.fg())
            .child(icon("smartphone").size(px(13.)).text_color(self.dim()))
            .child(div().max_w(px(120.)).truncate().child(preset_label))
            .child(icon("chevron-down").size(px(12.)).text_color(self.dim()))
            .on_click(cx.listener(|this, _, _, cx| {
                this.panel_state.popup = None;
                this.panel_state.browser.device_menu_open =
                    !this.panel_state.browser.device_menu_open;
                cx.notify();
            }));
        let dimensions = row()
            .id("preview-device-dimensions")
            .aria_label("Viewport dimensions")
            .flex_none()
            .h(px(24.))
            .px(px(7.))
            .rounded(px(6.))
            .bg(self.surface())
            .border_1()
            .border_color(self.edge())
            .text_size(px(12.))
            .text_color(self.fg())
            .child(format!("{} × {}", size.0, size.1));
        row()
            .id("browser-device-toolbar")
            .aria_label("Browser device toolbar")
            .flex_none()
            .h(px(32.))
            .px(px(8.))
            .gap(px(6.))
            .border_t_1()
            .border_b_1()
            .border_color(self.edge())
            .bg(if self.state.options.light {
                self.surface()
            } else {
                self.bg()
            })
            .child(preset_trigger)
            .child(dimensions)
            .child(
                self.preview_button(
                    "preview-device-rotate",
                    "rotate-cw",
                    "Rotate orientation",
                    true,
                    false,
                    cx,
                )
                .on_click(cx.listener(|this, _, _, cx| this.rotate_preview_device(cx))),
            )
            .child(spacer())
            .child(
                self.preview_button(
                    "preview-device-close",
                    "x",
                    "Close device toolbar",
                    true,
                    false,
                    cx,
                )
                .on_click(cx.listener(|this, _, _, cx| this.close_device_toolbar(cx))),
            )
    }

    pub(super) fn browser_device_menu(&self, cx: &Context<Self>) -> Stateful<Div> {
        let active = self.active_device_preset();
        let over = self.over();
        let mut items = col()
            .id("preview-device-menu-list")
            .max_h(px(280.))
            .overflow_y_scroll()
            .gap(px(2.))
            .child(
                row()
                    .id("preview-device-responsive")
                    .h(px(28.))
                    .px(px(8.))
                    .gap(px(8.))
                    .rounded(px(5.))
                    .cursor_pointer()
                    .when(active == options::DEVICE_RESPONSIVE, |s| s.bg(over))
                    .hover(move |s| s.bg(over))
                    .text_size(px(13.))
                    .child(div().flex_1().truncate().child(options::DEVICE_RESPONSIVE))
                    .when(active == options::DEVICE_RESPONSIVE, |s| {
                        s.child(icon("check").size(px(13.)).text_color(self.fg()))
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.select_device_preset(options::DEVICE_RESPONSIVE, None, cx);
                    })),
            )
            .child(div().h(px(1.)).mx(px(4.)).my(px(2.)).bg(self.edge()))
            .child(
                div()
                    .px(px(8.))
                    .py(px(3.))
                    .text_size(px(11.))
                    .font_weight(weight())
                    .text_color(self.dim())
                    .child("Standard"),
            );
        for (i, &(label, w, h)) in options::DEVICE_PRESETS.iter().enumerate() {
            let selected = active == label;
            items = items.child(
                row()
                    .id(("preview-device-preset-item", i))
                    .h(px(28.))
                    .px(px(8.))
                    .gap(px(8.))
                    .rounded(px(5.))
                    .cursor_pointer()
                    .when(selected, |s| s.bg(over))
                    .hover(move |s| s.bg(over))
                    .text_size(px(13.))
                    .child(div().flex_1().truncate().child(label))
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(11.))
                            .text_color(self.dim())
                            .child(format!("{w} × {h}")),
                    )
                    .when(selected, |s| {
                        s.child(icon("check").size(px(13.)).text_color(self.fg()))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.select_device_preset(label, Some((w, h)), cx);
                    })),
            );
        }
        col()
            .id("preview-device-menu")
            .absolute()
            .top(px(66.))
            .left(px(8.))
            .occlude()
            .w(px(244.))
            .p(px(4.))
            .rounded(px(8.))
            .bg(self.surface())
            .border_1()
            .border_color(self.edge())
            .shadow_lg()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(items)
    }
}
