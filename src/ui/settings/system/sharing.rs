use super::*;
use g3_server::transport::pairing::Scope;
mod clients;
mod form;
mod machine;
pub(in crate::ui::settings) use form::PairingForm;
pub(in crate::ui::settings) use machine::MachineMenu;

#[derive(Clone, Copy)]
pub(super) struct RowAnchor {
    row: usize,
    top: Pixels,
    view: Bounds<Pixels>,
    stacked: bool,
}

impl Workspace {
    // Within a layout, keep the first visible row in place if descriptions
    // above it wrap. Sidebar changes have their own scroll clamp below.
    fn sharing_group(&self, items: Vec<Div>) -> Div {
        let anchor = self.preferences.environment.sharing_anchor.clone();
        let scroll = self.preferences.scroll.clone();
        let stacked = self.preferences.stacked;
        self.group(items)
            .on_children_prepainted(move |rows, window, _| {
                let view = scroll.bounds();
                let offset = scroll.offset();
                let current = rows
                    .iter()
                    .enumerate()
                    .find(|(_, r)| {
                        // The label remains visible as the row's top padding scrolls away.
                        let label = r.top() + px(12.);
                        label >= view.top() && label < view.bottom()
                    })
                    .map(|(row, r)| RowAnchor {
                        row,
                        top: r.top(),
                        view,
                        stacked,
                    });
                if let Some(old) = anchor.replace(current)
                    && old.view.left() == view.left()
                    && old.view.size.width != view.size.width
                    && old.stacked == stacked
                    && offset.y < px(0.)
                    && let Some(row) = rows.get(old.row)
                {
                    let y = (offset.y + old.top - row.top()).clamp(-scroll.max_offset().y, px(0.));
                    if y != offset.y {
                        scroll.set_offset(point(offset.x, y));
                        window.on_next_frame(|w, _| w.refresh());
                    }
                }
            })
    }

    fn sharing_focus(
        &self,
        button: Stateful<Div>,
        id: &'static str,
        inset: f32,
        cx: &App,
    ) -> Stateful<Div> {
        let focus = self.preferences.discovery.control(&id.into(), cx);
        self.reveal_environment_control(button, &focus)
            .track_focus(&focus)
            .tab_index(0)
            .when(self.preferences.nav_focus.as_ref() == Some(&focus), |s| {
                if id == "create-link" {
                    self.accent_button_focus(s)
                } else {
                    s.shadow(self.inset_focus_ring(inset))
                }
            })
    }

    pub(in crate::ui::settings) fn access_preferences(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Div> {
        let viewport = window.viewport_size();
        let previous = self
            .preferences
            .environment
            .sharing_viewport
            .replace(viewport);
        let offset = self.preferences.scroll.offset();
        // Chromium resolves the narrower sidebar and padding before the
        // modal has finished shrinking. Rows can fit side by side briefly,
        // clamping scrollTop. Measure the real cards at that intermediate
        // width without painting a second set of controls.
        if let Some(previous) = previous
            && offset.y < px(0.)
            && [px(768.), px(640.)]
                .into_iter()
                .any(|edge| previous.width >= edge && viewport.width < edge)
        {
            let phone = self.preferences.phone;
            let row_width = self.preferences.row_width;
            let stacked = self.preferences.stacked;
            let inset = if phone { 26. } else { 36. };
            let breadth =
                (row_width + inset + unscale_px(previous.width - viewport.width)).min(848.);
            self.preferences.row_width = breadth - inset;
            self.preferences.stacked = self.preferences.row_width < 512.;
            let labels = self.preferences.selected_labels.take();
            let cards = self.sharing_page(cx);
            self.preferences.selected_labels = labels;
            self.preferences.row_width = row_width;
            self.preferences.stacked = stacked;
            let width = px(breadth - if phone { 0. } else { 2. });
            let content = col()
                .w(width)
                .pt(px(24.))
                .pb(px(48.))
                .gap(px(32.))
                .text_size(px(14.))
                .line_height(px(20.))
                .children(cards)
                .into_any_element()
                .layout_as_root(
                    size(AvailableSpace::Definite(width), AvailableSpace::MaxContent),
                    window,
                    cx,
                );
            let height = previous.height - px(if phone { 100. } else { 126. });
            let limit = (height - content.height).min(px(0.));
            if offset.y < limit {
                self.preferences.scroll.set_offset(point(offset.x, limit));
            }
        }
        let page = self.sharing_page(cx);
        self.remember_environment_focus();
        page
    }

    fn sharing_page(&self, cx: &Context<Self>) -> Vec<Div> {
        let desktop = self.client.sharing.as_ref();
        let lan = desktop.and_then(|a| a.network_url());
        let network = lan.is_some();
        let remote = self.client.remote;
        let url = desktop
            .map(|a| a.url())
            .or_else(|| self.client.endpoint.as_ref().map(|e| e.label()))
            .unwrap_or_default();
        let version = format!("{} · {url}", self.state.server_version);
        let phone = self.preferences.phone;
        let network_focus = self
            .preferences
            .discovery
            .control(&"network-access".into(), cx);
        let mut items = vec![
            self.settings_row(
                "Version",
                version,
                muted_label(if self.disconnected {
                    "Disconnected"
                } else {
                    "Connected"
                }),
            ),
            self.settings_row(
                "Network access",
                if let Some(url)=lan {
                    format!("Available on your private network at {url} until you turn it off or close the app.")
                } else if remote {
                    "This environment is connected remotely.".into()
                } else {
                    "Limited to this machine.".into()
                },
                self.settings_control("network-access",cx,move |this,_,_|{
                    if let Some(access)=&mut this.client.sharing {
                        match access.set_network(!network) {
                            Ok(())=>{ this.preferences.expanded.remove("invitation-copied"); }
                            Err(e)=>{this.toast=Some(e.to_string());}
                        }
                    }
                }).h(px(if phone {22.} else {18.})).aria_label("Network access").rounded_full()
                  .when(desktop.is_some(),|s|self.reveal_environment_control(s, &network_focus).track_focus(&network_focus).tab_index(0))
                  .when(desktop.is_none(),|s|s.opacity(0.5).cursor_default())
                  .child(self.toggle_track(network||remote)
                      .when(self.preferences.nav_focus.as_ref() == Some(&network_focus), |s| s.shadow(self.inset_focus_ring(1.)))) ,
            ),
            self.settings_row(
                "Tailscale HTTPS",
                if remote {
                    "Managed by the remote host."
                } else if network {
                    "Use a private network pairing link to connect another device."
                } else {
                    "Turn on Network access to detect Tailscale."
                },
                div().hidden(),
            ),
        ];
        // The offline view shows both controls but cannot make account
        // changes. Keep them out of the keyboard cycle and do not save them.
        if self.preferences.environment.offline() {
            for (label, detail, first) in [
                (
                    "G3 Connect",
                    "Make this environment available to your other devices through G3 Connect.",
                    true,
                ),
                (
                    "Publish agent activity",
                    "Send activity to mobile notifications and Live Activities without G3 Connect.",
                    false,
                ),
            ] {
                let row = self
                    .settings_row(label, detail, self.toggle_track(false).opacity(0.6))
                    .when(first, |s| s.pb(px(4.)));
                items.push(row);
            }
        } else {
            items.push(
                self.settings_row(
                    "G3 Connect",
                    "G3 Connect is unavailable in this build.",
                    self.settings_button("connect-info", cx, |this, _, _| {
                        this.preferences.dialog = Some(Dialog::Connect)
                    })
                    .when(phone, |s| s.h(px(32.)).text_size(px(16.)))
                    .map(|s| self.sharing_focus(s, "connect-info", 2., cx))
                    .child("Learn more"),
                ),
            );
            if remote {
                items.push(self.unavailable(
                    "Publish agent activity",
                    "Sign in to send activity to mobile notifications and Live Activities.",
                ));
            }
        }
        if let Some(access) = desktop {
            let mcp = format!("{}mcp", access.url());
            items.push(
                self.settings_row(
                    "MCP URL",
                    format!("Give this URL to an agent running on this machine: {mcp}"),
                    self.border_button("copy-mcp", Act::Copy(mcp), cx)
                        .when(phone, |s| s.h(px(32.)).text_size(px(16.)))
                        .map(|s| self.sharing_focus(s, "copy-mcp", 2., cx))
                        .child("Copy"),
                ),
            );
        }
        items.push(self.settings_row(
            "Preview tunnel",
            "Lets other devices open this machine's local servers: browser tabs loaded on the device, Open on this device, and port forwarding. Preview tunnels are unavailable in this build.",
            self.toggle_track(false).opacity(0.5),
        ));
        items.push(self.permission_summary(cx));
        let mut page = vec![
            col()
                .flex_none()
                .gap(px(10.))
                .child(
                    row()
                        .h(px(28.))
                        .px(self.settings_inset())
                        .gap(px(8.))
                        .child(icon(self.machine_glyph()).text_color(self.fg()))
                        .child(title(self.machine().to_owned()))
                        .child(spacer())
                        .child(self.machine_menu(cx)),
                )
                .child(self.sharing_group(items)),
        ];
        if let Some(access) = desktop {
            let sessions = access.sessions();
            let can_revoke = access.can_revoke();
            let disabled_fill = self.outline_fill();
            let count = sessions.len() + 1;
            let expanded = self.preferences.expanded.contains("authorized-clients");
            let button_height = px(if phone { 28. } else { 24. });
            let button_text = px(if phone { 14. } else { 12. });
            let summary = if count == 1 {
                "1 client".to_owned()
            } else {
                format!("{count} clients")
            };
            let bar = row()
                .flex_wrap()
                .gap_x(px(16.))
                .px(self.settings_inset())
                .child(
                    self.settings_control("authorized-clients", cx, |this, _, _| {
                        if !this.preferences.expanded.remove("authorized-clients") {
                            this.preferences.expanded.insert("authorized-clients");
                        }
                        this.preferences.machine_menu.scopes = Default::default();
                    })
                    .map(|s| self.sharing_focus(s, "authorized-clients", 0., cx))
                    .group("authorized-clients")
                    .h(px(44.))
                    .justify_start()
                    .flex_1()
                    .flex_basis(px(160.))
                    .min_w_0()
                    .gap(px(8.))
                    .child(
                        icon(if expanded {
                            "chevron-down"
                        } else {
                            "chevron-right"
                        })
                        .size(px(16.))
                        .text_color(self.dim()),
                    )
                    .child(
                        div()
                            .group_hover("authorized-clients", |s| s.underline())
                            .child("Authorized clients"),
                    )
                    .child(
                        small()
                            .min_w_0()
                            .truncate()
                            .text_color(self.dim())
                            .group_hover("authorized-clients", |s| s.underline())
                            .child(summary),
                    ),
                )
                .child(
                    row()
                        .flex_wrap()
                        .flex_none()
                        .max_w_full()
                        .ml_auto()
                        .py(px(6.))
                        .justify_end()
                        .gap(px(8.))
                        .child(
                            self.settings_button("mcp-config", cx, |this, _, _| {
                                this.preferences.dialog = Some(Dialog::Mcp)
                            })
                            .map(|s| self.sharing_focus(s, "mcp-config", 2., cx))
                            .h(button_height)
                            .text_size(button_text)
                            .px(px(5.))
                            .child(icon("plug").size(px(12.)))
                            .child("Use in another app (MCP)"),
                        )
                        .child(
                            self.flat_settings_button("revoke-clients", cx, move |this, _, _| {
                                if !can_revoke {
                                    return;
                                }
                                if let Some(access) = &this.client.sharing {
                                    access.revoke();
                                }
                                this.preferences.expanded.remove("invitation-copied");
                                this.preferences.expanded.remove("mcp-copied");
                            })
                            .when(self.state.options.light, |s| s.bg(self.outline_fill()))
                            .h(button_height)
                            .text_size(button_text)
                            .px(px(6.5))
                            .text_color(rgb(0xf85454))
                            .when(can_revoke, |s| {
                                let hover_bg = self.over();
                                self.sharing_focus(s, "revoke-clients", 2., cx)
                                    .hover(move |s| s.bg(hover_bg))
                            })
                            .when(!can_revoke, |s| {
                                s.opacity(0.45)
                                    .cursor_default()
                                    .hover(move |s| s.bg(disabled_fill))
                            })
                            .child("Revoke others"),
                        )
                        .child(
                            self.settings_control("create-link", cx, |this, w, cx| {
                                this.open_pairing(w, cx)
                            })
                            .map(|s| self.sharing_focus(s, "create-link", 2., cx))
                            .h(button_height)
                            .px(px(6.))
                            .text_size(button_text)
                            .bg(self.settings_accent())
                            .text_color(rgb(0xffffff))
                            .child(icon("plus").size(px(12.)).text_color(rgb(0xffffff)))
                            .child("Create link"),
                        ),
                );
            let mut rows = vec![bar];
            if expanded {
                rows.push(self.client_row(None, access.started, cx));
                rows.extend(
                    sessions
                        .into_iter()
                        .map(|session| self.client_row(Some(session), access.started, cx)),
                );
            }
            if self.preferences.expanded.contains("invitation-copied") && access.has_invitation() {
                rows.push(self.settings_row("Link copied",if network {"Valid once for five minutes. Paste it in Add environment on a device on your private network."} else {"Valid once for five minutes. Paste it in Add environment on this machine or through a private tunnel."},div()));
            }
            if self.preferences.expanded.contains("mcp-copied") {
                rows.push(self.settings_row(
                    "Configuration copied",
                    "Paste the read-only configuration into your MCP client.",
                    div(),
                ));
            }
            page.push(self.group(rows));
        }
        page
    }
}
