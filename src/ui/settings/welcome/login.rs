use super::*;
use tokio::sync::oneshot;

pub(in crate::ui::settings) struct CodexLogin {
    id: Id,
    // Dropping the card on Cancel, method switch or window close signals
    // the child. The generation also invalidates any queued UI callbacks.
    _cancel: Option<oneshot::Sender<()>>,
    phase: Phase,
    alternatives: bool,
    settings: bool,
}

enum Phase {
    Starting,
    Browser(String),
    Key(Entity<InputState>),
    Verifying,
    Error,
    Terminal,
}

impl CodexLogin {
    fn new(phase: Phase, settings: bool) -> Self {
        Self {
            id: Id::new_v4(),
            _cancel: None,
            phase,
            alternatives: false,
            settings,
        }
    }
}

impl Workspace {
    pub(in crate::ui) fn stop_hidden_login(&mut self) {
        let Some(login) = &self.preferences.codex_login else {
            return;
        };
        let visible = if login.settings {
            self.settings == Some("Providers")
                && self.preferences.provider.as_deref().unwrap_or("Codex") == "Codex"
                && self.provider_enabled("Codex")
        } else {
            self.welcome
        };
        if !visible || self.disconnected || self.client.local.is_none() {
            self.preferences.codex_login = None;
        }
    }

    pub(in crate::ui::settings) fn begin_codex_login(
        &mut self,
        key: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(server) = self.client.local.clone() else {
            return;
        };
        let (tx, browser) = oneshot::channel();
        let (cancel, rx) = oneshot::channel();
        let mut login = CodexLogin::new(
            if key.is_some() {
                Phase::Verifying
            } else {
                Phase::Starting
            },
            self.settings == Some("Providers"),
        );
        let id = login.id;
        login._cancel = Some(cancel);
        self.preferences.codex_login = Some(login);
        let task = tokio::spawn(async move { server.sign_in_codex(key, tx, rx).await });
        cx.spawn(async move |weak, cx| {
            if let Ok(url) = browser.await {
                let _ = weak.update(cx, |this, cx| {
                    if let Some(login) =
                        this.preferences.codex_login.as_mut().filter(|s| s.id == id)
                    {
                        login.phase = Phase::Browser(url);
                        cx.notify();
                    }
                });
            }
            let ready = task.await.unwrap_or(false);
            let _ = weak.update(cx, |this, cx| {
                if let Some(login) = this.preferences.codex_login.as_mut().filter(|s| s.id == id) {
                    if ready {
                        let setup = !login.settings;
                        this.preferences.codex_login = None;
                        if setup {
                            this.configure_agent("Codex", true);
                        }
                        this.request(Request::RefreshProviders);
                    } else {
                        login.phase = Phase::Error;
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(in crate::ui::settings) fn use_codex_key(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let field = cx.new(|cx| InputState::new(window, cx).masked(true));
        cx.subscribe_in(&field, window, |this, _, event: &InputEvent, w, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.submit_codex_key(w, cx);
            }
        })
        .detach();
        self.preferences.codex_login = Some(CodexLogin::new(
            Phase::Key(field),
            self.settings == Some("Providers"),
        ));
    }

    fn submit_codex_key(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(CodexLogin {
            phase: Phase::Key(field),
            ..
        }) = &self.preferences.codex_login
        else {
            return;
        };
        let value = field.read(cx).value().trim().to_owned();
        if value.is_empty() || value.len() > 16384 {
            return;
        }
        field.update(cx, |input, cx| input.set_value("", w, cx));
        self.begin_codex_login(Some(value), cx);
    }

    fn codex_key_form(
        &self,
        field: &Entity<InputState>,
        submit: &'static str,
        cx: &Context<Self>,
    ) -> Div {
        col()
            .items_start()
            .line_height(px(20.))
            .child("OpenAI API key")
            .child(
                row()
                    .mt(px(4.))
                    .w_full()
                    .h(px(28.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(self.edge())
                    .bg(self.surface().opacity(0.5))
                    .child(
                        Input::new(field)
                            .aria_label("OpenAI API key")
                            .appearance(false)
                            .bordered(false)
                            .w_full()
                            .h(px(26.)),
                    ),
            )
            .child(
                self.settings_button("submit-codex-key", cx, Self::submit_codex_key)
                    .mt(px(8.))
                    .child(submit),
            )
    }

    fn codex_browser_link(&self) -> Option<&str> {
        match &self.preferences.codex_login.as_ref()?.phase {
            Phase::Browser(url) => Some(url),
            _ => None,
        }
    }

    fn open_codex_browser(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(url) = self.codex_browser_link() {
            cx.open_url(url);
        }
    }

    pub(in crate::ui::settings) fn settings_codex_login(&self, cx: &Context<Self>) -> Option<Div> {
        let login = self
            .preferences
            .codex_login
            .as_ref()
            .filter(|login| login.settings)?;
        let label = match login.phase {
            Phase::Starting => "Starting sign-in…",
            Phase::Browser(_) => "Finish signing in in your browser.",
            Phase::Key(_) => "Enter your credentials below.",
            Phase::Verifying => "Checking your account…",
            Phase::Error => "Provider sign-in failed. Try again.",
            Phase::Terminal => return None,
        };
        let controls = row()
            .gap(px(6.))
            .flex_wrap()
            .when(matches!(login.phase, Phase::Browser(_)), |s| {
                s.child(
                    self.settings_button("open-codex-browser", cx, Self::open_codex_browser)
                        .child("Open browser"),
                )
                .child(
                    self.settings_click("copy-codex-link", cx, |this, _, cx| {
                        if let Some(url) = this.codex_browser_link() {
                            cx.write_to_clipboard(ClipboardItem::new_string(url.to_string()));
                        }
                    })
                    .size(px(28.))
                    .aria_label("Copy sign-in link")
                    .child(icon("copy").size(px(14.))),
                )
            })
            .when(matches!(login.phase, Phase::Error), |s| {
                s.child(
                    self.settings_button("retry-codex-login", cx, Self::start_provider_login)
                        .child("Retry sign-in"),
                )
            })
            .child(
                self.settings_click("cancel-codex-login", cx, |this, w, cx| {
                    this.cancel_provider_login(w, cx);
                })
                .px(px(9.))
                .text_color(self.dim())
                .aria_label("Cancel sign-in")
                .child("Cancel"),
            );
        let mut account = col().child(self.settings_row("Account", label, controls).px_0());
        if let Phase::Key(field) = &login.phase {
            account = account.child(
                self.codex_key_form(field, "Connect", cx)
                    .mt(px(-4.))
                    .mb(px(12.)),
            );
        }
        Some(account)
    }

    fn login_alternatives(&self, login: &CodexLogin, cx: &Context<Self>) -> Stateful<Div> {
        if !login.alternatives {
            return self
                .settings_control("alternate-login", cx, |this, _, _| {
                    if let Some(login) = &mut this.preferences.codex_login {
                        login.alternatives = true;
                    }
                })
                .h(px(24.))
                .font_weight(FontWeight::NORMAL)
                .text_color(self.dim())
                .hover(|s| s.underline())
                .child("Other ways to sign in");
        }
        let key = matches!(login.phase, Phase::Key(_));
        row()
            .id("other-ways")
            .gap(px(8.))
            .flex_wrap()
            .w_full()
            .child(self.first_use_button(
                "other-credential",
                if key { "ChatGPT account" } else { "API key" },
                false,
                cx,
                move |this, w, cx| {
                    if key {
                        this.begin_codex_login(None, cx);
                    } else {
                        this.use_codex_key(w, cx);
                    }
                },
            ))
            .child(self.first_use_button(
                "use-terminal",
                "Use a terminal",
                false,
                cx,
                |this, _, _| {
                    this.preferences.codex_login = Some(CodexLogin::new(Phase::Terminal, false));
                },
            ))
    }

    fn codex_login_step(&self, login: &CodexLogin, cx: &Context<Self>) -> Div {
        let browser = matches!(login.phase, Phase::Browser(_));
        let title = match login.phase {
            Phase::Browser(_) => "Sign in at auth.openai.com",
            Phase::Starting => "Starting sign-in…",
            Phase::Verifying => "Checking sign-in…",
            _ => "Sign in to Codex",
        };
        let mut body = col()
            .min_w_0()
            .flex_1()
            .line_height(px(20.))
            .child(div().font_weight(weight()).child(title));
        let mut actions =
            row()
                .mt(px(10.))
                .flex_wrap()
                .gap(px(if login.alternatives { 8. } else { 12. }));
        match &login.phase {
            Phase::Browser(_) => {
                body = body.child(div().text_color(self.dim())
                    .child("This opens auth.openai.com in a new tab. Sign in with your account, then come back here."));
                actions = actions.child(self.first_use_button(
                    "open-browser",
                    "Open auth.openai.com",
                    true,
                    cx,
                    Self::open_codex_browser,
                ));
            }
            Phase::Key(field) => {
                body = body.child(self.codex_key_form(field, "Finish", cx).mt(px(10.)));
            }
            Phase::Error => {
                body = body.child(
                    div()
                        .text_color(rgb(0xf56b69))
                        .child("Codex could not finish ChatGPT sign-in. Start again."),
                );
                actions = actions.child(self.first_use_button(
                    "restart",
                    "Start again",
                    true,
                    cx,
                    |this, _, cx| {
                        this.begin_codex_login(None, cx);
                    },
                ));
            }
            Phase::Terminal => {
                body = body.child(
                    div()
                        .text_color(self.dim())
                        .child("Run `codex login` in a terminal here, then rescan."),
                );
                if self.selected.is_some() {
                    actions = actions.child(self.first_use_button(
                        "login-terminal",
                        "Open terminal",
                        true,
                        cx,
                        |this, window, cx| {
                            this.preferences.codex_login = None;
                            this.act(Act::Start, window, cx);
                            this.open_terminal(true, false, window, cx);
                        },
                    ));
                }
                actions = actions
                    .child(self.first_use_button(
                        "copy-login",
                        "Copy command",
                        false,
                        cx,
                        |this, w, cx| {
                            this.act(Act::Copy("codex login".into()), w, cx);
                        },
                    ))
                    .child(self.first_use_button(
                        "refresh-login",
                        "Rescan",
                        false,
                        cx,
                        |this, _, _| {
                            this.preferences.codex_login = None;
                            this.request(Request::RefreshProviders);
                        },
                    ));
            }
            Phase::Starting | Phase::Verifying => return body,
        }
        if !matches!(login.phase, Phase::Terminal) {
            actions = actions.child(self.login_alternatives(login, cx));
        }
        body.child(actions.when(!browser, |s| s.mt(px(12.))))
    }

    pub(super) fn codex_login_card(
        &self,
        login: &CodexLogin,
        version: Option<&str>,
        cx: &Context<Self>,
    ) -> Div {
        let installed =
            version.map_or_else(|| "Installed".to_owned(), |v| format!("Installed · {v}"));
        let done = rgb(0x06d6a0);
        let progress = row()
            .gap(px(2.))
            .child(div().w(px(16.)).h(px(2.)).bg(done))
            .child(div().w(px(16.)).h(px(2.)).bg(self.fg()));
        let heading = row()
            .gap(px(12.))
            .h(px(48.))
            .child(self.logo("Codex", 18.))
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .child(div().font_weight(weight()).child("Codex"))
                    .child(
                        row()
                            .gap(px(8.))
                            .text_color(self.dim())
                            .text_size(px(12.))
                            .line_height(px(16.))
                            .child("Step 2 of 2")
                            .child(progress),
                    ),
            )
            .child(
                self.first_use_button("cancel-codex", "Cancel", false, cx, |this, _, _| {
                    this.preferences.codex_login = None;
                }),
            );
        col().child(heading).child(
            col()
                .ml(px(32.))
                .mt(px(3.))
                .mb(px(12.))
                .gap(px(12.))
                .child(
                    row()
                        .gap(px(12.))
                        .h(px(20.))
                        .child(
                            row()
                                .size(px(20.))
                                .justify_center()
                                .child(icon("check").size(px(14.)).text_color(done)),
                        )
                        .child(installed),
                )
                .child(
                    row()
                        .items_start()
                        .gap(px(12.))
                        .child(
                            row()
                                .justify_center()
                                .size(px(20.))
                                .flex_none()
                                .rounded_full()
                                .bg(self.fg())
                                .text_size(px(12.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(self.bg())
                                .child("2"),
                        )
                        .child(self.codex_login_step(login, cx)),
                ),
        )
    }
}
