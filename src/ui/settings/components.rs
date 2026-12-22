use super::*;
pub(super) use crate::ui::textarea::TextareaSize;

pub(super) const NAV_ITEMS: &[(&str, &str)] = &[
    ("Pull requests", PULL_REQUEST_ICON),
    ("Issues", "circle-dot"),
    ("Usage", "chart-no-axes-column"),
];

fn general_menu(key: &str) -> bool {
    matches!(
        key,
        "language"
            | "notifications"
            | "navigation"
            | "project-order"
            | "quit-shortcut"
            | "time-format"
    )
}

fn appearance_menu(key: &str) -> bool {
    matches!(
        key,
        "chat-width" | "html-preview-width" | "effort-display" | "environment-identification"
    )
}

pub(super) fn row_menu(key: &str) -> bool {
    general_menu(key)
        || chat_diff_menu(key)
        || appearance_menu(key)
        || matches!(key, "recording-rate" | "runtime-auth")
}

fn chat_menu(key: &str) -> bool {
    matches!(
        key,
        "send" | "follow-up" | "side-chat-view" | "activity" | "reader-announcements"
    )
}

pub(super) fn row_select(key: &str) -> bool {
    // Navigation entries is a menu of checkboxes, not a single-choice select.
    chat_diff_menu(key)
        || appearance_menu(key)
        || key == "runtime-auth"
        || general_menu(key) && key != "navigation"
}

fn chat_diff_menu(key: &str) -> bool {
    chat_menu(key) || matches!(key, "diff-layout" | "diff-state" | "diff-colors")
}

fn chat_diff_control(key: &str) -> bool {
    chat_diff_menu(key)
        || matches!(
            key,
            "rich-text"
                | "resize-image-attachments"
                | "advanced-chat"
                | "skills"
                | "open-threads-at-last-user-message"
                | "reader-title"
                | "space"
                | "proactive-diff"
                | "pull-request-links"
        )
}

fn worktree_choice(key: &str) -> bool {
    matches!(
        key,
        "branch-naming" | "worktree-submodules" | "cleanup-keep"
    )
}

pub(super) fn thread_choice(key: &str) -> bool {
    worktree_choice(key)
        || snooze_choice_key(key)
        || matches!(
            key,
            "workspace"
                | "permissions"
                | "response-streaming"
                | "cleanup-mode"
                | "idle-compaction"
                | "instance-compaction"
                | "wizard-compaction"
        )
}

fn snooze_choice_key(key: &str) -> bool {
    key.starts_with("snooze-day") || key.starts_with("snooze-unit")
}

// The page behind these select menus is inert until the menu closes.
// Pickers inside a nested dialog use that dialog's own dismissal handling.
pub(super) fn blocks_settings_page(key: &str) -> bool {
    matches!(key, "scope" | "machine" | "checkout" | "load-weight")
        || row_menu(key)
        || thread_choice(key)
}

/// A labeled group and its settings rows use common metrics on every page.
impl Workspace {
    // Keep the clipboard and highlight tied to rendered labels. Form values
    // (including secrets) are deliberately handled by their own input engine.
    pub(super) fn settings_text(&self, label: impl Into<SharedString>) -> AnyElement {
        if self.preferences.selected_labels.is_none() {
            return self.screen_label(self.tr(label)).into_any_element();
        }
        self.settings_literal(self.tr(label)).into_any_element()
    }

    // Package names, versions and license text must stay verbatim in every locale.
    pub(super) fn settings_literal(&self, label: impl Into<SharedString>) -> StyledText {
        let original = label.into();
        let label = self.screen_label(original.clone());
        let text = StyledText::new(label.clone());
        if let Some(labels) = &self.preferences.selected_labels
            && !label.is_empty()
        {
            labels.borrow_mut().push(original.to_string());
            return text.with_highlights([(
                0..label.len(),
                HighlightStyle {
                    color: Some(rgb(0xffffff).into()),
                    background_color: Some(
                        rgb(if self.state.options.light {
                            0x3264d6
                        } else {
                            0x003296
                        })
                        .into(),
                    ),
                    ..Default::default()
                },
            )]);
        }
        text
    }

    pub(super) fn settings_title(&self, label: impl Into<SharedString>) -> Div {
        div()
            .text_size(px(16.))
            .font_weight(FontWeight::SEMIBOLD)
            .children(self.theme_marker("text"))
            .child(self.settings_text(label))
    }
    pub(super) fn settings_line(&self) -> Rgba {
        if self.state.options.light {
            self.scheme_color("edge", rgb(0xefeff1))
        } else {
            self.scheme_color("edge", rgb(0x131313))
        }
    }

    pub(in crate::ui) fn settings_accent(&self) -> Rgba {
        if let Some(focus) = self
            .preview_color("focus")
            .or_else(|| self.theme_color(self.state.options.light, "focus"))
        {
            return focus;
        }
        self.scheme_color(
            "accent",
            rgb(if self.state.options.light {
                0x1b4ed8
            } else {
                0x346bf1
            }),
        )
    }

    pub(super) fn settings_inset(&self) -> Pixels {
        px(if self.preferences.phone { 12. } else { 16. })
    }

    pub(super) fn setting_layout(&self) -> Div {
        let stacked = self.preferences.stacked;
        (if stacked { col().items_start() } else { row() })
            .w_full()
            .flex_none()
            .px(self.settings_inset())
            .py(px(12.))
            .gap(px(if stacked { 12. } else { 32. }))
    }

    // The compact shadow shared by settings cards and their outlined controls.
    pub(super) fn settings_shadow(&self) -> Vec<BoxShadow> {
        vec![BoxShadow {
            color: rgba(0x0000000d).into(),
            offset: point(px(0.), px(1.)),
            blur_radius: px(1.),
            spread_radius: px(0.),
            inset: false,
        }]
    }

    pub(super) fn settings_card(&self) -> Div {
        col()
            .w_full()
            .flex_none()
            .border_1()
            .rounded(px(12.))
            .border_color(self.settings_line())
            .shadow(self.settings_shadow())
            .children(self.theme_marker("surface"))
            .bg(if self.state.options.light {
                self.scheme_color("surface", rgb(0xfdfdfd))
            } else {
                self.scheme_color("surface", rgb(0x070707))
            })
    }

    pub(super) fn settings_heading(&self, label: impl Into<SharedString>) -> Div {
        let label = label.into();
        let heading = row()
            .flex_none()
            .h(px(28.))
            .px(self.settings_inset())
            .child(self.settings_title(label.clone()).line_height(px(24.)));
        self.settings_destination(heading, &label)
    }

    // Center the actual row after layout, including wrapped text and expanded sections.
    // Mark the destination with the same two 650 ms pulses as the upstream settings view.
    pub(super) fn settings_destination(&self, element: Div, label: &str) -> Div {
        let Some(target) = self
            .preferences
            .target
            .as_ref()
            .filter(|t| t.label == label)
        else {
            return element;
        };
        // A search jump starts tabbing at this row, without adding a stop
        // to ordinary keyboard navigation.
        let focus = target.focus.clone();
        let element = element.track_focus(&focus);
        let start = target.started;
        if start.elapsed().as_millis() >= 1300 {
            return element;
        }
        let scroll = self.preferences.scroll.clone();
        let centered = target.centered.clone();
        let accent = self.settings_accent();
        let root = self.focus.clone();
        let destination = focus.clone();
        let highlight = label != "Project overview";
        element.relative().child(
            canvas(
                move |bounds, window, _| {
                    if centered.replace(true) {
                        return;
                    }
                    let y = scroll.offset().y + scroll.bounds().center().y - bounds.center().y;
                    window.on_next_frame(move |window, cx| {
                        if root.is_focused(window) && destination.is_rendered(window) {
                            destination.focus(window, cx);
                        }
                        scroll.set_offset(point(px(0.), y.clamp(-scroll.max_offset().y, px(0.))));
                        settings::Desktop::notify_foreground(cx);
                    });
                },
                move |bounds, _, window, _| {
                    let cycles = start.elapsed().as_secs_f32() / 0.65;
                    if highlight && cycles < 2. && focus.is_focused(window) {
                        let strength = (cycles * std::f32::consts::PI).sin().powi(2);
                        window.paint_quad(
                            outline(bounds, accent.opacity(0.7 * strength), BorderStyle::Solid)
                                .corner_radii(px(12.))
                                .border_widths(px(2.)),
                        );
                        window.request_animation_frame();
                    }
                },
            )
            .absolute()
            .inset_0(),
        )
    }

    pub(super) fn section(&self, name: impl Into<SharedString>, items: Vec<Div>) -> Div {
        col()
            .flex_none()
            .w_full()
            .gap(px(10.))
            .child(self.settings_heading(name))
            .child(self.group(items))
    }

    pub(super) fn group(&self, items: Vec<Div>) -> Div {
        self.settings_card()
            .children(items.into_iter().enumerate().map(|(i, item)| {
                item.when(i > 0, |s| s.border_t_1().border_color(self.settings_line()))
            }))
    }

    pub(super) fn settings_label(
        &self,
        label: impl Into<SharedString>,
        detail: impl Into<SharedString>,
    ) -> Div {
        self.label_with_reset(label.into(), detail, None)
    }

    pub(super) fn label_with_reset(
        &self,
        label: SharedString,
        detail: impl Into<SharedString>,
        reset: Option<Stateful<Div>>,
    ) -> Div {
        let detail = detail.into();
        col()
            .flex_1()
            .min_w_0()
            .gap(px(4.))
            .child(if let Some(reset) = reset {
                row()
                    .font_weight(weight())
                    .gap(px(6.))
                    .children(self.theme_marker("text"))
                    .child(self.settings_text(label))
                    .child(reset)
            } else {
                div()
                    .font_weight(weight())
                    .children(self.theme_marker("text"))
                    .child(self.settings_text(label))
            })
            .when(!detail.is_empty(), |s| {
                s.child(
                    small()
                        .line_height(px(18.))
                        .text_color(self.dim())
                        .children(self.theme_marker("mutedForeground"))
                        .child(self.settings_text(detail)),
                )
            })
    }

    pub(super) fn settings_row(
        &self,
        label: impl Into<SharedString>,
        detail: impl Into<SharedString>,
        control: impl IntoElement,
    ) -> Div {
        self.settings_row_with_reset(label, detail, control, None)
    }

    pub(super) fn settings_row_with_reset(
        &self,
        label: impl Into<SharedString>,
        detail: impl Into<SharedString>,
        control: impl IntoElement,
        reset: Option<Stateful<Div>>,
    ) -> Div {
        let label = label.into();
        let content = self
            .setting_layout()
            .child(
                self.label_with_reset(label.clone(), detail, reset)
                    .when(self.preferences.stacked, |s| s.flex_none().w_full()),
            )
            .child(control);
        let row = self.settings_destination(content, &label);
        // The outer row owns the reset button's return focus. Keep the
        // search destination just inside it so Tab also reaches Reset.
        if self.row_settings() && self.preferences.targets(&label) {
            div().w_full().flex_none().child(row)
        } else {
            row
        }
    }

    pub(super) fn settings_click(
        &self,
        id: impl Into<SharedString>,
        cx: &Context<Self>,
        run: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Stateful<Div> {
        let bg = self.over();
        self.settings_control(id, cx, run).hover(move |s| s.bg(bg))
    }

    pub(super) fn reveal_settings_control(&self, s: Div, sidebar: bool) -> Div {
        let scroll = if sidebar {
            self.preferences.tabs.clone()
        } else {
            self.preferences.scroll.clone()
        };
        s.on_children_prepainted(move |items, window, _| {
            let Some(item) = items.iter().find(|r| r.size.height > px(0.)) else {
                return;
            };
            let view = scroll.bounds();
            if item.top() < view.top() || item.bottom() > view.bottom() {
                let offset = scroll.offset();
                let y = offset.y
                    + if item.bottom() <= view.top() || item.top() >= view.bottom() {
                        view.center().y - item.center().y
                    } else {
                        (view.top() - item.top()).max(px(0.))
                            + (view.bottom() - item.bottom()).min(px(0.))
                    };
                scroll.set_offset(point(offset.x, y.clamp(-scroll.max_offset().y, px(0.))));
                window.on_next_frame(|_, cx| {
                    settings::Desktop::notify_foreground(cx);
                });
            }
        })
    }

    pub(super) fn settings_control(
        &self,
        id: impl Into<SharedString>,
        cx: &Context<Self>,
        run: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Stateful<Div> {
        let id = id.into();
        let welcome = self.welcome && self.settings.is_none() && self.preferences.dialog.is_none();
        let key = id.strip_prefix("reset-").unwrap_or(&id);
        let pane = match self.settings {
            Some("Labs") => matches!(
                key,
                "group"
                    | "boring-sidebar-multiline"
                    | "thread-groups"
                    | "group-color-background"
                    | "broadcast-mode"
                    | "thread-popout-windows"
                    | "guest-connect"
                    | "linked-environments"
                    | "workflows"
                    | "workflows-default"
                    | "suggest-next-prompt"
                    | "mcp-gateway"
            ),
            Some("About") => matches!(
                key,
                "copy-version"
                    | "build-info"
                    | "App Store"
                    | "Google Play"
                    | "welcome"
                    | "policy"
                    | "licenses"
                    | "cli-command"
                    | "cli-Add to PATH"
            ),
            Some("Worktrees") => matches!(
                key,
                "cleanup-deleted" | "cleanup-merged" | "cleanup-unchanged"
            ),
            Some("Browser") => matches!(
                key,
                "recording-rate" | "recording-navigation" | "recording-mouse"
            ),
            Some("Chat" | "Diffs & pull requests") => chat_diff_control(key),
            Some("Threads") if id.as_ref() == key => {
                thread_choice(key)
                    || key.starts_with("remove-snooze-")
                    || matches!(
                        key,
                        "clone-into-host"
                            | "add-snooze"
                            | "resume-usage"
                            | "snooze-usage"
                            | "advanced-text-generation"
                    )
            }
            Some("Appearance") => {
                appearance_menu(key)
                    || matches!(
                        key,
                        "show-detail-options"
                            | "customize-rows"
                            | "details"
                            | "sidebar-rows"
                            | "math-rendering"
                            | "advanced-layout"
                            | "advanced-fonts"
                            | "interface-font"
                            | "prompt-font"
                            | "code-font"
                            | "terminal-font"
                            | "word-wrap"
                            | "separate-fonts"
                            | "font-smoothing"
                            | "composer-context"
                            | "panel-sample"
                            | "panel-animations"
                            | scale::KEY
                            | "appearance-contrast"
                            | "glass-opacity"
                            | "identification"
                    )
            }
            Some("General") => {
                general_menu(key)
                    || matches!(
                        key,
                        "toasts"
                            | "notifications-only-when-needed"
                            | "working"
                            | "project-grouping"
                            | "confirm-unpin"
                            | "confirm-archive"
                            | "confirm-delete"
                            | "confirm-terminal"
                            | "usage-limits-show-used"
                    )
            }
            _ => false,
        };
        let sidebar = id.starts_with("settings-")
            || matches!(
                id.as_ref(),
                "find-settings" | "clear-search" | "close-compact-search"
            );
        let navigation = sidebar || matches!(id.as_ref(), "close-settings" | "connect");
        let nav_inset = if id == "close-settings" { 2. } else { 0. };
        let control = (pane || navigation).then(|| self.preferences.discovery.control(&id, cx));
        let keyboard = control.is_some() && control == self.preferences.row_focus;
        let reset = (pane && id.starts_with("reset-")).then(|| {
            self.preferences
                .discovery
                .control(&format!("row-{key}").into(), cx)
                .tab_stop(false)
        });
        let focus = welcome.then(|| self.preferences.discovery.control(&id, cx));
        let inset =
            if id == "all" || id == "start" || id == "acp-browse" || id.starts_with("setup-") {
                2.
            } else {
                0.
            };
        let check = welcome
            && (matches!(id.as_ref(), "import-history" | "usage")
                || id.starts_with("history-entry-")
                || id.starts_with("import-folder-"));
        row()
            .when_some(focus.clone(), |s, f| {
                self.preferences.discovery.reveal_control(&id, f, s)
            })
            .when_some(
                self.preferences
                    .wizard
                    .as_ref()
                    .filter(|_| self.preferences.dialog == Some(Dialog::Provider)),
                |s, form| form.track_button(&id, s, cx),
            )
            .when_some(control.clone(), |s, handle| {
                s.track_focus(&handle).tab_index(0)
            })
            .when(
                navigation && id != "clear-search" && control == self.preferences.nav_focus,
                |s| s.shadow(self.inset_focus_ring(nav_inset)),
            )
            .when(
                keyboard && self.preferences.reveal_row_control && (pane || sidebar),
                |s| self.reveal_settings_control(s, sidebar),
            )
            .id(id.clone())
            .when(
                navigation
                    || matches!(id.as_ref(), "panel-sample" | "customize-rows")
                    || id == "show-detail-options" && self.preferences.picker.is_none(),
                |s| {
                    s.tab_index(0)
                        .focus_visible(|s| s.shadow(self.inset_focus_ring(nav_inset)))
                },
            )
            .when(navigation && id == "close-settings", |s| {
                self.usage_hint(
                    s,
                    id.to_string(),
                    self.tr("Close (Esc)"),
                    control == self.preferences.nav_focus,
                    cx,
                )
            })
            .when(reset.is_some(), |s| {
                let retained = matches!(
                    self.settings,
                    Some("General" | "Chat" | "Diffs & pull requests" | "Appearance")
                ) && control == self.preferences.nav_focus;
                self.usage_hint(
                    s.when_else(
                        retained,
                        |s| s.shadow(self.inset_focus_ring(1.)),
                        |s| s.focus_visible(|s| s.shadow(self.inset_focus_ring(1.))),
                    ),
                    id.to_string(),
                    self.tr("Reset to default"),
                    keyboard || retained,
                    cx,
                )
            })
            .when_some(focus, |s, f| {
                s.track_focus(&f).tab_index(0).when(!check, |s| {
                    s.focus_visible(|s| s.shadow(self.inset_focus_ring(inset)))
                })
            })
            .when(
                self.settings == Some("Providers")
                    || self.preferences.dialog == Some(Dialog::Provider),
                |s| {
                    s.tab_index(0)
                        .focus_visible(|s| s.shadow(self.inset_focus_ring(0.)))
                },
            )
            .flex_none()
            .cursor_pointer()
            .justify_center()
            .rounded(px(8.))
            .h(px(28.))
            .gap(px(6.))
            .font_weight(weight())
            .whitespace_nowrap()
            .when(
                matches!(
                    self.settings,
                    Some("Threads" | "Worktrees" | "Source control & issues")
                ),
                |r| {
                    // Commit the focused field before a button can replace its scope.
                    r.on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, win, cx| {
                            this.focus.focus(win, cx);
                        }),
                    )
                },
            )
            .on_click(cx.listener(move |this, _, win, cx| {
                cx.stop_propagation();
                if let Some(handle) = reset.as_ref().or(control.as_ref()) {
                    handle.focus(win, cx);
                }
                run(this, win, cx);
                cx.notify();
            }))
    }

    pub(super) fn settings_button(
        &self,
        id: impl Into<SharedString>,
        cx: &Context<Self>,
        run: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Stateful<Div> {
        let bg = self.scheme_color(
            "over",
            rgb(if self.state.options.light {
                0xf8f8f8
            } else {
                0x161616
            }),
        );
        self.flat_settings_button(id, cx, run)
            .when(self.state.options.light, |s| s.bg(self.outline_fill()))
            .hover(move |s| s.bg(bg))
    }

    pub(super) fn flat_settings_button(
        &self,
        id: impl Into<SharedString>,
        cx: &Context<Self>,
        run: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Stateful<Div> {
        let id = id.into();
        let about_focus = self.settings == Some("About")
            && self.preferences.nav_focus.as_ref()
                == Some(&self.preferences.discovery.control(&id, cx));
        self.settings_control(id, cx, run)
            .children(self.theme_marker("text"))
            .border_1()
            .shadow(self.settings_shadow())
            .when(about_focus, |s| s.shadow(self.inset_focus_ring(2.)))
            .border_color(if self.state.options.light {
                self.scheme_color("edge", rgb(0xd4d4d8))
            } else {
                self.edge_contrast(rgb(0x2a2a2a))
            })
            .px(px(9.))
            .bg(
                if self.welcome && self.settings.is_none() && self.preferences.dialog.is_none() {
                    self.outline_fill()
                } else if self.state.options.light {
                    self.bg()
                } else {
                    self.scheme_color("surface", rgb(0x0f0f0f))
                },
            )
    }

    pub(in crate::ui) fn toggle_track(&self, on: bool) -> Div {
        self.toggle_track_size(on, self.settings.is_some() && self.preferences.phone)
    }

    pub(in crate::ui) fn toggle_track_size(&self, on: bool, big: bool) -> Div {
        let light = self.preview_light();
        row()
            .flex_none()
            .h(px(if big { 22. } else { 18. }))
            .w(px(if big { 38. } else { 30. }))
            .rounded_full()
            .p(px(2.))
            .when(on, |s| s.justify_end())
            .bg(if on && self.settings == Some("Appearance") {
                self.appearance_action()
            } else if on {
                self.settings_accent()
            } else if self.settings == Some("Appearance") {
                self.scheme_color("edge", rgb(if light { 0xd4d4d8 } else { 0x222222 }))
            } else if light {
                rgb(0xd4d4d8)
            } else {
                rgb(0x222222)
            })
            .child(
                div()
                    .size(px(if big { 18. } else { 14. }))
                    .rounded_full()
                    .bg(if on || light { self.bg() } else { self.dim() }),
            )
    }

    pub(super) fn toggle(
        &self,
        key: &'static str,
        label: &'static str,
        detail: &'static str,
        on: bool,
        cx: &Context<Self>,
    ) -> Div {
        let focus = match self.settings {
            Some("Appearance" | "Labs") => self.preferences.nav_focus.as_ref(),
            Some("Browser") => self.preferences.row_focus.as_ref(),
            _ => None,
        };
        let focused = focus
            .is_some_and(|handle| *handle == self.preferences.discovery.control(&key.into(), cx));
        self.settings_row(
            label,
            detail,
            self.settings_click(key, cx, move |this, win, cx| {
                this.apply_setting(key, if on { "false" } else { "true" }, win, cx)
            })
            .aria_label(label)
            .h(px(if self.preferences.phone { 22. } else { 18. }))
            .rounded_full()
            .child(
                self.toggle_track(on)
                    .when(focused, |s| s.shadow(self.inset_focus_ring(1.))),
            ),
        )
    }

    /// Disabled capability rows always report their actual availability. They don't save a setting
    /// when the running server has no corresponding feature.
    pub(super) fn unavailable(&self, label: &'static str, detail: &'static str) -> Div {
        self.settings_row(
            label,
            detail,
            row()
                .gap(px(8.))
                .child(muted_label("Unavailable"))
                .child(self.toggle_track(false).opacity(0.5)),
        )
    }

    pub(super) fn advanced(
        &self,
        id: &'static str,
        label: &'static str,
        cx: &Context<Self>,
    ) -> Div {
        let open = self.preferences.expanded.contains(id);
        let disclosure = matches!(id, "advanced-chat" | "advanced-layout" | "advanced-fonts");
        let focused = disclosure
            && self.preferences.nav_focus.as_ref().is_some_and(|handle| {
                *handle == self.preferences.discovery.control(&id.into(), cx)
            });
        let hover = if disclosure { self.fg() } else { self.over() };
        let full = disclosure || matches!(id, "text-generation" | "more-worktree");
        row()
            .h(px(41.))
            .flex_none()
            .when(!full, |s| s.px(px(16.)))
            .child(
                self.settings_control(id, cx, move |this, _, _| {
                    if !this.preferences.expanded.remove(id) {
                        this.preferences.expanded.insert(id);
                    }
                })
                .hover(move |s| {
                    if disclosure {
                        s.text_color(hover)
                    } else {
                        s.bg(hover)
                    }
                })
                .when(focused, |s| s.shadow(self.inset_focus_ring(0.)))
                .when(full, |s| {
                    s.tab_index(0)
                        .aria_label(label)
                        .aria_expanded(open)
                        .w_full()
                        .h_full()
                        .px(px(16.))
                        .justify_start()
                        .rounded_none()
                        .when(disclosure, |s| {
                            s.px(self.settings_inset())
                                .when(!open, |s| s.rounded_b(px(12.)))
                        })
                        .focus_visible(|s| s.shadow(self.inset_focus_ring(0.)))
                })
                .text_color(self.dim())
                .text_size(px(12.))
                .child(
                    icon(if open {
                        "chevron-down"
                    } else {
                        "chevron-right"
                    })
                    .size(px(13.)),
                )
                .child(self.tr(label)),
            )
    }

    fn scope_pin_binding(&self) -> &str {
        self.state
            .options
            .keybindings
            .get("thread.pin")
            .map_or("Mod+Shift+P", String::as_str)
    }

    pub(in crate::ui) fn scope_pin_key(
        &mut self,
        stroke: &Keystroke,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some(index) = self
            .preferences
            .picker
            .as_ref()
            .filter(|p| p.key == "machine" && self.preferences.scope_navigating)
            .map(|p| p.index)
            && shortcuts::chord(stroke) == self.scope_pin_binding()
        {
            return self.toggle_scope_pin(index, cx);
        }
        false
    }

    fn scope_pin_button(
        &self,
        index: usize,
        highlighted: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let choice = &self.preferences.project_menu.machines[index];
        let pinned = choice.pinned;
        let action = format!("{} {}", if pinned { "Unpin" } else { "Pin" }, choice.label);
        let key = self.scope_pin_binding();
        let tip = if key.is_empty() {
            action.clone()
        } else {
            format!("{action} ({})", shortcuts::label(key))
        };
        self.settings_click(
            format!("pin-scope-machine-{index}"),
            cx,
            move |this, _, cx| {
                this.toggle_scope_pin(index, cx);
            },
        )
        .group("scope-pin")
        .relative()
        .size(px(24.))
        .rounded(px(6.))
        .aria_label(action)
        .tooltip(move |w, cx| kit::component::tooltip::Tooltip::new(tip.clone()).build(w, cx))
        .when(!pinned && !highlighted, |s| {
            s.opacity(0.)
                .group_hover("scope-machine", |s| s.opacity(1.))
        })
        .child(
            icon("pin")
                .size(px(14.))
                .text_color(self.dim())
                .when(pinned, |s| s.group_hover("scope-pin", |s| s.opacity(0.))),
        )
        .when(pinned, |s| {
            s.child(
                icon("pin-off")
                    .size(px(14.))
                    .absolute()
                    .text_color(self.dim())
                    .opacity(0.)
                    .group_hover("scope-pin", |s| s.opacity(1.)),
            )
        })
    }

    // Project, host, provider and font names can look like common UI labels.
    // Only localize known selections. Native language names stay recognizable.
    pub(super) fn choice_label(&self, key: &str, value: &str) -> String {
        if matches!(
            key,
            "notifications"
                | "navigation"
                | "time-format"
                | "quit-shortcut"
                | "project-order"
                | "permissions"
                | "workspace"
                | "response-streaming"
                | "worktree-submodules"
                | "cleanup-mode"
                | "branch-naming"
                | "scheme"
                | "chat-width"
                | "html-preview-width"
                | "effort-display"
                | "link-target"
                | "browser-appearance"
                | "browser-viewport"
                | "background-activity"
                | "recording-rate"
        ) || chat_diff_menu(key)
            || key == "language" && value == "System default"
        {
            self.localized(value).to_owned()
        } else {
            value.to_owned()
        }
    }

    // Keep text underneath a menu from showing through the foreground labels
    // on platforms without access to the window texture.
    pub(super) fn settings_menu_glass(&self, base: Rgba) -> Rgba {
        let glass = self.dropdown_glass(base);
        let strength = f32::from(appearance::GLASS.value(self)) / 100.;
        glass.alpha(glass.a + (1. - glass.a) * strength)
    }

    pub(super) fn settings_menu_focus(&self, s: StyleRefinement) -> StyleRefinement {
        s.border_color(self.settings_accent())
            .shadow(self.settings_field_ring())
    }

    pub(super) fn settings_field_ring(&self) -> Vec<BoxShadow> {
        vec![BoxShadow {
            inset: true,
            color: self.settings_accent().opacity(0.24).into(),
            offset: Point::default(),
            blur_radius: px(0.),
            spread_radius: px(3.),
        }]
    }

    pub(super) fn choice(
        &self,
        key: &'static str,
        current: &str,
        choices: &[&str],
        width: f32,
        cx: &Context<Self>,
    ) -> Div {
        self.choice_for((key, None), current, choices, width, cx)
    }

    pub(super) fn choice_for(
        &self,
        (key, target): (&'static str, Option<ChoiceTarget>),
        current: &str,
        choices: &[&str],
        width: f32,
        cx: &Context<Self>,
    ) -> Div {
        let opened = self.preferences.picker.as_ref().is_some_and(|p| {
            p.key == key && (target.is_none() || self.preferences.choice_target == target)
        });
        let control_id: SharedString = match &target {
            Some(ChoiceTarget::Checkout(id)) => format!("{key}-{id}").into(),
            Some(ChoiceTarget::Environment(id)) => format!("{key}-{id}").into(),
            None => key.into(),
        };
        let options: Vec<String> = choices.iter().map(|v| v.to_string()).collect();
        let full = self.preferences.phone
            && matches!(
                key,
                "notifications"
                    | "language"
                    | "navigation"
                    | "project-order"
                    | "permissions"
                    | "workspace"
                    | "response-streaming"
                    | "time-format"
                    | "quit-shortcut"
                    | "reader-announcements"
                    | "idle-compaction"
                    | "instance-compaction"
                    | "activity"
                    | "appearance"
                    | "environment-identification"
                    | "link-target"
                    | "engine"
                    | "recording-rate"
                    | "diff-layout"
                    | "diff-state"
                    | "diff-colors"
            );
        let compact = self.preferences.phone
            && (chat_diff_menu(key)
                || appearance_menu(key)
                || matches!(key, "runtime-auth" | "wizard-compaction")
                || worktree_choice(key)
                || general_menu(key));
        let width =
            if self.preferences.stacked && matches!(key, "send" | "follow-up" | "side-chat-view") {
                let (desktop, phone) = match current {
                    "Enter" | "Steer" => (71., 76.),
                    "Queue" => (80., 86.),
                    "Main view" => (103., 112.),
                    "Side panel" => (105., 115.),
                    _ if current.ends_with(" for multiline prompts") => (252., 286.),
                    _ => (161., 179.),
                };
                f32::min(
                    if compact { phone } else { desktop },
                    self.preferences.row_width,
                )
            } else if full
                || self.preferences.stacked
                    && (worktree_choice(key) || matches!(key, "permissions" | "workspace"))
            {
                self.preferences.row_width.max(100.)
            } else {
                width
            };
        let large = full
            || compact
            || self.preferences.phone
                && (matches!(
                    key,
                    "scope" | "machine" | "checkout" | "checkout-rule" | "runtime-auth"
                ) || key.starts_with("snooze-"));
        let compact_thread_menu = compact
            || self.preferences.phone && snooze_choice_key(key)
            || full
                && matches!(
                    key,
                    "permissions"
                        | "workspace"
                        | "response-streaming"
                        | "recording-rate"
                        | "idle-compaction"
                        | "instance-compaction"
                );
        let item_height = match (key, compact_thread_menu) {
            ("permissions", true) => 50.,
            ("permissions", false) => 46.,
            (_, true) => 32.,
            _ => 28.,
        };
        let current_item = current.to_string();
        let language = key == "language";
        let is_scope = matches!(key, "scope" | "machine" | "checkout");
        let focus = if key == "load-weight" {
            Some(self.preferences.discovery.control(&control_id, cx))
        } else if key == "acp-source" {
            self.preferences
                .wizard
                .as_ref()
                .map(|wizard| wizard.source.clone())
        } else {
            (thread_choice(key) || row_menu(key))
                .then(|| self.preferences.discovery.control(&key.into(), cx))
        };
        let trigger_focus = focus.clone();
        let send_width = match (compact, current.ends_with(" for multiline prompts")) {
            (true, true) => 306.,
            (true, false) => 272.,
            (false, true) => 274.,
            (false, false) => 242.,
        };
        let tall = matches!(key, "browser-viewport" | "browser-zoom");
        let metrics = std::rc::Rc::new(std::cell::Cell::<Bounds<Pixels>>::default());
        let bounds = metrics.clone();
        let toggle_picker = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            this.preferences.choice_target = target.clone();
            if let Some(handle) = &trigger_focus {
                handle.focus(window, cx);
            }
            if !opened {
                let trigger = bounds.get();
                let above = unscale_px(trigger.top());
                let below = unscale_px(window.viewport_size().height - trigger.bottom());
                if key == "navigation" {
                    this.preferences.navigation_item_active = window.last_input_was_keyboard();
                }
                if row_select(key) {
                    this.preferences.row_select = Default::default();
                    // Flip to the start of a short trigger if end alignment
                    // would push the Send shortcut menu past the left edge.
                    this.preferences.row_select.align_start =
                        key == "send" && trigger.right() < px(send_width + 5.);
                }
                if is_scope {
                    this.preferences.scope_navigating = window.last_input_was_keyboard();
                    this.preferences.scope_scroll = ScrollHandle::new();
                    if key != "scope" {
                        this.preferences.project_menu.place(trigger, window);
                    }
                }
                if language {
                    this.preferences.language_scroll = ScrollHandle::new();
                    if let Some(index) = options.iter().position(|name| name == &current_item) {
                        this.preferences.language_scroll.scroll_to_item(index);
                    }
                }
                if matches!(key, "scope" | "checkout" | "machine") {
                    if key == "machine" {
                        this.open_machine_scope(cx);
                    } else if key == "scope" {
                        this.open_project_scope(trigger, window, cx);
                    } else {
                        this.open_checkout_menu();
                    }
                    if window.last_input_was_keyboard()
                        && this.preferences.project_menu.search.is_none()
                        && let Some(picker) = &mut this.preferences.picker
                    {
                        picker.index = 0;
                    }
                    return;
                }
                if tall || language {
                    this.preferences.tall_popup_height = (above.max(below) - 12.).clamp(96., 600.);
                }
            }
            this.preferences.picker = (!opened).then(|| {
                let mut options = options.clone();
                if matches!(
                    key,
                    "interface-font" | "prompt-font" | "code-font" | "terminal-font"
                ) {
                    typography::installed_faces(
                        &mut options,
                        matches!(key, "code-font" | "terminal-font"),
                        cx,
                    );
                }
                let index = options
                    .iter()
                    .position(|name| name == &current_item)
                    .filter(|_| !is_scope || !this.preferences.scope_navigating)
                    .unwrap_or_default();
                Picker {
                    key,
                    options,
                    index,
                    typing: None,
                }
            });
        };
        let open_on_arrow = (!opened
            && blocks_settings_page(key)
            && !(key == "scope" && scope::ProjectMenu::searchable(choices.len())))
        .then(|| toggle_picker.clone());
        let mut button = self
            .flat_settings_button(control_id.clone(), cx, toggle_picker)
            .when(
                !general_menu(key) && !appearance_menu(key) && !is_scope,
                |s| s.hover(|s| s.bg(self.over())),
            )
            .w(px(width))
            .when_some(focus, |s, handle| {
                let focused = self.preferences.nav_focus.as_ref() == Some(&handle);
                s.track_focus(&handle)
                    .tab_index(0)
                    .when(matches!(key, "runtime-auth" | "instance-compaction"), |s| {
                        s.relative()
                            .children(self.provider_focus_marker(&handle, false))
                    })
                    .when(!opened, |s| {
                        if (row_select(key) || key == "navigation") && focused {
                            return s
                                .border_color(self.settings_accent())
                                .shadow(self.settings_field_ring());
                        }
                        s.focus_visible(|s| {
                            if row_menu(key)
                                || key == "workspace"
                                || worktree_choice(key)
                                || snooze_choice_key(key)
                            {
                                self.settings_menu_focus(s)
                            } else {
                                s.shadow(self.inset_focus_ring(0.))
                            }
                        })
                    })
            })
            .when(is_scope, |s| {
                let handle = if key == "scope" {
                    self.preferences
                        .project_menu
                        .trigger
                        .get_or_init(|| cx.focus_handle().tab_stop(true))
                        .clone()
                } else {
                    self.preferences.discovery.control(&control_id, cx)
                };
                s.track_focus(&handle).tab_index(0).when(
                    self.preferences.nav_focus.as_ref() == Some(&handle)
                        && (!opened
                            || (key == "scope" && self.preferences.project_menu.search.is_some())),
                    |s| s.shadow(self.inset_focus_ring(2.)),
                )
            })
            .when(large, |s| s.h(px(32.)).text_size(px(16.)))
            .when(
                key == "runtime-auth" && current == "Provider default",
                |s| s.text_color(self.dim()),
            )
            .justify_start()
            .font_weight(FontWeight::NORMAL)
            .pr(px(6.));
        button = button.child(chat::capture_bounds(&metrics));
        if !opened && row_select(key) {
            let selected = choices
                .iter()
                .position(|value| *value == current)
                .unwrap_or_default();
            let options: Vec<_> = choices.iter().map(|s| s.to_string()).collect();
            // Consume spaces in a multi-word prefix before GPUI maps Space to a click.
            button = button.capture_key_down(cx.listener(move |this, e: &KeyDownEvent, w, cx| {
                let labels: Vec<_> = options
                    .iter()
                    .map(|s| {
                        let visible = if key == "diff-layout" && s == "Side by side" {
                            "Split"
                        } else {
                            s.as_str()
                        };
                        this.choice_label(key, visible).to_lowercase()
                    })
                    .collect();
                if let Some(i) =
                    this.preferences
                        .row_select
                        .typeahead(key, &e.keystroke, &labels, selected)
                {
                    if i != selected {
                        this.apply_setting(key, &options[i], w, cx);
                    }
                    w.prevent_default();
                    cx.stop_propagation();
                    cx.notify();
                }
            }));
        }
        if opened && is_scope {
            button = button.child(self.preferences.project_menu.track_trigger());
        }
        if let Some(open) = open_on_arrow {
            button = button.on_key_down(cx.listener(move |this, e: &KeyDownEvent, w, cx| {
                if matches!(e.keystroke.key.as_str(), "up" | "down") {
                    open(this, w, cx);
                    if (key == "navigation" || is_scope)
                        && e.keystroke.key == "up"
                        && let Some(picker) = &mut this.preferences.picker
                    {
                        picker.index = picker.options.len().saturating_sub(1);
                    }
                    cx.stop_propagation();
                    cx.notify();
                }
            }));
        }
        if key == "scope" && !opened && scope::ProjectMenu::searchable(choices.len()) {
            button = button.on_key_down(cx.listener(move |this, e: &KeyDownEvent, w, cx| {
                if matches!(e.keystroke.key.as_str(), "up" | "down") {
                    this.preferences.scope_scroll = ScrollHandle::new();
                    this.open_project_scope(metrics.get(), w, cx);
                    cx.stop_propagation();
                    cx.notify();
                }
            }));
        }
        if key == "diff-colors" {
            let light = self.state.options.light;
            let colors = if self.state.options.accessible_diff {
                if light {
                    [0x2563eb, 0xea580c]
                } else {
                    [0x509cff, 0xf79a2e]
                }
            } else if light {
                [0xdc2626, 0x059669]
            } else {
                [0xff424a, 0x00b786]
            };
            button = button.child(
                row()
                    .gap(px(4.))
                    .children(colors.map(|c| div().rounded_full().size(px(8.)).bg(rgb(c)))),
            );
        }
        if key == "permissions" {
            button = button.child(
                icon(
                    menus::MODES
                        .iter()
                        .find(|m| m.0.label() == current)
                        .map_or("lock", |m| m.1),
                )
                .size(px(14.)),
            );
        }
        if key == "navigation" {
            button = button
                .font_weight(weight())
                .when(self.state.options.light, |s| s.bg(self.outline_fill()));
        }
        if is_scope {
            let fill = self.scheme_color("outline-fill", self.outline_fill());
            let hover = self.scheme_color(
                "over",
                rgb(if self.state.options.light {
                    0xf5f5f5
                } else {
                    0x121212
                }),
            );
            let line = if self.state.options.light {
                self.scheme_color("edge", rgb(0xd4d4d8))
            } else {
                self.edge_contrast(rgb(0x242424))
            };
            let active = if self.state.options.light {
                self.edge()
            } else {
                self.edge_contrast(rgb(0x2c2c2c))
            };
            button = button
                .bg(if opened { hover } else { fill })
                .border_color(if opened { active } else { line })
                .hover(move |s| s.bg(hover).border_color(active))
                .pl(px(9.))
                .pr(px(5.))
                .gap(px(4.))
                .when(self.preferences.phone, |s| s.text_size(px(16.)));
        }
        if key == "scope" && self.preferences.scope.is_some() && choices.len() > 1 {
            button = button.pl(px(9.)).gap(px(5.)).child(
                self.project_badge(self.preferences.scope.map(|id| self.project_group_id(id))),
            );
        }
        if key == "machine" && current != "All environments" {
            button = button.child(icon(self.machine_glyph()).size(px(14.)));
        }
        if key == "checkout" {
            button = button.child(icon("folder").size(px(14.)));
        }
        let mut wrap = div()
            .relative()
            .flex_none()
            .h(px(if large { 32. } else { 28. }))
            .w(px(width))
            .child(
                button
                    .child(div().flex_1().min_w_0().truncate().child(
                        if matches!(
                            key,
                            "interface-size"
                                | "prompt-size"
                                | "code-size"
                                | "terminal-size"
                                | "chat-font"
                        ) {
                            format!("{current} px")
                        } else if key == "diff-layout" && current == "Side by side" {
                            self.choice_label(key, "Split")
                        } else {
                            self.choice_label(key, current)
                        },
                    ))
                    .child(
                        icon("chevron-down")
                            .size(px(if key == "navigation" {
                                16.
                            } else if is_scope {
                                14.
                            } else {
                                12.
                            }))
                            .text_color(self.dim()),
                    ),
            );
        if let Some(picker) = self.preferences.picker.as_ref().filter(|_| opened) {
            let search = self
                .preferences
                .project_menu
                .search
                .as_ref()
                .filter(|_| key == "scope");
            let bg = self.over();
            let scope_menu = &self.preferences.project_menu;
            let backing = self
                .preferences
                .glass_menu_open()
                .then(|| self.backdrop.menu_background())
                .flatten();
            let scroll_scope = is_scope && search.is_none() && {
                let mut height = 10. + if picker.options.len() > 1 { 9. } else { 0. };
                for i in 0..picker.options.len() {
                    height += if large { 32. } else { 28. };
                    if key == "machine" {
                        if scope_menu.machines.get(i).is_some_and(|c| c.host.is_some()) {
                            height += 16.;
                        }
                    } else if let Some(Some(id)) = self.preferences.scope_ids.get(i)
                        && scope_menu.details.contains_key(id)
                    {
                        height += 16.;
                    }
                }
                height > scope_menu.list_height()
            };
            let scope_width = if search.is_some() {
                320.
            } else if scroll_scope {
                304.
            } else {
                298.
            };
            let mut pop = col()
                .id(format!("popup-{key}"))
                .when(is_scope, |s| s.track_scroll(&self.preferences.scope_scroll))
                .when(language, |s| {
                    s.track_scroll(&self.preferences.language_scroll)
                })
                .overflow_y_scroll()
                .max_h(px(if is_scope {
                    scope_menu.list_height()
                } else if tall || language {
                    self.preferences.tall_popup_height
                } else if snooze_choice_key(key) {
                    10. + item_height * picker.options.len() as f32
                } else {
                    312.
                }))
                .p(px(4.))
                .w(px(if key == "permissions" {
                    width.max(371.)
                } else if key == "chat-width" {
                    width.max(168.)
                } else if key == "send" {
                    send_width
                } else if key == "diff-colors" {
                    width.max(if compact { 190. } else { 170. })
                } else if key == "navigation" {
                    if compact { 174. } else { 161. }
                } else if key == "runtime-auth" || snooze_choice_key(key) {
                    width + 30.
                } else if compact_thread_menu {
                    width
                } else if is_scope {
                    scope_width
                } else if key == "link-target" {
                    164.
                } else if key == "browser-viewport" {
                    284.
                } else if matches!(
                    key,
                    "idle-compaction" | "instance-compaction" | "wizard-compaction"
                ) {
                    width.max(234.)
                } else {
                    width.max(132.)
                }))
                .bg({
                    let base = if appearance_menu(key) {
                        self.scheme_color("outline-fill", self.surface())
                    } else {
                        self.surface()
                    };
                    if backing.is_some() {
                        self.picker_tint(if appearance_menu(key) || self.state.options.light {
                            base
                        } else {
                            self.scheme_color("surface", rgb(0x121212))
                        })
                    } else if blocks_settings_page(key) {
                        self.settings_menu_glass(base)
                    } else {
                        self.dropdown_glass(base)
                    }
                })
                .text_color(self.fg())
                .border_color(if self.state.options.light {
                    self.edge()
                } else {
                    rgb(0x292929)
                })
                .rounded(px(8.))
                .border_1()
                .shadow_lg()
                .occlude()
                .when(scroll_scope, |s| s.pr(px(10.)))
                .when(search.is_some(), |s| {
                    s.p_0()
                        .border_0()
                        .shadow_none()
                        .bg(gpui::transparent_black())
                        .w_full()
                        .max_h(px(scope_menu.results_height()))
                })
                .when(
                    !is_scope && (self.preferences.dialog.is_some() || !blocks_settings_page(key)),
                    |s| {
                        s.on_mouse_down_out(cx.listener(|this, _, _, cx| {
                            this.preferences.picker = None;
                            cx.notify();
                        }))
                    },
                );
            // A pointer and the arrow keys share one highlight in these menus.
            // Leaving a row without navigating restores the saved selection.
            let searchable = search.is_some();
            let selected_bg = if appearance_menu(key) {
                self.fg().opacity(0.09)
            } else {
                self.edge_contrast(rgb(if self.state.options.light {
                    0xeeeeee
                } else {
                    0x222222
                }))
            };
            let follow_pointer = blocks_settings_page(key);
            let saved = if key == "machine" {
                scope_menu
                    .machines
                    .iter()
                    .position(|c| self.machine_selected(c))
            } else if key == "scope" {
                let scope = self.project_scope_key();
                self.preferences
                    .scope_ids
                    .iter()
                    .position(|id| *id == scope)
            } else {
                picker.options.iter().position(|value| value == current)
            }
            .unwrap_or_default();
            for (i, value) in picker.options.iter().enumerate() {
                if i == 1
                    && is_scope
                    && search.is_none()
                    && (key != "machine"
                        || scope_menu
                            .machines
                            .first()
                            .is_some_and(|c| c.host.is_none()))
                {
                    pop = pop.child(
                        div()
                            .flex_none()
                            .h(px(1.))
                            .mx(px(8.))
                            .my(px(4.))
                            .bg(self.edge()),
                    );
                }
                if key == "browser-viewport" && i == 2 {
                    pop = pop.child(
                        small()
                            .px(px(8.))
                            .py(px(4.))
                            .text_color(self.dim())
                            .child("Standard"),
                    );
                }
                let name = value.clone();
                let mut item = self
                    .settings_control(format!("option-{key}-{i}"), cx, move |this, win, cx| {
                        if matches!(key, "scope" | "checkout" | "machine")
                            && let Some(p) = this.preferences.picker.as_mut()
                        {
                            p.index = i;
                        }
                        this.apply_setting(key, &name, win, cx)
                    })
                    .when(searchable, |s| s.hover(move |s| s.bg(selected_bg)))
                    .when(!searchable && !follow_pointer, |s| {
                        s.hover(move |s| s.bg(bg))
                    })
                    .when(follow_pointer, |s| {
                        s.on_hover(cx.listener(move |this, over: &bool, window, cx| {
                            let Some(picker) =
                                this.preferences.picker.as_mut().filter(|p| p.key == key)
                            else {
                                return;
                            };
                            if window.last_input_was_keyboard() || (!over && picker.index != i) {
                                return;
                            }
                            picker.index = if *over { i } else { saved };
                            if is_scope {
                                this.preferences.scope_navigating = *over;
                            } else if key == "navigation" {
                                this.preferences.navigation_item_active = *over;
                            } else if row_select(key) {
                                this.preferences.row_select.left_item = !*over;
                            }
                            cx.notify();
                        }))
                    })
                    .justify_start()
                    .rounded(px(4.))
                    .px(px(8.))
                    .when(key == "send" && compact && current != value, |s| {
                        s.pr(px(4.))
                    })
                    .when(compact_thread_menu, |s| {
                        s.h(px(item_height)).text_size(px(16.))
                    })
                    .when(is_scope && large, |s| s.h(px(32.)).text_size(px(16.)))
                    .when(
                        matches!(
                            key,
                            "runtime-auth"
                                | "idle-compaction"
                                | "instance-compaction"
                                | "wizard-compaction"
                        ),
                        |s| s.tab_stop(false),
                    )
                    .when(
                        key == "machine" && scope_menu.machines.get(i).is_some_and(|c| !c.enabled),
                        |s| s.opacity(0.55).cursor_default(),
                    )
                    .font_weight(FontWeight::NORMAL)
                    .when(
                        picker.index == i
                            && (key != "navigation" || self.preferences.navigation_item_active)
                            && (!searchable || self.preferences.scope_navigating),
                        |s| s.bg(if searchable { selected_bg } else { bg }),
                    )
                    .when(
                        (is_scope || thread_choice(key) || row_menu(key) && key != "navigation")
                            && !(is_scope
                                && self.preferences.scope_navigating
                                && picker.index == i)
                            && if matches!(key, "scope" | "machine") {
                                i == saved
                            } else {
                                current == value
                            },
                        |s| s.bg(if searchable { bg } else { selected_bg }),
                    );
                if key == "navigation" {
                    item = item.child(icon(NAV_ITEMS[i].1).size(px(14.)));
                }
                if matches!(
                    key,
                    "interface-font" | "prompt-font" | "code-font" | "terminal-font"
                ) {
                    item = item.font_family(value.clone());
                }
                if key == "permissions" {
                    let (_, image, description) = menus::MODES[i];
                    item = item.h(px(item_height)).child(
                        col()
                            .gap(px(2.))
                            .child(
                                row()
                                    .gap(px(6.))
                                    .font_weight(weight())
                                    .child(icon(image).size(px(14.)).text_color(self.dim()))
                                    .child(self.tr(value.clone())),
                            )
                            .child(small().text_color(self.dim()).child(self.tr(description))),
                    );
                } else {
                    let label = match key {
                        "interface-size" | "prompt-size" | "code-size" | "terminal-size"
                        | "chat-font" => format!("{value} px"),
                        "diff-layout" if value == "Side by side" => "Split".into(),
                        "diff-colors" if value == "Red & green" => "Red & green (default)".into(),
                        "chat-width" if value == "Comfortable" => "Comfortable (default)".into(),
                        "html-preview-width" if value == "Match chat" => {
                            "Match chat (default)".into()
                        }
                        "effort-display" if value == "Word" => "Word (default)".into(),
                        _ => value.clone(),
                    };
                    let label = self.choice_label(key, &label);
                    if key == "scope"
                        && let Some(Some(id)) = self.preferences.scope_ids.get(i)
                    {
                        let badge = self
                            .preferences
                            .project_menu
                            .projects
                            .get(id)
                            .and_then(|p| {
                                self.scope_owner(p.host, cx)
                                    .map(|o| o.project_badge(Some(p.id)))
                            })
                            .unwrap_or_else(div);
                        item = item.child(badge.when(
                            searchable && self.preferences.project_menu.details.contains_key(id),
                            |s| s.relative().bottom(px(8.)),
                        ));
                    }
                    let machine = scope_menu.machines.get(i).filter(|_| key == "machine");
                    if let Some(c) = machine {
                        item = item.child(icon(c.glyph).size(px(14.)).text_color(self.dim()));
                    }
                    let detail = match key {
                        "machine" => machine.filter(|c| c.host.is_some()).map(|c| &c.detail),
                        "scope" | "checkout" => self
                            .preferences
                            .scope_ids
                            .get(i)
                            .copied()
                            .flatten()
                            .and_then(|id| scope_menu.details.get(&id)),
                        _ => None,
                    };
                    if let Some(detail) = detail {
                        item = item.h(px(if large { 48. } else { 44. })).child(
                            col()
                                .min_w_0()
                                .flex_1()
                                .child(div().truncate().child(label))
                                .child(
                                    small()
                                        .text_color(self.dim())
                                        .truncate()
                                        .child(broadcast::label(detail.clone(), cx)),
                                ),
                        );
                    } else if matches!(
                        key,
                        "idle-compaction" | "instance-compaction" | "wizard-compaction"
                    ) {
                        item = item.px(px(7.)).child(label);
                    } else if appearance_menu(key) {
                        item = item.pr(px(4.)).child(label);
                    } else {
                        item = item.child(div().flex_1().min_w_0().truncate().child(label));
                    }
                }
                if key == "browser-viewport"
                    && let Some(size) = Self::viewport_detail(value)
                {
                    item = item.child(small().text_color(self.dim()).child(size));
                }
                if key == "machine" && scope_menu.machines.get(i).is_some_and(|c| c.can_pin) {
                    item = item.group("scope-machine").child(self.scope_pin_button(
                        i,
                        self.preferences.scope_navigating && picker.index == i,
                        cx,
                    ));
                }
                if (key == "navigation" && self.nav_enabled(value))
                    || (key == "checkout"
                        && self.preferences.scope_ids.get(i)
                            == Some(
                                &self
                                    .preferences
                                    .scope
                                    .filter(|_| self.preferences.checkout_only),
                            ))
                    || (key == "machine"
                        && scope_menu
                            .machines
                            .get(i)
                            .is_some_and(|c| self.machine_selected(c)))
                    || (key == "send" && current == value)
                    || (key == "scope"
                        && self.preferences.scope_ids.get(i) == Some(&self.project_scope_key()))
                {
                    item = item.child(icon("check").size(px(14.)).text_color(if searchable {
                        self.dim()
                    } else {
                        self.fg()
                    }));
                }
                pop = pop.child(item);
            }
            if let Some(search) = search {
                pop = self.project_scope_results(search, pop, picker.options.is_empty(), cx);
            }
            let aligned = key == "runtime-auth" || snooze_choice_key(key);
            let left = (is_scope && scope_menu.align_start(scope_width))
                || key == "send" && self.preferences.row_select.align_start
                || aligned;
            let mut popup = anchored()
                .anchor(if left {
                    Anchor::TopLeft
                } else {
                    Anchor::TopRight
                })
                .position_mode(AnchoredPositionMode::Local);
            let edge = if is_scope { 3. } else { 6. };
            if aligned {
                let selected = picker
                    .options
                    .iter()
                    .position(|v| v == current)
                    .unwrap_or_default();
                popup = popup.position(point(
                    px(if left { -3. } else { width }),
                    px(-5. - selected as f32 * item_height),
                ));
            } else {
                // Keep a 4 px trigger gap on either side, independent of the
                // padding reserved at the viewport edge.
                let inset = edge - 4.;
                let corner = if left {
                    Anchor::BottomLeft
                } else {
                    Anchor::BottomRight
                };
                popup = popup.attach(
                    Bounds::new(
                        point(px(0.), px(inset)),
                        size(px(width), px((if large { 32. } else { 28. }) - 2. * inset)),
                    ),
                    corner,
                );
            }
            wrap =
                wrap.child(
                    deferred(
                        div().absolute().top_0().left_0().child(
                            popup
                                .snap_to_window_with_margin(px(if is_scope {
                                    4.
                                } else if compact_thread_menu {
                                    5.
                                } else {
                                    8.
                                }))
                                .child(div().when(!aligned, |s| s.py(px(edge))).child(
                                    div().relative().children(backing).child(pop).when(
                                        scroll_scope,
                                        |s| {
                                            s.child(settings_scrollbar(
                                                &self.preferences.scope_scroll,
                                            ))
                                        },
                                    ),
                                )),
                        ),
                    )
                    .priority(4),
                );
        }
        wrap
    }

    pub(super) fn select_scope(&mut self, scope: Option<Id>) {
        if scope.is_some_and(|id| !id.is_nil() && !self.state.projects.iter().any(|p| p.id == id)) {
            return;
        }
        self.preferences.inputs.remove("settle-days");
        self.preferences.inputs.remove("worktree-prefix");
        self.preferences.branch_instructions = None;
        self.preferences.writing_areas.clear();
        self.preferences.cleanup = Default::default();
        self.preferences.default_source = None;
        self.preferences.title_instructions = None;
        self.preferences.scope = scope;
        self.preferences.checkout_only = false;
        if self.settings == Some("Projects") {
            self.preferences.scroll.set_offset(Point::default());
            if let Some(target) = self
                .preferences
                .target
                .as_mut()
                .filter(|t| t.label == "Project overview")
            {
                target.started = std::time::Instant::now();
                target.centered.set(false);
            }
        }
        if let Some(id) = scope.filter(|id| !id.is_nil()) {
            self.request(Request::RefreshProjectFile(id));
        }
    }

    pub(in crate::ui) fn apply_setting(
        &mut self,
        key: &'static str,
        value: &str,
        win: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if key == "runtime-auth" {
            self.choose_auth(value);
            return;
        }
        if key == "thread-details" {
            self.change_detail(value);
            return;
        }
        if key == "checkout" {
            self.select_checkout();
            return;
        }
        if key == "scope" {
            let Some(picker) = self.preferences.picker.take() else {
                return;
            };
            let Some(&scope) = self.preferences.scope_ids.get(picker.index) else {
                return;
            };
            let project = if let Some(key) = scope {
                let Some(&target) = self.preferences.project_menu.projects.get(&key) else {
                    return;
                };
                Some(target)
            } else {
                None
            };
            self.choose_project_scope(project, win, cx);
            return;
        }
        if key == "machine" {
            self.choose_machine_scope(win, cx);
            return;
        }
        // A text field can report Blur after a different control has opened
        // its menu. Committing that field must leave the new picker alone.
        if key != "navigation"
            && self
                .preferences
                .picker
                .as_ref()
                .is_some_and(|p| p.key == key)
        {
            self.preferences.picker = None;
        }
        if key == "checkout-rule" {
            self.set_grouping(value);
            return;
        }
        if key == "load-weight" {
            self.set_load_weight(value, cx);
            return;
        }
        if key.starts_with("cleanup-") {
            self.set_cleanup(key, Some(value));
            return;
        }
        if key == "instance-compaction" {
            self.set_instance_idle(value);
            return;
        }
        if key == "wizard-compaction" {
            if let Some(form) = &mut self.preferences.wizard {
                form.idle_compaction = value.to_owned();
            }
            return;
        }
        if key == "wizard-login" {
            if let Some(form) = &mut self.preferences.wizard {
                form.auth = value.to_owned();
            }
            return;
        }
        if key == "acp-source" {
            if let Some(form) = &mut self.preferences.wizard
                && form.registry_source != (value == "ACP Registry")
            {
                form.manual_source(value == "ACP Registry", win, cx);
            }
            return;
        }
        if snooze_choice_key(key) {
            self.snooze_choice(key, value);
            return;
        }
        if key == "permissions" {
            self.before_thread_default_change();
        }
        let on = value == "true";
        let mut saved_key = key.to_string();
        let mut saved_value = value.to_owned();
        match key {
            "background-activity" if value == "Advanced" => {
                self.preferences.dialog = Some(Dialog::Power);
                return;
            }
            "background-activity" => {
                self.state
                    .options
                    .preferences
                    .retain(|k, _| !k.starts_with("power."));
            }
            "power-profile" => saved_key = "background-activity".into(),
            "permissions" if !self.preferences.this_machine => {
                self.set_shared_permission(Some(saved_value));
                return;
            }
            "permissions"
            | "workspace"
            | "title-instructions"
            | "auto-settle"
            | "settle-days"
            | "settle-merged"
            | "keep-pr"
            | "response-streaming"
            | "worktree-from-remote"
            | "worktree-submodules"
            | "branch-naming"
            | "branch-name-instructions"
            | "worktree-prefix"
            | "source.style"
            | "source.instructions"
            | "source.templates"
            | "source.guide-instructions"
            | "source.merge-method"
                if self.preferences.scope.is_some() =>
            {
                saved_key = self.thread_setting_key(key);
            }
            "language" | "separate-fonts" => {
                let scroll = &self.preferences.scroll;
                if scroll.max_offset().y > px(0.)
                    && scroll.offset().y + scroll.max_offset().y <= px(1.)
                {
                    scroll.scroll_to_bottom();
                }
                if key == "language" {
                    saved_value = locale::code(value).to_owned();
                }
            }
            "shared-panel-width" if on => self.seed_shared_panel_width(),
            "notifications" => self.state.options.system_notifications = value != "Off",
            "quit-shortcut" => self.cancel_quit_hint(),
            "toasts" => self.state.options.in_app_notifications = on,
            "working" => self.state.options.hide_working = !on,
            "navigation" => {
                saved_key = format!("nav.{value}");
                saved_value = (!self.nav_enabled(value)).to_string();
                if self.state.options.hide_navigation {
                    for (entry, _) in NAV_ITEMS {
                        self.state
                            .options
                            .preferences
                            .insert(format!("nav.{entry}"), "false".into());
                    }
                    self.state.options.hide_navigation = false;
                }
            }
            "project-order" => self.state.options.sort_projects_by_name = value == "Alphabetical",
            "group" => self.state.options.group_by_project = on,
            "thread-groups" if !self.state.thread_groups => {
                self.toast = Some("Update the server to use thread groups.".into());
                return;
            }
            "activity" => self.state.options.hide_activity = matches!(value, "Zen" | "Hide all"),
            "browser-viewport" => self.select_viewport(value),
            "skills" => self.state.options.hide_skills = !on,
            "space" => self.state.options.ignore_whitespace = on,
            "diff-colors" => self.state.options.accessible_diff = value != "Red & green",
            "send" => self.state.options.send_with_modifier = value != "Enter",
            "timestamps" => self.state.options.show_timestamps = on,
            "chat-width" if value == "Full" => saved_value = "Full width".into(),
            #[cfg(target_os = "macos")]
            "font-smoothing" => cx.set_text_rendering_mode(if on {
                TextRenderingMode::Grayscale
            } else {
                TextRenderingMode::PlatformDefault
            }),
            "chat-font" => {
                self.state.options.font_size = value.trim_end_matches(" px").parse().unwrap_or(14)
            }
            "permissions" => {
                self.state.options.selection.permission = match value {
                    "Full access" => Permission::FullAccess,
                    "Auto" => Permission::Auto,
                    "Auto-accept edits" => Permission::AcceptEdits,
                    _ => Permission::Supervised,
                };
                if self.selected.is_none() {
                    self.selection = self.state.options.selection.clone();
                }
            }
            "scheme" => {
                let light = match value {
                    "Light" => true,
                    "Dark" => false,
                    _ => appearance::system_light(win),
                };
                self.state.options.light = light;
                Theme::change(
                    if light {
                        ThemeMode::Light
                    } else {
                        ThemeMode::Dark
                    },
                    Some(win),
                    cx,
                );
            }
            _ => {}
        }
        self.state
            .options
            .preferences
            .insert(saved_key, saved_value);
        if sidebar::device::is_display_key(key) {
            self.save_sidebar_preferences();
            if key == "broadcast-mode" {
                broadcast::refresh(cx);
            }
            if key == "project-grouping" {
                self.refresh_sidebar_grouping(cx);
            }
        } else if device_theme::is_theme_key(key) {
            self.save_device_theme();
        } else {
            self.save_settings();
        }
    }

    pub(super) fn settings_text_measure(&self, cx: &Context<Self>) -> impl Fn(&str, f32) -> f32 {
        let text = cx.text_system();
        let face = text.resolve_font(&font(
            self.preference(
                "interface-font",
                if cfg!(target_os = "macos") {
                    ".SystemUIFont"
                } else {
                    "Inter Variable"
                },
            )
            .to_owned(),
        ));
        move |label: &str, size: f32| {
            label
                .chars()
                .map(|ch| {
                    text.advance(face, px(size), ch)
                        .map_or(size * 0.5, |s| unscale_px(s.width))
                })
                .sum::<f32>()
        }
    }

    pub(super) fn scope_row(&self, host: bool, cx: &Context<Self>) -> Div {
        let entries = self.settings_projects(cx);
        let names = std::iter::once("All projects")
            .chain(entries.iter().map(|(_, _, n)| *n))
            .collect::<Vec<_>>();
        let scope = self.project_scope_key();
        let current = entries
            .iter()
            .find(|(p, _, _)| Some(p.key) == scope)
            .map(|(_, _, n)| *n)
            .unwrap_or("All projects");
        let specific = host || self.preferences.this_machine;
        let label = self.desktop_host_name(cx);
        let name = if specific {
            label.as_str()
        } else {
            "All environments"
        };
        let room = self.preferences.row_width.max(72.);
        let size = if self.preferences.phone { 16. } else { 14. };
        let measure = self.settings_text_measure(cx);
        // Wrapping uses the whole project name even if the button truncates it.
        let project_space = if names.len() == 1 || self.preferences.scope.is_none() {
            if self.preferences.phone { 122. } else { 111. }
        } else {
            (57. + measure(current, size)).ceil()
        };
        let project_width = project_space.min(288.).min(room);
        let host_width = if specific {
            (54. + measure(name, size)).min(288.)
        } else if self.preferences.phone {
            164.
        } else {
            148.
        }
        .min(room);
        // Two buttons, three inline gaps and both pieces of the sentence.
        // The scope row sits outside the cards and has no 1px border on either side.
        let split = self.preferences.row_width + 2.
            < project_space
                + host_width
                + measure("Applying settings for", 14.)
                + 18.
                + measure(if specific { "on" } else { "across" }, 14.);
        let members = self
            .preferences
            .scope
            .map(|id| self.project_members(id))
            .unwrap_or_default();
        (if split { col().items_start() } else { row() })
            .when(!split && members.len() > 1, |s| s.flex_wrap().w_full())
            .flex_none()
            .px(self.settings_inset())
            .gap(px(if split { 4. } else { 6. }))
            .text_color(self.dim())
            .child(
                row()
                    .when(split, |s| s.w_full().flex_wrap())
                    .when(!split, |s| s.pr(px(project_space - project_width)))
                    .gap(px(6.))
                    .child(div().flex_none().mr(px(-1.)).child("Applying settings for"))
                    .child(div().text_color(self.fg()).child(self.choice(
                        "scope",
                        current,
                        &names,
                        project_width,
                        cx,
                    ))),
            )
            .child(
                row()
                    .when(split, |s| s.w_full().flex_wrap())
                    .gap(px(6.))
                    .child(
                        div()
                            .mr(px(-1.))
                            .child(if specific { "on" } else { "across" }),
                    )
                    .child(div().text_color(self.fg()).child(self.choice(
                        "machine",
                        name,
                        &[],
                        host_width,
                        cx,
                    ))),
            )
            .when(members.len() > 1, |s| {
                let title = self
                    .preferences
                    .scope
                    .filter(|_| self.preferences.checkout_only)
                    .map(|id| self.checkout_name(id))
                    .unwrap_or_else(|| "All checkouts".into());
                let width = (measure(&title, size) + 54.).min(room).min(288.);
                s.child(row().gap(px(6.)).child("in").child(
                    div().text_color(self.fg()).child(self.choice(
                        "checkout",
                        &title,
                        &[],
                        width,
                        cx,
                    )),
                ))
            })
    }
}

impl Workspace {
    pub(super) fn settings_input(
        &mut self,
        key: &'static str,
        placeholder: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        if let Some(field) = self.preferences.inputs.get(key) {
            return field.clone();
        }
        let existing = self.preference(key, "").to_string();
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(existing)
                .placeholder(placeholder)
        });
        cx.subscribe(&input, |_, _, _: &InputEvent, cx| cx.notify())
            .detach();
        self.preferences.inputs.insert(key, input.clone());
        input
    }
}
