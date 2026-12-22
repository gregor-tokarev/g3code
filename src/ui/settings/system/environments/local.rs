use super::*;

impl Workspace {
    pub(in crate::ui) fn environment_chooser(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let width = (unscale_px(window.viewport_size().width) - 80.).clamp(320., 780.);
        let sections = self.environments_preferences(width, window, cx);
        col()
            .size_full()
            .relative()
            .child(
                row()
                    .h(px(50.))
                    .flex_none()
                    .child(drag_region(cx))
                    .child(self.controls(cx)),
            )
            .child(
                col()
                    .id("connection-chooser")
                    .size_full()
                    .overflow_y_scroll()
                    .items_center()
                    .child(
                        col()
                            .w(px(width))
                            .flex_none()
                            .gap(px(28.))
                            .pb(px(36.))
                            .child(title("Environments").text_size(px(24.)))
                            .children(sections),
                    ),
            )
            .when(self.preferences.dialog == Some(Dialog::Environment), |s| {
                s.child(self.environment_dialog(window, cx))
            })
    }

    pub(super) fn switch_local_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog::Form::Local(previous)) = self.preferences.environment.dialog else {
            return;
        };
        let local = cx
            .global::<Routes>()
            .open
            .iter()
            .find(|r| r.endpoint.is_none())
            .map(|r| r.workspace.clone());
        if local.is_some() != previous {
            self.set_environment_form(None, window, cx);
            return;
        }
        let base = self
            .client
            .recovery_dir
            .parent()
            .unwrap_or(Path::new("."))
            .to_path_buf();
        let marker = base.join("remote-only");
        let result = (|| -> anyhow::Result<()> {
            if let Some(local) = local {
                self.check_detach(&local, cx)?;
                if !marker.is_dir() {
                    std::fs::create_dir(&marker)?;
                }
                let owner = if local.entity_id() == self.host_id {
                    &*self
                } else {
                    local.read(cx)
                };
                if let Some(server) = owner.client.local.clone() {
                    tokio::spawn(async move {
                        server.release_temporary_links().await;
                    });
                }
                self.remove_session(&local, window, cx);
            } else {
                let client = Client::start(base, None, true)?;
                if let Err(e) = std::fs::remove_dir(marker)
                    && e.kind() != std::io::ErrorKind::NotFound
                {
                    return Err(e.into());
                }
                let local = Desktop::attach(client, window, cx);
                if self.client.chooser {
                    self.activate_other(&local, window, cx);
                }
            }
            Ok(())
        })();
        match result {
            Ok(()) => {
                self.set_environment_form(None, window, cx);
                cx.refresh_windows();
            }
            Err(e) => self.preferences.environment.error = Some(e.to_string()),
        }
        cx.notify();
    }

    pub(super) fn check_detach(&self, view: &Entity<Self>, cx: &App) -> anyhow::Result<()> {
        let workspace = if view.entity_id() == self.host_id {
            self
        } else {
            view.read(cx)
        };
        anyhow::ensure!(
            !workspace.popouts.is_open(),
            "Bring back any popped-out threads on this machine first."
        );
        anyhow::ensure!(
            !workspace.needs_attention(cx) && workspace.closing.is_none(),
            "Finish saving drafts and documents on {} first.",
            workspace.desktop_host_name(cx)
        );
        Ok(())
    }
    pub(super) fn remove_session(
        &mut self,
        view: &Entity<Self>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let routes = cx.global_mut::<Routes>();
        routes.open.retain(|r| r.workspace != *view);
        if routes.foreground == *view {
            let next = routes.open.first().map(|r| r.workspace.clone());
            let next = next.unwrap_or_else(|| {
                let base = self
                    .client
                    .recovery_dir
                    .parent()
                    .unwrap_or(Path::new("."))
                    .to_owned();
                cx.new(|cx| Workspace::new(Client::chooser(base), false, None, None, window, cx))
            });
            self.activate_other(&next, window, cx);
        }
        Desktop::sidebar_membership_changed(true, cx);
        cx.refresh_windows();
    }

    pub(super) fn forget_environment(
        &mut self,
        endpoint: Endpoint,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        let view = cx
            .global::<Routes>()
            .open
            .iter()
            .find(|r| r.endpoint.as_ref() == Some(&endpoint))
            .map(|r| r.workspace.clone());
        if let Some(v) = &view {
            self.check_detach(v, cx)?;
        }
        let routes = cx.global_mut::<Routes>();
        let receipt = routes.receipt(&endpoint);
        routes.save(&endpoint, None)?;
        routes.failed.retain(|(target, _)| *target != endpoint);
        self.release_access(&endpoint, receipt, cx);
        if let Some(v) = view {
            self.remove_session(&v, window, cx);
        }
        Ok(())
    }
}
