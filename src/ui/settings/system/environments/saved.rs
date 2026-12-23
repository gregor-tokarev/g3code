//! A machine can be off without being forgotten. Stop only the desktop
//! connection here. A server link is an independent grant with its own switch.
use super::*;
use g3_server::transport::pairing::release_desktop;

impl SavedRoute {
    pub(super) fn automatic(&self) -> bool {
        !self.disabled
            && !self.revoked
            && (self.receipt.is_some() || matches!(self.endpoint, Endpoint::Ssh { .. }))
    }
}

impl Routes {
    /// The desktop can reconnect with a memory-only grant while it is open.
    /// Retire those grants when the last window quits. This reads no vault.
    pub(super) fn release_temporary_access(&self, cx: &App) -> impl Future<Output = ()> + use<> {
        let local = self
            .open
            .iter()
            .find(|r| r.endpoint.is_none())
            .and_then(|route| route.workspace.read(cx).client.local.clone());
        let grants = self
            .sessions
            .iter()
            .filter_map(|(endpoint, (receipt, key))| {
                let Endpoint::Direct(address) = endpoint else {
                    return None;
                };
                (self.receipt(endpoint) != Some(*receipt)).then(|| (address.clone(), key.clone()))
            })
            .collect::<Vec<_>>();
        // GPUI gives asynchronous quit handlers just 200 ms. Give the local
        // process tree a bounded head start before handing control to AppKit.
        if let Some(server) = local.clone() {
            let (finished, wait) = std::sync::mpsc::channel();
            tokio::spawn(async move {
                server.shutdown_runs().await;
                let _ = finished.send(());
            });
            let _ = wait.recv_timeout(Duration::from_secs(3));
        }
        let cleanup = tokio::spawn(async move {
            let mut tasks = tokio::task::JoinSet::new();
            if let Some(server) = local {
                tasks.spawn(async move {
                    server.release_temporary_links().await;
                });
            }
            for (address, key) in grants {
                tasks.spawn(async move {
                    let _ = release_desktop(&address, &key).await;
                });
            }
            let _ = tokio::time::timeout(Duration::from_millis(150), async {
                while tasks.join_next().await.is_some() {}
            })
            .await;
        });
        async move {
            let _ = cleanup.await;
        }
    }

    pub(super) fn receipt(&self, endpoint: &Endpoint) -> Option<Receipt> {
        self.saved
            .iter()
            .find(|r| &r.endpoint == endpoint)
            .and_then(|r| r.receipt)
    }

    fn change(
        &mut self,
        endpoint: &Endpoint,
        edit: impl FnOnce(&mut SavedRoute),
    ) -> anyhow::Result<()> {
        let mut routes = self.saved.clone();
        let Some(route) = routes.iter_mut().find(|s| &s.endpoint == endpoint) else {
            anyhow::bail!("This machine is no longer saved.");
        };
        edit(route);
        self.persist(routes)
    }

    fn root(&self) -> PathBuf {
        self.path.parent().unwrap_or(Path::new(".")).to_path_buf()
    }
}

impl Workspace {
    pub(in crate::ui) fn forget_revoked_session(&self, cx: &mut Context<Self>) {
        let Some(endpoint) = &self.client.endpoint else {
            return;
        };
        let routes = cx.global_mut::<Routes>();
        if !routes
            .open
            .iter()
            .any(|r| r.workspace.entity_id() == self.host_id)
        {
            return;
        }
        routes.sessions.remove(endpoint);
        // A revoked grant must never be reloaded on startup or when the
        // machine is toggled back on. Keep the route and its offline drafts.
        // Keep the receipt for explicit Forget or replacement. A network
        // disconnect by itself must not access the system credential store.
        if routes.receipt(endpoint).is_some() {
            let _ = routes.change(endpoint, |s| s.revoked = true);
        }
        routes.failed.retain(|(e, _)| e != endpoint);
        routes.failed.push((
            endpoint.clone(),
            "Access was revoked. Pair again with a new invitation.".into(),
        ));
    }

    pub(in crate::ui) fn start_disconnect_delay(&mut self, cx: &mut Context<Self>) {
        if self.popout.is_some() || self.client.endpoint.is_none() || !self.is_foreground(cx) {
            return;
        }
        self.disconnect_available = false;
        self.disconnect_delay = Some(cx.spawn(async move |view, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(20))
                .await;
            let _ = view.update(cx, |ws, cx| {
                ws.disconnect_available = ws.disconnected;
                cx.notify();
            });
        }));
    }

    pub(in crate::ui) fn disconnected_banner(&self, cx: &Context<Self>) -> Div {
        let name = broadcast::label(self.desktop_host_name(cx), cx);
        let detail = if let Some(reason) = self.client.ssh_failure() {
            if reason.to_lowercase().contains("permission denied") {
                "SSH permission denied. Check that your key is unlocked, then reconnect.".to_owned()
            } else {
                reason
                    .lines()
                    .last()
                    .unwrap_or(&reason)
                    .chars()
                    .take(300)
                    .collect::<String>()
            }
        } else if self.access_revoked {
            "This device’s access was revoked. Pair again with a new invitation.".to_owned()
        } else if self.client.retrying_ssh() {
            "Reconnecting over SSH. Check pending sends before retrying.".to_owned()
        } else {
            "Check that the host is running and reachable.".to_owned()
        };
        let mut notice = row()
            .mt(px(8.))
            .w_full()
            .gap(px(10.))
            .px(px(12.))
            .py(px(9.))
            .rounded(px(12.))
            .border_1()
            .border_color(self.edge())
            .bg(self.surface())
            .child(icon("wifi-off").size(px(16.)).text_color(self.dim()))
            .child(
                col()
                    .min_w_0()
                    .flex_1()
                    .gap(px(2.))
                    .text_size(px(12.))
                    .child(
                        div()
                            .truncate()
                            .font_weight(weight())
                            .child(format!("{name} is offline")),
                    )
                    .child(small().text_color(self.dim()).child(detail)),
            );
        if self.popout.is_none()
            && let Some(endpoint) = self.client.endpoint.clone()
        {
            // Keep Reconnect anchored on the right as the secondary action appears.
            if self.disconnect_available && self.saved_machine_route(cx) {
                let target = endpoint.clone();
                let button = row()
                    .id("disconnect-host")
                    .aria_label("Disconnect server")
                    .tab_index(0)
                    .cursor_pointer()
                    .flex_none()
                    .rounded(px(7.))
                    .px(px(7.))
                    .h(px(28.))
                    .hover(|s| s.bg(self.over()))
                    .focus_visible(|s| s.shadow(self.inset_focus_ring(1.)))
                    .child("Disconnect server")
                    .on_click(cx.listener(move |ws, _, w, cx| {
                        if let Err(error) = ws.switch_saved_machine(&target, false, w, cx) {
                            ws.toast = Some(error.to_string());
                            cx.notify();
                        }
                    }));
                notice = notice.child(self.with_hint(
                    button,
                    "disconnect-host",
                    "Hide this server’s threads. Switch it on again in Environments.".into(),
                    true,
                    cx,
                ));
            }
            notice = notice.child(
                row()
                    .id("reconnect-host")
                    .aria_label("Reconnect")
                    .tab_index(0)
                    .cursor_pointer()
                    .flex_none()
                    .rounded(px(7.))
                    .px(px(10.))
                    .h(px(28.))
                    .border_1()
                    .border_color(self.edge())
                    .hover(|s| s.bg(self.over()))
                    .focus_visible(|s| s.shadow(self.inset_focus_ring(1.)))
                    .child("Reconnect")
                    .on_click(cx.listener(move |ws, _, w, cx| {
                        ws.act(Act::Settings("Environments"), w, cx);
                        if ws.settings.is_some() {
                            ws.show_route(&endpoint, w, cx);
                        }
                    })),
            );
        }
        notice
    }

    pub(in crate::ui::settings) fn saved_machine_route(&self, cx: &App) -> bool {
        cx.global::<Routes>()
            .saved
            .iter()
            .any(|r| Some(&r.endpoint) == self.client.endpoint.as_ref())
    }

    pub(in crate::ui::settings) fn update_desktop_pin(
        &mut self,
        endpoint: &Endpoint,
        pinned: bool,
        cx: &mut Context<Self>,
    ) {
        if let Err(e) = cx
            .global_mut::<Routes>()
            .change(endpoint, |s| s.pinned = Some(pinned))
        {
            self.preferences.environment.error = Some(e.to_string());
        }
        cx.refresh_windows();
    }

    pub(in crate::ui) fn desktop_pinned(&self, cx: &App) -> bool {
        cx.global::<Routes>()
            .saved
            .iter()
            .find(|r| Some(&r.endpoint) == self.client.endpoint.as_ref())
            .and_then(|s| s.pinned)
            .unwrap_or_else(|| self.pref_on("environment.pinned", false))
    }

    pub(super) fn saved_controls(
        &self,
        machine: &Machine,
        endpoint: &Endpoint,
        cx: &Context<Self>,
    ) -> Div {
        let pin = endpoint.clone();
        let toggle = endpoint.clone();
        let pinned = machine.pinned;
        let on = !machine.disabled;
        let id = Endpoint::state_key(Some(endpoint));
        let pin_label = if pinned {
            "Unpin machine"
        } else {
            "Pin machine"
        };
        let toggle_label = if on {
            "Switch off on this device"
        } else {
            "Switch on on this device"
        };
        row()
            .gap(px(6.))
            .child(
                self.with_hint(
                    self.settings_click(format!("pin-machine-{id}"), cx, move |ws, _, cx| {
                        ws.update_desktop_pin(&pin, !pinned, cx);
                    })
                    .aria_label(pin_label)
                    .size(px(24.))
                    .child(icon(if pinned { "pin-off" } else { "pin" }).size(px(14.))),
                    format!("machine-pin-{id}"),
                    pin_label.into(),
                    true,
                    cx,
                ),
            )
            .child(
                self.with_hint(
                    self.settings_control(format!("toggle-machine-{id}"), cx, move |ws, w, cx| {
                        match ws.switch_saved_machine(&toggle, !on, w, cx) {
                            Ok(()) => {}
                            Err(e) => ws.preferences.environment.error = Some(e.to_string()),
                        }
                        cx.refresh_windows();
                    })
                    .aria_label(toggle_label)
                    .rounded_full()
                    .child(self.toggle_track(on)),
                    format!("machine-toggle-{id}"),
                    toggle_label.into(),
                    true,
                    cx,
                ),
            )
    }

    fn switch_saved_machine(
        &mut self,
        endpoint: &Endpoint,
        on: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        let routes = cx.global::<Routes>();
        anyhow::ensure!(
            !routes.connecting.contains(endpoint),
            "Wait for this connection to finish."
        );
        let view = routes
            .open
            .iter()
            .find(|r| r.endpoint.as_ref() == Some(endpoint))
            .map(|r| r.workspace.clone());
        if let Some(view) = &view
            && !on
        {
            self.check_detach(view, cx)?;
        }
        let routes = cx.global_mut::<Routes>();
        routes.change(endpoint, |s| s.disabled = !on)?;
        routes.failed.retain(|(e, _)| e != endpoint);
        self.preferences.environment.error = None;
        if on {
            self.show_route(endpoint, w, cx);
        } else if let Some(view) = view {
            self.remove_session(&view, w, cx);
        }
        Ok(())
    }

    // The invitation was redeemed by the handshake. Only register the
    // resulting session after the user has accepted this particular route.
    pub(super) fn adopt_grant(
        &mut self,
        endpoint: &Endpoint,
        grant: Option<(Receipt, crate::client::PendingGrant)>,
        remember: bool,
        cx: &mut Context<Self>,
    ) {
        let routes = cx.global_mut::<Routes>();
        let old = routes.receipt(endpoint);
        if routes
            .saved
            .iter()
            .any(|r| &r.endpoint == endpoint && (r.disabled || r.receipt.is_some()))
            && let Err(e) = routes.change(endpoint, |s| {
                s.disabled = false;
                s.revoked = false;
                s.receipt = None;
            })
        {
            self.preferences.environment.error = Some(e.to_string());
            return;
        }
        let Endpoint::Direct(address) = endpoint else {
            return;
        };
        self.release_access(endpoint, old, cx);
        let Some((receipt, pending)) = grant else {
            if remember {
                self.preferences.environment.error=Some("Connected for this session. Ask the host to allow reconnection when creating the pairing link.".into());
            }
            return;
        };
        let key = pending.accept();
        let routes = cx.global_mut::<Routes>();
        routes
            .sessions
            .insert(endpoint.clone(), (receipt, key.clone()));
        if !remember || !routes.saved.iter().any(|r| &r.endpoint == endpoint) {
            return;
        }
        let vault = receipt.desktop(&routes.root(), address);
        let target = endpoint.clone();
        let task = tokio::spawn(async move {
            let result = vault.store(key).await;
            (vault, result)
        });
        cx.spawn(async move |_, cx| {
            let Ok((vault, result)) = task.await else {
                return;
            };
            let discard = cx.update(|cx| {
                let routes = cx.global_mut::<Routes>();
                // A newer pairing or Forget can win while the vault is locked.
                if !routes
                    .sessions
                    .get(&target)
                    .is_some_and(|(saved, _)| *saved == receipt)
                {
                    return result.is_ok();
                }
                let stored = result.is_ok();
                if let Err(err) =
                    result.and_then(|_| routes.change(&target, |r| r.receipt = Some(receipt)))
                {
                    Desktop::foreground(cx).update(cx, |ws, cx| {
                        ws.preferences.environment.error =
                            Some(format!("Connected for this session only. {err}"));
                        cx.notify();
                    });
                    cx.refresh_windows();
                    return stored;
                }
                cx.refresh_windows();
                false
            });
            if discard {
                let _ = tokio::spawn(async move { vault.delete().await }).await;
            }
        })
        .detach();
    }

    pub(super) fn release_access(
        &mut self,
        endpoint: &Endpoint,
        receipt: Option<Receipt>,
        cx: &mut Context<Self>,
    ) {
        let Endpoint::Direct(address) = endpoint else {
            return;
        };
        let routes = cx.global_mut::<Routes>();
        let memory = routes.sessions.remove(endpoint).map(|(_, key)| key);
        if receipt.is_none() && memory.is_none() {
            return;
        }
        let vault = receipt.map(|r| r.desktop(&routes.root(), address));
        let address = address.clone();
        let task = tokio::spawn(async move {
            // Removing local access and revoking remote access are independent.
            // Attempt both even when one side cannot be reached.
            let key = match (memory, &vault) {
                (Some(key), _) => Ok(key),
                (None, Some(v)) => v.read().await,
                _ => return Ok(()),
            };
            let remove = async {
                if let Some(v) = vault {
                    v.delete().await?;
                }
                Ok::<_, anyhow::Error>(())
            };
            let revoke = async { release_desktop(&address, &key?).await };
            let (removed, revoked) = tokio::join!(remove, revoke);
            removed?;
            revoked?;
            Ok::<_, anyhow::Error>(())
        });
        cx.spawn(async move |_,cx|{
            if !matches!(task.await,Ok(Ok(()))){
                cx.update(|cx|Desktop::foreground(cx).update(cx,|ws,cx|{
                    ws.preferences.environment.error=Some("Could not confirm that saved access was removed. Revoke it in Sharing & access on the other machine.".into());
                    cx.notify();
                }));
            }
        }).detach();
    }

    pub(super) fn try_resume_route(
        &mut self,
        endpoint: &Endpoint,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let routes = cx.global_mut::<Routes>();
        if routes.failed.iter().any(|(e, _)| e == endpoint)
            || routes
                .saved
                .iter()
                .any(|r| r.endpoint == *endpoint && r.revoked)
        {
            return false;
        }
        let session = routes.sessions.get(endpoint).cloned();
        let Some(receipt) = session
            .as_ref()
            .map(|(receipt, _)| *receipt)
            .or_else(|| routes.receipt(endpoint))
        else {
            return false;
        };
        routes.connecting.push(endpoint.clone());
        let endpoint = endpoint.clone();
        let task = tokio::spawn(Client::restore_environment(
            routes.root(),
            endpoint.clone(),
            Some(receipt),
            session.map(|(_, k)| k),
        ));
        let window = w.window_handle();
        cx.spawn(async move |_, cx| {
            let result = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = window.update(cx, |_, w, cx| {
                let routes = cx.global_mut::<Routes>();
                routes.connecting.retain(|e| e != &endpoint);
                let current = routes
                    .sessions
                    .get(&endpoint)
                    .map(|(r, _)| *r)
                    .or_else(|| routes.receipt(&endpoint));
                if current != Some(receipt)
                    || !routes
                        .saved
                        .iter()
                        .any(|s| s.endpoint == endpoint && !s.disabled)
                {
                    return;
                }
                let previous = routes
                    .open
                    .iter()
                    .find(|r| r.endpoint.as_ref() == Some(&endpoint))
                    .map(|r| r.workspace.clone());
                let foreground = routes.foreground.clone();
                match result {
                    Ok(client) => {
                        if let Some(old) = &previous {
                            if !old.read(cx).disconnected {
                                return;
                            }
                            if old.read(cx).popouts.is_open()
                                || !old.update(cx, |ws, cx| ws.flush_and_close(cx))
                            {
                                cx.global_mut::<Routes>().failed.push((
                                    endpoint,
                                    "Save pending edits and close pop-outs before reconnecting."
                                        .into(),
                                ));
                                cx.refresh_windows();
                                return;
                            }
                        }
                        let view = Desktop::attach(client, w, cx);
                        if previous.as_ref() == Some(&foreground)
                            || foreground.read(cx).client.chooser
                        {
                            foreground.update(cx, |ws, cx| ws.activate_other(&view, w, cx));
                        }
                    }
                    Err(err) => cx
                        .global_mut::<Routes>()
                        .failed
                        .push((endpoint, format!("{err} Choose Connect to pair again."))),
                }
                cx.refresh_windows();
            });
        })
        .detach();
        true
    }
}
