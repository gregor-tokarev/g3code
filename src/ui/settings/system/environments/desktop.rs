//! One native window hosts all environment sessions. Each session owns its
//! transport, pending request IDs, drafts and editors for its entire lifetime.
use super::*;

pub(in crate::ui) struct Desktop;

impl Render for Desktop {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        cx.global::<Routes>().foreground.clone()
    }
}

impl Desktop {
    pub(in crate::ui) fn foreground(cx: &App) -> Entity<Workspace> {
        cx.global::<Routes>().foreground.clone()
    }

    pub(in crate::ui) fn open_link(id: Id, window: &mut Window, cx: &mut App) {
        let view = Self::foreground(cx);
        let target = cx
            .global::<Routes>()
            .open
            .iter()
            .find(|route| {
                route
                    .workspace
                    .read(cx)
                    .state
                    .threads
                    .iter()
                    .any(|t| t.id == id && !t.unsent)
            })
            .map(|route| route.workspace.entity_id());
        cx.activate(true);
        window.activate_window();
        view.update(cx, |this, cx| {
            if let Some(host) = target.filter(|host| *host != this.host_id) {
                this.act(Act::HostThread(host, id), window, cx);
            } else if !this.loaded && !this.client.chooser {
                this.startup_path = Some(composer::thread::url(id).into());
            } else {
                this.open_thread_reference(id, window, cx);
            }
        });
    }

    pub(in crate::ui) fn notify_foreground(cx: &mut App) {
        let fg = cx.global::<Routes>().foreground.clone();
        fg.update(cx, |_, cx| cx.notify());
    }

    pub(in crate::ui) fn new(
        client: Client,
        path: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let root = client
            .recovery_dir
            .parent()
            .unwrap_or(Path::new("."))
            .to_owned();
        cx.set_global(DeviceTheme::load(&root));
        let chooser = client.chooser;
        let endpoint = client.endpoint.clone();
        let first = cx.new(|cx| Workspace::new(client, true, path, window, cx));
        let mut routes = Routes::load(&root, first.clone());
        if !chooser {
            routes.open.push(OpenRoute {
                endpoint: endpoint.clone(),
                workspace: first,
            });
        }
        let saved: Vec<_> = routes
            .saved
            .iter()
            .filter(|r| {
                matches!(r.endpoint, Endpoint::Ssh { .. }) && Some(&r.endpoint) != endpoint.as_ref()
            })
            .map(|r| r.endpoint.clone())
            .collect();
        cx.set_global(routes);
        let handle = window.window_handle();
        window.on_window_should_close(cx, move |w, cx| {
            cx.global::<Routes>()
                .foreground
                .clone()
                .update(cx, |view, cx| view.can_close(w, cx))
        });
        cx.intercept_keystrokes(move |event, w, cx| {
            if w.window_handle() == handle {
                let foreground = cx.global::<Routes>().foreground.clone();
                if foreground.read(cx).can_skip_key_intercept(event, w, cx) {
                    return;
                }
                foreground.update(cx, |view, cx| view.key(event, w, cx));
            }
        })
        .detach();
        // Saved SSH destinations are independent of the Settings view. A direct
        // pairing code is single-use and is never stored or replayed here.
        if !saved.is_empty() {
            cx.spawn_in(window, async move |desktop, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(150))
                    .await;
                let _ = desktop.update_in(cx, |_, window, cx| {
                    for target in saved {
                        Self::restore(target, window, cx);
                    }
                });
            })
            .detach();
        }
        Self
    }

    fn restore(target: Endpoint, window: &mut Window, cx: &mut Context<Self>) {
        let routes = cx.global_mut::<Routes>();
        if routes.connecting.contains(&target) {
            return;
        }
        routes.connecting.push(target.clone());
        let base = routes.path.parent().unwrap_or(Path::new(".")).to_path_buf();
        let task = tokio::spawn(Client::open_environment(
            base,
            target.clone(),
            String::new(),
        ));
        cx.spawn_in(window, async move |desktop, cx| {
            let result = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = desktop.update_in(cx, |_, w, cx| {
                let routes = cx.global_mut::<Routes>();
                routes.connecting.retain(|e| e != &target);
                if !routes.saved.iter().any(|r| r.endpoint == target)
                    || routes
                        .open
                        .iter()
                        .any(|r| r.endpoint.as_ref() == Some(&target))
                {
                    return;
                }
                match result {
                    Ok((client, _)) => {
                        Self::attach(client, w, cx);
                    }
                    Err(err) => cx
                        .global_mut::<Routes>()
                        .failed
                        .push((target, err.to_string())),
                }
                cx.refresh_windows();
            });
        })
        .detach();
    }

    pub(super) fn attach(client: Client, w: &mut Window, cx: &mut App) -> Entity<Workspace> {
        let endpoint = client.endpoint.clone();
        let workspace = cx.new(|cx| Workspace::new(client, false, None, w, cx));
        let routes = cx.global_mut::<Routes>();
        routes.open.retain(|r| r.endpoint != endpoint);
        routes.failed.retain(|(e, _)| Some(e) != endpoint.as_ref());
        routes.open.push(OpenRoute {
            endpoint,
            workspace: workspace.clone(),
        });
        workspace
    }
}

impl Workspace {
    pub(in crate::ui) fn is_foreground(&self, cx: &App) -> bool {
        cx.global::<Routes>().foreground.entity_id() == self.host_id
    }

    pub(in crate::ui) fn refresh_foreground(&self, cx: &mut App) {
        cx.notify(cx.global::<Routes>().foreground.entity_id());
    }

    pub(in crate::ui) fn desktop_host_name(&self, cx: &App) -> String {
        cx.global::<Routes>()
            .saved
            .iter()
            .find(|r| Some(&r.endpoint) == self.client.endpoint.as_ref())
            .map(|r| r.name.clone())
            .unwrap_or_else(|| self.machine().to_owned())
    }

    fn writable_host(&self) -> bool {
        self.loaded
            && !self.disconnected
            && !self.client.chooser
            && self
                .state
                .client_scopes
                .as_ref()
                .is_none_or(|s| s.contains(&Scope::Operate))
    }

    pub(in crate::ui) fn other_hosts<'a>(&self, cx: &'a App) -> Vec<(EntityId, &'a Self)> {
        cx.global::<Routes>()
            .open
            .iter()
            .filter(|r| r.workspace.entity_id() != self.host_id)
            .filter_map(|r| {
                let other = r.workspace.read(cx);
                other.writable_host().then_some((other.host_id, other))
            })
            .collect()
    }

    pub(in crate::ui) fn other_host(&self, id: EntityId, cx: &App) -> Option<Entity<Self>> {
        cx.global::<Routes>()
            .open
            .iter()
            .find(|r| {
                r.workspace.entity_id() == id
                    && id != self.host_id
                    && r.workspace.read(cx).writable_host()
            })
            .map(|r| r.workspace.clone())
    }

    pub(in crate::ui) fn draft_hosts(&self, cx: &App) -> Vec<DraftHost> {
        let Some(thread) = self.current().filter(|t| t.unsent && !t.side_chat) else {
            return vec![];
        };
        if !self.writable_host() {
            return vec![];
        }
        if self.submissions.values().any(|s| s.0 == thread.id)
            || self.setting_up.contains_key(&thread.id)
            || thread.running
        {
            return vec![];
        }
        let key = thread
            .project
            .and_then(|id| self.state.projects.iter().find(|p| p.id == id))
            .and_then(|p| self.project_group_key(p));
        let mut hosts = Vec::new();
        for route in &cx.global::<Routes>().open {
            let id = route.workspace.entity_id();
            let current = id == self.host_id;
            let view = if current {
                self
            } else {
                route.workspace.read(cx)
            };
            if !view.writable_host() {
                continue;
            }
            let mut name = view.desktop_host_name(cx);
            let action = if current {
                Act::Dismiss
            } else if thread.project.is_none() {
                Act::ChangeHost(id, None)
            } else if let Some(p) = view.state.projects.iter().find(|p| {
                key.is_some() && view.project_group_key(p) == key && !view.project_archived(p.id)
            }) {
                Act::ChangeHost(id, Some(view.project_group_id(p.id)))
            } else {
                name = format!("Add project to {name}…");
                Act::HostClone(id)
            };
            hosts.push(DraftHost {
                name,
                glyph: if matches!(action, Act::HostClone(_)) {
                    "plus"
                } else {
                    view.machine_glyph()
                },
                current,
                action,
                pinned: view.pref_on("environment.pinned", false),
            });
        }
        hosts.sort_by_key(|h| !h.pinned);
        if hosts.len() < 2 || !hosts.iter().any(|h| h.current) {
            hosts.clear();
        }
        hosts
    }

    // Recheck on activation. Menu rows can outlive a remote connection.
    pub(in crate::ui) fn switch_host(
        &mut self,
        id: EntityId,
        action: Option<Act>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(view) = cx
            .global::<Routes>()
            .open
            .iter()
            .find(|r| r.workspace.entity_id() == id && id != self.host_id)
            .map(|r| r.workspace.clone())
        else {
            return;
        };
        let other = view.read(cx);
        if other.disconnected
            || (!other.writable_host() && action.is_some())
            || other.pending.is_some()
        {
            self.toast = Some("The selected environment is not ready.".into());
            return;
        }
        if let Some(Act::ChangeHost(_, project)) = &action
            && !self
                .draft_hosts(cx)
                .iter()
                .any(|h| matches!(h.action,Act::ChangeHost(i,p) if i==id && p==*project))
        {
            self.toast = Some("The selected project is no longer available.".into());
            return;
        }
        if let Some(Act::HostThread(_, t)) = &action
            && !other.state.threads.iter().any(|v| v.id == *t)
        {
            self.toast = Some("The selected thread is no longer available.".into());
            return;
        }
        if let Some(Act::HostProject(_, Some(p)) | Act::Retarget(_, Some(p))) = &action
            && (!other.state.projects.iter().any(|v| v.id == *p) || other.project_archived(*p))
        {
            self.toast = Some("The selected project is no longer available.".into());
            return;
        }
        if action.is_some() && other.workflows.as_ref().is_some_and(|page| page.dirty(cx)) {
            self.toast = Some("Save the workflow on the selected environment first.".into());
            return;
        }
        if !self.finish_quote(window, cx) || self.pending_queue_edits(window, cx) {
            return;
        }
        let copy = matches!(action, Some(Act::ChangeHost(..) | Act::Retarget(..)))
            && !self.composer.read(cx).value().is_empty();
        let attachments = self
            .selected
            .is_some_and(|id| self.attachments.get(&id).is_some_and(|v| !v.is_empty()));
        let initial = copy.then(|| {
            let source = self
                .current()
                .filter(|t| t.unsent && !attachments)
                .map(|t| (self.host_id, t.id));
            InitialDraft {
                pull: None,
                text: self.composer.read(cx).value().to_string(),
                source,
            }
        });
        let candidate = if matches!(action, Some(Act::HostClone(_))) {
            self.current()
                .and_then(|t| t.project)
                .and_then(|id| self.state.projects.iter().find(|p| p.id == id))
                .and_then(|p| p.repository.as_ref())
                .and_then(ProjectRepository::prompt_link_target)
        } else {
            None
        };
        self.save_draft();
        self.remember_panels();
        if self.settings.is_some() {
            self.dismiss_settings(window, cx);
        }
        self.sidebar_drawer = false;
        let add_from_draft =
            matches!(action, Some(Act::HostClone(_))) && self.current().is_some_and(|t| t.unsent);
        if matches!(
            action,
            Some(Act::ChangeHost(..) | Act::Retarget(..) | Act::HostProject(..))
        ) {
            // Park the previous composer before activation. No text field or
            // submit target from an earlier thread can receive Enter while
            // the new host is still creating its draft.
            view.update(cx, |other, cx| other.open_home(false, window, cx));
            if view.read(cx).selected.is_some() {
                return;
            }
        }
        Self::activate_host(&view, window, cx);
        // Destination menus may consult the source session while rendering.
        // Release the source entity's update borrow before opening them.
        window.defer(cx, move |window, cx| {
            view.update(cx, |other, cx| {
                if !other.loaded || !other.is_foreground(cx) {
                    return;
                }
                match action {
                    Some(Act::HostThread(_, thread)) => other.act(Act::Open(thread), window, cx),
                    Some(
                        Act::ChangeHost(_, project)
                        | Act::Retarget(_, project)
                        | Act::HostProject(_, project),
                    ) => {
                        if initial.is_some() {
                            other.create_draft(project, None, initial);
                        } else {
                            other.new_thread(project, window, cx);
                        }
                        if attachments {
                            other.temporary_notice(
                                "Files remain attached on the original machine.".into(),
                                cx,
                            );
                        }
                    }
                    Some(Act::HostAdd(_) | Act::HostClone(_)) => {
                        if let Some(url) = candidate.filter(|_| add_from_draft) {
                            let url = if url.contains("://") {
                                url
                            } else {
                                format!("https://github.com/{url}.git")
                            };
                            other.clone_destination(url, false, window, cx);
                        } else {
                            other.act(Act::Menu(Menu::AddProject), window, cx);
                        }
                    }
                    _ if other.selected.is_none() && other.writable_host() => {
                        other.new_thread(other.writable_home_project(), window, cx);
                    }
                    _ => other.focus_composer(window, cx),
                }
                cx.notify();
            })
        });
    }

    // Only retire a plain-text draft after its destination has acknowledged
    // the exact text. ReplaceUnsent checks the original revision on the server.
    pub(in crate::ui) fn finish_host_transfer(
        &self,
        moved: DraftTransfer,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(source) = self.other_host(moved.source, cx) else {
            return;
        };
        source.update(cx, |old, cx| {
            let id = moved.original;
            if old.is_foreground(cx)
                || old.drafts.contains_key(&id)
                || old.consoles.iter().any(|c| c.thread == id)
                || !old.state.threads.iter().any(|t| {
                    t.id == id
                        && t.unsent
                        && !t.running
                        && t.draft == moved.expected
                        && t.draft_files.is_empty()
                })
            {
                return;
            }
            old.discard_draft(id, w, cx);
        });
    }

    pub(super) fn activate_host(view: &Entity<Self>, window: &mut Window, cx: &mut App) {
        cx.global_mut::<Routes>().foreground = view.clone();
        view.update(cx, |other, cx| {
            other.window_title.clear();
            other.device_theme.apply(&mut other.state.options, window);
            Theme::change(
                if other.state.options.light {
                    ThemeMode::Light
                } else {
                    ThemeMode::Dark
                },
                Some(window),
                cx,
            );
            other.sync_ui_scale(window, cx);
            other.focus_composer(window, cx);
            cx.notify();
        });
        cx.refresh_windows();
    }

    pub(super) fn needs_attention(&self, cx: &App) -> bool {
        !self.drafts.is_empty()
            || self.after_new.is_some()
            || !self.submissions.is_empty()
            || !self.uncertain.is_empty()
            || !self.rewinding.is_empty()
            || self.unsaved_queue(cx).is_some()
            || self.docs.values().any(|d| d.dirty(cx) || d.reviewing(cx))
            || self.unfinished_diff(cx)
            || self.workflows.as_ref().is_some_and(|p| p.dirty(cx))
            || self.disconnected && self.attachments.values().any(|a| !a.is_empty())
    }

    pub(in crate::ui) fn desktop_running_agents(&self, cx: &App) -> bool {
        cx.global::<Routes>().open.iter().any(|route| {
            if matches!(route.endpoint, Some(Endpoint::Direct(_))) {
                return false;
            }
            let view = if route.workspace.entity_id() == self.host_id {
                self
            } else {
                route.workspace.read(cx)
            };
            !view.disconnected && view.state.threads.iter().any(|t| t.running)
        })
    }

    pub(in crate::ui) fn desktop_ready_to_close(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let routes = cx.global::<Routes>();
        let other = routes
            .open
            .iter()
            .filter(|r| r.workspace.entity_id() != self.host_id)
            .find(|r| r.workspace.read(cx).needs_attention(cx))
            .map(|r| r.workspace.clone());
        if let Some(view) = other {
            self.save_draft();
            if self.needs_attention(cx) {
                self.temporary_notice(
                    "Finish saving your work on this machine before checking the other environment.".into(),
                    cx,
                );
                return false;
            }
            Self::activate_host(&view, w, cx);
            view.update(cx, |v, cx| {
                v.temporary_notice(
                    format!(
                        "Check pending work on {} before quitting.",
                        v.desktop_host_name(cx)
                    ),
                    cx,
                );
            });
            return false;
        }
        true
    }
}
