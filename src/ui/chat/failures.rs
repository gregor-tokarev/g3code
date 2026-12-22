use super::*;
use g3_server::transport::pairing::Scope;

pub(super) struct Failure<'a> {
    pub text: &'a str,
    pub summary: Option<String>,
    pub rejected: bool,
}

impl Workspace {
    pub(super) fn failure_text(message: &api::Message) -> &str {
        let text = message.text.as_str();
        // Early desktop builds stored raw launch stderr with no exit status.
        // Keep the user's path out of the transcript without inventing a code.
        if matches!(message.role, api::Role::Error)
            && text.starts_with("Codex: Error: CODEX_HOME points to ")
            && text
                .ends_with("but that path does not exist: Agent exited before finishing the turn")
        {
            return "The provider session could not be opened: the configured CODEX_HOME directory does not exist. Check the provider settings, then retry the turn.";
        }
        text
    }

    pub(super) fn failure(message: &api::Message) -> Failure<'_> {
        let text = Self::failure_text(message);
        let original = Failure {
            text,
            summary: None,
            rejected: text.starts_with("The provider session could not be opened"),
        };
        if !matches!(message.role, api::Role::Error) {
            return original;
        }
        // A local provider may prefix its response with the last line of
        // stderr. Only separate it when a complete error payload follows.
        let body = if text.starts_with("Codex: ") || text.starts_with("Claude: ") {
            text.find(": {").map_or(text, |i| &text[i + 2..])
        } else {
            text
        };
        if !body.trim_start().starts_with('{') {
            return original;
        }
        let Ok(payload) = serde_json::from_str::<serde_json::Value>(body) else {
            return original;
        };
        let error = &payload["error"];
        let summary = error["message"].as_str().filter(|s| !s.trim().is_empty());
        Failure {
            text: if summary.is_some() { body } else { text },
            summary: summary.map(str::to_owned),
            rejected: error["type"] == "invalid_request_error",
        }
    }

    pub(super) fn remote_setup_failure(&self, provider: &Provider) -> bool {
        self.client.remote
            && !provider.installed
            && !provider.custom
            && matches!(provider.driver_name(), "Codex" | "Claude")
    }

    pub(in crate::ui) fn can_manage_providers(&self) -> bool {
        self.state
            .client_scopes
            .as_ref()
            .is_none_or(|scopes| scopes.contains(&Scope::Providers))
    }

    pub(super) fn failed_provider(&self) -> Option<&Provider> {
        if !self.can_operate_threads() {
            return None;
        }
        self.state.providers.iter().find(|p| {
            p.name == self.selection.provider
                && ((p.installed && p.health.probe_exit.is_some())
                    || self.remote_setup_failure(p) && !self.can_manage_providers())
                && self.can_offer_setup(p)
        })
    }

    pub(in crate::ui) fn provider_failure(&self, provider: &Provider) -> Option<String> {
        if self.remote_setup_failure(provider) {
            let driver = provider.driver_name();
            let binary = if provider.executable.is_empty() {
                driver.to_lowercase()
            } else {
                provider.executable.clone()
            };
            let hint = if driver == "Codex" && binary == "codex" {
                " Installing ChatGPT or Codex desktop may not add codex to PATH."
            } else {
                ""
            };
            return Some(format!(
                "Could not start {driver} CLI (`{binary}`). Check Settings → Providers → {driver} → Binary path on the server.{hint}"
            ));
        }
        let code = provider.health.probe_exit?;
        let mut message = if provider.driver_name() == "Pi" {
            format!("Pi RPC provider probe failed: Pi process exited with code {code}")
        } else {
            format!(
                "Codex app-server provider probe failed: Codex App Server process exited with code {code}"
            )
        };
        if provider.health.missing_codex_home {
            // An embedded app knows its own inherited home. Custom instance
            // settings and the remote machine's paths stay on the server.
            if self.client.local.is_some()
                && !provider.custom
                && !provider.health.overrides_codex_home
                && let Ok(home) = std::env::var("CODEX_HOME")
                && std::path::Path::new(&home).is_absolute()
            {
                message.push_str(&format!(
                    ": Error: CODEX_HOME points to {home:?}, but that path does not exist"
                ));
            } else {
                message.push_str(": The configured CODEX_HOME directory does not exist");
            }
        }
        message.push('.');
        Some(message)
    }

    fn failure_card(&self, glyph: &'static str, content: Div, close: Stateful<Div>) -> Div {
        let light = self.state.options.light;
        let ink = if light { rgb(0xb51b22) } else { rgb(0xff4c4f) };
        row()
            .occlude()
            .items_start()
            .max_w_full()
            .rounded(px(12.))
            .border_1()
            .border_color(if light { rgb(0xf4c1c1) } else { rgb(0x651313) })
            .bg(if light { rgb(0xfff5f5) } else { rgb(0x0c0404) })
            .text_color(ink)
            .font_weight(FontWeight::NORMAL)
            .text_size(px(14.))
            .line_height(px(20.))
            .py(px(13.))
            .px(px(14.))
            .gap(px(8.))
            .child(icon(glyph).size(px(16.)).mt(px(3.)).text_color(ink))
            .child(content.min_w_0())
            .child(close)
    }

    fn dismiss_failure(&self, id: &'static str, label: String, compact: bool) -> Stateful<Div> {
        row()
            .id(id)
            .aria_label(label)
            .size(px(if compact { 28. } else { 24. }))
            .focusable()
            .tab_stop(true)
            .focus_visible(|s| s.rounded(px(8.)).shadow(self.inset_focus_ring(2.)))
            .flex_none()
            .mt(px(-1.))
            .rounded(px(6.))
            .justify_center()
            .cursor_pointer()
            .hover(|s| s.bg(rgba(0x88888820)))
            .child(
                icon("x")
                    .size(px(if compact { 16. } else { 12. }))
                    .text_color(self.dim()),
            )
    }

    fn provider_failure_card(&self, cx: &Context<Self>) -> Option<Div> {
        let provider = self.failed_provider()?;
        let message = self.provider_failure(provider)?;
        let key = (provider.name.clone(), message.clone());
        if self.dismissed_provider_failures.contains(&key) {
            return None;
        }
        let name = self.preference(&format!("provider-label.{}", provider.name), &provider.name);
        let open = provider.name.clone();
        let can_manage = self.can_manage_providers();
        let checking = provider.health.checking;
        let can_refresh = can_manage && !self.disconnected && !checking;
        let buttons =
            row()
                .flex_wrap()
                .justify_end()
                .gap(px(12.))
                .text_color(self.fg())
                .mt(px(8.))
                .when(can_manage, |s| {
                    s.child(
                        div()
                            .id("provider-failure-open")
                            .cursor_pointer()
                            .font_weight(weight())
                            .hover(|s| s.underline())
                            .child("Open provider setup")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.preferences.provider = Some(open.clone());
                                this.act(Act::Settings("Providers"), window, cx);
                            })),
                    )
                })
                .child(
                    row()
                        .id("provider-failure-refresh")
                        .aria_label(format!("Refresh {name} provider status"))
                        .flex_none()
                        .h(px(24.))
                        .px(px(6.))
                        .gap(px(4.))
                        .text_size(px(12.))
                        .font_weight(weight())
                        .rounded(px(7.))
                        .border_1()
                        .border_color(self.edge())
                        .bg(rgba(0x88888812))
                        .when(!can_refresh, |s| s.opacity(0.6))
                        .when(can_refresh, |s| {
                            s.cursor_pointer()
                                .hover(|s| s.bg(rgba(0x88888823)))
                                .on_click(cx.listener(|this, _, _, _| {
                                    this.request(Request::RefreshProviders)
                                }))
                        })
                        .child(icon("refresh-cw").size(px(12.)).text_color(self.dim()))
                        .child(if checking { "Refreshing..." } else { "Refresh" }),
                );
        let hint = message.clone();
        Some(
            self.failure_card(
                "info",
                col()
                    .child(
                        div()
                            .line_height(px(22.))
                            .font_weight(weight())
                            .child(format!("{name} provider status")),
                    )
                    .child(
                        div()
                            .id("provider-failure-detail")
                            .line_clamp(3)
                            .max_h(px(60.))
                            .overflow_hidden()
                            .child(message)
                            .tooltip(move |w, cx| Tooltip::new(hint.clone()).build(w, cx)),
                    )
                    .child(buttons),
                self.dismiss_failure(
                    "dismiss-provider-failure",
                    format!("Dismiss {name} provider error"),
                    false,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.dismissed_provider_failures.insert(key.clone());
                    if this.near_bottom() {
                        this.timeline.scroll_to_bottom();
                    }
                    cx.notify();
                })),
            ),
        )
    }

    fn failure_detail(&self, error: &api::Message, compact: bool, cx: &Context<Self>) -> Div {
        let key = format!("error-detail-{}", error.id);
        let expanded = self.folded.contains(&key);
        let Failure { text, summary, .. } = Self::failure(error);
        let expandable = summary.as_ref().is_some_and(|s| s != text)
            || text.encode_utf16().count() > 180
            || text.contains('\n');
        let content = if expanded {
            text.to_owned()
        } else {
            summary.unwrap_or_else(|| text.to_owned())
        };
        col()
            .gap(px(4.))
            .pt(px(if compact { 3. } else { 1. }))
            .child(
                div()
                    // The larger compact close target leaves four extra
                    // pixels beside the text for the expanded payload.
                    .when(compact && expanded, |s| s.mr(px(-4.)))
                    .when(expandable && !expanded, |s| {
                        s.line_clamp(3).max_h(px(60.)).overflow_hidden()
                    })
                    .child(content),
            )
            .when(expandable, |s| {
                s.child(
                    div()
                        .id("toggle-error-detail")
                        .aria_expanded(expanded)
                        .self_start()
                        .focusable()
                        .tab_stop(true)
                        .focus_visible(|s| s.shadow(self.inset_focus_ring(0.)))
                        .cursor_pointer()
                        .text_color(self.dim())
                        .font_weight(weight())
                        .hover(|s| s.underline())
                        .child(if expanded {
                            "Show less"
                        } else {
                            "Show full error"
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if !this.folded.remove(&key) {
                                this.folded.insert(key.clone());
                            }
                            cx.notify();
                        })),
                )
            })
    }

    pub(super) fn thread_failure(&self, thread: &api::Thread) -> Option<&api::Message> {
        self.messages.last().filter(|m| {
            !thread.running
                && matches!(m.role, api::Role::Error)
                && !self.dismissed_thread_errors.contains(&m.id)
        })
    }

    pub(super) fn failure_alerts(
        &self,
        thread: &api::Thread,
        compact: bool,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let provider = self.provider_failure_card(cx);
        let error = self.thread_failure(thread);
        if provider.is_none() && error.is_none() {
            return None;
        }
        Some(
            col()
                .absolute()
                .top(px(12.))
                .left(px(16.))
                .right(px(16.))
                .items_center()
                .gap(px(12.))
                .children(provider)
                .when_some(error, |s, error| {
                    let key = error.id;
                    let alert = self
                        .failure_card(
                            "circle-alert",
                            self.failure_detail(error, compact, cx),
                            self.dismiss_failure(
                                "dismiss-thread-error",
                                "Dismiss error".to_owned(),
                                compact,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.dismissed_thread_errors.insert(key);
                                    if this.near_bottom() {
                                        this.timeline.scroll_to_bottom();
                                    }
                                    cx.notify();
                                },
                            )),
                        )
                        .pb(px(12.));
                    s.child(col().w_full().max_w(px(768.)).items_center().child(alert))
                }),
        )
    }
}
