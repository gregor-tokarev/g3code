use super::*;
use g3_server::power::{Power, read_power};
use kit::component::tooltip::Tooltip;
use std::{process::Stdio, time::Instant};
use tokio::sync::oneshot;

#[derive(Default)]
pub(in crate::ui::settings) struct Maintenance {
    show_cleanup: bool,
    last_check: Option<Instant>,
    power_check: Option<Instant>,
    power: std::sync::Arc<std::sync::Mutex<Option<(Instant, Power)>>>,
    inhibitor: Option<oneshot::Sender<()>>,
}

const INTERVALS: [(&str, &str, &str, u64, u64); 4] = [
    (
        "provider-interval",
        "Provider health interval",
        "Refresh provider availability, versions, and auth state. Model catalog updates follow Provider update checks.",
        0,
        30,
    ),
    (
        "active-interval",
        "Host power monitor",
        "Poll host power state while clients are active.",
        5,
        5,
    ),
    (
        "idle-interval",
        "Idle host monitor",
        "Poll host power state when no foreground client is active.",
        5,
        30,
    ),
    (
        "git-interval",
        "Git fetch interval",
        "Refresh remote branch status for projects with Automatically pull enabled.",
        0,
        5,
    ),
];
const OVERRIDES: [(&str, &str); 4] = [
    ("lock", "Pause when host is locked"),
    ("host-low", "Pause on host low power"),
    ("client-low", "Pause on client low power"),
    ("battery", "Pause on battery"),
];

// Closing the workspace or releasing the last running turn drops the sender.
// A closed receiver indicates failure. Leave it closed until the next run to
// avoid repeatedly spawning a helper on systems without a power manager.
fn prevent_idle() -> oneshot::Sender<()> {
    let (cancel, released) = oneshot::channel();
    tokio::spawn(async move {
        #[cfg(target_os = "macos")]
        let mut command = {
            let mut c = tokio::process::Command::new("/usr/bin/caffeinate");
            c.args(["-i", "-w", &std::process::id().to_string()]);
            c
        };
        #[cfg(not(target_os = "macos"))]
        let mut command = {
            let mut c = tokio::process::Command::new("/usr/bin/systemd-inhibit");
            c.args([
                "--what=idle",
                "--mode=block",
                "--who=G3 Code",
                "--why=Agents are running",
                "/bin/cat",
            ]);
            c
        };
        let Ok(mut process) = command
            .env_remove("G3_TOKEN")
            .env_remove("G3_READ_TOKEN")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
        else {
            return;
        };
        // wait() closes stdin unless it is taken. Keep the pipe alive for cat,
        // which exits on EOF even if the desktop process crashes.
        let _pipe = process.stdin.take();
        tokio::select! {
            _ = released => {},
            _ = process.wait() => {},
        }
    });
    cancel
}

impl Workspace {
    pub(in crate::ui) fn maintain(&mut self, window: &Window) {
        let local = !self.client.remote && !self.disconnected;
        if local
            && self.pref_on("keep-awake", true)
            && self.state.threads.iter().any(|t| t.has_live_provider())
        {
            self.preferences
                .maintenance
                .inhibitor
                .get_or_insert_with(prevent_idle);
        } else {
            self.preferences.maintenance.inhibitor = None;
        }
        if !local {
            return;
        }
        let active = window.is_visible() && window.is_window_active();
        let interval = self.power_seconds(0);
        if interval == 0
            || (!active && self.preference("background-activity", "Balanced") != "Performance")
        {
            return;
        }
        let elapsed = self
            .preferences
            .maintenance
            .last_check
            .get_or_insert_with(Instant::now)
            .elapsed()
            .as_secs();
        if self.state.providers.iter().any(|p| p.health.checking) {
            return;
        }
        let check_lock = self.power_pause(0);
        let check_low = self.power_pause(1) || self.power_pause(2);
        let check_battery = self.power_pause(3);
        if check_lock || check_low || check_battery {
            // Only probe host power when a provider refresh is actually due (or imminent).
            if elapsed < interval.saturating_sub(2) {
                return;
            }
            let monitor_seconds = self.power_seconds(if active { 1 } else { 2 });
            let maintenance = &mut self.preferences.maintenance;
            let current = maintenance.power.lock().ok().and_then(|p| *p);
            let fresh = current.is_some_and(|(at, _)| at.elapsed().as_secs() < monitor_seconds);
            if !fresh
                && maintenance
                    .power_check
                    .is_none_or(|at| at.elapsed().as_secs() >= monitor_seconds)
            {
                maintenance.power_check = Some(Instant::now());
                let state = maintenance.power.clone();
                tokio::spawn(async move {
                    let power = read_power().await;
                    if let Ok(mut slot) = state.lock() {
                        *slot = Some((Instant::now(), power));
                    }
                });
            }
            let Some((_, power)) = current.filter(|(at, _)| at.elapsed().as_secs() < monitor_seconds)
            else {
                return;
            };
            if (power.locked && check_lock)
                || (power.low && check_low)
                || (power.battery && check_battery)
            {
                return;
            }
        }
        if elapsed >= interval {
            self.preferences.maintenance.last_check = Some(Instant::now());
            self.request(Request::RefreshProviders);
        }
    }

    pub(in crate::ui::settings) fn power_seconds(&self, i: usize) -> u64 {
        if i == 3 {
            return self.state.options.auto_pull_seconds();
        }
        let preset = match self.preference("background-activity", "Balanced") {
            "Battery saver" => [900, 60, 600],
            "Performance" => [60, 30, 120],
            _ => [300, 30, 300],
        };
        self.preference(&format!("power.{}", INTERVALS[i].0), "")
            .parse::<u64>()
            .unwrap_or(preset[i])
            .clamp(INTERVALS[i].3, 86400)
    }

    fn power_pause(&self, i: usize) -> bool {
        let profile = self.preference("background-activity", "Balanced");
        self.pref_on(
            &format!("power.{}", OVERRIDES[i].0),
            match i {
                0 => true,
                3 => profile == "Battery saver",
                _ => profile != "Performance",
            },
        )
    }

    pub(in crate::ui::settings) fn power_dialog(&self, cx: &Context<Self>) -> Stateful<Div> {
        let profile = self.preference("background-activity", "Balanced");
        let mut rows = vec![self.settings_row(
            "Shared policy",
            "Controls whether background work may run after a subscribed interval fires.",
            self.choice(
                "power-profile",
                profile,
                &["Balanced", "Performance", "Battery saver"],
                160.,
                cx,
            ),
        )];
        for i in [3, 0, 1, 2] {
            let (key, label, info, min, step) = INTERVALS[i];
            let seconds = self.power_seconds(i);
            let button = |up: bool| {
                self.settings_click(format!("power-{key}-{up}"), cx, move |this, _, _| {
                    let value = if up {
                        (seconds + step).min(86400)
                    } else {
                        seconds.saturating_sub(step).max(min)
                    };
                    this.state
                        .options
                        .preferences
                        .insert(format!("power.{key}"), value.to_string());
                    this.save_settings();
                })
                .aria_label(format!(
                    "{} {label}",
                    if up { "Increase" } else { "Decrease" }
                ))
                .size(px(26.))
                .child(icon(if up { "plus" } else { "minus" }).size(px(12.)))
            };
            rows.push(
                self.settings_row(
                    label,
                    info,
                    row()
                        .flex_none()
                        .gap(px(8.))
                        .child(
                            row()
                                .rounded(px(8.))
                                .border_1()
                                .border_color(self.edge())
                                .child(button(false))
                                .child(div().w(px(46.)).text_center().child(seconds.to_string()))
                                .child(button(true)),
                        )
                        .child(small().text_color(self.dim()).child("seconds")),
                ),
            );
        }
        for pair in [0, 2] {
            rows.push(row().w_full().children([pair, pair + 1].map(|i| {
                let (key, label) = OVERRIDES[i];
                let on = self.power_pause(i);
                self.settings_click(key, cx, move |this, _, _| {
                    this.state
                        .options
                        .preferences
                        .insert(format!("power.{key}"), (!on).to_string());
                    this.save_settings();
                })
                .flex_1()
                .h(px(46.))
                .px(px(12.))
                .when(i % 2 == 1, |s| s.border_l_1().border_color(self.settings_line()))
                .justify_between()
                .child(label)
                .child(self.toggle_track(on))
            })));
        }
        let frame = col()
            .id("power-dialog")
            .w(px(576.))
            .max_w_full()
            .max_h_full()
            .overflow_y_scroll()
            .rounded(px(16.))
            .border_1()
            .border_color(self.settings_line())
            .bg(self.bg())
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                col()
                    .p(px(24.))
                    .gap(px(12.))
                    .flex_none()
                    .child(title("Background Activity").text_size(px(20.)))
                    .child(div().text_color(self.dim()).child(
                        "Tune the shared power policy and the background intervals that feed it.",
                    ))
                    .child(self.group(rows)),
            )
            .child(
                row()
                    .px(px(24.))
                    .py(px(16.))
                    .border_t_1()
                    .border_color(self.settings_line())
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        self.settings_button("power-reset", cx, |this, w, cx| {
                            this.apply_setting("background-activity", "Balanced", w, cx)
                        })
                        .child("Reset all"),
                    )
                    .child(
                        self.settings_button("power-done", cx, |this, _, _| {
                            this.preferences.dialog = None
                        })
                        .bg(self.settings_accent())
                        .text_color(rgb(0xffffff))
                        .child("Done"),
                    ),
            );
        col()
            .id("power-overlay")
            .absolute()
            .inset_0()
            .occlude()
            .p(px(16.))
            .items_center()
            .justify_center()
            .bg(self.dialog_tint(true, 0x000000b0))
            .on_click(cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                this.preferences.dialog = None;
                this.preferences.picker = None;
                cx.notify();
            }))
            .child(frame)
    }

    fn cleanup_report(&self, cx: &Context<Self>) -> Div {
        let open = self.preferences.maintenance.show_cleanup;
        let sample = self.resources.sample.as_ref();
        let (summary, detail) = match sample.and_then(|s| s.cleanup) {
            Some(report) => {
                let time = chrono::DateTime::from_timestamp(report.finished, 0)
                    .map(|t| {
                        t.with_timezone(&chrono::Local)
                            .format("%b %-d, %H:%M")
                            .to_string()
                    })
                    .unwrap_or_default();
                (
                    format!(
                        "{} removed, {} incomplete",
                        report.removed, report.incomplete
                    ),
                    format!(
                        "Worktree cleanup on {} · {time}. Incomplete checks include protected worktrees and errors.",
                        self.machine()
                    ),
                )
            }
            None if sample.is_some_and(|s| s.processes.is_some()) => (
                "No runs this session".to_owned(),
                format!(
                    "No automatic worktree cleanup has run on {} since the server started.",
                    self.machine()
                ),
            ),
            None => (
                "History unavailable".to_owned(),
                "This server hasn't reported cleanup activity.".to_owned(),
            ),
        };
        self.settings_card()
            .child(
                self.settings_click("last-cleanup", cx, move |this, _, _| {
                    this.preferences.maintenance.show_cleanup = !open;
                })
                .tab_index(0)
                .focus_visible(|s| s.shadow(self.inset_focus_ring(0.)))
                .aria_label("Last run")
                .h(px(44.))
                .px(self.settings_inset())
                .gap(px(8.))
                .justify_start()
                .child(icon(if open {
                    "chevron-down"
                } else {
                    "chevron-right"
                }))
                .child("Last run")
                .child(
                    small()
                        .font_weight(FontWeight::NORMAL)
                        .text_color(self.dim())
                        .truncate()
                        .child(summary),
                ),
            )
            .when(open, |s| {
                s.child(
                    small()
                        .border_t_1()
                        .border_color(self.settings_line())
                        .px(self.settings_inset())
                        .py(px(10.))
                        .text_color(self.dim())
                        .child(detail),
                )
            })
    }

    pub(in crate::ui::settings) fn maintenance_preferences(&self, cx: &Context<Self>) -> Vec<Div> {
        let disabled = |id: &'static str, reason: &'static str| {
            self.toggle_track(false)
                .id(id)
                .opacity(0.65)
                .tooltip(move |w, cx| Tooltip::new(reason).build(w, cx))
        };
        let checks = "Check installed provider CLIs for newer available versions and refresh the local model catalog. When off, new models may not appear.";
        let running = self.preferences.maintenance.inhibitor.as_ref();
        let awake = if running.is_some_and(oneshot::Sender::is_closed) {
            "The computer could not be kept awake. Check your system power settings, then turn this off and on to retry."
        } else {
            "Prevent idle sleep during local agent work, including background commands. A development server can keep the computer awake until you stop it. Closing a laptop lid still puts it to sleep."
        };
        let remote = "This setting is only available on an embedded local server.";
        let profile = self.preference("background-activity", "Balanced");
        let custom = self
            .state
            .options
            .preferences
            .keys()
            .any(|key| key.starts_with("power."));
        let custom_label = format!("Uses custom intervals. Shared policy: {profile}.");
        let policy = match profile {
            _ if custom => custom_label.as_str(),
            "Performance" => "Allows provider checks while the application is in the background.",
            "Battery saver" => {
                "Also pauses background probes when the host or client is on battery."
            }
            _ => "Pauses probes for idle clients, locked hosts, or low power mode.",
        };
        let reset = |key: &'static str, label: &'static str, value: &'static str| {
            self.settings_click(format!("reset-{key}"), cx, move |this, win, cx| {
                this.apply_setting(key, value, win, cx);
                this.maintain(win);
            })
            .size(px(20.))
            .aria_label(format!("Reset {label} to default"))
            .tooltip(move |w, cx| Tooltip::new(format!("Reset {label} to default")).build(w, cx))
            .child(icon("undo-2").size(px(12.)))
        };
        let switch = |key: &'static str, label: &'static str, detail: &'static str, default| {
            if self.client.remote {
                return self.settings_row(label, detail, disabled(key, remote));
            }
            let on = self.pref_on(key, default);
            let control = self
                .settings_click(key, cx, move |this, win, cx| {
                    this.apply_setting(key, if on { "false" } else { "true" }, win, cx);
                    this.maintain(win);
                })
                .aria_label(label)
                .h(px(18.))
                .rounded_full()
                .child(self.toggle_track(on));
            self.settings_row_with_reset(
                label,
                detail,
                control,
                (default != on).then(|| reset(key, label, if default { "true" } else { "false" })),
            )
        };
        let profile_selector = if self.client.remote {
            row()
                .w(px(160.))
                .h(px(28.))
                .px(px(9.))
                .border_1()
                .rounded(px(8.))
                .border_color(self.edge())
                .bg(self.surface())
                .text_color(self.dim())
                .child(profile.to_string())
                .child(spacer())
                .child(icon("chevron-down").size(px(12.)))
        } else {
            let selector = self.choice(
                "background-activity",
                if custom { "Advanced" } else { profile },
                &["Balanced", "Performance", "Battery saver", "Advanced"],
                160.,
                cx,
            );
            if custom {
                row()
                    .flex_none()
                    .gap(px(8.))
                    .child(selector)
                    .child(
                        self.settings_button("power-advanced", cx, |this, _, _| {
                            this.preferences.picker = None;
                            this.preferences.dialog = Some(Dialog::Power);
                        })
                        .aria_label("Configure advanced background activity")
                        .size(px(if self.preferences.phone { 32. } else { 28. }))
                        .px(px(0.))
                        .justify_center()
                        .tooltip(|w, cx| {
                            Tooltip::new("Configure background activity").build(w, cx)
                        })
                        .child(icon("settings").size(px(14.))),
                    )
            } else {
                selector
            }
        };
        let info = row()
            .id("power-tip")
            .justify_center()
            .size(px(16.))
            .child(icon("info").size(px(14.)))
            .tooltip(|w, cx| {
                Tooltip::new(
                    "This shared policy gates background provider checks after their intervals elapse. Scheduled tasks run independently.",
                )
                .build(w, cx)
            });
        let tools = row()
            .id("power-policy")
            .gap(px(4.))
            .text_color(self.dim())
            .child(info)
            .when(
                !self.client.remote && (custom || profile != "Balanced"),
                |s| {
                    s.child(reset(
                        "background-activity",
                        "background activity",
                        "Balanced",
                    ))
                },
            );
        let background = self.settings_row_with_reset(
            "Background activity",
            if self.client.remote { remote } else { policy },
            profile_selector,
            Some(tools),
        );
        let retention = |id, label: &'static str, detail: &'static str, reason| {
            self.settings_row(
                label,
                detail,
                row()
                    .gap(px(12.))
                    .child(small().text_color(self.dim()).child("Off"))
                    .child(disabled(id, reason)),
            )
        };
        let disabled_cleanup = row()
            .id("delete-now")
            .h(px(28.))
            .px(px(9.))
            .rounded(px(8.))
            .border_1()
            .border_color(self.edge())
            .bg(self.surface())
            .text_color(self.dim())
            .opacity(0.6)
            .font_weight(weight())
            .tooltip(|w, cx| {
                Tooltip::new("There are no browser captures or rotated logs to delete.")
                    .build(w, cx)
            })
            .child("Delete now");
        let updates = vec![
            switch("provider-checks", "Provider update checks", checks, true),
            self.settings_row(
                "Continue threads after restarts",
                "Automatically resume interrupted threads after an update, crash, or machine restart on the selected environments.",
                disabled("resume-interrupted", "This server keeps the conversation history. Resume an interrupted thread by sending another message."),
            ),
        ];
        let artifacts = vec![
            retention(
                "browser-retention",
                "Delete old browser artifacts",
                "Delete saved browser captures after this many days. Older capture links will no longer open.",
                "The external browser manages its own captures.",
            ),
            retention(
                "log-retention",
                "Delete old rotated logs",
                "Delete inactive rotated log files after this many days. Current logs are kept.",
                "This server does not create rotated logs.",
            ),
        ];
        let diagnostics = self
            .settings_button("diagnostics", cx, |this, w, cx| {
                this.act(Act::Settings("Diagnostics"), w, cx)
            })
            .child("View diagnostics");
        let diagnostics_row = self.settings_row(
            "Diagnostics",
            "Inspect processes, resource use, and providers on this environment.",
            diagnostics,
        );
        vec![
            self.scope_row(false, cx),
            self.section("Updates", updates),
            self.section(
                "Background activity",
                vec![
                    background,
                    switch("keep-awake", "Keep awake while agents work", awake, true),
                ],
            ),
            self.section("Artifacts and logs", artifacts),
            col()
                .flex_none()
                .gap(px(4.))
                .child(self.section(
                    "Cleanup",
                    vec![self.settings_row(
                        "Delete now",
                        "Turn on a cleanup rule to use this.",
                        disabled_cleanup,
                    )],
                ))
                .child(self.cleanup_report(cx)),
            self.section("Diagnostics", vec![diagnostics_row]),
            self.worktree_review(cx),
        ]
    }
}
