use super::*;
use Condition::{Group, Not, Variable};

pub(super) struct Editor {
    pub(super) id: BindingId,
    input: Entity<InputState>,
    scroll: ScrollHandle,
    picker: Option<Choice>,
    above: bool,
    available: Pixels,
    first: FocusHandle,
}

struct Choice {
    path: Vec<usize>,
    entries: Vec<String>,
    cursor: usize,
    scroll: ScrollHandle,
}

#[derive(Clone)]
enum Edit {
    Append(bool),
    Remove,
    Invert,
    Select(String),
}

fn default_node(group: bool) -> Condition {
    let first = Variable("terminalFocus".into());
    if group {
        Group {
            any: true,
            children: vec![first.clone(), Not(Box::new(first))],
        }
    } else {
        first
    }
}

fn edit_tree(node: Condition, path: &[usize], edit: Edit) -> Option<Condition> {
    if let Some((&index, rest)) = path.split_first() {
        return match node {
            Group { any, mut children } if index < children.len() => {
                if let Some(next) = edit_tree(children.remove(index), rest, edit) {
                    children.insert(index, next);
                }
                if children.len() < 2 {
                    children.pop()
                } else {
                    Some(Group { any, children })
                }
            }
            Not(child) => edit_tree(*child, rest, edit).map(|ch| Not(Box::new(ch))),
            other => Some(other),
        };
    }
    Some(match edit {
        Edit::Remove => return None,
        Edit::Append(group) => {
            if let Group { any, mut children } = node {
                let mut child = default_node(group);
                if let Group { any: child_op, .. } = &mut child {
                    *child_op = !any
                }
                children.push(child);
                Group { any, children }
            } else {
                Group {
                    any: false,
                    children: vec![node, default_node(group)],
                }
            }
        }
        Edit::Invert => match node {
            Not(inner) => *inner,
            other => Not(Box::new(other)),
        },
        Edit::Select(value) => match node {
            Group { children, .. } => Group {
                any: value == "or",
                children,
            },
            Not(_) => Not(Box::new(Variable(value))),
            _ => Variable(value),
        },
    })
}

impl Workspace {
    pub(super) fn open_condition(
        &mut self,
        id: BindingId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = self
            .preferences
            .keys
            .expression(id)
            .unwrap_or_else(|| self.when_for(id))
            .to_owned();
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Always")
                .default_value(text)
        });
        cx.subscribe_in(
            &input,
            window,
            move |this, input, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Focus) && window.last_input_was_keyboard() {
                    input.update(cx, |s, cx| s.select_all(window, cx));
                }
                if !matches!(event, InputEvent::Change) {
                    return;
                }
                let ed = &mut this.preferences.keys;
                if let Some(editor) = &mut ed.condition
                    && editor.input == *input
                {
                    editor.picker = None;
                    match Condition::parse(&input.read(cx).value()) {
                        Ok(tree) => {
                            ed.invalid_when.remove(&id);
                            ed.expressions
                                .insert(id, tree.map(|v| v.to_string()).unwrap_or_default());
                        }
                        Err(()) => {
                            ed.invalid_when.insert(id);
                        }
                    }
                    cx.notify();
                }
            },
        )
        .detach();
        self.recording = None;
        self.preferences.keys.close();
        let top = self
            .preferences
            .keys
            .conditions
            .get(&id)
            .map_or_else(|| window.mouse_position().y - px(10.), |(_, y)| y.get());
        let bottom = window.viewport_size().height - top - px(31.);
        let above = top > bottom
            && bottom
                < px(if self.when_for(id).contains(['&', '|']) {
                    270.
                } else {
                    170.
                });
        let first = cx.focus_handle().tab_stop(true);
        if window.last_input_was_keyboard() {
            first.focus(window, cx);
        } else {
            self.focus.focus(window, cx);
        }
        self.preferences.keys.condition = Some(Editor {
            first,
            id,
            input,
            scroll: ScrollHandle::new(),
            picker: None,
            above,
            available: if above { top - px(11.) } else { bottom },
        });
    }

    fn edit_condition(
        &mut self,
        path: &[usize],
        edit: Edit,
        root: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ed = &mut self.preferences.keys;
        let Some(editor) = &mut ed.condition else {
            return;
        };
        editor.picker = None;
        let Ok(tree) = Condition::parse(&editor.input.read(cx).value()) else {
            return;
        };
        let next = match (tree, edit) {
            (Some(tree), Edit::Append(group)) if root => Some(Group {
                any: false,
                children: vec![tree, default_node(group)],
            }),
            (None, Edit::Append(group)) => Some(default_node(group)),
            (Some(tree), edit) => edit_tree(tree, path, edit),
            _ => None,
        };
        let value = next.map(|tree| tree.to_string()).unwrap_or_default();
        if Condition::parse(&value).is_err() {
            return;
        }
        ed.invalid_when.remove(&editor.id);
        ed.expressions.insert(editor.id, value.clone());
        editor
            .input
            .update(cx, |field, cx| field.set_value(value, window, cx));
        if !window.last_input_was_keyboard() {
            self.focus.focus(window, cx);
        }
        cx.notify();
    }

    pub(super) fn condition_key(
        &mut self,
        key: &str,
        win: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(editor) = &mut self.preferences.keys.condition else {
            return false;
        };
        if let Some(choice) = &mut editor.picker {
            let n = choice.entries.len();
            match key {
                "escape" | "tab" => editor.picker = None,
                "enter" | "space" => {
                    let edit = Edit::Select(choice.entries[choice.cursor].clone());
                    let path = choice.path.clone();
                    self.edit_condition(&path, edit, false, win, cx);
                }
                _ => {
                    choice.cursor = match key {
                        "up" => choice.cursor.saturating_sub(1),
                        "down" => (choice.cursor + 1).min(n - 1),
                        "home" => 0,
                        "end" => n - 1,
                        _ => choice
                            .entries
                            .iter()
                            .position(|v| v.to_lowercase().starts_with(key))
                            .unwrap_or(choice.cursor),
                    };
                    choice.scroll.scroll_to_item(choice.cursor);
                }
            }
        } else if key == "escape" {
            let id = editor.id;
            self.preferences.keys.close();
            if let Some((target, _)) = self.preferences.keys.conditions.get(&id) {
                target.focus(win, cx);
            } else {
                self.focus.focus(win, cx);
            }
        } else if key == "tab" {
            if win.modifiers().shift {
                win.focus_prev(cx);
            } else if self.focus.is_focused(win) {
                editor.first.focus(win, cx);
            } else {
                win.focus_next(cx);
            }
        } else {
            return false;
        }
        cx.notify();
        true
    }

    pub(super) fn when_control(
        &mut self,
        id: BindingId,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let (target, top) = self
            .preferences
            .keys
            .conditions
            .entry(id)
            .or_insert_with(|| (cx.focus_handle().tab_stop(true), Default::default()))
            .clone();
        let ed = &self.preferences.keys;
        let value = ed.expression(id).unwrap_or_else(|| self.when_for(id));
        let active = ed.condition.as_ref().filter(|e| e.id == id);
        let mut trigger = self
            .settings_click(format!("condition-{id}"), cx, move |this, w, cx| {
                this.open_condition(id, w, cx)
            })
            .aria_label(format!("Edit when clause for {}", id.command))
            .track_focus(&target)
            .tab_index(0)
            .focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
            .relative()
            .child(
                canvas(move |bounds, _, _| top.set(bounds.top()), |_, _, _, _| {})
                    .absolute()
                    .inset_0(),
            )
            .h(px(20.))
            .px(px(6.))
            .rounded(px(4.))
            .flex_shrink(1.)
            .min_w_0()
            .justify_start()
            .gap(px(6.))
            .font_weight(FontWeight::NORMAL)
            .when(value.is_empty(), |s| s.text_color(self.dim()))
            .when(active.is_some(), |s| s.bg(self.over()))
            .child(
                small()
                    .font_family(MONO)
                    .text_size(px(11.))
                    .min_w_0()
                    .truncate()
                    .child(if value.is_empty() { "Always" } else { value }.to_owned()),
            )
            .child(icon("chevron-down").size(px(10.)).text_color(self.dim()));
        if let Some(editor) = active {
            let top = if editor.above {
                Anchor::BottomLeft
            } else {
                Anchor::TopLeft
            };
            let popup = self.condition_popup(editor, window, cx);
            trigger = trigger.child(
                deferred(
                    div().absolute().top_0().left_0().child(
                        anchored()
                            .anchor(top)
                            .position_mode(AnchoredPositionMode::Local)
                            .offset(point(px(0.), px(if editor.above { -6. } else { 26. })))
                            .snap_to_window_with_margin(px(5.))
                            .child(popup),
                    ),
                )
                .priority(5),
            );
        }
        row()
            .min_w_0()
            .gap(px(5.))
            .h(px(24.))
            .child(
                small()
                    .flex_none()
                    .text_color(self.dim().opacity(0.7))
                    .child("When"),
            )
            .child(trigger)
    }

    fn condition_tools(&self, path: &[usize], part: &'static str, cx: &Context<Self>) -> Div {
        row().gap(px(8.)).children([false, true].map(|group| {
            let owned = path.to_vec();
            self.settings_button(
                format!("when-{part}-{path:?}-{group}"),
                cx,
                move |this, w, cx| {
                    this.edit_condition(&owned, Edit::Append(group), part != "inner", w, cx);
                },
            )
            .map(|s| {
                if !group && part == "root" {
                    s.track_focus(&self.preferences.keys.condition.as_ref().unwrap().first)
                } else {
                    s.focusable()
                }
            })
            .tab_index(0)
            .focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
            .text_size(px(12.))
            .px(px(7.))
            .w(px(if group { 67. } else { 87. }))
            .gap(px(4.))
            .rounded(px(6.))
            .when(!group && part == "empty", |s| {
                s.bg(self.settings_accent()).text_color(rgb(0xffffff))
            })
            .child(
                icon("plus")
                    .size(px(14.))
                    .text_color(if !group && part == "empty" {
                        rgb(0xffffff)
                    } else {
                        self.dim()
                    }),
            )
            .child(if group { "Group" } else { "Condition" })
        }))
    }

    fn condition_popup(
        &self,
        editor: &Editor,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let input = editor.input.read(cx);
        let focused = input.focus_handle(cx).is_focused(window);
        let tree = Condition::parse(&input.value());
        let invalid = tree.is_err();
        let error = rgb(0xff554b);
        let unknown = tree
            .as_ref()
            .is_ok_and(|expr| expr.as_ref().is_some_and(Condition::unknown));
        let width = (window.viewport_size().width - px(10.)).min(px(578.));
        let content_width = (window.viewport_size().width - px(32.)).min(px(544.));
        let mut body = col()
            .id("condition-content")
            .track_scroll(&editor.scroll)
            .overflow_y_scroll()
            .w_full()
            .min_h_0()
            .py(px(16.))
            .pl(px(16.))
            .pr((width - content_width - px(18.)).max(px(0.)))
            .gap(px(12.))
            .max_h(
                editor
                    .available
                    .max(px(145.))
                    .min(window.viewport_size().height - px(20.)),
            )
            .child(
                row()
                    .flex_none()
                    .items_start()
                    .child(div().font_weight(weight()).child("When"))
                    .child(spacer())
                    .child(
                        self.condition_tools(&[], "root", cx)
                            .when(invalid, |s| s.opacity(0.5)),
                    ),
            )
            .child(
                row()
                    .flex_none()
                    .h(px(30.))
                    .gap(px(5.))
                    .px(px(8.))
                    .rounded(px(8.))
                    .bg(self.over())
                    .when(focused, |s| {
                        let mut ring = self.keybinding_ring();
                        if invalid {
                            ring[0].color = error.opacity(0.24).into();
                        }
                        s.shadow(ring)
                    })
                    .border_1()
                    .border_color(if invalid {
                        error
                    } else if focused {
                        self.settings_accent()
                    } else {
                        self.fg().opacity(0.15)
                    })
                    .font_family(MONO)
                    .text_size(px(12.))
                    .child(
                        Input::new(&editor.input)
                            .text_size(px(12.))
                            .p_0()
                            .font_weight(FontWeight::NORMAL)
                            .appearance(false)
                            .bordered(false)
                            .flex_1(),
                    )
                    .when(unknown, |s| {
                        let tip = "G3 Code does not recognize this condition yet. It can still be saved, but it may not match unless the runtime provides it.";
                        s.child(self.with_hint(
                            row()
                                .id("when-unknown-input")
                                .aria_label("Unknown condition")
                                .child(
                                    icon("triangle-alert")
                                        .size(px(14.))
                                        .text_color(rgb(0xe9b048)),
                                ),
                            "when-unknown-input",
                            tip.into(),
                            true,
                            cx,
                        ))
                    }),
            );
        if invalid {
            body = body
                .child(
                    row()
                        .gap(px(5.))
                        .flex_none()
                        .mt(px(-6.))
                        .h(px(16.))
                        .text_size(px(11.))
                        .text_color(error)
                        .child(icon("circle-x").size(px(14.)).text_color(error))
                        .child("Use variables with !, &&, ||, and parentheses."),
                )
                .child(
                    row()
                        .flex_none()
                        .h(px(46.))
                        .justify_center()
                        .bg(self.bg())
                        .rounded(px(6.))
                        .border_1()
                        .border_color(error.opacity(0.3))
                        .text_size(px(12.))
                        .text_color(error)
                        .child("Fix the expression above to continue editing visually."),
                );
        } else if let Ok(Some(node)) = tree {
            body = body.child(self.condition_node(&node, vec![], editor, cx));
        } else {
            body = body.child(
                row()
                    .flex_none()
                    .rounded(px(6.))
                    .border_1()
                    .border_dashed()
                    .border_color(self.edge())
                    .p(px(12.))
                    .child(self.condition_tools(&[], "empty", cx)),
            );
        }
        col()
            .id("condition-editor")
            .relative()
            .occlude()
            .shadow_lg()
            .w(width)
            .border_1()
            .border_color(self.edge())
            .rounded(px(8.))
            .font_weight(FontWeight::NORMAL)
            .text_size(px(14.))
            .text_color(self.fg())
            .bg(self.surface())
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(body)
            .child(settings_scrollbar(&editor.scroll))
    }

    fn condition_node(
        &self,
        node: &Condition,
        path: Vec<usize>,
        editor: &Editor,
        cx: &Context<Self>,
    ) -> Div {
        let remove_path = path.clone();
        let label = if path.is_empty() {
            "Clear all conditions"
        } else if matches!(node, Variable(_))
            || matches!(node, Not(inner) if matches!(inner.as_ref(), Variable(_)))
        {
            "Remove condition"
        } else {
            "Remove group and its conditions"
        };
        let remove = self
            .settings_click(format!("when-remove-{path:?}"), cx, move |this, w, cx| {
                this.edit_condition(&remove_path, Edit::Remove, false, w, cx)
            })
            .focusable()
            .tab_index(0)
            .focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
            .aria_label(label)
            .size(px(28.))
            .child(icon("minus").size(px(14.)).text_color(self.dim()));
        let remove = self.with_hint(
            remove,
            format!("when-remove-{path:?}"),
            label.into(),
            true,
            cx,
        );
        let negated = matches!(node, Not(_));
        let inner = if let Not(inner) = node {
            &**inner
        } else {
            node
        };
        let card = col()
            .flex_none()
            .gap(px(8.))
            .p(px(8.))
            .rounded(px(6.))
            .border_1()
            .text_size(px(12.))
            .border_color(self.settings_line());
        if let Variable(name) = inner {
            let invert = path.clone();
            let toggle = self
                .settings_button(format!("when-not-{path:?}"), cx, move |this, w, cx| {
                    this.edit_condition(&invert, Edit::Invert, false, w, cx)
                })
                .w(px(40.))
                .rounded(px(6.))
                .focusable()
                .tab_index(0)
                .focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
                .aria_label(format!("Negate {name}"))
                .when(negated, |s| {
                    s.bg(self.over()).border_color(self.dim().opacity(0.45))
                });
            return card.bg(self.bg()).child(
                row()
                    .gap(px(8.))
                    .child(toggle.child("Not"))
                    .child(self.condition_choice(name, path, VARIABLES, editor, cx))
                    .child(remove),
            );
        }
        let mut head = row().gap(px(8.)).flex_wrap();
        let children = match node {
            Group { any, children } => {
                head = head
                    .child(self.condition_choice(
                        if *any { "or" } else { "and" },
                        path.clone(),
                        &["and", "or"],
                        editor,
                        cx,
                    ))
                    // The two controls and their gap measure just over 162px.
                    // Reserve the full width for wrapping the remove button.
                    .child(self.condition_tools(&path, "inner", cx).min_w(px(163.)));
                children.as_slice()
            }
            Not(child) => {
                let invert = path.clone();
                head = head.child(
                    self.settings_button(
                        format!("when-invert-{path:?}"),
                        cx,
                        move |this, w, cx| this.edit_condition(&invert, Edit::Invert, false, w, cx),
                    )
                    .focusable()
                    .tab_index(0)
                    .focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
                    .child("Not"),
                );
                std::slice::from_ref(child.as_ref())
            }
            Variable(_) => unreachable!(),
        };
        card.child(head.child(remove.ml_auto()))
            .children(children.iter().enumerate().map(|(i, ch)| {
                let mut nested = path.clone();
                nested.push(i);
                div()
                    .relative()
                    .flex_none()
                    .ml(px(6.))
                    .pl(px(9.))
                    .border_l_1()
                    .border_color(self.edge())
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .top(px(16.))
                            .h(px(1.))
                            .w(px(9.))
                            .bg(self.edge()),
                    )
                    .child(self.condition_node(ch, nested, editor, cx))
            }))
    }

    fn condition_choice(
        &self,
        value: &str,
        path: Vec<usize>,
        entries: &'static [&'static str],
        editor: &Editor,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let selected = entries.iter().position(|v| *v == value);
        let current = value.to_owned();
        let chosen = path.clone();
        let mut trigger = self
            .settings_button(format!("when-choice-{path:?}"), cx, move |this, w, _| {
                let Some(editor) = &mut this.preferences.keys.condition else {
                    return;
                };
                let mut entries = entries
                    .iter()
                    .copied()
                    .map(String::from)
                    .collect::<Vec<_>>();
                // The selected variable may be supplied by a newer runtime.
                // Preserve it in the list so Down reaches the first known name.
                if selected.is_none() {
                    entries.insert(0, current.clone());
                }
                let cursor = selected.unwrap_or_default();
                let scroll = ScrollHandle::new();
                scroll.scroll_to_item(cursor);
                editor.picker = Some(Choice {
                    path: chosen.clone(),
                    cursor,
                    entries,
                    scroll,
                });
                w.refresh();
            })
            .focusable()
            .tab_index(0)
            .focus_visible(|s| {
                s.border_color(self.settings_accent())
                    .shadow(self.keybinding_ring())
            })
            .relative()
            .rounded(px(6.))
            .font_weight(FontWeight::NORMAL)
            .min_w_0()
            .justify_start()
            .px(px(7.))
            .when(entries.len() == 2, |s| s.w(px(144.)).flex_shrink(1.))
            .when(entries.len() > 2, |s| s.flex_1())
            .child(div().flex_1().min_w_0().truncate().child(value.to_owned()))
            .when(!entries.contains(&value), |s| {
                let tip = "G3 Code does not recognize this condition yet. It can still be saved, but it may not match unless the runtime provides it.";
                let hint_id = format!("when-unknown-choice-{path:?}");
                s.child(self.with_hint(
                    row()
                        .id(hint_id.clone())
                        .aria_label(format!("Unknown condition: {value}"))
                        .child(
                            icon("triangle-alert")
                                .size(px(14.))
                                .text_color(rgb(0xe9b048)),
                        ),
                    hint_id,
                    tip.into(),
                    true,
                    cx,
                ))
            })
            .child(icon("chevron-down").size(px(12.)).text_color(self.dim()));
        if let Some(choice) = editor.picker.as_ref().filter(|picker| picker.path == path) {
            let phone = self.preferences.phone;
            let width = match (entries.len() == 2, phone) {
                (true, true) => 54.,
                (true, false) => 50.,
                (false, true) => 160.,
                (false, false) => 144.,
            };
            let mut list = col()
                .id("condition-options")
                .occlude()
                .w(px(width))
                .text_size(px(if phone { 16. } else { 14. }))
                .max_h(px(290.))
                .rounded(px(8.))
                .border_1()
                .border_color(self.edge())
                .p(px(4.))
                .bg(self.surface())
                .shadow_lg()
                .overflow_y_scroll()
                .track_scroll(&choice.scroll)
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    if let Some(e) = &mut this.preferences.keys.condition {
                        e.picker = None;
                    }
                    cx.notify();
                }));
            for (i, name) in choice.entries.iter().enumerate() {
                let target = path.clone();
                let value = name.clone();
                list = list.child(
                    self.settings_click(format!("option-{name}"), cx, move |this, w, cx| {
                        this.edit_condition(&target, Edit::Select(value.clone()), false, w, cx)
                    })
                    .h(px(if phone { 32. } else { 28. }))
                    .justify_start()
                    .px(px(if entries.len() == 2 { 7. } else { 8. }))
                    .font_weight(FontWeight::NORMAL)
                    .rounded(px(4.))
                    .when(i == choice.cursor, |s| s.bg(self.over()))
                    .child(
                        div()
                            .min_w_0()
                            .when(entries.len() > 2, |s| s.truncate())
                            .child(name.clone()),
                    ),
                );
            }
            trigger = trigger.child(
                deferred(
                    div().absolute().top_0().left_0().child(
                        anchored()
                            .anchor(Anchor::TopLeft)
                            .position_mode(AnchoredPositionMode::Local)
                            .attach(
                                Bounds::new(point(px(-1.), px(-1.)), size(px(0.), px(28.))),
                                Anchor::BottomLeft,
                            )
                            .offset(point(px(0.), px(4.)))
                            .snap_to_window_with_margin(px(8.))
                            .child(list),
                    ),
                )
                .priority(7),
            );
        }
        trigger
    }
}
