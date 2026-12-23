use super::*;

const WIZARD: &[&str] = &[
    "Codex",
    "Claude",
    "Grok Build",
    "OpenCode",
    "Antigravity",
    "Muse Code",
    "Pi",
];
const EXTRA: &[&str] = &["fx", "Kiro"];

pub(super) fn scroll_provider_pane(content: Div, handle: &ScrollHandle) -> Div {
    let scroll = handle.clone();
    content
        .flex_none()
        .line_height(px(20.))
        .on_scroll(move |event, window, cx| {
            // Consume the wheel while this pane can move. At either
            // edge let the enclosing Settings page take the wheel.
            let line = if cfg!(target_os = "linux") {
                px(40.)
            } else {
                px(20.)
            };
            let offset = scroll.offset();
            let y =
                (offset.y + event.delta.pixel_delta(line).y).clamp(-scroll.max_offset().y, px(0.));
            if y != offset.y {
                scroll.set_offset(point(offset.x, y));
                cx.stop_propagation();
                window.refresh();
            }
        })
}

impl Workspace {
    // Reveal the target in the inner list or editor first. The page then
    // sees its updated position, including any clipping by the settings header.
    pub(super) fn provider_focus_marker(
        &self,
        handle: &FocusHandle,
        model: bool,
    ) -> Option<AnyElement> {
        let state = &self.preferences.runtime;
        if !state.reveal || state.focus.as_ref() != Some(handle) {
            return None;
        }
        Some(self.provider_scroll_marker(model, false))
    }

    pub(super) fn provider_scroll_marker(&self, model: bool, new_model: bool) -> AnyElement {
        let state = &self.preferences.runtime;
        let split = state.split;
        let inner = if split {
            Some(state.editor_scroll.clone())
        } else if model {
            Some(self.preferences.models.scroll.clone())
        } else {
            None
        };
        let page = self.preferences.scroll.clone();
        canvas(
            move |mut bounds, window, _| {
                // A just-opened model field can extend the scroll range
                // during this layout. Read the final limits next frame.
                window.on_next_frame(move |window, _| {
                    for scroll in inner.iter().chain([&page]) {
                        let view = scroll.bounds();
                        let offset = scroll.offset();
                        // The split editor should move just far enough to
                        // show a new field without jumping to the next section.
                        let shift = if !(new_model && split)
                            && (bounds.bottom() <= view.top() || bounds.top() >= view.bottom())
                        {
                            view.center().y - bounds.center().y
                        } else {
                            (view.top() - bounds.top()).max(px(0.))
                                + (view.bottom() - bounds.bottom()).min(px(0.))
                        };
                        let y = (offset.y + shift).clamp(-scroll.max_offset().y, px(0.));
                        if y != offset.y {
                            bounds.origin.y += y - offset.y;
                            scroll.set_offset(point(offset.x, y));
                            window.refresh();
                        }
                    }
                });
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
        .into_any_element()
    }

    pub(super) fn provider_button(
        &self,
        button: Stateful<Div>,
        id: &'static str,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let focus = self.preferences.discovery.control(&id.into(), cx);
        button
            .track_focus(&focus)
            .tab_index(0)
            .relative()
            .children(self.provider_focus_marker(&focus, false))
    }

    pub(super) fn set_provider_enabled(&mut self, name: &str, enabled: bool) {
        if matches!(name, "Codex" | "Claude") {
            self.state
                .options
                .preferences
                .insert(format!("provider-modified.{name}"), "true".into());
        }
        self.configure_agent(name, enabled);
    }

    pub(in crate::ui) fn provider_setup_message(&self, p: &Provider) -> String {
        if let Some(failure) = self.provider_failure(p) {
            return failure;
        }
        if !p.installed {
            return match (p.driver_name(), p.executable.as_str()) {
                ("Claude", "claude") => "Claude Agent CLI (`claude`) was not found on PATH.",
                ("Codex", "codex") => "Could not start Codex CLI (`codex`). Check Settings → Providers → Codex → Binary path on the server. Installing ChatGPT or Codex desktop may not add codex to PATH.",
                ("Pi", "pi") => "Pi CLI (`pi`) was not found on PATH.",
                _ => "CLI not detected on PATH.",
            }
            .to_owned();
        }
        if p.driver_name() == "Claude" {
            if self.client.local.is_some()
                && !p.custom
                && !p.health.overrides_claude_home
                && let Ok(config_dir) = std::env::var("CLAUDE_CONFIG_DIR")
                && !config_dir.is_empty()
                && let Ok(cwd) = std::env::current_dir()
            {
                return format!(
                    "Claude could not authenticate. Sign in to Claude Code in this provider's settings, or run `claude auth login` on this environment's machine from {cwd:?}, with CLAUDE_CONFIG_DIR set to {config_dir:?}, then start a new thread. For API-key authentication, check this instance's configured credentials."
                );
            }
            return "Claude Code is not signed in. Sign in to Claude Code in this provider's settings, or run `claude auth login`, then try again.".to_owned();
        }
        let hint = "Codex CLI is not signed in. Sign in from Codex's provider settings, or run `codex login`";
        // A connected server and additional instances can have their own
        // homes. Only quote a path known to be used by the local CLI.
        if self.client.local.is_some()
            && !p.custom
            && !p.health.overrides_codex_home
            && let Ok(home) = std::env::var("CODEX_HOME")
            && std::path::Path::new(&home).is_absolute()
        {
            return format!("{hint} with CODEX_HOME set to {home:?}.");
        }
        format!("{hint}.")
    }

    fn provider_status(&self, p: &Provider, detail: bool) -> Div {
        let error = Some(rgb(0xff3b44));
        let (headline, message, color) = if !self.provider_enabled(&p.name) {
            ("Disabled", None, None)
        } else if let Some(message) = self.provider_failure(p) {
            ("Unavailable", Some(message), error)
        } else if !p.installed {
            ("Not found", Some(self.provider_setup_message(p)), error)
        } else if p.health.checking && p.health.checked_at == 0 {
            ("Checking…", None, None)
        } else if p.health.auth_unknown {
            (
                "Needs attention",
                Some(
                    "The provider is installed, but the server could not fully verify it."
                        .to_owned(),
                ),
                Some(rgb(0xf5a623)),
            )
        } else if p.driver_name() == "Claude" && p.health.custom_endpoint && p.ready {
            ("Authenticated · Custom API endpoint", None, None)
        } else if p.driver_name() == "Claude" && p.ready {
            ("Authenticated", None, None)
        } else if p.ready || !matches!(p.driver_name(), "Codex" | "Claude") {
            ("Available", None, None)
        } else {
            (
                "Not authenticated",
                Some(self.provider_setup_message(p)),
                error,
            )
        };
        let status = row()
            .items_start()
            .min_w_0()
            .gap_x(px(6.))
            .text_size(px(12.))
            .line_height(px(if detail { 16.5 } else { 18. }))
            .text_color(if detail {
                self.dim()
            } else {
                self.dim().opacity(0.8)
            })
            .when_some(color, |s, color| {
                s.child(
                    div()
                        .flex_none()
                        .mt(px(6.))
                        .size(px(6.))
                        .rounded_full()
                        .bg(color),
                )
            });
        if detail {
            return status
                .flex_wrap()
                .child(div().child(self.settings_text(headline)))
                .when_some(message, |s, text| {
                    s.child(
                        div()
                            .min_w_0()
                            .child(self.settings_text(format!("· {text}"))),
                    )
                });
        }
        let line = match message {
            Some(text) => format!("{headline} · {text}"),
            None => headline.to_string(),
        };
        status.child(
            div()
                .flex_1()
                .min_w_0()
                .text_ellipsis()
                .line_clamp(2)
                .max_h(px(36.))
                .overflow_hidden()
                .child(self.settings_text(line)),
        )
    }

    fn provider_version(&self, v: &str) -> Div {
        let label = if v.starts_with(|c: char| c.is_ascii_digit()) {
            format!("v{v}")
        } else {
            v.to_owned()
        };
        small()
            .font_family(if cfg!(target_os = "macos") {
                "Menlo"
            } else {
                "DejaVu Sans Mono"
            })
            .text_color(self.dim())
            .child(label)
    }

    fn provider_name_control(&self, name: &str, window: &Window, cx: &Context<Self>) -> Div {
        let stacked = self.preferences.stacked;
        row()
            .when(stacked, |s| s.w_full())
            // Align the color popover's origin with the editor's inner border.
            .when(self.preferences.runtime.split, |s| s.relative().top(px(1.)))
            .when(!self.preferences.runtime.split && !stacked, |s| {
                s.mr(px(1.))
            })
            .gap(px(8.))
            .child(self.color_control(name, window, cx))
            .child(
                self.process_setting("label", name, window, cx)
                    .when(stacked, |s| s.flex_1().min_w_0()),
            )
    }

    fn close_provider_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.preferences.dialog = None;
        if let Some(form) = &self.preferences.wizard
            && let Some(origin) = &form.origin
        {
            origin.focus(window, cx);
        }
        if self.preferences.adding_provider.is_none() {
            self.preferences.wizard = None;
        }
    }

    pub(super) fn provider_wizard_key(
        &mut self,
        key: &str,
        shift: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(form) = &mut self.preferences.wizard else {
            return false;
        };
        if form.accent.open {
            if key == "escape" {
                form.accent.open = false;
            } else if !form.accent.key(key, shift, w, cx) {
                return false;
            }
            if !form.accent.open {
                form.restore_accent_focus(w, cx);
            }
        } else if key == "escape" {
            if !shift
                && form.search.read(cx).focus_handle(cx).is_focused(w)
                && !form.search.read(cx).value().is_empty()
            {
                form.search
                    .update(cx, |field, cx| field.set_value("", w, cx));
            } else {
                self.close_provider_dialog(w, cx);
            }
        } else if key == "tab" {
            // Inputs and buttons share GPUI's tab order inside this modal.
            if shift {
                w.focus_prev(cx);
            } else {
                w.focus_next(cx);
            }
            if (form.viewport.is_focused(w) && form.scroll.max_offset().y == px(0.))
                || (form.result_viewport.is_focused(w) && form.results.max_offset().y == px(0.))
            {
                if shift {
                    w.focus_prev(cx)
                } else {
                    w.focus_next(cx)
                }
            }
            if !form.root.contains_focused(w, cx) {
                if shift {
                    form.primary.focus(w, cx);
                } else {
                    form.close.focus(w, cx);
                }
            }
        } else if form.viewport.is_focused(w) || form.result_viewport.is_focused(w) {
            let area = if form.viewport.is_focused(w) {
                &form.scroll
            } else {
                &form.results
            };
            let page = area.bounds().size.height * 0.875;
            let offset = area.offset().y;
            let y = match key {
                "up" => offset + px(40.),
                "down" => offset - px(40.),
                "pageup" => offset + page,
                "pagedown" => offset - page,
                "home" => px(0.),
                "end" => -area.max_offset().y,
                _ => return false,
            };
            area.set_offset(point(px(0.), y.clamp(-area.max_offset().y, px(0.))));
        } else if form.step == 0
            && matches!(key, "left" | "right" | "up" | "down")
            && let Some(group) = form.radio.iter().position(|h| h.is_focused(w))
        {
            let choices = if group == 0 { WIZARD } else { EXTRA };
            let current = choices
                .iter()
                .position(|&name| !form.manual && name == form.provider)
                .unwrap_or(0);
            let delta = if matches!(key, "up" | "left") {
                choices.len() - 1
            } else {
                1
            };
            form.last_focus.set(None);
            form.provider = choices[(current + delta) % choices.len()];
            form.login = false;
            form.manual = false;
            form.error = None;
        } else if key == "enter"
            && form.step == 1
            && !form.manual
            && [&form.label, &form.id]
                .iter()
                .any(|field| field.read(cx).focus_handle(cx).is_focused(w))
        {
            self.provider_advance(w, cx);
        } else {
            return false;
        }
        cx.notify();
        true
    }

    pub(super) fn provider_dialog(&self, window: &Window, cx: &Context<Self>) -> Stateful<Div> {
        let phone = window.viewport_size().width < px(640.);
        let control_height = px(if phone { 32. } else { 28. });
        let close = Self::close_provider_dialog;
        let wizard = self
            .preferences
            .wizard
            .as_ref()
            .expect("a provider form is open");
        let current = wizard.provider;
        let focus = window.focused(cx);
        let reveal =
            wizard.last_focus.replace(focus.clone()) != focus && window.last_input_was_keyboard();
        let step = wizard.step;
        let pending = self.preferences.adding_provider.is_some();
        let selected = self.state.providers.iter().find(|p| p.name == current);
        let built_in = selected.is_some();
        let more = wizard.more;
        let manual = wizard.manual;
        let codex = !manual && current == "Codex";
        let mut tabs = row()
            .h(px(46.))
            .flex_none()
            .rounded(px(12.))
            .p(px(5.))
            .bg(self.surface())
            .gap(px(4.));
        for (index, text) in ["Provider", "Identity", "Config"]
            .iter()
            .enumerate()
            .take(if manual { 2 } else { 3 })
        {
            let blocked = step == 0 && !manual && !built_in && index > 0;
            tabs = tabs.child(
                self.settings_control(
                    format!("provider-step-{index}"),
                    cx,
                    move |this, win, cx| {
                        if pending || index == step || blocked {
                            return;
                        }
                        if index < step {
                            if let Some(wizard) = &mut this.preferences.wizard {
                                wizard.step = index;
                                wizard.error = None;
                                wizard.scroll.set_offset(Point::default());
                            }
                        } else if !manual || index == 1 {
                            this.provider_advance(win, cx);
                            if index == 2
                                && step == 0
                                && this
                                    .preferences
                                    .wizard
                                    .as_ref()
                                    .is_some_and(|w| w.step == 1)
                            {
                                this.provider_advance(win, cx);
                            }
                        }
                    },
                )
                .when(blocked, |s| s.opacity(0.5).cursor_default())
                .when(index == 0, |s| s.track_focus(&wizard.first_step))
                .aria_label(*text)
                .when(!phone, |s| s.justify_start())
                .flex_1()
                .font_weight(weight())
                .h_full()
                .gap(px(8.))
                .px(px(8.))
                .rounded(px(8.))
                .when(index == step, |s| {
                    s.bg(if self.state.options.light {
                        self.over()
                    } else {
                        rgb(0x111111)
                    })
                    .border_1()
                    .border_color(self.edge())
                })
                .when(index != step, |s| s.text_color(self.dim()))
                .child(
                    row()
                        .justify_center()
                        .size(px(22.))
                        .rounded_full()
                        .border_1()
                        .border_color(self.edge())
                        .bg(self.over())
                        .when(index == step, |s| {
                            s.text_color(self.settings_accent())
                                .border_color(rgba(0x346bf16e))
                                .bg(rgba(0x346bf122))
                        })
                        .when(index < step, |s| {
                            s.bg(self.settings_accent())
                                .child(icon("check").size(px(14.)).text_color(rgb(0xffffff)))
                        })
                        .when(index >= step, |s| s.child((index + 1).to_string())),
                )
                .when(!phone, |s| s.child(*text)),
            );
        }
        let header = col()
            .flex_none()
            .gap(px(8.))
            .px(px(24.))
            .pt(px(24.))
            .pb(px(if phone { 14. } else { 9. }))
            .border_b_1()
            .border_color(self.settings_line())
            .child(
                row()
                    .h(px(28.))
                    .justify_between()
                    .child(title("Add provider").text_size(px(20.))),
            )
            .child(
                self.settings_click("close-provider", cx, close)
                    .track_focus(&wizard.close)
                    .absolute()
                    .top(px(10.))
                    .right(px(10.))
                    .size(px(30.))
                    .aria_label("Close")
                    .text_color(self.dim())
                    .child(icon("x")),
            )
            .child(div().text_color(self.dim()).child(format!(
                "Add an account or configure a provider on {}.",
                self.machine()
            )))
            .child(tabs);
        let entry = |name: &'static str| {
            let active = name == current && !manual;
            let group = usize::from(EXTRA.contains(&name));
            let choices = if group == 0 { WIZARD } else { EXTRA };
            let stop = active || (name == choices[0] && (manual || !choices.contains(&current)));
            self.settings_click(format!("driver-{name}"), cx, move |this, _, _| {
                if let Some(form) = &mut this.preferences.wizard {
                    form.provider = name;
                    form.login = false;
                    form.error = None;
                    form.manual = false;
                }
            })
            .tab_stop(stop)
            .when(stop, |s| s.track_focus(&wizard.radio[group]))
            .when(!phone, |s| s.flex_1())
            .when(phone, |s| s.w_full().flex_none())
            .min_w_0()
            .h(px(46.))
            .justify_start()
            .border_1()
            .border_color(self.settings_line())
            .bg(self.surface())
            .px(px(10.))
            .gap(px(10.))
            .when(active, |s| {
                s.border_2()
                    .border_color(self.settings_accent())
                    .bg(rgba(0x346bf125))
            })
            .child(self.logo(name, 16.))
            .child(name)
            .child(spacer())
            .when(name == "Kiro", |s| {
                s.child(
                    small()
                        .bg(rgba(0xffbb3b24))
                        .rounded(px(4.))
                        .px(px(4.))
                        .text_size(px(10.))
                        .line_height(px(16.))
                        .text_color(rgb(0xffbb3b))
                        .child("Early Access"),
                )
            })
            .when(active, |s| {
                s.child(
                    row()
                        .justify_center()
                        .size(px(20.))
                        .rounded_full()
                        .bg(self.settings_accent())
                        .child(icon("check").size(px(13.)).text_color(rgb(0xffffff))),
                )
            })
        };
        let mut form = col()
            .id("provider-form")
            .track_focus(&wizard.viewport)
            .tab_index(0)
            .focus_visible(|s| s.shadow(self.inset_focus_ring(0.)))
            .track_scroll(&wizard.scroll)
            .overflow_y_scroll()
            .min_h_0()
            .px(px(24.))
            .pt(px(if step == 0 { 19. } else { 18. }))
            .pb(px(if step == 1 && manual { 62. } else { 18. }))
            .gap(px(if step == 0 { 10. } else { 0. }))
            .bg(if self.state.options.light {
                self.bg()
            } else {
                rgb(0x060606)
            });
        let field = |state: &Entity<InputState>| self.provider_field(state, window, cx);
        let id_error = (step == 1 && wizard.error.is_some())
            .then(|| wizard.id_error(cx))
            .flatten();
        if step == 1 {
            form = form
                .child(
                    self.provider_row(
                        window,
                        "Label",
                        "Shown in the provider list.",
                        field(&wizard.label),
                    )
                    .min_h(px(70.)),
                )
                .child(
                    self.provider_row_layout(window)
                        .child(
                            self.provider_row_label(
                                window,
                                "Instance ID",
                                "Letters, digits, '-' or '_'.",
                            )
                            .when_some(
                                id_error.clone(),
                                |s, message| {
                                    s.child(small().text_color(rgb(0xf54848)).child(message))
                                },
                            ),
                        )
                        .child(
                            field(&wizard.id)
                                .when(id_error.is_some(), |s| s.border_color(rgb(0xa13939))),
                        )
                        .min_h(px(70.)),
                )
                .child(
                    self.provider_row(
                        window,
                        "Accent color",
                        "Optional marker shown in the picker.",
                        self.provider_accent(&wizard.accent, window, cx),
                    )
                    .min_h(px(70.)),
                );
        } else if step == 2 {
            for (key, input) in &wizard.runtime {
                let (label,detail)=match *key {
                    "binary"=>("Binary path",format!("Path to the {current} binary used by this instance.")),
                    "home" if current=="Claude"=>("CLAUDE_CONFIG_DIR path","Custom Claude home and config directory. Keeps .claude.json and .claude separate.".into()),
                    "home" if current=="Pi"=>("PI_CODING_AGENT_DIR path","Custom Pi agent directory for settings, auth, models, and sessions.".into()),
                    "compact"=>("Auto-compact after","Compact after 100,000 to 1,000,000 tokens. Leave empty to use Claude’s default.".into()),
                    "args" if current=="Claude"=>("Launch arguments","Additional CLI arguments passed on session start.".into()),
                    "home"=>("CODEX_HOME path","Custom Codex home and config directory.".into()),
                    "shadow"=>("Shadow home path","Account-specific Codex home. Keeps auth.json separate while sharing state from CODEX_HOME.".into()),
                    _ if current=="Codex"=>("Launch arguments","Additional CLI arguments passed to codex app-server on session start.".into()),
                    _=>("Launch arguments",format!("Additional CLI arguments passed to {current} on session start.")),
                };
                form = form.child(
                    self.provider_row(window, label, detail, field(input))
                        .min_h(px(if *key == "shadow" { 89. } else { 70. })),
                );
                if *key == "compact" {
                    let width = if window.viewport_size().width < px(560.) {
                        (unscale_px(window.viewport_size().width) - 72.).max(0.)
                    } else {
                        264.
                    };
                    let key = "wizard-compaction";
                    let focused = self
                        .preferences
                        .discovery
                        .control(&key.into(), cx)
                        .is_focused(window);
                    let choice = self
                        .choice(
                            key,
                            &wizard.idle_compaction,
                            provider_advanced::INSTANCE_IDLE_OPTIONS,
                            width,
                            cx,
                        )
                        .when(reveal && focused, |s| wizard.reveal(s));
                    form = form.child(self.provider_row(
                        window,
                        "Compact idle threads",
                        provider_advanced::INSTANCE_IDLE_DETAIL,
                        choice,
                    ));
                }
            }
        } else {
            form = form.child(div().font_weight(weight()).child("Provider"));
            for pair in WIZARD.chunks(if phone { 1 } else { 2 }) {
                let stop = if manual || !WIZARD.contains(&current) {
                    WIZARD[0]
                } else {
                    current
                };
                form = form.child(
                    row()
                        .flex_none()
                        .gap(px(10.))
                        .children(pair.iter().map(|n| entry(n)))
                        .when(!phone && pair.len() == 1, |s| s.child(spacer()))
                        .when(
                            reveal && pair.contains(&stop) && wizard.radio[0].is_focused(window),
                            |s| wizard.reveal(s),
                        ),
                );
            }
            if (!more || !self.welcome) && codex {
                form = form.child(
                    row().h(px(18.)).px(px(8.)).child(
                        small()
                            .text_color(self.dim())
                            .child("Connect a ChatGPT account instead"),
                    ),
                );
            }
            if codex && wizard.login {
                let command = if wizard.auth == "API key" {
                    "codex login --with-api-key"
                } else {
                    "codex login"
                };
                let buttons = row()
                    .gap(px(8.))
                    .child(self.choice(
                        "wizard-login",
                        &wizard.auth,
                        &["ChatGPT account", "API key"],
                        166.,
                        cx,
                    ))
                    .child(
                        self.border_button("copy-provider-login", Act::Copy(command.into()), cx)
                            .child("Copy command"),
                    )
                    .child(
                        self.settings_button("check-codex", cx, |this, _, _| {
                            this.request(Request::RefreshProviders)
                        })
                        .child("Rescan"),
                    );
                form = form.child(self.settings_row("Run in a private terminal", command, buttons));
            }
            form = form.child(
                row().h(px(26.)).flex_none().child(
                    self.settings_click("toggle-more", cx, move |this, _, cx| {
                        if let Some(form) = &mut this.preferences.wizard {
                            form.more = !more;
                            form.manual = false;
                            form.error = None;
                        }
                        if !more {
                            this.load_registry(cx);
                        }
                    })
                    .text_size(px(12.))
                    .px(px(8.))
                    .text_color(self.dim())
                    .child(if more { "Show less" } else { "Show more" })
                    .child(icon(if more { "chevron-up" } else { "chevron-down" }).size(px(12.))),
                ),
            );
            if more {
                form = form
                    .child(
                        row()
                            .gap(px(10.))
                            .flex_none()
                            .when(phone, |s| s.flex_col())
                            .child(entry("fx"))
                            .child(entry("Kiro"))
                            .when(reveal && wizard.radio[1].is_focused(window), |s| {
                                wizard.reveal(s)
                            }),
                    )
                    .child(
                        row()
                            .gap(px(12.))
                            .py(px(5.))
                            .flex_none()
                            .child(div().h(px(1.)).flex_1().bg(self.settings_line()))
                            .child(
                                small()
                                    .text_color(self.dim())
                                    .child("Or choose from ACP Registry"),
                            )
                            .child(div().h(px(1.)).flex_1().bg(self.settings_line())),
                    );
                if manual {
                    form = form.child(self.acp_fields(wizard, window, cx));
                } else {
                    form = form.child(self.registry_list(wizard, window, cx));
                }
            }
        }
        let footer = row()
            .flex_none()
            .when(!phone, |s| s.h(px(60.)))
            .when(phone, |s| {
                s.flex_col_reverse()
                    .items_stretch()
                    .py(px(16.))
                    .text_size(px(16.))
            })
            .px(px(24.))
            .justify_end()
            .gap(px(8.))
            .border_t_1()
            .border_color(self.settings_line())
            .when_some(
                wizard.error.clone().filter(|_| id_error.is_none()),
                |s, msg| s.child(small().flex_1().text_color(rgb(0xf57878)).child(msg)),
            )
            .when(step == 0, |s| {
                s.child(
                    self.settings_click("dismiss", cx, close)
                        .h(control_height)
                        .text_color(self.dim())
                        .px(px(8.))
                        .child("Cancel"),
                )
            })
            .when(step > 0 && !pending, |s| {
                s.child(
                    self.settings_button("provider-back", cx, |this, _, _| {
                        if let Some(form) = &mut this.preferences.wizard {
                            form.step = form.step.saturating_sub(1);
                            form.error = None;
                            form.scroll.set_offset(Point::default());
                        }
                    })
                    .h(control_height)
                    .child("Back"),
                )
            })
            .when(step == 0 && codex, |s| {
                s.child(
                    self.settings_button("custom", cx, move |this, w, cx| {
                        if built_in {
                            this.provider_advance(w, cx);
                        } else if let Some(form) = &mut this.preferences.wizard {
                            form.more = true;
                            form.manual_source(false, w, cx);
                            form.scroll.scroll_to_bottom();
                        }
                    })
                    .h(control_height)
                    .child("Configure manually"),
                )
            })
            .child(
                self.settings_control("use-provider", cx, move |this, win, cx| {
                    if manual || step > 0 || (built_in && !codex) {
                        this.provider_advance(win, cx);
                    } else if codex {
                        if let Some(form) = &mut this.preferences.wizard {
                            form.login = !form.login;
                        }
                    } else {
                        cx.open_url(welcome::provider_url(current));
                    }
                })
                .h(control_height)
                .track_focus(&wizard.primary)
                .px(px(10.))
                .text_color(rgb(0xffffff))
                .bg(self.settings_accent())
                .hover(|s| s.bg(self.settings_accent().opacity(0.9)))
                .child(if pending {
                    "Adding…".to_string()
                } else if step == 2 || (manual && step == 1) {
                    "Add instance".into()
                } else if manual || step == 1 || (built_in && !codex) {
                    "Next".into()
                } else if codex {
                    "Sign in to Codex".into()
                } else {
                    "Installation instructions".into()
                }),
            );
        col()
            .id("provider-dialog")
            .absolute()
            .inset_0()
            .when(!phone, |s| s.p(px(16.)))
            .when(phone, |s| s.pt(px(48.)))
            .occlude()
            .bg(self.dialog_tint(true, 0x000000b0))
            .items_center()
            .justify_center()
            .when(phone, |s| s.justify_end())
            .on_click(cx.listener(|this, _, win, cx| {
                cx.stop_propagation();
                this.close_provider_dialog(win, cx);
                cx.notify();
            }))
            .child(
                col()
                    .id("provider-modal")
                    .tab_group()
                    .track_focus(&wizard.root)
                    .w(px(768.))
                    .max_w_full()
                    .max_h_full()
                    .overflow_hidden()
                    .bg(self.bg())
                    .when(!phone, |s| s.rounded(px(16.)).border_1())
                    .when(phone, |s| s.border_t_1())
                    .border_color(self.edge())
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(header)
                    .child(
                        col()
                            .relative()
                            .overflow_hidden()
                            .min_h_0()
                            .child(form)
                            .child(
                                navigation::settings_scrollbar(&wizard.scroll)
                                    .mode(gpui_kit::component::scroll::ScrollbarMode::Scrolling),
                            ),
                    )
                    .child(footer),
            )
            .when(
                self.preferences
                    .picker
                    .as_ref()
                    .is_some_and(|p| p.key == "wizard-compaction"),
                |s| {
                    s.child(
                        div()
                            .id("provider-choice-dismiss")
                            .absolute()
                            .inset_0()
                            .occlude()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.preferences.picker = None;
                                cx.stop_propagation();
                                cx.notify();
                            })),
                    )
                },
            )
    }

    pub(super) fn provider_updates(&self, all: bool) -> Vec<&'static str> {
        let selected = self.preferences.provider.as_deref().unwrap_or("Codex");
        let mut targets = self
            .state
            .providers
            .iter()
            .filter(|p| {
                !p.custom
                    && self.provider_enabled(&p.name)
                    && (all || p.name == selected)
                    && p.installed
                    && p.health.latest.is_some()
            })
            .filter_map(|p| match p.driver_name() {
                "Codex" => Some("codex"),
                "Claude" => Some("claude"),
                _ => None,
            })
            .collect::<Vec<_>>();
        targets.sort_unstable();
        targets.dedup();
        targets
    }

    pub(super) fn install_provider_updates(&mut self, all: bool, cx: &mut Context<Self>) {
        let targets = self.provider_updates(all);
        if self.client.remote
            || self.disconnected
            || self.preferences.updating
            || targets.is_empty()
        {
            return;
        }
        if self.state.threads.iter().any(|t| {
            t.has_live_provider()
                && targets.iter().any(|exe| {
                    self.driver_for(&t.selection.provider)
                        .eq_ignore_ascii_case(exe)
                })
        }) {
            self.preferences.update_result = Some(
                "Finish or stop active and background work before updating these agents.".into(),
            );
            return;
        }
        self.preferences.updating = true;
        self.preferences.update_result = None;
        let job = tokio::spawn(async move {
            let mut failed = Vec::new();
            for exe in targets {
                use std::process::Stdio;
                let run = tokio::time::timeout(
                    std::time::Duration::from_secs(120),
                    tokio::process::Command::new(exe)
                        .arg("update")
                        .env_remove("G3_TOKEN")
                        .env_remove("G3_READ_TOKEN")
                        .stdin(Stdio::null())
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .kill_on_drop(true)
                        .status(),
                )
                .await;
                if !matches!(run,Ok(Ok(status)) if status.success()) {
                    failed.push(format!("{exe} update"));
                }
            }
            failed
        });
        cx.spawn(async move |weak, cx| {
            let result = job.await;
            let _ = weak.update(cx, |this, cx| {
                this.preferences.updating = false;
                this.preferences.update_result = Some(match result {
                    Ok(failed) if failed.is_empty() => {
                        "Update command finished. Checking installed versions…".to_owned()
                    }
                    Ok(failed) => format!(
                        "Update failed. Run {} in a terminal for details.",
                        failed.join(", ")
                    ),
                    Err(_) => "The update could not be completed.".to_owned(),
                });
                this.request(Request::RefreshProviders);
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn provider_preferences(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Div> {
        if !self.preferences.checked && self.pref_on("provider-checks", true) {
            self.preferences.checked = true;
            self.request(Request::RefreshProviders);
        }
        let initial = self
            .preferences
            .provider
            .as_deref()
            .filter(|name| self.state.providers.iter().any(|p| &p.name == name))
            .unwrap_or("Codex")
            .to_owned();
        self.load_runtime_fields(&initial);
        self.prepare_provider_inputs(&initial, window, cx);
        // T3's 48rem container query is on the section, inside the modal
        // border but outside the card and its horizontal row padding.
        let split = self.preferences.row_width + 34. >= 768.;
        if self.preferences.runtime.split != split {
            self.provider_layout_changed();
        }
        self.preferences.runtime.split = split;
        let focus = window.focused(cx);
        let state = &mut self.preferences.runtime;
        state.reveal = window.last_input_was_keyboard() && state.focus != focus;
        state.focus = focus;
        let filter = self.settings_input("filter-models", "Filter models", window, cx);
        let mut display = self
            .state
            .providers
            .iter()
            .filter(|p| {
                p.custom
                    || matches!(p.name.as_str(), "Codex" | "Claude")
                    || self.provider_enabled(&p.name)
            })
            .collect::<Vec<_>>();
        display.sort_by_key(|p| match p.name.as_str() {
            "Codex" => 0,
            "Claude" => 1,
            _ => 2,
        });
        let checking = display.iter().any(|p| p.health.checking);
        let can_update =
            !self.client.remote && !self.disconnected && self.pref_on("provider-checks", true);
        let updated = display
            .iter()
            .map(|p| p.health.checked_at)
            .max()
            .unwrap_or_default();
        let status = if checking {
            "Checking…".to_owned()
        } else if updated == 0 {
            "Rescan".to_owned()
        } else {
            self.localized("Checked {time}")
                .replace("{time}", &self.relative_time(updated))
        };
        let heading = self
            .settings_heading("Providers")
            .child(
                self.settings_click("new-provider", cx, |this, w, cx| {
                    this.show_provider_dialog(false, w, cx)
                })
                .aria_label("Add provider")
                .tooltip(|w, cx| kit::component::tooltip::Tooltip::new("Add provider").build(w, cx))
                .size(px(28.))
                .child(icon("plus").size(px(14.))),
            )
            .child(spacer())
            .when(can_update && !self.provider_updates(true).is_empty(), |s| {
                let targets = display
                    .iter()
                    .filter(|p| {
                        !p.custom
                            && self.provider_enabled(&p.name)
                            && p.health.latest.is_some()
                            && p.installed
                            && matches!(p.driver_name(), "Codex" | "Claude")
                    })
                    .map(|p| {
                        self.preference(&format!("provider-label.{}", p.name), &p.name)
                            .to_owned()
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                let hint = format!("{}: {targets}", self.machine());
                let bg = self.over();
                let fg = self.fg();
                s.child(
                    self.settings_control("provider-update-all", cx, |this, _, _| {
                        if !this.preferences.updating {
                            this.preferences.dialog = Some(Dialog::ProviderUpdate(true));
                        }
                    })
                    .text_color(self.dim())
                    .text_size(px(12.))
                    .font_weight(FontWeight::NORMAL)
                    .px(px(8.))
                    .h(px(24.))
                    .mr(px(12.))
                    .hover(move |s| s.bg(bg).text_color(fg))
                    .tooltip(move |w, cx| {
                        kit::component::tooltip::Tooltip::new(hint.clone()).build(w, cx)
                    })
                    .child(if self.preferences.updating {
                        "Updating…"
                    } else {
                        "Update all"
                    }),
                )
            })
            .child(
                self.settings_click("rescan", cx, move |this, _, _| {
                    if !checking {
                        this.request(Request::RefreshProviders);
                        this.preferences.checked = true;
                        this.preferences.update_result = None;
                    }
                })
                .text_size(px(12.))
                .font_weight(FontWeight::NORMAL)
                .text_color(self.dim())
                .child(icon("refresh-cw").size(px(13.)))
                .aria_label("Refresh provider status")
                .when(!self.preferences.phone, |s| s.child(status.clone()))
                .when(self.preferences.phone, |s| {
                    s.size(px(28.)).tooltip(move |w, cx| {
                        kit::component::tooltip::Tooltip::new(status.clone()).build(w, cx)
                    })
                }),
            );
        let selected = self
            .preferences
            .provider
            .as_deref()
            .and_then(|n| display.iter().find(|p| p.name == n).copied())
            .or_else(|| display.first().copied());
        let mut rows = Vec::new();
        for p in &display {
            let name = p.name.clone();
            let id = p.name.clone();
            let enabled = self.provider_enabled(&p.name);
            let selected = selected.is_some_and(|s| s.name == p.name);
            rows.push(
                div().child(
                    row()
                        .id(format!("provider-{name}"))
                        .tab_index(0)
                        .focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
                        .aria_label(format!("Select {name}"))
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, w, cx| {
                            cx.stop_propagation();
                            if this.preferences.runtime.name != id {
                                this.commit_runtime_fields(cx);
                                this.focus.focus(w, cx);
                            }
                            this.preferences.provider = Some(id.clone());
                            cx.notify();
                        }))
                        .px(self.settings_inset())
                        .min_h(px(72.))
                        .py(px(12.))
                        .gap(px(12.))
                        .when(!split && rows.is_empty(), |s| s.rounded_t(px(11.)))
                        .when(selected, |s| s.bg(self.fg().opacity(0.06)))
                        .when(!selected, |s| s.hover(|h| h.bg(self.over().opacity(0.25))))
                        .child(
                            row()
                                .flex_1()
                                .min_w_0()
                                .gap(px(12.))
                                .items_start()
                                .when(!enabled && !selected, |s| s.opacity(0.6))
                                .child(self.provider_badge(&name, self.logo(&name, 16.)))
                                .child(
                                    col()
                                        .min_w_0()
                                        .flex_1()
                                        .gap(px(2.))
                                        .child(
                                            row()
                                                .gap(px(8.))
                                                .line_height(px(20.))
                                                .child(
                                                    div().truncate().font_weight(weight()).child(
                                                        self.preference(
                                                            &format!("provider-label.{name}"),
                                                            &name,
                                                        )
                                                        .to_owned(),
                                                    ),
                                                )
                                                .when_some(p.version.as_deref(), |r, v| {
                                                    r.child(
                                                        self.provider_version(v)
                                                            .max_w(px(96.))
                                                            .truncate(),
                                                    )
                                                })
                                                .when(
                                                    enabled
                                                        && can_update
                                                        && p.health.latest.is_some(),
                                                    |s| {
                                                        s.child(
                                                            icon("circle-arrow-up")
                                                                .size(px(14.))
                                                                .text_color(self.dim()),
                                                        )
                                                    },
                                                ),
                                        )
                                        .child(self.provider_status(p, false)),
                                ),
                        )
                        .child(
                            self.settings_click(format!("enable-{name}"), cx, move |this, _, _| {
                                // Changing availability leaves the open editor in place.
                                this.set_provider_enabled(&name, !enabled);
                            })
                            .aria_label(format!(
                                "{} {}",
                                if enabled { "Disable" } else { "Enable" },
                                p.name
                            ))
                            .h(px(if self.preferences.phone { 22. } else { 18. }))
                            .rounded_full()
                            .child(self.toggle_track(enabled)),
                        ),
                ),
            );
        }
        rows.push(
            row().h(px(45.)).child(
                self.settings_click("add-provider", cx, |this, w, cx| {
                    this.show_provider_dialog(false, w, cx)
                })
                .size_full()
                .px(self.settings_inset())
                .justify_start()
                .rounded_none()
                .text_color(self.dim())
                .font_weight(FontWeight::NORMAL)
                .gap(px(12.))
                .child(icon("plus"))
                .child(self.settings_text("Add provider")),
            ),
        );
        let mut editor = col().flex_none();
        if let Some(p) = selected {
            let outer_width = self.preferences.row_width;
            let outer_stacked = self.preferences.stacked;
            if split {
                // The editor's row query also excludes both card borders.
                self.preferences.row_width -= 274.;
                self.preferences.stacked = self.preferences.row_width < 512.;
            }
            let enabled = self.provider_enabled(&p.name);
            let usage_key = format!("usage.show.{}", p.name);
            let usage = self.pref_on(&usage_key, false);
            let mut detail = col()
                .flex_none()
                .w_full()
                .px(self.settings_inset())
                .pt(px(16.))
                .pb(px(24.))
                .child(
                    row()
                        .gap(px(8.))
                        .h(px(28.))
                        .child(self.provider_badge(&p.name, self.logo(&p.name, 16.)))
                        .child(self.settings_title(
                            self.preference(&format!("provider-label.{}", p.name), &p.name)
                                .to_owned(),
                        ))
                        .child(spacer())
                        .when_some(p.version.as_deref(), |row, v| {
                            row.child(self.provider_version(v))
                        })
                        .when(enabled && can_update && p.health.latest.is_some(), |s| {
                            s.child(icon("circle-arrow-up").size(px(14.)).text_color(self.dim()))
                        })
                        .when(p.custom && !self.disconnected && self.state.client_scopes.is_none(), |s| {
                            let [trigger, cancel, _] = self.preferences.confirmation_controls
                                .get_or_init(|| std::array::from_fn(|_| cx.focus_handle().tab_stop(true)));
                            let cancel = cancel.clone();
                            let name = p.name.clone();
                            s.child(
                                self.settings_click("remove-agent", cx, move |this, w, cx| {
                                    this.preferences.runtime.removing = Some(name.clone());
                                    this.preferences.dialog = Some(Dialog::RemoveProvider);
                                    cancel.focus(w, cx);
                                })
                                .track_focus(trigger)
                                .aria_label("Remove provider instance")
                                .size(px(24.))
                                .text_color(self.dim())
                                .child(icon("trash-2").size(px(14.)))
                                .tooltip(|w, cx| kit::component::tooltip::Tooltip::new("Remove provider instance").build(w, cx))
                            )
                        })
                        .when_some(self.provider_reset_target(p), |s, name| {
                            s.child(
                                self.settings_click("reset-provider", cx, move |this, _, _| {
                                    this.preferences.dialog = Some(Dialog::ProviderReset(name));
                                })
                                .aria_label(format!("Reset {name} provider settings to default"))
                                .size(px(20.))
                                .child(icon("undo-2").size(px(12.)))
                                .tooltip(|w, cx| kit::component::tooltip::Tooltip::new("Reset to default").build(w, cx))
                            )
                        }),
                )
                .child(
                    col()
                        .mt(px(24.))
                        .mb(px(12.))
                        .gap(px(4.))
                        .child(div().font_weight(weight()).child(self.settings_text("Status")))
                        .child(self.provider_status(p, true))
                        .when(enabled && can_update && p.health.latest.is_some(), |s| {
                            s.child(
                                row().child(
                                    self.settings_button("provider-update", cx, |this, _, _| {
                                        if !this.preferences.updating {
                                            this.preferences.dialog =
                                                Some(Dialog::ProviderUpdate(false));
                                        }
                                    })
                                    .h(px(24.))
                                    .px(px(6.))
                                    .text_size(px(12.))
                                    .child(icon("download").size(px(12.)))
                                    .child(
                                        if self.preferences.updating {
                                            "Updating…"
                                        } else {
                                            "Update now"
                                        },
                                    ),
                                ),
                            )
                        })
                        .when_some(self.preferences.update_result.clone(), |s, msg| {
                            s.child(small().text_color(self.dim()).child(msg))
                        }),
                )
                .child(
                    self.settings_row("Display name", "", self.provider_name_control(&p.name, window, cx))
                        .px_0()
                        .border_t_1()
                        .border_color(self.settings_line()),
                )
                .child(
                    self.settings_row(
                        "Usage access",
                        if p.driver_name() == "Claude" {
                            "Show usage from G3 threads and imports. Custom endpoints can have different pricing."
                        } else {
                            "Show usage from G3 threads and imported sessions."
                        },
                        self.settings_click("usage-provider", cx, move |this, _, _| {
                            if !this.can_review_usage(){return;}
                            this.state
                                .options
                                .preferences
                                .insert(usage_key.clone(), (!usage).to_string());
                            this.state
                                .options
                                .preferences
                                .insert("usage.reviewed".into(), "true".into());
                            this.save_settings();
                        })
                        .aria_label("Usage access")
                        .map(|s| self.provider_button(s, "usage-provider", cx))
                        .when(!self.can_review_usage(),|s|s.opacity(0.5).cursor_default())
                        .h(px(if self.preferences.phone { 22. } else { 18. }))
                        .child(self.toggle_track(usage)),
                    )
                    .px_0()
                    .border_t_1()
                    .border_color(self.settings_line()),
                )
                .when_some(self.state.usage_history.as_ref().filter(|_| {
                    self.state.client_scopes.is_none() && p.driver_name()==p.name
                        && matches!(p.name.as_str(),"Codex"|"Claude"|"Pi")
                }), |s,sources| {
                    let name=p.name.clone();
                    let granted=sources.contains_key(&name);
                    let available=self.connected_host() && (granted || (usage && enabled));
                    let description=if granted || (enabled && usage) {
                        "Read local session files for Usage. Keep counts for up to 92 days. Turning this off clears those counts."
                    } else {
                        "Enable this provider and Usage access to include counts from other local sessions."
                    };
                    s.child(self.settings_row(
                        "Include other sessions",description,
                        self.settings_click("usage-history-provider", cx, move |this,_,_| {
                            if available {
                                this.request(Request::SetUsageHistory {provider:name.clone(),allowed:!granted});
                            }
                        })
                        .aria_label("Include other sessions")
                        .map(|s| self.provider_button(s,"usage-history-provider",cx))
                        .when(!available,|s|s.opacity(0.5).cursor_default())
                        .h(px(if self.preferences.phone {22.}else{18.}))
                        .child(self.toggle_track(granted))
                    ).px_0().border_t_1().border_color(self.settings_line()))
                })
                .child(self.settings_title("Setup").mt(px(30.)).mb(px(16.)));
            detail = detail.child(self.process_preferences(p, window, cx));
            detail = detail.child(self.provider_models(p, &filter, window, cx));
            editor = detail;
            self.preferences.row_width = outer_width;
            self.preferences.stacked = outer_stacked;
        }
        let card = if split {
            let pane = |id: &'static str, handle: &ScrollHandle, content: Div| {
                let content = scroll_provider_pane(content, handle);
                col()
                    .relative()
                    .min_w_0()
                    .h_full()
                    .child(
                        col()
                            .id(id)
                            .track_scroll(handle)
                            .overflow_y_scroll()
                            .h_full()
                            .when(cfg!(target_os = "linux"), |s| s.line_height(px(40.)))
                            .child(content),
                    )
                    .child(
                        navigation::settings_scrollbar(handle)
                            .mode(kit::component::scroll::ScrollbarMode::Hover),
                    )
            };
            let list = col().children(rows.into_iter().enumerate().map(|(i, row)| {
                row.when(i > 0, |r| r.border_t_1().border_color(self.settings_line()))
            }));
            let runtime = &self.preferences.runtime;
            let height = (unscale_px(window.viewport_size().height) - 176.).clamp(512., 704.);
            self.settings_card()
                .flex_row()
                .h(px(height))
                .overflow_hidden()
                .child(
                    pane("providers-list", &runtime.list_scroll, list)
                        .w(px(273.))
                        .flex_none()
                        .border_r_1()
                        .border_color(self.settings_line()),
                )
                .child(pane("provider-editor", &runtime.editor_scroll, editor).flex_1())
        } else {
            rows.push(editor);
            self.group(rows)
        };
        vec![
            self.scope_row(true, cx),
            col().gap(px(10.)).flex_none().child(heading).child(card),
            self.usage_sources(cx),
            self.text_generators(cx),
            self.provider_advanced(window, cx),
        ]
    }
}

impl Workspace {
    pub(super) fn readonly_field(&self, text: &str) -> Div {
        row()
            .w(px(224.))
            .h(px(28.))
            .rounded(px(8.))
            .border_1()
            .border_color(self.edge())
            .bg(self.surface())
            .px(px(9.))
            .text_color(self.dim())
            .child(div().truncate().child(text.to_owned()))
    }
    fn registry_list(
        &self,
        wizard: &provider_form::ProviderForm,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        use provider_form::Registry;
        let phone = window.viewport_size().width < px(640.);
        let height = px(if phone { 32. } else { 28. });
        let focused = wizard.search.read(cx).focus_handle(cx).is_focused(window);
        let list = col().gap(px(12.)).flex_none().child(
            row()
                .flex_none()
                .flex_wrap()
                .gap(px(8.))
                .when(phone, |s| s.text_size(px(16.)))
                .when(focused && window.last_input_was_keyboard(), |s| {
                    wizard.reveal(s)
                })
                .child(
                    row()
                        .flex_1()
                        .min_w(px(160.))
                        .h(height)
                        .px(px(9.))
                        .border_1()
                        .rounded(px(8.))
                        .border_color(if focused {
                            self.settings_accent()
                        } else {
                            self.edge()
                        })
                        .bg(self.surface())
                        .child(icon("search").size(px(14.)))
                        .child(
                            self.editable_input(&wizard.search, cx)
                                .text_size(px(if phone { 16. } else { 14. }))
                                .h(height - px(2.))
                                .appearance(false)
                                .bordered(false)
                                .flex_1(),
                        ),
                )
                .child(
                    self.settings_click("manual-acp", cx, |this, w, cx| {
                        if let Some(form) = &mut this.preferences.wizard {
                            form.manual_source(true, w, cx);
                        }
                    })
                    .h(height)
                    .text_color(self.dim())
                    .px(px(10.))
                    .child("Enter manually"),
                )
                .child(
                    self.settings_button("local-acp", cx, |this, w, cx| {
                        if let Some(form) = &mut this.preferences.wizard {
                            form.manual_source(false, w, cx);
                        }
                    })
                    .h(height)
                    .child("Local ACP command"),
                ),
        );
        match &self.preferences.registry {
            Registry::Empty | Registry::Loading => list.child(muted_label("Loading registry…")),
            Registry::Failed => list.child(
                self.settings_row(
                    "ACP Registry",
                    "Unable to load the registry. Check access to the internet and curl.",
                    self.settings_button("registry-retry", cx, |this, _, cx| {
                        this.load_registry(cx)
                    })
                    .child("Retry"),
                ),
            ),
            Registry::Loaded(entries) => {
                let matches = provider_form::matches(entries, &wizard.search.read(cx).value());
                if matches.is_empty() {
                    return list.child(
                        col()
                            .flex_none()
                            .h(px(112.))
                            .items_center()
                            .justify_center()
                            .gap(px(4.))
                            .border_1()
                            .border_dashed()
                            .border_color(self.edge())
                            .rounded(px(16.))
                            .child(
                                div()
                                    .font_weight(weight())
                                    .child("No compatible agents found"),
                            )
                            .child(
                                small()
                                    .text_color(self.dim())
                                    .child("Try a broader search."),
                            ),
                    );
                }
                let mut results = col()
                    .id("acp-results")
                    .track_focus(&wizard.result_viewport)
                    .tab_index(0)
                    .focus_visible(|s| s.shadow(self.inset_focus_ring(0.)))
                    .overflow_y_scroll()
                    .track_scroll(&wizard.results)
                    .max_h(px(256.))
                    .pr(px(10.));
                for (i, entry) in matches {
                    let registry_id = entry.id.clone();
                    let link = entry
                        .website
                        .as_ref()
                        .or(entry.repository.as_ref())
                        .filter(|u| u.starts_with("https://"))
                        .cloned();
                    let controls = row()
                        .gap(px(8.))
                        .when_some(link, |s, url| {
                            let hint = format!("About {}", entry.name);
                            s.child(
                                self.settings_click(
                                    format!("registry-link-{i}"),
                                    cx,
                                    move |_, _, cx| cx.open_url(&url),
                                )
                                .size(px(24.))
                                .text_color(self.dim())
                                .aria_label(hint.clone())
                                .tooltip(move |w, cx| {
                                    kit::component::tooltip::Tooltip::new(hint.clone()).build(w, cx)
                                })
                                .child(icon("external-link").size(px(14.))),
                            )
                        })
                        .child(
                            self.settings_button(
                                format!("registry-{i}"),
                                cx,
                                move |this, win, cx| {
                                    if let Some(form) = &mut this.preferences.wizard {
                                        form.manual_source(true, win, cx);
                                        form.registry_id.update(cx, |f, cx| {
                                            f.set_value(registry_id.clone(), win, cx)
                                        });
                                        form.scroll.scroll_to_bottom();
                                    }
                                },
                            )
                            .h(px(if phone { 28. } else { 24. }))
                            .px(px(8.))
                            .text_size(px(if phone { 14. } else { 12. }))
                            .child("Add"),
                        );
                    results = results.child(
                        row()
                            .flex_none()
                            .w_full()
                            .gap(px(12.))
                            .py(px(10.))
                            .child(
                                provider_icon("ACP")
                                    .size(px(24.))
                                    .mt(px(-2.))
                                    .self_start()
                                    .text_color(self.fg()),
                            )
                            .child(
                                col()
                                    .flex_1()
                                    .min_w_0()
                                    .gap(px(2.))
                                    .child(
                                        div()
                                            .font_weight(weight())
                                            .line_height(px(22.))
                                            .truncate()
                                            .child(entry.name.clone()),
                                    )
                                    .child(
                                        small()
                                            .line_height(px(18.))
                                            .text_color(self.dim())
                                            .truncate()
                                            .child(entry.description.clone()),
                                    ),
                            )
                            .child(controls),
                    );
                }
                list.child(
                    col()
                        .relative()
                        .flex_none()
                        .min_h_0()
                        .when(wizard.result_viewport.is_focused(window), |s| {
                            wizard.reveal(s)
                        })
                        .child(results)
                        .child(
                            navigation::settings_scrollbar(&wizard.results)
                                .mode(gpui_kit::component::scroll::ScrollbarMode::Scrolling),
                        ),
                )
            }
        }
    }
}
