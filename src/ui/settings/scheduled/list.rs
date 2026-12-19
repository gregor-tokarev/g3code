use super::*;

impl Workspace {
    fn schedule_actions(
        &self,
        thread: Id,
        task: &ScheduledTask,
        busy: bool,
        cx: &Context<Self>,
    ) -> Div {
        let key = task.id;
        let side = px(if self.preferences.phone { 32. } else { 28. });
        let mut trigger = div().relative().flex_none().child(
            self.settings_click(format!("task-menu-{key}"), cx, move |this, _, _| {
                this.preferences.task_menu = Some((key, false))
            })
            .when(
                self.preferences.task_menu.is_some_and(|(id, _)| id == key),
                |s| {
                    s.bg(self.scheme_color(
                        "over",
                        rgb(if self.state.options.light {
                            0xf4f4f5
                        } else {
                            0x111111
                        }),
                    ))
                },
            )
            .aria_label(format!("Actions for {}", task.label()))
            .size(side)
            .child(icon("ellipsis")),
        );
        if let Some((id, confirm)) = self.preferences.task_menu
            && key == id
        {
            let mut menu = col()
                .id("task-options")
                .w(px(if confirm { 288. } else { 160. }))
                .p(px(4.))
                .shadow_lg()
                .border_1()
                .border_color(self.edge())
                .rounded(px(10.))
                .bg(self.surface())
                .occlude()
                .on_click(|_, _, cx| cx.stop_propagation())
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    this.preferences.task_menu = None;
                    cx.notify();
                }));
            if confirm {
                menu = menu
                    .child(
                        col()
                            .p(px(10.))
                            .gap(px(6.))
                            .child(
                                div()
                                    .font_weight(weight())
                                    .whitespace_normal()
                                    .child(format!("Delete “{}”?", task.label())),
                            )
                            .child(
                                small()
                                    .text_color(self.dim())
                                    .child("This cannot be undone."),
                            ),
                    )
                    .child(
                        row()
                            .justify_end()
                            .gap(px(8.))
                            .p(px(4.))
                            .child(
                                self.settings_button("keep-task", cx, |this, _, _| {
                                    this.preferences.task_menu = None
                                })
                                .child("Cancel"),
                            )
                            .child(
                                self.settings_button("confirm-task", cx, move |this, _, _| {
                                    this.preferences.task_menu = None;
                                    this.request(Request::Task(thread, TaskAction::Remove(key)));
                                })
                                .bg(rgb(0xe13641))
                                .text_color(rgb(0xffffff))
                                .child("Delete"),
                            ),
                    );
            } else {
                menu = menu
                    .child(
                        self.settings_click("edit-task", cx, move |this, w, cx| {
                            this.edit_task(Some((thread, key)), w, cx)
                        })
                        .h(side)
                        .when(self.preferences.phone, |s| s.text_size(px(16.)))
                        .justify_start()
                        .px(px(8.))
                        .child(icon("pencil").size(px(14.)))
                        .child("Edit"),
                    )
                    .child(
                        self.settings_click("run-task", cx, move |this, _, _| {
                            if !busy {
                                this.preferences.task_menu = None;
                                this.request(Request::Task(thread, TaskAction::Run(key)));
                            }
                        })
                        .when(busy, |s| s.opacity(0.5).cursor_default())
                        .h(side)
                        .when(self.preferences.phone, |s| s.text_size(px(16.)))
                        .justify_start()
                        .px(px(8.))
                        .child(icon("play").size(px(14.)))
                        .child("Run now"),
                    )
                    .child(div().mx(px(8.)).my(px(4.)).h(px(1.)).bg(self.edge()))
                    .child(
                        self.settings_click("delete-task", cx, move |this, _, _| {
                            this.preferences.task_menu = Some((key, true))
                        })
                        .h(side)
                        .when(self.preferences.phone, |s| s.text_size(px(16.)))
                        .justify_start()
                        .px(px(8.))
                        .child(icon("trash").size(px(14.)))
                        .child("Delete"),
                    );
            }
            trigger = trigger.child(
                deferred(
                    div().absolute().left_0().top_0().child(
                        anchored()
                            .anchor(Anchor::TopRight)
                            .position_mode(AnchoredPositionMode::Local)
                            .attach(
                                Bounds::new(Point::default(), size(side, side)),
                                Anchor::BottomRight,
                            )
                            .offset(point(px(0.), px(4.)))
                            .snap_to_window_with_margin(px(8.))
                            .child(menu),
                    ),
                )
                .priority(5),
            );
        }
        trigger
    }

    pub(in crate::ui::settings) fn scheduled_preferences(&self, cx: &Context<Self>) -> Vec<Div> {
        let mut rows = Vec::new();
        for t in self.scoped_threads() {
            for task in &t.tasks {
                let key = task.id;
                let id = t.id;
                let enabled = task.next.is_some();
                let expired = !enabled && matches!(task.schedule.after(now()), Ok(None));
                let running = Some(task.prompt.id) == t.active_turn;
                let busy = t.running || !t.queue.is_empty() || t.section == Section::Archived;
                let timing = panels::schedule_label(
                    &task.schedule,
                    self.preference("time-format", "System default") == "24-hour",
                );
                let timing = if matches!(task.schedule, Schedule::FixedTime { .. }) {
                    format!("{timing} {}", self.task_time_zone())
                } else {
                    timing
                };
                let status = match task.next {
                    Some(at) => format!("Next run {}", panels::next_run_label(at, now())),
                    None if expired => "Not scheduled".to_owned(),
                    None => "Paused".to_owned(),
                };
                let badge = if running {
                    Some("Running")
                } else {
                    task.last_success
                        .map(|success| if success { "Succeeded" } else { "Failed" })
                };
                let meta = row()
                    .text_size(px(12.))
                    .line_height(px(16.))
                    .text_color(self.dim())
                    .gap(px(8.))
                    .flex_wrap()
                    .child(
                        div()
                            .min_w_0()
                            .max_w_full()
                            .child(format!("{timing} · {status}")),
                    )
                    .when_some(badge, |s, b| {
                        s.child(div().rounded(px(5.)).px(px(5.)).bg(self.over()).child(b))
                    })
                    .when(
                        !t.unsent && (task.mode != TaskMode::NewThread || task.last.is_some()),
                        |s| {
                            s.child(
                                self.settings_click(
                                    format!("show-{key}"),
                                    cx,
                                    move |this, w, cx| this.act(Act::Open(id), w, cx),
                                )
                                .h(px(18.))
                                .max_w(px(220.))
                                .underline()
                                .child(div().truncate().child(t.title.clone())),
                            )
                        },
                    );
                rows.push(
                    self.setting_layout()
                        .gap(px(12.))
                        .child(
                            col()
                                .min_w_0()
                                .when_else(self.preferences.stacked, |s| s.w_full(), |s| s.flex_1())
                                .gap(px(4.))
                                .child(div().font_weight(weight()).truncate().child(task.label()))
                                .child(
                                    div()
                                        .text_color(self.dim())
                                        .text_size(px(12.))
                                        .line_height(px(20.))
                                        .line_clamp(2)
                                        .text_ellipsis()
                                        .child(api::prompt_label(&task.prompt.text)),
                                )
                                .child(meta)
                                .when_some(task.error.as_ref(), |s, err| {
                                    s.child(small().text_color(rgb(0xff6467)).child(err.clone()))
                                }),
                        )
                        .child(
                            row()
                                .gap(px(8.))
                                .child(
                                    self.toggle_track(enabled)
                                        .id(format!("enabled-{key}"))
                                        .aria_label(format!("Enable {}", task.label()))
                                        .when(expired, |s| s.opacity(0.5))
                                        .when(!expired, |s| {
                                            s.cursor_pointer().on_click(cx.listener(
                                                move |this, _, _, cx| {
                                                    this.request(Request::Task(
                                                        id,
                                                        TaskAction::Pause(key, enabled),
                                                    ));
                                                    cx.notify();
                                                },
                                            ))
                                        }),
                                )
                                .child(self.schedule_actions(id, task, busy, cx)),
                        ),
                );
            }
        }
        let any_tasks = self.state.threads.iter().any(|t| !t.tasks.is_empty());
        let head = self
            .settings_heading("Scheduled tasks")
            .child(spacer())
            .child(
                self.settings_click("new-task", cx, |this, w, cx| this.edit_task(None, w, cx))
                    .track_focus(
                        self.preferences
                            .new_task
                            .get_or_init(|| cx.focus_handle().tab_stop(true)),
                    )
                    .focus_visible(|s| s.border_1().border_color(self.settings_accent()))
                    .h(px(if self.preferences.phone { 24. } else { 20. }))
                    .rounded(px(5.))
                    .px(px(6.))
                    .gap(px(4.))
                    .text_size(px(if self.preferences.phone { 14. } else { 12. }))
                    .text_color(self.dim())
                    .child(icon("plus").size(px(12.)))
                    .child("New task"),
            );
        if rows.is_empty() && !any_tasks {
            let templates: [(
                &'static str,
                &'static str,
                &'static str,
                &'static str,
                &'static str,
                Timing,
                &'static str,
                [bool; 7],
                &'static str,
            ); 3] = [
                (
                    "tpl-deps",
                    "package",
                    "Daily at 02:00",
                    "Nightly dependency check",
                    "Update outdated dependencies and open a PR if tests pass.",
                    Timing::Fixed,
                    "02:00",
                    [true; 7],
                    "15",
                ),
                (
                    "tpl-triage",
                    "inbox",
                    "Weekdays at 09:30",
                    "Triage new issues",
                    "Label and summarize issues opened since yesterday.",
                    Timing::Fixed,
                    "09:30",
                    [false, true, true, true, true, true, false],
                    "15",
                ),
                (
                    "tpl-flaky",
                    "flask-conical",
                    "Every 6 hours",
                    "Watch flaky tests",
                    "Rerun the flaky suite and report tests that failed twice.",
                    Timing::Interval,
                    "09:00",
                    [false, true, true, true, true, true, false],
                    "360",
                ),
            ];
            let hero = col()
                .flex_none()
                .w_full()
                .items_center()
                .px(px(24.))
                .py(px(40.))
                .gap(px(12.))
                .rounded(px(12.))
                .border_1()
                .border_color(self.settings_line())
                .bg(self.surface())
                .child(
                    row()
                        .size(px(44.))
                        .justify_center()
                        .rounded(px(12.))
                        .border_1()
                        .border_color(self.settings_line())
                        .bg(self.bg())
                        .child(icon("calendar-clock").size(px(20.)).text_color(self.fg())),
                )
                .child(
                    col()
                        .items_center()
                        .max_w(px(420.))
                        .gap(px(6.))
                        .child(
                            div()
                                .text_size(px(15.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child("No scheduled tasks yet"),
                        )
                        .child(
                            div()
                                .text_color(self.dim())
                                .text_center()
                                .line_height(px(20.))
                                .child("A task runs a prompt on a schedule, in a project checkout or a new worktree, and shows up in the sidebar as a thread when it runs."),
                        ),
                );
            let mut template_row = row().w_full().flex_wrap().items_stretch().gap(px(12.));
            for (id, icon_name, cadence, title, detail, timing, time_hhmm, days, mins) in templates
            {
                let bg = self.over();
                let card = self
                    .settings_control(id, cx, move |this, w, cx| {
                        this.edit_task_template(title, detail, timing, time_hhmm, days, mins, w, cx);
                    })
                    .hover(move |s| s.bg(bg))
                    .flex_col()
                    .items_start()
                    .justify_between()
                    .flex_1()
                    .min_w(px(210.))
                    .h_auto()
                    .p(px(14.))
                    .gap(px(14.))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(self.settings_line())
                    .bg(self.surface())
                    .child(
                        col()
                            .w_full()
                            .gap(px(8.))
                            .child(
                                row()
                                    .w_full()
                                    .justify_between()
                                    .child(icon(icon_name).size(px(14.)).text_color(self.dim()))
                                    .child(
                                        small()
                                            .rounded_full()
                                            .px(px(8.))
                                            .py(px(2.))
                                            .bg(self.over())
                                            .border_1()
                                            .border_color(self.settings_line())
                                            .text_size(px(11.))
                                            .line_height(px(16.))
                                            .font_weight(weight())
                                            .text_color(self.dim())
                                            .child(cadence),
                                    ),
                            )
                            .child(div().w_full().whitespace_normal().font_weight(weight()).child(title))
                            .child(
                                small()
                                    .w_full()
                                    .whitespace_normal()
                                    .font_weight(FontWeight::NORMAL)
                                    .line_height(px(18.))
                                    .text_color(self.dim())
                                    .child(detail),
                            ),
                    )
                    .child(
                        row()
                            .gap(px(4.))
                            .text_size(px(12.))
                            .font_weight(weight())
                            .child("Use template")
                            .child(icon("arrow-right").size(px(12.)).text_color(self.dim())),
                    );
                template_row = template_row.child(card);
            }
            let info_card = |icon_name: &'static str, title: &'static str, detail: &'static str| {
                col()
                    .flex_1()
                    .min_w(px(210.))
                    .p(px(14.))
                    .gap(px(4.))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(self.settings_line())
                    .bg(self.surface())
                    .child(
                        row()
                            .gap(px(6.))
                            .font_weight(weight())
                            .child(icon(icon_name).size(px(14.)).text_color(self.dim()))
                            .child(title),
                    )
                    .child(
                        small()
                            .line_height(px(18.))
                            .text_color(self.dim())
                            .child(detail),
                    )
            };
            let how_row = row()
                .w_full()
                .flex_wrap()
                .items_stretch()
                .gap(px(12.))
                .child(info_card(
                    "clock",
                    "On schedule",
                    "The task starts at its time as long as the environment is running.",
                ))
                .child(info_card(
                    "git-branch",
                    "In its workspace",
                    "A project checkout or a fresh worktree, with the model you chose.",
                ))
                .child(info_card(
                    "message-square",
                    "As a thread",
                    "It lands in the sidebar as a thread, like any other run.",
                ));
            return vec![
                self.scope_row(false, cx),
                col().flex_none().gap(px(10.)).child(head).child(hero),
                col()
                    .flex_none()
                    .gap(px(10.))
                    .child(div().text_color(self.dim()).child("Start from an example"))
                    .child(template_row),
                col()
                    .flex_none()
                    .gap(px(10.))
                    .child(div().text_color(self.dim()).child("How a run works"))
                    .child(how_row),
            ];
        }
        if rows.is_empty() {
            rows.push(
                row()
                    .px(self.settings_inset())
                    .py(px(12.))
                    .gap(px(24.))
                    .child(self.settings_label(
                        "No scheduled tasks",
                        "No tasks match this environment and project selection.",
                    ))
                    .child(div()),
            );
        }
        vec![
            self.scope_row(false, cx),
            col()
                .flex_none()
                .gap(px(10.))
                .child(head)
                .child(self.group(rows)),
        ]
    }
}
