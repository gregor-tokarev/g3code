use super::*;
mod login;
pub(super) use login::CodexLogin;

pub(super) const PRIMARY: &[&str] = &["Claude", "Codex", "Antigravity"];
pub(super) const EXTRA: &[&str] = &["fx", "Grok Build", "Kiro", "Muse Code", "OpenCode", "Pi"];

impl Workspace {
    pub(super) fn logo(&self, name: &str, size: f32) -> Div {
        self.agent_logo(name, size, false)
    }

    pub(super) fn agent_logo(&self, name: &str, size: f32, monochrome: bool) -> Div {
        let name = self
            .state
            .providers
            .iter()
            .find(|p| p.name == name)
            .map_or(name, Provider::driver_name);
        let frame = row()
            .justify_center()
            .size(px(if monochrome { size } else { 20. }))
            .flex_none();
        if name == "Antigravity" {
            return frame.child(antigravity_icon().size(px(size)));
        }
        if name == "Kiro" {
            use std::sync::{Arc, LazyLock};
            static KIRO: LazyLock<Arc<Image>> = LazyLock::new(|| {
                Arc::new(Image::from_bytes(
                    ImageFormat::Svg,
                    include_bytes!("../../../assets/providers/kiro.svg").to_vec(),
                ))
            });
            return frame.child(
                img(KIRO.clone())
                    .grayscale(monochrome)
                    .size(px(size))
                    .flex_none(),
            );
        }
        if name == "OpenCode" {
            return frame.child(
                div()
                    .w(px(size * 0.8))
                    .h(px(size))
                    .border_color(self.fg())
                    .border(px(size * 0.2))
                    .pt(px(size * 0.2))
                    .child(div().size_full().bg(rgb(0x4b4646))),
            );
        }
        let glyph = match name {
            "Muse Code" => "Muse",
            "Grok Build" => "grok",
            _ => name,
        };
        let logo = provider_icon(glyph).size(px(size));
        if monochrome {
            let color = if name == "Muse Code" {
                self.dim()
            } else {
                self.fg()
            };
            return frame.child(logo.text_color(color));
        }
        frame.child(match name {
            "Codex" if self.welcome && self.settings.is_none() => logo.text_color(self.dim()),
            "Claude" | "Codex" => logo,
            "Muse Code" => logo.text_color(rgb(0x0a8aff)),
            _ => logo.text_color(self.fg()),
        })
    }

    pub(super) fn select_agent_model(&mut self, name: &str, model: Option<&str>) {
        let Some(agent) = self.state.providers.iter().find(|p| p.name == name) else {
            return;
        };
        let previous = &self.state.options.selection;
        let saved = self
            .model_history
            .last_for(name)
            .filter(|s| agent.models.contains(&s.model))
            .unwrap_or(previous);
        let id = model.unwrap_or_else(|| {
            if saved.provider == name {
                &saved.model
            } else {
                ""
            }
        });
        self.state.options.selection = Selection {
            permission: previous.permission.clone(),
            plan: previous.plan,
            ..agent.selection_for(id, saved)
        };
        if self.selected.is_none() {
            self.selection = self.state.options.selection.clone();
        }
    }

    pub(super) fn configure_agent(&mut self, name: &str, enabled: bool) {
        if !self.state.options.onboarded {
            self.state
                .options
                .preferences
                .insert("agents.configured".into(), "true".into());
        }
        self.state
            .options
            .preferences
            .insert(format!("agent.{name}"), enabled.to_string());
        if enabled
            && (!self.provider_enabled(&self.state.options.selection.provider)
                || (!self.state.options.onboarded && self.welcome))
        {
            self.select_agent_model(name, None);
        } else if !enabled
            && self.state.options.selection.provider == name
            && let Some(next) = self.picker_providers().first().map(|p| p.name.clone())
        {
            self.select_agent_model(&next, None);
        }
        if !enabled && self.current().is_some_and(|t| t.unsent) && self.selection.provider == name {
            if self.provider_enabled(&self.state.options.selection.provider) {
                self.selection = self.state.options.selection.clone();
            } else if let Some(next) = self.picker_providers().first() {
                self.selection = Selection {
                    permission: self.selection.permission.clone(),
                    plan: self.selection.plan,
                    ..next.selection_for("", &self.selection)
                };
            }
        }
        self.save_settings();
        if self.welcome
            && matches!(self.driver_for(name), "Claude" | "Codex" | "Pi")
            && self.preferences.discovery.importing.is_none()
            && self.preferences.discovery.scanning.is_none()
            && self.preferences.discovery.projects.is_some()
        {
            self.refresh_welcome_projects();
        }
    }

    fn ready_to_use(&self, agent: &api::Provider) -> bool {
        agent.installed && (agent.ready || !matches!(agent.driver_name(), "Codex" | "Claude"))
    }

    pub(super) fn welcome_agent_enabled(&self, name: &str) -> bool {
        let key = format!("agent.{name}");
        if self.state.options.preferences.contains_key(&key) || self.state.options.onboarded {
            self.provider_enabled(name)
        } else if PRIMARY.contains(&name) {
            self.state
                .providers
                .iter()
                .any(|p| p.name == name && self.ready_to_use(p))
        } else {
            self.provider_enabled(name)
        }
    }

    pub(in crate::ui) fn setup_from_chat(
        &mut self,
        name: &str,
        side: Option<Id>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.act(Act::Welcome, window, cx);
        if !self.welcome {
            return;
        }
        self.preferences.discovery = Default::default();
        self.preferences.discovery.from_chat = Some((name.to_owned(), side));
        self.setup_agent(name, cx);
        self.focus_welcome_setup(window, cx);
    }

    fn leave_setup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let side = self
            .preferences
            .discovery
            .from_chat
            .take()
            .and_then(|(_, id)| id);
        self.welcome = false;
        self.preferences.discovery = Default::default();
        self.preferences.more = false;
        self.preferences.install = None;
        self.preferences.codex_login = None;
        if !side.is_some_and(|id| self.focus_side(id, window, cx)) {
            self.focus_composer(window, cx);
        }
    }

    pub(super) fn escape_welcome(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.preferences.dialog.is_some() || self.preferences.discovery.importing.is_some() {
            return false;
        }
        if self.preferences.discovery.from_chat.is_some() {
            self.leave_setup(window, cx);
        } else if self.preferences.codex_login.is_some() {
            return false;
        } else if self.preferences.install.is_some()
            || !self.preferences.discovery.installs.is_empty()
        {
            self.preferences.install = None;
            self.preferences.discovery.installs.clear();
            self.focus_welcome_setup(window, cx);
        } else if self.preferences.discovery.from_settings {
            self.cancel_welcome_to_settings(window, cx);
        } else if self.state.options.onboarded || self.client.remote {
            self.leave_setup(window, cx);
        } else {
            return false;
        }
        cx.notify();
        true
    }

    fn setup_agent(&mut self, name: &str, cx: &mut Context<Self>) {
        if self
            .state
            .providers
            .iter()
            .any(|p| p.name == name && self.ready_to_use(p))
        {
            self.configure_agent(name, true);
            self.preferences.discovery.installs.retain(|n| n != name);
            if self.preferences.install.as_deref() == Some(name) {
                self.preferences.install = self.preferences.discovery.installs.first().cloned();
            }
        } else if name == "Codex"
            && self.client.local.is_some()
            && self
                .state
                .providers
                .iter()
                .any(|p| p.name == name && p.installed)
        {
            self.preferences.discovery.installs.retain(|n| n != name);
            if self.preferences.install.as_deref() == Some(name) {
                self.preferences.install = self.preferences.discovery.installs.first().cloned();
            }
            self.begin_codex_login(None, cx);
        } else {
            self.preferences.discovery.installs.clear();
            self.preferences.install = Some(name.into());
        }
    }

    fn setup_all_agents(&mut self, cx: &mut Context<Self>) {
        let mut pending = Vec::new();
        for &name in PRIMARY {
            if self
                .state
                .providers
                .iter()
                .any(|p| p.name == name && self.ready_to_use(p))
            {
                if !self.welcome_agent_enabled(name) {
                    self.configure_agent(name, true);
                }
            } else if name == "Codex"
                && self.client.local.is_some()
                && self
                    .state
                    .providers
                    .iter()
                    .any(|p| p.name == name && p.installed)
            {
                if self.preferences.codex_login.is_none() {
                    self.begin_codex_login(None, cx);
                }
            } else {
                pending.push(name.to_owned());
            }
        }
        self.preferences.install = pending.first().cloned();
        self.preferences.discovery.installs = pending;
        self.request(Request::RefreshProviders);
    }

    pub(super) fn first_use_button(
        &self,
        id: impl Into<SharedString>,
        label: &'static str,
        blue: bool,
        cx: &Context<Self>,
        f: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Stateful<Div> {
        let accent = self.settings_accent();
        let button = if blue {
            self.settings_control(id, cx, f)
                .border_1()
                .hover(|s| s.bg(rgb(0x4779ff)))
        } else {
            self.settings_button(id, cx, f)
        };
        button
            .px(px(7.))
            .h(px(24.))
            .text_size(px(12.))
            .line_height(px(16.))
            .when(blue, |s| {
                s.text_color(rgb(0xffffff)).border_color(accent).bg(accent)
            })
            .child(label)
    }

    fn welcome_agent(
        &self,
        name: &str,
        primary: bool,
        compact: bool,
        narrow: bool,
        cx: &Context<Self>,
    ) -> Div {
        let agent = self
            .state
            .providers
            .iter()
            .find(|p| p.name == name && p.installed);
        let is_enabled = self.welcome_agent_enabled(name);
        let ready = agent.is_some_and(|p| self.ready_to_use(p)) && is_enabled;
        if name == "Codex"
            && let Some(login) = &self.preferences.codex_login
        {
            return self.codex_login_card(login, agent.and_then(|p| p.version.as_deref()), cx);
        }
        let n = name.to_string();
        let status = || {
            row()
                .flex_none()
                .gap(px(5.))
                .text_size(px(12.))
                .line_height(px(16.))
                .text_color(rgb(0x06d6a0))
                .child(icon("check").size(px(14.)).text_color(rgb(0x06d6a0)))
                .child("Ready")
        };
        let widget = row()
            .when(compact, |s| s.flex_1())
            .when(!compact, |s| s.flex_none())
            .min_w_0()
            .h(px(if compact { 36. } else { 44.0 }))
            .gap(px(12.))
            .child(
                row()
                    .justify_center()
                    .size(px(20.))
                    .flex_none()
                    .child(self.logo(name, if compact { 16. } else { 18. })),
            )
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .when(!compact, |s| s.font_weight(weight()))
                            .child(n.clone()),
                    )
                    .when(!compact && !ready, |s| {
                        s.child(
                            small()
                                .line_height(px(16.))
                                .text_color(self.dim())
                                .child("Not set up"),
                        )
                    }),
            );
        if ready {
            widget.child(status())
        } else if compact && !is_enabled {
            widget.child(
                self.first_use_button(
                    format!("setup-{name}"),
                    "Turn on",
                    false,
                    cx,
                    move |this, _, _| this.configure_agent(&n, true),
                )
                .when(narrow, |b| b.h(px(28.)).text_size(px(14.))),
            )
        } else if compact {
            widget.child(
                self.first_use_button(
                    format!("setup-{name}"),
                    "Set up",
                    false,
                    cx,
                    move |this, w, cx| {
                        this.preferences.select_setup_provider(n.clone());
                        this.act(Act::Settings("Providers"), w, cx);
                    },
                )
                .when(narrow, |b| b.h(px(28.)).text_size(px(14.))),
            )
        } else {
            widget.child(
                self.first_use_button(
                    format!("setup-{name}"),
                    "Set up",
                    primary && self.preferences.codex_login.is_none(),
                    cx,
                    move |this, _, cx| this.setup_agent(&n, cx),
                )
                .when(narrow, |b| b.h(px(28.)).text_size(px(14.))),
            )
        }
    }

    pub(super) fn finish_welcome(&mut self, win: &mut Window, cx: &mut Context<Self>) {
        let this = self;
        if this.preferences.discovery.from_settings {
            this.preferences.scope_origin = None;
            this.preferences.this_machine = false;
        }
        if this.preferences.discovery.from_chat.is_some() {
            this.leave_setup(win, cx);
            return;
        }
        let enabled = this
            .state
            .providers
            .iter()
            .filter(|p| this.ready_to_use(p) && this.welcome_agent_enabled(&p.name))
            .map(|p| p.name.clone())
            .collect::<Vec<_>>();
        if !this.state.options.onboarded {
            if this
                .current()
                .is_some_and(|t| !t.unsent || this.model_history.has_model_seed(t))
            {
                this.state
                    .options
                    .preferences
                    .entry(format!("agent.{}", this.selection.provider))
                    .or_insert_with(|| "true".into());
            }
            // Skipping setup leaves both built-ins available for setup in
            // Settings. Neither becomes a usable default until ready.
            if enabled.is_empty() {
                for name in ["Codex", "Claude"] {
                    this.state
                        .options
                        .preferences
                        .entry(format!("agent.{name}"))
                        .or_insert_with(|| "true".into());
                }
            }
            for name in &enabled {
                this.state
                    .options
                    .preferences
                    .insert(format!("agent.{name}"), "true".into());
            }
            this.state
                .options
                .preferences
                .insert("agents.configured".into(), "true".into());
        }
        this.persist_usage_preference();
        if let Some(name) = enabled
            .iter()
            .find(|n| **n == this.state.options.selection.provider)
            .or_else(|| enabled.first())
        {
            this.select_agent_model(name, None);
        }
        if this.selected.is_none() {
            this.selection = this.state.options.selection.clone();
        }
        this.preferences.discovery = Default::default();
        this.preferences.more = false;
        this.preferences.install = None;
        this.preferences.codex_login = None;
        this.act(Act::Start, win, cx);
    }

    pub(in crate::ui) fn return_to_welcome(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.preferences.more = false;
        self.preferences.discovery.reset_view();
        self.focus_welcome_setup(window, cx);
    }

    pub(super) fn focus_welcome_setup(&self, window: &mut Window, cx: &mut Context<Self>) {
        let page = &self.preferences.discovery;
        if page.from_settings || page.from_chat.is_some() {
            page.control(&"welcome-back".into(), cx).focus(window, cx);
            return;
        }
        let pending: Vec<&str> = PRIMARY
            .iter()
            .copied()
            .filter(|name| {
                !self.welcome_agent_enabled(name)
                    || !self
                        .state
                        .providers
                        .iter()
                        .any(|p| p.name == *name && self.ready_to_use(p))
            })
            .collect();
        if pending.len() > 1 {
            page.control(&"all".into(), cx).focus(window, cx);
        } else if let Some(first) = pending.first() {
            page.control(&format!("setup-{first}").into(), cx)
                .focus(window, cx);
        } else {
            page.control(&"more-agents".into(), cx).focus(window, cx);
        }
    }

    fn welcome_agents(&self, narrow: bool, cx: &Context<Self>) -> (Div, bool) {
        if let Some((name, _)) = &self.preferences.discovery.from_chat {
            return (
                col()
                    .flex_1()
                    .min_w_0()
                    .child(self.welcome_agent(name, true, false, narrow, cx)),
                false,
            );
        }
        let more = self.preferences.more;
        let mut agents = col().flex_1().min_w_0();
        let pending_primary: Vec<&str> = PRIMARY
            .iter()
            .copied()
            .filter(|n| {
                !self.welcome_agent_enabled(n)
                    || !self
                        .state
                        .providers
                        .iter()
                        .any(|p| p.name == *n && self.ready_to_use(p))
            })
            .collect();
        let first = pending_primary.first().copied();
        let show_setup_all = pending_primary.len() > 1;
        for name in PRIMARY {
            agents =
                agents.child(self.welcome_agent(name, Some(*name) == first, false, narrow, cx));
        }
        let extra: Vec<&str> = EXTRA
            .iter()
            .copied()
            .filter(|name| {
                self.state
                    .providers
                    .iter()
                    .any(|p| !p.custom && p.name == *name)
            })
            .collect();
        let foreground = self.fg();
        let mut expand = self
            .settings_control("more-agents", cx, |this, _, _| {
                this.preferences.more = !this.preferences.more
            })
            .w_full()
            .h(px(40.))
            .rounded(px(6.))
            .gap(px(12.))
            .justify_start()
            .font_weight(FontWeight::NORMAL)
            .text_color(self.dim())
            .hover(move |s| s.text_color(foreground))
            .child(
                row()
                    .justify_center()
                    .size(px(20.))
                    .child(icon("plus").size(px(16.))),
            )
            .child("Add more agents");
        if !more {
            expand = expand.child(
                row().gap(px(8.)).opacity(0.6).children(
                    extra
                        .iter()
                        .chain(["ACP"].iter())
                        .map(|n| self.agent_logo(n, 14., true)),
                ),
            );
        }
        agents = agents.child(expand.child(spacer()).child(icon(if more {
            "chevron-up"
        } else {
            "chevron-down"
        })));
        if more {
            for pair in extra.chunks(if narrow { 1 } else { 2 }) {
                agents = agents.child(
                    row().gap(px(32.)).children(
                        pair.iter()
                            .map(|n| self.welcome_agent(n, false, true, narrow, cx)),
                    ),
                );
            }
            agents = agents.child(
                row()
                    .h(px(36.))
                    .gap(px(12.))
                    .child(
                        row()
                            .justify_center()
                            .size(px(20.))
                            .flex_none()
                            .child(self.logo("ACP", 16.)),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .text_color(self.dim())
                            .child("More agents in the ACP Registry"),
                    )
                    .child(
                        self.first_use_button("acp-browse", "Browse", false, cx, |this, w, cx| {
                            this.show_provider_dialog(true, w, cx)
                        })
                        .when(narrow, |s| s.h(px(28.)).text_size(px(14.))),
                    ),
            );
        }
        for agent in self.state.providers.iter().filter(|p| p.custom) {
            agents = agents.child(self.welcome_agent(&agent.name, false, true, narrow, cx));
        }
        (agents, show_setup_all)
    }

    pub(in crate::ui) fn welcome_page(&self, window: &Window, cx: &Context<Self>) -> Stateful<Div> {
        let ready = self
            .state
            .providers
            .iter()
            .filter(|p| self.ready_to_use(p) && self.welcome_agent_enabled(&p.name))
            .count();
        let d = &self.preferences.discovery;
        let chat_provider = d.from_chat.as_ref().map(|(name, _)| name);
        let narrow = window.viewport_size().width < px(640.);
        let (mut agents, show_setup_all) = self.welcome_agents(narrow, cx);
        let pending_installs: Vec<&str> = if !self.preferences.discovery.installs.is_empty() {
            self.preferences
                .discovery
                .installs
                .iter()
                .map(String::as_str)
                .filter(|name| {
                    !self
                        .state
                        .providers
                        .iter()
                        .any(|p| p.name == *name && self.ready_to_use(p))
                })
                .collect()
        } else {
            self.preferences.install.as_deref().into_iter().collect()
        };
        if !pending_installs.is_empty() {
            let single = pending_installs.len() == 1;
            let mut card = self.settings_card().p(px(12.)).gap(px(8.));
            for (idx, name) in pending_installs.iter().enumerate() {
                let url = provider_url(name);
                let installed = self
                    .state
                    .providers
                    .iter()
                    .any(|p| p.name == *name && p.installed);
                let instructions_id = if single {
                    "instructions".to_owned()
                } else {
                    format!("instructions-{idx}")
                };
                let copy_id = if single {
                    "copy-login".to_owned()
                } else {
                    format!("copy-login-{idx}")
                };
                let command = match (*name, installed) {
                    ("Codex", true) => Some("codex login"),
                    ("Claude", true) => Some("claude auth login"),
                    ("Codex", false) => Some("npm install -g @openai/codex"),
                    ("Claude", false) => Some("npm install -g @anthropic-ai/claude-code"),
                    _ => None,
                };
                let mut actions = row()
                    .gap(px(8.))
                    .flex_wrap()
                    .child(
                        self.settings_button(instructions_id, cx, move |_, _, cx| cx.open_url(url))
                            .child(if single {
                                if installed {
                                    "Sign-in instructions".to_owned()
                                } else {
                                    "Installation instructions".to_owned()
                                }
                            } else if installed {
                                format!("{name} sign-in instructions")
                            } else {
                                format!("Install {name}")
                            }),
                    )
                    .when_some(command, |s, command| {
                        s.child(
                            self.border_button(copy_id, Act::Copy(command.into()), cx)
                                .child("Copy command"),
                        )
                    });
                if single {
                    actions = actions
                        .child(
                            self.settings_button("rescan", cx, |this, _, _| {
                                this.preferences.install = None;
                                this.preferences.discovery.installs.clear();
                                this.request(Request::RefreshProviders);
                            })
                            .child("Rescan"),
                        )
                        .child(
                            self.settings_click("cancel", cx, |this, w, cx| {
                                if this.preferences.discovery.from_chat.is_some() {
                                    this.leave_setup(w, cx);
                                    return;
                                }
                                this.preferences.install = None;
                                this.preferences.discovery.installs.clear();
                            })
                            .child("Cancel"),
                        );
                }
                card = card.child(
                    col()
                        .gap(px(6.))
                        .when(idx > 0, |s| {
                            s.pt(px(8.)).border_t_1().border_color(self.settings_line())
                        })
                        .child(if let Some(command) = command {
                            let target = if self.client.remote {
                                format!("on {}", broadcast::label(self.machine().to_owned(), cx))
                            } else {
                                "in your terminal".into()
                            };
                            format!("Run {command} {target}, then rescan.")
                        } else if installed {
                            format!(
                                "Sign in to {name} on {}, then rescan.",
                                broadcast::label(self.machine().to_owned(), cx)
                            )
                        } else {
                            format!("{name} is not installed.")
                        })
                        .child(actions),
                );
            }
            if !single {
                card = card.child(
                    row()
                        .gap(px(8.))
                        .pt(px(4.))
                        .border_t_1()
                        .border_color(self.settings_line())
                        .child(
                            self.settings_button("rescan", cx, |this, _, _| {
                                this.preferences.install = None;
                                this.preferences.discovery.installs.clear();
                                this.request(Request::RefreshProviders);
                            })
                            .child("Rescan"),
                        )
                        .child(
                            self.settings_click("cancel", cx, |this, w, cx| {
                                if this.preferences.discovery.from_chat.is_some() {
                                    this.leave_setup(w, cx);
                                    return;
                                }
                                this.preferences.install = None;
                                this.preferences.discovery.installs.clear();
                            })
                            .child("Cancel"),
                        ),
                );
            }
            agents = agents.child(card);
        }
        if chat_provider.is_none()
            && !self.client.remote
            && let Some(command) = self.welcome_cli_row(narrow, cx)
        {
            agents = agents.child(command);
        }
        let (headline, subtitle) = if let Some(name) = chat_provider {
            (
                format!("Set up {name}"),
                format!("on {}.", broadcast::label(self.machine().to_owned(), cx)),
            )
        } else if ready == 0 || !pending_installs.is_empty() {
            let headline = if self.client.remote {
                format!(
                    "Set up your agents on {}.",
                    broadcast::label(self.machine().to_owned(), cx)
                )
            } else {
                "Set up your agents.".to_owned()
            };
            (headline, "Install, sign in, paste a code.".into())
        } else {
            (
                "You're set.".to_owned(),
                format!("{ready} agent{} ready.", if ready == 1 { "" } else { "s" }),
            )
        };
        let text = format!("{headline} {subtitle}");
        let intro = StyledText::new(text.clone()).with_highlights([(
            headline.len()..text.len(),
            HighlightStyle {
                color: Some(self.dim().into()),
                ..Default::default()
            },
        )]);
        let header = row()
            .flex_none()
            .flex_wrap()
            .justify_between()
            .gap(px(12.))
            .min_h(px(32.))
            .child(
                div()
                    .max_w_full()
                    .min_w_0()
                    .text_size(px(22.75))
                    .font_weight(FontWeight::SEMIBOLD)
                    .line_height(px(32.))
                    .child(intro),
            )
            .when(show_setup_all, |s| {
                s.child(
                    self.settings_button("all", cx, |this, _, cx| {
                        this.setup_all_agents(cx);
                    })
                    .tab_index(0)
                    .when(narrow, |s| s.h(px(32.)).text_size(px(16.)))
                    .child("Set up all"),
                )
            });
        let importing = d.importing.is_some();
        let mut content = col()
            .w_full()
            .max_w(px(768.))
            .min_h((window.viewport_size().height - px(52.)).max(px(0.)))
            .flex_none()
            .px(px(if window.viewport_size().width < px(780.) {
                30.
            } else {
                24.
            }))
            .pt(px(if window.viewport_size().width < px(640.) {
                36.
            } else {
                56.
            }))
            .pb(px(24.))
            .when(d.from_settings || chat_provider.is_some(), |s| {
                s.child(
                    row().mb(px(12.)).child(
                        self.settings_click("welcome-back", cx, move |this, w, cx| {
                            if this.preferences.discovery.from_chat.is_some() {
                                this.leave_setup(w, cx);
                            } else if !importing {
                                this.cancel_welcome_to_settings(w, cx);
                            }
                        })
                        .tab_index(0)
                        .track_focus(&d.control(&"welcome-back".into(), cx).tab_stop(!importing))
                        .h(px(28.))
                        .px(px(8.))
                        .ml(px(-8.))
                        .gap(px(6.))
                        .text_color(self.dim())
                        .when(importing, |s| s.opacity(0.5).cursor_default())
                        .child(icon("arrow-left").size(px(14.)))
                        .child(if chat_provider.is_some() {
                            "Back to chat"
                        } else {
                            "Back to Settings"
                        }),
                    ),
                )
            })
            .child(header)
            .child(
                row()
                    .when(narrow, |s| s.flex_col())
                    .flex_none()
                    .mt(px(32.))
                    .py(px(16.))
                    .border_y_1()
                    .border_color(if self.state.options.light {
                        self.settings_line()
                    } else {
                        self.scheme_color("edge", rgb(0x101010))
                    })
                    .items_start()
                    .child(
                        div()
                            .w(px(136.))
                            .flex_none()
                            .line_height(px(40.))
                            .text_color(self.dim())
                            .child("Agents"),
                    )
                    .child(agents.when(narrow, |s| s.flex_none().w_full())),
            );
        let show_projects = chat_provider.is_none() && (ready > 0 || d.from_settings);
        if show_projects {
            if let Some(projects) = self.welcome_projects(narrow, window, cx) {
                content = content.child(self.welcome_section("Projects", projects, narrow));
            }
            if !self.client.remote {
                content = content.child(self.welcome_section(
                    "Phone",
                    self.welcome_phone(narrow, cx),
                    narrow,
                ));
            }
        }
        let footer_actions = row()
            .flex_none()
            .gap(px(12.))
            .when(d.from_settings, |s| {
                s.child(
                    self.settings_button("welcome-cancel", cx, move |this, w, cx| {
                        if !importing {
                            this.cancel_welcome_to_settings(w, cx);
                        }
                    })
                    .tab_index(0)
                    .track_focus(&d.control(&"welcome-cancel".into(), cx).tab_stop(!importing))
                    .h(px(32.))
                    .px(px(12.))
                    .when(narrow, |s| s.h(px(36.)).text_size(px(16.)))
                    .when(importing, |s| s.opacity(0.5).cursor_default())
                    .child("Cancel"),
                )
            })
            .when(ready == 0 && !d.from_settings, |s| {
                s.child(
                    self.settings_control("skip", cx, Self::start_welcome)
                        .tab_index(0)
                        .track_focus(&d.control(&"skip".into(), cx).tab_stop(!importing))
                        .when(importing, |s| s.opacity(0.5).cursor_default())
                        .text_color(self.dim())
                        .rounded(px(0.))
                        .h(px(24.))
                        .text_size(px(16.))
                        .hover(|s| s.underline())
                        .child("Start without an agent"),
                )
            })
            .child(
                self.settings_control("start", cx, move |this, w, cx| {
                    if (ready > 0 || this.preferences.discovery.from_settings) && !importing {
                        this.start_welcome(w, cx);
                    }
                })
                .tab_index(0)
                .track_focus(
                    &d.control(&"start".into(), cx)
                        .tab_stop((ready > 0 || d.from_settings) && !importing),
                )
                .h(px(32.))
                .px(px(12.))
                .when(narrow, |s| s.h(px(36.)).text_size(px(16.)))
                .bg(self.settings_accent())
                .text_color(rgb(0xffffff))
                .when((ready == 0 && !d.from_settings) || importing, |s| {
                    s.opacity(0.64).cursor_default()
                })
                .child(d.start_label(&self.state.projects)),
            );
        let footer = row()
            .mt(px(24.))
            .justify_between()
            .flex_none()
            .gap(px(12.))
            .flex_wrap()
            .child(div().when(!show_projects, |s| {
                s.text_color(self.dim())
                    .opacity(0.6)
                    .child("Projects · after your first agent is ready")
            }))
            .child(footer_actions);
        let notice = row()
            .mt(px(32.))
            .flex_none()
            .flex_wrap()
            .gap_x(px(3.))
            .text_size(px(11.))
            .line_height(px(18.))
            .text_color(self.dim())
            .opacity(0.7)
            .children("This native build does not collect product analytics. For the original app, see the"
                .split_whitespace().map(|word| div().flex_none().child(word)))
            .child(self.settings_control("privacy", cx, |_, _, cx| cx.open_url(PRIVACY))
                .h(px(18.)).rounded(px(0.)).font_weight(FontWeight::NORMAL)
                .underline().child("privacy policy."));
        if chat_provider.is_none() {
            content = content.child(footer).child(spacer()).child(notice);
        }
        let root_focus = d.control(&"welcome-page".into(), cx).tab_stop(false);
        col()
            .id("welcome-root")
            .track_focus(&root_focus)
            .capture_key_down(cx.listener(|this, e: &KeyDownEvent, w, cx| {
                if e.keystroke.key == "escape" && this.escape_welcome(w, cx) {
                    cx.stop_propagation();
                    w.prevent_default();
                }
            }))
            .size_full()
            .relative()
            .child(
                row()
                    .h(px(52.))
                    .flex_none()
                    .justify_end()
                    .child(drag_region(cx))
                    .child(self.controls(cx)),
            )
            .child(
                col()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .child(
                        col()
                            .id("welcome-page")
                            .tab_group()
                            .track_scroll(&d.scroll)
                            .overflow_y_scroll()
                            .flex_1()
                            .min_h_0()
                            .items_center()
                            .when(cfg!(target_os = "linux"), |s| s.line_height(px(40.)))
                            .child(content.line_height(px(20.))),
                    )
                    .child(settings_scrollbar(&d.scroll)),
            )
            .when_some(self.preferences.dialog, |view, d| {
                view.child(self.settings_dialog(d, window, cx))
            })
    }
}

pub(super) fn provider_url(name: &str) -> &'static str {
    match name {
        "Claude" => "https://code.claude.com/docs/en/setup",
        "Codex" => "https://developers.openai.com/codex/cli/",
        "Antigravity" => "https://antigravity.google/",
        "OpenCode" => "https://opencode.ai/docs/",
        "Kiro" => "https://kiro.dev/cli/",
        "Pi" => "https://pi.dev/",
        "Grok Build" => "https://x.ai/",
        _ => "https://agentclientprotocol.com/get-started/agents",
    }
}
