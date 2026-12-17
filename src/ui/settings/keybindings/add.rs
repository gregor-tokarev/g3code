use super::*;

pub(super) struct CommandList {
    field: Entity<InputState>,
    scroll: ScrollHandle,
    trigger: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
    cursor: usize,
    initial_cursor: usize,
    keyboard: bool,
}

type Command = (&'static str, &'static str);
fn commands(filter: &str, cite: bool) -> Vec<Command> {
    let query = normalized(filter);
    let mut listed = HashSet::new();
    let mut result = shortcuts::COMMANDS
        .iter()
        .filter(|(id, _, _)| {
            !matches!(*id, "settings.open" | "thread.rename")
                && (*id != "chat.citeSelection" || cite)
                && listed.insert(shortcuts::external_command(id))
        })
        .map(|&(id, name, _)| (id, shortcuts::binding_label(id, name)))
        .filter(|(id, label)| {
            query.is_empty()
                || normalized(&format!("{} {label}", shortcuts::external_command(id)))
                    .contains(&query)
        })
        .collect::<Vec<_>>();
    result.sort_by_cached_key(|(id, label)| {
        let (label, rank) = command_order(id, label);
        (label.to_lowercase(), rank)
    });
    result
}

impl Workspace {
    fn cite_enabled(&self) -> bool {
        !self.binding("chat.citeSelection").is_empty()
            || self
                .state
                .options
                .shortcut_rules
                .iter()
                .any(|r| r.command == "chat.citeSelection")
    }

    pub(super) fn open_command_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.recording = None;
        self.preferences.keys.close();
        let field = cx.new(|cx| InputState::new(window, cx).placeholder("Search"));
        cx.subscribe(&field, |this, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change)
                && let Some(list) = &mut this.preferences.keys.command_list
                && list.field == input
            {
                let query = input.read(cx).value();
                list.keyboard = !query.is_empty();
                list.cursor = if query.is_empty() {
                    list.initial_cursor
                } else {
                    0
                };
                list.scroll.scroll_to_item(0);
                cx.notify();
            }
        })
        .detach();
        field.update(cx, |s, cx| s.focus(window, cx));
        let selected = self.preferences.keys.command;
        let cursor = commands("", self.cite_enabled())
            .iter()
            .position(|(id, _)| Some(*id) == selected);
        self.preferences.keys.command_list = Some(CommandList {
            field,
            cursor: cursor.unwrap_or(0),
            initial_cursor: cursor.unwrap_or(0),
            trigger: Default::default(),
            scroll: ScrollHandle::new(),
            keyboard: false,
        });
    }

    fn choose_binding_command(
        &mut self,
        id: Option<&'static str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.preferences.keys.command_list = None;
        if let Some(id) = id {
            self.preferences.keys.command = Some(id);
        }
        if let Some(focus) = &self.preferences.keys.command_target {
            focus.focus(window, cx);
        }
        cx.notify();
    }

    pub(super) fn command_list_key(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let cite = self.cite_enabled();
        let Some(picker) = &mut self.preferences.keys.command_list else {
            return false;
        };
        let entries = commands(&picker.field.read(cx).value(), cite);
        match key {
            "escape" | "tab" => self.choose_binding_command(None, window, cx),
            "enter" => {
                let selected = entries.get(picker.cursor).map(|v| v.0);
                if selected.is_some() {
                    self.choose_binding_command(selected, window, cx);
                }
            }
            "down" | "up" if !entries.is_empty() => {
                let unselected = !picker.keyboard && self.preferences.keys.command.is_none();
                picker.keyboard = true;
                if unselected {
                    picker.cursor = if key == "down" { 0 } else { entries.len() - 1 };
                } else {
                    picker.cursor = (picker.cursor
                        + if key == "down" { 1 } else { entries.len() - 1 })
                        % entries.len();
                }
                picker.scroll.scroll_to_item(picker.cursor);
                cx.notify();
            }
            _ => return false,
        }
        true
    }

    fn command_list_view(
        &self,
        list: &CommandList,
        height: Pixels,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let query = list.field.read(cx).value();
        let entries = commands(&query, self.cite_enabled());
        let phone = self.preferences.phone;
        let overflow =
            entries.len() as f32 * if phone { 32. } else { 28. } > unscale_px(height - px(53.));
        let mut rows = col()
            .id("command-results")
            .track_scroll(&list.scroll)
            .overflow_y_scroll()
            .min_h_0()
            .w_full()
            .max_h((height - px(53.)).max(px(32.)));
        if entries.is_empty() {
            rows = rows.child(
                div()
                    .py(px(4.))
                    .line_height(px(if phone { 24. } else { 20. }))
                    .text_color(self.dim())
                    .text_center()
                    .child("No results found."),
            );
        }
        for (i, (command, title)) in entries.into_iter().enumerate() {
            let same = |id| shortcuts::external_command(id) == shortcuts::external_command(command);
            let mut chords = shortcuts::COMMANDS
                .iter()
                .filter(|(id, _, _)| same(id) && self.when_for(BindingId::primary(id)) != "false")
                .map(|(id, _, _)| self.binding(id))
                .collect::<Vec<_>>();
            chords.extend(
                self.state
                    .options
                    .shortcut_rules
                    .iter()
                    .filter(|r| r.slot != 0 && r.when != "false")
                    .filter_map(|r| {
                        BindingId::of(r)
                            .filter(|b| same(b.command))
                            .map(|_| r.key.as_str())
                    }),
            );
            chords.sort_by_cached_key(|key| shortcut_input(key));
            let selected = self.preferences.keys.command == Some(command);
            let active = list.cursor == i && (list.keyboard || !query.is_empty());
            rows = rows.child(
                self.settings_click(format!("key-option-{command}"), cx, move |this, w, cx| {
                    this.choose_binding_command(Some(command), w, cx)
                })
                .h_auto()
                .min_h(px(if phone { 32. } else { 28. }))
                .px(px(8.))
                .py(px(4.))
                .justify_start()
                .font_weight(FontWeight::NORMAL)
                .rounded(px(4.))
                .gap(px(12.))
                .when(selected, |r| r.bg(self.fg().opacity(0.075)))
                .when(active, |r| r.bg(self.fg().opacity(0.1)))
                .on_mouse_move(cx.listener(move |this, _, _, cx| {
                    if let Some(menu) = &mut this.preferences.keys.command_list
                        && (menu.cursor != i || !menu.keyboard)
                    {
                        menu.cursor = i;
                        menu.keyboard = true;
                        cx.notify();
                    }
                }))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .whitespace_normal()
                        .line_height(px(if phone { 24. } else { 20. }))
                        .child(title),
                )
                .child(col().flex_none().gap(px(4.)).items_end().children(
                    chords.into_iter().filter(|c| !c.is_empty()).map(|key| {
                        small()
                            .bg(self.fg().opacity(0.07))
                            .text_color(self.dim())
                            .font_weight(weight())
                            .rounded(px(4.))
                            .px(px(4.))
                            .line_height(px(20.))
                            .child(shortcut_label(key))
                    }),
                )),
            );
        }
        col()
            .id("key-command-options")
            .occlude()
            .w(px(384.))
            .when(phone, |s| s.text_size(px(16.)))
            .bg(self.surface())
            .border_1()
            .border_color(self.fg().opacity(0.1))
            .rounded(px(8.))
            .shadow_lg()
            .p(px(4.))
            .gap(px(4.))
            .child(
                row()
                    .flex_none()
                    .mx(px(8.))
                    .h(px(39.))
                    .text_size(px(14.))
                    .border_b_1()
                    .border_color(self.settings_accent())
                    .child(icon("search").size(px(14.)).text_color(self.dim()))
                    .child(
                        Input::new(&list.field)
                            .pl(px(5.))
                            .appearance(false)
                            .bordered(false)
                            .flex_1(),
                    ),
            )
            .child(
                col()
                    .relative()
                    .min_h_0()
                    .child(rows)
                    .when(overflow, |s| s.child(settings_scrollbar(&list.scroll))),
            )
    }

    pub(super) fn new_binding_row(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let id = BindingId::NEW;
        let phone = self.preferences.phone;
        let height = px(if phone { 32. } else { 28. });
        let target = self
            .preferences
            .keys
            .command_target
            .get_or_insert_with(|| cx.focus_handle().tab_stop(true))
            .clone();
        let capture = self.binding_target(id, window, cx);
        let current = &self.preferences.keys;
        let command = current
            .command
            .and_then(|name| shortcuts::COMMANDS.iter().find(|c| c.0 == name));
        let key = current.keys.get(&id);
        let recording = self.recording == Some(id);
        let placeholder = if recording {
            key.is_none() || current.refocused == Some(id)
        } else {
            capture.is_focused(window) && !current.cancelled_new
        };
        let valid = command.is_some() && key.is_some_and(|k| !k.is_empty());
        let mut trigger = self
            .settings_button("new-command", cx, |this, w, cx| {
                this.open_command_list(w, cx)
            })
            .track_focus(&target)
            .tab_index(0)
            .focus_visible(|s| {
                s.border_color(self.settings_accent())
                    .shadow(self.keybinding_ring())
            })
            .relative()
            .justify_start()
            .w(px(224.))
            .h(height)
            .when(phone, |s| s.text_size(px(16.)))
            .font_weight(FontWeight::NORMAL)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(command.map_or("Command", |c| shortcuts::binding_label(c.0, c.1))),
            )
            .child(icon("chevron-down").size(px(12.)).text_color(self.dim()));
        if let Some(menu) = &current.command_list {
            // Add inserts the trigger and opens the menu on the same frame.
            // Measure after wrapping. Decide the side using the full menu
            // height so typing a shorter search does not move it across the row.
            let bounds = menu.trigger.get();
            let metrics = menu.trigger.clone();
            let weak = cx.weak_entity();
            trigger = trigger.child(
                canvas(
                    move |b, w, _| {
                        if metrics.replace(b) != b {
                            w.on_next_frame(move |_, cx| {
                                let _ = weak.update(cx, |_, cx| cx.notify());
                            });
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            );
            let viewport = window.viewport_size();
            let below = viewport.height - bounds.bottom() - px(9.);
            let above = bounds.top() - px(9.);
            let flip = below < px(370.) && above > below;
            let available = if flip { above } else { below };
            let list = self.command_list_view(menu, available.min(px(370.)), cx);
            let left = if viewport.width < px(406.) {
                px(5.)
            } else {
                bounds.left() - px(1.)
            };
            let origin = if flip {
                Anchor::BottomLeft
            } else {
                Anchor::TopLeft
            };
            trigger = trigger.child(
                deferred(
                    div().absolute().top_0().left_0().child(
                        anchored()
                            .anchor(origin)
                            .position(point(
                                left,
                                if flip {
                                    bounds.top() - px(5.)
                                } else {
                                    bounds.bottom() + px(5.)
                                },
                            ))
                            .snap_to_window_with_margin(px(5.))
                            .child(list),
                    ),
                )
                .priority(5),
            );
        }
        let entry = self
            .settings_control("new-binding-key", cx, move |this, w, cx| {
                this.preferences.keys.cancelled_new = false;
                this.act(Act::Record(id), w, cx)
            })
            .border_1()
            .border_color(self.fg().opacity(0.17))
            .bg(self.surface())
            .track_focus(&capture)
            .tab_index(0)
            .when(capture.is_focused(window) && !current.cancelled_new, |s| {
                s.border_color(self.settings_accent())
                    .shadow(self.keybinding_ring())
            })
            .aria_label("Keybinding for new keybinding")
            .justify_start()
            .font_family(MONO)
            .font_weight(FontWeight::NORMAL)
            .w(px(176.))
            .h(height)
            .when(phone, |s| s.text_size(px(16.)))
            .px(px(9.))
            .when(recording, |s| {
                s.border_color(self.settings_accent())
                    .shadow(self.keybinding_ring())
                    .on_mouse_down_out(cx.listener(move |this, _, _, cx| {
                        if this.recording == Some(id) {
                            this.recording = None;
                            cx.notify();
                        }
                    }))
            })
            .when(placeholder || key.is_none(), |s| s.text_color(self.dim()))
            .child(div().min_w_0().truncate().child(if placeholder {
                "Press shortcut".into()
            } else {
                key.map_or_else(|| "Unassigned".into(), |k| shortcut_input(k))
            }));
        let save = self.binding_save(id, valid, cx);
        let cancel = self
            .settings_click("cancel-new-binding", cx, move |this, _, _| {
                this.preferences.keys.reset_row(id);
                this.recording = None;
            })
            .aria_label("Cancel new keybinding")
            .track_focus(&self.area_focus.navigation["cancel-new-binding"])
            .tab_index(0)
            .focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
            .size(height)
            .child(icon("x").size(px(14.)).text_color(self.dim()));
        let cancel = self.with_hint(cancel, "cancel-new-binding", "Cancel".into(), true, cx);
        // The command, capture field and action buttons together take more
        // room than a single setting. Keep the label and When control clear.
        let stacked = self.preferences.row_width < 656.;
        self.setting_layout()
            .when(stacked, |s| s.flex_col().items_start().gap(px(12.)))
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(4.))
                    .when(stacked, |s| s.w_full().flex_none())
                    .child(
                        div()
                            .font_weight(weight())
                            .min_w(px(80.))
                            .child("New keybinding"),
                    )
                    .child(self.when_control(id, window, cx)),
            )
            .child(
                row()
                    .gap(px(8.))
                    .flex_wrap()
                    .max_w_full()
                    .child(trigger)
                    .children(self.shortcut_warning(id, cx))
                    .child(entry)
                    .child(save)
                    .child(cancel),
            )
    }
}
