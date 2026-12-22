use super::*;
use kit::component::Sizable;
use navigation::TypedPrefix;

const KINDS: [(&str, &str); 7] = [
    ("Server", "server"),
    ("Cloud VM", "cloud"),
    ("Linux/WSL", "machine-linux"),
    ("Desktop", "monitor"),
    ("Laptop", "laptop"),
    ("Mini PC", "machine-mini"),
    ("Workstation", "machine-studio"),
];

#[derive(Default)]
pub(in crate::ui::settings) struct MachineMenu {
    pub(super) scopes: super::clients::ScopePopup,
    open: bool,
    main: Option<usize>,
    // Hovering Icon reveals the choices, but arrow keys still move
    // between Pin, Icon and Rename until the submenu takes focus.
    preview: bool,
    sub: Option<usize>,
    prefix: Option<TypedPrefix>,
    name: Option<Entity<InputState>>,
    focus: std::cell::OnceCell<SharingFocus>,
}

pub(super) struct SharingFocus {
    trigger: FocusHandle,
    rename: [FocusHandle; 3],
}

impl MachineMenu {
    pub(super) fn controls(&self, cx: &App) -> &SharingFocus {
        self.focus.get_or_init(|| SharingFocus {
            trigger: cx.focus_handle().tab_stop(true),
            rename: std::array::from_fn(|_| cx.focus_handle()),
        })
    }

    fn dismiss(&mut self) {
        self.open = false;
        self.main = None;
        self.preview = false;
        self.sub = None;
        self.prefix = None;
        self.name = None;
    }
}

const NAME_LIMIT: usize = 64;

impl Workspace {
    pub(in crate::ui::settings) fn can_edit_machine(&self) -> bool {
        !self.disconnected
            && self
                .state
                .client_scopes
                .as_ref()
                .is_none_or(|v| v.contains(&Scope::Settings))
    }

    fn detected_kind(&self) -> usize {
        match self.state.machine_kind {
            MachineKind::Server => 0,
            MachineKind::Cloud => 1,
            MachineKind::Linux => 2,
            MachineKind::Desktop => 3,
            MachineKind::Laptop => 4,
            MachineKind::MacMini => 5,
            MachineKind::MacStudio => 6,
            MachineKind::Unknown if self.client.remote => 0,
            MachineKind::Unknown => 3,
        }
    }
    fn machine_kind(&self) -> usize {
        KINDS
            .iter()
            .position(|(name, _)| *name == self.preference("environment.icon", ""))
            .unwrap_or_else(|| self.detected_kind())
    }
    pub(in crate::ui) fn machine_glyph(&self) -> &'static str {
        KINDS[self.machine_kind()].1
    }

    fn update_machine(&mut self, key: &str, value: Option<&str>) {
        if !self.can_edit_machine() {
            return;
        }
        if let Some(v) = value {
            self.state.options.preferences.insert(key.into(), v.into());
        } else {
            self.state.options.preferences.remove(key);
        }
        self.save_settings();
    }

    pub(in crate::ui) fn can_pin_machine(&self, cx: &App) -> bool {
        self.can_edit_machine() || self.saved_machine_route(cx)
    }

    pub(in crate::ui::settings) fn toggle_machine_pin(&mut self, cx: &mut Context<Self>) {
        let pin = !self.desktop_pinned(cx);
        if let Some(endpoint) = self
            .client
            .endpoint
            .clone()
            .filter(|_| self.saved_machine_route(cx))
        {
            self.update_desktop_pin(&endpoint, pin, cx);
        } else if self.can_edit_machine() {
            self.update_machine("environment.pinned", pin.then_some("true"));
        }
    }

    fn machine_menu_action(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_edit_machine() {
            return;
        }
        if index == 1 {
            self.preferences.machine_menu.sub = Some(0);
            return;
        }
        self.preferences.machine_menu.dismiss();
        match index {
            0 => self.toggle_machine_pin(cx),
            2 => {
                let name = self.machine().to_string();
                let end = name.len();
                let input = cx.new(|cx| {
                    InputState::new(window, cx)
                        .validate(|s, _| s.encode_utf16().count() <= NAME_LIMIT)
                        .default_value(name)
                        .placeholder("Machine name")
                });
                cx.subscribe_in(&input, window, |this, field, e: &InputEvent, w, cx| {
                    if this.preferences.dialog != Some(Dialog::RenameMachine)
                        || this.preferences.machine_menu.name.as_ref() != Some(field)
                    {
                        return;
                    }
                    if matches!(e, InputEvent::PressEnter { .. }) {
                        this.commit_machine_name(w, cx);
                    }
                    cx.notify();
                })
                .detach();
                input.update(cx, |s, cx| {
                    s.set_selected_range(end..end, cx);
                    s.focus(window, cx);
                });
                self.preferences.machine_menu.name = Some(input);
                self.preferences.dialog = Some(Dialog::RenameMachine);
            }
            _ => {}
        }
    }

    fn choose_machine_kind(&mut self, i: usize) {
        let value = (i != self.detected_kind()).then_some(KINDS[i].0);
        self.update_machine("environment.icon", value);
        // Icon is a radio submenu. Keep the choice visible and allow
        // another selection without having to reopen either menu.
        self.preferences.machine_menu.sub = Some(i);
    }

    pub(in crate::ui::settings) fn machine_menu_key(
        &mut self,
        stroke: &Keystroke,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.settings != Some("Sharing & access") {
            return false;
        }
        let key = stroke.key.as_str();
        let reverse = stroke.modifiers.shift;
        if self.preferences.dialog == Some(Dialog::RenameMachine) {
            match key {
                "escape" => self.close_rename(w, cx),
                "tab" => {
                    let state = &self.preferences.machine_menu;
                    let Some(field) = &state.name else {
                        return false;
                    };
                    let buttons = &state.controls(cx).rename;
                    let mut stops = vec![field.read(cx).focus_handle(cx), buttons[0].clone()];
                    if self.can_edit_machine() && self.changed_machine_name(cx).is_some() {
                        stops.push(buttons[1].clone());
                    }
                    stops.push(buttons[2].clone());
                    let n = stops.len();
                    let index = stops.iter().position(|h| h.is_focused(w)).unwrap_or(0);
                    let next = (index + if reverse { n - 1 } else { 1 }) % n;
                    stops[next].focus(w, cx);
                    if next == 0 && reverse {
                        field.update(cx, |s, cx| s.select_all(w, cx));
                    }
                }
                _ => return false,
            }
            cx.notify();
            return true;
        }
        if self.preferences.dialog.is_some() {
            return false;
        }
        let pinned = self.desktop_pinned(cx);
        let state = &mut self.preferences.machine_menu;
        if state.scopes.dismiss_key(key) {
            cx.notify();
            return true;
        }
        if key == "tab" {
            state.dismiss();
            // Include the sidebar and Close in the normal settings tab cycle.
            return false;
        }
        if !state.open {
            if state.controls(cx).trigger.is_focused(w) && matches!(key, "up" | "down") {
                state.open = true;
                state.main = Some(if key == "up" { 2 } else { 0 });
                cx.notify();
                return true;
            }
            return false;
        }
        state.preview = false;
        if TypedPrefix::accepts(stroke, state.prefix.as_ref()) {
            let labels = if state.sub.is_some() {
                KINDS
                    .iter()
                    .map(|(name, _)| name.to_lowercase())
                    .collect::<Vec<_>>()
            } else {
                vec![
                    if pinned { "unpin" } else { "pin" }.into(),
                    "icon".into(),
                    "rename".into(),
                ]
            };
            let cursor = if state.sub.is_some() {
                &mut state.sub
            } else {
                &mut state.main
            };
            let start = cursor.map_or(0, |i| i + 1);
            if let Some(i) = TypedPrefix::find(&mut state.prefix, stroke, &labels, start) {
                *cursor = Some(i);
            }
            cx.notify();
            return true;
        }
        state.prefix = None;
        if let Some(sub) = state.sub {
            match key {
                "home" => state.sub = Some(0),
                "right" => {}
                "end" => state.sub = Some(KINDS.len() - 1),
                "up" => state.sub = Some((sub + KINDS.len() - 1) % KINDS.len()),
                "down" => state.sub = Some((sub + 1) % KINDS.len()),
                "left" | "escape" => state.sub = None,
                "enter" | "space" => self.choose_machine_kind(sub),
                _ => return false,
            }
        } else {
            let i = state.main;
            match key {
                "home" => state.main = Some(0),
                "end" => state.main = Some(2),
                "up" => state.main = Some((i.unwrap_or(0) + 2) % 3),
                "down" => state.main = Some((i.unwrap_or(2) + 1) % 3),
                "right" if i == Some(1) => self.machine_menu_action(1, w, cx),
                "enter" | "space" => {
                    if let Some(i) = i {
                        self.machine_menu_action(i, w, cx);
                    }
                }
                "escape" => state.dismiss(),
                _ => return false,
            }
        }
        cx.notify();
        true
    }

    pub(super) fn machine_menu(&self, cx: &Context<Self>) -> Div {
        let state = &self.preferences.machine_menu;
        let open = state.open;
        let phone = self.preferences.phone;
        let row_height = px(if phone { 32. } else { 28. });
        let trigger = px(if phone { 28. } else { 24. });
        let disabled = !self.can_edit_machine();
        let hover = self.scheme_color(
            "over",
            rgb(if self.state.options.light {
                0xf4f4f5
            } else {
                0x0a0a0a
            }),
        );
        let fg = self.fg();
        let mut root = div().relative().child(
            self.settings_control("machine-options", cx, move |this, w, cx| {
                let state = &mut this.preferences.machine_menu;
                state.controls(cx).trigger.focus(w, cx);
                state.dismiss();
                state.open = !open;
                if !open && w.last_input_was_keyboard() {
                    state.main = Some(0);
                }
            })
            .map(|s| self.reveal_environment_control(s, &state.controls(cx).trigger))
            .track_focus(&state.controls(cx).trigger)
            .tab_index(0)
            .when(
                !open && self.preferences.nav_focus.as_ref() == Some(&state.controls(cx).trigger),
                |s| s.shadow(self.inset_focus_ring(2.)),
            )
            .aria_label("More actions for this machine")
            .group("machine-options")
            .text_color(self.dim())
            .hover(|s| s.bg(hover).text_color(fg))
            .when(open, |s| s.bg(hover).text_color(fg))
            .size(trigger)
            .child(
                icon("ellipsis")
                    .size(px(14.))
                    .text_color(if open { fg } else { self.dim() })
                    .group_hover("machine-options", |s| s.text_color(fg)),
            ),
        );
        if !open {
            return root;
        }
        let pinned = self.desktop_pinned(cx);
        let surface = || {
            col()
                .w(px(160.))
                .when(phone, |s| s.text_size(px(16.)))
                .p(px(4.))
                .rounded(px(9.))
                .border_1()
                .border_color(if self.state.options.light {
                    self.edge()
                } else {
                    self.edge_contrast(rgb(0x262626))
                })
                .shadow(self.environment_popup_shadow())
                .bg(self.surface())
                .occlude()
        };
        let mut menu = surface().relative();
        for (i, (name, glyph)) in [
            if pinned {
                ("Unpin", "pin-off")
            } else {
                ("Pin", "pin")
            },
            ("Icon", self.machine_glyph()),
            ("Rename…", "pencil"),
        ]
        .into_iter()
        .enumerate()
        {
            menu = menu.child(
                self.settings_control(format!("machine-menu-{i}"), cx, move |this, w, cx| {
                    this.machine_menu_action(i, w, cx)
                })
                .px(px(6.))
                .h(row_height)
                .rounded(px(4.))
                .gap(px(8.))
                .justify_start()
                .font_weight(FontWeight::NORMAL)
                .on_hover(cx.listener(move |this, hover: &bool, _, cx| {
                    if *hover {
                        let state = &mut this.preferences.machine_menu;
                        state.main = Some(i);
                        state.preview = i == 1 && !disabled;
                        state.sub = None;
                        state.prefix = None;
                        cx.notify();
                    }
                }))
                .when(disabled, |r| r.opacity(0.5).cursor_default())
                .when(state.main == Some(i), |r| r.bg(hover))
                .child(
                    icon(glyph)
                        .size(px(16.))
                        .text_color(self.dim().opacity(0.8)),
                )
                .child(name)
                .when(i == 1, |r| {
                    r.child(spacer()).child(
                        icon("chevron-right")
                            .size(px(16.))
                            .text_color(self.dim().opacity(0.8)),
                    )
                }),
            );
        }
        let active_submenu = state.preview || state.sub.is_some();
        if active_submenu {
            let mut sub = surface()
                .when(phone, |s| s.w(px(165.)))
                .absolute()
                .right(px(154.))
                .top(row_height - px(1.));
            for (i, (name, glyph)) in KINDS.iter().copied().enumerate() {
                sub = sub.child(
                    self.settings_control(format!("machine-kind-{i}"), cx, move |this, _, _| {
                        this.choose_machine_kind(i)
                    })
                    .px(px(6.))
                    .h(row_height)
                    .gap(px(6.))
                    .rounded(px(4.))
                    .justify_start()
                    .font_weight(FontWeight::NORMAL)
                    .when(i == self.machine_kind(), |r| r.bg(self.fg().opacity(0.08)))
                    .when(Some(i) == state.sub, |r| r.bg(hover))
                    .on_hover(cx.listener(move |this, h: &bool, _, cx| {
                        if *h {
                            let state = &mut this.preferences.machine_menu;
                            state.preview = false;
                            state.prefix = None;
                            state.sub = Some(i);
                            cx.notify()
                        }
                    }))
                    .child(icon(glyph).size(px(14.)).text_color(self.fg()))
                    .child(name)
                    .when(i == self.detected_kind(), |r| {
                        r.child(spacer())
                            .child(small().text_color(self.dim()).child("detected"))
                    }),
                );
            }
            menu = menu.child(sub);
        }
        // Include the submenu's hit area so a click selecting an icon isn't an outside click.
        let wrapper = row()
            .when(active_submenu, |r| {
                r.pl(px(if phone { 160. } else { 156. }))
                    .pb(row_height * 5. + px(6.))
            })
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.preferences.machine_menu.dismiss();
                cx.notify()
            }))
            .child(menu);
        root = root.child(
            deferred(
                div().absolute().top(trigger + px(4.)).right_0().child(
                    anchored()
                        .anchor(Anchor::TopRight)
                        .snap_to_window_with_margin(px(6.))
                        .child(wrapper),
                ),
            )
            .priority(6),
        );
        root
    }

    fn changed_machine_name(&self, cx: &App) -> Option<String> {
        let field = self.preferences.machine_menu.name.as_ref()?;
        let value = field.read(cx).value();
        let name = value.trim();
        (name != self.machine()
            && name.encode_utf16().count() <= NAME_LIMIT
            && !name.chars().any(char::is_control))
        .then(|| name.to_owned())
    }
    fn close_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.preferences.dialog = None;
        self.preferences.machine_menu.dismiss();
        self.preferences
            .machine_menu
            .controls(cx)
            .trigger
            .focus(window, cx);
    }
    fn commit_machine_name(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(name) = self.changed_machine_name(cx) {
            self.update_machine(
                "environment.name",
                (!name.is_empty() && name != self.state.machine).then_some(name.as_str()),
            );
            self.close_rename(w, cx);
        }
    }
    pub(in crate::ui::settings) fn rename_machine_dialog(
        &self,
        w: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let enabled = self.can_edit_machine() && self.changed_machine_name(cx).is_some();
        let buttons = &self.preferences.machine_menu.controls(cx).rename;
        let active = |i| self.preferences.nav_focus.as_ref() == Some(&buttons[i]);
        let phone = w.viewport_size().width < px(640.);
        let mut body = col()
            .flex_none()
            .p(px(24.))
            .gap(px(if phone { 18. } else { 14. }))
            .child(
                title("Rename environment")
                    .text_size(px(20.))
                    .line_height(px(28.)),
            );
        if let Some(field) = &self.preferences.machine_menu.name {
            let focused = field.read(cx).focus_handle(cx).is_focused(w);
            let border = if focused {
                self.settings_accent()
            } else if !self.state.options.light {
                self.edge_contrast(rgb(0x242424))
            } else {
                self.field_border()
            };
            body = body.child(
                col()
                    .gap(px(6.))
                    .when(phone, |s| s.text_size(px(16.)))
                    .child(div().font_weight(weight()).child("Name"))
                    .child(
                        row()
                            .h(px(if phone { 36. } else { 32. }))
                            .rounded(px(8.))
                            .bg(self.outline_fill())
                            .when(focused, |s| s.shadow(self.environment_input_ring()))
                            .border_1()
                            .border_color(border)
                            .child(
                                self.editable_input(field, cx)
                                    .when(phone, |s| s.large().h(px(34.)))
                                    .appearance(false)
                                    .bordered(false)
                                    .aria_label("Name")
                                    .w_full(),
                            ),
                    ),
            );
        }
        let card = col()
            .id("rename-machine-card")
            .relative()
            .when(phone, |s| s.w_full().border_t_1())
            .when(!phone, |s| s.w(px(448.)).rounded(px(16.)).border_1())
            .max_w_full()
            .bg(self.bg())
            .border_color(self.edge())
            .overflow_hidden()
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(body)
            .child(
                row()
                    .when(phone, |s| {
                        s.flex_col_reverse()
                            .h(px(112.))
                            .text_size(px(16.))
                            .justify_center()
                    })
                    .when(!phone, |s| s.h(px(64.)).justify_end())
                    .px(px(24.))
                    .border_t_1()
                    .border_color(self.settings_line())
                    .bg(self.surface().opacity(0.5))
                    .gap(px(8.))
                    .child(
                        self.settings_button("rename-machine-cancel", cx, Self::close_rename)
                            .track_focus(&buttons[0])
                            .when(active(0), |s| s.shadow(self.inset_focus_ring(2.)))
                            .px(px(11.))
                            .h(px(32.))
                            .when(phone, |s| s.w_full().h(px(36.)))
                            .child("Cancel"),
                    )
                    .child(
                        self.settings_control("rename-machine-save", cx, Self::commit_machine_name)
                            .track_focus(&buttons[1])
                            .when(active(1), |s| self.accent_button_focus(s))
                            .h(px(32.))
                            .when(phone, |s| s.w_full().h(px(36.)))
                            .px(px(12.))
                            .bg(self.settings_accent())
                            .text_color(rgb(0xffffff))
                            .when(!enabled, |s| s.opacity(0.6).cursor_default())
                            .child("Save"),
                    ),
            )
            .child(
                self.settings_click("rename-machine-close", cx, Self::close_rename)
                    .track_focus(&buttons[2])
                    .bg(self.bg())
                    .rounded(px(4.))
                    .when(active(2), |s| {
                        s.shadow(vec![BoxShadow {
                            color: self.settings_accent().into(),
                            offset: Point::default(),
                            spread_radius: px(2.),
                            blur_radius: px(0.),
                            inset: false,
                        }])
                    })
                    .aria_label("Close")
                    .absolute()
                    .top(px(12.))
                    .right(px(12.))
                    .size(px(if phone { 28. } else { 24. }))
                    .child(icon("x").size(px(16.))),
            );
        col()
            .id("rename-machine-overlay")
            .absolute()
            .inset_0()
            .occlude()
            .items_center()
            .when(phone, |s| s.justify_end())
            .when(!phone, |s| s.justify_center().p(px(16.)))
            .bg(self.dialog_tint(true, 0x000000cb))
            .on_click(cx.listener(|this, _, w, cx| {
                cx.stop_propagation();
                this.close_rename(w, cx);
                cx.notify();
            }))
            .child(card)
    }
}
