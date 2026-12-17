use super::*;
use g3_server::transport::pairing::ConnectedClient;
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct ScopePopup {
    visible: Option<Id>,
    pinned: bool,
    trigger: Option<Id>,
    card: Option<Id>,
    timer: Option<Task<()>>,
}

impl ScopePopup {
    pub(super) fn dismiss_key(&mut self, key: &str) -> bool {
        if matches!(key, "escape" | "tab") && (self.visible.is_some() || self.timer.is_some()) {
            *self = Self::default();
            return key == "escape";
        }
        false
    }

    fn toggle(&mut self, id: Id) {
        let open = self.visible != Some(id);
        self.card = None;
        self.timer = None;
        self.pinned = open;
        self.visible = open.then_some(id);
    }

    fn hover(&mut self, id: Id, card: bool, over: bool, cx: &mut Context<Workspace>) {
        // Deferred popovers can receive Enter before the trigger receives
        // Leave. Keep the card open while the pointer is over either one.
        let current = if card {
            &mut self.card
        } else {
            &mut self.trigger
        };
        if over {
            *current = Some(id);
        } else if *current == Some(id) {
            *current = None;
        }
        if self.pinned {
            return;
        }
        self.timer = None;
        let target = self.card.or(self.trigger);
        if target == self.visible {
            return;
        }
        self.timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(if target.is_some() {
                    250
                } else {
                    100
                }))
                .await;
            let _ = this.update(cx, |this, cx| {
                let popup = &mut this.preferences.machine_menu.scopes;
                popup.visible = target;
                popup.timer = None;
                cx.notify();
            });
        }));
    }
}

// Only name capabilities actually represented in a G3 grant.
fn name(scope: &Scope) -> &'static str {
    match scope {
        Scope::View => "orchestration:read",
        Scope::Operate => "orchestration:operate",
        Scope::Settings => "settings:write",
        Scope::Providers => "providers:manage",
        Scope::Diagnostics => "diagnostics:read",
        Scope::TerminalRead => "terminal:read",
        Scope::TerminalUse => "terminal:operate",
        Scope::Git => "source-control:write",
        Scope::Read => "filesystem:read",
        Scope::Write => "filesystem:write",
    }
}

impl Workspace {
    fn scope_summary(&self, id: Id, scopes: &[Scope], cx: &Context<Self>) -> Stateful<Div> {
        let n = scopes.len();
        let count = format!("{n} scope{}", if n == 1 { "" } else { "s" });
        let fg = self.fg();
        let hover = cx.listener(move |this, over: &bool, _, cx| {
            this.preferences
                .machine_menu
                .scopes
                .hover(id, false, *over, cx);
        });
        let button = div()
            .id(format!("client-scopes-{id}"))
            .relative()
            .tab_index(0)
            .aria_label(format!("Client scopes: show {count}"))
            .cursor_pointer()
            .text_color(self.dim())
            .hover(move |s| s.text_color(fg))
            .focus_visible(move |s| s.text_color(fg))
            .child(count)
            .child(
                div()
                    .absolute()
                    .bottom_0()
                    .w_full()
                    .h(px(1.))
                    .bg(self.edge()),
            )
            .on_hover(hover)
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                if matches!(event.keystroke.key.as_str(), "space" | "enter") {
                    this.preferences.machine_menu.scopes.toggle(id);
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.preferences.machine_menu.scopes.toggle(id);
                cx.notify();
            }));
        if self.preferences.machine_menu.scopes.visible != Some(id) {
            return button;
        }
        let card = col()
            .id("client-scopes-card")
            .occlude()
            .rounded(px(6.))
            .shadow_lg()
            .border_1()
            .border_color(self.field_border())
            .bg(self.surface())
            .text_color(fg)
            .text_size(px(12.))
            .line_height(px(16.))
            .whitespace_nowrap()
            .py(px(4.))
            .px(px(8.))
            .gap(px(2.))
            .child(
                div()
                    .font_weight(weight())
                    .mb(px(2.))
                    .child("Granted scopes"),
            )
            .children(scopes.iter().map(|scope| {
                div()
                    .text_color(fg.opacity(0.85))
                    .font_family(self.code_font().to_owned())
                    .child(name(scope))
            }))
            .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                this.preferences
                    .machine_menu
                    .scopes
                    .hover(id, true, *over, cx);
            }));
        button
            .on_mouse_down_out(cx.listener(move |this, _, _, cx| {
                if this.preferences.machine_menu.scopes.card == Some(id) {
                    return;
                }
                this.preferences.machine_menu.scopes = ScopePopup::default();
                cx.notify();
            }))
            .child(
                deferred(
                    div().absolute().left_0().top(px(-4.)).child(
                        anchored()
                            .anchor(Anchor::BottomLeft)
                            .snap_to_window_with_margin(px(6.))
                            .child(card),
                    ),
                )
                .priority(6),
            )
    }

    pub(super) fn client_row(
        &self,
        session: Option<ConnectedClient>,
        started: Instant,
        cx: &Context<Self>,
    ) -> Div {
        let local = session.is_none();
        let (id, label, started, scopes) = if let Some(remote) = &session {
            (
                remote.id,
                if remote.label.is_empty() {
                    "Remote link"
                } else {
                    remote.label.as_str()
                },
                remote.connected,
                remote.scopes.as_deref(),
            )
        } else {
            (
                Id::nil(),
                "G3 Code Desktop",
                started,
                Some(
                    self.state
                        .client_scopes
                        .as_deref()
                        .unwrap_or(&Scope::STANDARD),
                ),
            )
        };
        let live = !self.disconnected;
        let age = started.elapsed().as_secs();
        let message = if !live {
            "Disconnected".to_owned()
        } else if age < 60 {
            format!("Connected for {age}s")
        } else if age < 3600 {
            format!("Connected for {}m", age / 60)
        } else {
            format!("Connected for {}h {}m", age / 3600, age / 60 % 60)
        };
        let status = if live { rgb(0x00bc90) } else { self.dim() };
        let dot = self.with_hint(
            row()
                .id(format!("status-{id}"))
                .size(px(12.))
                .justify_center()
                .child(div().size(px(8.)).rounded_full().bg(status)),
            format!("client-status-{id}"),
            message,
            true,
            cx,
        );
        let heading = row()
            .min_h(px(20.))
            .gap(px(6.))
            .font_weight(weight())
            .child(dot)
            .child(div().min_w_0().truncate().child(label.to_owned()))
            .when(local, |s| {
                s.child(
                    small()
                        .flex_none()
                        .font_weight(FontWeight::NORMAL)
                        .text_size(px(10.))
                        .line_height(px(14.))
                        .text_color(self.dim().opacity(0.8))
                        .rounded(px(5.))
                        .border_1()
                        .border_color(self.edge().opacity(0.5))
                        .bg(self.surface())
                        .px(px(4.))
                        .py(px(2.))
                        .child("This device"),
                )
            });
        let info = row()
            .flex_wrap()
            .text_size(px(12.))
            .line_height(px(16.))
            .text_color(self.dim())
            .when(local, |s| s.child("Desktop · 127.0.0.1 · "))
            .when_some(scopes, |s, grants| {
                s.child(self.scope_summary(id, grants, cx))
            })
            .when(scopes.is_none(), |s| s.child("Linked environment"));
        row()
            .px(self.settings_inset())
            .py(px(12.))
            .when(self.preferences.phone && local, |s| s.pb(px(24.)))
            .gap(px(8.))
            .flex_none()
            .child(
                col()
                    .min_w_0()
                    .flex_1()
                    .gap(px(4.))
                    .child(heading)
                    .child(info),
            )
            .when(!local, |s| {
                s.child(
                    self.settings_button(format!("revoke-{id}"), cx, move |this, _, _| {
                        if let Some(access) = &this.client.sharing {
                            access.revoke_session(id);
                        }
                    })
                    .tab_index(0)
                    .focus_visible(|s| s.shadow(self.inset_focus_ring(1.)))
                    .h(px(24.))
                    .text_size(px(12.))
                    .text_color(rgb(0xf85454))
                    .child("Revoke"),
                )
            })
    }
}
