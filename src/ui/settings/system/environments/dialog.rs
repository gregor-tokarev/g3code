use super::*;
use kit::component::Sizable;
mod hosts;
pub(super) mod notice;

pub(super) enum Form {
    Peer(links::LinkForm),
    Add(Box<ConnectionForm>),
    Rename(Endpoint, Entity<InputState>),
    Forget(Endpoint),
    Local(bool),
}

pub(super) struct ConnectionForm {
    from_add_button: bool,
    ssh: bool,
    remote_tab: FocusHandle,
    remember_button: FocusHandle,
    remember: bool,
    ssh_tab: FocusHandle,
    panel: FocusHandle,
    submit: FocusHandle,
    close: FocusHandle,
    direct: Entity<InputState>,
    host: Entity<InputState>,
    hosts: hosts::Hosts,
    scroll: ScrollHandle,
    username: Entity<InputState>,
    port: Entity<InputState>,
    token: Entity<InputState>,
    pending: Option<Pending>,
}

struct Pending {
    id: uuid::Uuid,
    task: tokio::task::AbortHandle,
}

impl Drop for Pending {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl ConnectionForm {
    // T3 one-time pairing codes contain twelve alphanumeric characters.
    // Keep longer credentials, including server tokens and LAN links, hidden.
    fn mask_code(value: &str) -> bool {
        value.len() > 12 || !value.bytes().all(|b| b.is_ascii_alphanumeric())
    }

    fn mode(&self, ssh: bool) -> &FocusHandle {
        if ssh { &self.ssh_tab } else { &self.remote_tab }
    }

    fn advance(&self, reverse: bool, window: &mut Window, cx: &mut Context<Workspace>) {
        let scrollable = self.scroll.max_offset().y > px(0.);
        let mut stops = Vec::with_capacity(8);
        if scrollable {
            stops.push(self.panel.clone());
        }
        stops.extend([self.remote_tab.clone(), self.ssh_tab.clone()]);
        let fields = if self.ssh {
            vec![&self.host, &self.username, &self.port]
        } else {
            vec![&self.direct, &self.token]
        };
        let field_start = stops.len();
        if self.pending.is_none() {
            stops.extend(fields.iter().map(|f| f.read(cx).focus_handle(cx)));
            if !self.ssh {
                stops.push(self.remember_button.clone());
            }
            stops.push(self.submit.clone());
        }
        stops.push(self.close.clone());
        let n = stops.len();
        let index = stops.iter().position(|h| h.is_focused(window));
        let next = if reverse {
            (index.unwrap_or(0) + n - 1) % n
        } else {
            index.map_or(0, |i| (i + 1) % n)
        };
        let compact = window.viewport_size().width < px(640.);
        let target = &stops[next];
        if target == &self.submit || target == &self.remember_button {
            self.scroll.scroll_to_bottom();
        } else if next >= field_start && next + 1 < n {
            let index = next - field_start;
            // Host, user and port share one flex column in the scroll area.
            // Reveal the individual field even when that column exceeds the viewport.
            let row = if compact {
                index
            } else {
                usize::from(self.ssh && index > 0)
            };
            let height = if compact { 36. } else { 32. };
            self.reveal(1, 22. + row as f32 * (34. + height), height);
            fields[index].update(cx, |field, cx| {
                field.focus(window, cx);
                field.select_all(window, cx);
            });
            return;
        } else if target == &self.remote_tab || target == &self.ssh_tab {
            let top = if compact && target == &self.ssh_tab {
                108.
            } else {
                0.
            };
            self.reveal(0, top, if compact { 96. } else { 97. });
        }
        target.focus(window, cx);
    }

    fn reveal(&self, group: usize, top: f32, height: f32) {
        let Some(bounds) = self.scroll.bounds_for_item(group) else {
            return;
        };
        let view = self.scroll.bounds();
        let offset = self.scroll.offset().y;
        let start = bounds.top() + px(top) + offset;
        let end = start + px(height);
        let margin = px(24.).min(((view.size.height - px(height)) / 2.).max(px(0.)));
        // The top and bottom fades are scroll padding. A field entering
        // only that strip is still outside the visible part of the form.
        let delta = if start >= view.bottom() - margin || end <= view.top() + margin {
            view.center().y - (start + end) / 2.
        } else if end > view.bottom() - margin {
            view.bottom() - margin - end
        } else if start < view.top() + margin {
            view.top() + margin - start
        } else {
            return;
        };
        self.scroll.set_offset(point(
            px(0.),
            (offset + delta).clamp(-self.scroll.max_offset().y, px(0.)),
        ));
    }

    fn scroll_key(&self, key: &str, shift: bool, window: &Window) -> bool {
        if self.scroll.max_offset().y == px(0.) || self.close.is_focused(window) {
            return false;
        }
        let panel = self.panel.is_focused(window);
        let control = panel
            || self.remote_tab.is_focused(window)
            || self.ssh_tab.is_focused(window)
            || self.submit.is_focused(window);
        let scroll = match key {
            "pageup" | "pagedown" => true,
            "space" => panel,
            "up" | "down" | "home" | "end" => control,
            _ => false,
        };
        scroll && Workspace::dialog_scroll_key(&self.scroll, key, shift)
    }

    fn credentials(&self, cx: &App) -> anyhow::Result<(Endpoint, String)> {
        if self.ssh {
            return Ok((
                Endpoint::ssh(
                    &self.host.read(cx).value(),
                    &self.username.read(cx).value(),
                    &self.port.read(cx).value(),
                )?,
                String::new(),
            ));
        }
        let host = self.direct.read(cx).value();
        if let Some((host, code)) = crate::client::pairing_fields(&host) {
            return Ok((Endpoint::direct(&host)?, code));
        }
        anyhow::ensure!(!host.trim().is_empty(), "Enter a backend host.");
        let code = self.token.read(cx).value().trim().to_string();
        anyhow::ensure!(!code.is_empty(), "Enter a pairing code.");
        Ok((Endpoint::direct(&host)?, code))
    }
}

impl Workspace {
    pub(super) fn set_environment_form(
        &mut self,
        form: Option<Form>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let return_to_add = form.is_none()
            && matches!(&self.preferences.environment.dialog, Some(Form::Add(f)) if f.from_add_button);
        // Clicking a button which already has keyboard focus does not move
        // focus to a new pointer target. Carry the visible ring across the
        // handoff to the opener, just as when closing with Escape.
        let close_focused = matches!(&self.preferences.environment.dialog, Some(Form::Add(f))
            if self.preferences.nav_focus.as_ref() == Some(&f.close) && f.close.is_focused(window));
        self.preferences.environment.close_form();
        self.preferences.dialog = form.as_ref().map(|_| Dialog::Environment);
        self.preferences.environment.dialog = form;
        self.preferences.environment.add_hint_delay = None;
        if self
            .hint
            .as_ref()
            .is_some_and(|h| h.trigger == "setup-machine")
        {
            self.hint = None;
        }
        if return_to_add {
            self.preferences.row_focus = Some(self.area_focus.add_environment.clone());
            self.area_focus.add_environment.focus(window, cx);
            // The trigger regains focus before its tooltip appears.
            if window.last_input_was_keyboard() || close_focused {
                self.preferences.nav_focus = Some(self.area_focus.add_environment.clone());
                self.preferences.environment.add_hint_delay =
                    Some(cx.spawn(async move |weak, cx| {
                        cx.background_executor()
                            .timer(std::time::Duration::from_millis(550))
                            .await;
                        let _ = weak.update(cx, |this, cx| {
                            this.preferences.environment.add_hint_delay = None;
                            cx.notify();
                        });
                    }));
            }
        } else {
            self.focus.focus(window, cx);
        }
        cx.notify();
    }

    pub(super) fn local_environment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let local = self
            .machines(cx)
            .iter()
            .any(|m| m.endpoint.is_none() && m.connected);
        self.set_environment_form(Some(Form::Local(local)), window, cx);
    }

    pub(super) fn edit_route(
        &mut self,
        endpoint: Endpoint,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = cx.new(|cx| InputState::new(window, cx).default_value(name.to_string()));
        cx.subscribe(&input, |_, _, _: &InputEvent, cx| cx.notify())
            .detach();
        self.set_environment_form(Some(Form::Rename(endpoint, input.clone())), window, cx);
        input.update(cx, |v, cx| v.focus(window, cx));
    }

    pub(super) fn forget_route(
        &mut self,
        endpoint: Endpoint,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_environment_form(Some(Form::Forget(endpoint)), window, cx);
    }

    pub(in crate::ui) fn add_environment(
        &mut self,
        existing: Option<&Endpoint>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut direct = String::new();
        let mut alias = String::new();
        let mut user = String::new();
        let mut port = String::new();
        match existing {
            Some(Endpoint::Direct(url)) => direct = url.clone(),
            Some(Endpoint::Ssh {
                host,
                username,
                port: p,
            }) => {
                alias = host.clone();
                user = username.clone();
                port = p.map(|n| n.to_string()).unwrap_or_default();
            }
            None => {}
        }
        let mut field = |hint: &'static str, text: String, secret: bool| {
            let input = cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(hint)
                    .masked(secret)
                    .default_value(text)
            });
            cx.subscribe(&input, |_, _, _: &InputEvent, cx| cx.notify())
                .detach();
            input
        };
        let mut form = ConnectionForm {
            from_add_button: existing.is_none(),
            ssh: matches!(existing, Some(Endpoint::Ssh { .. })),
            direct: field("backend.example.com", direct, false),
            host: field("Search hosts or type devbox", alias, false),
            hosts: hosts::Hosts::default(),
            scroll: ScrollHandle::new(),
            username: field("root", user, false),
            port: field("22", port, false),
            token: field("PAIRCODE", String::new(), true),
            remote_tab: cx.focus_handle(),
            remember_button: cx.focus_handle(),
            remember: false,
            ssh_tab: cx.focus_handle(),
            panel: cx.focus_handle(),
            submit: cx.focus_handle(),
            close: cx.focus_handle(),
            pending: None,
        };
        if form.ssh {
            form.refresh_hosts(cx);
        }
        form.watch_host(cx);
        cx.subscribe_in(&form.token, window, |_, input, e: &InputEvent, w, cx| {
            if matches!(e, InputEvent::Change) {
                let mask = ConnectionForm::mask_code(&input.read(cx).value());
                input.update(cx, |field, cx| field.set_masked(mask, w, cx));
            }
        })
        .detach();
        cx.subscribe_in(
            &form.direct,
            window,
            |this, input, e: &InputEvent, w, cx| {
                if matches!(e, InputEvent::Change)
                    && let Some(Form::Add(f)) = &this.preferences.environment.dialog
                    && f.direct == *input
                    && !f.ssh
                    && f.pending.is_none()
                    && let Some((host, code)) =
                        crate::client::pairing_fields(&input.read(cx).value())
                {
                    input.update(cx, |v, cx| v.set_value(host, w, cx));
                    f.token.update(cx, |v, cx| {
                        v.set_masked(ConnectionForm::mask_code(&code), w, cx);
                        v.set_value(code, w, cx);
                    });
                }
            },
        )
        .detach();
        let token = form.token.clone();
        let initial = form.remote_tab.clone();
        let add_focused = self.preferences.nav_focus.as_ref()
            == Some(&self.area_focus.add_environment)
            && self.area_focus.add_environment.is_focused(window);
        self.set_environment_form(Some(Form::Add(Box::new(form))), window, cx);
        match existing {
            Some(Endpoint::Ssh { .. }) => self.submit_environment(window, cx),
            Some(_) => token.update(cx, |v, cx| v.focus(window, cx)),
            None => {
                initial.focus(window, cx);
                if add_focused {
                    self.preferences.nav_focus = Some(initial);
                }
            }
        }
    }

    fn connection_mode(&mut self, ssh: bool, window: &mut Window, cx: &mut Context<Self>) {
        let state = &mut self.preferences.environment;
        if let Some(Form::Add(form)) = &mut state.dialog
            && form.pending.is_none()
        {
            if form.ssh != ssh {
                state.error = None;
                form.ssh = ssh;
                if ssh {
                    form.refresh_hosts(cx);
                }
            }
            form.mode(ssh).focus(window, cx);
        }
    }

    pub(super) fn environment_form_key(
        &mut self,
        key: &str,
        primary: bool,
        shift: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if matches!(self.preferences.environment.dialog, Some(Form::Peer(_))) {
            return !primary && self.link_key(key, shift, window, cx);
        }
        if let Some(Form::Add(form)) = &mut self.preferences.environment.dialog
            && form.host_key(key, primary, window, cx)
        {
            return true;
        }
        if primary {
            return false;
        }
        if let Some(Form::Add(form)) = &self.preferences.environment.dialog {
            match key {
                "tab" => form.advance(shift, window, cx),
                "enter" | "space" if !form.ssh && form.remember_button.is_focused(window) => {
                    self.toggle_remember(cx)
                }
                "escape" => self.set_environment_form(None, window, cx),
                "enter" | "space" if form.close.is_focused(window) => {
                    self.set_environment_form(None, window, cx)
                }
                "enter" | "space" if form.submit.is_focused(window) => {
                    self.submit_environment(window, cx)
                }
                "enter" | "space"
                    if form.ssh_tab.is_focused(window) || form.remote_tab.is_focused(window) =>
                {
                    self.connection_mode(form.ssh_tab.is_focused(window), window, cx);
                }
                "enter"
                    if form.ssh
                        && !form.panel.is_focused(window)
                        && !form.host.read(cx).value().trim().is_empty() =>
                {
                    self.submit_environment(window, cx)
                }
                "enter" => {}
                _ => return form.scroll_key(key, shift, window),
            }
            return true;
        }
        match key {
            "escape" => self.set_environment_form(None, window, cx),
            "enter" => self.submit_environment(window, cx),
            "tab" => {}
            _ => return false,
        }
        true
    }

    pub(super) fn submit_environment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = &mut self.preferences.environment;
        state.error = None;
        let result = match state.dialog.as_mut() {
            Some(Form::Rename(endpoint, field)) => {
                let name = field.read(cx).value().trim().to_owned();
                if name.is_empty() {
                    state.error = Some("Enter a name.".into());
                    return;
                }
                cx.global_mut::<Routes>()
                    .save(endpoint, Some(RouteName::Custom(name)))
            }
            Some(Form::Peer(_)) => return self.submit_link(cx),
            Some(Form::Forget(endpoint)) => {
                let endpoint = endpoint.clone();
                self.forget_environment(endpoint, window, cx)
            }
            Some(Form::Local(_)) => return self.switch_local_window(window, cx),
            Some(Form::Add(form)) => {
                if form.pending.is_some() {
                    return;
                }
                let (endpoint, token) = match form.credentials(cx) {
                    Ok(values) => values,
                    Err(e) => {
                        state.connection_error(e.to_string(), cx);
                        return;
                    }
                };
                let remember = form.remember && !form.ssh;
                // Do not consume a single-use invitation for an already
                // connected machine, even when Add was opened from a link.
                let routes = cx.global::<Routes>();
                if routes.connecting.contains(&endpoint)
                    || routes.open.iter().any(|route| {
                        route.endpoint.as_ref() == Some(&endpoint)
                            && if route.workspace.entity_id() == self.host_id {
                                !self.disconnected
                            } else {
                                !route.workspace.read(cx).disconnected
                            }
                    })
                {
                    state.connection_error(
                        "This environment is already connected or connecting.".into(),
                        cx,
                    );
                    return;
                }
                let id = uuid::Uuid::new_v4();
                let base_dir = cx
                    .global::<Routes>()
                    .path
                    .parent()
                    .unwrap_or(Path::new("."))
                    .to_path_buf();
                let task =
                    tokio::spawn(Client::open_environment(base_dir, endpoint.clone(), token));
                form.pending = Some(Pending {
                    id,
                    task: task.abort_handle(),
                });
                cx.spawn_in(window, async move |weak, cx| {
                    let connected = task
                        .await
                        .map_err(anyhow::Error::from)
                        .and_then(|result| result);
                    let _ = weak.update_in(cx, |this, w, cx| {
                        let state = &mut this.preferences.environment;
                        if this.preferences.dialog != Some(Dialog::Environment)
                            || !matches!(&state.dialog,Some(Form::Add(f)) if f.pending.as_ref().is_some_and(|request|request.id==id))
                        {
                            return;
                        }
                        let crate::client::OpenedEnvironment{client,name,environment,grant} = match connected {
                            Ok(data) => data,
                            Err(e) => {
                                if let Some(Form::Add(f)) = &mut state.dialog {f.pending = None;}
                                state.connection_error(e.to_string(),cx);
                                cx.notify();
                                return;
                            }
                        };
                        this.set_environment_form(None,w,cx);
                        let name=if name.is_empty(){endpoint.label()}else{name};
                        let already=cx.global::<Routes>().open.iter().find(|r|r.endpoint.as_ref()==Some(&endpoint)).map(|r|r.workspace.clone());
                        let view=if let Some(existing)=already && !(if existing.entity_id()==this.host_id {this.disconnected}else{existing.read(cx).disconnected}) {
                            existing
                        }else{
                            if let Some(previous)=cx.global::<Routes>().open.iter().find(|r|r.endpoint.as_ref()==Some(&endpoint)).map(|r|r.workspace.clone()){
                                let safe=if previous.entity_id()==this.host_id {this.flush_and_close(cx)} else {previous.update(cx,|old,cx|old.flush_and_close(cx))};
                                if !safe {
                                    this.preferences.environment.error=Some("Save pending edits before reconnecting.".into());return;
                                }
                            }
                            let routes=cx.global_mut::<Routes>();
                            if let Err(e)=routes.save(&endpoint,Some(RouteName::Reported(name.clone(),environment))) {
                                this.preferences.environment.error=Some(format!("Connected, but could not save the environment. {e}"));
                            }
                            let view=Desktop::attach(client,w,cx);
                            this.adopt_grant(&endpoint,grant,remember,cx);
                            view
                        };
                        if this.client.chooser || this.client.endpoint.as_ref()==Some(&endpoint) && this.disconnected {
                            this.activate_other(&view,w,cx);
                        }else if this.preferences.environment.error.is_none(){
                            this.temporary_notice(format!("Connected to {name}"),cx);
                        }
                        cx.refresh_windows();
                        cx.notify();
                    });
                })
                .detach();
                return;
            }
            None => return,
        };
        match result {
            Ok(()) => {
                self.set_environment_form(None, window, cx);
                self.preferences.environment.map = map::Map::default();
                cx.refresh_windows();
            }
            Err(e) => self.preferences.environment.error = Some(e.to_string()),
        }
    }

    fn toggle_remember(&mut self, cx: &mut Context<Self>) {
        if let Some(Form::Add(f)) = &mut self.preferences.environment.dialog
            && !f.ssh
            && f.pending.is_none()
        {
            f.remember = !f.remember;
            cx.notify();
        }
    }

    pub(super) fn environment_hover(&self) -> Rgba {
        if self.state.options.light {
            self.scheme_color("over", rgb(0xf4f4f5))
        } else {
            self.over()
        }
    }

    pub(in crate::ui::settings::system) fn environment_popup_shadow(&self) -> Vec<BoxShadow> {
        let light = self.state.options.light;
        vec![BoxShadow {
            color: rgba(if light { 0x0000008c } else { 0x000000cc }).into(),
            offset: point(px(0.), px(if light { 16. } else { 18. })),
            blur_radius: px(if light { 20. } else { 22. }),
            spread_radius: px(-18.),
            inset: false,
        }]
    }

    pub(in crate::ui::settings::system) fn environment_close_button(
        &self,
        button: Stateful<Div>,
        compact: bool,
    ) -> Stateful<Div> {
        button
            .aria_label("Close")
            .absolute()
            .right(px(8.))
            .top(px(8.))
            .size(px(if compact { 36. } else { 32. }))
            .rounded(px(8.))
            .hover(|s| s.bg(self.environment_hover()))
            .child(
                icon("x")
                    .size(px(if compact { 18. } else { 16. }))
                    .text_color(self.dim()),
            )
    }

    pub(in crate::ui) fn field_border(&self) -> Rgba {
        if self.state.options.light {
            self.scheme_color("edge", rgb(0xd4d4d8))
        } else {
            rgb(0x313131)
        }
    }

    pub(in crate::ui::settings::system) fn field_fill(&self) -> Rgba {
        if self.state.options.light {
            self.surface()
        } else {
            self.scheme_color("surface", rgb(0x0a0a0a))
        }
    }

    pub(in crate::ui::settings) fn environment_input_ring(&self) -> Vec<BoxShadow> {
        vec![BoxShadow {
            color: self.settings_accent().opacity(0.24).into(),
            offset: Point::default(),
            blur_radius: px(0.),
            spread_radius: px(4.),
            inset: true,
        }]
    }

    pub(in crate::ui::settings::system) fn environment_field(
        &self,
        label: &'static str,
        input: &Entity<InputState>,
        busy: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let focused = input.read(cx).focus_handle(cx).is_focused(window);
        let compact = unscale_px(window.viewport_size().width) < 640.;
        col()
            .gap(px(6.))
            .min_w_0()
            .child(
                small()
                    .line_height(px(16.))
                    .font_weight(weight())
                    .child(label),
            )
            .child(
                row()
                    .h(px(if compact { 36. } else { 32. }))
                    .border_1()
                    .when(self.state.options.light && !focused && !busy, |s| {
                        s.shadow(self.settings_shadow())
                    })
                    .when(focused, |s| s.shadow(self.environment_input_ring()))
                    .border_color(if focused {
                        self.settings_accent()
                    } else if !self.state.options.light {
                        self.edge_contrast(rgb(0x242424))
                    } else {
                        self.field_border()
                    })
                    .rounded(px(8.))
                    .bg(if self.state.options.light {
                        self.bg()
                    } else {
                        self.outline_fill()
                    })
                    .child(
                        self.editable_input(input, cx)
                            .when(compact, |s| s.large().h(px(34.)))
                            .aria_label(label)
                            .appearance(false)
                            .bordered(false)
                            .disabled(busy)
                            .w_full(),
                    ),
            )
    }

    fn connect_body(&self, form: &ConnectionForm, window: &Window, cx: &Context<Self>) -> Div {
        let busy = form.pending.is_some();
        let compact = unscale_px(window.viewport_size().width) < 640.;
        let fields = || if compact { col() } else { row() }.gap(px(12.)).w_full();
        let mut tabs = fields();
        for (ssh, symbol, label, detail) in [
            (
                false,
                "chevrons-left-right-ellipsis",
                "Remote link",
                "Enter a backend host and pairing code.",
            ),
            (
                true,
                "terminal",
                "SSH",
                "Use local SSH config, agent, and tunnels for the backend.",
            ),
        ] {
            let selected = ssh == form.ssh;
            let accent = self.settings_accent();
            tabs = tabs.child(
                row().when(!compact, |s| s.flex_1()).min_w_0().child(
                    self.settings_control(label, cx, move |this, w, cx| {
                        this.connection_mode(ssh, w, cx)
                    })
                    .group(label)
                    .map(|s| {
                        self.environment_focus_ring(s, form.mode(ssh), || {
                            self.connection_outline(0.50)
                        })
                    })
                    .w_full()
                    .min_h(px(if compact { 96. } else { 97. }))
                    .text_size(px(14.))
                    .line_height(px(20.))
                    .px(px(16.))
                    .py(px(16.))
                    .items_start()
                    .justify_start()
                    .gap(px(12.))
                    .border_1()
                    .border_color(if selected {
                        accent.opacity(0.5)
                    } else {
                        self.edge().opacity(0.6)
                    })
                    .when(selected, |s| s.bg(accent.opacity(0.05)))
                    .when(!selected, |s| {
                        let hover = if self.state.options.light {
                            self.environment_hover()
                        } else {
                            self.outline_fill()
                        };
                        s.hover(|s| s.bg(hover.opacity(0.4)))
                    })
                    .child(
                        row()
                            .size(px(32.))
                            .flex_none()
                            .mt(px(2.))
                            .rounded(px(6.))
                            .border_1()
                            .border_color(if selected {
                                accent.opacity(0.3)
                            } else {
                                self.edge().opacity(0.7)
                            })
                            .when(selected, |s| s.bg(accent.opacity(0.1)))
                            .justify_center()
                            .child(
                                icon(symbol)
                                    .text_color(if selected { accent } else { self.dim() })
                                    .when(!selected, |s| {
                                        s.group_hover(label, |s| s.text_color(self.fg()))
                                    }),
                            ),
                    )
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .whitespace_normal()
                            .gap(px(4.))
                            .child(label)
                            .child(
                                small()
                                    .font_weight(FontWeight::NORMAL)
                                    .line_height(px(19.))
                                    .text_color(self.dim())
                                    .child(detail),
                            ),
                    ),
                ),
            );
        }
        let header = col()
            .px(px(24.))
            .pt(px(24.))
            .pb(px(if compact { 16. } else { 12. }))
            .relative()
            .flex_none()
            .child(
                col()
                    .gap(px(8.))
                    .child(
                        title("Add Environment")
                            .relative()
                            .top(px(-1.))
                            .text_size(px(20.))
                            .line_height(px(28.)),
                    )
                    .child(
                        div()
                            .text_color(self.dim())
                            .line_height(px(20.))
                            .child("Pair another environment to this client."),
                    ),
            )
            .child(
                self.settings_control("close-environment", cx, |this, w, cx| {
                    this.set_environment_form(None, w, cx)
                })
                .map(|s| self.environment_focus_ring(s, &form.close, || self.inset_focus_ring(2.)))
                .map(|s| self.environment_close_button(s, compact)),
            );
        let mut body = col()
            .id("environment-connection-fields")
            .track_focus(&form.panel)
            .max_h(window.viewport_size().height * 0.8 - px(if compact { 97. } else { 94. }))
            .overflow_y_scroll()
            .when(cfg!(target_os = "linux"), |s| s.line_height(px(40.)))
            .track_scroll(&form.scroll)
            .px(px(24.))
            .pt(px(4.))
            .pb(px(24.))
            .gap(px(16.))
            .child(tabs.flex_none());
        if form.ssh {
            body = body.child(
                col()
                    .flex_none()
                    .line_height(px(20.))
                    .gap(px(12.))
                    .child(self.host_picker(form, window, cx))
                    .child(
                        fields()
                            .child(
                                self.environment_field(
                                    "Username",
                                    &form.username,
                                    busy,
                                    window,
                                    cx,
                                )
                                .when(!compact, |s| s.flex_1()),
                            )
                            .child(
                                self.environment_field("Port", &form.port, busy, window, cx)
                                    .when(!compact, |s| s.w(px(112.)))
                                    .flex_none(),
                            ),
                    ),
            );
        } else {
            body = body.child(
                col()
                    .flex_none()
                    .line_height(px(20.))
                    .gap(px(12.))
                    .child(
                        fields()
                            .child(
                                self.environment_field("Host", &form.direct, busy, window, cx)
                                    .when(!compact, |s| s.flex_1()),
                            )
                            .child(
                                self.environment_field(
                                    "Pairing code",
                                    &form.token,
                                    busy,
                                    window,
                                    cx,
                                )
                                .when(!compact, |s| s.w(px(160.))),
                            ),
                    )
                    .child(
                        small()
                            .text_color(self.dim())
                            .text_size(px(11.))
                            .line_height(px(16.))
                            .child(
                                "Paste a full pairing URL here to fill both fields automatically.",
                            ),
                    )
                    .child(
                        self.settings_click("remember-direct", cx, |this, _, cx| {
                            this.toggle_remember(cx)
                        })
                        .track_focus(&form.remember_button)
                        .when(form.remember_button.is_focused(window), |s| {
                            s.shadow(self.inset_focus_ring(2.))
                        })
                        .justify_start()
                        .gap(px(7.))
                        .flex_none()
                        .child(icon(if form.remember {
                            "square-check"
                        } else {
                            "square"
                        }))
                        .child("Remember in the system credential store if allowed"),
                    ),
            );
        }
        let body = body
            .when_some(self.preferences.environment.error.clone(), |s, e| {
                if form.ssh {
                    s.child(
                        row()
                            .px(px(14.))
                            .py(px(11.))
                            .mt(px(-4.))
                            .rounded(px(12.))
                            .border_1()
                            .border_color(rgba(0xf43f5e55))
                            .bg(rgba(0xef444426))
                            .text_color(rgb(0xff5454))
                            .line_height(px(22.))
                            .whitespace_normal()
                            .child(e),
                    )
                } else {
                    s.child(
                        small()
                            .line_height(px(16.))
                            .text_color(rgb(0xff5454))
                            .child(e),
                    )
                }
            })
            .child(
                self.flat_settings_button("save-environment", cx, |this, w, cx| {
                    this.submit_environment(w, cx)
                })
                .when(self.state.options.light && !busy, |s| {
                    s.shadow(self.settings_shadow())
                })
                .map(|s| {
                    self.environment_focus_ring(s, &form.submit, || self.connection_outline(1.))
                })
                .h(px(if compact { 36. } else { 32. }))
                .line_height(px(if compact { 24. } else { 20. }))
                .when(compact, |s| s.text_size(px(16.)))
                .w_full()
                .bg(self.outline_fill())
                .when(!self.state.options.light, |s| {
                    s.border_color(self.edge_contrast(rgb(0x242424)))
                })
                .when(!busy, |s| {
                    s.hover(|s| {
                        if self.state.options.light {
                            s.bg(self.environment_hover())
                        } else {
                            s.bg(self.scheme_color("over", rgb(0x121212)))
                                .border_color(self.edge_contrast(rgb(0x2c2c2c)))
                        }
                    })
                })
                .when(form.ssh, |s| s.mt(px(-4.)))
                .when(busy, |s| s.opacity(0.5).cursor_default())
                .child(icon("plus").size(px(14.)).text_color(self.dim()))
                .child(if busy { "Adding…" } else { "Add environment" }),
            );
        let panel_focused = if self.client.chooser || self.settings.is_none() {
            window.last_input_was_keyboard() && form.panel.is_focused(window)
        } else {
            self.preferences.nav_focus.as_ref() == Some(&form.panel)
        };
        col()
            .child(header)
            .child(self.dialog_panel(body, &form.scroll, panel_focused, compact))
    }

    fn connection_outline(&self, opacity: f32) -> Vec<BoxShadow> {
        vec![
            BoxShadow {
                color: self.settings_accent().opacity(opacity).into(),
                offset: Point::default(),
                blur_radius: px(0.),
                spread_radius: px(4.),
                inset: true,
            },
            BoxShadow {
                color: self.bg().into(),
                offset: Point::default(),
                blur_radius: px(0.),
                spread_radius: px(2.),
                inset: true,
            },
        ]
    }

    pub(in crate::ui::settings) fn environment_dialog(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let form = &self.preferences.environment.dialog;
        let add = matches!(form, Some(Form::Add(_)));
        let compact = add && unscale_px(window.viewport_size().width) < 640.;
        let body = if let Some(Form::Peer(link)) = form {
            self.link_body(link, window, cx)
        } else if let Some(Form::Add(add)) = form {
            self.connect_body(add, window, cx)
        } else {
            let (heading,message,action)=match form {
                Some(Form::Rename(endpoint,_))=>("Rename environment",endpoint.label(),"Save"),
                Some(Form::Forget(endpoint))=>("Forget environment?",format!("Disconnect from {} and remove it from this device? Projects and history stay on that machine.",endpoint.label()),"Forget"),
                Some(Form::Local(true))=>("Turn off local environment?","G3 Code will stop running a server on this computer. Any agents and terminals running here will stop, and other devices will no longer be able to connect to this computer. Your projects, history, and remote environments are unaffected.".to_owned(),"Turn off"),
                _=>("Turn on local environment?","G3 Code will start a server on this computer. Your projects, history, and remote environments are unaffected.".to_owned(),"Turn on")
            };
            col()
                .child(
                    col()
                        .p(px(24.))
                        .gap(px(8.))
                        .child(title(heading).text_size(px(20.)).line_height(px(28.)))
                        .child(
                            div()
                                .text_color(self.dim())
                                .child(broadcast::label(message, cx)),
                        )
                        .when_some(form.as_ref(), |s, form| {
                            if let Form::Rename(_, input) = form {
                                s.child(self.environment_field("Name", input, false, window, cx))
                            } else {
                                s
                            }
                        })
                        .when_some(self.preferences.environment.error.clone(), |s, e| {
                            s.child(small().text_color(rgb(0xff5454)).child(e))
                        }),
                )
                .child(
                    row()
                        .justify_end()
                        .gap(px(8.))
                        .px(px(24.))
                        .py(px(16.))
                        .bg(self.surface())
                        .rounded_b(px(16.))
                        .border_t_1()
                        .border_color(self.settings_line())
                        .child(
                            self.settings_button("cancel-environment", cx, |this, w, cx| {
                                this.set_environment_form(None, w, cx)
                            })
                            .px(px(12.))
                            .h(px(32.))
                            .child("Cancel"),
                        )
                        .child(
                            self.settings_control("confirm-environment", cx, |this, w, cx| {
                                this.submit_environment(w, cx)
                            })
                            .h(px(32.))
                            .px(px(12.))
                            .text_color(rgb(0xffffff))
                            .bg(
                                if matches!(form, Some(Form::Forget(_)))
                                    || matches!(form, Some(Form::Local(true)))
                                {
                                    rgb(0xff424a)
                                } else {
                                    self.settings_accent()
                                },
                            )
                            .child(action),
                        ),
                )
        };
        col()
            .id("environment-dialog")
            .absolute()
            .inset_0()
            .when(!compact, |s| s.p(px(if add { 16. } else { 12. })))
            .items_center()
            .when(!compact, |s| s.justify_center())
            .when(compact, |s| s.justify_end())
            .occlude()
            .bg(self.dialog_tint(true, 0x000000cb))
            .on_click(cx.listener(|this, _, w, cx| {
                cx.stop_propagation();
                this.set_environment_form(None, w, cx);
            }))
            .child(
                col()
                    .id("environment-card")
                    .max_w_full()
                    .w(px(if matches!(form, Some(Form::Add(_))) {
                        768.
                    } else if matches!(form, Some(Form::Peer(_))) {
                        448.
                    } else {
                        512.
                    }))
                    .max_h_full()
                    .when(!compact && add, |s| s.mt(px(1.)))
                    .when(!add, |s| s.overflow_y_scroll())
                    .when(add, |s| s.overflow_hidden())
                    .when(!compact, |s| s.rounded(px(16.)).border_1())
                    .when(compact, |s| s.border_t_1())
                    .bg(self.bg())
                    .border_color(if self.state.options.light {
                        self.edge()
                    } else {
                        self.settings_line()
                    })
                    .shadow(vec![BoxShadow {
                        color: rgba(if self.state.options.light {
                            0x000000a6
                        } else {
                            0x000000e6
                        })
                        .into(),
                        offset: point(px(0.), px(24.)),
                        blur_radius: px(if self.state.options.light { 32. } else { 36. }),
                        spread_radius: px(if self.state.options.light { -24. } else { -20. }),
                        inset: false,
                    }])
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(body.flex_none()),
            )
    }
}
