use super::*;
use std::{cell::Cell, rc::Rc};

#[derive(Clone, Copy, PartialEq)]
enum Target {
    ProviderStep,
    RepositoryStep,
    Provider,
    Repository,
    Visibility,
    Advanced,
    Remote,
    Protocol(bool),
    Back,
    Next,
    Close,
}

pub(super) struct Wizard {
    target: Option<Target>,
    keyboard: bool,
    reveal: Rc<Cell<Option<Target>>>,
    scroll: ScrollHandle,
    branch: String,
    step: usize,
    account: Option<String>,
    prefilled: bool,
    repository: Entity<InputState>,
    remote: Entity<InputState>,
    private: bool,
    advanced: bool,
    ssh: bool,
    loading: Option<u64>,
    submitting: Option<u64>,
    error: Option<String>,
    outcome: Option<(String, String)>,
}
impl Wizard {
    // The sheet can have only one line of scrollable space. Wait for the
    // target's actual layout, even if the same key press changed the step.
    fn track(&self, target: Target) -> impl IntoElement {
        let reveal = self.reveal.clone();
        let scroll = self.scroll.clone();
        canvas(
            move |bounds, window, _| {
                if reveal.get() != Some(target) {
                    return;
                }
                reveal.set(None);
                let viewport = scroll.bounds();
                if bounds.top() < viewport.top() || bounds.bottom() > viewport.bottom() {
                    let offset = scroll.offset().y + viewport.center().y - bounds.center().y;
                    scroll.set_offset(point(px(0.), offset.clamp(-scroll.max_offset().y, px(0.))));
                    window.request_animation_frame();
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
    }

    fn remote_name(&self, cx: &App) -> String {
        let name = self.remote.read(cx).value();
        if name.trim().is_empty() {
            "origin".into()
        } else {
            name.trim().to_owned()
        }
    }

    fn can_advance(&self, cx: &App) -> bool {
        self.submitting.is_none()
            && match self.step {
                0 => self.account.is_some(),
                1 => LinkedPull::reference("#1", Some(self.repository.read(cx).value().trim()))
                    .is_ok(),
                _ => true,
            }
    }
}

impl Workspace {
    pub(super) fn begin_publish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let repository = cx.new(|cx| InputState::new(window, cx).placeholder("owner/repo"));
        let remote = cx.new(|cx| InputState::new(window, cx).default_value("origin"));
        cx.subscribe(&repository, |_, _, _: &InputEvent, cx| cx.notify())
            .detach();
        self.focus.focus(window, cx);
        let loading = self.client.send(Request::ProjectSources);
        self.panel_state.details.menu = None;
        self.panel_state.details.publish = Some(Wizard {
            target: None,
            keyboard: false,
            reveal: Default::default(),
            scroll: ScrollHandle::new(),
            branch: self.status.branch.clone(),
            step: 0,
            account: None,
            prefilled: false,
            repository,
            remote,
            private: true,
            advanced: false,
            ssh: true,
            error: loading.as_ref().err().map(ToString::to_string),
            loading: loading.ok(),
            submitting: None,
            outcome: None,
        });
        cx.notify();
    }

    pub(in crate::ui) fn publish_response(
        &mut self,
        serial: u64,
        response: &api::Event,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(form) = &mut self.panel_state.details.publish else {
            return false;
        };
        if form.loading == Some(serial) {
            form.loading = None;
            match response {
                api::Event::ProjectSources { github, .. } => form.account = github.clone(),
                api::Event::Error(message) => form.error = Some(message.clone()),
                _ => {}
            }
            cx.notify();
            return matches!(response, api::Event::Error(_));
        }
        if form.submitting != Some(serial) {
            return false;
        }
        form.submitting = None;
        match response {
            api::Event::Workspace(_, WorkspaceResult::Output(title, repository)) => {
                form.step = 2;
                form.outcome = Some((title.clone(), repository.clone()));
                self.workspace(WorkspaceAction::Status);
            }
            api::Event::Error(err) => form.error = Some(err.clone()),
            _ => {
                form.error =
                    Some("Publish result unavailable. Check GitHub before retrying.".into())
            }
        }
        cx.notify();
        true
    }

    fn publish_back(&mut self, close: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = &mut self.panel_state.details.publish else {
            return;
        };
        if !close && form.step == 1 && form.submitting.is_none() {
            form.step = 0;
            form.target = None;
            self.focus.focus(window, cx);
        } else {
            self.panel_state.details.publish = None;
            self.area_focus.details.focus(window, cx);
        }
        cx.notify();
    }

    pub(super) fn publish_key(
        &mut self,
        k: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        use Target::*;
        let Some(form) = &mut self.panel_state.details.publish else {
            return false;
        };
        if k.key == "escape" {
            self.publish_back(true, window, cx);
            return true;
        }
        if form.submitting.is_some() {
            return true;
        }
        let current = if form.repository.read(cx).focus_handle(cx).is_focused(window) {
            Some(Repository)
        } else if form.remote.read(cx).focus_handle(cx).is_focused(window) {
            Some(Remote)
        } else {
            form.target
        };
        if k.key == "tab" {
            let mut stops = Vec::new();
            if form.step == 0 {
                stops.extend([ProviderStep, Provider]);
            } else if form.step == 1 {
                stops.extend([
                    ProviderStep,
                    RepositoryStep,
                    Repository,
                    Visibility,
                    Advanced,
                ]);
                if form.advanced {
                    stops.extend([Remote, Protocol(form.ssh)]);
                }
            }
            if form.step < 2 {
                stops.push(Back);
            }
            if form.can_advance(cx) {
                stops.push(Next);
            }
            stops.push(Close);
            let n = stops.len();
            let at = stops
                .iter()
                .position(|&item| {
                    Some(item) == current
                        || matches!((item, current), (Protocol(_), Some(Protocol(_))))
                })
                .unwrap_or(0);
            let dest = stops[(at + if k.modifiers.shift { n - 1 } else { 1 }) % n];
            form.target = Some(dest);
            form.keyboard = true;
            match dest {
                Repository | Remote => {
                    let input = if dest == Repository {
                        &form.repository
                    } else {
                        &form.remote
                    };
                    input.update(cx, |state, cx| {
                        state.focus(window, cx);
                        state.select_all(window, cx);
                    });
                }
                _ => self.focus.focus(window, cx),
            }
            form.reveal.set(Some(dest));
            cx.notify();
            return true;
        }
        if matches!(k.key.as_str(), "left" | "right" | "up" | "down") {
            match current {
                Some(Visibility) => form.private = !form.private,
                Some(Protocol(ssh)) => form.target = Some(Protocol(!ssh)),
                _ => return false,
            }
            form.keyboard = true;
            cx.notify();
            return true;
        }
        if !matches!(k.key.as_str(), "space" | "enter") {
            return false;
        }
        match current {
            Some(Repository) if k.key == "enter" => self.advance_publish(window, cx),
            Some(Repository | Remote) => return false,
            Some(Back | ProviderStep) => {
                if current == Some(Back) || form.step == 1 {
                    self.publish_back(false, window, cx);
                }
            }
            Some(Next) => self.advance_publish(window, cx),
            Some(Close) => self.publish_back(true, window, cx),
            Some(Advanced) => form.advanced = !form.advanced,
            Some(Protocol(ssh)) => form.ssh = ssh,
            Some(Provider) if form.account.is_none() => {
                self.detail_action(Act::Settings("Source control & issues"), window, cx)
            }
            _ => {}
        }
        cx.notify();
        true
    }

    fn advance_publish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.selected else {
            return;
        };
        let Some(form) = &mut self.panel_state.details.publish else {
            return;
        };
        let Some(account) = form.account.clone().filter(|_| form.can_advance(cx)) else {
            return;
        };
        match form.step {
            0 => {
                form.step = 1;
                form.target = Some(Target::Repository);
                form.reveal.set(Some(Target::Repository));
                let prefill = !form.prefilled;
                form.prefilled = true;
                form.repository.update(cx, |s, cx| {
                    if prefill && s.value().is_empty() {
                        s.set_value(format!("{account}/"), window, cx);
                    }
                    s.focus(window, cx)
                });
            }
            1 => {
                let request = PublishRepository {
                    account,
                    branch: form.branch.clone(),
                    repository: form.repository.read(cx).value().trim().to_string(),
                    private: form.private,
                    remote: form.remote_name(cx),
                    ssh: form.ssh,
                };
                form.error = None;
                self.focus.focus(window, cx);
                match self
                    .client
                    .send(Request::Workspace(id, WorkspaceAction::Publish(request)))
                {
                    Ok(serial) => form.submitting = Some(serial),
                    Err(error) => form.error = Some(error.to_string()),
                }
            }
            _ => self.publish_back(true, window, cx),
        }
        cx.notify();
    }

    pub(super) fn publish_dialog(&self, form: &Wizard, window: &Window, cx: &Context<Self>) -> Div {
        let blue = rgb(0x346bf1);
        let stacked = window.viewport_size().width < px(640.);
        let ring_on = |target: Target| {
            form.keyboard && self.focus.is_focused(window) && form.target == Some(target)
        };
        let focus_ring = || {
            div()
                .absolute()
                .inset(px(1.))
                .rounded(px(6.))
                .border_2()
                .border_color(blue)
        };
        let subtle = rgba(0x88888814);
        let ring = rgba(0x8888883c);
        let active = rgba(0x346bf160);
        let dim = self.dim();
        let busy = form.submitting.is_some();
        let mut steps = row()
            .rounded(px(12.))
            .p(px(4.))
            .bg(subtle)
            .gap(px(4.))
            .border_1()
            .border_color(rgba(0));
        for (i, step) in ["Provider", "Repository", "Summary"]
            .into_iter()
            .enumerate()
        {
            let label = match (i, form.step) {
                (0, 1 | 2) => "Provider: GitHub".into(),
                (1, 2) => format!("Repository: {}", form.repository.read(cx).value()),
                _ => step.to_owned(),
            };
            steps = steps.child(
                row()
                    .id(("publish-step", i))
                    .relative()
                    .when(
                        i != form.step && ring_on(Target::ProviderStep) && i == 0,
                        |s| s.child(focus_ring()),
                    )
                    .flex_1()
                    .min_w_0()
                    .rounded(px(8.))
                    .gap(px(8.))
                    .h(px(36.))
                    .px(px(10.))
                    .font_weight(weight())
                    .when(stacked, |s| s.px(px(8.)).justify_center())
                    .when(i == form.step, |s| {
                        s.bg(self.surface()).border_1().border_color(ring)
                    })
                    .when(i != form.step, |s| s.text_color(dim))
                    .child(
                        row()
                            .size(px(20.))
                            .flex_none()
                            .rounded_full()
                            .justify_center()
                            .border_1()
                            .border_color(if i <= form.step { active } else { ring })
                            .bg(if i < form.step {
                                blue
                            } else if i == form.step {
                                rgba(0x346bf11a)
                            } else {
                                subtle
                            })
                            .when(i == form.step, |s| s.text_color(blue))
                            .when(i >= form.step, |s| s.child((i + 1).to_string()))
                            .when(i < form.step, |s| {
                                s.child(icon("check").text_color(rgb(0xffffff)))
                            }),
                    )
                    .aria_label(label.clone())
                    .when(!stacked, |s| s.child(div().truncate().child(label)))
                    .when(i == 0 && form.step == 1 && !busy, |s| {
                        s.cursor_pointer().on_click(
                            cx.listener(|this, _, window, cx| this.publish_back(false, window, cx)),
                        )
                    }),
            );
        }
        let label = |name: &'static str| small().font_weight(weight()).child(name);
        let field = |input: &Entity<InputState>| {
            let focus = input.read(cx).focus_handle(cx).is_focused(window);
            row()
                .relative()
                .child(form.track(if input == &form.remote {
                    Target::Remote
                } else {
                    Target::Repository
                }))
                .rounded(px(6.))
                .overflow_hidden()
                .h(px(if input == &form.remote { 32. } else { 38. }))
                .bg(if input == &form.remote {
                    self.surface()
                } else {
                    self.bg()
                })
                .border_1()
                .border_color(if focus { blue } else { ring })
                .when(focus, |s| s.border_2())
                .when(input == &form.repository, |s| {
                    s.font_family(self.code_font().to_owned()).child(
                        row()
                            .px(px(10.))
                            .gap(px(6.))
                            .h_full()
                            .bg(subtle)
                            .border_r_1()
                            .border_color(ring)
                            .child(icon("github").size(px(14.)).text_color(dim))
                            .child(small().text_color(dim).child("github.com/")),
                    )
                })
                .child(
                    Input::new(input)
                        .appearance(false)
                        .bordered(false)
                        .text_size(px(14.))
                        .w_full(),
                )
        };
        let mut body = col()
            .flex_none()
            .px(px(24.))
            .pt(px(if stacked { 24. } else { 23. }))
            .pb(px(20.))
            .gap(px(4.))
            .bg(rgba(0x88888809))
            .border_y_1()
            .border_color(ring);
        if form.step == 0 {
            let ready = form.account.is_some();
            let setup = row()
                .id("publish-setup")
                .h(px(22.))
                .cursor_pointer()
                .rounded(px(5.))
                .px(px(6.))
                .border_1()
                .border_color(rgba(0xe8ae4680))
                .text_color(rgb(0xe8ae46))
                .child(small().child("Setup Required"))
                .tooltip(|w, cx| {
                    Tooltip::new(
                        "Open Settings → Source control & issues to configure this provider.",
                    )
                    .build(w, cx)
                })
                .on_click(cx.listener(|this, _, w, cx| {
                    this.detail_action(Act::Settings("Source control & issues"), w, cx)
                }));
            let card = row()
                .relative()
                .child(form.track(Target::Provider))
                .w(if stacked {
                    (window.viewport_size().width - px(60.)) * 0.5
                } else {
                    px(256.)
                })
                .p(px(12.))
                .h(px(46.))
                .when(!ready && ring_on(Target::Provider), |s| {
                    s.child(focus_ring())
                })
                .gap(px(12.))
                .rounded(px(8.))
                .border_1()
                .bg(if ready { rgba(0x346bf11a) } else { subtle })
                .border_color(if ready { active } else { rgba(0) })
                .when(!ready, |s| s.opacity(0.64))
                .child(
                    icon("github")
                        .size(px(20.))
                        .text_color(if ready { self.fg() } else { dim }),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .font_weight(weight())
                        .child("GitHub"),
                )
                .child(spacer())
                .when(form.loading.is_some(), |s| {
                    s.child(small().text_color(dim).child("Checking..."))
                })
                .when(!ready && form.loading.is_none(), |s| s.child(setup));
            body = body.child(label("Provider")).child(card);
        } else if let Some((outcome, repository)) = &form.outcome {
            let url = format!("https://github.com/{repository}");
            let summary = if outcome == "Repository published" {
                format!("{} is now live on GitHub.", form.branch)
            } else {
                format!(
                    "Remote \"{}\" is set up. Make a commit and push it to share your code.",
                    form.remote_name(cx)
                )
            };
            body = body
                .child(
                    col()
                        .items_center()
                        .gap(px(8.))
                        .child(icon("check").size(px(24.)).text_color(rgb(0x30b879)))
                        .child(title(outcome.clone()).text_size(px(14.)))
                        .child(small().text_color(dim).child(summary)),
                )
                .child(
                    row()
                        .bg(subtle)
                        .gap(px(8.))
                        .rounded(px(8.))
                        .p(px(10.))
                        .child(icon("github"))
                        .child(small().child(repository.clone())),
                )
                .child(
                    self.script_button("open-published", "Open on GitHub", None)
                        .on_click(move |_, _, cx| cx.open_url(&url)),
                );
        } else {
            let mut visibility = row()
                .relative()
                .w_full()
                .gap(px(12.))
                .child(form.track(Target::Visibility));
            for (private, glyph, heading, caption) in [
                (true, "lock", "Private", "Only invited people"),
                (false, "globe", "Public", "Anyone on the web"),
            ] {
                let selected = private == form.private;
                visibility = visibility.child(
                    row()
                        .id(("publish-visibility", private as usize))
                        .relative()
                        .aria_selected(selected)
                        .flex_1()
                        .min_w_0()
                        .h(px(58.))
                        .px(px(12.))
                        .gap(px(12.))
                        .rounded(px(8.))
                        .cursor_pointer()
                        .border_1()
                        .border_color(if selected { active } else { rgba(0) })
                        .bg(if selected { rgba(0x346bf11a) } else { subtle })
                        .child(icon(glyph).size(px(16.)).flex_none().text_color(dim))
                        .child(
                            col()
                                .flex_1()
                                .min_w_0()
                                .child(div().font_weight(weight()).child(heading))
                                .child(small().text_color(dim).child(caption)),
                        )
                        .on_click(cx.listener(move |this, _, w, cx| {
                            if let Some(form) = &mut this.panel_state.details.publish {
                                this.focus.focus(w, cx);
                                form.target = Some(Target::Visibility);
                                form.keyboard = false;
                                form.private = private;
                                cx.notify();
                            }
                        })),
                );
            }
            body = body
                .child(label("Repository"))
                .child(field(&form.repository))
                .child(label("Visibility").mt(px(18.)))
                .child(visibility)
                .child(
                    row()
                        .id("advanced-publish")
                        .child(form.track(Target::Advanced))
                        .relative()
                        .w(px(78.))
                        .h(px(16.))
                        .when(ring_on(Target::Advanced), |s| s.child(focus_ring()))
                        .mt(px(17.))
                        .cursor_pointer()
                        .gap(px(4.))
                        .text_color(dim)
                        .child(icon(if form.advanced {
                            "chevron-down"
                        } else {
                            "chevron-right"
                        }))
                        .child(label("Advanced"))
                        .on_click(cx.listener(|this, _, w, cx| {
                            if let Some(form) = &mut this.panel_state.details.publish {
                                this.focus.focus(w, cx);
                                form.target = Some(Target::Advanced);
                                form.keyboard = false;
                                form.advanced = !form.advanced;
                                cx.notify();
                            }
                        })),
                );
            if form.advanced {
                let mut protocol = row().h(px(28.)).p(px(3.)).bg(subtle).rounded(px(7.));
                for (ssh, name) in [(true, "SSH"), (false, "HTTPS")] {
                    protocol = protocol.child(
                        row()
                            .id(("publish-protocol", ssh as usize))
                            .child(form.track(Target::Protocol(ssh)))
                            .relative()
                            .when(ring_on(Target::Protocol(ssh)), |s| s.child(focus_ring()))
                            .px(px(12.))
                            .h_full()
                            .rounded(px(5.))
                            .cursor_pointer()
                            .child(name)
                            .when(ssh != form.ssh, |s| s.text_color(dim))
                            .when(ssh == form.ssh, |s| s.bg(self.over()))
                            .on_click(cx.listener(move |this, _, w, cx| {
                                if let Some(form) = &mut this.panel_state.details.publish {
                                    this.focus.focus(w, cx);
                                    form.target = Some(Target::Protocol(ssh));
                                    form.keyboard = false;
                                    form.ssh = ssh;
                                    cx.notify();
                                }
                            })),
                    );
                }
                body = body.child(
                    (if stacked { col() } else { row() })
                        .mt(px(12.))
                        .items_start()
                        .gap(px(12.))
                        .child(
                            col()
                                .when(stacked, |s| s.w_full())
                                .when(!stacked, |s| s.w(px(256.)))
                                .gap(px(4.))
                                .child(label("Remote"))
                                .child(field(&form.remote)),
                        )
                        .child(
                            col()
                                .gap(px(4.))
                                .items_start()
                                .child(label("Protocol"))
                                .child(protocol),
                        ),
                );
            }
            if busy {
                body = body
                    .relative()
                    .child(
                        small()
                            .text_color(dim)
                            .child("Publishing repository to GitHub..."),
                    )
                    .child(div().absolute().inset_0().occlude());
            }
        }
        if let Some(err) = &form.error {
            body = body.child(
                col()
                    .gap(px(2.))
                    .bg(rgba(0xff445519))
                    .text_color(rgb(0xff565c))
                    .rounded(px(6.))
                    .p(px(8.))
                    .child(label("Publish failed"))
                    .child(small().child(err.clone())),
            );
        }
        let advance = match form.step {
            0 => "Next",
            1 if busy => "Publishing...",
            1 => "Publish",
            _ => "Done",
        };
        let back = (form.step < 2).then(|| {
            self.script_button(
                "publish-cancel",
                if form.step == 0 { "Cancel" } else { "Back" },
                None,
            )
            .relative()
            .when(stacked, |s| s.h(px(36.)).w_full().text_size(px(16.)))
            .when(ring_on(Target::Back), |s| s.child(focus_ring()))
            .when(busy, |s| s.opacity(0.5).cursor_default())
            .when(!busy, |s| {
                s.on_click(cx.listener(|this, _, w, cx| this.publish_back(false, w, cx)))
            })
        });
        let submit = self
            .script_button("publish-next", advance, Some(blue))
            .relative()
            .when(stacked, |s| s.h(px(36.)).w_full().text_size(px(16.)))
            .when(ring_on(Target::Next), |s| {
                s.child(focus_ring().border_color(rgb(0x131313)))
            })
            .when(!form.can_advance(cx), |s| s.opacity(0.62).cursor_default())
            .on_click(cx.listener(|this, _, w, cx| this.advance_publish(w, cx)));
        let footer = if stacked {
            col().py(px(16.)).child(submit).children(back)
        } else {
            row().h(px(64.)).justify_end().children(back).child(submit)
        }
        .px(px(24.))
        .gap(px(8.))
        .flex_none();
        let dialog = col()
            .relative()
            .occlude()
            .when(stacked, |s| {
                s.w_full()
                    .max_h(window.viewport_size().height - px(48.))
                    .border_t_1()
            })
            .when(!stacked, |s| {
                s.w(px(576.))
                    .max_w(window.viewport_size().width - px(32.))
                    .max_h(window.viewport_size().height - px(32.))
                    .rounded(px(16.))
                    .border_1()
            })
            .bg(self.bg())
            .border_color(self.edge())
            .shadow_xl()
            .child(
                col()
                    .p(px(24.))
                    .pb(px(if stacked { 13. } else { 10. }))
                    .gap(px(8.))
                    .flex_none()
                    .child(
                        title("Publish repository")
                            .text_size(px(20.))
                            .line_height(px(28.)),
                    )
                    .child(
                        div()
                            .text_color(dim)
                            .child("Pick where to host it, then point us at a repo to push to."),
                    )
                    .child(steps),
            )
            .child(
                row()
                    .id("close-publish")
                    .when(ring_on(Target::Close), |s| s.child(focus_ring()))
                    .absolute()
                    .top(px(if stacked { 12. } else { 10. }))
                    .right(px(if stacked { 12. } else { 10. }))
                    .size(px(28.))
                    .justify_center()
                    .cursor_pointer()
                    .child(icon("x"))
                    .on_click(cx.listener(|this, _, w, cx| this.publish_back(true, w, cx))),
            )
            .child(
                col()
                    .relative()
                    .min_h_0()
                    .child(
                        col()
                            .id("publish-scroll")
                            .track_scroll(&form.scroll)
                            .overflow_y_scroll()
                            .min_h_0()
                            .child(body),
                    )
                    .child(
                        div()
                            .absolute()
                            .top(px(2.))
                            .bottom(px(2.))
                            .right(px(1.))
                            .w(px(6.))
                            .child(
                                settings::settings_scrollbar(&form.scroll)
                                    .mode(kit::component::scroll::ScrollbarMode::Scrolling)
                                    .styles(|s| s.thumb(|s| s.min_length(px(16.)))),
                            ),
                    ),
            )
            .child(footer);
        col()
            .absolute()
            .inset_0()
            .occlude()
            .items_center()
            .justify_center()
            .when(stacked, |s| s.justify_end())
            .children(self.backdrop.layer(true))
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .bg(self.dialog_tint(true, 0x000000c0))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, w, cx| {
                            this.publish_back(true, w, cx);
                            cx.stop_propagation();
                        }),
                    ),
            )
            .child(dialog)
            .when(cfg!(target_os = "linux"), |s| {
                s.child(
                    row()
                        .id("publish-window-buttons")
                        .absolute()
                        .top(px(14.))
                        .right_0()
                        .occlude()
                        .child(self.controls(cx)),
                )
            })
    }
}
