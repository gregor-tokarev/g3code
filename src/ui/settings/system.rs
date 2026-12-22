use super::*;
mod browser;
mod devices;
pub(super) use browser::BrowserSettings;
pub(super) use devices::DeviceSettings;
mod environments;
pub(in crate::ui) use environments::Desktop;
mod gateway;
pub(super) use gateway::GatewayState;
mod sharing;
mod workflows;
pub(super) use environments::EnvironmentState;
pub(super) use sharing::{MachineMenu, PairingForm};
#[path = "maintenance.rs"]
mod maintenance;
pub(super) use maintenance::Maintenance;

impl Workspace {
    pub(super) fn diagnostics_preferences(
        &self,
        window: &mut Window,
        cx: &Context<Self>,
    ) -> Vec<Div> {
        self.preferences
            .monitor
            .preserve_scroll(window, &self.preferences.scroll);
        let server = if self.client.remote {
            let version = if self.state.server_version.is_empty() {
                "Version unknown"
            } else {
                &self.state.server_version
            };
            format!(
                "\nServer {} · {} · {} {}",
                self.machine(),
                version,
                self.state.server_os,
                self.state.server_arch
            )
        } else {
            String::new()
        };
        let info = format!(
            "G3 Code {} · {} {}{server}\nThreads {}\nProjects {}\nActive turns {}\nProviders {}\nTerminal tabs {}",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            std::env::consts::ARCH,
            self.state.threads.len(),
            self.state.projects.len(),
            self.state.threads.iter().filter(|t| t.running).count(),
            self.state.providers.len(),
            self.consoles.len()
        );
        let data = self
            .client
            .recovery_dir
            .parent()
            .map(|p| p.to_owned())
            .unwrap_or_default();
        let path = data.display().to_string();
        let open = self
            .settings_button("open-data", cx, move |_, w, cx| {
                let data = data.clone();
                cx.spawn_in(w, async move |weak, cx| {
                    let result = cx
                        .background_executor()
                        .spawn(async move { open::that_detached(data) })
                        .await;
                    if let Err(error) = result {
                        let _ = weak.update_in(cx, |this, _, cx| {
                            this.toast = Some(error.to_string());
                            cx.notify();
                        });
                    }
                })
                .detach();
            })
            .child("Open folder");
        let back = self
            .settings_button("back-maintenance", cx, |this, win, cx| {
                this.act(Act::Settings("Maintenance"), win, cx)
            })
            .tab_index(0)
            .focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
            .child(icon("arrow-left").size(px(14.)).text_color(self.dim()))
            .child("Back");
        let top = row()
            .flex_none()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .child(self.scope_row(true, cx))
            .child(div().px(self.settings_inset()).child(back));
        let mut sections = vec![top];
        sections.extend(self.resource_monitor(cx));
        sections.extend([
            self.settings_heading("Diagnostics"),
            self.settings_card()
                .p(px(16.))
                .gap(px(12.))
                .child(info.clone())
                .child(
                    self.border_button("copy-diagnostics", Act::Copy(info), cx)
                        .child("Copy diagnostics"),
                ),
            self.section(
                "Storage",
                vec![self.settings_row("Local storage", path, open)],
            ),
            self.section(
                "Providers",
                vec![
                    self.settings_row(
                        "Providers",
                        "Check installed agents and refresh their sign-in status.",
                        self.settings_button("rescan-provider", cx, |this, _, _| {
                            this.request(Request::RefreshProviders)
                        })
                        .child(icon("refresh-cw").size(px(14.)))
                        .child("Rescan"),
                    ),
                ],
            ),
        ]);
        sections
    }
    fn lab_switch(
        &self,
        id: &'static str,
        on: bool,
        allowed: bool,
        cx: &Context<Self>,
        run: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> Stateful<Div> {
        let focused = self.preferences.nav_focus.as_ref()
            == Some(&self.preferences.discovery.control(&id.into(), cx));
        self.settings_control(id, cx, move |this, _, cx| {
            if allowed {
                run(this, cx);
            }
        })
        .h(px(if self.preferences.phone { 22. } else { 18. }))
        .rounded_full()
        .when(!allowed, |s| {
            s.opacity(0.5).cursor_default().tab_stop(false)
        })
        .child(
            self.toggle_track(on)
                .when(focused, |s| s.shadow(self.inset_focus_ring(1.))),
        )
    }

    fn prompt_suggestions_row(&self, cx: &Context<Self>) -> Div {
        let key = "promptSuggestionsEnabled";
        let enabled = self
            .state
            .options
            .suggest_next_prompt(self.preferences.scope);
        let saved = self.thread_setting_key(key);
        self.settings_row_with_reset(
            "Suggest next prompt",
            "Show a predicted next message in the empty composer after a Claude or Codex turn. Tab uses it. Each is an extra cached request on your plan. Needs Codex 0.165+. Claude threads update on restart.",
            self.lab_switch("suggest-next-prompt", enabled, true, cx, move |this, _| {
                if enabled && this.preferences.scope.is_none() {
                    this.state.options.preferences.remove(&saved);
                } else {
                    this.state.options.preferences.insert(saved.clone(), (!enabled).to_string());
                }
                this.save_settings();
            })
            .aria_label("Suggest next prompt"),
            self.thread_reset(key, cx),
        )
    }

    pub(super) fn labs_warning_pending(&self) -> bool {
        self.settings == Some("Labs") && !self.pref_on("labsWarningAccepted", false)
    }

    pub(super) fn labs_warning_dialog(&self, window: &Window, cx: &Context<Self>) -> Stateful<Div> {
        let light = self.state.options.light;
        let sheet = window.viewport_size().width < px(640.);
        let back = self
            .preferences
            .discovery
            .control(&"labs-go-back".into(), cx);
        let accept = self
            .preferences
            .discovery
            .control(&"labs-accept".into(), cx);
        let body = col()
            .id("labs-warning-confirmation")
            .w(px(512.))
            .max_w_full()
            .rounded(px(16.))
            .overflow_hidden()
            .border_1()
            .min_h_0()
            .max_h(window.viewport_size().height - px(if sheet { 48. } else { 32. }))
            .when(sheet, |s| {
                s.w_full()
                    .rounded_none()
                    .border_0()
                    .border_t_1()
                    .text_center()
            })
            .shadow(vec![BoxShadow {
                color: rgba(if light { 0x000000a6 } else { 0x000000e6 }).into(),
                offset: point(px(0.), px(24.)),
                blur_radius: px(if light { 32. } else { 36. }),
                spread_radius: px(if light { -24. } else { -20. }),
                inset: false,
            }])
            .border_color(if light {
                self.edge()
            } else {
                self.settings_line()
            })
            .bg(self.bg())
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                col()
                    .p(px(24.))
                    .min_h_0()
                    .when(sheet, |s| s.pb(px(16.)))
                    .gap(px(8.))
                    .child(
                        title(self.localized("Labs features are not stable").to_owned())
                            .text_size(px(20.))
                            .flex_none()
                            .line_height(px(28.)),
                    )
                    .child(
                        div()
                            .text_color(self.dim())
                            .line_height(px(21.))
                            .child(self.tr("Features in Labs are experimental. They may change, break, or go away without notice, and they can act on your threads and machines.")),
                    ),
            )
            .child(
                row()
                    .flex_none()
                    .border_t_1()
                    .border_color(self.settings_line())
                    .bg(if light {
                        self.scheme_color("surface", rgb(0xf9f9fa))
                    } else {
                        self.scheme_color("surface", rgb(0x080808))
                    })
                    .px(px(24.))
                    .py(px(16.))
                    .justify_end()
                    .gap(px(8.))
                    .when(sheet, |s| {
                        s.flex_col_reverse().items_stretch().text_size(px(16.))
                    })
                    .child(
                        self.settings_button("labs-go-back", cx, |this, win, cx| {
                            this.act(Act::Settings("General"), win, cx);
                        })
                        .track_focus(&back)
                        .tab_index(0)
                        .focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
                        .px(px(12.))
                        .h(px(if sheet { 36. } else { 32. }))
                        .child(self.tr("Go back")),
                    )
                    .child(
                        self.settings_click("labs-accept", cx, |this, win, cx| {
                            this.state
                                .options
                                .preferences
                                .insert("labsWarningAccepted".into(), "true".into());
                            this.save_settings();
                            this.focus.focus(win, cx);
                        })
                        .track_focus(&accept)
                        .tab_index(0)
                        .focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
                        .px(px(12.))
                        .h(px(if sheet { 36. } else { 32. }))
                        .bg(self.settings_accent())
                        .text_color(rgb(0xffffff))
                        .child(self.tr("I understand")),
                    ),
            );
        col()
            .id("labs-warning-dialog")
            .absolute()
            .inset_0()
            .items_center()
            .justify_center()
            .when(sheet, |s| s.justify_end())
            .occlude()
            .bg(self.dialog_tint(true, 0x000000b0))
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(body)
    }

    pub(super) fn labs_preferences(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Div> {
        let workflows = self.workflow_labs(window, cx);
        let pending = self.labs_warning_pending();
        let beta = self
            .section(
                "Beta",
                vec![
                    col().child(self.toggle("group","Boring sidebar (group by project)","Group sidebar threads into project folders. Pinned threads stay on top, and Snoozed and Settled stay below the folders.",self.state.options.group_by_project,cx))
                        .when(self.state.options.group_by_project, |r| r.child(div().pl(px(16.)).mb(px(12.)).child(
                            self.toggle("boring-sidebar-multiline", "Two-line folder rows",
                                "Show the thread title above the details chosen for sidebar cards in Appearance.",
                                self.pref_on("boring-sidebar-multiline",false),cx)
                                .border_l_2().border_color(self.settings_line())))),
                    self.toggle("thread-groups","Thread groups","Keep related threads together across projects. Turning this off hides groups on this machine and keeps their members.",self.state.options.thread_groups_enabled(),cx)
                        .when(!self.state.thread_groups, |r| r.opacity(0.45)),
                    self.toggle("group-color-background", "Group color background", "Tint a thread group and its threads with the group’s icon color.", self.pref_on("group-color-background", false), cx),
                    self.toggle("broadcast-mode", "Broadcast mode", "Hide detected emails, IP addresses, API keys and prices on screen. Some details may still be visible. Sent and copied text stays unchanged.", broadcast::enabled(cx), cx),
                    self.toggle("thread-popout-windows","Thread pop-out windows","Open a thread in its own window, from its title or right-click menu.",self.pref_on("thread-popout-windows",false),cx),
                    self.settings_row("Guest links","Share a thread with a guest who watches it live in a browser and sends messages you approve. Sign in to G3 Connect to use guest links.",
                        self.settings_button("guest-connect",cx,|this,_,_|this.preferences.dialog=Some(Dialog::Connect))
                            .when(self.preferences.phone, |s| s.h(px(32.)).text_size(px(16.)))
                            .focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
                            .child("Sign in")),
                    self.links_toggle(cx),
                    workflows,
                    self.prompt_suggestions_row(cx),
                    self.gateway_row(cx),
                ],
            )
            .when(pending, |s| s.opacity(0.35));
        vec![
            self.scope_row(false, cx).when(pending, |s| s.opacity(0.35)),
            beta,
        ]
    }
}
