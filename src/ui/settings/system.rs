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
        let mut sections = vec![self.scope_row(true, cx)];
        sections.extend(self.resource_monitor(cx));
        sections.extend([
            self.settings_heading("Diagnostics").child(spacer()).child(
                self.border_button("back-maintenance", Act::Settings("Maintenance"), cx)
                    .child("Back"),
            ),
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

    pub(super) fn labs_preferences(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Div> {
        let workflows = self.workflow_labs(window, cx);
        vec![self.scope_row(false,cx),self.section("Beta",vec![
            self.toggle("group","Boring sidebar (group by project)","Group sidebar threads into project folders. Pinned threads stay on top, and Snoozed and Settled stay below the folders.",self.state.options.group_by_project,cx),
            self.settings_row("Guest links","Share a thread with a guest who watches it live in a browser and sends messages you approve. Sign in to T3 Connect to use guest links.",
                self.settings_button("guest-connect",cx,|this,_,_|this.preferences.dialog=Some(Dialog::Connect))
                    .when(self.preferences.phone, |s| s.h(px(32.)).text_size(px(16.)))
                    .focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
                    .child("Sign in")),
            self.links_toggle(cx),
            workflows,
            self.prompt_suggestions_row(cx),
            self.gateway_row(cx),
        ])]
    }
}
