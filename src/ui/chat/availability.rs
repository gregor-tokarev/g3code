use super::*;

impl Workspace {
    // On a machine that has only been used from the CLI, onboarding has no
    // enabled-provider list yet. A real prior selection still merits setup.
    // This affects display and never makes the provider eligible for a send.
    pub(in crate::ui) fn can_offer_setup(&self, p: &Provider) -> bool {
        self.provider_enabled(&p.name)
            || (!self.state.options.onboarded && self.pref_on(&format!("agent.{}", p.name), true))
    }

    pub(super) fn can_try_submit(&self, thread: &api::Thread, ready: bool) -> bool {
        (!self.status.missing || self.status.restore_worktree)
            && self.writable_host()
            && (ready
                || self.multiple_models.contains_key(&thread.id)
                || self.retained_unavailable_model(thread))
    }

    // Losing a CLI between launches must not turn a saved model button into
    // a Settings shortcut. This affects presentation only. Sending still
    // requires has_composer_model, and a fresh automatic draft has no choice
    // to retain.
    pub(in crate::ui) fn retained_unavailable_model(&self, thread: &api::Thread) -> bool {
        self.retained_unavailable_choice(thread, &self.selection)
    }

    pub(in crate::ui) fn retained_unavailable_choice(
        &self,
        thread: &api::Thread,
        choice: &Selection,
    ) -> bool {
        if matches!(choice.model.as_str(), "" | "default")
            || (thread.unsent && !thread.side_chat && !self.model_history.has_model_seed(thread))
        {
            return false;
        }
        (choice.provider == self.selection.provider && self.failed_provider().is_some())
            || self.state.providers.iter().any(|p| {
                p.name == choice.provider && Self::setup_needed(p) && self.can_offer_setup(p)
            })
    }

    // Existing threads keep the selected model when its provider signs out.
    pub(in crate::ui) fn has_composer_model(
        &self,
        thread: &api::Thread,
        selection: &Selection,
    ) -> bool {
        self.state.providers.iter().any(|p| {
            p.name == selection.provider
                && p.installed
                // A thread created from the command line may exist before
                // desktop onboarding. Keep its selected provider unless the
                // user has explicitly disabled it.
                && (self.provider_enabled(&p.name)
                    || (!thread.unsent
                        && !self.state.options.onboarded
                        && self.pref_on(&format!("agent.{}", p.name), true)))
                && (!thread.unsent
                    // Side chats inherit a concrete choice from their parent,
                    // even before a first prompt is sent in the side pane.
                    || (thread.side_chat && !matches!(selection.model.as_str(), "" | "default"))
                    || self.model_history.has_draft(thread.id)
                    || !Self::setup_needed(p))
        })
    }

    // When an unsent draft's active provider is disabled or unavailable while
    // another provider is enabled and selectable, resolve cleanly to that
    // provider instead of trapping the draft on "Open provider settings".
    pub(in crate::ui) fn fallback_provider_selection(
        &self,
        thread: &api::Thread,
        selection: &Selection,
    ) -> Option<Selection> {
        if !thread.unsent
            || thread.side_chat
            || self.multiple_models.contains_key(&thread.id)
            || self.has_composer_model(thread, selection)
        {
            return None;
        }
        if self.provider_enabled(&selection.provider)
            && self.retained_unavailable_choice(thread, selection)
        {
            return None;
        }
        let providers = self.picker_providers();
        if providers.is_empty() {
            return None;
        }
        let preferred = &self.state.options.selection;
        let agent = providers
            .iter()
            .copied()
            .find(|p| p.name == preferred.provider && p.ready)
            .or_else(|| providers.iter().copied().find(|p| p.ready))
            .or_else(|| {
                providers
                    .iter()
                    .copied()
                    .find(|p| p.name == preferred.provider)
            })
            .or_else(|| providers.first().copied())?;
        let saved = self
            .model_history
            .last_for(&agent.name)
            .filter(|s| agent.models.contains(&s.model) || self.has_catalog_model(agent, &s.model))
            .unwrap_or(preferred);
        let model_id = if saved.provider == agent.name {
            saved.model.as_str()
        } else {
            ""
        };
        let mut next = Selection {
            permission: selection.permission.clone(),
            plan: selection.plan,
            ..agent.selection_for(model_id, saved)
        };
        next.resolve_model(&self.state.providers);
        Some(next)
    }

    pub(in crate::ui) fn resolve_unsent_provider(&mut self) -> bool {
        let Some(thread) = self.current() else {
            return false;
        };
        let Some(next) = self.fallback_provider_selection(thread, &self.selection) else {
            return false;
        };
        self.selection = next;
        true
    }

    pub(in crate::ui) fn unavailable_model(&self, selection: &Selection) -> bool {
        !matches!(selection.model.as_str(), "" | "default")
            && self.state.providers.iter().any(|p| {
                p.name == selection.provider
                    && matches!(p.driver_name(), "Codex" | "OpenCode")
                    && (Self::setup_needed(p)
                        || (!p.models.contains(&selection.model)
                            && !self.has_catalog_model(p, &selection.model)))
            })
    }

    pub(in crate::ui) fn composer_model_label(&self, selection: &Selection) -> String {
        if self.unavailable_model(selection) {
            selection.model.clone()
        } else {
            self.model_title(selection)
        }
    }

    pub(in crate::ui) fn show_permission_chip(
        &self,
        thread: &api::Thread,
        selection: &Selection,
    ) -> bool {
        // The chip marks an override. Permissions are always accessible in
        // the model menu, including on an unavailable or imported model.
        !self.default_permissions(thread, selection)
    }

    pub(in crate::ui) fn unavailable_badge(&self, compact: bool) -> Div {
        div()
            .flex_none()
            .font_weight(weight())
            .text_color(self.fg())
            .text_size(px(if compact { 12. } else { 10. }))
            .line_height(px(if compact { 18. } else { 14. }))
            .rounded(px(4.))
            .px(px(3.))
            .bg(rgba(0x88888818))
            .border_1()
            .border_color(rgba(0x88888845))
            .child("Unavailable")
    }

    pub(super) fn setup_banner_provider(&self) -> Option<&Provider> {
        self.setup_banner_for(&self.selection)
    }

    fn setup_banner_for(&self, selection: &Selection) -> Option<&Provider> {
        if !self.can_operate_threads() {
            return None;
        }
        self.state.providers.iter().find(|p| {
            p.name == selection.provider
                && self.can_offer_setup(p)
                && self.can_manage_providers()
                && Self::setup_needed(p)
                && p.health.probe_exit.is_none()
                && !self
                    .dismissed_provider_setup
                    .contains(&(p.name.clone(), p.installed))
        })
    }

    pub(super) fn provider_setup_alert(&self, compact: bool, cx: &Context<Self>) -> Option<Div> {
        self.setup_alert(None, compact, cx)
    }

    pub(in crate::ui) fn setup_alert(
        &self,
        side: Option<Id>,
        compact: bool,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let provider = match side {
            Some(id) => self.setup_banner_for(self.side_selection(id)?),
            None => self.setup_banner_provider(),
        }?;
        let key = (provider.name.clone(), provider.installed);
        let name = self.preference(&format!("provider-label.{}", provider.name), &provider.name);
        let host = broadcast::label(self.machine().to_owned(), cx);
        let (status, instructions) = if provider.installed {
            ("not signed in", "Sign in to use it here.")
        } else {
            (
                "not set up",
                "Install it and sign in. It takes about a minute.",
            )
        };
        let open = provider.name.clone();
        let guided = !provider.custom;
        let dismiss = format!("Dismiss {name} setup");
        let accent = self.scheme_color("accent", rgb(0x346bf1));
        // This overlay paints above the transcript. In an existing thread
        // timeline_key places its buttons before the first message instead.
        let tab_stop = self.current().is_some_and(|t| t.unsent);
        let tab = |button: Stateful<Div>, id: &'static str| {
            if side.is_some() {
                button.tab_index(0)
            } else {
                button.track_focus(&self.area_focus.navigation[id].clone().tab_stop(tab_stop))
            }
        };
        Some(
            row()
                .absolute()
                .top(px(if side.is_some() { 48. } else { 12. }))
                .left(px(16.))
                .right(px(16.))
                .justify_center()
                .child(
                    row()
                        .id("provider-setup-alert")
                        .occlude()
                        .max_w_full()
                        .rounded(px(12.))
                        .bg(self.bg())
                        .border_1()
                        .border_color(self.edge())
                        .pl(px(14.))
                        .pr(px(14.))
                        .py(px(12.))
                        .items_start()
                        .gap(px(8.))
                        .text_size(px(14.))
                        .line_height(px(24.))
                        .child(icon("info").size(px(16.)).mt(px(4.)).text_color(self.dim()))
                        .child(
                            col()
                                .min_w_0()
                                .child(
                                    div()
                                        .font_weight(weight())
                                        .child(format!("{name} is {status} on {host}")),
                                )
                                .child(
                                    row()
                                        .flex_wrap()
                                        .gap(px(12.))
                                        .justify_between()
                                        .text_color(self.dim())
                                        .child(
                                            div()
                                                .max_w_full()
                                                .line_height(px(20.))
                                                .child(instructions),
                                        )
                                        .child(
                                            row()
                                                .id("open-provider-setup")
                                                .map(|s| tab(s, "open-provider-setup"))
                                                .border_1()
                                                .border_color(accent)
                                                .focus_visible(|s| {
                                                    // Separate the ring from the blue button.
                                                    s.border_color(self.bg()).shadow(vec![
                                                        BoxShadow {
                                                            color: accent.into(),
                                                            spread_radius: px(1.),
                                                            offset: Point::default(),
                                                            blur_radius: px(0.),
                                                            inset: false,
                                                        },
                                                    ])
                                                })
                                                .h(px(if compact { 28. } else { 24. }))
                                                .px(px(7.))
                                                .rounded(px(8.))
                                                .text_size(px(if compact { 14. } else { 12. }))
                                                .font_weight(weight())
                                                .bg(accent)
                                                .hover(|s| s.opacity(0.9))
                                                .cursor_pointer()
                                                .text_color(rgb(0xffffff))
                                                .child(format!("Set up {name}"))
                                                .on_click(cx.listener(move |this, _, w, cx| {
                                                    cx.stop_propagation();
                                                    if !this.can_manage_providers() {
                                                        return;
                                                    }
                                                    if guided {
                                                        this.setup_from_chat(&open, side, w, cx);
                                                    } else {
                                                        this.preferences.provider =
                                                            Some(open.clone());
                                                        this.act(Act::Settings("Providers"), w, cx);
                                                    }
                                                })),
                                        ),
                                ),
                        )
                        .child(
                            row()
                                .id("dismiss-provider-setup")
                                .group("dismiss-provider-setup")
                                .map(|s| tab(s, "dismiss-provider-setup"))
                                .focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
                                .aria_label(dismiss)
                                .flex_none()
                                .size(px(24.))
                                .justify_center()
                                .rounded(px(6.))
                                .cursor_pointer()
                                .hover(|s| s.bg(self.surface()))
                                .child(
                                    icon("x")
                                        .size(px(12.))
                                        .text_color(self.dim())
                                        .group_hover("dismiss-provider-setup", |s| {
                                            s.text_color(self.fg())
                                        }),
                                )
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.dismissed_provider_setup.insert(key.clone());
                                    if !side.is_some_and(|id| this.focus_side(id, window, cx)) {
                                        this.focus_composer(window, cx);
                                    }
                                    cx.notify();
                                })),
                        ),
                ),
        )
    }
}
