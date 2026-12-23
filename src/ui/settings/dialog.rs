use super::*;

// Match SettingsPanels' restore list and its display order. Only these
// preference keys are device defaults. The server also keeps unrelated
// per-project, provider and navigation data in this map.
const DEVICE_SETTINGS: &[(&str, &str, &str)] = &[
    ("nav.", "true", "Navigation entries"),
    ("theme-name", "G3 Code", "Theme"),
    ("scheme", "System", "Follow system"),
    ("theme-light", "", "Theme mix"),
    ("theme-dark", "", "Theme mix"),
    (scale::KEY, "100", "Interface scale"),
    ("appearance-contrast", "100", "Contrast"),
    ("glass-opacity", "80", "Glass opacity"),
    ("shared-panel-width", "false", "Shared panel width"),
    ("diff-colors", "Red & green", "Diff colors"),
    ("chat-width", "Comfortable", "Chat width"),
    ("html-preview-width", "Match chat", "HTML preview width"),
    ("effort-display", "Word", "Effort display"),
    ("math-rendering", "false", "Render math"),
    ("panel-animations", "0", "Panel animations"),
    (
        "environment-identification",
        "None",
        "Environment identification",
    ),
    ("usage-limits-show-used", "false", "Show usage consumed"),
    ("language", "en", "Language"),
    ("time-format", "System default", "Time format"),
    ("notifications", "Off", "Thread notifications"),
    (
        "notifications-only-when-needed",
        "false",
        "Only when a thread needs you",
    ),
    ("toasts", "false", "In-app notifications"),
    ("project-grouping", "true", "Project Grouping"),
    ("project-order", "Last user message", "Project order"),
    ("working", "true", "Working section"),
    ("group", "false", "Boring sidebar (group by project)"),
    ("boring-sidebar-multiline", "false", "Two-line folder rows"),
    ("group-color-background", "false", "Group color background"),
    ("broadcast-mode", "false", "Broadcast mode"),
    ("thread-popout-windows", "false", "Thread pop-out windows"),
    ("auto-settle", "true", "Auto-settle inactive threads"),
    ("settle-days", SETTLE_DAYS, "Auto-settle inactive threads"),
    ("keep-pr", "false", "Keep threads with a PR"),
    ("settle-merged", "true", "Auto-settle merged threads"),
    ("resume-usage", "false", "Resume after usage limits"),
    ("snooze-usage", "false", "Snooze until limits reset"),
    ("snooze-options", "", "Snooze options"),
    ("word-wrap", "true", "Word wrap"),
    ("composer-context", "false", "Composer context"),
    ("separate-fonts", "false", "Separate fonts"),
    ("interface-font", typography::SANS, "Interface font"),
    ("prompt-font", typography::SANS, "Prompt font"),
    ("code-font", typography::MONO, "Code font"),
    ("terminal-font", typography::MONO, "Terminal font"),
    ("interface-size", "16", "Interface font size"),
    ("prompt-size", "14", "Prompt font size"),
    ("code-size", "13", "Code font size"),
    ("terminal-size", "12", "Terminal font size"),
    ("font-smoothing", "false", "Font smoothing"),
    ("chat-font", "14 px", "Chat font size"),
    (sidebar::layout::PREF, "", "Sidebar thread rows"),
    ("details.", "", "Thread details"),
    ("diff-state", "Collapsed", "Default diff file state"),
    ("space", "true", "Diff whitespace changes"),
    ("diff-layout", "Stacked", "Diff layout"),
    (
        "proactive-diff",
        "false",
        "Open subagents, pull requests, and changes panels proactively",
    ),
    ("skills", "true", "Show skills in slash menu"),
    ("rich-text", "true", "Rich text composer"),
    ("composer-collapse", "false", "Collapse composer on scroll"),
    ("send", "Enter", "Send shortcut"),
    (
        "resize-image-attachments",
        "true",
        "Resize image attachments",
    ),
    ("follow-up", "Steer", "Follow-up behavior"),
    (
        "side-chat-view",
        "Side panel",
        "Open subagents and side chats in",
    ),
    (
        "open-threads-at-last-user-message",
        "false",
        "Open threads at your last message",
    ),
    ("activity", "Show all", "Tool calls in chat"),
    (
        "reader-announcements",
        "Status only",
        "Screen reader announcements",
    ),
    ("reader-title", "false", "Screen reader window title"),
    (
        "response-streaming",
        "Show finished paragraphs",
        "Response streaming",
    ),
    ("provider-checks", "true", "Provider update checks"),
    ("background-activity", "Balanced", "Background activity"),
    ("power.", "", "Background activity"),
    ("keep-awake", "true", "Keep awake while agents work"),
    ("workspace", "Current checkout", "New thread mode"),
    (
        "worktree-from-remote",
        "true",
        "New worktrees start from remote",
    ),
    ("project-root", "", "Add project base directory"),
    ("clone-into-host", "false", "Clone into host folders"),
    ("confirm-unpin", "false", "Unpin confirmation"),
    ("confirm-archive", "false", "Archive confirmation"),
    ("confirm-terminal", "true", "Terminal close confirmation"),
    ("confirm-delete", "true", "Delete confirmation"),
    ("quit-shortcut", DEFAULT_QUIT_SHORTCUT, "Quit shortcut"),
    ("thread.title-model", "", "Text generation model"),
    ("title-instructions", "", "Thread title instructions"),
    ("browser-viewport", "Fill panel", "Browser viewport"),
    ("browser-width", "", "Browser viewport"),
    ("browser-height", "", "Browser viewport"),
    ("browser-zoom", "100%", "Browser zoom"),
    ("browser-appearance", "System", "Browser appearance"),
    ("recording-rate", "30 fps", "Browser recording frame rate"),
    (
        "recording-navigation",
        "false",
        "Show key presses in recordings",
    ),
    (
        "recording-mouse",
        "false",
        "Show mouse presses in recordings",
    ),
    ("link-target", "Your default browser", "Open links in"),
    ("engine", "DuckDuckGo", "Search engine"),
    ("search-template", "", "Search engine"),
    ("auto-show-preview", "true", "Auto-show floating preview"),
    (
        "pull-request-links",
        "true",
        "Open pull requests in G3 Code",
    ),
    ("use-devices", "false", "Use devices"),
];

impl Workspace {
    fn restore_device_defaults(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let light = appearance::system_light(w);
        let opt = &mut self.state.options;
        opt.preferences.retain(|key, _| {
            !DEVICE_SETTINGS
                .iter()
                .any(|(name, ..)| key == name || name.ends_with('.') && key.starts_with(name))
        });
        seed_settle_defaults(&mut opt.preferences);
        opt.preferences.insert("scheme".into(), "System".into());
        opt.light = light;
        opt.in_app_notifications = false;
        opt.system_notifications = false;
        opt.hide_skills = false;
        opt.hide_activity = false;
        opt.send_with_modifier = false;
        opt.hide_navigation = false;
        opt.hide_working = false;
        opt.group_by_project = false;
        opt.sort_projects_by_name = false;
        opt.ignore_whitespace = true;
        opt.accessible_diff = false;
        opt.font_size = 0;
        self.preferences.scroll.set_offset(Point::default());
        self.preferences.inputs.clear();
        self.preferences.expanded.clear();
        self.preferences.snooze_rows = None;
        self.save_sidebar_preferences();
        broadcast::refresh(cx);
        self.refresh_sidebar_grouping(cx);
        self.cancel_quit_hint();
        Theme::change(
            if light {
                ThemeMode::Light
            } else {
                ThemeMode::Dark
            },
            Some(w),
            cx,
        );
        #[cfg(target_os = "macos")]
        cx.set_text_rendering_mode(TextRenderingMode::PlatformDefault);
        self.sync_ui_scale(w, cx);
        self.save_device_theme();
        self.save_settings();
    }

    pub(super) fn has_changed_settings(&self) -> bool {
        let opt = &self.state.options;
        let prefs = &opt.preferences;
        for &(key, default, _) in DEVICE_SETTINGS {
            if key == snooze::KEY && !self.snooze_changed() {
                continue;
            }
            let modified = match key {
                "nav." => opt.hide_navigation,
                "scheme" => opt.light && !prefs.contains_key("scheme"),
                "notifications" => opt.system_notifications,
                "toasts" => opt.in_app_notifications,
                "skills" => opt.hide_skills,
                "activity" => opt.hide_activity,
                "send" => opt.send_with_modifier,
                "working" => opt.hide_working,
                "group" => opt.group_by_project,
                "project-order" => opt.sort_projects_by_name,
                "space" => !opt.ignore_whitespace,
                "diff-colors" => opt.accessible_diff,
                "chat-font" => opt.font_size != 0 && opt.font_size != 14,
                _ => false,
            };
            let changed = modified
                || if key == "quit-shortcut" {
                    self.quit_shortcut_mode() != default
                } else if key.ends_with('.') {
                    prefs
                        .range::<str, _>((
                            std::ops::Bound::Included(key),
                            std::ops::Bound::Unbounded,
                        ))
                        .take_while(|(name, _)| name.starts_with(key))
                        .any(|(_, v)| v != default)
                } else {
                    prefs.get(key).is_some_and(|v| v != default)
                };
            if changed {
                return true;
            }
        }
        false
    }

    pub(super) fn changed_settings(&self) -> Vec<&'static str> {
        let opt = &self.state.options;
        let prefs = &opt.preferences;
        let mut labels = Vec::new();
        for &(key, default, label) in DEVICE_SETTINGS {
            if key == snooze::KEY && !self.snooze_changed() {
                continue;
            }
            // Older profiles keep several switches as fields on Options.
            let modified = match key {
                "nav." => opt.hide_navigation,
                "scheme" => opt.light && !prefs.contains_key("scheme"),
                "notifications" => opt.system_notifications,
                "toasts" => opt.in_app_notifications,
                "skills" => opt.hide_skills,
                "activity" => opt.hide_activity,
                "send" => opt.send_with_modifier,
                "working" => opt.hide_working,
                "group" => opt.group_by_project,
                "project-order" => opt.sort_projects_by_name,
                "space" => !opt.ignore_whitespace,
                "diff-colors" => opt.accessible_diff,
                "chat-font" => opt.font_size != 0 && opt.font_size != 14,
                _ => false,
            };
            let changed = modified
                || if key == "quit-shortcut" {
                    self.quit_shortcut_mode() != default
                } else if key.ends_with('.') {
                    prefs
                        .range::<str, _>((
                            std::ops::Bound::Included(key),
                            std::ops::Bound::Unbounded,
                        ))
                        .take_while(|(name, _)| name.starts_with(key))
                        .any(|(_, v)| v != default)
                } else {
                    prefs.get(key).is_some_and(|v| v != default)
                };
            if changed && labels.last() != Some(&label) {
                labels.push(label);
            }
        }
        labels
    }

    pub(super) fn settings_dialog(
        &self,
        dialog: Dialog,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        if matches!(dialog, Dialog::RemoveProject(_)) {
            return self.project_removal_dialog(window, cx);
        }
        if dialog == Dialog::ProjectIcon {
            return self.project_icon_dialog(window, cx);
        }
        if dialog == Dialog::Tracked {
            return self.tracked_dialog(window, cx);
        }
        if dialog == Dialog::Gateway {
            return self.gateway_dialog(window, cx);
        }
        if dialog == Dialog::Quota {
            return self.quota_dialog(window, cx);
        }
        if dialog == Dialog::Generator {
            return self.generator_dialog(window, cx);
        }
        if dialog == Dialog::DeviceHost {
            return self.device_host_dialog(window, cx);
        }
        if dialog == Dialog::Scheduled {
            return self.schedule_dialog(window, cx);
        }
        if dialog == Dialog::Rows {
            return self.rows_dialog(cx);
        }
        if dialog == Dialog::Provider {
            return self.provider_dialog(window, cx);
        }
        if dialog == Dialog::Power {
            return self.power_dialog(cx);
        }
        let update = if let Dialog::ProviderUpdate(all) = dialog {
            Some(all)
        } else {
            None
        };
        let reset = dialog == Dialog::Defaults;
        let destructive = reset || dialog == Dialog::RemoveProvider;
        let sheet = destructive && window.viewport_size().width < px(640.);
        let controls = self
            .preferences
            .confirmation_controls
            .get()
            .filter(|_| destructive);
        let light = self.state.options.light;
        let browser;
        let quota_heading;
        let (heading, description, action) = if let Dialog::ForgetLink(source, id) = dialog {
            let owner = self.map_owner(cx).filter(|o| o.host_id == source);
            let name = owner
                .map_or(&[][..], |o| o.state.links.as_slice())
                .iter()
                .find(|l| l.id == id)
                .map_or("this machine", |link| link.name.as_str());
            let name = broadcast::label(name.to_owned(), cx);
            let from = broadcast::label(
                owner.map_or("the source", Workspace::machine).to_owned(),
                cx,
            );
            quota_heading = format!("Forget {name}?");
            (
                quota_heading.as_str(),
                format!(
                    "Agents on {from} lose access to {name}. If {name} answers, their session ends too."
                ),
                "Confirm",
            )
        } else if let Dialog::RemoveQuota(id) = dialog {
            let label = self
                .state
                .quota_sources
                .iter()
                .find(|s| s.id == id)
                .map(quotas::label)
                .unwrap_or("usage source");
            quota_heading = format!("Remove {label}?");
            (
                quota_heading.as_str(),
                "The saved connection and its credentials are removed from this environment."
                    .into(),
                "Remove",
            )
        } else if let Dialog::RemoveWorktree(id) = dialog {
            let description = self.preferences.cleanup.candidates.iter().find(|item| item.id == id)
                .map(|item| format!("Remove the clean checkout at {}? The branch {} and its commits will be kept. Local edits, untracked files, and ignored files block removal.",item.path.display(), item.branch))
                .unwrap_or_else(|| "This worktree is no longer available.".into());
            ("Remove worktree?", description, "Remove worktree")
        } else if let Dialog::BrowserData(id, remove) = dialog {
            browser = self.profile_confirmation(id, remove);
            (browser.0.as_str(), browser.1, browser.2)
        } else if dialog == Dialog::RemoveProvider {
            let name = self
                .preferences
                .runtime
                .removing
                .as_deref()
                .unwrap_or_default();
            let label = self.preference(&format!("provider-label.{name}"), name);
            quota_heading = format!("Remove the {label} provider instance?");
            (
                quota_heading.as_str(),
                "Its saved settings, including any custom binary path, will be removed.".into(),
                "Confirm",
            )
        } else if let Dialog::ProviderReset(name) = dialog {
            let label = self.preference(&format!("provider-label.{name}"), name);
            quota_heading = format!("Reset the {label} provider to its defaults?");
            (
                quota_heading.as_str(),
                "Its saved settings, including any custom binary path, will be removed.".into(),
                "Confirm",
            )
        } else if let Some(all) = update {
            let commands = self
                .provider_updates(all)
                .iter()
                .map(|name| format!("{name} update"))
                .collect::<Vec<_>>()
                .join(", ");
            (
                "Update providers?",
                format!(
                    "Run {commands} on this computer? The updates will change the installed command-line tools."
                ),
                "Update",
            )
        } else if reset {
            (
                "Restore default settings?",
                self.localized("This will reset: {settings}.").replace(
                    "{settings}",
                    &self
                        .changed_settings()
                        .into_iter()
                        .map(|label| self.localized(label))
                        .collect::<Vec<_>>()
                        .join(", "),
                ),
                "Confirm",
            )
        } else {
            ("G3 Connect","G3 Connect is unavailable in this build. To connect another G3 Code server, open Environments and choose Add environment.".to_owned(),"Open Environments")
        };
        let body = col()
            .id("settings-confirmation")
            .w(px(512.))
            .max_w_full()
            .rounded(px(16.))
            .overflow_hidden()
            .border_1()
            .when(destructive, |s| {
                s.min_h_0()
                    .max_h(window.viewport_size().height - px(if sheet { 48. } else { 32. }))
            })
            .when(sheet, |s| {
                s.w_full()
                    .rounded_none()
                    .border_0()
                    .border_t_1()
                    .text_center()
            })
            .shadow(vec![BoxShadow {
                color: rgba(if light { 0x000000a6 } else { 0x000000e6 }).into(),
                offset: point(px(0.), px(24.)),
                blur_radius: px(if light { 32. } else { 36. }),
                spread_radius: px(if light { -24. } else { -20. }),
                inset: false,
            }])
            .border_color(if light {
                self.edge()
            } else {
                self.settings_line()
            })
            .bg(self.bg())
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                col()
                    .p(px(24.))
                    .when(destructive, |s| s.min_h_0())
                    .when(sheet, |s| s.pb(px(16.)))
                    .gap(px(8.))
                    .child(
                        title(self.localized(heading).to_owned())
                            .text_size(px(20.))
                            .flex_none()
                            .line_height(px(28.)),
                    )
                    .child(
                        div()
                            .text_color(self.dim())
                            .line_height(px(21.))
                            .child(description)
                            .id("confirmation-description")
                            .when(destructive, |s| {
                                s.min_h_0()
                                    .max_h((window.viewport_size().height * 0.6).min(px(384.)))
                                    .overflow_y_scroll()
                            }),
                    ),
            )
            .child(
                row()
                    .border_t_1()
                    .border_color(self.settings_line())
                    .bg(if self.state.options.light {
                        self.scheme_color("surface", rgb(0xf9f9fa))
                    } else {
                        self.scheme_color("surface", rgb(0x080808))
                    })
                    .px(px(24.))
                    .py(px(16.))
                    .justify_end()
                    .gap(px(8.))
                    .when(destructive, |s| s.flex_none())
                    .when(sheet, |s| {
                        s.flex_col_reverse().items_stretch().text_size(px(16.))
                    })
                    .child(
                        self.settings_button("cancel", cx, move |this, w, cx| {
                            this.preferences.dialog = None;
                            if destructive
                                && let Some([trigger, ..]) =
                                    this.preferences.confirmation_controls.get()
                            {
                                trigger.focus(w, cx);
                            }
                        })
                        .when_some(controls, |s, c| {
                            s.track_focus(&c[1])
                                .focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
                        })
                        .px(px(if destructive { 11. } else { 12. }))
                        .h(px(if sheet { 36. } else { 32. }))
                        .child(self.tr("Cancel")),
                    )
                    .child(
                        self.settings_click("confirm", cx, move |this, w, cx| {
                            this.preferences.dialog = None;
                            if let Dialog::ForgetLink(source, id) = dialog {
                                this.request_link(source, api::LinkRequest::Forget(id), cx);
                            } else if let Dialog::RemoveQuota(id) = dialog {
                                this.request(Request::RemoveQuotaSource(id));
                            } else if let Dialog::RemoveWorktree(id) = dialog {
                                this.run_cleanup(Some(id));
                            } else if let Dialog::BrowserData(id, remove) = dialog {
                                this.clear_profile(id, remove, cx);
                            } else if let Dialog::ProviderReset(name) = dialog {
                                this.reset_default_provider(name);
                            } else if dialog == Dialog::RemoveProvider {
                                if let Some(name) = this.preferences.runtime.removing.take() {
                                    let prefs = &mut this.state.options.preferences;
                                    for prefix in [
                                        "provider-label",
                                        "provider-color",
                                        "provider-modified",
                                        "agent",
                                        "usage.show",
                                        "idle-compaction",
                                        "models",
                                    ] {
                                        prefs.remove(&format!("{prefix}.{name}"));
                                    }
                                    let fav_prefix = format!("favorite.{name}.");
                                    prefs.retain(|key, _| !key.starts_with(&fav_prefix));
                                    this.save_settings();
                                    this.request(Request::RemoveAgent(name));
                                }
                                this.focus.focus(w, cx);
                            } else if let Some(all) = update {
                                this.install_provider_updates(all, cx);
                            } else if reset {
                                this.restore_device_defaults(w, cx);
                                this.focus.focus(w, cx);
                            } else {
                                this.act(Act::Settings("Environments"), w, cx);
                            }
                        })
                        .when_some(controls, |s, c| {
                            s.track_focus(&c[2])
                                .focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
                        })
                        .px(px(12.))
                        .h(px(if sheet { 36. } else { 32. }))
                        .bg(
                            if destructive
                                || matches!(
                                    dialog,
                                    Dialog::BrowserData(..)
                                        | Dialog::RemoveWorktree(_)
                                        | Dialog::RemoveQuota(_)
                                        | Dialog::ProviderReset(_)
                                        | Dialog::ForgetLink(..)
                                )
                            {
                                rgb(if light { 0xff2c35 } else { 0xff424a })
                            } else {
                                self.settings_accent()
                            },
                        )
                        .text_color(rgb(0xffffff))
                        .child(self.tr(action)),
                    ),
            );
        col()
            .id("settings-dialog")
            .absolute()
            .inset_0()
            .items_center()
            .justify_center()
            .when(sheet, |s| s.justify_end())
            .occlude()
            .bg(self.dialog_tint(true, 0x000000b0))
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                // Destructive confirmation prompts stay modal on outside clicks.
                if !destructive {
                    this.preferences.dialog = None;
                    cx.notify();
                }
            }))
            .child(body)
    }
}
