use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Control {
    Step(usize),
    Panel,
    Enable,
    Check,
    Back,
    Continue,
    Close,
}

#[derive(Default)]
pub(super) struct Setup {
    step: usize,
    scroll: ScrollHandle,
    cursor: Option<Control>,
    origin: Option<FocusHandle>,
}

impl Workspace {
    pub(in crate::ui::panels) fn device_needs_setup(&self) -> bool {
        !self.pref_on("use-devices", false) || !self.pref_on("device-setup", false)
    }

    pub(in crate::ui::panels) fn open_device_setup(
        &mut self,
        origin: Option<FocusHandle>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.panel_state.devices = Devices {
            source: self.local_device_source(),
            setup: Setup {
                cursor: Some(Control::Step(0)),
                origin,
                ..Default::default()
            },
            ..Default::default()
        };
        self.show_menu(Menu::DeviceSetup, w, cx);
        if self.pref_on("use-devices", false) && self.device_host().is_none() {
            self.load_devices(None, w, cx);
        }
        cx.notify();
    }

    fn close_setup(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.menu == Some(Menu::DeviceSetup) {
            let origin = self.panel_state.devices.setup.origin.take();
            self.act(Act::Dismiss, w, cx);
            if let Some(handle) = origin.filter(|h| h.is_rendered(w)) {
                handle.focus(w, cx);
            }
        } else {
            self.close_tab(Panel::Device, w, cx);
        }
        cx.notify();
    }

    fn show_platform_check(&self) -> bool {
        let devices = &self.panel_state.devices;
        devices.setup.step == 1
            || devices.setup.step == 0
                && self.pref_on("use-devices", false)
                && (devices.error.is_some()
                    || devices
                        .listing
                        .as_ref()
                        .is_some_and(|l| !l.ios && !l.android))
    }

    fn device_control(&mut self, control: Control, w: &mut Window, cx: &mut Context<Self>) {
        let step = self.panel_state.devices.setup.step;
        let enabled = self.pref_on("use-devices", false);
        self.panel_state.devices.setup.cursor = Some(control);
        match control {
            Control::Close => return self.close_setup(w, cx),
            Control::Back if step == 0 => return self.close_setup(w, cx),
            _ if self.panel_state.devices.busy => return,
            Control::Step(i) if i <= step => self.panel_state.devices.setup.step = i,
            Control::Back => self.panel_state.devices.setup.step -= 1,
            Control::Enable => {
                self.apply_setting("use-devices", if enabled { "false" } else { "true" }, w, cx);
                if enabled {
                    let setup = std::mem::take(&mut self.panel_state.devices.setup);
                    self.panel_state.devices = Devices {
                        setup,
                        source: self.local_device_source(),
                        ..Default::default()
                    };
                } else if self.device_host().is_none() {
                    self.load_devices(None, w, cx);
                }
            }
            Control::Check => self.load_devices(None, w, cx),
            Control::Continue if enabled && step == 2 => {
                self.apply_setting("device-setup", "true", w, cx);
                self.record_panel_open(Panel::Device);
                if self.menu == Some(Menu::DeviceSetup) {
                    self.act(Act::Dismiss, w, cx);
                    if self.terminal_in_panel() {
                        self.leave_side_terminal();
                    }
                    self.panel = Some(Panel::Device);
                    self.request_panel_focus();
                }
            }
            Control::Continue if enabled => self.panel_state.devices.setup.step += 1,
            _ => return,
        }
        if step != self.panel_state.devices.setup.step {
            self.panel_state
                .devices
                .setup
                .scroll
                .set_offset(Point::default());
        }
        cx.notify();
    }

    pub(in crate::ui) fn device_setup_key(
        &mut self,
        key: &str,
        shift: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let devices = &self.panel_state.devices;
        let setup = &devices.setup;
        let current = setup.cursor.unwrap_or(Control::Step(0));
        match key {
            "escape" => self.close_setup(w, cx),
            "tab" => {
                let mut stops = vec![];
                if !devices.busy {
                    stops.extend((0..=setup.step).map(Control::Step));
                }
                if setup.scroll.max_offset().y > px(0.) {
                    stops.push(Control::Panel);
                }
                if !devices.busy {
                    if setup.step == 0 {
                        stops.push(Control::Enable);
                    }
                    if self.show_platform_check() {
                        stops.push(Control::Check);
                    }
                }
                if setup.step == 0 || !devices.busy {
                    stops.push(Control::Back);
                }
                if self.pref_on("use-devices", false) && !devices.busy {
                    stops.push(Control::Continue);
                }
                stops.push(Control::Close);
                let index = stops.iter().position(|v| *v == current).unwrap_or(0);
                let target = stops[(index + if shift { stops.len() - 1 } else { 1 }) % stops.len()];
                if target == Control::Check {
                    setup.scroll.scroll_to_bottom();
                }
                if target == Control::Enable {
                    let height = setup.scroll.bounds().size.height;
                    let offset = (height / 2.
                        - px(if w.viewport_size().width < px(640.) {
                            63.
                        } else {
                            61.
                        }))
                    .clamp(-setup.scroll.max_offset().y, px(0.));
                    setup.scroll.set_offset(point(
                        px(0.),
                        if height < px(74.) { offset } else { px(0.) },
                    ));
                }
                self.panel_state.devices.setup.cursor = Some(target);
                cx.notify();
            }
            _ if current == Control::Panel
                && Self::dialog_scroll_key(&setup.scroll, key, shift) =>
            {
                cx.notify()
            }
            "space" | "enter" => self.device_control(current, w, cx),
            _ => {}
        }
    }

    pub(in crate::ui) fn device_setup_dialog(
        &self,
        w: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let compact = w.viewport_size().width < px(640.);
        col()
            .id("device-wizard-overlay")
            .absolute()
            .inset_0()
            .occlude()
            .bg(self.dialog_tint(false, 0x000000ca))
            .items_center()
            .when(compact, |s| s.pt(px(48.)).justify_end())
            .when(!compact, |s| s.p(px(16.)).justify_center())
            .on_click(cx.listener(|this, _, w, cx| this.close_setup(w, cx)))
            .child(self.device_setup_card(compact, w, cx))
    }

    pub(super) fn device_setup_inline(&self, w: &Window, cx: &Context<Self>) -> Div {
        col()
            .flex_1()
            .min_h_0()
            .justify_center()
            .items_center()
            .child(self.device_setup_card(self.panel_width(w) < 500., w, cx))
    }

    fn device_setup_card(&self, compact: bool, w: &Window, cx: &Context<Self>) -> Stateful<Div> {
        let devices = &self.panel_state.devices;
        let setup = &devices.setup;
        let step = setup.step;
        let enabled = self.pref_on("use-devices", false);
        let light = self.state.options.light;
        let accent = self.settings_accent();
        let muted = self.dim();
        let selected = |action| w.last_input_was_keyboard() && setup.cursor == Some(action);
        let control = |action| {
            cx.listener(move |this, _: &ClickEvent, w, cx| this.device_control(action, w, cx))
        };
        let panel_bg = if light {
            self.bg()
        } else {
            self.bg().blend(rgba(0xffffff05))
        };
        let border = if light {
            self.edge()
        } else {
            self.bg().blend(rgba(0xffffff0d))
        };
        let tab_bg = if light {
            self.surface()
        } else {
            self.scheme_color("surface", rgb(0x111111))
        };
        let mut steps = row()
            .flex_none()
            .p(px(4.))
            .gap(px(4.))
            .rounded(px(12.))
            .bg(if light {
                self.bg()
            } else {
                self.bg().blend(rgba(0xffffff0a))
            });
        for (index, label) in ["Device hub", "Simulators", "Agent access"]
            .into_iter()
            .enumerate()
        {
            let current = index == step;
            let prior = index < step;
            let ring = if current {
                accent.opacity(0.3)
            } else if prior {
                accent
            } else {
                self.fg().opacity(0.10)
            };
            let badge = row()
                .flex_none()
                .size(px(20.))
                .justify_center()
                .rounded_full()
                .bg(if prior {
                    accent
                } else if current {
                    // Composite the translucent fill over the step. GPUI also
                    // paints the shadow under the circle, unlike a CSS ring.
                    tab_bg.blend(accent.opacity(0.10))
                } else if light {
                    self.surface()
                } else {
                    self.bg().blend(rgba(0xffffff16))
                })
                .shadow(vec![BoxShadow {
                    color: ring.into(),
                    spread_radius: px(1.),
                    offset: Point::default(),
                    blur_radius: px(0.),
                    inset: false,
                }])
                .text_color(if prior {
                    rgb(0xffffff)
                } else if current {
                    accent
                } else {
                    muted
                })
                .when(prior, |s| s.child(icon("check").size(px(16.))))
                .when(!prior, |s| s.child((index + 1).to_string()));
            steps = steps.child(
                row()
                    .id(("device-step", index))
                    .flex_1()
                    .min_w_0()
                    .h(px(36.))
                    .px(px(if compact { 8. } else { 10. }))
                    .gap(px(8.))
                    .rounded(px(8.))
                    .aria_label(label)
                    .when(compact, |s| s.justify_center())
                    .when(current, |s| {
                        s.bg(tab_bg).border_1().border_color(self.edge())
                    })
                    .when(!devices.busy && index <= step, |s| {
                        s.cursor_pointer().on_click(control(Control::Step(index)))
                    })
                    .text_color(if current { self.fg() } else { muted })
                    .font_weight(weight())
                    .child(badge)
                    .when(!compact, |s| s.child(div().truncate().child(label))),
            );
        }
        let mut content = col()
            .flex_none()
            .gap(px(12.))
            .px(px(24.))
            .py(px(20.))
            .line_height(px(20.));
        if step == 0 {
            content=content.child(div().font_weight(weight()).child("Enable the device hub"))
                .child(row().items_start().gap(px(16.))
                    .child(div().flex_1().min_w_0().text_color(muted).text_size(px(13.85)).whitespace_normal().child("Enable this environment to open simulators and emulators, whether they run here or on a remote device host."))
                    .child(self.toggle_track_size(enabled,compact).id("device-switch")
                        .aria_label("Enable device hub")
                        .when(!devices.busy,|s|s.cursor_pointer().on_click(control(Control::Enable)))
                        .when(devices.busy,|s|s.opacity(0.5))
                        .when(selected(Control::Enable),|s|s.shadow(self.inset_focus_ring(0.)))));
            if devices.busy {
                content = content.child(muted_label("Checking for devices…"));
            }
        }
        if self.show_platform_check() {
            content = content
                .child(div().font_weight(weight()).child("Check simulator support"))
                .child(self.device_status(cx));
        }
        if step == 2 {
            content=content.child(div().font_weight(weight()).child("Allow agent control"))
                .child(row().items_start().gap(px(16.))
                    .child(div().flex_1().min_w_0().text_color(muted).whitespace_normal().child("Allow new agent sessions in this environment to start and control local and remote devices, with required tools set up automatically."))
                    .child(self.toggle_track_size(false,compact).opacity(0.5)))
                .child(small().whitespace_normal().text_color(muted).child("Manual device controls are available. Agent control requires the agent-device integration."));
        }
        let body = col()
            .relative()
            .min_h_0()
            .bg(panel_bg)
            .child(
                div()
                    .absolute()
                    .top(px(-1.))
                    .left_0()
                    .right_0()
                    .h(px(1.))
                    .bg(border),
            )
            .child(
                div()
                    .absolute()
                    .bottom(px(-1.))
                    .left_0()
                    .right_0()
                    .h(px(1.))
                    .bg(border),
            )
            .child(
                col()
                    .id("device-setup-body")
                    .track_scroll(&setup.scroll)
                    .overflow_y_scroll()
                    .min_h_0()
                    .when(cfg!(target_os = "linux"), |s| s.line_height(px(40.)))
                    .child(content),
            )
            .when(selected(Control::Panel), |s| {
                s.child(
                    div()
                        .absolute()
                        .inset(px(1.))
                        .border_2()
                        .border_color(accent),
                )
            })
            .child(
                settings::settings_scrollbar(&setup.scroll)
                    .mode(gpui_kit::component::scroll::ScrollbarMode::Scrolling),
            );
        let button = |id: &'static str, label: &'static str, action: Control, disabled: bool| {
            let primary = action == Control::Continue;
            row()
                .id(id)
                .flex_none()
                .h(px(if compact { 36. } else { 32. }))
                .justify_center()
                .px(px(if primary { 12. } else { 11. }))
                .text_size(px(if compact { 16. } else { 14. }))
                .font_weight(weight())
                .rounded(px(8.))
                .when(compact, |s| s.w_full())
                .when(primary, |s| s.bg(accent).text_color(rgb(0xffffff)))
                .when(!primary, |s| {
                    s.bg(self.outline_fill())
                        .border_1()
                        .border_color(self.field_border())
                })
                .when(disabled, |s| s.opacity(0.64))
                .when(!disabled, |s| {
                    s.cursor_pointer()
                        .hover(|s| s.opacity(0.88))
                        .on_click(control(action))
                })
                .when(selected(action), |s| s.shadow(self.inset_focus_ring(2.)))
                .child(label)
        };
        col().id("device-setup-card").relative().max_h_full().w(px(576.)).max_w_full().bg(self.bg())
            .border_color(self.edge()).line_height(px(20.)).text_size(px(14.))
            .when(compact,|s|s.w_full().border_t_1())
            .when(!compact,|s|s.rounded(px(16.)).border_1().shadow_lg())
            .on_click(|_,_,cx|cx.stop_propagation())
            .child(col().flex_none().px(px(24.)).pt(px(24.)).pb(px(if compact {16.} else {12.})).gap(px(8.))
                .child(title("Set up devices").text_size(px(20.)).line_height(px(27.5)))
                .child(div().text_color(muted).whitespace_normal().child("Review what runs on this environment before using simulators and emulators."))
                .child(steps))
            .child(body)
            .child(row().flex_none().gap(px(8.)).px(px(24.)).py(px(16.)).justify_end()
                .when(compact, |s|s.flex_col_reverse())
                .child(button("device-back",if step==0 {"Cancel"}else{"Back"},Control::Back,step>0 && devices.busy))
                .child(button("device-next",if step==2 {"Done"}else{"Continue"},Control::Continue,!enabled||devices.busy)))
            .child(row().id("close-device-setup").absolute().right(px(10.)).top(px(10.)).rounded(px(6.))
                .size(px(if compact {32.} else {28.})).justify_center().cursor_pointer()
                .aria_label("Close").hover(|s|s.bg(self.over()))
                .when(selected(Control::Close), |s|s.shadow(self.inset_focus_ring(0.)))
                .child(icon("x").size(px(15.)).text_color(muted)).on_click(control(Control::Close)))
    }
}
