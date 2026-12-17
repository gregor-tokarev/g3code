use super::*;
use g3_server::gateway::{Change, Entry, Field, Found, Problem, Registration, Status, Variable};
mod editor;
use editor::{Editor, Mode};

#[derive(Default)]
pub(in crate::ui::settings) struct GatewayState {
    menu: Option<String>,
    editor: Option<Editor>,
    scan: Option<Id>,
    found: Vec<Found>,
    checks: HashMap<String, (Id, Option<Status>)>,
}

impl Workspace {
    pub(in crate::ui) fn gateway_enabled(&self) -> bool {
        self.client
            .local
            .as_ref()
            .is_some_and(|s| s.gateway_enabled())
    }
    pub(super) fn gateway_row(&self, cx: &Context<Self>) -> Div {
        let disabled = self.client.local.is_none() || self.preferences.scope.is_some();
        let on = self.gateway_enabled();
        self.settings_row("MCP gateway",
            "Agents reach HTTP MCP servers through T3 Code, which keeps their credentials out of the agent's config. Open threads switch over when their agent restarts. Manage servers in Tools.",
            self.lab_switch("mcp-gateway",on,!disabled,cx,move|this,_|{
                let Some(server)=&this.client.local else{return;};
                let view=server.gateway_view();
                if view.enabled==on && let Err(Problem(_,message))=server.update_gateway(view.revision,Change::Enable(!on)){
                    this.toast=Some(message.into());
                }
            }).aria_label("MCP gateway"))
    }
    fn scan_gateway(&mut self, cx: &mut Context<Self>) {
        let Some(server) = self.client.local.clone() else {
            return;
        };
        if self.preferences.gateway.scan.is_some() {
            return;
        }
        let id = Id::new_v4();
        self.preferences.gateway.scan = Some(id);
        let task = cx.background_spawn(async move { server.agent_mcp_servers() });
        cx.spawn(async move |weak, cx| {
            let found = task.await;
            let _ = weak.update(cx, |this, cx| {
                if this.preferences.gateway.scan == Some(id) {
                    this.preferences.gateway.found = found;
                    cx.notify();
                }
            });
        })
        .detach();
    }
    fn check_gateway(&mut self, name: String, cx: &mut Context<Self>) {
        let Some(server) = self.client.local.clone() else {
            return;
        };
        let id = Id::new_v4();
        self.preferences
            .gateway
            .checks
            .insert(name.clone(), (id, None));
        let revision = server.gateway_view().revision;
        let entry = name.clone();
        let job = tokio::spawn(async move { server.check_gateway(revision, &entry).await });
        cx.spawn(async move |weak, cx| {
            let result = job.await.unwrap_or(Status::Unreachable);
            let _ = weak.update(cx, |this, cx| {
                if let Some((current, status)) = this.preferences.gateway.checks.get_mut(&name)
                    && *current == id
                {
                    *status = Some(result);
                    cx.notify();
                }
            });
        })
        .detach();
    }
    fn server_actions(&self, e: &Entry, cx: &Context<Self>) -> Stateful<Div> {
        let name = e.name.clone();
        let disabled = self.preferences.scope.is_some();
        let trigger = self
            .settings_click(format!("gateway-actions-{name}"), cx, move |this, _, _| {
                if !disabled {
                    let menu = &mut this.preferences.gateway.menu;
                    if menu.take().as_ref() != Some(&name) {
                        *menu = Some(name.clone());
                    }
                }
            })
            .size(px(28.))
            .relative()
            .aria_label(format!("More for {}", e.name))
            .when(disabled, |s| s.cursor_default().opacity(0.5))
            .child(icon("ellipsis").size(px(16.)));
        if disabled || self.preferences.gateway.menu.as_ref() != Some(&e.name) {
            return trigger;
        }
        let mut menu = col()
            .id("gateway-menu")
            .occlude()
            .rounded(px(10.))
            .p(px(4.))
            .w(px(144.))
            .bg(self.surface())
            .border_1()
            .border_color(self.edge())
            .shadow_lg()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.preferences.gateway.menu = None;
                cx.notify();
            }));
        for (label, mode) in [("Edit", Mode::Edit), ("Remove", Mode::Remove)] {
            let entry = e.clone();
            menu = menu.child(
                self.settings_click(label, cx, move |this, w, cx| {
                    this.open_server(mode, entry.clone(), w, cx)
                })
                .justify_start()
                .px(px(8.))
                .font_weight(FontWeight::NORMAL)
                .when(mode == Mode::Remove, |s| s.text_color(rgb(0xff6467)))
                .child(label),
            );
        }
        trigger.child(
            deferred(
                div().absolute().right_0().top(px(32.)).child(
                    anchored()
                        .anchor(Anchor::TopRight)
                        .snap_to_window_with_margin(px(8.))
                        .child(menu),
                ),
            )
            .priority(5),
        )
    }
    pub(in crate::ui::settings) fn gateway_preferences(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Vec<Div> {
        if !self.gateway_enabled() {
            return vec![
                self.settings_row(
                    "MCP gateway",
                    "Turn on the MCP gateway in Labs to manage your MCP servers.",
                    self.border_button("back-labs", Act::Settings("Labs"), cx)
                        .child("Open Labs"),
                ),
            ];
        }
        self.scan_gateway(cx);
        let entries = self.client.local.as_ref().unwrap().gateway_view().entries;
        let disabled = self.preferences.scope.is_some();
        let header = self.settings_heading("MCP servers").child(spacer()).child(
            self.settings_button("new-server", cx, move |this, w, cx| {
                if !disabled {
                    this.open_server(Mode::Add, Entry::default(), w, cx);
                }
            })
            .when(disabled, |s| s.opacity(0.5).cursor_default())
            .child(icon("plus").size(px(14.)))
            .child("Add server"),
        );
        let mut rows = Vec::new();
        if disabled {
            rows.push(small().px(px(16.)).py(px(8.)).text_color(self.dim()).child(
                "MCP servers apply to the whole environment. Select All projects to change them.",
            ));
        }
        if entries.is_empty() {
            rows.push(
                self.settings_row(
                    "No MCP servers",
                    "Add one here, or from the servers your agents use below.",
                    div(),
                )
                .gap_0(),
            );
        } else {
            rows.push(
                row()
                    .h(px(32.))
                    .px(px(16.))
                    .gap(px(12.))
                    .text_size(px(12.))
                    .text_color(self.dim())
                    .child(div().w(relative(0.32)).child("Server"))
                    .child("Address or command"),
            );
        }
        for e in &entries {
            let check = self
                .preferences
                .gateway
                .checks
                .get(&e.name)
                .map(|(_, v)| *v);
            let (note, retry) = match check {
                Some(None) => ("Checking…", false),
                Some(Some(Status::Available)) => ("", false),
                Some(Some(Status::Unauthorized)) => ("Authentication required", true),
                Some(Some(Status::MissingVariable)) => ("Check variables", true),
                Some(Some(Status::Unreachable)) => ("Unreachable", true),
                None => ("", true),
            };
            let name = e.name.clone();
            let address = e
                .address
                .split(['?', '#'])
                .next()
                .unwrap_or_default()
                .to_owned();
            rows.push(
                row()
                    .min_h(px(42.))
                    .px(px(16.))
                    .gap(px(12.))
                    .child(
                        row()
                            .w(relative(0.32))
                            .gap(px(8.))
                            .child(
                                icon(if e.http { "globe" } else { "terminal" })
                                    .size(px(16.))
                                    .text_color(self.dim()),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .font_weight(weight())
                                    .child(e.name.clone()),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(self.dim())
                            .text_size(px(12.))
                            .font_family("monospace")
                            .child(address),
                    )
                    .when(!note.is_empty(), |s| {
                        s.child(small().text_color(self.dim()).child(note))
                    })
                    .when(retry, |s| {
                        s.child(
                            self.settings_button(
                                format!("check-server-{name}"),
                                cx,
                                move |this, _, cx| this.check_gateway(name.clone(), cx),
                            )
                            .child(if check.is_none() {
                                "Check"
                            } else {
                                "Check again"
                            }),
                        )
                    })
                    .child(self.server_actions(e, cx)),
            );
        }
        let mut found = Vec::new();
        for (i, f) in self.preferences.gateway.found.iter().enumerate() {
            let existing = entries.iter().any(|e| e.name == f.entry.name);
            let blocked = disabled || existing || f.unsupported;
            let item = f.clone();
            let mut detail = item.sources.join(", ");
            if item.reenter_args {
                detail.push_str(" · Re-enter arguments to import.");
            }
            found.push(
                self.settings_row(
                    f.entry.name.clone(),
                    detail,
                    self.settings_button(format!("import-mcp-{i}"), cx, move |this, w, cx| {
                        if !blocked {
                            this.open_server(Mode::Import, item.entry.clone(), w, cx);
                        }
                    })
                    .when(blocked, |s| s.cursor_default().opacity(0.5))
                    .child(if f.unsupported {
                        "SSE only"
                    } else if existing {
                        "Added"
                    } else {
                        "Add"
                    }),
                ),
            );
        }
        if found.is_empty() {
            found.push(self.settings_row("No MCP servers found","None of Claude, Codex, Grok Build, Kiro, Antigravity or fx names one in its config.",div()).gap_0());
        }
        vec![self.scope_row(true,cx),col().flex_none().gap(px(10.)).child(header).child(self.group(rows)),
            col().flex_none().gap(px(8.)).child(self.settings_heading("Found in your agents"))
              .child(small().line_height(px(18.)).mt(px(-6.)).px(px(16.)).text_color(self.dim()).child("Servers from your agents' own configs. Adding one copies it to T3 Code without changing their files."))
              .child(self.group(found))]
    }
}
