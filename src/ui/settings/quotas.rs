use super::*;

pub(super) struct Form {
    hub: bool,
    fields: [Entity<InputState>; 3],
    focus: provider_form::DialogFocus,
    pending: Option<u64>,
    error: Option<String>,
}

pub(super) fn label(source: &api::QuotaSource) -> &str {
    if source.label.is_empty() {
        &source.endpoint
    } else {
        &source.label
    }
}

impl Form {
    fn valid(&self, cx: &App) -> bool {
        let url = self.fields[0].read(cx).value();
        if self.pending.is_some() {
            return false;
        }
        if self.hub {
            return !url.trim().is_empty() && !self.fields[1].read(cx).value().trim().is_empty();
        }
        url::Url::parse(url.trim()).is_ok_and(|v| {
            matches!(v.scheme(), "http" | "https")
                && v.host_str().is_some()
                && v.username().is_empty()
                && v.password().is_none()
        })
    }
}

impl Workspace {
    pub(super) fn usage_sources(&self, cx: &Context<Self>) -> Div {
        let owner = self.state.client_scopes.is_none() && !self.disconnected;
        let phone = self.preferences.phone;
        let mut header = self
            .settings_heading("Usage providers")
            .justify_between()
            .flex_wrap()
            .h_auto()
            .min_h(px(28.))
            .gap(px(6.));
        if owner {
            let mut actions = row().gap(px(8.)).flex_none();
            for (hub, button) in [(true, "Add hub"), (false, "Add HTTP source")] {
                actions = actions.child(
                    self.settings_button(button, cx, move |this, w, cx| {
                        this.open_quota(hub, w, cx)
                    })
                    .track_focus(&self.preferences.discovery.control(&button.into(), cx))
                    .h(px(if phone { 28. } else { 24. }))
                    .px(px(7.))
                    .gap(px(4.))
                    .text_size(px(if phone { 14. } else { 12. }))
                    .child(icon("plus").size(px(12.)))
                    .child(button),
                );
            }
            header = header.child(actions);
        }
        let mut rows = vec![];
        for source in &self.state.quota_sources {
            let id = source.id;
            let mut detail = if source.hub {
                "CLI Proxy"
            } else {
                "HTTP quota source"
            }
            .to_owned();
            if !source.enabled {
                detail.push_str(" · Disabled");
            }
            if label(source) != source.endpoint {
                detail.push_str(" · ");
                detail.push_str(&source.endpoint);
            }
            let control = div().when(owner, |s| {
                s.child(
                    self.settings_click(format!("remove-source-{id}"), cx, move |this, w, cx| {
                        this.preferences.dialog = Some(Dialog::RemoveQuota(id));
                        this.focus.focus(w, cx);
                    })
                    .text_size(px(12.))
                    .h(px(24.))
                    .px(px(8.))
                    .child("Remove"),
                )
            });
            rows.push(self.settings_row(label(source).to_owned(), detail, control));
        }
        if rows.is_empty() {
            rows.push(
                self.settings_row("No usage sources configured.", "", div())
                    .gap_0(),
            );
        }
        col()
            .flex_none()
            .gap(px(10.))
            .child(header)
            .child(self.group(rows))
    }

    fn open_quota(&mut self, hub: bool, w: &mut Window, cx: &mut Context<Self>) {
        let fields = [
            "https://hub.example.ts.net:8318",
            "Not set",
            "Defaults to the hub's host name",
        ]
        .map(|hint| {
            let input = cx.new(|cx| {
                InputState::new(w, cx)
                    .placeholder(hint)
                    .masked(hint == "Not set")
            });
            cx.subscribe(&input, |this, _, e: &InputEvent, cx| {
                if let Some(form) = &mut this.preferences.quota
                    && matches!(e, InputEvent::Change)
                {
                    form.error = None;
                }
                cx.notify();
            })
            .detach();
            input
        });
        fields[0].update(cx, |f, cx| f.focus(w, cx));
        self.preferences.quota = Some(Form {
            hub,
            fields,
            focus: provider_form::DialogFocus::new(cx),
            pending: None,
            error: None,
        });
        self.preferences.dialog = Some(Dialog::Quota);
    }

    fn close_quota(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.preferences.dialog = None;
        if let Some(form) = self.preferences.quota.take() {
            let button = if form.hub {
                "Add hub"
            } else {
                "Add HTTP source"
            };
            self.preferences
                .discovery
                .control(&button.into(), cx)
                .focus(w, cx);
        }
        cx.notify();
    }

    fn save_quota(&mut self, cx: &mut Context<Self>) {
        let Some(form) = &mut self.preferences.quota else {
            return;
        };
        if !form.valid(cx) {
            return;
        }
        let [url, token, label] = form
            .fields
            .each_ref()
            .map(|f| f.read(cx).value().trim().to_owned());
        match self.client.send(Request::AddQuotaSource {
            hub: form.hub,
            url,
            token,
            label,
        }) {
            Ok(serial) => form.pending = Some(serial),
            Err(e) => form.error = Some(e.to_string()),
        }
        cx.notify();
    }

    pub(super) fn quota_response(&mut self, serial: u64, event: &api::Event) -> bool {
        let Some(form) = &mut self.preferences.quota else {
            return false;
        };
        if form.pending != Some(serial) {
            return false;
        }
        if let api::Event::Error(error) = event {
            form.error = Some(error.clone());
            form.pending = None;
            return true;
        }
        self.preferences.quota = None;
        self.preferences.dialog = None;
        false
    }

    pub(super) fn quota_key(
        &mut self,
        key: &str,
        shift: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(form) = &self.preferences.quota else {
            return false;
        };
        match key {
            "enter"
                if form
                    .fields
                    .iter()
                    .any(|f| f.read(cx).focus_handle(cx).is_focused(w)) =>
            {
                self.save_quota(cx)
            }
            "escape" => self.close_quota(w, cx),
            "tab" => form.focus.advance(shift, w, cx),
            _ => return false,
        }
        cx.notify();
        true
    }

    pub(super) fn quota_dialog(&self, window: &Window, cx: &Context<Self>) -> Stateful<Div> {
        let phone = window.viewport_size().width < px(640.);
        let control_height = px(if phone { 36. } else { 32. });
        let field_size = px(if phone { 16. } else { 14. });
        let overlay = col()
            .id("quota-dialog")
            .absolute()
            .inset_0()
            .occlude()
            .items_center()
            .justify_center()
            .when(phone, |s| s.pt(px(48.)).justify_end())
            .when(!phone, |s| s.p(px(16.)))
            .bg(self.dialog_tint(true, 0x000000b0))
            .on_click(cx.listener(|this, _, w, cx| {
                this.close_quota(w, cx);
                cx.stop_propagation();
            }));
        let Some(form) = &self.preferences.quota else {
            return overlay;
        };
        let (heading, description, labels, submit) = if form.hub {
            (
                "Add a CLIProxyAPI hub",
                format!(
                    "Show the quota of every Codex, Claude, and Grok account the hub pools, next to the providers on {}. The key stays on that server.",
                    self.machine()
                ),
                ["Hub URL", "Management key", "Label (optional)"],
                "Add hub",
            )
        } else {
            (
                "Add an HTTP quota source",
                format!("Read quotas from an endpoint on {}.", self.machine()),
                [
                    "Endpoint URL",
                    "Bearer token (optional)",
                    "Label (optional)",
                ],
                "Add source",
            )
        };
        let valid = form.valid(cx);
        let input_bg = if self.state.options.light {
            self.surface()
        } else {
            self.scheme_color("surface", rgb(0x090909))
        };
        let mut panel = col()
            .id("quota-fields")
            .min_h_0()
            .track_scroll(&form.focus.scroll)
            .overflow_y_scroll()
            .px(px(24.))
            .gap(px(16.))
            .text_size(field_size);
        for (field, label) in form.fields.iter().zip(labels) {
            let handle = field.read(cx).focus_handle(cx);
            let focused = handle.is_focused(window);
            panel = panel.child(
                col()
                    .flex_none()
                    .gap(px(6.))
                    .child(
                        div()
                            .font_weight(weight())
                            .line_height(px(if phone { 18. } else { 16. }))
                            .child(label),
                    )
                    .child(
                        form.focus.reveal(
                            row()
                                .h(control_height)
                                .rounded(px(8.))
                                .border_1()
                                .border_color(if focused {
                                    self.settings_accent()
                                } else {
                                    self.edge_contrast(rgb(0x2a2a2a))
                                })
                                .bg(input_bg)
                                .py(px(3.))
                                .px(px(2.))
                                .child(
                                    div().w_full().rounded(px(5.)).bg(input_bg).child(
                                        Input::new(field)
                                            .aria_label(label)
                                            .appearance(false)
                                            .bordered(false)
                                            .text_size(field_size)
                                            .h(control_height - px(8.))
                                            .w_full(),
                                    ),
                                )
                                .when(focused, |s| s.bg(self.settings_accent().opacity(0.3))),
                            handle,
                        ),
                    ),
            );
        }
        overlay.child(
            form.focus.group(
                col()
                    .id("quota-card")
                    .relative()
                    .w(px(448.))
                    .max_w_full()
                    .max_h_full()
                    .when(!phone, |s| s.rounded(px(16.)).border_1())
                    .when(phone, |s| s.w_full().border_t_1())
                    .border_color(self.settings_line())
                    .bg(self.bg())
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .text_size(px(14.))
                    .line_height(px(20.))
                    .pt(px(24.))
                    .pb(px(16.))
                    .overflow_hidden()
                    .child(
                        title(heading)
                            .flex_none()
                            .px(px(24.))
                            .text_size(px(20.))
                            .line_height(px(28.)),
                    )
                    .child(
                        div()
                            .flex_none()
                            .px(px(24.))
                            .mt(px(8.))
                            .text_color(self.dim())
                            .child(description),
                    )
                    .child(panel.mt(px(16.)).when_some(form.error.clone(), |s, error| {
                        s.child(div().mt(px(8.)).text_color(rgb(0xff424a)).child(error))
                    }))
                    .child(
                        row()
                            .flex_none()
                            .px(px(24.))
                            .when(phone, |s| {
                                s.flex_col_reverse().items_stretch().text_size(field_size)
                            })
                            .mt(px(20.))
                            .gap(px(8.))
                            .justify_end()
                            .child(
                                self.settings_button("cancel-quota", cx, Self::close_quota)
                                    .px(px(11.))
                                    .h(control_height)
                                    .child("Cancel"),
                            )
                            .child(
                                self.settings_click("save-quota", cx, |this, _, cx| {
                                    this.save_quota(cx)
                                })
                                .px(px(12.))
                                .h(control_height)
                                .tab_stop(valid)
                                .bg(self.settings_accent())
                                .text_color(rgb(0xffffff))
                                .when(!valid, |s| s.opacity(0.6).cursor_default())
                                .child(submit),
                            ),
                    )
                    .child(
                        self.settings_click("dismiss-quota", cx, Self::close_quota)
                            .absolute()
                            .top(px(12.))
                            .right(px(12.))
                            .size(px(24.))
                            .aria_label("Close")
                            .child(icon("x").size(px(16.)).text_color(self.dim())),
                    ),
            ),
        )
    }
}
