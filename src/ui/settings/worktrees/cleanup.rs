use super::*;

const MODE: &str = "cleanup-mode";
const INACTIVE: &str = "cleanup-inactive";
const SETTLED: &str = "cleanup-settled";
const KEEP: &str = "cleanup-keep";

pub(super) struct Age {
    field: Entity<InputState>,
    edited: bool,
}

impl Workspace {
    pub(in crate::ui::settings) fn set_cleanup(&mut self, key: &str, value: Option<&str>) {
        if self.state.client_scopes.is_some() {
            self.toast = Some("Only the environment owner can change worktree cleanup.".into());
            return;
        }
        if key == MODE {
            self.preferences.cleanup.ages.clear();
        }
        self.request(Request::SetCleanup(
            self.preferences.scope,
            key.to_owned(),
            value.map(str::to_owned),
        ));
    }

    fn cleanup_value<'a>(&'a self, key: &str, fallback: &'a str) -> &'a str {
        self.state
            .options
            .cleanup_setting(self.preferences.scope, key, fallback)
    }

    fn cleanup_toggle(
        &self,
        key: &'static str,
        label: &'static str,
        detail: &'static str,
        cx: &Context<Self>,
    ) -> Div {
        let enabled = self.cleanup_value(key, "false") == "true";
        let focused =
            self.preferences.row_focus.as_ref().is_some_and(|handle| {
                *handle == self.preferences.discovery.control(&key.into(), cx)
            });
        self.settings_row(
            label,
            detail,
            self.settings_control(key, cx, move |this, _, _| {
                this.set_cleanup(key, Some(if enabled { "false" } else { "true" }));
            })
            .aria_label(label)
            .child(
                self.toggle_track(enabled)
                    .when(focused, |s| s.shadow(self.inset_focus_ring(1.))),
            ),
        )
    }

    fn edit_age(
        &mut self,
        key: &'static str,
        days: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        let field = cx.new(|cx| InputState::new(window, cx).default_value(days.to_string()));
        cx.subscribe_in(
            &field,
            window,
            move |this, field, event: &InputEvent, window, cx| {
                let Some(editor) = this.preferences.cleanup.ages.get_mut(key) else {
                    return;
                };
                if editor.field != *field {
                    return;
                }
                match event {
                    InputEvent::Change => editor.edited = true,
                    InputEvent::PressEnter { .. } | InputEvent::Blur => {
                        let submit =
                            editor.edited || matches!(event, InputEvent::PressEnter { .. });
                        let parsed = field.read(cx).value().trim().parse::<i64>().ok();
                        this.preferences.cleanup.ages.remove(key);
                        if submit && let Some(value) = parsed {
                            let days = value.clamp(i64::from(key != SETTLED), 3650).to_string();
                            if days != this.cleanup_value(key, "Off") {
                                this.set_cleanup(key, Some(&days));
                            }
                        }
                        if matches!(event, InputEvent::PressEnter { .. }) {
                            this.focus.focus(window, cx);
                        }
                    }
                    _ => {}
                }
                cx.notify();
            },
        )
        .detach();
        self.preferences.cleanup.ages.insert(
            key,
            Age {
                field: field.clone(),
                edited: false,
            },
        );
        field
    }

    fn step_age(
        &mut self,
        key: &'static str,
        delta: i64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(age) = self.preferences.cleanup.ages.get_mut(key) else {
            return;
        };
        let new = (age
            .field
            .read(cx)
            .value()
            .parse::<i64>()
            .unwrap_or(0)
            .saturating_add(delta))
        .clamp(i64::from(key != SETTLED), 3650);
        age.edited = true;
        age.field.update(cx, |s, cx| {
            s.set_value(new.to_string(), window, cx);
            s.focus(window, cx);
        });
        cx.notify();
    }

    pub(in crate::ui::settings) fn cleanup_key(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((&name, age)) = self
            .preferences
            .cleanup
            .ages
            .iter()
            .find(|(_, age)| age.field.read(cx).focus_handle(cx).is_focused(window))
        else {
            return false;
        };
        match key {
            "escape" if age.edited || self.cleanup_value(name, "Off") == "Off" => {
                self.preferences.cleanup.ages.remove(name);
                self.focus.focus(window, cx);
                cx.notify();
            }
            "up" | "down" => self.step_age(name, if key == "up" { 1 } else { -1 }, window, cx),
            _ => return false,
        }
        true
    }

    fn age_row(
        &mut self,
        key: &'static str,
        label: &'static str,
        detail: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let saved = self.cleanup_value(key, "Off").parse::<u32>().ok();
        let field = self
            .preferences
            .cleanup
            .ages
            .get(key)
            .map(|a| a.field.clone())
            .or_else(|| saved.map(|days| self.edit_age(key, days, window, cx)));
        let enabled = field.is_some();
        let mut tools = row().gap(px(12.)).flex_none();
        if let Some(field) = field {
            let focused = field.read(cx).focus_handle(cx).is_focused(window);
            let step = |delta| {
                row()
                    .id(format!("step-{key}-{delta}"))
                    .size(px(28.))
                    .justify_center()
                    .cursor_pointer()
                    .aria_label(format!(
                        "{} {label}",
                        if delta > 0 { "Increase" } else { "Decrease" }
                    ))
                    .hover(|s| s.bg(self.over()))
                    .child(icon(if delta > 0 { "plus" } else { "minus" }).size(px(14.)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, win, cx| {
                            win.prevent_default();
                            cx.stop_propagation();
                            this.step_age(key, delta, win, cx);
                        }),
                    )
            };
            let singular = field.read(cx).value().as_ref() == "1";
            tools = tools.child(
                row()
                    .flex_none()
                    .rounded(px(8.))
                    .h(px(28.))
                    .overflow_hidden()
                    .border_1()
                    .border_color(if focused {
                        self.settings_accent()
                    } else {
                        self.edge()
                    })
                    .bg(self.surface())
                    .child(step(-1))
                    .child(
                        Input::new(&field)
                            .appearance(false)
                            .bordered(false)
                            .aria_label(format!("{label} in days"))
                            .text_right()
                            .text_size(px(14.))
                            .w(px(48.))
                            .h(px(26.)),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .line_height(px(16.))
                            .pr(px(8.))
                            .child(if singular { "day" } else { "days" }),
                    )
                    .child(step(1)),
            );
        } else {
            tools = tools.child(small().text_color(self.dim()).child("Off"));
        }
        let toggle = row()
            .id(key)
            .aria_label(label)
            .cursor_pointer()
            .h(px(28.))
            .on_mouse_down(MouseButton::Left, |_, w, cx| {
                w.prevent_default();
                cx.stop_propagation();
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                if this.state.client_scopes.is_some() {
                    return;
                }
                if enabled {
                    this.preferences.cleanup.ages.remove(key);
                    if saved.is_some() {
                        this.set_cleanup(key, Some("Off"));
                    }
                    this.focus.focus(window, cx);
                } else {
                    let input = this.edit_age(key, 8, window, cx);
                    input.update(cx, |s, cx| s.focus(window, cx));
                }
                cx.stop_propagation();
                cx.notify();
            }))
            .child(self.toggle_track(enabled));
        self.settings_row(label, detail, tools.child(toggle))
    }

    pub(super) fn cleanup_section(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let mut rows = vec![];
        let mode = self.cleanup_value(MODE, "Inherit");
        if self.preferences.scope.is_some() {
            let detail = match mode {
                "Off" => "Keep this project's worktrees until you delete them manually.",
                "Custom" => "Use these rules for this project.",
                _ => "Use each machine's worktree cleanup settings.",
            };
            let reset = (mode != "Inherit").then(|| {
                self.settings_click("reset-cleanup-mode", cx, |this, _, _| {
                    this.set_cleanup(MODE, None)
                })
                .aria_label("Reset automatic worktree cleanup to inherit")
                .size(px(18.))
                .child(icon("undo-2").size(px(12.)).text_color(self.dim()))
            });
            rows.push(self.thread_row(
                (MODE, "Automatic worktree cleanup"),
                detail,
                self.choice(MODE, mode, &["Inherit", "Off", "Custom"], 160., cx),
                reset,
                window,
                cx,
            ));
            if mode != "Custom" {
                return self.section("Cleanup", rows);
            }
        }
        rows.push(self.cleanup_toggle("cleanup-deleted","Delete worktrees with deleted threads","Remove unused worktrees when active or archived threads are deleted. Worktrees with local changes are kept.",cx));
        rows.push(self.cleanup_toggle("cleanup-merged","Delete merged worktrees","Remove worktrees whose pull request is merged and whose commits are included in the default branch.",cx));
        rows.push(self.age_row(INACTIVE,"Delete inactive worktrees","Remove worktrees after their threads have been inactive for this many days. Branches and thread history are kept.",window,cx));
        rows.push(self.advanced("more-cleanup", "Advanced", cx));
        if self.preferences.expanded.contains("more-cleanup") {
            rows.push(self.age_row(SETTLED,"Delete settled worktrees","Remove worktrees this many days after their thread settles. Set 0 days to remove them at the next cleanup. Branches and thread history are kept.",window,cx));
            rows.push(self.cleanup_toggle(
                "cleanup-unchanged",
                "Delete unchanged worktrees",
                "Remove worktrees with no commits beyond the default branch.",
                cx,
            ));
            let keep = self.cleanup_value(KEEP, "Uncommitted changes");
            let detail = match keep {
                "Any local files" => "Includes ignored files.",
                "Edited tracked files" => "Keeps tracked edits. Git may also keep untracked files.",
                _ => "Keeps edits and untracked files. Deletes ignored files, including .env.",
            };
            rows.push(self.settings_row(
                "Keep worktrees with local changes",
                detail,
                self.choice(
                    KEEP,
                    keep,
                    &[
                        "Any local files",
                        "Uncommitted changes",
                        "Edited tracked files",
                    ],
                    185.,
                    cx,
                ),
            ));
        }
        self.section("Cleanup", rows)
    }
}
