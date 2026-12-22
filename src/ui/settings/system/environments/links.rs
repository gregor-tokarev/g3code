use super::*;
use api::LinkRequest;
use dialog::Form;

struct Target {
    name: String,
    address: Entity<InputState>,
    code: Entity<InputState>,
    selected: bool,
    pending: Option<u64>,
}

impl Target {
    fn address(&self, cx: &App) -> String {
        self.address.read(cx).value().trim().to_owned()
    }
    fn credentials(&self, cx: &App) -> (String, String) {
        let address = self.address(cx);
        crate::client::pairing_fields(&address)
            .unwrap_or_else(|| (address, self.code.read(cx).value().trim().to_owned()))
    }
}

pub(super) struct LinkForm {
    source: EntityId,
    source_name: String,
    many: bool,
    index: usize,
    highlight: Option<usize>,
    focused: bool,
    remember: bool,
    remember_focused: bool,
    targets: Vec<Target>,
    errors: Vec<String>,
}

pub(super) fn option(i: usize) -> (&'static str, &'static str, &'static str) {
    if i == 0 {
        (
            "Read only",
            "eye",
            "Read projects and threads. Cannot start, message or change anything.",
        )
    } else {
        let (p, icon, hint) = &menus::MODES[i - 1];
        (p.label(), icon, hint)
    }
}

impl LinkForm {
    fn count(&self) -> usize {
        self.targets.iter().filter(|t| t.selected).count()
    }
    fn busy(&self) -> bool {
        self.targets.iter().any(|t| t.pending.is_some())
    }
    fn valid(&self, cx: &App) -> bool {
        !self.busy()
            && self.count() > 0
            && self.targets.iter().filter(|t| t.selected).all(|t| {
                let (host, code) = t.credentials(cx);
                !host.is_empty() && !code.is_empty()
            })
    }
}

impl Workspace {
    pub(in crate::ui) fn links_on(&self) -> bool {
        self.state.client_scopes.is_none() && self.pref_on("linked-environments", false)
    }

    // Choosing a remote conversation must not hide links owned by the
    // local desktop, or send a new pairing code to the selected remote.
    pub(in crate::ui::settings) fn map_owner<'a>(&'a self, cx: &'a App) -> Option<&'a Self> {
        if !self.client.chooser && self.links_on() {
            return Some(self);
        }
        self.other_hosts(cx)
            .into_iter()
            .map(|(_, owner)| owner)
            .find(|owner| owner.client.local.is_some() && owner.links_on())
    }

    pub(super) fn map_links<'a>(&'a self, cx: &'a App) -> &'a [api::EnvironmentLink] {
        self.map_owner(cx).map_or(&[], |owner| &owner.state.links)
    }

    fn send_link(
        &mut self,
        source: EntityId,
        request: LinkRequest,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<u64> {
        anyhow::ensure!(
            self.map_owner(cx)
                .is_some_and(|owner| owner.host_id == source),
            "The source machine changed. Open Environments again."
        );
        if source == self.host_id {
            return self.client.send(Request::Link(request));
        }
        let view = self
            .other_host(source, cx)
            .ok_or_else(|| anyhow::anyhow!("The source is no longer connected."))?;
        let sender = cx.weak_entity();
        view.update(cx, |owner, _| {
            let serial = owner.client.send(Request::Link(request))?;
            owner
                .preferences
                .environment
                .forwarded_links
                .insert(serial, sender);
            Ok(serial)
        })
    }

    pub(in crate::ui::settings) fn request_link(
        &mut self,
        source: EntityId,
        request: LinkRequest,
        cx: &mut Context<Self>,
    ) {
        if let Err(error) = self.send_link(source, request, cx) {
            self.temporary_notice(error.to_string(), cx);
        }
    }
    pub(in crate::ui::settings) fn links_toggle(&self, cx: &Context<Self>) -> Div {
        let on = self.links_on();
        let owner = self.state.client_scopes.is_none();
        let handle = self
            .preferences
            .discovery
            .control(&"link-connections".into(), cx);
        let focused = self.preferences.nav_focus.as_ref() == Some(&handle);
        let detail = self.tr("Let agents here work on your other machines, and theirs here. Turn it on for each machine, then link them in Connections. While off, nothing new starts over a link; running tasks finish.");
        let link = self.tr("Connections");
        let mut text = self.settings_literal(detail.clone());
        if self.preferences.selected_labels.is_none() {
            let range = detail
                .find(link.as_ref())
                .map(|start| start..start + link.len())
                .unwrap_or(0..detail.len());
            text = text.with_highlights([(
                range,
                HighlightStyle {
                    underline: Some(gpui::UnderlineStyle {
                        thickness: px(1.),
                        ..Default::default()
                    }),
                    background_color: focused.then(|| self.settings_accent().opacity(0.2).into()),
                    ..Default::default()
                },
            )]);
        }
        let line = self
            .setting_layout()
            .child(
                self.settings_label("Linked environments", "")
                    .child(
                        small()
                            .line_height(px(18.))
                            .text_color(self.dim())
                            .child(text),
                    )
                    .when(self.preferences.stacked, |s| s.flex_none().w_full())
                    .when(focused && self.preferences.reveal_row_control, |s| {
                        self.reveal_settings_control(s, false)
                    })
                    .id("link-connections")
                    .track_focus(&handle)
                    .aria_label("Open Connections")
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, w, cx| {
                        this.act(Act::Settings("Environments"), w, cx);
                    })),
            )
            .child(
                self.lab_switch("linked-environments", on, owner, cx, move |this, _| {
                    this.request(Request::Link(LinkRequest::Enable(!on)));
                })
                .aria_label("Linked environments"),
            );
        self.settings_destination(line, "Linked environments")
    }

    pub(super) fn link_form(&mut self, many: bool, w: &mut Window, cx: &mut Context<Self>) {
        self.open_link_form(many, None, w, cx)
    }
    pub(super) fn open_link_form(
        &mut self,
        many: bool,
        prefill: Option<String>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(owner) = self.map_owner(cx) else {
            return;
        };
        let source = owner.host_id;
        let source_name = owner.desktop_host_name(cx);
        let entries = if many {
            self.machines(cx)
                .into_iter()
                .filter(|m| m.view != Some(source))
                .filter_map(|m| match m.endpoint {
                    Some(Endpoint::Direct(url)) => {
                        let selected = self.batch_selected(&Endpoint::Direct(url.clone()));
                        Some((m.name, url, selected))
                    }
                    _ => None,
                })
                .collect()
        } else {
            vec![(String::new(), prefill.unwrap_or_default(), true)]
        };
        let targets = entries
            .into_iter()
            .map(|(name, initial, selected)| {
                let address = cx.new(|cx| {
                    InputState::new(w, cx)
                        .placeholder("https://box.example.ts.net")
                        .default_value(initial)
                });
                let code = cx.new(|cx| {
                    InputState::new(w, cx)
                        .placeholder("Paste a link from Sharing & access on the other machine")
                        .masked(true)
                });
                for input in [&address, &code] {
                    cx.subscribe(input, |this, field, e: &InputEvent, cx| {
                        if let Some(Form::Peer(form)) = &mut this.preferences.environment.dialog {
                            if matches!(e, InputEvent::Change) {
                                form.errors.clear();
                            }
                            if matches!(e, InputEvent::Focus | InputEvent::Change) {
                                form.focused = false;
                                form.remember_focused = false;
                            }
                            if matches!(e, InputEvent::Change)
                                && form.many
                                && !field.read(cx).value().trim().is_empty()
                            {
                                for t in &mut form.targets {
                                    if t.code == field {
                                        t.selected = true;
                                    }
                                }
                            }
                        }
                        cx.notify()
                    })
                    .detach();
                }
                let input = address.clone();
                let second = code.clone();
                cx.subscribe_in(&address, w, move |_, f, e: &InputEvent, w, cx| {
                    if matches!(e, InputEvent::Change)
                        && let Some((host, secret)) =
                            crate::client::pairing_fields(&f.read(cx).value())
                    {
                        input.update(cx, |i, cx| i.set_value(host, w, cx));
                        second.update(cx, |i, cx| i.set_value(secret, w, cx));
                    }
                })
                .detach();
                Target {
                    name,
                    address,
                    code,
                    selected,
                    pending: None,
                }
            })
            .collect();
        self.set_environment_form(
            Some(Form::Peer(LinkForm {
                source,
                source_name,
                many,
                index: 1,
                highlight: None,
                focused: false,
                remember: false,
                remember_focused: false,
                targets,
                errors: vec![],
            })),
            w,
            cx,
        );
        if !many
            && let Some(Form::Peer(f)) = &self.preferences.environment.dialog
            && let Some(first) = f.targets.first()
            && first.address(cx).is_empty()
        {
            first.address.update(cx, |field, cx| field.focus(w, cx));
        }
    }

    pub(super) fn submit_link(&mut self, cx: &mut Context<Self>) {
        let Some(Form::Peer(f)) = &mut self.preferences.environment.dialog else {
            return;
        };
        if !f.valid(cx) {
            return;
        }
        f.errors.clear();
        let permission = f.index.checked_sub(1).map(|i| menus::MODES[i].0.clone());
        let source = f.source;
        let remember = f.remember;
        let requests = f
            .targets
            .iter()
            .enumerate()
            .filter(|(_, t)| t.selected)
            .map(|(i, t)| (i, t.credentials(cx)))
            .collect::<Vec<_>>();
        for (i, (host, code)) in requests {
            let result = Endpoint::direct(&host).and_then(|endpoint| {
                let Endpoint::Direct(address) = endpoint else {
                    unreachable!()
                };
                self.send_link(
                    source,
                    LinkRequest::Connect {
                        address,
                        code,
                        permission: permission.clone(),
                        remember,
                    },
                    cx,
                )
            });
            let Some(Form::Peer(f)) = &mut self.preferences.environment.dialog else {
                break;
            };
            match result {
                Ok(serial) => f.targets[i].pending = Some(serial),
                Err(e) => f.errors.push(e.to_string()),
            }
        }
        cx.notify();
    }

    pub(in crate::ui) fn link_response(
        &mut self,
        serial: Option<u64>,
        event: &api::Event,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let source = self.host_id;
        if let Some(n) = serial
            && let Some(sender) = self.preferences.environment.forwarded_links.remove(&n)
        {
            let event = event.clone();
            w.defer(cx, move |w, cx| {
                let _ = sender.update(cx, |view, cx| {
                    if !view.finish_link(source, Some(n), &event, w, cx)
                        && let api::Event::Error(reason) = event
                    {
                        view.temporary_notice(reason, cx);
                    }
                });
            });
            return true;
        }
        self.finish_link(source, serial, event, w, cx)
    }

    fn finish_link(
        &mut self,
        source: EntityId,
        serial: Option<u64>,
        event: &api::Event,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(Form::Peer(f)) = &mut self.preferences.environment.dialog else {
            return false;
        };
        if f.source != source {
            return false;
        }
        if let api::Event::Disconnected(e) = event {
            for target in &mut f.targets {
                target.pending = None;
            }
            f.errors.push(e.clone());
            return false;
        }
        let Some(i) = f
            .targets
            .iter()
            .position(|t| serial.is_some() && t.pending == serial)
        else {
            return false;
        };
        if let api::Event::Error(e) = event {
            f.targets[i].pending = None;
            f.errors.push(e.clone());
        } else {
            f.targets.remove(i);
        }
        if !f.busy() && f.errors.is_empty() {
            self.set_environment_form(None, w, cx);
        }
        cx.notify();
        true
    }

    pub(super) fn link_key(
        &mut self,
        key: &str,
        shift: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(Form::Peer(f)) = &mut self.preferences.environment.dialog else {
            return false;
        };
        if let Some(i) = f.highlight {
            f.highlight = match key {
                "up" => Some((i + 4) % 5),
                "down" => Some((i + 1) % 5),
                "home" => Some(0),
                "end" => Some(4),
                "enter" | "space" => {
                    f.index = i;
                    None
                }
                "escape" => None,
                _ => return false,
            };
            f.focused = true;
        } else {
            match key {
                "escape" => self.set_environment_form(None, w, cx),
                "enter" | "space" if f.remember_focused && !f.busy() => f.remember = !f.remember,
                "enter" | "space" | "down" if f.focused => f.highlight = Some(f.index),
                "enter" => self.submit_link(cx),
                "tab" => {
                    let fields = f
                        .targets
                        .iter()
                        .filter(|t| t.selected)
                        .flat_map(|t| [&t.address, &t.code])
                        .collect::<Vec<_>>();
                    let n = fields.len() + 2;
                    let current = fields
                        .iter()
                        .position(|x| x.read(cx).focus_handle(cx).is_focused(w))
                        .unwrap_or(if f.remember_focused { n - 1 } else { n - 2 });
                    let next = (current + if shift { n - 1 } else { 1 }) % n;
                    f.focused = next == n - 2;
                    f.remember_focused = next == n - 1;
                    if let Some(field) = fields.get(next) {
                        field.update(cx, |s, cx| s.focus(w, cx));
                    } else {
                        self.focus.focus(w, cx);
                    }
                }
                _ => return false,
            }
        }
        cx.notify();
        true
    }

    fn access_options(&self, f: &LinkForm, cx: &Context<Self>) -> Div {
        let (name, glyph, detail) = option(f.index);
        let trigger = self
            .settings_control("link-access", cx, |this, w, cx| {
                if let Some(Form::Peer(form)) = &mut this.preferences.environment.dialog {
                    form.highlight = form.highlight.is_none().then_some(form.index);
                    form.focused = form.highlight.is_none();
                    this.focus.focus(w, cx);
                }
            })
            .border_1()
            .h(px(32.))
            .w_full()
            .px(px(11.))
            .gap(px(8.))
            .bg(self.field_fill())
            .font_weight(FontWeight::NORMAL)
            .border_color(if f.focused {
                self.settings_accent()
            } else {
                self.field_border()
            })
            .child(icon(glyph).size(px(16.)))
            .child(name)
            .child(spacer())
            .child(icon("chevron-down").size(px(14.)));
        let mut wrap = div().relative().child(trigger);
        if let Some(index) = f.highlight {
            let mut pop = col()
                .id("link-choices")
                .w(px(426.))
                .max_h(px(260.))
                .overflow_y_scroll()
                .occlude()
                .p(px(4.))
                .rounded(px(8.))
                .bg(self.dropdown_glass(self.surface()))
                .border_1()
                .border_color(self.field_border())
                .shadow_lg()
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    if let Some(Form::Peer(f)) = &mut this.preferences.environment.dialog {
                        f.highlight = None;
                    }
                    cx.notify()
                }));
            for i in 0..5 {
                let (label, ic, desc) = option(i);
                pop = pop.child(
                    self.settings_click(format!("link-choice-{i}"), cx, move |this, _, _| {
                        if let Some(Form::Peer(f)) = &mut this.preferences.environment.dialog {
                            f.index = i;
                            f.highlight = None;
                            f.focused = true;
                        }
                    })
                    .justify_start()
                    .h(px(50.))
                    .rounded(px(4.))
                    .px(px(8.))
                    .when(index == i, |s| s.bg(self.over()))
                    .child(
                        col()
                            .gap(px(2.))
                            .child(row().gap(px(6.)).child(icon(ic).size(px(14.))).child(label))
                            .child(
                                small()
                                    .line_height(px(16.))
                                    .font_weight(FontWeight::NORMAL)
                                    .text_color(self.dim())
                                    .child(desc),
                            ),
                    ),
                );
            }
            wrap = wrap.child(
                deferred(
                    div().absolute().left_0().top(px(36.)).child(
                        anchored()
                            .anchor(Anchor::TopLeft)
                            .snap_to_window_with_margin(px(8.))
                            .child(pop),
                    ),
                )
                .priority(10),
            );
        }
        col().gap(px(6.)).child(small().line_height(px(16.)).font_weight(weight()).child("What agents here may do there"))
            .child(wrap)
            .child(small().line_height(px(16.)).text_color(self.dim()).child(format!("{detail} An agent never gets more access there than its own mode here. Below full access, it can change only threads this link started, not that machine's own threads, projects or settings.")))
    }

    pub(super) fn link_body(&self, f: &LinkForm, w: &Window, cx: &Context<Self>) -> Div {
        let name = broadcast::label(f.source_name.clone(), cx);
        let (heading, description, button) = if f.many {
            let count = f.count();
            (
                format!("Link several machines from {name}"),
                "Agents here can then launch, message and wait on threads on each machine you pick. Each appears under Authorized clients in that machine's Sharing & access, where it can be revoked.",
                format!("Link {count} machine{}", if count == 1 { "" } else { "s" }),
            )
        } else {
            (
                format!("Link {name} to another machine"),
                "Agents here can then launch, message and wait on threads there. It appears under Authorized clients in that environment's Sharing & access, where it can be revoked.",
                "Link".to_owned(),
            )
        };
        let busy = f.busy();
        let mut panel = col().gap(px(16.));
        if f.targets.is_empty() {
            panel = panel.child(
                div()
                    .text_color(self.dim())
                    .child("This app knows no other machines. Add them under Environments first."),
            );
        }
        for (i, t) in f.targets.iter().enumerate() {
            if f.many {
                panel = panel.child(
                    self.settings_click(format!("peer-machine-{i}"), cx, move |this, _, _| {
                        if let Some(Form::Peer(f)) = &mut this.preferences.environment.dialog
                            && let Some(t) = f.targets.get_mut(i)
                        {
                            t.selected = !t.selected;
                        }
                    })
                    .justify_start()
                    .child(icon(if t.selected { "square-check" } else { "square" }))
                    .child(broadcast::label(t.name.clone(), cx)),
                );
                if !t.selected {
                    continue;
                }
            }
            panel = panel
                .child(self.environment_field("Address", &t.address, busy, w, cx))
                .when(!f.many && !t.address(cx).is_empty(),|s|{
                    let host=Endpoint::direct(&t.address(cx)).ok().and_then(|e|if let Endpoint::Direct(s)=e{Some(s)}else{None}).and_then(|s|url::Url::parse(&s).ok())
                        .map(|mut s|{let _=s.set_scheme(if s.scheme()=="ws"{"http"}else{"https"});s.origin().ascii_serialization()}).unwrap_or_else(||"Invalid address".into());
                    s.child(col().gap(px(8.)).border_1().border_color(rgb(0x614200)).rounded(px(12.)).px(px(14.)).py(px(12.)).bg(if self.state.options.light{rgb(0xffefcc)}else{rgb(0x281900)}).text_color(if self.state.options.light{rgb(0x784700)}else{rgb(0xffbe00)})
                        .child(col().gap(px(2.)).child(div().font_weight(weight()).child("Check this address"))
                            .child("This app cannot confirm it is one of your machines. The pairing code you paste is sent there."))
                        .child(div().truncate().child(host)))
                })
                .child(self.environment_field("Pairing code", &t.code, busy, w, cx));
        }
        let close = |this: &mut Workspace, w: &mut Window, cx: &mut Context<Workspace>| {
            this.set_environment_form(None, w, cx)
        };
        col()
            .relative()
            .px(px(24.))
            .pt(px(24.))
            .pb(px(16.))
            .line_height(px(20.))
            .child(title(heading).text_size(px(20.)).line_height(px(28.)))
            .child(div().mt(px(8.)).text_color(self.dim()).child(description))
            .child(
                panel.mt(px(16.)).child(self.access_options(f, cx)).child(
                    self.settings_click("remember-server-link", cx, |this, _, cx| {
                        if let Some(Form::Peer(form)) = &mut this.preferences.environment.dialog
                            && !form.busy()
                        {
                            form.remember = !form.remember;
                            form.remember_focused = false;
                            cx.notify();
                        }
                    })
                    .justify_start()
                    .gap(px(7.))
                    .when(f.remember_focused, |s| s.shadow(self.inset_focus_ring(2.)))
                    .child(icon(if f.remember { "square-check" } else { "square" }))
                    .child("Remember in the source machine’s credential store"),
                ),
            )
            .children(f.errors.iter().map(|error| {
                small()
                    .mt(px(8.))
                    .text_color(rgb(0xff4747))
                    .child(error.clone())
            }))
            .child(
                row()
                    .mt(px(20.))
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        self.settings_button("cancel-peer", cx, close)
                            .h(px(32.))
                            .px(px(11.))
                            .child("Cancel"),
                    )
                    .child(
                        self.settings_click("create-peer", cx, |this, _, cx| this.submit_link(cx))
                            .h(px(32.))
                            .px(px(12.))
                            .bg(self.settings_accent())
                            .text_color(rgb(0xffffff))
                            .when(!f.valid(cx), |s| s.opacity(0.6).cursor_default())
                            .child(if busy { "Linking…".into() } else { button }),
                    ),
            )
            .child(
                self.settings_click("close-peer", cx, close)
                    .absolute()
                    .top(px(12.))
                    .right(px(12.))
                    .size(px(24.))
                    .child(icon("x")),
            )
    }

    pub(super) fn link_button(&self, cx: &Context<Self>) -> Stateful<Div> {
        self.settings_click("link-machine", cx, |this, w, cx| {
            this.link_form(false, w, cx)
        })
        .text_size(px(12.))
        .px(px(8.))
        .gap(px(4.))
        .h(px(24.))
        .bg(self.settings_accent())
        .text_color(rgb(0xffffff))
        .child(icon("plus").size(px(12.)).text_color(rgb(0xffffff)))
        .child("Link")
    }

    pub(super) fn peer_forget(&self, id: Id, cx: &Context<Self>) -> Stateful<Div> {
        let source = self
            .map_owner(cx)
            .map_or(self.host_id, |owner| owner.host_id);
        self.settings_button(format!("forget-link-{id}"), cx, move |this, w, cx| {
            this.preferences.dialog = Some(Dialog::ForgetLink(source, id));
            this.focus.focus(w, cx);
        })
        .h(px(24.))
        .px(px(7.))
        .text_size(px(12.))
        .text_color(rgb(0xff5456))
        .child("Forget")
    }
    pub(super) fn peer_dot(&self, link: &api::EnvironmentLink) -> Div {
        div().size(px(8.)).flex_none().rounded_full().bg(
            if link.status == "Status check unavailable" {
                self.dim()
            } else if link.status == "Reachable" {
                rgb(0x00bc90)
            } else {
                rgb(0xff444b)
            },
        )
    }
    pub(super) fn link_rows(&self, cx: &Context<Self>) -> Vec<Div> {
        self.map_links(cx)
            .iter()
            .map(|link| {
                let label = link
                    .permission
                    .as_ref()
                    .map_or("Read only", Permission::label);
                self.setting_layout()
                    .child(
                        col()
                            .flex_1()
                            .when(self.preferences.stacked, |s| s.flex_none().w_full())
                            .min_w_0()
                            .gap(px(4.))
                            .child(
                                row().gap(px(6.)).child(self.peer_dot(link)).child(
                                    div()
                                        .font_weight(weight())
                                        .truncate()
                                        .child(broadcast::label(link.name.clone(), cx)),
                                ),
                            )
                            .child(
                                small().line_height(px(16.)).text_color(self.dim()).child(
                                    broadcast::label(format!("{label} · {}", link.status), cx),
                                ),
                            )
                            .child(
                                small()
                                    .line_height(px(16.))
                                    .text_color(self.dim().opacity(0.8))
                                    .truncate()
                                    .child(broadcast::label(link.address.clone(), cx)),
                            ),
                    )
                    .child(self.peer_forget(link.id, cx))
            })
            .collect()
    }
    pub(super) fn link_list(&self, cx: &Context<Self>) -> Div {
        let mut rows = self.link_rows(cx);
        if rows.is_empty() {
            rows.push(self.settings_row("No linked environments","Link another machine running G3 Code, such as a VPS, so agents here can launch and drive threads there.",div()));
        }
        col()
            .gap(px(10.))
            .flex_none()
            .child(
                self.settings_heading("Linked environments")
                    .child(spacer())
                    .child(self.link_button(cx)),
            )
            .child(self.group(rows))
    }
}
