use super::*;

impl ProviderForm {
    pub(in crate::ui::settings) fn restore_accent_focus(&self, w: &mut Window, cx: &mut App) {
        if let Some(trigger) = self.controls.borrow().get("provider-accent") {
            trigger.focus(w, cx);
        }
    }

    pub(in crate::ui::settings) fn track_button(
        &self,
        id: &SharedString,
        view: Div,
        cx: &App,
    ) -> Div {
        let result = id.starts_with("registry-") && id != "registry-retry";
        if !result
            && !matches!(
                id.as_ref(),
                "toggle-more"
                    | "manual-acp"
                    | "local-acp"
                    | "search-registry"
                    | "registry-retry"
                    | "add-variable"
                    | "add-argument"
                    | "acp-source"
                    | "provider-accent"
            )
            && !id.starts_with("remove-argument-")
            && !id.starts_with("remove-variable-")
        {
            return view;
        }
        let handle = if id == "acp-source" {
            self.source.clone()
        } else {
            self.controls
                .borrow_mut()
                .entry(id.clone())
                .or_insert_with(|| cx.focus_handle().tab_stop(true))
                .clone()
        };
        self.reveal_in_view(view.track_focus(&handle), Some(handle), result)
    }

    pub(in crate::ui::settings) fn reveal(&self, element: Div) -> Div {
        self.reveal_in_view(element, None, false)
    }

    fn reveal_in_view(&self, element: Div, focus: Option<FocusHandle>, result: bool) -> Div {
        let scroll = self.scroll.clone();
        let results = result.then(|| self.results.clone());
        element.on_children_prepainted(move |bounds, window, _| {
            if !window.last_input_was_keyboard()
                || focus.as_ref().is_some_and(|h| !h.is_focused(window))
            {
                return;
            }
            let Some(row) = bounds.first() else { return };
            let mut top = row.top() - px(10.);
            let mut bottom = row.bottom() + px(10.);
            // Ensure that the button is visible in both nested scroll areas.
            for area in results.iter().chain([&scroll]) {
                let viewport = area.bounds();
                let dy =
                    (viewport.top() - top).max(px(0.)) + (viewport.bottom() - bottom).min(px(0.));
                let old = area.offset().y;
                let y = (old + dy).clamp(-area.max_offset().y, px(0.));
                if y != old {
                    area.set_offset(point(px(0.), y));
                    top += y - old;
                    bottom += y - old;
                    window.on_next_frame(|w, _| w.refresh());
                }
            }
        })
    }
}

// The wizard can open over either Welcome or Settings, independent of the
// underlying settings sidebar and its column breakpoint.
fn stacked(window: &Window) -> bool {
    window.viewport_size().width < px(512. + 48.)
}

impl Workspace {
    pub(in crate::ui::settings) fn provider_row_layout(&self, window: &Window) -> Div {
        let compact = stacked(window);
        (if compact { col().items_start() } else { row() })
            .w_full()
            .flex_none()
            .px(px(if window.viewport_size().width < px(640.) {
                12.
            } else {
                16.
            }))
            .py(px(12.))
            .gap(px(if compact { 12. } else { 24. }))
    }

    pub(in crate::ui::settings) fn provider_row_label(
        &self,
        window: &Window,
        label: &'static str,
        detail: impl Into<SharedString>,
    ) -> Div {
        self.label_with_reset(label.into(), detail, None)
            .when(stacked(window), |s| s.flex_none().w_full())
    }

    pub(in crate::ui::settings) fn provider_row(
        &self,
        window: &Window,
        label: &'static str,
        detail: impl Into<SharedString>,
        control: impl IntoElement,
    ) -> Div {
        self.provider_row_layout(window)
            .child(self.provider_row_label(window, label, detail))
            .child(control)
    }

    pub(in crate::ui::settings) fn provider_field(
        &self,
        field: &Entity<InputState>,
        window: &Window,
        cx: &App,
    ) -> Div {
        let focused = field.read(cx).focus_handle(cx).is_focused(window);
        let wizard = self.preferences.dialog == Some(Dialog::Provider);
        let phone = (wizard || self.preferences.dialog == Some(Dialog::Generator))
            && window.viewport_size().width < px(640.);
        let height = px(if phone { 32. } else { 28. });
        div()
            .h(height)
            .w(px(224.))
            .when(wizard && stacked(window), |s| s.w_full())
            .when_some(
                self.preferences
                    .wizard
                    .as_ref()
                    .filter(|_| wizard && focused && window.last_input_was_keyboard()),
                |s, form| form.reveal(s),
            )
            .max_w_full()
            .rounded(px(8.))
            .border_1()
            .border_color(if focused {
                self.settings_accent()
            } else {
                self.scheme_color(
                    "edge",
                    rgb(if self.state.options.light {
                        0xe4e4e7
                    } else {
                        0x2a2a2a
                    }),
                )
            })
            .when(focused, |s| {
                s.shadow(vec![BoxShadow {
                    inset: false,
                    color: self.settings_accent().opacity(0.55).into(),
                    offset: point(px(0.), px(0.)),
                    blur_radius: px(0.),
                    spread_radius: px(1.),
                }])
            })
            .bg(self.surface())
            .child(
                Input::new(field)
                    .appearance(false)
                    .bordered(false)
                    .text_size(px(if phone { 16. } else { 14. }))
                    .h(height - px(2.))
                    .w_full(),
            )
    }

    pub(in crate::ui::settings) fn acp_fields(
        &self,
        wizard: &ProviderForm,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let registry = wizard.registry_source;
        let phone = window.viewport_size().width < px(640.);
        let width = if stacked(window) {
            (unscale_px(window.viewport_size().width) - 72.).max(0.)
        } else {
            224.
        };
        let mut form=col().flex_none().gap(px(13.))
            .child(row().items_start().flex_none().gap(px(12.)).child(self.label_with_reset(
                (if registry{"Enter manually"}else{"Local ACP command"}).into(),
                if registry{"Enter an official registry ID and any local executable or auth override.".to_owned()}
                else{format!("Run an installed ACP executable on {}.", self.machine())},None)).child(
                self.settings_click("search-registry",cx,|this,_,_|{
                    if let Some(form)=&mut this.preferences.wizard {
                        form.manual=false;
                        form.error=None;
                    }
                }).text_size(px(if phone {14.} else {12.})).px(px(8.)).child("Search registry")
            ).mb(px(if registry {0.} else {10.})))
            .child(col().flex_none().child(
                self.provider_row(window, "ACP source","",self.choice("acp-source",if registry {"ACP Registry"}else{"Local command"},&["ACP Registry","Local command"],width,cx))
                    .min_h(px(56.)))
            .child(if registry {
                col().flex_none()
                    .child(self.provider_row(window, "Registry agent ID","Agent identifier from the official ACP Registry, for example 'devin'.",self.provider_field(&wizard.registry_id,window,cx)).min_h(px(70.)))
                    .child(self.provider_row(window, "Executable override","Use the path or name of an ACP executable installed on this environment. Registry packages aren't downloaded automatically.",self.provider_field(&wizard.registry_program,window,cx)).min_h(px(89.)))
                    .child(self.provider_row(window, "Authentication method","Optional ACP authentication method ID. Leave blank to use the agent's existing authentication.",self.provider_field(&wizard.auth_method,window,cx)).min_h(px(89.)))
            } else {
                col().flex_none().child(self.provider_row(window, "Executable","Executable name or path on this environment.", self.provider_field(&wizard.executable,window,cx)).min_h(px(70.)))
                .child(self.provider_row(window, "Arguments","One literal argument per row, in launch order.",
                    self.settings_button("add-argument",cx,|this,win,cx| {
                        if let Some(wizard)=&mut this.preferences.wizard{
                            let input=cx.new(|cx| InputState::new(win,cx));
                            wizard.arguments.push(input);
                        }
                    }).child(icon("plus").size(px(14.)).text_color(self.dim())).child("Add argument").when(phone, |s| s.h(px(32.)).text_size(px(16.)))
                ).min_h(px(70.)))
                .children(wizard.arguments.iter().enumerate().map(|(index,field)| {
                    row().h(px(36.)).px(px(16.)).gap(px(4.)).flex_none()
                        .child(self.provider_field(field,window,cx).flex_1().min_w_0())
                        .child(self.settings_click(format!("remove-argument-{index}"),cx,move |this,_,_|{
                            if let Some(wizard)=&mut this.preferences.wizard && index<wizard.arguments.len(){
                                wizard.arguments.remove(index);
                            }
                        }).aria_label("Remove argument").size(px(20.)).child(icon("x").size(px(14.)).text_color(self.dim())))
                }))
                .when(!wizard.arguments.is_empty(),|s|s.pb(px(12.)))
            }));
        if registry {
            return form;
        }
        form = form.gap(px(0.)).child(
            self.provider_row(
                window,
                "Variables",
                "API keys, base URLs, and other per-instance CLI settings.",
                self.settings_button("add-variable", cx, |this, win, cx| {
                    if let Some(wizard) = &mut this.preferences.wizard {
                        let key =
                            cx.new(|cx| InputState::new(win, cx).placeholder("VARIABLE_NAME"));
                        let value =
                            cx.new(|cx| InputState::new(win, cx).placeholder("value").masked(true));
                        wizard.variables.push((key, value));
                    }
                })
                .child(icon("plus").size(px(14.)).text_color(self.dim()))
                .child("Add variable")
                .when(phone, |s| s.h(px(32.)).text_size(px(16.))),
            )
            .min_h(px(70.)),
        );
        for (index, (key, value)) in wizard.variables.iter().enumerate() {
            form = form.child(
                col()
                    .mx(px(16.))
                    .mb(px(8.))
                    .p(px(8.))
                    .flex_none()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(self.edge())
                    .gap(px(6.))
                    .child(
                        row()
                            .gap(px(6.))
                            .child(self.provider_field(key, window, cx).flex_1().min_w_0())
                            .child(
                                self.settings_click(
                                    format!("remove-variable-{index}"),
                                    cx,
                                    move |this, _, _| {
                                        if let Some(wizard) = &mut this.preferences.wizard
                                            && index < wizard.variables.len()
                                        {
                                            wizard.variables.remove(index);
                                        }
                                    },
                                )
                                .aria_label("Remove variable")
                                .size(px(20.))
                                .child(icon("x").size(px(12.)).text_color(self.dim())),
                            ),
                    )
                    .child(
                        row()
                            .gap(px(6.))
                            .child(self.provider_field(value, window, cx).flex_1().min_w_0())
                            .child(
                                row()
                                    .justify_center()
                                    .size(px(20.))
                                    .child(icon("lock").size(px(14.)).text_color(self.dim())),
                            ),
                    ),
            );
        }
        form.when(!wizard.variables.is_empty(), |s| {
            s.child(
                small()
                    .text_color(self.dim())
                    .px(px(16.))
                    .child("Sensitive values are stored separately and never returned to the app."),
            )
        })
    }
}
