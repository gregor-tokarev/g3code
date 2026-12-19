use super::*;
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct ProviderState {
    pub(super) split: bool,
    pub(super) list_scroll: ScrollHandle,
    pub(super) editor_scroll: ScrollHandle,
    pub(super) focus: Option<FocusHandle>,
    pub(super) reveal: bool,
    pub(super) removing: Option<String>,
    pub(super) name: String,
    fields: BTreeMap<String, String>,
    keys: Vec<String>,
    loaded: bool,
    pending: HashSet<u64>,
    runtime_pending: HashSet<u64>,
    runtime_error: Option<String>,
    variable_error: Option<String>,
    inputs: HashMap<&'static str, Entity<InputState>>,
    variable: Option<(Entity<InputState>, Entity<InputState>)>,
    saving: Option<u64>,
    auth: String,
    login: bool,
    retry: bool,
}

impl Workspace {
    pub(super) fn provider_reset_target(&self, provider: &Provider) -> Option<&'static str> {
        let name = match provider.name.as_str() {
            "Codex" => "Codex",
            "Claude" => "Claude",
            _ => return None,
        };
        let runtime = &self.preferences.runtime;
        if provider.custom
            || self.state.client_scopes.is_some()
            || self.disconnected
            || runtime.name != name
            || !runtime.loaded
            || !runtime.pending.is_empty()
        {
            return None;
        }
        (!self.provider_enabled(name)
            || !runtime.fields.is_empty()
            || !runtime.keys.is_empty()
            || ["provider-label", "provider-color", "provider-modified"]
                .iter()
                .any(|field| {
                    self.state
                        .options
                        .preferences
                        .contains_key(&format!("{field}.{name}"))
                }))
        .then_some(name)
    }

    pub(super) fn reset_default_provider(&mut self, name: &str) {
        if self.disconnected
            || self.preferences.runtime.name != name
            || self.state.client_scopes.is_some()
            || !self.preferences.runtime.pending.is_empty()
        {
            return;
        }
        self.preferences.update_result = None;
        for field in ["provider-label", "provider-color", "provider-modified"] {
            self.state
                .options
                .preferences
                .remove(&format!("{field}.{name}"));
        }
        self.preferences.runtime.inputs.clear();
        self.preferences.runtime.loaded = false;
        self.preferences.runtime.variable = None;
        self.preferences.runtime.saving =
            self.server_field(Request::ResetProvider(name.to_owned()), false);
    }

    pub(super) fn commit_runtime_fields(&mut self, cx: &App) {
        let name = self.preferences.runtime.name.clone();
        if name.is_empty() {
            return;
        }
        let entries: Vec<(&'static str, String)> = self
            .preferences
            .runtime
            .inputs
            .iter()
            .map(|(&key, field)| (key, field.read(cx).value().trim().to_string()))
            .collect();
        for (key, value) in entries {
            if key == "label" {
                let pref = format!("provider-label.{name}");
                let label: String = value.chars().take(80).collect();
                let label = if label == name { String::new() } else { label };
                if self.preference(&pref, "") != label {
                    if label.is_empty() {
                        self.state.options.preferences.remove(&pref);
                    } else {
                        self.state.options.preferences.insert(pref, label);
                    }
                    self.save_settings();
                }
            } else if self.preferences.runtime.loaded
                && self
                    .preferences
                    .runtime
                    .fields
                    .get(key)
                    .map_or("", String::as_str)
                    != value
            {
                let _ = self.client.send(Request::SetProviderRuntime {
                    name: name.clone(),
                    key: key.into(),
                    value,
                });
            }
        }
    }

    fn server_field(&mut self, req: Request, is_variable: bool) -> Option<u64> {
        let state = &mut self.preferences.runtime;
        if is_variable {
            state.variable_error = None;
        } else {
            state.runtime_error = None;
        }
        match self.client.send(req) {
            Ok(serial) => {
                state.pending.insert(serial);
                if !is_variable {
                    state.runtime_pending.insert(serial);
                }
                Some(serial)
            }
            Err(e) => {
                if is_variable {
                    state.variable_error = Some(e.to_string());
                } else {
                    state.runtime_error = Some(e.to_string());
                }
                None
            }
        }
    }

    pub(super) fn load_runtime_fields(&mut self, name: &str) {
        if self.preferences.runtime.name == name {
            return;
        }
        let editor_scroll = self.preferences.runtime.editor_scroll.clone();
        editor_scroll.set_offset(Point::default());
        self.preferences.runtime = ProviderState {
            list_scroll: self.preferences.runtime.list_scroll.clone(),
            editor_scroll,
            name: name.into(),
            auth: "Provider default".into(),
            ..Default::default()
        };
        self.preferences.models = Default::default();
        self.preferences.inputs.remove("filter-models");
        if self.state.client_scopes.is_none() {
            self.server_field(Request::ProviderEnvironment(name.into()), false);
        }
    }

    pub(in crate::ui) fn runtime_response(
        &mut self,
        serial: u64,
        event: &api::Event,
        cx: &mut Context<Self>,
    ) -> bool {
        let state = &mut self.preferences.runtime;
        if !state.pending.remove(&serial) {
            return false;
        }
        let is_runtime = state.runtime_pending.remove(&serial);
        let loading = !state.loaded;
        let saved = state.saving == Some(serial);
        if saved {
            state.saving = None;
        }
        match event {
            api::Event::ProviderEnvironment {
                name,
                keys,
                runtime,
            } if *name == state.name => {
                state.loaded = true;
                state.keys = keys.clone();
                state.fields = runtime.clone();
                if is_runtime {
                    state.runtime_error = None;
                } else {
                    state.variable_error = None;
                }
                if saved {
                    state.variable = None;
                }
            }
            api::Event::Error(e) => {
                state.loaded = true;
                if is_runtime {
                    state.runtime_error = Some(e.clone());
                } else {
                    state.variable_error = Some(e.clone());
                }
            }
            _ => {}
        }
        // In stacked mode the fields replacing “Loading…” change the position
        // of the sections below the editor. Recenter an active search jump.
        if loading
            && state.loaded
            && !state.split
            && let Some(target) = &self.preferences.target
        {
            target.centered.set(false);
        }
        cx.notify();
        true
    }

    pub(super) fn cancel_runtime_entry(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        let state = &mut self.preferences.runtime;
        if self.preferences.codex_login.is_some() {
            self.cancel_provider_login(w, cx);
            return true;
        }
        if let Some((key, field)) = state
            .inputs
            .iter()
            .find(|(_, f)| f.read(cx).focus_handle(cx).is_focused(w))
        {
            let value = if *key == "label" {
                self.state
                    .options
                    .preferences
                    .get(&format!("provider-label.{}", state.name))
                    .cloned()
                    .unwrap_or_default()
            } else {
                state.fields.get(*key).cloned().unwrap_or_default()
            };
            field.update(cx, |f, cx| f.set_value(value, w, cx));
            state.runtime_error = None;
            self.focus.focus(w, cx);
            return true;
        }
        if state.variable.take().is_none() && !state.login {
            return false;
        }
        state.login = false;
        state.variable_error = None;
        self.focus.focus(w, cx);
        cx.notify();
        true
    }

    pub(super) fn cancel_provider_login(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.preferences.codex_login = None;
        self.preferences.runtime.retry = true;
        self.focus.focus(w, cx);
        cx.notify();
    }

    pub(super) fn start_provider_login(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let state = &self.preferences.runtime;
        if self.disconnected
            || !self.provider_enabled(&state.name)
            || !self
                .state
                .providers
                .iter()
                .any(|p| p.name == state.name && p.installed)
        {
            return;
        }
        if state.name == "Codex" && self.client.local.is_some() {
            self.preferences.runtime.retry = false;
            if self.preferences.runtime.auth == "API key" {
                self.use_codex_key(w, cx);
            } else {
                self.begin_codex_login(None, cx);
            }
        } else {
            self.preferences.runtime.login = !state.login;
        }
    }

    pub(super) fn choose_auth(&mut self, value: &str) {
        self.preferences.runtime.auth = value.to_string();
        self.preferences.picker = None;
    }

    pub(super) fn prepare_provider_inputs(
        &mut self,
        provider: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let driver = self.driver_for(provider);
        let claude = driver == "Claude";
        let pi = driver == "Pi";
        for (key, hint) in [
            ("label", provider),
            (
                "binary",
                if claude {
                    "claude"
                } else if pi {
                    "pi"
                } else {
                    "codex"
                },
            ),
            (
                "home",
                if claude {
                    "~/.claude"
                } else if pi {
                    "~/.pi/agent"
                } else {
                    "~/.codex"
                },
            ),
            ("shadow", "~/.codex-g3/personal"),
            ("compact", "e.g. 300000"),
            ("args", if claude { "e.g. --chrome" } else { "" }),
        ] {
            let runtime = &self.preferences.runtime;
            if runtime.inputs.contains_key(key) || (key != "label" && !runtime.loaded) {
                continue;
            }
            let text = if key == "label" {
                self.preference(&format!("provider-label.{provider}"), "")
                    .to_owned()
            } else {
                runtime.fields.get(key).cloned().unwrap_or_default()
            };
            let field = cx.new(|cx| {
                InputState::new(w, cx)
                    .placeholder(hint.to_owned())
                    .default_value(text)
            });
            let name = provider.to_owned();
            cx.subscribe_in(&field, w, move |this, field, event: &InputEvent, w, cx| {
                if this.preferences.runtime.inputs.get(key) != Some(field) {
                    return;
                }
                if matches!(event, InputEvent::Change) {
                    if key != "label" && this.preferences.runtime.runtime_error.is_some() {
                        this.preferences.runtime.runtime_error = None;
                    }
                } else if matches!(event, InputEvent::PressEnter { .. }) {
                    this.focus.focus(w, cx);
                } else if matches!(event, InputEvent::Blur) {
                    let value = field.read(cx).value().trim().to_string();
                    if key == "label" {
                        let pref = format!("provider-label.{name}");
                        let label: String = value.chars().take(80).collect();
                        let label = if label == name { String::new() } else { label };
                        if this.preference(&pref, "") != label {
                            if label.is_empty() {
                                this.state.options.preferences.remove(&pref);
                            } else {
                                this.state.options.preferences.insert(pref, label.clone());
                            }
                            this.save_settings();
                        }
                        if field.read(cx).value() != label {
                            field.update(cx, |f, cx| f.set_value(label, w, cx));
                        }
                    } else if this
                        .preferences
                        .runtime
                        .fields
                        .get(key)
                        .map_or("", String::as_str)
                        != value
                    {
                        this.server_field(
                            Request::SetProviderRuntime {
                                name: name.clone(),
                                key: key.into(),
                                value,
                            },
                            false,
                        );
                    } else {
                        this.preferences.runtime.runtime_error = None;
                    }
                }
                cx.notify();
            })
            .detach();
            self.preferences.runtime.inputs.insert(key, field);
        }
    }

    pub(super) fn focus_provider_name(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(name) = self.preferences.runtime.inputs.get("label") {
            name.update(cx, |input, cx| input.focus(window, cx));
        }
    }

    pub(super) fn process_setting(
        &self,
        key: &'static str,
        placeholder: &str,
        w: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let height = if self.preferences.phone { 32. } else { 28. };
        let width = |d: Div| {
            d.w(px(224.))
                .when(self.preferences.stacked, |s| s.w_full())
                .flex_none()
        };
        let Some(field) = self.preferences.runtime.inputs.get(key) else {
            return width(self.readonly_field(placeholder).opacity(0.5));
        };
        let focused = field.read(cx).focus_handle(cx).is_focused(w);
        let label = match key {
            "label" => "Display name",
            "binary" => "Binary path",
            "home" => match self.driver_for(&self.preferences.runtime.name) {
                "Claude" => "CLAUDE_CONFIG_DIR path",
                "Pi" => "PI_CODING_AGENT_DIR path",
                _ => "CODEX_HOME path",
            },
            "shadow" => "Shadow home path",
            "compact" => "Auto-compact after",
            _ => "Launch arguments",
        };
        width(row())
            .relative()
            .children(self.provider_focus_marker(&field.read(cx).focus_handle(cx), false))
            .h(px(height))
            .rounded(px(8.))
            .border_1()
            .border_color(if focused {
                self.settings_accent()
            } else {
                self.edge()
            })
            .bg(self.surface())
            .child(
                self.editable_input(field, cx)
                    .aria_label(label)
                    .appearance(false)
                    .bordered(false)
                    .w_full()
                    .h(px(height - 2.))
                    .text_size(px(if self.preferences.phone { 16. } else { 14. })),
            )
    }

    fn save_variable(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let state = &mut self.preferences.runtime;
        if state.saving.is_some() {
            return;
        }
        let Some((k, v)) = &state.variable else {
            return;
        };
        let key = k.read(cx).value().trim().to_owned();
        if !api::valid_provider_variable(&key) {
            state.variable_error = Some("Use a valid environment variable name.".into());
            return;
        }
        let name = state.name.clone();
        let value = v.read(cx).value().to_string();
        let pending = self.server_field(
            Request::SetProviderVariable {
                name,
                key,
                value: Some(value),
            },
            true,
        );
        self.preferences.runtime.saving = pending;
        self.focus.focus(w, cx);
    }

    fn edit_variable(&mut self, key: &str, w: &mut Window, cx: &mut Context<Self>) {
        let key = cx.new(|cx| {
            InputState::new(w, cx)
                .default_value(key.to_string())
                .placeholder("Variable name")
        });
        let secret = cx.new(|cx| InputState::new(w, cx).masked(true).placeholder("Value"));
        let focus = if key.read(cx).value().is_empty() {
            &key
        } else {
            &secret
        };
        focus.update(cx, |s, cx| s.focus(w, cx));
        cx.subscribe_in(&key, w, |this, _, e: &InputEvent, w, cx| {
            if matches!(e, InputEvent::Change) && this.preferences.runtime.variable_error.is_some() {
                this.preferences.runtime.variable_error = None;
                cx.notify();
            } else if matches!(e, InputEvent::PressEnter { .. })
                && let Some((_, value)) = &this.preferences.runtime.variable
            {
                value.update(cx, |s, cx| s.focus(w, cx));
            }
        })
        .detach();
        cx.subscribe_in(&secret, w, |this, _, e: &InputEvent, w, cx| {
            if matches!(e, InputEvent::Change) && this.preferences.runtime.variable_error.is_some() {
                this.preferences.runtime.variable_error = None;
                cx.notify();
            } else if matches!(e, InputEvent::PressEnter { .. }) {
                this.save_variable(w, cx);
                cx.notify();
            }
        })
        .detach();
        self.preferences.runtime.variable = Some((key, secret));
        self.preferences.runtime.variable_error = None;
    }

    pub(super) fn add_variable_focus(&self, cx: &App) -> Option<FocusHandle> {
        self.preferences.runtime.loaded.then(|| {
            self.preferences
                .discovery
                .control(&"add-variable".into(), cx)
        })
    }

    pub(super) fn launch_arguments_focus(&self, cx: &App) -> Option<FocusHandle> {
        self.preferences
            .runtime
            .inputs
            .get("args")
            .map(|input| input.read(cx).focus_handle(cx))
    }

    fn provider_variables(&self, cx: &Context<Self>) -> Div {
        let state = &self.preferences.runtime;
        let mut block = col()
            .flex_none()
            .child(self.settings_title("Environment").mt(px(30.)).mb(px(12.)));
        if !state.loaded {
            return block.child(small().text_color(self.dim()).child(
                if self.state.client_scopes.is_some() {
                    "Only the environment owner can change these settings."
                } else {
                    "Loading…"
                },
            ));
        }
        block = block.child(
            self.settings_row(
                "Variables",
                "API keys, base URLs, and other per-instance CLI settings.",
                self.settings_button("add-variable", cx, |this, w, cx| {
                    this.edit_variable("", w, cx)
                })
                .when_some(self.add_variable_focus(cx), |s, focus| {
                    s.track_focus(&focus)
                        .tab_index(0)
                        .relative()
                        .children(self.provider_focus_marker(&focus, false))
                })
                .when(self.preferences.phone, |s| {
                    s.h(px(32.)).px(px(6.)).text_size(px(16.))
                })
                .child(icon("plus").size(px(14.)))
                .child("Add variable"),
            )
            .px_0(),
        );
        for (i, key) in state.keys.iter().enumerate() {
            let id = key.clone();
            let key = key.clone();
            let name = state.name.clone();
            block = block.child(
                row()
                    .gap(px(8.))
                    .py(px(4.))
                    .child(
                        div()
                            .flex_1()
                            .truncate()
                            .font_family("monospace")
                            .child(key.clone()),
                    )
                    .child(icon("lock").size(px(14.)).text_color(self.dim()))
                    .child(
                        self.settings_button(format!("replace-var-{i}"), cx, move |this, w, cx| {
                            this.edit_variable(&id, w, cx)
                        })
                        .child("Replace value"),
                    )
                    .child(
                        self.settings_click(format!("remove-var-{i}"), cx, move |this, _, _| {
                            this.server_field(
                                Request::SetProviderVariable {
                                    name: name.clone(),
                                    key: key.clone(),
                                    value: None,
                                },
                                true,
                            );
                        })
                        .size(px(28.))
                        .aria_label("Remove environment variable")
                        .child(icon("x").size(px(14.))),
                    ),
            );
        }
        if let Some((key, value)) = &state.variable {
            let mut inputs = row().gap(px(8.)).py(px(5.));
            for field in [key, value] {
                inputs = inputs.child(
                    row()
                        .flex_1()
                        .min_w_0()
                        .h(px(28.))
                        .rounded(px(8.))
                        .border_1()
                        .border_color(self.edge())
                        .child(
                            self.editable_input(field, cx)
                                .appearance(false)
                                .bordered(false)
                                .w_full()
                                .h(px(26.))
                                .text_size(px(14.)),
                        ),
                );
            }
            block = block.child(
                inputs
                    .child(
                        self.settings_button("save-var", cx, Self::save_variable)
                            .child(if state.saving.is_some() {
                                "Saving…"
                            } else {
                                "Save"
                            }),
                    )
                    .child(
                        self.settings_click("cancel-var", cx, |this, w, cx| {
                            this.cancel_runtime_entry(w, cx);
                        })
                        .child("Cancel"),
                    ),
            );
        }
        if state.variable.is_some() || !state.keys.is_empty() {
            block =
                block.child(small().text_color(self.dim()).child(
                    "Sensitive values are stored separately and never returned to the app.",
                ));
        }
        if let Some(error) = &state.variable_error {
            block = block.child(
                small()
                    .mt(px(6.))
                    .text_color(rgb(0xf87171))
                    .child(error.clone()),
            );
        }
        block
    }
    pub(super) fn process_preferences(
        &self,
        p: &Provider,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let state = &self.preferences.runtime;
        let driver = p.driver_name();
        let claude = driver == "Claude";
        let pi = driver == "Pi";
        let stacked = self.preferences.stacked;
        let height = if self.preferences.phone { 32. } else { 28. };
        let mut detail = col().flex_none();
        if matches!(driver, "Codex" | "Claude" | "Pi") {
            let host = self.state.machine.clone();
            let enabled = self.provider_enabled(&p.name);
            let docs = welcome::provider_url(driver);
            let runtime = col()
                .items_end()
                .when(stacked, |s| s.w_full().items_start().pt(px(4.)))
                .gap(px(20.))
                .child(
                    small()
                        .line_height(px(16.))
                        .text_color(self.dim())
                        .child(if p.installed {
                            "Installed."
                        } else {
                            "Not installed."
                        }),
                )
                .when(!p.installed && !p.custom, |s| {
                    s.child(
                        row()
                            .h(px(height))
                            .when(stacked, |s| s.w_full().pl(px(36.)))
                            .child(
                                self.settings_button("provider-install", cx, move |_, _, cx| {
                                    cx.open_url(docs)
                                })
                                .aria_label(format!("Open {driver} installation instructions"))
                                .map(|s| self.provider_button(s, "provider-install", cx))
                                .w(px(188.))
                                .h(px(height))
                                .when(stacked, |s| s.w_full())
                                .when(self.preferences.phone, |s| s.text_size(px(16.)))
                                .child(format!("Install {driver}")),
                            ),
                    )
                });
            let environment = col()
                .gap(px(8.))
                .items_end()
                .when(self.preferences.phone, |s| s.items_start())
                .child(small().text_color(self.dim()).child(host.clone()))
                .when(!enabled, |s| {
                    let name = p.name.clone();
                    let label = format!(
                        "Enable {}",
                        self.preference(&format!("provider-label.{name}"), &name)
                    );
                    s.child(
                        self.settings_button("provider-enable", cx, move |this, _, _| {
                            this.set_provider_enabled(&name, true);
                        })
                        .map(|s| self.provider_button(s, "provider-enable", cx))
                        .h(px(height))
                        .when(self.preferences.phone, |s| s.text_size(px(16.)))
                        .child(label),
                    )
                });
            detail = detail
                .child(
                    self.settings_row(
                        "Environment",
                        "Device that runs this provider.",
                        environment,
                    )
                    .px_0(),
                )
                .child(
                    self.settings_row("Runtime", format!("Install and manage {driver}."), runtime)
                        .when(!stacked, |s| s.min_h(px(88.)))
                        .px_0()
                        .border_t_1()
                        .border_color(self.settings_line()),
                );
            if !pi {
                let methods: &[&str] = if claude {
                    &[
                        "Provider default",
                        "Claude subscription",
                        "Anthropic Console",
                        "Single sign-on",
                    ]
                } else {
                    &["Provider default", "ChatGPT account", "API key"]
                };
                let account = self.settings_codex_login(cx).unwrap_or_else(|| {
                    let unavailable = self.disconnected || !p.installed || !enabled;
                    let signed_in = p.ready && !p.health.ready_without_account;
                    let login = row()
                        .gap(px(6.))
                        .flex_wrap()
                        .child(self.choice("runtime-auth", &state.auth, methods, 176., cx))
                        .child(
                            self.settings_button("provider-login", cx, Self::start_provider_login)
                                .when(!unavailable, |s| {
                                    self.provider_button(s, "provider-login", cx)
                                })
                                .when(self.preferences.phone, |s| s.h(px(32.)).text_size(px(16.)))
                                .when(unavailable, |s| {
                                    s.tab_stop(false).opacity(0.65).cursor_default()
                                })
                                .child(if signed_in {
                                    "Change account"
                                } else if state.retry {
                                    "Retry sign-in"
                                } else {
                                    "Sign in"
                                }),
                        );
                    let label = if signed_in {
                        "Signed in.".to_owned()
                    } else {
                        format!("Sign in on {host}.")
                    };
                    self.settings_row("Account", label, login).px_0()
                });
                detail = detail.child(account.border_t_1().border_color(self.settings_line()));
                if state.login {
                    let command = match state.auth.as_str() {
                        "API key" => "codex login --with-api-key",
                        "Claude subscription" => "claude auth login --claudeai",
                        "Anthropic Console" => "claude auth login --console",
                        "Single sign-on" => "claude auth login --sso",
                        _ if claude => "claude auth login",
                        _ => "codex login",
                    };
                    detail = detail.child(
                        self.settings_row(
                            "Run in a private terminal",
                            command,
                            row()
                                .gap(px(6.))
                                .child(
                                    self.settings_button("provider-docs", cx, move |_, _, cx| {
                                        cx.open_url(docs)
                                    })
                                    .child("Instructions"),
                                )
                                .child(
                                    self.border_button(
                                        "copy-login",
                                        Act::Copy(command.to_string()),
                                        cx,
                                    )
                                    .child("Copy command"),
                                ),
                        )
                        .px_0(),
                    );
                }
            }
            detail = detail.child(self.settings_title("Runtime").mt(px(30.)).mb(px(12.)));
            let mut fields = vec![(
                "binary",
                "Binary path",
                format!("Path to the {driver} binary used by this instance."),
                if claude {
                    "claude"
                } else if pi {
                    "pi"
                } else {
                    "codex"
                },
            )];
            if claude {
                fields.push(("home","CLAUDE_CONFIG_DIR path","Custom Claude home and config directory. Keeps .claude.json and .claude separate.".into(),"~/.claude"));
                fields.push(("compact","Auto-compact after","Compact after 100,000 to 1,000,000 tokens. Leave empty to use Claude’s default.".into(),"e.g. 300000"));
            } else if pi {
                fields.push((
                    "home",
                    "PI_CODING_AGENT_DIR path",
                    "Custom Pi agent directory for settings, auth, models, and sessions.".into(),
                    "~/.pi/agent",
                ));
                fields.push((
                    "args",
                    "Launch arguments",
                    "Additional CLI arguments passed to pi on session start.".into(),
                    "",
                ));
            } else {
                fields.push((
                    "home",
                    "CODEX_HOME path",
                    "Custom Codex home and config directory.".into(),
                    "~/.codex",
                ));
                fields.push(("shadow","Shadow home path","Account-specific Codex home. Keeps auth.json separate while sharing state from CODEX_HOME.".into(),"~/.codex-g3/personal"));
                fields.push((
                    "args",
                    "Launch arguments",
                    "Additional CLI arguments passed to codex app-server on session start.".into(),
                    "",
                ));
            }
            for (key, label, desc, hint) in fields {
                detail = detail.child(
                    self.settings_row(label, desc, self.process_setting(key, hint, window, cx))
                        .px_0()
                        .when(key != "binary", |d| {
                            d.border_t_1().border_color(self.settings_line())
                        }),
                );
            }
            if claude {
                detail = detail.child(self.instance_idle_mode(p, cx)).child(
                    self.settings_row(
                        "Launch arguments",
                        "Additional CLI arguments passed on session start.",
                        self.process_setting("args", "e.g. --chrome", window, cx),
                    )
                    .px_0()
                    .border_t_1()
                    .border_color(self.settings_line()),
                );
            }
            if let Some(error) = &state.runtime_error {
                detail = detail.child(
                    small()
                        .mt(px(6.))
                        .text_color(rgb(0xf87171))
                        .child(error.clone()),
                );
            }
        } else if !p.custom {
            let docs = welcome::provider_url(driver);
            let runtime = col()
                .items_end()
                .when(stacked, |s| s.w_full().items_start().pt(px(4.)))
                .gap(px(12.))
                .child(
                    small()
                        .line_height(px(16.))
                        .text_color(self.dim())
                        .child(if p.installed {
                            "Installed."
                        } else {
                            "Not installed."
                        }),
                )
                .when(!p.installed, |s| {
                    s.child(
                        self.settings_button("provider-install", cx, move |_, _, cx| {
                            cx.open_url(docs)
                        })
                        .aria_label(format!("Open {driver} installation instructions"))
                        .map(|s| self.provider_button(s, "provider-install", cx))
                        .h(px(height))
                        .when(self.preferences.phone, |s| s.text_size(px(16.)))
                        .child(format!("Install {driver}")),
                    )
                });
            detail = detail.child(
                self.settings_row("Runtime", format!("Install and manage {driver}."), runtime)
                    .px_0(),
            );
            if let Some(error) = &state.runtime_error {
                detail = detail.child(
                    small()
                        .mt(px(6.))
                        .text_color(rgb(0xf87171))
                        .child(error.clone()),
                );
            }
        } else {
            detail = detail.child(
                self.settings_row(
                    if p.driver.is_none() {
                        "Local ACP command"
                    } else {
                        "Driver"
                    },
                    p.executable.clone(),
                    div(),
                )
                .px_0(),
            );
            if let Some(error) = &state.runtime_error {
                detail = detail.child(
                    small()
                        .mt(px(6.))
                        .text_color(rgb(0xf87171))
                        .child(error.clone()),
                );
            }
        }
        detail = detail.child(self.provider_variables(cx));
        detail
    }
}
