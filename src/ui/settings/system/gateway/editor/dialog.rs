use super::*;

impl Workspace {
    fn server_segment(&self, registration: bool, value: bool, cx: &Context<Self>) -> Div {
        let mut buttons = row()
            .h(px(28.))
            .flex_none()
            .p(px(2.))
            .rounded(px(8.))
            .bg(self.surface());
        let labels = if registration {
            ["Automatic", "Manual"]
        } else {
            ["Command", "URL"]
        };
        for (i, label) in labels.into_iter().enumerate() {
            let choice = i == 1;
            let active = choice == value;
            buttons = buttons.child(
                self.settings_control(format!("gateway-{label}"), cx, move |this, w, cx| {
                    let Some(f) = &mut this.preferences.gateway.editor else {
                        return;
                    };
                    f.error = None;
                    if registration {
                        f.manual = choice;
                    } else {
                        f.http = choice;
                        for var in &f.variables {
                            var.key.update(cx, |input, cx| {
                                input.set_placeholder(placeholder(choice), w, cx)
                            });
                        }
                    }
                })
                .px(px(10.))
                .h(px(24.))
                .rounded(px(6.))
                .when(active, |s| s.bg(self.over()))
                .when(!active, |s| {
                    s.text_color(self.dim()).font_weight(FontWeight::NORMAL)
                })
                .child(label),
            );
        }
        buttons
    }
    fn server_variables(&self, f: &Editor, w: &Window, cx: &Context<Self>) -> Div {
        let mut body = col().gap(px(8.)).flex_none().child(
            row()
                .justify_between()
                .h(px(28.))
                .font_weight(weight())
                .child(if f.http {
                    "Headers"
                } else {
                    "Environment variables"
                })
                .child(
                    self.settings_button("gateway-add-var", cx, |this, w, cx| {
                        let Some(editor) = &mut this.preferences.gateway.editor else {
                            return;
                        };
                        editor.error = None;
                        editor.variables.push(Var::new(
                            Variable {
                                secret: true,
                                ..Default::default()
                            },
                            editor.http,
                            w,
                            cx,
                        ));
                    })
                    .child(icon("plus").size(px(14.)))
                    .child(if f.http { "Add header" } else { "Add variable" }),
                ),
        );
        for (i, v) in f.variables.iter().enumerate() {
            let error = f.error.filter(|e| e.0 == Field::Variable(i));
            let can_change = v.saved.is_none() || !v.value.read(cx).value().is_empty();
            let mut line = row()
                .gap(px(8.))
                .w_full()
                .h(px(28.))
                .flex_none()
                .child(
                    self.provider_field(&v.key, w, cx)
                        .flex_1()
                        .min_w(px(120.)),
                )
                .child(self.provider_field(&v.value, w, cx).flex_1().min_w(px(120.)));
            line = line
                .child(
                    self.settings_control(format!("gateway-secret-{i}"), cx, move |this, w, cx| {
                        if can_change
                            && let Some(v) = this
                                .preferences
                                .gateway
                                .editor
                                .as_mut()
                                .and_then(|f| f.variables.get_mut(i))
                        {
                            v.secret = !v.secret;
                            v.value
                                .update(cx, |input, cx| input.set_masked(v.secret, w, cx));
                        }
                    })
                    .font_weight(FontWeight::NORMAL)
                    .gap(px(8.))
                    .when(!can_change, |s| s.cursor_default().opacity(0.6))
                    .child(
                        row()
                            .size(px(16.))
                            .justify_center()
                            .rounded(px(4.))
                            .border_1()
                            .border_color(self.edge())
                            .when(v.secret, |s| {
                                s.bg(self.settings_accent())
                                    .child(icon("check").size(px(13.)).text_color(rgb(0xffffff)))
                            }),
                    )
                    .child("Secret"),
                )
                .child(
                    self.settings_click(
                        format!("gateway-delete-var-{i}"),
                        cx,
                        move |this, _, _| {
                            if let Some(f) = &mut this.preferences.gateway.editor
                                && i < f.variables.len()
                            {
                                f.variables.remove(i);
                                f.error = None;
                            }
                        },
                    )
                    .size(px(28.))
                    .aria_label("Remove")
                    .child(icon("x").size(px(15.)).text_color(self.dim())),
                );
            body = body.child(line).when_some(error, |s, e| {
                s.child(small().text_color(rgb(0xff6467)).child(e.1))
            });
        }
        let has_blank_import_secret = f.mode == Mode::Import
            && f.variables
                .iter()
                .any(|v| v.secret && v.value.read(cx).value().is_empty() && v.saved.is_none());
        body.child(small().line_height(px(16.)).text_color(self.dim()).child(
            if has_blank_import_secret {
                "Secret values aren't copied automatically. Enter a value, write ${NAME} to read it from the environment, or remove it."
            } else {
                "Write ${NAME} to read a value from the environment's variables instead of saving it here."
            },
        ))
    }
    fn server_fields(&self, f: &Editor, w: &Window, cx: &Context<Self>) -> Div {
        let field = |name: &'static str, key: Option<Field>, input: &Entity<InputState>| {
            let disabled = key == Some(Field::Name) && f.mode == Mode::Edit;
            let invalid = f.error.filter(|p| Some(p.0) == key);
            col()
                .flex_none()
                .gap(px(6.))
                .child(div().font_weight(weight()).line_height(px(20.)).child(name))
                .child(
                    self.provider_field(input, w, cx)
                        .w_full()
                        .h(px(32.))
                        .pt(px(2.))
                        .relative()
                        .when(disabled, |s| {
                            s.opacity(0.5).child(div().absolute().inset_0().occlude())
                        })
                        .when(invalid.is_some(), |s| s.border_color(rgb(0xbb3034))),
                )
                .when_some(invalid, |s, p| {
                    s.child(
                        small()
                            .line_height(px(16.))
                            .text_color(rgb(0xff6467))
                            .child(p.1),
                    )
                })
        };
        let mut body =
            col()
                .flex_none()
                .gap(px(16.))
                .child(field("Name", Some(Field::Name), &f.name));
        if f.mode == Mode::Add {
            body = body.child(row().child(self.server_segment(false, f.http, cx)));
        }
        if f.http {
            body = body.child(field("URL", Some(Field::Url), &f.url));
        } else {
            body = body
                .child(field("Command", Some(Field::Command), &f.command))
                .child(
                    col()
                        .flex_none()
                        .gap(px(6.))
                        .child(
                            div()
                                .line_height(px(20.))
                                .font_weight(weight())
                                .child("Arguments, one per line"),
                        )
                        .child(
                            div()
                                .h(px(72.))
                                .p(px(4.))
                                .border_1()
                                .rounded(px(8.))
                                .bg(self.surface())
                                .border_color(if f.args.read(cx).focus_handle(cx).is_focused(w) {
                                    self.settings_accent()
                                } else {
                                    self.edge()
                                })
                                .child(
                                    Textarea::new(&f.args)
                                        .aria_label("Arguments, one per line")
                                        .appearance(false)
                                        .bordered(false)
                                        .w_full()
                                        .h_full()
                                        .text_size(px(14.)),
                                ),
                        ),
                );
        }
        body = body.child(self.server_variables(f, w, cx));
        if f.http {
            let mut oauth=col().gap(px(12.)).flex_none().child(row().font_weight(weight()).justify_between().child("Client registration").child(self.server_segment(true,f.manual,cx)))
                .child(small().text_color(self.dim()).line_height(px(16.)).child(if f.manual{
                    "Use a client you registered with the server, for servers such as Google's that don't let G3 Code register one."
                }else{
                    "Use the server's own authentication headers. You can also enter your OAuth client details."
                }));
            if f.manual {
                oauth = oauth
                    .child(field("Client ID", Some(Field::ClientId), &f.client))
                    .child(field("Client secret", None, &f.secret))
                    .child(field(
                        "Issuer, if not the server's own",
                        Some(Field::Issuer),
                        &f.issuer,
                    ))
                    .child(field(
                        "Token endpoint, if not on the issuer's address",
                        Some(Field::Token),
                        &f.endpoint,
                    ));
            }
            body = body.child(oauth);
        }
        body
    }
    pub(in crate::ui::settings) fn gateway_dialog(
        &self,
        w: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let Some(f) = &self.preferences.gateway.editor else {
            return div().id("gateway-closed");
        };
        let remove = f.mode == Mode::Remove;
        let name = &f.original.name;
        let (heading, description, submit) = match f.mode {
            Mode::Add => (
                "Add an MCP server".into(),
                "Every agent in this environment gets it.",
                "Add server",
            ),
            Mode::Edit => (
                format!("Edit {name}"),
                "Every agent in this environment gets it.",
                "Save",
            ),
            Mode::Import => (
                format!("Add {name} to G3 Code"),
                "Every agent gets it from G3 Code. The agent's own config stays as it is.",
                "Add server",
            ),
            Mode::Remove => (
                format!("Remove {name}?"),
                "Agents stop getting it from G3 Code.",
                "Remove",
            ),
        };
        let mut content = col()
            .id("gateway-form")
            .min_h_0()
            .w_full()
            .px(px(24.))
            .overflow_y_scroll()
            .track_scroll(&f.scroll)
            .gap(px(16.));
        if !remove {
            content = content.child(self.server_fields(f, w, cx));
        }
        if let Some(Problem(Field::General, error)) = f.error {
            content = content.child(small().text_color(rgb(0xff6467)).child(error));
        }
        let header = col()
            .flex_none()
            .gap(px(8.))
            .px(px(24.))
            .pt(px(24.))
            .pb(px(16.))
            .child(
                title(heading)
                    .line_height(px(28.))
                    .text_size(px(20.))
                    .truncate(),
            )
            .child(
                div()
                    .text_color(self.dim())
                    .line_height(px(20.))
                    .child(description),
            );
        let footer = row()
            .flex_none()
            .justify_end()
            .gap(px(8.))
            .py(px(16.))
            .px(px(24.))
            .child(
                self.settings_button("cancel-server", cx, Self::close_server)
                    .px(px(11.))
                    .h(px(32.))
                    .child("Cancel"),
            )
            .child(
                self.settings_control("submit-server", cx, Self::submit_server)
                    .px(px(12.))
                    .h(px(32.))
                    .bg(if remove {
                        rgb(0xff4047)
                    } else {
                        self.settings_accent()
                    })
                    .hover(|s| s.opacity(0.9))
                    .text_color(rgb(0xffffff))
                    .child(submit),
            );
        let modal = col()
            .id("gateway-modal")
            .relative()
            .max_w_full()
            .w(px(if remove { 512. } else { 640. }))
            .max_h_full()
            .overflow_hidden()
            .border_1()
            .border_color(self.edge())
            .rounded(px(16.))
            .bg(self.bg())
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(header)
            .child(
                col()
                    .relative()
                    .min_h_0()
                    .child(content)
                    .child(settings_scrollbar(&f.scroll)),
            )
            .child(footer)
            .when(!remove, |s| {
                s.child(
                    self.settings_click("close-server", cx, Self::close_server)
                        .absolute()
                        .size(px(28.))
                        .top(px(10.))
                        .right(px(10.))
                        .aria_label("Close")
                        .child(icon("x").size(px(16.)).text_color(self.dim())),
                )
            });
        col()
            .id("gateway-dialog")
            .absolute()
            .inset_0()
            .p(px(16.))
            .occlude()
            .items_center()
            .justify_center()
            .bg(self.dialog_tint(true, 0x000000b0))
            .on_click(cx.listener(move |this, _, w, cx| {
                cx.stop_propagation();
                if !remove {
                    this.close_server(w, cx);
                }
            }))
            .child(modal)
    }
}
