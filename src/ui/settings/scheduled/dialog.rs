use super::*;
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

fn folded_title(text: &str) -> String {
    text.nfd()
        .filter(|c| !is_combining_mark(*c))
        .flat_map(char::to_lowercase)
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

const DESTINATIONS: [(TaskMode, &str); 3] = [
    (TaskMode::NewThread, "New thread each run"),
    (
        TaskMode::Continue,
        "One thread, continuing the conversation",
    ),
    (TaskMode::FreshSession, "One thread, fresh session each run"),
];

#[derive(Clone)]
enum Choice {
    Fixed,
    Mode(TaskMode),
    Thread(Option<Id>),
    Project(Option<Id>),
    Workspace(WorkspaceMode),
    Branch(String),
}

const WORKSPACES: [(WorkspaceMode, &str); 3] = [
    (WorkspaceMode::Worktree, "Create a new worktree"),
    (WorkspaceMode::Root, "Use the project checkout"),
    (WorkspaceMode::Checkout, "Use a specific checkout"),
];

fn field(phone: bool, name: &'static str, control: impl IntoElement) -> Div {
    col()
        .min_w_0()
        .flex_none()
        .line_height(px(20.))
        .gap(px(6.))
        .child(
            div()
                .h(px(if phone { 18. } else { 16. }))
                .when(phone, |s| s.text_size(px(16.)))
                .font_weight(weight())
                .line_height(px(if phone { 18. } else { 16. }))
                .child(name),
        )
        .child(control)
}

impl Workspace {
    fn schedule_choices(&self, f: &Editor, key: Field, cx: &App) -> Vec<(String, Choice)> {
        match key {
            Field::Machine => vec![(self.machine().to_owned(), Choice::Fixed)],
            Field::Destination => DESTINATIONS
                .into_iter()
                .map(|(v, label)| (label.to_owned(), Choice::Mode(v)))
                .collect(),
            Field::Thread => {
                let query = folded_title(&f.search.read(cx).value());
                let exact = query.strip_prefix('"').and_then(|q| q.strip_suffix('"'));
                let mut threads = self
                    .state
                    .threads
                    .iter()
                    .filter(|t| {
                        t.project == f.project
                            // Saved tasks can change how runs use their thread,
                            // but the server retains the original owner.
                            && (f.existing.is_none() || t.id==f.owner)
                            && t.section != Section::Archived
                            && !t.side_chat
                            && !t.unsent
                            && (query.is_empty() || {
                                let title = folded_title(&t.title);
                                if let Some(phrase) = exact {
                                    title.contains(phrase)
                                } else {
                                    query.split_whitespace().all(|term| title.contains(term))
                                }
                            })
                    })
                    .collect::<Vec<_>>();
                threads.sort_by_key(|t| (Some(t.id) != f.thread, std::cmp::Reverse(t.updated)));
                let mut choices = Vec::new();
                if query.is_empty() && f.thread.is_some() && f.existing.is_none() {
                    choices.push(("Started by the first run".to_owned(), Choice::Thread(None)));
                }
                choices.extend(
                    threads
                        .into_iter()
                        .map(|t| (t.title.clone(), Choice::Thread(Some(t.id)))),
                );
                choices
            }
            Field::Project => {
                let mut projects = self.active_projects();
                if let Some(project) = self
                    .state
                    .projects
                    .iter()
                    .find(|p| Some(p.id) == f.project && self.project_archived(p.id))
                {
                    projects.push(project);
                }
                let scope = self.preferences.scope;
                let mut choices = projects
                    .into_iter()
                    .filter(|p| scope.is_none_or(|id| id == p.id))
                    .map(|p| (p.name.clone(), Choice::Project(Some(p.id))))
                    .collect::<Vec<_>>();
                if f.project.is_none()
                    || (self.has_scratch_project()
                        && scope.is_none()
                        && !self.project_archived(Id::nil()))
                {
                    // A server may already contain a task created in a scratch thread.
                    choices.insert(
                        0,
                        (
                            self.scratch_project_name().to_owned(),
                            Choice::Project(None),
                        ),
                    );
                }
                choices
            }
            Field::Workspace => WORKSPACES
                .into_iter()
                .map(|(mode, label)| (label.to_owned(), Choice::Workspace(mode)))
                .collect(),
            Field::Base => {
                let search = f.branch_search.read(cx).value();
                let query = search.trim();
                let mut names = f.available.clone();
                if names.is_empty()
                    && f.project.is_some()
                    && self.current().is_some_and(|t| t.project == f.project)
                {
                    names.extend(self.branches.iter().map(|branch| branch.name.clone()));
                }
                if !names.contains(&f.base) {
                    names.insert(0, f.base.clone());
                }
                if !query.is_empty() {
                    let normalized = query.to_lowercase();
                    names.retain(|name| name.to_lowercase().contains(&normalized));
                    if names.is_empty() {
                        names.push(query.to_owned());
                    }
                }
                names
                    .into_iter()
                    .map(|name| (name.clone(), Choice::Branch(name)))
                    .collect()
            }
        }
    }

    fn schedule_choose(&mut self, choice: Choice, w: &mut Window, cx: &mut Context<Self>) {
        let project_default = if let Choice::Project(id) = &choice {
            Some((self.scheduled_model(*id), self.task_default_base(*id)))
        } else {
            None
        };
        let Some(f) = self.preferences.schedule.as_mut() else {
            return;
        };
        if let Some((key, _)) = f.menu.take() {
            f.focus.select(key).focus(w, cx);
        }
        match choice {
            Choice::Fixed => {}
            Choice::Workspace(mode) => f.workspace = mode,
            Choice::Branch(name) => f.base = name,
            Choice::Mode(mode) => {
                f.mode = mode;
                if mode == TaskMode::NewThread {
                    f.thread = None;
                    f.focus.select(Field::Destination).focus(w, cx);
                } else if f.existing.is_some() {
                    // A saved task belongs to its original owner. Reuse the
                    // conversation only once that owner has a sent turn.
                    f.thread = self
                        .state
                        .threads
                        .iter()
                        .find(|t| t.id == f.owner && !t.unsent)
                        .map(|t| t.id);
                }
            }
            Choice::Thread(id) => {
                f.thread = id;
                if let Some(id) = id
                    && let Some(t) = self.state.threads.iter().find(|t| t.id == id)
                {
                    f.project = t.project;
                }
            }
            Choice::Project(id) => {
                if id != f.project {
                    f.thread = None;
                }
                f.project = id;
                if let Some((mut selection, base)) = project_default {
                    f.base = base;
                    f.available.clear();
                    f.current_branch = None;
                    f.branch_request = None;
                    f.checkout
                        .update(cx, |input, cx| input.set_value("", w, cx));
                    if !f.chosen_model {
                        selection.permission = Permission::Supervised;
                        f.selection = selection;
                    }
                }
                self.load_scheduled_branches(cx);
            }
        }
    }

    pub(in crate::ui::settings) fn schedule_key(
        &mut self,
        key: &str,
        primary: bool,
        shift: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(f) = self.preferences.schedule.as_mut() else {
            return false;
        };
        if f.saving.is_some() {
            return true;
        }
        if f.clock.is_some() {
            f.clock_key(key, shift, w, cx);
        } else if key == "tab" && !primary {
            if let Some((field, _)) = f.menu.take() {
                f.focus.select(field).focus(w, cx);
            }
            let f = self.preferences.schedule.as_ref().unwrap();
            f.tab(shift, self.has_scheduled_traits(&f.selection), w, cx);
        } else if let Some((field, i)) = f.menu {
            let f = self.preferences.schedule.as_ref().unwrap();
            let choices = self.schedule_choices(f, field, cx);
            match key {
                "escape" => {
                    let form = self.preferences.schedule.as_mut().unwrap();
                    form.menu = None;
                    form.focus.select(field).focus(w, cx);
                }
                "up" | "down" | "home" | "end" if !choices.is_empty() => {
                    let f = self.preferences.schedule.as_mut().unwrap();
                    let n = choices.len();
                    let cursor = match key {
                        "home" => 0,
                        "end" => n - 1,
                        "up" => (i + n - 1) % n,
                        _ => (i + 1) % n,
                    };
                    f.menu = Some((field, cursor));
                    f.choices.scroll_to_item(
                        cursor + usize::from(matches!(field, Field::Thread | Field::Base)),
                    );
                }
                "enter" | "space"
                    if key == "enter" || !matches!(field, Field::Thread | Field::Base) =>
                {
                    if let Some((_, choice)) = choices.get(i) {
                        self.schedule_choose(choice.clone(), w, cx)
                    }
                }
                _ => return false,
            }
        } else if key == "escape" {
            self.close_schedule(w, cx);
        } else if primary && key == "enter" {
            self.save_schedule(cx);
        } else if !primary && (f.time_key(key, w, cx) || f.focus.arrow_key(key, w, cx)) {
            cx.notify();
            return true;
        } else {
            return false;
        }
        cx.notify();
        true
    }

    fn task_select(&self, f: &Editor, key: Field, window: &Window, cx: &Context<Self>) -> Div {
        let disabled = f.existing.is_some() && matches!(key, Field::Machine | Field::Project);
        let text = match key {
            Field::Machine => self.machine().to_owned(),
            Field::Destination => DESTINATIONS
                .iter()
                .find(|(value, _)| *value == f.mode)
                .unwrap()
                .1
                .to_owned(),
            Field::Thread => self
                .state
                .threads
                .iter()
                .find(|t| Some(t.id) == f.thread)
                .map(|t| t.title.clone())
                .unwrap_or_else(|| {
                    if f.thread.is_some() {
                        "Thread unavailable"
                    } else {
                        "Started by the first run"
                    }
                    .to_owned()
                }),
            Field::Project => self.project_name(f.project),
            Field::Workspace => WORKSPACES
                .iter()
                .find(|(mode, _)| *mode == f.workspace)
                .unwrap()
                .1
                .to_owned(),
            Field::Base => format!("From {}", f.base),
        };
        let combo = matches!(key, Field::Thread | Field::Base);
        let selected = match key {
            Field::Destination => DESTINATIONS.iter().position(|(mode, _)| *mode == f.mode),
            Field::Workspace => WORKSPACES.iter().position(|(mode, _)| *mode == f.workspace),
            Field::Project => self
                .schedule_choices(f, key, cx)
                .iter()
                .position(|(_, choice)| matches!(choice,Choice::Project(id) if *id==f.project)),
            _ => None,
        }
        .unwrap_or_default();
        let phone = self.preferences.phone;
        let height = if phone { 32. } else { 28. };
        let viewport = unscale_px(window.viewport_size().width);
        let full = if phone {
            (viewport - 48.).max(90.)
        } else {
            526.
        };
        let control_width = if !phone && matches!(key, Field::Project | Field::Workspace) {
            (full - 12.) / 2.
        } else {
            full
        };
        let width = if combo {
            full
        } else {
            (control_width + 30.).min(viewport - 16.)
        };
        let btn = self
            .settings_button(
                format!("task-pick-{}", key as u8),
                cx,
                move |this, w, cx| {
                    if disabled {
                        return;
                    }
                    if let Some(f) = &mut this.preferences.schedule {
                        f.menu = Some((key, selected));
                        f.choices = ScrollHandle::new();
                        if combo {
                            let input = if key == Field::Base {
                                &f.branch_search
                            } else {
                                &f.search
                            };
                            input.update(cx, |field, cx| {
                                field.set_value("", w, cx);
                                field.focus(w, cx);
                            });
                        } else {
                            f.focus.select(key).focus(w, cx);
                        }
                        if key == Field::Base {
                            this.load_scheduled_branches(cx);
                        }
                    }
                },
            )
            .w_full()
            .h(px(height))
            .when(phone, |s| s.text_size(px(16.)))
            .justify_start()
            .gap(px(8.))
            .font_weight(FontWeight::NORMAL)
            .bg(self.settings_control_fill())
            .when(!disabled, |s| {
                s.track_focus(f.focus.select(key)).focus_visible(|s| {
                    s.border_color(self.settings_accent())
                        .shadow(self.settings_field_ring())
                })
            })
            .when(disabled, |s| s.cursor_default().opacity(0.65))
            .when(key == Field::Machine, |s| {
                s.child(
                    icon(self.machine_glyph())
                        .size(px(16.))
                        .text_color(self.dim()),
                )
            })
            .when(key == Field::Base, |s| {
                s.gap(px(4.))
                    .px(px(7.))
                    .font_weight(weight())
                    .child(icon("git-branch").size(px(14.)).text_color(self.dim()))
            })
            .when(key == Field::Thread, |s| {
                s.child(icon("message-square").size(px(14.)).text_color(self.dim()))
            })
            .child(div().min_w_0().flex_1().truncate().child(text))
            .child(icon("chevron-down").size(px(12.)).text_color(self.dim()));
        let mut shell = div().relative().min_w_0().w_full().flex_none().child(btn);
        if let Some((open, cursor)) = f.menu
            && open == key
        {
            let mut pop = col()
                .id("schedule-choices")
                .w(px(width))
                .max_h(px(310.).min(window.viewport_size().height - px(16.)))
                .track_scroll(&f.choices)
                .overflow_y_scroll()
                .p(px(4.))
                .rounded(px(8.))
                .border_1()
                .border_color(self.edge())
                .bg(self.surface())
                .shadow_lg()
                .occlude()
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    if let Some(f) = &mut this.preferences.schedule {
                        f.menu = None;
                    }
                    cx.notify();
                }));
            if combo {
                let input = if key == Field::Base {
                    &f.branch_search
                } else {
                    &f.search
                };
                pop = pop.child(
                    row()
                        .h(px(38.))
                        .flex_none()
                        .mx(px(8.))
                        .mb(px(if key == Field::Base { 12. } else { 4. }))
                        .border_b_1()
                        .border_color(self.settings_accent())
                        .child(icon("search").size(px(14.)))
                        .child(Input::new(input).appearance(false).bordered(false).flex_1()),
                );
            }
            let choices = self.schedule_choices(f, key, cx);
            if choices.is_empty() {
                pop = pop.child(div().p(px(4.)).text_center().text_color(self.dim()).child(
                    if key == Field::Thread {
                        "No threads found."
                    } else {
                        "No branches found."
                    },
                ));
            }
            for (i, (label, choice)) in choices.into_iter().enumerate() {
                let current = key == Field::Base
                    && ((self.current().is_some_and(|t| t.project == f.project)
                        && label == self.status.branch)
                        || f.current_branch.as_deref() == Some(label.as_str()));
                pop = pop.child(
                    self.settings_click(format!("task-choice-{i}"), cx, move |this, w, cx| {
                        this.schedule_choose(choice.clone(), w, cx)
                    })
                    .justify_start()
                    .h(px(height))
                    .when(phone, |s| s.text_size(px(16.)))
                    .px(px(8.))
                    .rounded(px(4.))
                    .font_weight(FontWeight::NORMAL)
                    .when(i == cursor && key != Field::Thread, |s| s.bg(self.over()))
                    .when(i == selected && !combo, |s| {
                        s.bg(self.edge_contrast(rgb(if self.state.options.light {
                            0xeeeeee
                        } else {
                            0x222222
                        })))
                    })
                    .when(key == Field::Machine, |s| {
                        s.child(
                            icon(self.machine_glyph())
                                .size(px(16.))
                                .text_color(self.dim()),
                        )
                    })
                    .child(div().flex_1().min_w_0().truncate().child(label))
                    .when(current, |s| {
                        s.child(
                            small()
                                .text_size(px(10.))
                                .text_color(self.dim())
                                .child("current"),
                        )
                    }),
                );
            }
            if key == Field::Base {
                pop = pop.child(
                    self.settings_click("scheduled-remote", cx, |this, _, _| {
                        if let Some(f) = &mut this.preferences.schedule {
                            f.from_remote = !f.from_remote;
                        }
                    })
                    .mt(px(8.))
                    .h(px(36.))
                    .justify_between()
                    .px(px(8.))
                    .border_t_1()
                    .border_color(self.edge())
                    .child(
                        row()
                            .gap(px(6.))
                            .text_size(px(12.))
                            .text_color(self.dim())
                            .child(icon("refresh-cw").size(px(12.)))
                            .child("Start from remote"),
                    )
                    .child(self.toggle_track_size(f.from_remote, false)),
                );
            }
            let anchor = anchored()
                .anchor(Anchor::TopLeft)
                .position_mode(AnchoredPositionMode::Local)
                .snap_to_window_with_margin(px(8.));
            let popup = if combo {
                anchor
                    .attach(
                        Bounds::new(Point::default(), size(px(control_width), px(height))),
                        Anchor::BottomLeft,
                    )
                    .offset(point(px(0.), px(4.)))
            } else {
                anchor.position(point(px(-3.), px(-5. - height * selected.min(7) as f32)))
            };
            shell = shell.child(
                deferred(div().absolute().left_0().top_0().child(popup.child(pop))).priority(5),
            );
        }
        shell
    }

    fn settings_control_fill(&self) -> Rgba {
        self.scheme_color(
            "surface",
            rgb(if self.state.options.light {
                0xfbfbfb
            } else {
                0x090909
            }),
        )
    }

    fn task_field(&self, focused: bool) -> Div {
        row()
            .relative()
            .rounded(px(8.))
            .bg(self.settings_control_fill())
            .border_1()
            .border_color(self.scheme_color(
                "edge",
                rgb(if self.state.options.light {
                    0xd4d4d8
                } else {
                    0x292929
                }),
            ))
            .shadow(self.settings_shadow())
            .when(focused, |s| {
                s.border_color(self.settings_accent())
                    .shadow(self.settings_field_ring())
            })
    }

    fn task_text(
        &self,
        input: &Entity<InputState>,
        label: &'static str,
        clock: Option<&Editor>,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let focused = input.read(cx).focus_handle(cx).is_focused(window);
        self.task_field(focused && clock.is_none_or(|f| f.clock.is_none()))
            .h(px(if self.preferences.phone { 36. } else { 32. }))
            .pl(px(1.))
            .pr(px(if clock.is_some() { 6. } else { 10. }))
            .child(
                Input::new(input)
                    .aria_label(label)
                    .appearance(false)
                    .bordered(false)
                    .flex_1()
                    .min_w_0()
                    .text_size(px(if self.preferences.phone { 16. } else { 14. })),
            )
            .when_some(clock, |s, f| {
                let once = f.timing == Timing::Once;
                s.child(
                    row()
                        .id("open-scheduled-clock")
                        .track_focus(&f.focus.picker)
                        .when(f.clock.is_none(), |s| {
                            s.focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
                        })
                        .aria_label(if once {
                            "Show date and time picker"
                        } else {
                            "Show time picker"
                        })
                        .size(px(26.))
                        .rounded(px(5.))
                        .justify_center()
                        .cursor_pointer()
                        .hover(|s| s.bg(self.over()))
                        .child(
                            icon(if once { "calendar" } else { "clock" })
                                .size(px(14.))
                                .text_color(self.fg()),
                        )
                        .on_click(cx.listener(|this, _, w, cx| {
                            if let Some(f) = &mut this.preferences.schedule {
                                f.open_clock(w, cx);
                            }
                            cx.notify();
                        })),
                )
                .when_some(f.clock.as_ref(), |s, clock| {
                    s.child(self.task_clock(f, clock, window, cx))
                })
            })
    }

    pub(super) fn task_time_zone(&self) -> String {
        match self.state.time_zone.as_str() {
            "" => "Server time".to_owned(),
            "Etc/UTC" | "UTC" => "UTC".to_owned(),
            zone if zone.starts_with("Etc/") => zone.to_owned(),
            zone => format!(
                "{} Time",
                zone.rsplit('/').next().unwrap_or(zone).replace('_', " ")
            ),
        }
    }

    fn task_timing(&self, f: &Editor, window: &Window, cx: &Context<Self>) -> Div {
        let phone = self.preferences.phone;
        let mut tabs = row()
            .p(px(2.))
            .max_w_full()
            .flex_wrap()
            .when(phone, |s| s.text_size(px(12.)))
            .rounded(px(8.))
            .gap(px(2.))
            .bg(self.scheme_color(
                "over",
                rgb(if self.state.options.light {
                    0xededee
                } else {
                    0x0b0b0b
                }),
            ));
        for (label, mode) in [
            ("At a time", Timing::Fixed),
            ("Once", Timing::Once),
            ("Every interval", Timing::Interval),
        ] {
            tabs = tabs.child(
                self.settings_click(label, cx, move |this, window, cx| {
                    if let Some(f) = &mut this.preferences.schedule {
                        f.timing = mode;
                        f.error = None;
                        f.focus.timing[mode as usize].focus(window, cx);
                    }
                })
                .track_focus(&f.focus.timing[mode as usize])
                .focus_visible(|s| s.border_1().border_color(self.settings_accent()))
                .h(px(24.))
                .px(px(11.))
                .rounded(px(6.))
                .when(mode == f.timing, |s| {
                    s.bg(if self.state.options.light {
                        self.settings_control_fill()
                    } else {
                        self.over()
                    })
                    .shadow(self.settings_shadow())
                })
                .when(mode != f.timing, |s| s.text_color(self.dim()))
                .child(label),
            );
        }
        tabs = tabs.child(
            div()
                .px(px(10.))
                .text_color(self.dim().opacity(0.5))
                .child("On webhook"),
        );
        let mut timing = row()
            .gap(px(8.))
            .gap_y(px(12.))
            .flex_wrap()
            .when(phone, |s| s.text_size(px(16.)));
        let label = |text: &'static str| div().font_weight(weight()).child(text);
        match f.timing {
            Timing::Fixed => {
                let mut days = row()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(self.edge())
                    .overflow_hidden();
                for (i, day) in [
                    (1, "Mo"),
                    (2, "Tu"),
                    (3, "We"),
                    (4, "Th"),
                    (5, "Fr"),
                    (6, "Sa"),
                    (0, "Su"),
                ] {
                    days = days.child(
                        self.settings_click(format!("toggle-{day}"), cx, move |this, w, cx| {
                            if let Some(f) = &mut this.preferences.schedule {
                                f.days[i] = !f.days[i];
                                f.error = None;
                                f.focus.days[i].focus(w, cx);
                            }
                        })
                        .track_focus(&f.focus.days[i])
                        .focus_visible(|s| s.border_1().border_color(self.settings_accent()))
                        .h(px(if phone { 30. } else { 26. }))
                        .w(px(if phone { 32.5 } else { 29. }))
                        .rounded_none()
                        .when(f.days[i], |s| s.bg(self.over()))
                        .child(day),
                    );
                }
                timing = timing
                    .child(label("Run at"))
                    .child(div().w(px(128.)).child(self.task_text(
                        &f.time,
                        "Time",
                        Some(f),
                        window,
                        cx,
                    )))
                    .child(small().text_color(self.dim()).child(self.task_time_zone()))
                    .child(small().text_color(self.dim()).child("on"))
                    .child(days.when(!phone, |s| s.ml(px(2.))));
            }
            Timing::Once => {
                timing =
                    timing
                        .child(label("Run on"))
                        .child(div().w(px(224.)).child(self.task_text(
                            &f.date,
                            "Local date and time",
                            Some(f),
                            window,
                            cx,
                        )))
            }
            Timing::Interval => {
                let unit = if f.minutes.read(cx).value().trim().parse::<f64>().ok() == Some(1.0) {
                    "minute"
                } else {
                    "minutes"
                };
                timing = timing
                    .child(label("Run every"))
                    .child(
                        div()
                            .w(px(96.))
                            .child(self.task_text(&f.minutes, "Minutes", None, window, cx)),
                    )
                    .child(small().text_color(self.dim()).child(unit))
            }
        }
        col()
            .gap(px(12.))
            .flex_none()
            .line_height(px(20.))
            .child(
                row()
                    .flex_wrap()
                    .justify_between()
                    .gap(px(8.))
                    .font_weight(weight())
                    .child(
                        div()
                            .when(phone, |s| s.text_size(px(16.)))
                            .child("Schedule"),
                    )
                    .child(tabs),
            )
            .child(timing)
    }

    pub(in crate::ui::settings) fn schedule_dialog(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let f = self
            .preferences
            .schedule
            .as_ref()
            .expect("open task editor");
        let phone = self.preferences.phone;
        let edit = f.existing.is_some();
        let saving = f.saving.is_some();
        let head=col().flex_none().px(px(24.)).pt(px(24.)).gap(px(8.))
            .child(row().h(px(28.)).justify_between().child(title(if edit{"Edit task"}else{"New task"}).text_size(px(20.)).line_height(px(28.))))
            .child(div().text_color(self.dim()).child("Run a prompt automatically on an interval, at a fixed time, or once at a set date. Webhooks are unavailable on this server."));
        let task_select = |key| self.task_select(f, key, window, cx);
        let destination=field(phone, "Destination", task_select(Field::Destination))
            .when(f.mode!=TaskMode::NewThread,|s|s.child(task_select(Field::Thread)))
            .child(div().text_color(self.dim()).child(match f.mode {
                TaskMode::NewThread=>"Each run starts a new thread with the workspace and model below.",
                TaskMode::FreshSession if f.thread.is_some()=>"Each run starts a fresh session in this thread, without earlier runs' context.",
                TaskMode::FreshSession=>"The first run starts a thread with the workspace and model below. Later runs post there, each in a fresh session without earlier runs' context.",
                TaskMode::Continue if f.thread.is_some()=>"Each run continues this conversation, in its workspace and with its current model.",
                TaskMode::Continue=>"The first run starts a thread with the workspace and model below. Later runs continue that conversation.",
            })).when(f.mode!=TaskMode::NewThread,|s|s.child(div().mt(px(-2.)).text_color(self.dim()).child("Deleting the thread also deletes this task.")));
        let bound = f.thread.is_some() && f.mode != TaskMode::NewThread;
        let disabled = bound || saving;
        let shown = self.task_selection(f);
        let available = self
            .picker_providers()
            .iter()
            .any(|p| p.name == shown.provider && !Self::setup_needed(p));
        let unavailable = bound && !available && !shown.model.is_empty();
        let model_label = if unavailable {
            shown.model.clone()
        } else if !available || shown.model.is_empty() {
            "Choose model".to_owned()
        } else {
            self.model_title(&shown)
        };
        let model = field(
            phone,
            "Model",
            row()
                .gap(px(6.))
                .flex_wrap()
                .child(
                    self.settings_button("schedule-model", cx, move |this, w, cx| {
                        if disabled {
                            return;
                        }
                        if let Some(form) = this.preferences.schedule.as_mut() {
                            form.menu = None;
                            let mut current = form.selection.clone();
                            if !available && !form.chosen_model {
                                current.model.clear();
                                current.effort.clear();
                            }
                            this.preferences.open_model = Some(ModelMenu {
                                current,
                                target: ModelTarget::Scheduled,
                                anchor: form.model_anchor.clone(),
                            });
                            this.show_menu(Menu::Models, w, cx);
                        }
                    })
                    .relative()
                    .track_focus(&f.focus.model)
                    .focus_visible(|s| s.border_color(self.settings_accent()))
                    .when(phone, |s| s.text_size(px(16.)))
                    .font_weight(FontWeight::NORMAL)
                    .text_color(self.fg())
                    .bg(self.settings_control_fill())
                    .aria_label("Select model")
                    .when(disabled, |s| s.cursor_default().opacity(0.65))
                    .child(crate::ui::chat::capture_bounds(&f.model_anchor))
                    .child(provider_icon(&shown.provider))
                    .child(model_label)
                    .when(unavailable, |s| {
                        s.child(
                            small()
                                .rounded(px(4.))
                                .bg(self.over())
                                .px(px(4.))
                                .child("Unavailable"),
                        )
                    }),
                )
                .when(!bound && available, |s| {
                    s.child(
                        self.traits_button(ModelTarget::Scheduled, &f.selection, cx)
                            .when(saving, |s| s.opacity(0.65)),
                    )
                }),
        );
        let form = col()
            .id("schedule-fields")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&f.scroll)
            .px(px(24.))
            .pt(px(if phone { 20. } else { 16. }))
            .when(cfg!(target_os = "linux"), |s| s.line_height(px(40.)))
            .pb(px(24.))
            .gap(px(20.))
            .child(field(phone, "Runs on", task_select(Field::Machine)).mb(px(6.)))
            .child(
                field(
                    phone,
                    "Name",
                    self.task_text(&f.name, "Name", None, window, cx),
                )
                // Reserve scroll padding for the fade without moving the next field.
                .when(edit, |s| s.pb(px(24.)).mb(px(-24.))),
            )
            .child(destination)
            .child(
                (if phone { col() } else { row() })
                    .flex_none()
                    .gap(px(if phone { 18. } else { 12. }))
                    .when(f.workspace == WorkspaceMode::Root, |s| s.mb(px(6.)))
                    .child(
                        field(phone, "Project", task_select(Field::Project))
                            .when(!phone, |s| s.flex_1()),
                    )
                    .child(
                        field(phone, "Workspace", task_select(Field::Workspace))
                            .when(!phone, |s| s.flex_1()),
                    ),
            )
            .when(f.workspace == WorkspaceMode::Worktree, |s| {
                s.child(field(phone, "Base branch", task_select(Field::Base)).my(px(6.)))
            })
            .when(f.workspace == WorkspaceMode::Checkout, |s| {
                s.child(
                    field(
                        phone,
                        "Checkout path",
                        self.task_text(&f.checkout, "Checkout path", None, window, cx),
                    )
                    .my(px(6.)),
                )
            })
            .child(
                field(
                    phone,
                    "Prompt",
                    self.task_field(f.prompt.read(cx).focus_handle(cx).is_focused(window))
                        .h(px(f.size.height() + if phone { 12. } else { 0. }))
                        .px(px(1.))
                        .child(
                            Textarea::new(&f.prompt)
                                .aria_label("Prompt")
                                .appearance(false)
                                .bordered(false)
                                .h(px(f.size.height() + if phone { 10. } else { -2. }))
                                .w_full()
                                .text_size(px(if phone { 16. } else { 14. }))
                                .line_height(px(20.)),
                        )
                        .child(f.size.handle("scheduled-prompt-size", cx)),
                )
                .children(f.files.iter().map(|path| {
                    small()
                        .text_color(self.dim())
                        .child(path.display().to_string())
                })),
            )
            .child(model)
            .child(self.task_timing(f, window, cx))
            .child(
                row()
                    .line_height(px(20.))
                    .gap(px(16.))
                    .flex_none()
                    .justify_between()
                    .child(
                        col()
                            .flex_1()
                            .gap(px(4.))
                            .child(
                                div()
                                    .when(phone, |s| s.text_size(px(16.)))
                                    .font_weight(weight())
                                    .child("Enabled"),
                            )
                            .child(
                                div()
                                    .text_color(self.dim())
                                    .child("Disabled tasks stay saved but do not run."),
                            ),
                    )
                    .child(
                        self.toggle_track(f.enabled)
                            .id("scheduled-enabled")
                            .track_focus(&f.focus.enabled)
                            .focus_visible(|s| s.border_1().border_color(self.settings_accent()))
                            .aria_label("Enabled")
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, window, cx| {
                                if let Some(f) = &mut this.preferences.schedule {
                                    f.focus.enabled.focus(window, cx);
                                    f.enabled = !f.enabled;
                                }
                                cx.notify();
                            })),
                    ),
            );
        let cancel = self
            .settings_button("cancel-schedule", cx, Self::close_schedule)
            .track_focus(&f.focus.cancel)
            .focus_visible(|s| s.border_color(self.settings_accent()))
            .when(phone, |s| s.h(px(32.)).w_full().text_size(px(16.)))
            .child("Cancel");
        let save = self
            .flat_settings_button("save-schedule", cx, |this, _, cx| this.save_schedule(cx))
            .track_focus(&f.focus.submit)
            .focus_visible(|s| s.border_color(rgb(0xffffff)))
            .when(phone, |s| s.h(px(32.)).w_full().text_size(px(16.)))
            .bg(self.settings_accent())
            .border_color(self.settings_accent())
            .hover(|s| s.bg(self.settings_accent().opacity(0.9)))
            .text_color(rgb(0xffffff))
            .child(if saving {
                "Saving…"
            } else if edit {
                "Save task"
            } else {
                "Create task"
            });
        let footer = (if phone { col() } else { row().justify_end() })
            .flex_none()
            .border_t_1()
            .border_color(self.edge())
            .bg(self.scheme_color(
                "surface",
                rgb(if self.state.options.light {
                    0xf9f9f9
                } else {
                    0x070707
                }),
            ))
            .px(px(24.))
            .py(px(16.))
            .gap(px(8.))
            .when_some(f.error.as_ref(), |s, err| {
                s.child(
                    div()
                        .min_w_0()
                        .when(!phone, |s| s.flex_1())
                        .text_color(rgb(if self.state.options.light {
                            0xc5212e
                        } else {
                            0xff6467
                        }))
                        .child(err.clone()),
                )
            });
        let footer = if phone {
            footer.child(save).child(cancel)
        } else {
            footer.child(cancel).child(save)
        };
        col()
            .id("schedule-overlay")
            .absolute()
            .inset_0()
            .p(px(16.))
            .when(phone, |s| s.p_0().pt(px(48.)))
            .occlude()
            .bg(self.dialog_tint(true, 0x000000ba))
            .items_center()
            .justify_center()
            // Outside clicks should never discard the form.
            .on_click(cx.listener(|this, _, w, cx| {
                this.focus.focus(w, cx);
                cx.stop_propagation();
            }))
            .child(
                col()
                    .id("schedule-modal")
                    .relative()
                    .w(px(576.))
                    .max_w_full()
                    .h_full()
                    .when(!phone, |s| s.max_h(px(900.)))
                    .text_size(px(14.))
                    .line_height(px(20.))
                    .bg(self.bg())
                    .when(!phone, |s| s.shadow_2xl())
                    .rounded(px(16.))
                    .overflow_hidden()
                    .border_1()
                    .when(phone, |s| s.w_full().rounded_none().border_0().border_t_1())
                    .border_color(if self.state.options.light {
                        self.edge()
                    } else {
                        self.settings_line()
                    })
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(head)
                    .child(
                        col()
                            .relative()
                            .flex_1()
                            .min_h_0()
                            .overflow_hidden()
                            .child(form)
                            .child(scroll_fade(f.scroll.clone(), self.bg()))
                            .child(
                                settings_scrollbar(&f.scroll)
                                    .mode(kit::component::scroll::ScrollbarMode::Scrolling),
                            ),
                    )
                    .child(footer)
                    .child(
                        self.settings_click("close-schedule", cx, Self::close_schedule)
                            .aria_label("Close")
                            .track_focus(&f.focus.close)
                            .focus_visible(|s| s.border_1().border_color(self.settings_accent()))
                            .absolute()
                            .top(px(10.))
                            .right(px(10.))
                            .size(px(28.))
                            .when(phone, |s| s.top(px(12.)).right(px(12.)))
                            .child(
                                icon("x")
                                    .size(px(if phone { 16. } else { 14. }))
                                    .text_color(self.dim()),
                            ),
                    )
                    .when(saving, |s| {
                        s.child(
                            div()
                                .id("schedule-busy")
                                .absolute()
                                .inset_0()
                                .occlude()
                                .bg(rgba(0x00000055)),
                        )
                    }),
            )
    }
}
