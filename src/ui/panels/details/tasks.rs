use super::*;
use chrono::{DateTime, Local, NaiveTime};

pub(in crate::ui) fn schedule_label(schedule: &Schedule, clock_24: bool) -> String {
    let clock = if clock_24 { "%H:%M" } else { "%-I:%M %p" };
    match schedule {
        Schedule::Once { run_at } => {
            let when = DateTime::parse_from_rfc3339(run_at)
                .map(|dt| {
                    dt.with_timezone(&Local)
                        .format(&format!("%b %-d, %Y, {clock}"))
                        .to_string()
                })
                .unwrap_or_else(|_| run_at.clone());
            format!("Once, {when}")
        }
        Schedule::Interval { every_ms } => {
            if every_ms.is_multiple_of(60_000) {
                format!("Every {} min", every_ms / 60_000)
            } else {
                format!("Every {} sec", every_ms.saturating_add(500) / 1000)
            }
        }
        Schedule::FixedTime {
            time_of_day,
            weekdays,
        } => {
            let days = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"]
                .into_iter()
                .enumerate()
                .filter_map(|(i, day)| weekdays.contains(&(i as u32)).then_some(day))
                .collect::<Vec<_>>();
            let frequency = match days.as_slice() {
                [] | [_, _, _, _, _, _, _] => "Daily".into(),
                ["Mon", "Tue", "Wed", "Thu", "Fri"] => "Weekdays".into(),
                _ => days.join(", "),
            };
            let time = NaiveTime::parse_from_str(time_of_day, "%H:%M")
                .map(|v| v.format(clock).to_string())
                .unwrap_or_else(|_| time_of_day.clone());
            format!("{frequency} at {time}")
        }
    }
}

pub(in crate::ui) fn next_run_label(at: i64, now: i64) -> String {
    let seconds = at.saturating_sub(now);
    if seconds <= 0 {
        return "now".into();
    }
    let minutes = (seconds as u64).div_ceil(60);
    let hours = (minutes + 30) / 60;
    match minutes {
        0 | 1 => "in under a minute".into(),
        2..60 => format!("in {minutes}m"),
        _ if hours < 24 => format!("in {hours}h"),
        _ => format!("in {}d", (hours + 12) / 24),
    }
}

impl Workspace {
    fn task_heading(&self, label: &'static str) -> Div {
        row()
            .flex_none()
            .h(px(32.))
            .px(px(10.))
            .mb(px(4.))
            .gap(px(8.))
            .text_size(px(11.))
            .line_height(px(16.))
            .font_weight(weight())
            .text_color(self.dim())
            .child(label)
            .child(spacer())
    }

    pub(super) fn agent_tasks_row(&self, cx: &Context<Self>) -> Option<Div> {
        use AgentTaskStatus::{Completed, InProgress, Pending};
        let steps = &self.current()?.agent_tasks;
        if !self.detail_enabled("tasks") || steps.is_empty() {
            return None;
        }
        let expanded = self.panel_state.details.tasks_expanded;
        let done = steps.iter().filter(|s| s.status == Completed).count();
        let current = steps
            .iter()
            .position(|s| s.status == InProgress)
            .or_else(|| steps.iter().position(|s| s.status == Pending));
        let count_color = if done < steps.len() {
            self.dim()
        } else if self.state.options.light {
            rgb(0x007a55)
        } else {
            rgb(0x00d492)
        };
        let title = format!(
            "{} tasks, {done} of {} completed",
            if expanded { "Collapse" } else { "Expand" },
            steps.len()
        );
        let header = self.task_heading("Tasks").child(
            row()
                .id("toggle-agent-tasks")
                .relative()
                .when(
                    self.panel_state.details.keyboard.highlighted(Stop::Tasks),
                    |s| s.child(self.detail_ring(0., false)),
                )
                .aria_label(title)
                .cursor_pointer()
                .h(px(20.))
                .px(px(4.))
                .gap(px(4.))
                .rounded(px(5.))
                .hover(|s| s.bg(self.over()))
                .child(
                    div()
                        .text_color(count_color)
                        .child(format!("{done}/{}", steps.len())),
                )
                .child(
                    icon(if expanded {
                        "chevron-down"
                    } else {
                        "chevron-right"
                    })
                    .size(px(12.))
                    .text_color(self.dim()),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.panel_state.details.tasks_expanded = !expanded;
                    cx.notify();
                })),
        );
        let mut list = col()
            .id("agent-tasks")
            .max_h(px(192.))
            .overflow_y_scroll()
            .text_size(px(12.))
            .line_height(px(16.))
            .font_weight(FontWeight::NORMAL);
        if !expanded && current.is_none() {
            list = list.child(
                div()
                    .px(px(10.))
                    .py(px(4.))
                    .text_color(self.dim().opacity(0.6))
                    .child("All done"),
            );
        }
        for (i, task) in steps.iter().enumerate() {
            if !expanded && Some(i) != current {
                continue;
            }
            let (glyph, status, tint, color) = match task.status {
                Completed => ("check", "Completed", rgb(0x00bc7d), self.dim().opacity(0.6)),
                InProgress => (
                    "circle-dot",
                    "Running",
                    self.scheme_color("accent", rgb(0x3265f5)),
                    self.fg().opacity(0.9),
                ),
                Pending => ("circle", "Pending", self.dim().opacity(0.4), self.dim()),
            };
            list = list.child(
                row()
                    .id(("agent-step", i))
                    .aria_label(format!("{status}: {}", task.step))
                    .flex_none()
                    .items_start()
                    .gap(px(8.))
                    .px(px(10.))
                    .py(px(4.))
                    .child(icon(glyph).mt(px(1.)).size(px(14.)).text_color(tint))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .whitespace_normal()
                            .text_color(color)
                            .child(task.step.clone()),
                    ),
            );
        }
        Some(col().flex_none().child(header).child(list))
    }

    pub(super) fn automations_row(&self, cx: &Context<Self>) -> Option<Div> {
        let thread = self.current()?;
        if !self.detail_enabled("automations") || thread.tasks.is_empty() {
            return None;
        }
        let header = self.task_heading("Automations").child(
            row()
                .id("manage-scheduled-tasks")
                .relative()
                .when(
                    self.panel_state
                        .details
                        .keyboard
                        .highlighted(Stop::ManageAutomations),
                    |s| s.child(self.detail_ring(0., false)),
                )
                .aria_label("Manage scheduled tasks")
                .size(px(24.))
                .rounded(px(6.))
                .justify_center()
                .cursor_pointer()
                .hover(|s| s.bg(self.over()))
                .child(icon("settings-2").size(px(14.)).text_color(self.dim()))
                .tooltip(|window, cx| Tooltip::new("Manage scheduled tasks").build(window, cx))
                .on_click(cx.listener(|this, _, window, cx| {
                    cx.stop_propagation();
                    this.detail_action(Act::Settings("Scheduled tasks"), window, cx);
                })),
        );
        let mut list = col()
            .id("thread-automations")
            .max_h(px(216.))
            .overflow_y_scroll();
        let clock_24 = self.uses_24_hour_clock();
        let now = now();
        let thread_id = thread.id;
        for task in &thread.tasks {
            let id = task.id;
            let enabled = task.next.is_some();
            let active = thread.active_turn == Some(task.prompt.id);
            let expired = !enabled
                && matches!(task.schedule, Schedule::Once { .. })
                && matches!(task.schedule.after(now), Ok(None));
            let can_toggle = !self.disconnected && !expired;
            let title = task.label().chars().take(160).collect::<String>();
            let schedule = schedule_label(&task.schedule, clock_24);
            let timing = match task.next {
                Some(at) => format!("{schedule} · next {}", next_run_label(at, now)),
                None if expired && task.last.is_some() && task.error.is_none() => schedule,
                None => format!("{schedule} · paused"),
            };
            let mut info = format!("{title}\n{timing}");
            if let Some(error) = &task.error {
                info.push_str(&format!("\n{error}"));
            }
            let dot = if active {
                rgb(0x00a6f4)
            } else if task.error.is_some() || task.last_success == Some(false) {
                rgb(0xff5353)
            } else if task.last_success == Some(true) {
                rgb(0x00bc7d)
            } else {
                self.dim().opacity(0.4)
            };
            let toggle = if self.disconnected {
                "Disconnected"
            } else if expired {
                "Scheduled time has passed"
            } else if enabled {
                "Pause"
            } else {
                "Resume"
            };
            let unavailable = if self.disconnected {
                Some("Disconnected")
            } else if thread.section == Section::Archived {
                Some("Unarchive this thread first")
            } else if active {
                Some("Running")
            } else if thread.has_live_provider() || !thread.queue.is_empty() {
                Some("Finish the current turn and queue first")
            } else {
                None
            };
            let can_run = unavailable.is_none();
            let run_tip = unavailable.unwrap_or("Run now");
            list = list.child(
                row()
                    .flex_none()
                    .gap(px(10.))
                    .px(px(10.))
                    .py(px(6.))
                    .child(
                        row()
                            .relative()
                            .size(px(16.))
                            .flex_none()
                            .child(icon("calendar-clock").text_color(self.dim()))
                            .child(
                                div()
                                    .absolute()
                                    .right(px(-4.))
                                    .top(px(-4.))
                                    .size(px(6.))
                                    .rounded_full()
                                    .bg(dot),
                            ),
                    )
                    .child(
                        col()
                            .id(format!("automation-{id}"))
                            .min_w_0()
                            .flex_1()
                            .child(
                                div()
                                    .text_size(px(14.))
                                    .line_height(px(20.))
                                    .font_weight(weight())
                                    .truncate()
                                    .child(title.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .line_height(px(16.))
                                    .font_weight(FontWeight::NORMAL)
                                    .text_color(self.dim())
                                    .truncate()
                                    .child(timing),
                            )
                            .tooltip(move |window, cx| {
                                Tooltip::new(info.clone()).build(window, cx)
                            }),
                    )
                    .child(
                        row()
                            .id(format!("run-automation-{id}"))
                            .relative()
                            .when(
                                self.panel_state
                                    .details
                                    .keyboard
                                    .highlighted(Stop::RunAutomation(id)),
                                |s| s.child(self.detail_ring(0., false)),
                            )
                            .aria_label(format!("Run {title} now"))
                            .size(px(24.))
                            .flex_none()
                            .justify_center()
                            .rounded(px(6.))
                            .when(!can_run, |s| s.opacity(0.5))
                            .when(can_run, |s| {
                                s.cursor_pointer().hover(|s| s.bg(self.over())).on_click(
                                    cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.request(Request::Task(thread_id, TaskAction::Run(id)));
                                        cx.notify();
                                    }),
                                )
                            })
                            .child(icon("play").size(px(14.)).text_color(self.dim()))
                            .tooltip(move |window, cx| Tooltip::new(run_tip).build(window, cx)),
                    )
                    .child(
                        self.toggle_track(enabled)
                            .id(format!("toggle-automation-{id}"))
                            .relative()
                            .when(
                                self.panel_state
                                    .details
                                    .keyboard
                                    .highlighted(Stop::ToggleAutomation(id)),
                                |s| s.child(self.detail_ring(0., false)),
                            )
                            .aria_label(format!("{toggle} {title}"))
                            .when(!can_toggle, |s| s.opacity(0.64))
                            .when(can_toggle, |s| {
                                s.cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.request(Request::Task(
                                            thread_id,
                                            TaskAction::Pause(id, enabled),
                                        ));
                                        cx.notify();
                                    }))
                            })
                            .tooltip(move |window, cx| Tooltip::new(toggle).build(window, cx)),
                    ),
            );
        }
        Some(col().flex_none().child(header).child(list))
    }
}
