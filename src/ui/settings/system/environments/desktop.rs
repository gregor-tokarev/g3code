//! One native window hosts all environment sessions. Each session owns its
//! transport, pending request IDs, drafts and editors for its entire lifetime.
use super::*;
use crate::ui::model_history::DraftRoute;

enum RoutePreparation {
    Playbooks(PathBuf, PathBuf),
    LinkedPrompt(InitialDraft),
}

pub(in crate::ui) struct Desktop {
    #[cfg(not(target_os = "macos"))]
    menu_bar: Entity<kit::component::menu::AppMenuBar>,
}

struct ChromeCarry {
    navigation: crate::ui::navigation::History,
    sidebar: bool,
    sidebar_width: f32,
    window_title: String,
    row_scroll: Point<Pixels>,
    project_filter: Vec<Id>,
    search: thread_search::SearchCarry,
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

    pub(in crate::ui) fn thread_window(
        handle: AnyWindowHandle,
        cx: &App,
    ) -> Option<Entity<Workspace>> {
        cx.global::<Routes>()
            .open
            .iter()
            .find_map(|r| r.workspace.read(cx).popouts.workspace(handle))
    }

    #[cfg(target_os = "macos")]
    fn cycle_thread_window(
        main: AnyWindowHandle,
        current: AnyWindowHandle,
        reverse: bool,
        cx: &mut App,
    ) {
        // Use creation order across environments. A focus change must not
        // reorder the list, and transient menus aren't chat windows.
        let mut windows = vec![(0, main)];
        for route in &cx.global::<Routes>().open {
            windows.extend(route.workspace.read(cx).popouts.handles());
        }
        if windows.len() < 2 {
            return;
        }
        windows.sort_unstable_by_key(|(order, _)| *order);
        let Some(i) = windows.iter().position(|(_, handle)| *handle == current) else {
            return;
        };
        let offset = if reverse { windows.len() - 1 } else { 1 };
        let next = windows[(i + offset) % windows.len()].1;
        cx.defer(move |cx| {
            let _ = next.update(cx, |_, window, _| window.activate_window());
        });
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
                this.open_thread_reference(
                    ThreadReference {
                        thread: id,
                        environment: None,
                    },
                    window,
                    cx,
                );
            }
        });
    }

    pub(in crate::ui) fn notify_foreground(cx: &mut App) {
        // A click can request a redraw while the foreground workspace is
        // already being edited. Don't borrow it a second time.
        if let Some(routes) = cx.try_global::<Routes>() {
            cx.notify(routes.foreground.entity_id());
        }
    }

    pub(in crate::ui) fn sidebar_membership_changed(connections_changed: bool, cx: &mut App) {
        // A snapshot can arrive while constructing a workspace or while a
        // peer is updating. Read all owners only after that update completes.
        cx.defer(move |cx| {
            let Some(routes) = cx.try_global::<Routes>() else {
                return;
            };
            let active = routes.foreground.clone();
            active.update(cx, |this, cx| {
                if !this.loaded || this.client.chooser {
                    return;
                }
                this.update_connected_projects(cx);
                if connections_changed {
                    this.refresh_thread_search(cx);
                    if this
                        .completion
                        .as_ref()
                        .is_some_and(|menu| menu.prefix == '@')
                    {
                        this.suggest(false, cx);
                    }
                    if matches!(this.menu, Some(Menu::Palette | Menu::PaletteThread(..))) {
                        let query = this.query.read(cx).value();
                        this.palette_search.changed(&query, cx);
                    }
                }
                cx.notify();
            });
        });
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
        cx.set_global(sidebar::device::DeviceSidebar::load(&root));
        broadcast::init(cx);
        cx.set_global(sidebar::undo::UndoHistory::default());
        let chooser = client.chooser;
        let endpoint = client.endpoint.clone();
        let first = cx.new(|cx| Workspace::new(client, true, path, None, window, cx));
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
            .filter(|r| r.automatic() && Some(&r.endpoint) != endpoint.as_ref())
            .map(|r| r.endpoint.clone())
            .collect();
        cx.set_global(routes);
        App::on_app_quit(cx, |cx| cx.global::<Routes>().release_temporary_access(cx)).detach();
        cx.observe_global::<Routes>(|_, cx| cx.notify()).detach();
        let handle = window.window_handle();
        app_menu::bind_window(handle, cx);
        window.on_window_should_close(cx, move |w, cx| {
            cx.global::<Routes>()
                .foreground
                .clone()
                .update(cx, |view, cx| view.can_close(w, cx))
        });
        cx.intercept_keystrokes(move |event, w, cx| {
            let target = if w.window_handle() == handle {
                Some(Self::foreground(cx))
            } else {
                Self::thread_window(w.window_handle(), cx)
            };
            if let Some(foreground) = target {
                #[cfg(target_os = "macos")]
                if event.keystroke.modifiers.platform
                    && matches!(event.keystroke.key.as_str(), "`" | "~")
                {
                    let chord = shortcuts::chord(&event.keystroke);
                    let view = foreground.read(cx);
                    if matches!(chord.as_str(), "Mod+`" | "Mod+Shift+`")
                        && view.recording.is_none()
                        && view.bound_command(&chord, w, cx).is_none()
                    {
                        cx.stop_propagation();
                        w.prevent_default();
                        Self::cycle_thread_window(
                            handle,
                            w.window_handle(),
                            chord == "Mod+Shift+`",
                            cx,
                        );
                        return;
                    }
                }
                if foreground.read(cx).can_skip_key_intercept(event, w, cx) {
                    return;
                }
                if app_menu::focused(w) {
                    return;
                }
                foreground.update(cx, |view, cx| view.key(event, w, cx));
            }
        })
        .detach();
        // Restore SSH and explicitly remembered desktops independently of
        // Settings. The one-use invitation is never stored or replayed here.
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
        let Some(saved) = routes
            .saved
            .iter()
            .find(|r| r.endpoint == target && r.automatic())
        else {
            return;
        };
        let receipt = saved.receipt;
        if routes.connecting.contains(&target)
            || routes
                .open
                .iter()
                .any(|r| r.endpoint.as_ref() == Some(&target))
        {
            return;
        }
        routes.connecting.push(target.clone());
        let base = routes.path.parent().unwrap_or(Path::new(".")).to_path_buf();
        let task = tokio::spawn(Client::restore_environment(
            base,
            target.clone(),
            receipt,
            None,
        ));
        cx.spawn_in(window, async move |desktop, cx| {
            let result = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = desktop.update_in(cx, |_, w, cx| {
                let routes = cx.global_mut::<Routes>();
                routes.connecting.retain(|e| e != &target);
                if !routes
                    .saved
                    .iter()
                    .any(|r| r.endpoint == target && r.automatic() && r.receipt == receipt)
                    || routes
                        .open
                        .iter()
                        .any(|r| r.endpoint.as_ref() == Some(&target))
                {
                    return;
                }
                match result {
                    Ok(client) => {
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
        let workspace = cx.new(|cx| Workspace::new(client, false, None, None, w, cx));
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
        self.popout.is_some() || cx.global::<Routes>().foreground.entity_id() == self.host_id
    }

    pub(in crate::ui) fn refresh_foreground(&self, cx: &mut App) {
        Desktop::notify_foreground(cx);
    }

    pub(in crate::ui) fn desktop_host_name(&self, cx: &App) -> String {
        cx.global::<Routes>()
            .saved
            .iter()
            .find(|r| Some(&r.endpoint) == self.client.endpoint.as_ref())
            .filter(|r| {
                !self.loaded
                    || r.custom_name.unwrap_or_else(|| {
                        r.name != self.state.machine && r.name != r.endpoint.label()
                    })
            })
            .map(|r| r.name.clone())
            .unwrap_or_else(|| self.machine().to_owned())
    }

    pub(in crate::ui) fn connected_host(&self) -> bool {
        self.loaded && !self.disconnected && !self.client.chooser
    }

    pub(in crate::ui) fn has_scope(&self, scope: Scope) -> bool {
        self.state
            .client_scopes
            .as_ref()
            .is_none_or(|s| s.contains(&scope))
    }

    pub(in crate::ui) fn can_operate_threads(&self) -> bool {
        self.has_scope(Scope::Operate)
    }

    pub(in crate::ui) fn writable_host(&self) -> bool {
        self.connected_host() && self.can_operate_threads()
    }

    pub(in crate::ui) fn other_hosts<'a>(&self, cx: &'a App) -> Vec<(EntityId, &'a Self)> {
        if self.popout.is_some() {
            return Vec::new();
        }
        cx.global::<Routes>()
            .open
            .iter()
            .filter(|r| r.workspace.entity_id() != self.host_id)
            .filter_map(|r| {
                let other = r.workspace.read(cx);
                other.connected_host().then_some((other.host_id, other))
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
                    && r.workspace.read(cx).connected_host()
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
                Act::BalanceDraft(false)
            } else if thread.project.is_none() {
                Act::ChangeHost(id, None)
            } else if let Some(p) = view.state.projects.iter().find(|p| {
                key.is_some() && view.project_group_key(p) == key && !view.project_archived(p.id)
            }) {
                Act::ChangeHost(id, Some(view.project_group_id(p.id)))
            } else if view.can_open_projects() {
                name = format!("Add project to {name}…");
                Act::HostClone(id)
            } else {
                continue;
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
                pinned: view.desktop_pinned(cx),
            });
        }
        hosts.sort_by_key(|h| !h.pinned);
        // Keep the manual override reachable if the last peer goes away
        // while a draft is waiting for a load-balancing decision.
        let auto =
            self.device_sidebar.load_balancing() && self.model_history.route(thread.id).is_some();
        if (hosts.len() < 2 && !auto) || !hosts.iter().any(|h| h.current) {
            hosts.clear();
        } else if auto
            || self.device_sidebar.load_balancing()
                && thread.project.is_some()
                && thread.group.is_none()
                && hosts
                    .iter()
                    .any(|h| matches!(h.action, Act::ChangeHost(_, Some(_))))
        {
            if auto {
                for host in &mut hosts {
                    host.current = false;
                }
            }
            hosts.insert(
                0,
                DraftHost {
                    name: "Auto balance".into(),
                    glyph: "scale",
                    current: auto,
                    action: Act::BalanceDraft(true),
                    pinned: false,
                },
            );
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
        self.switch_draft_route(id, action, None, window, cx);
    }

    pub(super) fn switch_draft_route(
        &mut self,
        id: EntityId,
        action: Option<Act>,
        routing: Option<DraftRoute>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(action, Some(Act::ChangeHost(..) | Act::Retarget(..)))
            && let Some(original) = self
                .current()
                .and_then(|t| self.triage_playbook(t, cx))
                .cloned()
        {
            self.prepare_triage_on(Some(id), window, cx, move |ws, playbook, w, cx| {
                if ws.current().and_then(|t| ws.triage_playbook(t, cx)) != Some(&original) {
                    ws.toast = Some("The playbook changed. Choose a machine again.".into());
                    return;
                }
                // Re-read the draft after preparation so edits made while
                // waiting stay in the description.
                ws.switch_prepared_route(
                    id,
                    action,
                    routing,
                    Some(RoutePreparation::Playbooks(original, playbook)),
                    w,
                    cx,
                );
            });
            return;
        }
        self.switch_prepared_route(id, action, routing, None, window, cx);
    }

    pub(in crate::ui) fn switch_to_link_draft(
        &mut self,
        id: EntityId,
        project: Option<Id>,
        draft: InitialDraft,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.switch_prepared_route(
            id,
            Some(Act::HostProject(id, project)),
            None,
            Some(RoutePreparation::LinkedPrompt(draft)),
            window,
            cx,
        );
    }

    fn switch_prepared_route(
        &mut self,
        id: EntityId,
        action: Option<Act>,
        routing: Option<DraftRoute>,
        preparation: Option<RoutePreparation>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (playbooks, linked_prompt) = match preparation {
            Some(RoutePreparation::Playbooks(original, playbook)) => {
                (Some((original, playbook)), None)
            }
            Some(RoutePreparation::LinkedPrompt(draft)) => (None, Some(draft)),
            None => (None, None),
        };
        let raw_text = self.composer.read(cx).value().to_string();
        let has_text = !raw_text.trim().is_empty();
        let draft_move = matches!(action, Some(Act::ChangeHost(..) | Act::Retarget(..)));
        if draft_move && self.has_multiple_models() {
            self.toast = Some(
                "Choose one model before moving this draft, then select models on the destination."
                    .into(),
            );
            return;
        }
        if draft_move
            && self
                .selected
                .is_some_and(|id| self.waiting_for_attachments(id, cx))
        {
            return;
        }
        let copy = draft_move && has_text;
        let files = self
            .selected
            .and_then(|id| self.attachments.get(&id))
            .map_or(&[][..], Vec::as_slice);
        let left_behind = draft_move
            && files.iter().any(|path| {
                playbooks
                    .as_ref()
                    .is_none_or(|(original, _)| original != path)
            });
        // File markers are serialized as absolute paths. Keep just their
        // visible names when crossing hosts. Never interpret a local thread
        // or context marker as a binding on the destination.
        let (text, changed) = if copy && let Some(thread) = self.current() {
            let labels = |part: &str| self.prompt_chip_labels(thread, files, part);
            if let Some((from, to)) = &playbooks {
                let marker = composer::reference::mention(from);
                let parts = raw_text.split(&marker).map(labels).collect::<Vec<_>>();
                let changed = parts.join(&marker) != raw_text;
                (parts.join(&composer::reference::mention(to)), changed)
            } else {
                let text = labels(&raw_text);
                let changed = text != raw_text;
                (text, changed)
            }
        } else {
            (String::new(), false)
        };
        let attachments = left_behind
            || changed
            || draft_move
                && self
                    .selected
                    .is_some_and(|thread| self.replies.contains_key(&thread));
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
        if !other.connected_host()
            || (!other.can_operate_threads()
                && !matches!(
                    action,
                    None | Some(Act::HostThread(..) | Act::HostMatch(..) | Act::HostProject(..))
                ))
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
        let target = match &action {
            Some(Act::HostThread(_, id)) => Some(*id),
            Some(Act::HostMatch(_, hit)) => Some(hit.thread),
            _ => None,
        };
        if let Some(t) = target
            && !other
                .state
                .threads
                .iter()
                .any(|v| v.id == t && v.section != Section::Archived)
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
        let mut initial = linked_prompt.or_else(|| {
            copy.then(|| {
                let source = self
                    .current()
                    .filter(|t| t.unsent && !attachments)
                    .map(|t| {
                        (
                            self.host_id,
                            t.id,
                            DraftContents {
                                text: raw_text,
                                playbook: playbooks.as_ref().map(|(from, _)| from.clone()),
                            },
                        )
                    });
                InitialDraft {
                    text,
                    playbook: playbooks.map(|(_, to)| to),
                    source,
                    ..Default::default()
                }
            })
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
            Some(Act::Group(GroupAction::New(_, project, group))) => {
                self.focus.focus(window, cx);
                self.cancel_pending_host_switch(cx);
                let created = view.update(cx, |other, _| other.create_group_draft(project, group));
                if let Some(thread) = created {
                    cx.global_mut::<Routes>().pending_switch = Some(PendingHostSwitch {
                        source: self.host_id,
                        target: view.entity_id(),
                        thread,
                        request: PendingSwitchRequest::Open,
                        attachments_notice: false,
                    });
                    cx.notify();
                } else {
                    self.toast = Some("Cannot create a group draft on this machine.".into());
                    self.focus_composer(window, cx);
                }
            }
            Some(open @ (Act::HostThread(..) | Act::HostMatch(..))) => {
                let Some(thread) = target else { return };
                if matches!(open, Act::HostThread(..)) && view.read(cx).popouts.contains(thread) {
                    view.update(cx, |other, cx| other.popouts.reveal(thread, cx));
                    return;
                }
                let opened = view.update(cx, |other, cx| {
                    other.settings = None;
                    other.select(thread, true, window, cx);
                    other.selected == Some(thread)
                });
                if opened {
                    self.activate_other(&view, window, cx);
                    if let Act::HostMatch(_, hit) = open {
                        view.update(cx, |other, cx| {
                            other.open_message_match(thread, hit.message, hit.query, window, cx)
                        });
                    }
                }
            }
            Some(
                Act::ChangeHost(_, project)
                | Act::Retarget(_, project)
                | Act::HostProject(_, project),
            ) => {
                if let Some(draft_id) = view.read(cx).reusable_draft(project, cx) {
                    let opened = view.update(cx, |other, cx| {
                        let opened = other.open_reusable_draft(
                            project,
                            draft_id,
                            initial.take(),
                            attachments,
                            window,
                            cx,
                        );
                        if opened {
                            other.model_history.set_route(draft_id, routing);
                        }
                        opened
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
                    let draft = other.create_draft(project, None, initial.take())?;
                    other.model_history.set_route(draft, routing);
                    Some(draft)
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
            Some(Act::ProjectSettings(project)) => {
                self.activate_other(&view, window, cx);
                window.defer(cx, move |window, cx| {
                    view.update(cx, |other, cx| {
                        if other.loaded && other.is_foreground(cx) {
                            other.act(Act::ProjectSettings(project), window, cx);
                        }
                    });
                });
            }
            Some(Act::HostClone(_)) => {
                self.activate_other(&view, window, cx);
                // Destination menus may consult the source session while rendering.
                // Release the source entity's update borrow before opening them.
                window.defer(cx, move |window, cx| {
                    view.update(cx, |other, cx| {
                        if !other.loaded || !other.is_foreground(cx) {
                            return;
                        }
                        if let Some(url) =
                            candidate.filter(|_| add_from_draft && other.can_create_projects())
                        {
                            let url = if url.contains("://") {
                                url
                            } else {
                                format!("https://github.com/{url}.git")
                            };
                            other.clone_destination(url, false, window, cx);
                        } else {
                            other.show_menu(Menu::AddProject, window, cx);
                        }
                        cx.notify();
                    })
                });
            }
            _ => {
                let needs_draft = {
                    let other = view.read(cx);
                    other.selected.is_none()
                        && other.connected_host()
                        && (other.can_operate_threads()
                            || other.home_project().is_some()
                            || other.state.scratch_workspace_root.is_some())
                };
                if needs_draft {
                    let project = view.read(cx).draft_home_project();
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
                other.model_history.set_route(pending.thread, None);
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
                "The original draft keeps its local context. Only text was copied.".into(),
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
                pending.target == self.host_id && thread.is_none_or(|id| pending.thread == id)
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

    // Retire a draft only after the destination acknowledges the exact
    // text and any regenerated playbook. Check the source revision, too.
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
            old.retire_transferred_draft(moved.original, moved.previous, w, cx);
        });
    }

    pub(in crate::ui) fn retire_transferred_draft(
        &mut self,
        id: Id,
        expected: DraftContents,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if (self.is_foreground(cx) && self.selected == Some(id))
            || self.submissions.values().any(|send| send.0 == id)
            || self.rewinding.values().any(|thread| *thread == id)
            || self
                .attachments
                .get(&id)
                .is_some_and(|files| files != expected.playbook.as_slice())
        {
            return;
        }
        if let Some(local) = self.drafts.get(&id) {
            if local.text != expected.text {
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
        let Some(revision) = self
            .state
            .threads
            .iter()
            .find(|t| t.id == id && t.unsent && !t.running && expected.matches(t))
            .map(|t| t.revision)
        else {
            return;
        };
        let edit = Edit::ReplaceUnsent {
            revision,
            text: String::new(),
            files: Vec::new(),
        };
        let Ok(serial) = self.client.send(Request::Edit(id, edit)) else {
            return;
        };
        self.retiring_drafts.insert(serial, id);
        self.attachments.remove(&id);
        if self.selected == Some(id) && self.composer.read(cx).value() == expected.text.as_str() {
            self.composer
                .update(cx, |input, cx| input.set_value("", window, cx));
            self.sync_composer_text_state(cx);
            self.selected_draft_preview = None;
        }
        self.refresh_foreground(cx);
    }

    pub(in crate::ui) fn has_transfer_source(&self, host: EntityId, thread: Id) -> bool {
        self.transfers
            .values()
            .any(|t| t.source == host && t.original == thread)
            || self.after_new.as_ref().is_some_and(|(_, initial)| {
                initial
                    .source
                    .as_ref()
                    .is_some_and(|(h, t, _)| (*h, *t) == (host, thread))
            })
    }

    fn leave_foreground(&mut self, window: &mut Window) -> ChromeCarry {
        self.disconnect_delay = None;
        self.disconnect_available = false;
        if let Some(pane) = self.sidebar_pane.as_ref() {
            pane.mark_unmounted();
        }
        if let Some((pane, _)) = self.timeline_pane.borrow().as_ref() {
            pane.mark_unmounted();
        }
        self.backdrop.clear_all(window);
        self.menu = None;
        self.project_return = None;
        self.flyout = None;
        self.hint = None;
        self.thread_hint.clear();
        self.sidebar_drawer = false;
        ChromeCarry {
            navigation: self.take_window_history(),
            sidebar: self.sidebar,
            sidebar_width: self.sidebar_width,
            window_title: self.window_title.clone(),
            row_scroll: self.area_focus.row_scroll.offset(),
            project_filter: self.project_filter.clone(),
            search: self.thread_search.carry(),
        }
    }

    fn enter_foreground(
        &mut self,
        carry: Option<ChromeCarry>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.disconnected {
            self.start_disconnect_delay(cx);
        }
        if let Some(carry) = carry {
            self.navigation = carry.navigation;
            self.sidebar = carry.sidebar;
            self.sidebar_width = carry.sidebar_width;
            self.window_title = carry.window_title;
            self.area_focus.row_scroll.set_offset(carry.row_scroll);
            self.area_focus.row_reveal = Default::default();
            self.project_filter = carry.project_filter;
            self.thread_search.restore(carry.search, window, cx);
        }
        self.refresh_selected_draft(None, cx);
        self.device_theme.apply(&mut self.state.options, window);
        self.device_sidebar
            .apply(&self.environment_key, &mut self.state.options);
        self.normalize_project_filters();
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

    pub(in crate::ui) fn activate_other(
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
        view.update(cx, |other, cx| {
            if self.disconnected
                && !other.loaded
                && self.client.endpoint.is_some()
                && self.client.endpoint == other.client.endpoint
            {
                other.resume_thread = self.selected.map(|id| (self.state.environment_id, id));
            }
            other.enter_foreground(carry, window, cx);
        });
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

    pub(in crate::ui) fn needs_attention(&self, cx: &App) -> bool {
        self.popouts.needs_attention(cx)
            || !self.drafts.is_empty()
            || self.after_new.is_some()
            || !self.submissions.is_empty()
            || !self.uncertain.is_empty()
            || !self.rewinding.is_empty()
            || self.unsaved_queue(cx).is_some()
            || self.docs.values().any(|d| d.dirty(cx) || d.reviewing(cx))
            || self.unfinished_diff(cx)
            || self.workflows.as_ref().is_some_and(|p| p.dirty(cx))
            || self.disconnected && self.has_unconfirmed_files()
    }

    pub(in crate::ui) fn desktop_running_agents(&self, cx: &App) -> bool {
        if self.popout.is_some() {
            return false;
        }
        cx.global::<Routes>().open.iter().any(|route| {
            if matches!(route.endpoint, Some(Endpoint::Direct(_))) {
                return false;
            }
            let view = if route.workspace.entity_id() == self.host_id {
                self
            } else {
                route.workspace.read(cx)
            };
            !view.disconnected
                && (view
                    .client
                    .local
                    .as_ref()
                    .is_some_and(g3_server::Server::git_in_progress)
                    || view.state.threads.iter().any(|t| t.has_live_provider()))
        })
    }

    pub(in crate::ui) fn desktop_ready_to_close(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.popout.is_some() {
            return true;
        }
        if self.popouts.show_pending(cx) {
            self.toast =
                Some("Finish saving your work in the thread window before quitting.".into());
            cx.notify();
            return false;
        }
        let review_other_answers = !self.has_edited_answers(cx);
        let routes = cx.global::<Routes>();
        let other = routes
            .open
            .iter()
            .filter(|r| r.workspace.entity_id() != self.host_id)
            .find(|r| {
                let view = r.workspace.read(cx);
                view.needs_attention(cx) || review_other_answers && view.has_edited_answers(cx)
            })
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
