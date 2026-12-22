use super::*;
use Scope::*;

struct ActiveLink {
    label: String,
    url: String,
    scopes: Vec<Scope>,
    expires: std::time::Instant,
    network: bool,
}

#[derive(Default)]
pub(in crate::ui::settings) struct PairingForm {
    cancelled: Option<(String, Vec<Scope>, bool)>,
    allow_reconnect: bool,
    label: Option<Entity<InputState>>,
    selected: Vec<Scope>,
    scroll: ScrollHandle,
    cursor: Option<Control>,
    focus: Option<FocusHandle>,
    reveal: std::rc::Rc<std::cell::Cell<bool>>,
    active_link: Option<ActiveLink>,
    mcp_copied: Option<String>,
}

impl PairingForm {
    pub(in crate::ui::settings) fn clear_draft(&mut self) {
        self.cancelled = None;
        self.allow_reconnect = false;
        self.label = None;
        self.selected.clear();
        self.scroll = ScrollHandle::new();
        self.cursor = None;
        self.focus = None;
        self.reveal = Default::default();
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Control {
    Viewport,
    Label,
    ReadOnly,
    Standard,
    Reconnect,
    Permission(Scope),
    Cancel,
    Create,
    Close,
}

const PERMISSIONS: [(Option<Scope>, &str, &str); 17] = [
    (
        Some(View),
        "View environment",
        "Read threads, status, and configuration.",
    ),
    (
        Some(Operate),
        "Operate tasks",
        "Start, update, and stop tasks.",
    ),
    (
        Some(Settings),
        "Change environment settings",
        "Edit environment preferences and keybindings.",
    ),
    (
        Some(Providers),
        "Manage providers",
        "Add, refresh, and remove providers that use the server’s existing commands.",
    ),
    (
        None,
        "Maintain environment",
        "Update the server and control environment processes.",
    ),
    (
        None,
        "Control previews",
        "Open browser previews and host browser automation.",
    ),
    (
        Some(Diagnostics),
        "View diagnostics and usage",
        "Read process diagnostics, resource history, and usage totals.",
    ),
    (
        Some(TerminalRead),
        "View terminals",
        "Read existing terminal output and status.",
    ),
    (
        Some(TerminalUse),
        "Use terminals",
        "Create terminals and send input to running shells.",
    ),
    (
        Some(Git),
        "Change source control",
        "Commit, push, manage branches and repositories, and change pull requests.",
    ),
    (
        Some(Read),
        "Read files",
        "Browse host files, search workspaces, and inspect local changes.",
    ),
    (
        Some(Write),
        "Write files",
        "Edit workspace files and save plans to disk.",
    ),
    (
        None,
        "View access",
        "Inspect pairing links and authorized clients.",
    ),
    (
        None,
        "Manage access",
        "Issue and revoke credentials for other clients.",
    ),
    (None, "View relay", "Inspect managed relay connectivity."),
    (
        None,
        "Manage relay",
        "Update relay preferences or unlink G3 Connect.",
    ),
    (
        None,
        "Configure relay (admin)",
        "Set up or replace G3 Connect, including its trusted pairing credential issuer.",
    ),
];

impl Workspace {
    pub(super) fn open_pairing(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let active_link = self.preferences.pairing.active_link.take();
        let mcp_copied = self.preferences.pairing.mcp_copied.take();
        let (label, selected, allow_reconnect) = self
            .preferences
            .pairing
            .cancelled
            .take()
            .unwrap_or_else(|| (String::new(), Scope::STANDARD.to_vec(), false));
        let input = cx.new(|cx| {
            InputState::new(w, cx)
                .placeholder("e.g. Living room iPad")
                .default_value(label)
        });
        input.update(cx, |f, cx| f.focus(w, cx));
        self.preferences.pairing = PairingForm {
            label: Some(input),
            selected,
            allow_reconnect,
            focus: Some(cx.focus_handle()),
            active_link,
            mcp_copied,
            ..Default::default()
        };
        self.preferences.dialog = Some(Dialog::Pairing);
    }

    fn close_access(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.menu == Some(Menu::Mcp) {
            self.act(Act::Dismiss, w, cx);
            return;
        }
        let pairing = self.preferences.dialog == Some(Dialog::Pairing);
        self.preferences.dialog = None;
        if pairing {
            self.preferences.pairing.clear_draft();
        }
        let trigger = if pairing { "create-link" } else { "mcp-config" };
        let trigger = self.preferences.discovery.control(&trigger.into(), cx);
        // Returning to the opener after a resize preserves the page scroll.
        // Only an actual Tab move should reveal a different control.
        self.preferences.row_focus = Some(trigger.clone());
        trigger.focus(w, cx);
        cx.notify();
    }

    pub(super) fn accent_button_focus(&self, button: Stateful<Div>) -> Stateful<Div> {
        button.relative().child(
            div()
                .absolute()
                .inset(px(2.))
                .rounded(px(6.))
                .border_1()
                .border_color(self.bg()),
        )
    }

    fn copy_mcp_config(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(access) = &self.client.sharing {
            let config = access.mcp_config();
            cx.write_to_clipboard(ClipboardItem::new_string(config.clone()));
            self.preferences.expanded.remove("mcp-copied");
            self.preferences.pairing.mcp_copied = Some(config);
            self.close_access(w, cx);
        }
    }

    pub(in crate::ui) fn mcp_key(
        &mut self,
        key: &str,
        shift: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.menu != Some(Menu::Mcp)
            && (self.menu.is_some() || self.preferences.dialog != Some(Dialog::Mcp))
        {
            return false;
        }
        let close = self.preferences.discovery.control(&"mcp-close".into(), cx);
        let copy = self.preferences.discovery.control(&"mcp-copy".into(), cx);
        match key {
            "escape" => self.close_access(w, cx),
            "tab" => {
                if self.client.sharing.is_none()
                    || copy.is_focused(w)
                    || (!shift && !close.is_focused(w))
                {
                    close.focus(w, cx);
                } else {
                    copy.focus(w, cx);
                }
            }
            "space" | "enter" if close.is_focused(w) => self.close_access(w, cx),
            "space" | "enter" if copy.is_focused(w) => self.copy_mcp_config(w, cx),
            "space" | "enter" => {}
            _ => return false,
        }
        true
    }

    fn mcp_panel(&self, compact: bool, window: &Window, cx: &Context<Self>) -> Stateful<Div> {
        let panel = col()
            .id("mcp-panel")
            .min_h_0()
            .overflow_y_scroll()
            .border_t_1()
            .border_color(self.settings_line())
            .bg(if self.state.options.light {
                self.bg()
            } else {
                self.fg().opacity(0.02)
            })
            .px(px(24.))
            .py(px(20.));
        let label = |text: &'static str| {
            div()
                .text_size(px(16.))
                .line_height(px(24.))
                .font_weight(weight())
                .child(text)
        };
        let Some(access) = &self.client.sharing else {
            return panel.child(label("G3 Connect is not available in this build."));
        };
        let preview = self
            .preferences
            .pairing
            .mcp_copied
            .as_deref()
            .filter(|_| access.can_revoke())
            .and_then(|raw| serde_json::from_str::<serde_json::Value>(raw).ok())
            .and_then(|val| serde_json::to_string_pretty(&val).ok())
            .unwrap_or_else(|| {
                serde_json::to_string_pretty(&serde_json::json!({
                    "mcpServers": {
                        "g3code": {
                            "url": format!("{}mcp", access.url()),
                            "headers": {
                                "Authorization": "Bearer <generated on copy>"
                            }
                        }
                    }
                }))
                .unwrap_or_default()
            });
        let copy = self.preferences.discovery.control(&"mcp-copy".into(), cx);
        panel.child(
            col().flex_none().items_start().gap(px(12.))
                .child(label("Use a local MCP client"))
                .child(col().w_full().text_size(px(14.)).line_height(px(20.))
                    .whitespace_normal().gap(px(4.)).text_color(self.dim())
                    .child("Copy a read-only configuration for an app running on this machine. Cloud access through G3 Connect is unavailable.")
                    .child("Revoke others invalidates the credential for every app using this configuration."))
                .child(
                    div()
                        .w_full()
                        .p(px(12.))
                        .rounded(px(8.))
                        .border_1()
                        .border_color(self.edge())
                        .bg(self.surface())
                        .font_family(self.code_font().to_owned())
                        .text_size(px(12.))
                        .line_height(px(18.))
                        .text_color(self.dim())
                        .overflow_hidden()
                        .child(preview),
                )
                .child(self.settings_control("confirm-access", cx, Self::copy_mcp_config)
                    .track_focus(&copy)
                    .when(copy.is_focused(window) && (window.last_input_was_keyboard() || self.preferences.nav_focus.as_ref() == Some(&copy)), |s| self.accent_button_focus(s))
                    .px(px(12.)).h(px(if compact {36.} else {32.}))
                    .text_size(px(if compact {16.} else {14.}))
                    .bg(self.settings_accent()).text_color(rgb(0xffffff))
                    .hover(|s| s.opacity(0.88)).child("Copy configuration"))
        )
    }

    fn pairing_action(&mut self, action: Control, w: &mut Window, cx: &mut Context<Self>) {
        let form = &mut self.preferences.pairing;
        let selected = &mut form.selected;
        form.cursor = Some(action);
        match action {
            Control::Viewport => {}
            Control::Label => {
                if let Some(input) = &form.label {
                    input.update(cx, |s, cx| {
                        s.focus(w, cx);
                        s.select_all(w, cx);
                    });
                }
                return;
            }
            Control::Close => return self.close_access(w, cx),
            Control::Cancel => {
                // The footer's Cancel closes the form without resetting it.
                // Escape, X and leaving Sharing & access discard the draft.
                let label = form
                    .label
                    .as_ref()
                    .map(|field| field.read(cx).value().to_string())
                    .unwrap_or_default();
                let draft = (label, std::mem::take(selected), form.allow_reconnect);
                self.close_access(w, cx);
                self.preferences.pairing.cancelled = Some(draft);
                return;
            }
            Control::Create => {
                if let Some(access) = &self.client.sharing {
                    let label: String = form
                        .label
                        .as_ref()
                        .map(|input| input.read(cx).value().trim().chars().take(80).collect())
                        .unwrap_or_default();
                    let scopes = selected.clone();
                    let value =
                        access.create_link(label.clone(), scopes.clone(), form.allow_reconnect);
                    let network = access.network_url().is_some();
                    cx.write_to_clipboard(ClipboardItem::new_string(value.clone()));
                    self.preferences.expanded.remove("invitation-copied");
                    self.preferences.pairing.active_link = Some(ActiveLink {
                        label,
                        url: value,
                        scopes,
                        expires: std::time::Instant::now() + std::time::Duration::from_secs(300),
                        network,
                    });
                    cx.spawn(async move |weak, cx| {
                        for _ in 0..10 {
                            cx.background_executor()
                                .timer(std::time::Duration::from_secs(30))
                                .await;
                            let keep = weak
                                .update(cx, |this, cx| {
                                    let active = this
                                        .preferences
                                        .pairing
                                        .active_link
                                        .as_ref()
                                        .is_some_and(|l| l.expires > std::time::Instant::now());
                                    cx.notify();
                                    active
                                })
                                .unwrap_or(false);
                            if !keep {
                                break;
                            }
                        }
                    })
                    .detach();
                }
                return self.close_access(w, cx);
            }
            Control::ReadOnly => *selected = Scope::READ_ONLY.to_vec(),
            Control::Standard => *selected = Scope::STANDARD.to_vec(),
            Control::Reconnect => form.allow_reconnect = !form.allow_reconnect,
            Control::Permission(View) => {} // Required by the desktop subscription.
            Control::Permission(scope) => {
                if selected.contains(&scope) {
                    selected
                        .retain(|v| *v != scope && !(scope == TerminalRead && *v == TerminalUse));
                } else {
                    if scope == TerminalUse && !selected.contains(&TerminalRead) {
                        selected.push(TerminalRead);
                    }
                    selected.push(scope);
                }
            }
        }
        if let Some(focus) = &form.focus {
            focus.focus(w, cx);
        }
        cx.notify();
    }

    pub(in crate::ui::settings) fn pairing_key(
        &mut self,
        key: &str,
        shift: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let form = &mut self.preferences.pairing;
        let current = if form
            .label
            .as_ref()
            .is_some_and(|f| f.read(cx).focus_handle(cx).is_focused(w))
        {
            Control::Label
        } else {
            form.cursor.unwrap_or(Control::Label)
        };
        match key {
            "tab" => {
                let mut stops = Vec::new();
                if form.scroll.max_offset().y > px(0.) || current == Control::Viewport {
                    stops.push(Control::Viewport);
                }
                stops.extend([
                    Control::Label,
                    Control::Reconnect,
                    Control::ReadOnly,
                    Control::Standard,
                ]);
                stops.extend(
                    PERMISSIONS
                        .iter()
                        .filter_map(|(s, _, _)| s.map(Control::Permission)),
                );
                stops.extend([Control::Cancel, Control::Create, Control::Close]);
                let pos = stops.iter().position(|s| *s == current).unwrap_or(0);
                let next = stops[(pos + if shift { stops.len() - 1 } else { 1 }) % stops.len()];
                form.cursor = Some(next);
                form.reveal.set(matches!(next, Control::Permission(_)));
                if matches!(
                    next,
                    Control::Label | Control::Reconnect | Control::ReadOnly | Control::Standard
                ) {
                    form.scroll.set_offset(Point::default());
                }
                if next == Control::Label {
                    self.pairing_action(next, w, cx);
                } else if let Some(focus) = &form.focus {
                    focus.focus(w, cx);
                    cx.notify();
                }
            }
            "escape" => self.close_access(w, cx),
            _ if current == Control::Viewport
                && form.focus.as_ref().is_some_and(|h| h.is_focused(w)) =>
            {
                if !Self::dialog_scroll_key(&form.scroll, key, shift) {
                    return false;
                }
                cx.notify();
            }
            "enter" if current == Control::Label => self.pairing_action(Control::Create, w, cx),
            "enter" | "space"
                if current != Control::Label
                    && form.focus.as_ref().is_some_and(|h| h.is_focused(w)) =>
            {
                if key != "enter" || !matches!(current, Control::Permission(_)) {
                    self.pairing_action(current, w, cx);
                }
            }
            _ => return false,
        }
        true
    }

    pub(super) fn permission_summary(&self, cx: &Context<Self>) -> Div {
        let open = self.preferences.expanded.contains("access-perms");
        let toggle = self
            .settings_control("access-perms", cx, move |this, _, _| {
                if open {
                    this.preferences.expanded.remove("access-perms");
                } else {
                    this.preferences.expanded.insert("access-perms");
                }
            })
            .map(|s| self.sharing_focus(s, "access-perms", 0., cx))
            .h(px(44.))
            .w_full()
            .gap(px(8.))
            .rounded(px(6.))
            .justify_start()
            .child("Permissions")
            .child(
                icon(if open {
                    "chevron-down"
                } else {
                    "chevron-right"
                })
                .text_color(self.dim())
                .size(px(12.)),
            );
        let mut group = col()
            .flex_none()
            .px(self.settings_inset())
            .items_start()
            .child(toggle);
        if open && self.disconnected {
            group = group.child(
                small()
                    .line_height(px(16.))
                    .py(px(12.))
                    .text_color(self.dim())
                    .child("Connect to this environment to view this session’s permissions."),
            );
        } else if open {
            let mut list = col()
                .w_full()
                .gap(px(8.))
                .line_height(px(16.))
                .py(px(12.))
                .text_size(px(12.))
                .child(
                    div()
                        .text_color(self.dim())
                        .mb(px(4.))
                        .child("These permissions apply to this client’s current connection."),
                );
            let columns = if self.preferences.phone { 1 } else { 2 };
            for pair in PERMISSIONS.chunks(columns) {
                let mut line = row()
                    .items_start()
                    .gap(px(24.))
                    .w_full()
                    .line_height(px(16.));
                for &(scope, name, _) in pair {
                    let allowed = scope.map(|s| {
                        self.state
                            .client_scopes
                            .as_ref()
                            .is_none_or(|v| v.contains(&s))
                    });
                    let label = match allowed {
                        Some(true) => "Allowed",
                        Some(false) => "Not granted",
                        None if self.client.sharing.is_some()
                            && matches!(name, "View access" | "Manage access") =>
                        {
                            "Allowed"
                        }
                        None => "Unavailable",
                    };
                    line = line.child(
                        row()
                            .flex_1()
                            .min_w_0()
                            .items_start()
                            .gap(px(12.))
                            .child(div().flex_1().min_w_0().whitespace_normal().child(name))
                            .child(div().flex_none().text_color(self.dim()).child(label)),
                    );
                }
                if pair.len() < columns {
                    line = line.child(div().flex_1());
                }
                list = list.child(line);
            }
            group = group.child(list);
        }
        if let Some(access) = &self.client.sharing {
            let phone = self.preferences.phone;
            let button_h = px(if phone { 28. } else { 24. });
            let button_text = px(if phone { 14. } else { 12. });
            if let Some(link) = self.preferences.pairing.active_link.as_ref().filter(|l| {
                access.has_invitation()
                    && access.network_url().is_some() == l.network
                    && l.expires > std::time::Instant::now()
            }) {
                let remaining = link
                    .expires
                    .saturating_duration_since(std::time::Instant::now())
                    .as_secs();
                let expiry = if remaining >= 60 {
                    format!("Expires in {}m", remaining.div_ceil(60))
                } else {
                    format!("Expires in {}s", remaining.max(1))
                };
                let title_text = if link.label.is_empty() {
                    "Active pairing link".to_owned()
                } else {
                    link.label.clone()
                };
                let scope_count = link.scopes.len();
                let scope_text = format!(
                    "{scope_count} scope{}",
                    if scope_count == 1 { "" } else { "s" }
                );
                let url = link.url.clone();
                let code = url.split_once("#token=").map(|(_, token)| token.to_owned());
                let code_font = self.code_font().to_owned();
                let copy_url = url.clone();
                let mut actions = row().w_full().flex_wrap().gap(px(8.)).child(
                    self.settings_control("copy-active-link", cx, move |this, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(copy_url.clone()));
                        this.toast = Some("Pairing link copied".into());
                    })
                    .h(button_h)
                    .px(px(8.))
                    .text_size(button_text)
                    .bg(self.settings_accent())
                    .text_color(rgb(0xffffff))
                    .hover(|s| s.opacity(0.88))
                    .child(icon("copy").size(px(12.)).text_color(rgb(0xffffff)))
                    .child("Copy link"),
                );
                if let Some(code_value) = code.clone() {
                    actions = actions.child(
                        self.settings_button("copy-active-code", cx, move |this, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(code_value.clone()));
                            this.toast = Some("Pairing code copied".into());
                        })
                        .h(button_h)
                        .px(px(8.))
                        .text_size(button_text)
                        .child("Copy code"),
                    );
                }
                actions = actions
                    .child(spacer())
                    .child(
                        self.settings_button("dismiss-active-link", cx, |this, _, _| {
                            this.preferences.pairing.active_link = None;
                        })
                        .h(button_h)
                        .px(px(8.))
                        .text_size(button_text)
                        .child("Dismiss"),
                    )
                    .child(
                        self.settings_button("revoke-active-link", cx, |this, _, _| {
                            if let Some(access) = &this.client.sharing {
                                access.revoke();
                            }
                            this.preferences.pairing.active_link = None;
                            this.preferences.pairing.mcp_copied = None;
                            this.preferences.expanded.remove("invitation-copied");
                            this.preferences.expanded.remove("mcp-copied");
                        })
                        .aria_label("Revoke pairing link")
                        .h(button_h)
                        .px(px(8.))
                        .text_size(button_text)
                        .text_color(rgb(0xf85454))
                        .child("Revoke"),
                    );
                let mut code_box = col()
                    .w_full()
                    .gap(px(4.))
                    .p(px(8.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(self.settings_line())
                    .bg(self.bg())
                    .child(
                        row()
                            .w_full()
                            .min_w_0()
                            .gap(px(8.))
                            .child(small().flex_none().text_color(self.dim()).child("Link"))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .font_family(code_font.clone())
                                    .text_size(px(12.))
                                    .child(url),
                            ),
                    );
                if let Some(code_text) = code {
                    code_box = code_box.child(
                        row()
                            .w_full()
                            .min_w_0()
                            .gap(px(8.))
                            .child(small().flex_none().text_color(self.dim()).child("Code"))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .font_family(code_font)
                                    .text_size(px(12.))
                                    .text_color(self.dim())
                                    .child(code_text),
                            ),
                    );
                }
                group = group.child(
                    col()
                        .id("active-pairing-link-card")
                        .w_full()
                        .mb(px(12.))
                        .p(px(12.))
                        .gap(px(10.))
                        .rounded(px(8.))
                        .border_1()
                        .border_color(self.edge())
                        .bg(self.surface())
                        .child(
                            row()
                                .w_full()
                                .flex_wrap()
                                .gap(px(8.))
                                .child(
                                    icon("link")
                                        .size(px(14.))
                                        .text_color(self.settings_accent()),
                                )
                                .child(div().font_weight(weight()).child(title_text))
                                .when(!link.label.is_empty(), |s| {
                                    s.child(
                                        small()
                                            .px(px(6.))
                                            .py(px(1.))
                                            .rounded(px(4.))
                                            .bg(self.over())
                                            .text_color(self.dim())
                                            .child("Pairing link"),
                                    )
                                })
                                .child(small().text_color(self.dim()).child(scope_text))
                                .child(spacer())
                                .child(
                                    row()
                                        .gap(px(4.))
                                        .text_size(px(12.))
                                        .text_color(self.dim())
                                        .child(icon("clock").size(px(12.)))
                                        .child(expiry),
                                ),
                        )
                        .child(
                            small()
                                .w_full()
                                .whitespace_normal()
                                .text_color(self.dim())
                                .child(if link.network {
                                    "Valid once. Paste this link in Add environment on a device on your private network."
                                } else {
                                    "Valid once. Paste this link in Add environment on this machine or through a private tunnel."
                                }),
                        )
                        .child(code_box)
                        .child(actions),
                );
            }
            if let Some(config) = self
                .preferences
                .pairing
                .mcp_copied
                .as_ref()
                .filter(|_| access.can_revoke())
            {
                let copy_config = config.clone();
                group = group.child(
                    row()
                        .id("mcp-copied-row")
                        .w_full()
                        .flex_wrap()
                        .mb(px(12.))
                        .p(px(12.))
                        .gap(px(8.))
                        .rounded(px(8.))
                        .border_1()
                        .border_color(self.edge())
                        .bg(self.surface())
                        .child(
                            col()
                                .flex_1()
                                .min_w_0()
                                .gap(px(2.))
                                .child(
                                    row()
                                        .gap(px(6.))
                                        .font_weight(weight())
                                        .child(icon("plug").size(px(14.)).text_color(self.dim()))
                                        .child("Configuration copied"),
                                )
                                .child(small().whitespace_normal().text_color(self.dim()).child(
                                    "Paste the read-only configuration into your MCP client.",
                                )),
                        )
                        .child(
                            row()
                                .flex_none()
                                .ml_auto()
                                .gap(px(8.))
                                .child(
                                    self.settings_button(
                                        "copy-mcp-again",
                                        cx,
                                        move |this, _, cx| {
                                            cx.write_to_clipboard(ClipboardItem::new_string(
                                                copy_config.clone(),
                                            ));
                                            this.toast = Some("MCP configuration copied".into());
                                        },
                                    )
                                    .h(button_h)
                                    .px(px(8.))
                                    .text_size(button_text)
                                    .child("Copy again"),
                                )
                                .child(
                                    self.settings_button("dismiss-mcp-copied", cx, |this, _, _| {
                                        this.preferences.pairing.mcp_copied = None;
                                    })
                                    .aria_label("Dismiss configuration copied notice")
                                    .h(button_h)
                                    .px(px(8.))
                                    .text_size(button_text)
                                    .child("Dismiss"),
                                ),
                        ),
                );
            }
        }
        group
    }

    pub(in crate::ui::settings) fn sharing_dialog(
        &self,
        kind: Dialog,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let pairing = kind == Dialog::Pairing;
        let compact = window.viewport_size().width < px(640.);
        let form = &self.preferences.pairing;
        let active = form.cursor.filter(|_| {
            pairing
                && form.focus.as_ref().is_some_and(|h| h.is_focused(window))
                && (window.last_input_was_keyboard() || form.focus == self.preferences.nav_focus)
        });
        let close = Self::close_access;
        let heading = if pairing {
            "Create pairing link".to_owned()
        } else {
            format!("Use G3 Code in another app (MCP) · {}", self.machine())
        };
        let mut card = col()
            .id("access-card")
            .relative()
            .max_w_full()
            .w(px(if pairing {448.} else {576.}))
            .max_h_full()
            .bg(self.bg())
            .when_some(form.focus.as_ref().filter(|_| pairing), |s,h| s.track_focus(h))
            .when(compact, |s| s.w_full().border_t_1())
            .when(!compact, |s| s.rounded(px(16.)).border_1().shadow_lg())
            .border_color(self.edge())
            .on_click(|_,_,cx|cx.stop_propagation())
            .child(
                col().flex_none().gap(px(8.))
                    .px(px(24.)).pt(px(24.)).pb(px(if compact {17.} else {13.}))
                    .child(title(heading).text_size(px(20.)).line_height(px(27.5)).pr(px(12.))
                        .when(compact, |s| s.relative().top(px(-1.))))
                    .when(pairing, |s| s.child(
                        div().text_color(self.dim()).text_size(px(if compact {14.} else {13.8})).line_height(px(20.))
                            .whitespace_normal()
                            .child("Generate a one-time link that another device can use to pair with this backend as an authorized client.")
                    ))
            )
            .child(self.settings_control("close-access",cx,close)
                .when(!pairing, |s| s.track_focus(&self.preferences.discovery.control(&"mcp-close".into(),cx))
                    .focus_visible(|s| s.shadow(self.inset_focus_ring(2.))))
                .when(active == Some(Control::Close),|s| s.shadow(self.inset_focus_ring(2.)))
                .map(|s| self.environment_close_button(s, compact)));
        if let Some(field) = self.preferences.pairing.label.as_ref().filter(|_| pairing) {
            let selected = &form.selected;
            let muted = self.scheme_color(
                "surface",
                if self.state.options.light {
                    rgb(0xfafafa)
                } else {
                    rgb(0x080808)
                },
            );
            let mut list = col()
                .flex_none()
                .rounded(px(8.))
                .border_1()
                .bg(muted.opacity(0.25))
                .border_color(self.field_border());
            for (i, (scope, label, detail)) in PERMISSIONS.into_iter().enumerate() {
                let checked = scope.is_some_and(|s| selected.contains(&s));
                let focused = scope.is_some_and(|s| active == Some(Control::Permission(s)));
                let item = row()
                    .when(focused, |item| {
                        let scroll = form.scroll.clone();
                        let reveal = form.reveal.clone();
                        item.on_children_prepainted(move |bounds, w, _| {
                            // Scroll only on a keyboard move. Wheel scrolling must
                            // remain free to move the focused row out of view.
                            let Some(mark) = bounds.first() else {return};
                            let viewport = scroll.bounds();
                            if !reveal.replace(false)
                                || mark.top() >= viewport.top() && mark.bottom() <= viewport.bottom()
                            {
                                return;
                            }
                            let offset = scroll.offset();
                            let y = offset.y + viewport.center().y - mark.center().y;
                            scroll.set_offset(point(offset.x, y.clamp(-scroll.max_offset().y, px(0.))));
                            w.refresh();
                        })
                    })
                    .id(("pair-scope", i))
                    .flex_none()
                    .px(px(12.))
                    .py(px(10.))
                    .items_start()
                    .gap(px(12.))
                    .when(i > 0, |r| r.border_t_1().border_color(self.settings_line()))
                    .when(scope.is_none(), |s| s.opacity(0.5))
                    .when_some(scope, |s, perm| {
                        s.when(perm!=View, |s| s.cursor_pointer())
                        .hover(|s| s.bg(muted.opacity(0.4)))
                        .on_click(cx.listener(move |this, _, w, cx| {
                            cx.stop_propagation();
                            this.pairing_action(Control::Permission(perm), w, cx);
                        }))
                    })
                    .child(
                        self.checkbox_mark(checked, false, compact).mt(px(2.))
                            .when(focused, |s| self.focus_checkbox(s,checked)),
                    )
                    .child(
                        col().flex_1().min_w_0().text_size(px(12.)).line_height(px(16.))
                            .child(div().font_weight(weight()).child(label))
                            .child(div().w_full().line_height(px(16.5)).text_color(self.dim()).whitespace_normal().child(detail))
                            .when(scope==Some(TerminalUse) && checked, |s| s.child(
                                div().w_full().whitespace_normal().text_color(rgb(0xffbb00))
                                .child("Terminal commands can read or change files within the server account’s permissions.")
                            )),
                    );
                list = list.child(item);
            }
            let preset = |id: &'static str, name: &'static str, action: Control| {
                self.settings_button(id, cx, move |this, w, cx| {
                    this.pairing_action(action, w, cx)
                })
                .bg(self.outline_fill())
                .h(px(if compact { 28. } else { 24. }))
                .px(px(7.))
                .when(compact, |s| s.text_size(px(14.)))
                .when(active == Some(action), |s| {
                    s.shadow(self.inset_focus_ring(2.))
                })
                .child(name)
            };
            let mut content = col()
                .id("pair-options")
                .track_scroll(&form.scroll)
                .when(cfg!(target_os = "linux"), |s| s.line_height(px(40.)))
                .overflow_y_scroll()
                .min_h_0()
                .px(px(24.))
                .pt(px(4.))
                .pb(px(3.))
                .child(
                    self.environment_field("Client label (optional)", field, false, window, cx)
                        .flex_none()
                        .mb(px(16.)),
                )
                .child(self.settings_click("allow-desktop-reconnect",cx,|this,w,cx|this.pairing_action(Control::Reconnect,w,cx))
                    .flex_none().justify_start().gap(px(7.)).mb(px(4.))
                    .when(active==Some(Control::Reconnect),|s|s.shadow(self.inset_focus_ring(2.)))
                    .child(icon(if form.allow_reconnect{"square-check"}else{"square"}))
                    .child("Allow this desktop to reconnect"))
                .child(small().flex_none().mb(px(12.)).whitespace_normal().line_height(px(16.)).text_color(self.dim())
                    .child("The same permissions apply for up to 30 days. Revoking access or restarting this server ends access."))
                .child(
                    row()
                        .gap(px(4.))
                        .flex_none()
                        .mb(px(12.))
                        .text_size(px(12.))
                        .child(
                            col()
                                .flex_1()
                                .min_w_0()
                                .line_height(px(16.))
                                .child(div().font_weight(weight()).child("Permissions"))
                                .child(
                                    div()
                                        .whitespace_normal()
                                        .text_color(self.dim())
                                        .child("Limit what the paired client can do."),
                                ),
                        )
                        .child(preset("access-read", "Read only", Control::ReadOnly))
                        .child(preset("access-standard", "Standard", Control::Standard)),
                )
                .child(list);
            if selected.contains(&Operate) || selected.contains(&Providers) {
                content = content.child(
                    small()
                        .line_height(px(16.))
                        .mt(px(12.))
                        .flex_none()
                        .whitespace_normal()
                        .text_color(rgb(0xffbb00))
                        .child("Agents can use the server account’s file permissions."),
                );
            }
            card = card.child(self.dialog_panel(
                content,
                &form.scroll,
                active == Some(Control::Viewport),
                compact,
            ));
        } else {
            card = card.child(self.mcp_panel(compact, window, cx));
        }
        if pairing && self.client.sharing.is_some() {
            let size = if compact { 36. } else { 32. };
            card = card.child(
                row()
                    .flex_none()
                    .justify_end()
                    .gap(px(8.))
                    .px(px(24.))
                    .py(px(16.))
                    .when(compact, |s| s.flex_col_reverse().text_size(px(16.)))
                    .child(
                        self.settings_button("cancel-access", cx, |this, w, cx| {
                            this.pairing_action(Control::Cancel, w, cx);
                        })
                        .h(px(size))
                        .px(px(11.))
                        .bg(self.outline_fill())
                        .when(compact, |s| s.w_full())
                        .when(active == Some(Control::Cancel), |s| {
                            s.shadow(self.inset_focus_ring(1.))
                        })
                        .child("Cancel"),
                    )
                    .child(
                        self.settings_control("confirm-access", cx, move |this, w, cx| {
                            this.pairing_action(Control::Create, w, cx);
                        })
                        .h(px(size))
                        .px(px(12.))
                        .when(compact, |s| s.w_full())
                        .when(active == Some(Control::Create), |s| {
                            self.accent_button_focus(s)
                        })
                        .bg(self.settings_accent())
                        .hover(|s| s.opacity(0.88))
                        .text_color(rgb(0xffffff))
                        .child("Create link"),
                    ),
            );
        }
        col()
            .id("access-dialog")
            .absolute()
            .inset_0()
            .when(!compact, |s| s.p(px(16.)).justify_center())
            .when(compact, |s| s.pt(px(48.)).justify_end())
            .items_center()
            .occlude()
            .bg(self.dialog_tint(self.menu != Some(Menu::Mcp), 0x000000cb))
            .on_click(cx.listener(move |this, _, w, cx| {
                close(this, w, cx);
                cx.stop_propagation();
                cx.notify();
            }))
            .child(card)
    }
}
