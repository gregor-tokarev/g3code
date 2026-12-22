use super::*;
use kit::component::tooltip::Tooltip;
use std::{cell::RefCell, rc::Rc};
mod identity;
pub(super) use identity::IconPicker;

impl Workspace {
    pub(super) fn needs_overview_scope(&self) -> bool {
        self.settings == Some("Projects")
            && self.preferences.scope.is_none()
            && self.preferences.targets("Project overview")
    }

    pub(super) fn project_import_card(&self, cx: &Context<Self>) -> Div {
        if !self.can_open_projects() {
            return self.group(vec![self.settings_row(
                "Import projects and their threads",
                format!(
                    "{} · Requires file read and thread operation permissions.",
                    self.desktop_host_name(cx)
                ),
                muted_label("Unavailable"),
            )]);
        }
        self.group(vec![
            self.settings_row(
                "Import projects and their threads",
                self.desktop_host_name(cx),
                self.border_button("import", Act::ReviewProjects, cx)
                    .tab_index(0)
                    .focus_visible(|s| s.border_color(self.settings_accent()))
                    .when(self.preferences.phone, |s| s.h(px(32.)).text_size(px(16.)))
                    .child("Open"),
            ),
        ])
    }

    pub(super) fn project_action_source(scope: Option<Id>) -> String {
        match scope {
            None => "project-scripts.all".into(),
            Some(id) if id.is_nil() => "scratch-scripts.group".into(),
            Some(id) => format!("project-scripts.{id}"),
        }
    }

    pub(super) fn projects_preferences(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Div> {
        let scoped = self
            .preferences
            .scope
            .and_then(|id| self.settings_project(id));
        let key = Self::project_action_source(scoped.as_ref().map(|p| p.id));
        let own = self.settings_actions(&key);
        let default_actions = scoped.is_none();
        let inherits_defaults = scoped.as_ref().is_some_and(|p| !p.id.is_nil());
        let overridden = inherits_defaults && !own.is_empty();
        let inherited = inherits_defaults && !overridden;
        let actions = if inherited {
            self.settings_actions("project-scripts.all")
        } else {
            own
        };
        let source = key.clone();
        let reset_key = key.clone();
        let reset = overridden.then(|| {
            self.settings_click("reset-project-scripts", cx, move |this, _, _| {
                if this.disconnected {
                    this.toast = Some("Reconnect before changing project actions.".into());
                    return;
                }
                let previous = this.state.options.preferences.get(&reset_key).cloned();
                let empty = "[]".to_owned();
                match this.client.send(Request::SetActions {
                    previous,
                    key: reset_key.clone(),
                    actions: empty.clone(),
                }) {
                    Ok(_) => {
                        this.state
                            .options
                            .preferences
                            .insert(reset_key.clone(), empty);
                        this.load_project_actions(Vec::new());
                    }
                    Err(e) => this.toast = Some(e.to_string()),
                }
            })
            .size(px(18.))
            .aria_label("Reset actions to inherited defaults")
            .tooltip(|w, cx| Tooltip::new("Reset to inherited default actions").build(w, cx))
            .child(icon("undo-2").size(px(12.)).text_color(self.dim()))
        });
        let mut rows = vec![self.thread_row(
            (
                "project-scripts",
                if default_actions { "Add action" } else { "Actions" },
            ),
            if default_actions {
                "Runs in each project's checkout or worktree, with an optional shortcut."
            } else {
                "Commands that run in this project's checkout or its worktree, with optional shortcuts."
            },
            self.settings_button("project-actions", cx, move |this, window, cx| {
                this.edit_settings_action(source.clone(), None, window, cx)
            })
            .tab_index(0)
            .focus_visible(|s| s.border_2().border_color(self.settings_accent()))
            .text_size(px(12.))
            .h(px(24.))
            .px(px(7.))
            .gap(px(4.))
            .child(icon("plus").size(px(12.)))
            .child(if default_actions { "Add" } else { "Add action" }),
            reset,
            window,
            cx,
        )];
        if actions.is_empty() {
            rows.push(
                row()
                    .px(px(16.))
                    .h(px(37.))
                    .text_color(self.dim())
                    .child("No actions configured."),
            );
        }
        for (index, action) in actions.into_iter().enumerate() {
            let image = action.icon_name();
            let badge = |label: &'static str| {
                div()
                    .flex_none()
                    .rounded(px(4.))
                    .border_1()
                    .border_color(self.edge())
                    .px(px(6.))
                    .py(px(1.))
                    .text_size(px(10.))
                    .font_weight(FontWeight::NORMAL)
                    .text_color(self.dim())
                    .child(label)
            };
            let badges = action
                .badges()
                .chain(inherited.then_some("inherited"))
                .map(badge);
            let name = action.name.clone();
            let source = if inherited {
                "project-scripts.all".to_owned()
            } else {
                key.clone()
            };
            rows.push(
                row()
                    .group("settings-action")
                    .h(px(59.))
                    .flex_none()
                    .px(px(16.))
                    .gap(px(12.))
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(4.))
                            .child(
                                row()
                                    .gap(px(8.))
                                    .font_weight(weight())
                                    .child(icon(image).size(px(16.)).text_color(self.dim()))
                                    .child(div().min_w_0().truncate().child(name.clone()))
                                    .children(badges),
                            )
                            .child(
                                small()
                                    .font_family(if cfg!(target_os = "macos") {
                                        "Menlo"
                                    } else {
                                        "DejaVu Sans Mono"
                                    })
                                    .line_height(px(18.))
                                    .truncate()
                                    .text_color(self.dim())
                                    // Match the single-line HTML preview without
                                    // changing the actual command in the editor.
                                    .child(
                                        action
                                            .command
                                            .split_whitespace()
                                            .collect::<Vec<_>>()
                                            .join(" "),
                                    ),
                            ),
                    )
                    .when(!action.chord.is_empty(), |s| {
                        s.child(
                            small()
                                .text_color(self.dim())
                                .child(shortcuts::label(&action.chord)),
                        )
                    })
                    .child(
                        self.settings_click(
                            format!("edit-action-{index}"),
                            cx,
                            move |this, window, cx| {
                                this.edit_settings_action(source.clone(), Some(index), window, cx)
                            },
                        )
                        .aria_label(format!("Edit {name}"))
                        .size(px(24.))
                        .tab_index(0)
                        .opacity(0.)
                        .group_hover("settings-action", |s| s.opacity(1.))
                        .focus_visible(|s| {
                            s.opacity(1.)
                                .border_2()
                                .border_color(self.settings_accent())
                        })
                        .child(icon("settings").size(px(14.)).text_color(self.dim())),
                    ),
            );
        }
        let mut projects = vec![self.scope_row(false, cx)];
        if let Some(mut p) = scoped {
            let id = p.id;
            p.name = self.settings_project_label(id, cx).to_owned();
            projects.push(self.project_identity(&p, window, cx));
            projects.push(self.new_threads_section(window, cx));
            projects.push(self.section("Actions", rows).mt(px(-8.)));
            if id.is_nil() && p.path.as_os_str().is_empty() {
                return projects;
            }
            if !id.is_nil() {
                projects.push(self.repositories_section(id, cx));
            }
            projects.push(self.checkout_section(id, cx));
            projects.push(self.remove_section(id, cx));
        } else {
            let overview = self.needs_overview_scope();
            let entries = self.settings_projects(cx);
            if overview {
                let chooser = col().flex_none().w_full().gap(px(12.)).child(
                    div()
                        .px(self.settings_inset())
                        .text_color(self.dim())
                        .child("Project overview is not available for the selected target. Choose its owning scope to continue."),
                );
                projects.push(self.settings_destination(chooser, "Repositories"));
            } else {
                let chooser = col()
                    .flex_none()
                    .w_full()
                    .items_center()
                    .py(px(2.))
                    .gap(px(12.))
                    .child(
                        row()
                            .size(px(44.))
                            .justify_center()
                            .rounded(px(12.))
                            .border_1()
                            .border_color(self.settings_line())
                            .bg(self.surface())
                            .child(icon("folder-open").size(px(20.)).text_color(self.fg())),
                    )
                    .child(
                        col()
                            .items_center()
                            .gap(px(4.))
                            .child(
                                div()
                                    .text_size(px(15.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("Choose a project"),
                            )
                            .child(div().text_color(self.dim()).text_center().child(
                                "Choose a project to manage its name, icon, checkouts and actions.",
                            )),
                    )
                    .when(self.can_add_project_anywhere(cx), |s| {
                        s.child(
                            self.settings_button("settings-add-project", cx, |this, win, cx| {
                                this.act(Act::Menu(Menu::AddProject), win, cx);
                            })
                            .tab_index(0)
                            .focus_visible(|s| s.border_2().border_color(self.settings_accent()))
                            .gap(px(6.))
                            .child(icon("folder-plus").size(px(14.)))
                            .child("Add project"),
                        )
                    })
                    .when(!self.can_add_project_anywhere(cx), |s| {
                        s.child(muted_label("Add project unavailable for this connection"))
                    });
                let target = if self.preferences.targets("Add project") {
                    "Add project"
                } else {
                    "Repositories"
                };
                projects.push(self.settings_destination(chooser, target));
                projects.push(self.project_import_card(cx));
                if !entries.is_empty() {
                    let project_rows = entries
                        .into_iter()
                        .filter_map(|(target, owner, label)| {
                            let id = target.id;
                            let p = owner.settings_project(id)?;
                            let phone = self.preferences.phone;
                            let path = if owner.project_archived(id) {
                                format!("Archived · {}", p.path.display())
                            } else {
                                p.path.display().to_string()
                            };
                            let readonly = target.host.is_some() && !owner.can_edit_machine();
                            let path = if readonly {
                                format!("Read only · {} · {path}", owner.desktop_host_name(cx))
                            } else if target.host.is_some() {
                                format!("{} · {path}", owner.desktop_host_name(cx))
                            } else {
                                path
                            };
                            let open = self
                                .settings_control(
                                    format!("project-row-{}", target.key),
                                    cx,
                                    move |this, win, cx| {
                                        this.choose_project_scope(Some(target), win, cx);
                                    },
                                )
                                .aria_label(format!("Manage {label}"))
                                .tab_index(0)
                                .hover(|s| s.bg(self.fg().opacity(0.025)))
                                .focus_visible(|s| {
                                    s.border_2().border_color(self.settings_accent())
                                })
                                .w_full()
                                .h(px(if phone { 60. } else { 44. }))
                                .px(self.settings_inset())
                                .gap(px(10.))
                                .child(owner.project_badge_at(Some(id), 16.))
                                .child(
                                    div()
                                        .flex()
                                        .when(phone, |s| s.flex_col())
                                        .when(!phone, |s| s.items_center().gap(px(10.)))
                                        .flex_1()
                                        .min_w_0()
                                        .child(
                                            div()
                                                .truncate()
                                                .when(!phone, |s| {
                                                    s.max_w(relative(0.55)).flex_none()
                                                })
                                                .child(broadcast::label(label.to_owned(), cx)),
                                        )
                                        .child(
                                            small()
                                                .font_weight(FontWeight::NORMAL)
                                                .min_w_0()
                                                .truncate()
                                                .text_color(self.dim())
                                                .child(broadcast::label(path, cx)),
                                        ),
                                )
                                .when(readonly, |s| s.opacity(0.65).cursor_default())
                                .when(!readonly, |s| {
                                    s.child(
                                        icon("chevron-right").size(px(16.)).text_color(self.dim()),
                                    )
                                });
                            Some(div().w_full().flex_none().child(open))
                        })
                        .collect();
                    projects.push(
                        col()
                            .flex_none()
                            .w_full()
                            .gap(px(8.))
                            .child(self.settings_heading("Your projects"))
                            .child(self.group(project_rows)),
                    );
                }
                projects.push(
                    col()
                        .flex_none()
                        .gap(px(8.))
                        .child(
                            col()
                                .px(self.settings_inset())
                                .gap(px(2.))
                                .child(self.settings_title("Default actions"))
                                .child(
                                    small()
                                        .text_color(self.dim())
                                        .child("Inherited by every project on this environment unless overridden."),
                                ),
                        )
                        .child(self.group(rows)),
                );
            }
        }
        projects
    }

    fn set_auto_settle(&mut self, enabled: bool, window: &mut Window, cx: &mut Context<Self>) {
        // If collapsing the last rows clamps the offset, restore it when
        // expanding again. Never scroll away from a user-selected position.
        let scroll = self.preferences.scroll.clone();
        if enabled {
            if let Some(previous) = self.preferences.settle_scroll.take()
                && scroll.offset().y > previous
                && (scroll.offset().y + scroll.max_offset().y).abs() < px(1.)
            {
                // Do not clamp against the *collapsed* layout's maximum.
                scroll.set_offset(point(px(0.), previous));
            }
        } else {
            self.preferences.settle_scroll = Some(scroll.offset().y);
        }
        // Detach the old input before it can commit a stale blur after a reset.
        self.preferences.inputs.remove("settle-days");
        if enabled {
            let key = self.thread_setting_key("settle-days");
            self.state
                .options
                .preferences
                .insert(key, SETTLE_DAYS.into());
        }
        self.focus.focus(window, cx);
        self.apply_setting(
            "auto-settle",
            if enabled { "true" } else { "false" },
            window,
            cx,
        );
    }

    fn auto_settle(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let enabled = self.thread_preference("auto-settle", "false") == "true";
        let saved = self
            .thread_preference("settle-days", SETTLE_DAYS)
            .to_owned();
        let scoped = self.preferences.scope.is_some();
        let overridden = ["auto-settle", "settle-days"].iter().any(|key| {
            self.state
                .options
                .preferences
                .contains_key(&self.thread_setting_key(key))
        });
        let reset = |row: &'static str| {
            (if scoped {
                overridden
            } else {
                row == "auto-settle" && (!enabled || saved != SETTLE_DAYS)
            })
            .then(|| {
                self.settings_click(format!("reset-{row}"), cx, |this, win, cx| {
                    if this.preferences.scope.is_some() {
                        this.preferences.inputs.remove("settle-days");
                        for key in ["auto-settle", "settle-days"] {
                            let key = this.thread_setting_key(key);
                            this.state.options.preferences.remove(&key);
                        }
                        this.save_settings();
                    } else {
                        this.set_auto_settle(true, win, cx)
                    }
                })
                .size(px(18.))
                .aria_label("Reset auto-settle to default")
                .child(icon("undo-2").size(px(12.)).text_color(self.dim()))
            })
        };
        let days_reset = reset("settle-days");
        let linked = self.thread_preference("settle-merged", "");
        let merged = linked == "true";
        let mut rows = vec![
            self.thread_row(
                ("settle-merged", "Auto-settle merged threads"),
                if linked.is_empty() {
                    "Watch linked pull requests and settle threads when they merge or close."
                } else {
                    "Settle a thread when its pull request merges. Closed pull requests still settle automatically."
                },
                self.settings_click("settle-merged",cx,move|this,w,cx|this.apply_setting("settle-merged", if merged {"false"} else {"true"},w,cx))
                    .aria_label("Auto-settle merged threads").tab_index(0).focus_visible(|s|s.shadow(self.inset_focus_ring(0.))).h(px(if self.preferences.phone { 22. } else { 18. })).rounded_full().child(self.toggle_track(merged)),
                if scoped || !merged {self.thread_reset("settle-merged",cx)} else {None},window, cx,
            ),
            self.thread_row(
                ("auto-settle", "Auto-settle inactive threads"),
                "Sidebar threads with no activity for this long settle automatically.",
                self.settings_click("auto-settle", cx, move |this, win, cx| {
                    this.set_auto_settle(!enabled, win, cx)
                })
                .aria_label("Auto-settle inactive threads").tab_index(0).focus_visible(|s|s.shadow(self.inset_focus_ring(0.)))
                .h(px(if self.preferences.phone { 22. } else { 18. }))
                .rounded_full()
                .child(self.toggle_track(enabled)),
                reset("auto-settle"),window, cx,
            ),
        ];
        if enabled {
            let input = if let Some(state) = self.preferences.inputs.get("settle-days") {
                state.clone()
            } else {
                let scope = self.preferences.scope;
                self.preferences.settle_days_dirty = false;
                let last = Rc::new(RefCell::new(saved.clone()));
                let last_sub = last.clone();
                let last_obs = last;
                let input = cx.new(|cx| InputState::new(window, cx).default_value(saved));
                let commit_settle_days = move |this: &mut Self, next: &str| {
                    let saved_key = scope.map_or_else(
                        || "settle-days".to_owned(),
                        |id| format!("settle-days.{id}"),
                    );
                    if this
                        .state
                        .options
                        .preferences
                        .get(&saved_key)
                        .map(String::as_str)
                        != Some(next)
                    {
                        this.state
                            .options
                            .preferences
                            .insert(saved_key, next.to_owned());
                        this.save_settings();
                    }
                };
                cx.subscribe_in(
                    &input,
                    window,
                    move |this, field, event: &InputEvent, window, cx| {
                        if this.preferences.inputs.get("settle-days") != Some(field) {
                            return;
                        }
                        match event {
                            InputEvent::Focus => {
                                if window.last_input_was_keyboard() {
                                    field.update(cx, |s, cx| s.select_all(window, cx));
                                }
                                cx.notify();
                                return;
                            }
                            InputEvent::Change => {
                                this.preferences.settle_days_dirty = true;
                                let value = field.read(cx).value();
                                *last_sub.borrow_mut() = value.to_string();
                                if let Some(days) = value
                                    .trim()
                                    .parse::<u16>()
                                    .ok()
                                    .filter(|n| (1..=90).contains(n))
                                {
                                    commit_settle_days(this, &days.to_string());
                                    cx.notify();
                                }
                                return;
                            }
                            _ => {}
                        }
                        if !matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                            return;
                        }
                        let value = field.read(cx).value();
                        let dirty = std::mem::take(&mut this.preferences.settle_days_dirty);
                        let valid = value
                            .trim()
                            .parse::<u16>()
                            .ok()
                            .filter(|n| (1..=90).contains(n));
                        let next = valid.map_or_else(
                            || {
                                this.state
                                    .options
                                    .project_setting(scope, "settle-days")
                                    .unwrap_or(SETTLE_DAYS)
                                    .to_owned()
                            },
                            |days| days.to_string(),
                        );
                        if value.as_ref() != next {
                            field.update(cx, |s, cx| s.set_value(next.clone(), window, cx));
                        }
                        *last_sub.borrow_mut() = next.clone();
                        // Re-entering the inherited value still creates a project override.
                        if dirty && valid.is_some() {
                            commit_settle_days(this, &next);
                        }
                        cx.notify();
                    },
                )
                .detach();
                cx.observe_in(&input, window, move |this, field, _, cx| {
                    if this.preferences.inputs.get("settle-days") != Some(&field) {
                        return;
                    }
                    let value = field.read(cx).value().to_string();
                    let prev = last_obs.borrow().clone();
                    if value == prev {
                        return;
                    }
                    *last_obs.borrow_mut() = value.clone();
                    if this.preferences.settle_days_dirty
                        && prev.trim().parse::<i32>().is_ok()
                        && let Some(days) = value
                            .trim()
                            .parse::<u16>()
                            .ok()
                            .filter(|n| (1..=90).contains(n))
                    {
                        commit_settle_days(this, &days.to_string());
                        cx.notify();
                    }
                })
                .detach();
                self.preferences.inputs.insert("settle-days", input.clone());
                input
            };
            let focused = input.read(cx).focus_handle(cx).is_focused(window);
            let border = if focused {
                self.settings_accent()
            } else if self.state.options.light {
                self.edge()
            } else {
                rgb(0x2a2a2a)
            };
            rows.push(
                self.thread_row(
                    ("settle-days", "Days of inactivity before auto-settle"),
                    "Any new activity un-settles a thread automatically.",
                    row()
                        .w(px(96.))
                        .when(self.preferences.phone, |s| s.w_full())
                        .h(px(if self.preferences.phone { 32. } else { 28. }))
                        .rounded(px(8.))
                        .border_1()
                        .border_color(border)
                        .when(focused, |s| s.shadow(self.environment_input_ring()))
                        .bg(self.surface())
                        .child(
                            Input::new(&input)
                                .aria_label("Days of inactivity before auto-settle")
                                .appearance(false)
                                .bordered(false)
                                .w_full()
                                .h(px(if self.preferences.phone { 30. } else { 26. }))
                                .text_size(px(if self.preferences.phone { 16. } else { 14. })),
                        ),
                    days_reset,
                    window,
                    cx,
                ),
            );
            let keep = self.thread_preference("keep-pr", "false") == "true";
            rows.push(
                self.thread_row(
                    ("keep-pr", "Keep threads with a PR"),
                    "Inactivity does not settle threads with a pull request. Merge and close still do.",
                    self.settings_click("keep-pr", cx, move |this, w, cx| {
                        this.apply_setting("keep-pr", if keep { "false" } else { "true" }, w, cx)
                    })
                    .tab_index(0)
                    .aria_label("Keep threads with a PR")
                    .focus_visible(|s| s.shadow(self.inset_focus_ring(0.)))
                    .h(px(if self.preferences.phone { 22. } else { 18. }))
                    .rounded_full()
                    .child(self.toggle_track(keep)),
                    if scoped || keep {
                        self.thread_reset("keep-pr", cx)
                    } else {
                        None
                    },window, cx,
                ),
            );
        }
        self.section("Auto-settle", rows)
    }

    pub(super) fn thread_preferences(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Div> {
        let settle = self.auto_settle(window, cx);
        let mut generation = vec![
            self.title_model_row(window, cx),
            self.advanced("text-generation", "Advanced", cx),
        ];
        if self.preferences.expanded.contains("text-generation") {
            let instructions = self.title_area(window, cx);
            let streaming =
                self.thread_preference("response-streaming", "Show finished paragraphs");
            generation.push(self.settings_destination(instructions, "Thread title instructions"));
            generation.push(self.thread_row(
                ("response-streaming", "Response streaming"),
                match streaming {
                    "Wait for the full response" => {
                        "Text appears once the agent finishes its turn."
                    }
                    "Show finished paragraphs" => {
                        "Each paragraph or code block appears as soon as it is complete."
                    }
                    _ => "Show text as the agent sends it.",
                },
                self.choice(
                    "response-streaming",
                    streaming,
                    &["Wait for the full response", "Show finished paragraphs"],
                    224.,
                    cx,
                ),
                self.thread_reset("response-streaming", cx),
                window,
                cx,
            ));
        }
        let projects = self.new_projects_section(window, cx);
        let defaults = self.new_threads_section(window, cx);
        let mut sections = vec![self.scope_row(false, cx), projects, defaults];
        if self.preferences.scope.is_none() {
            sections.push(self.snooze_editor(window, cx));
        }
        sections.extend([
            self.section("Usage limits",vec![
                self.usage_limit_option("resume-usage","Resume after usage limits","Automatically resume threads when their usage limits reset. You can cancel auto-resume in each thread.",window,cx),
                self.usage_limit_option("snooze-usage","Snooze until limits reset","Snooze threads until their usage limits reset. Enable auto-resume to continue the agent after the reset.",window,cx)
            ]),
            settle,
            self.section("Text generation",generation)]);
        sections
    }
}
