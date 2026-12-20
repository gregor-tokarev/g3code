//! One native window hosts all environment sessions. Each session owns its
//! transport, pending request IDs, drafts and editors for its entire lifetime.
use super::*;

pub(in crate::ui) struct Desktop {
    #[cfg(not(target_os = "macos"))]
    menu_bar: Entity<kit::component::menu::AppMenuBar>,
}

struct ChromeCarry {
    sidebar: bool,
    sidebar_width: f32,
    window_title: String,
    row_scroll: Point<Pixels>,
    project_keys: Vec<Option<(String, String)>>,
}

impl Render for Desktop {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let workspace = Self::foreground(cx);
        #[cfg(target_os = "macos")]
        return workspace;
        #[cfg(not(target_os = "macos"))]
        {
            let view = workspace.read(cx);
            let bar = row()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .h(app_menu::height())
                .px(px(8.))
                .pt(px(4.))
                .bg(view.bg())
                .border_b_1()
                .border_color(view.edge())
                .text_color(view.fg())
                .child(self.menu_bar.clone());
            div().relative().size_full().child(workspace).child(bar)
        }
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
        if let Some(fg) = cx.try_global::<Routes>().map(|r| r.foreground.clone()) {
            fg.update(cx, |_, cx| cx.notify());
        }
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
        cx.set_global(ThreadDefaults::load(&root));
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
        cx.observe_global::<Routes>(|_, cx| cx.notify()).detach();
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
                #[cfg(not(target_os = "macos"))]
                if w.context_stack().iter().any(|c| c.contains("AppMenuBar")) {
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
        Self {
            #[cfg(not(target_os = "macos"))]
            menu_bar: kit::component::menu::AppMenuBar::new(cx),
        }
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
        let raw_text = self.composer.read(cx).value().to_string();
        let has_text = !raw_text.trim().is_empty();
        let draft_move = matches!(action, Some(Act::ChangeHost(..) | Act::Retarget(..)));
        let copy = draft_move && has_text;
        let attachments = self
            .selected
            .is_some_and(|id| self.attachments.get(&id).is_some_and(|v| !v.is_empty()));
        let pending_request = match &action {
            Some(
                Act::ChangeHost(_, project)
                | Act::Retarget(_, project)
                | Act::HostProject(_, project),
            ) => Some(PendingSwitchRequest::Draft {
                project: *project,
                text: copy.then(|| raw_text.clone()),
                attachments,
            }),
            None => Some(PendingSwitchRequest::Open),
            _ => None,
        };
        let superseded_pending = {
            let pending = cx.global::<Routes>().pending_switch.as_ref();
            if let Some(pending) = pending
                && pending.source == self.host_id
                && pending.target == id
            {
                if pending_request.as_ref() == Some(&pending.request) {
                    return;
                }
                Some(pending.thread)
            } else {
                None
            }
        };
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
            || other.pending.is_some_and(|p| Some(p) != superseded_pending)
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
        if draft_move && !has_text && !raw_text.is_empty() {
            self.composer
                .update(cx, |input, cx| input.set_value("", window, cx));
            self.sync_composer_text_state(cx);
            self.edited_draft(cx);
            self.save_draft();
        }
        let mut initial = copy.then(|| {
            let source = self
                .current()
                .filter(|t| t.unsent && !attachments)
                .map(|t| (self.host_id, t.id));
            InitialDraft {
                pull: None,
                text: raw_text,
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
        if copy || !draft_move {
            self.save_draft();
        }
        self.remember_panels();
        if self.settings.is_some() {
            self.dismiss_settings(window, cx);
        }
        self.sidebar_drawer = false;
        let add_from_draft =
            matches!(action, Some(Act::HostClone(_))) && self.current().is_some_and(|t| t.unsent);

        match action {
            Some(Act::HostThread(_, thread)) => {
                let opened = view.update(cx, |other, cx| {
                    other.settings = None;
                    other.select(thread, true, window, cx);
                    other.selected == Some(thread)
                });
                if opened {
                    self.activate_other(&view, window, cx);
                }
            }
            Some(
                Act::ChangeHost(_, project)
                | Act::Retarget(_, project)
                | Act::HostProject(_, project),
            ) => {
                if let Some(draft_id) = view.read(cx).reusable_draft(project, cx) {
                    let opened = view.update(cx, |other, cx| {
                        other.open_reusable_draft(
                            project,
                            draft_id,
                            initial.take(),
                            attachments,
                            window,
                            cx,
                        )
                    });
                    if opened {
                        self.activate_other(&view, window, cx);
                    }
                    return;
                }
                // Park focus off the outgoing composer before starting a remote
                // draft so Enter cannot submit on the old machine while the
                // destination creates its thread, without flashing empty home.
                self.focus.focus(window, cx);
                self.cancel_pending_host_switch(cx);
                let created = view.update(cx, |other, _| {
                    other.create_draft(project, None, initial.take())
                });
                if let Some(new_id) = created {
                    cx.global_mut::<Routes>().pending_switch = Some(PendingHostSwitch {
                        source: self.host_id,
                        target: view.entity_id(),
                        thread: new_id,
                        request: pending_request.unwrap_or(PendingSwitchRequest::Open),
                        attachments_notice: attachments,
                    });
                    cx.notify();
                } else {
                    self.toast = Some("Cannot contact the selected environment.".into());
                    self.focus_composer(window, cx);
                    cx.notify();
                }
            }
            Some(Act::HostAdd(_) | Act::HostClone(_)) => {
                self.activate_other(&view, window, cx);
                // Destination menus may consult the source session while rendering.
                // Release the source entity's update borrow before opening them.
                window.defer(cx, move |window, cx| {
                    view.update(cx, |other, cx| {
                        if !other.loaded || !other.is_foreground(cx) {
                            return;
                        }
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
                        cx.notify();
                    })
                });
            }
            _ => {
                let needs_draft = {
                    let other = view.read(cx);
                    other.selected.is_none() && other.writable_host()
                };
                if needs_draft {
                    let project = view.read(cx).writable_home_project();
                    if let Some(draft_id) = view.read(cx).reusable_draft(project, cx) {
                        let opened = view.update(cx, |other, cx| {
                            other.open_reusable_draft(project, draft_id, None, false, window, cx)
                        });
                        if opened {
                            self.activate_other(&view, window, cx);
                        }
                    } else {
                        self.focus.focus(window, cx);
                        self.cancel_pending_host_switch(cx);
                        let created =
                            view.update(cx, |other, _| other.create_draft(project, None, None));
                        if let Some(new_id) = created {
                            cx.global_mut::<Routes>().pending_switch = Some(PendingHostSwitch {
                                source: self.host_id,
                                target: view.entity_id(),
                                thread: new_id,
                                request: PendingSwitchRequest::Open,
                                attachments_notice: false,
                            });
                            cx.notify();
                        } else {
                            self.activate_other(&view, window, cx);
                        }
                    }
                } else {
                    self.activate_other(&view, window, cx);
                }
            }
        }
    }

    pub(in crate::ui) fn has_pending_host_switch(&self, cx: &App) -> bool {
        cx.global::<Routes>()
            .pending_switch
            .as_ref()
            .is_some_and(|pending| pending.source == self.host_id)
    }

    pub(in crate::ui) fn cancel_pending_host_switch(&self, cx: &mut App) {
        let Some(pending) = cx
            .global_mut::<Routes>()
            .pending_switch
            .take_if(|pending| pending.source == self.host_id)
        else {
            return;
        };
        if pending.target != self.host_id
            && let Some(target) = cx
                .global::<Routes>()
                .open
                .iter()
                .find(|r| r.workspace.entity_id() == pending.target)
                .map(|r| r.workspace.clone())
        {
            target.update(cx, |other, cx| {
                let cleared = other
                    .after_new
                    .take_if(|(id, _)| *id == pending.thread)
                    .is_some();
                other.pending.take_if(|id| *id == pending.thread);
                if cleared {
                    other.refresh_foreground(cx);
                }
            });
        }
    }

    pub(in crate::ui) fn complete_pending_host_switch(
        &mut self,
        id: Id,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let matched = cx
            .global::<Routes>()
            .pending_switch
            .as_ref()
            .is_some_and(|pending| pending.target == self.host_id && pending.thread == id);
        if !matched {
            return;
        }
        let Some(pending) = cx.global_mut::<Routes>().pending_switch.take() else {
            return;
        };
        if !self.loaded || self.disconnected || self.selected != Some(id) {
            return;
        }
        self.settings = None;
        if pending.attachments_notice {
            self.temporary_notice(
                "Files remain attached on the original machine.".into(),
                cx,
            );
        }
        self.activate_self(window, cx);
    }

    pub(in crate::ui) fn fail_pending_host_switch(
        &self,
        thread: Option<Id>,
        reason: String,
        window: &mut Window,
        cx: &mut App,
    ) {
        let matched = cx
            .global::<Routes>()
            .pending_switch
            .as_ref()
            .is_some_and(|pending| {
                pending.target == self.host_id
                    && thread.is_none_or(|id| pending.thread == id)
            });
        if !matched {
            return;
        }
        let Some(pending) = cx.global_mut::<Routes>().pending_switch.take() else {
            return;
        };
        if let Some(source) = cx
            .global::<Routes>()
            .open
            .iter()
            .find(|r| r.workspace.entity_id() == pending.source)
            .map(|r| r.workspace.clone())
        {
            source.update(cx, |ws, cx| {
                if ws.is_foreground(cx) {
                    ws.toast = Some(reason);
                    ws.focus_composer(window, cx);
                    cx.notify();
                }
            });
        }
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
            old.retire_transferred_draft(moved.original, moved.expected, w, cx);
        });
    }

    pub(in crate::ui) fn retire_transferred_draft(
        &mut self,
        id: Id,
        expected: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if (self.is_foreground(cx) && self.selected == Some(id))
            || self.submissions.values().any(|send| send.0 == id)
            || self.rewinding.values().any(|thread| *thread == id)
        {
            return;
        }
        if let Some(local) = self.drafts.get(&id) {
            if local.text != expected {
                return;
            }
            if local.saving.is_some() {
                // Source host's own save is still in flight; defer retirement
                // until that save finishes so we never orphan a duplicate draft.
                self.retire_drafts.insert(id, expected);
                self.refresh_foreground(cx);
                return;
            }
            self.drafts.remove(&id);
        }
        let Some((revision, draft_matches)) = self
            .state
            .threads
            .iter()
            .find(|t| t.id == id && t.unsent && !t.running && t.draft_files.is_empty())
            .map(|t| (t.revision, t.draft == expected))
        else {
            return;
        };
        if self.selected == Some(id) && self.composer.read(cx).value() == expected.as_str() {
            self.composer
                .update(cx, |input, cx| input.set_value("", window, cx));
            self.sync_composer_text_state(cx);
            self.selected_draft_preview = None;
        }
        if draft_matches {
            let edit = Edit::ReplaceUnsent {
                revision,
                text: String::new(),
                files: Vec::new(),
            };
            if let Ok(serial) = self.client.send(Request::Edit(id, edit)) {
                self.retiring_drafts.insert(serial, id);
            }
        }
        self.refresh_foreground(cx);
    }

    pub(in crate::ui) fn has_transfer_source(&self, host: EntityId, thread: Id) -> bool {
        self.transfers
            .values()
            .any(|t| t.source == host && t.original == thread)
            || self.after_new.as_ref().is_some_and(|(_, initial)| {
                initial.source == Some((host, thread))
            })
    }

    fn leave_foreground(&mut self, window: &mut Window) -> ChromeCarry {
        if let Some(pane) = self.sidebar_pane.as_ref() {
            pane.mark_unmounted();
        }
        if let Some((pane, _)) = self.timeline_pane.borrow().as_ref() {
            pane.mark_unmounted();
        }
        self.backdrop.clear_all(window);
        self.menu = None;
        self.flyout = None;
        self.hint = None;
        self.thread_hint.clear();
        self.sidebar_drawer = false;
        let project_keys = self
            .project_filter
            .iter()
            .filter_map(|id| {
                if id.is_nil() {
                    Some(None)
                } else {
                    self.state
                        .projects
                        .iter()
                        .find(|p| p.id == *id)
                        .and_then(|p| self.project_group_key(p))
                        .map(|(k, rel)| Some((k.to_owned(), rel.to_owned())))
                }
            })
            .collect();
        ChromeCarry {
            sidebar: self.sidebar,
            sidebar_width: self.sidebar_width,
            window_title: self.window_title.clone(),
            row_scroll: self.area_focus.row_scroll.offset(),
            project_keys,
        }
    }

    fn enter_foreground(
        &mut self,
        carry: Option<ChromeCarry>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(carry) = carry {
            self.sidebar = carry.sidebar;
            self.sidebar_width = carry.sidebar_width;
            self.window_title = carry.window_title;
            self.area_focus.row_scroll.set_offset(carry.row_scroll);
            if carry.project_keys.is_empty() {
                self.project_filter.clear();
            } else {
                let mut mapped = Vec::new();
                for entry in carry.project_keys {
                    match entry {
                        None => {
                            if self.has_scratch_project() && !mapped.contains(&Id::nil()) {
                                mapped.push(Id::nil());
                            }
                        }
                        Some((key, rel)) => {
                            if let Some(p) = self.state.projects.iter().find(|p| {
                                self.project_group_key(p) == Some((key.as_str(), rel.as_str()))
                                    && !self.project_archived(p.id)
                            }) {
                                let group = self.project_group_id(p.id);
                                if !mapped.contains(&group) {
                                    mapped.push(group);
                                }
                            }
                        }
                    }
                }
                self.project_filter = mapped;
            }
        }
        self.refresh_selected_draft(None, cx);
        self.device_theme.apply(&mut self.state.options, window);
        let mode = if self.state.options.light {
            ThemeMode::Light
        } else {
            ThemeMode::Dark
        };
        if Theme::global(cx).mode != mode {
            Theme::change(mode, Some(window), cx);
        }
        self.sync_ui_scale(window, cx);
        if self.selected.is_some() {
            self.focus_composer(window, cx);
        } else {
            self.focus.focus(window, cx);
        }
        cx.notify();
    }

    pub(super) fn activate_other(
        &mut self,
        view: &Entity<Self>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.cancel_pending_host_switch(cx);
        cx.global_mut::<Routes>().pending_switch = None;
        let carry = self
            .is_foreground(cx)
            .then(|| self.leave_foreground(window));
        cx.global_mut::<Routes>().foreground = view.clone();
        view.update(cx, |other, cx| other.enter_foreground(carry, window, cx));
    }

    fn activate_self(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let prev = cx.global::<Routes>().foreground.clone();
        if prev.entity_id() == self.host_id {
            return;
        }
        let carry = prev.update(cx, |old, _| old.leave_foreground(window));
        cx.global_mut::<Routes>().foreground = cx.entity();
        self.enter_foreground(Some(carry), window, cx);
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
            self.activate_other(&view, w, cx);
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
