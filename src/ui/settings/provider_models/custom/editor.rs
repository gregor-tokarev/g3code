use super::*;

impl Workspace {
    // A compact model list scrolls independently inside the Settings page.
    // Reveal the trigger in the list first, then reveal its final position in the page.
    fn reveal_option_control(&self, control: Div, window: &Window, opening: bool) -> Div {
        let list = (window.viewport_size().width < px(1024.))
            .then(|| self.preferences.models.scroll.clone());
        let pane = if self.preferences.runtime.split {
            self.preferences.runtime.editor_scroll.clone()
        } else {
            self.preferences.scroll.clone()
        };
        control.on_children_prepainted(move |children, window, _| {
            let Some(item) = children.first() else { return };
            let mut y = item.center().y;
            for (scroll, inner) in list.iter().map(|s| (s, true)).chain([(&pane, false)]) {
                let view = scroll.bounds();
                let half = item.size.height / 2. + px(1.);
                if y - half < view.top() || y + half > view.bottom() {
                    let offset = scroll.offset();
                    // Moving one row should keep the previous choice visible.
                    // Center only an opening field or a target outside the list.
                    let margin = if inner { px(0.) } else { half };
                    let shift = if list.is_some()
                        && !opening
                        && y - half < view.bottom() + margin
                        && y + half > view.top() - margin
                    {
                        (view.top() - y + half).max(px(0.)) + (view.bottom() - y - half).min(px(0.))
                    } else {
                        view.center().y - y
                    };
                    let next = (offset.y + shift).clamp(-scroll.max_offset().y, px(0.));
                    if next != offset.y {
                        y += next - offset.y;
                        scroll.set_offset(point(offset.x, next));
                        window.on_next_frame(|w, _| w.refresh());
                    }
                }
            }
        })
    }

    fn custom_select_focus(&self, which: Popup, cx: &App) -> FocusHandle {
        self.preferences
            .discovery
            .control(&format!("select-option-{which:?}").into(), cx)
    }

    fn edit_option(&mut self, op: impl FnOnce(&mut ModelForm)) {
        if let Some(form) = self.preferences.models.form.as_mut() {
            form.error = None;
            form.popup = None;
            op(form);
        }
    }

    fn custom_choices(&self, p: &Provider, which: Popup) -> Vec<(String, String)> {
        match which {
            Popup::Copy => editor_models(p)
                .iter()
                .filter(|model| !built_in(p, model).is_empty())
                .map(|model| (model.clone(), self.catalog_label(p, model)))
                .collect(),
            Popup::Id(_) => presets(p.driver_name())
                .into_iter()
                .map(|d| (d.id, d.label))
                .chain([("".into(), "Custom…".into())])
                .collect(),
            Popup::Kind(_) => vec![
                ("select".into(), "Choices".into()),
                ("boolean".into(), "Toggle".into()),
            ],
        }
    }

    fn choose_custom_option(
        &mut self,
        which: Popup,
        index: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(form) = self.preferences.models.form.as_ref() else {
            return;
        };
        let Some(provider) = self
            .state
            .providers
            .iter()
            .find(|p| p.name == form.provider)
        else {
            return;
        };
        let values = self.custom_choices(provider, which);
        let Some((id, _)) = values.get(index) else {
            return;
        };
        match which {
            Popup::Copy => {
                let options = built_in(provider, id)
                    .into_iter()
                    .map(|d| Draft::new(d, w, cx))
                    .collect();
                self.edit_option(|form| form.options = options);
            }
            Popup::Id(n) => {
                if let Some(preset) = presets(provider.driver_name())
                    .into_iter()
                    .find(|d| &d.id == id)
                {
                    let draft = Draft::new(preset, w, cx);
                    self.edit_option(|form| form.options[n] = draft);
                } else {
                    self.edit_option(|form| {
                        form.options[n]
                            .id
                            .update(cx, |s, cx| s.set_value("", w, cx))
                    });
                }
            }
            Popup::Kind(n) => self.edit_option(|form| form.options[n].toggle = id == "boolean"),
        }
        self.custom_select_focus(which, cx).focus(w, cx);
        cx.notify();
    }

    pub(in crate::ui::settings) fn custom_model_key(
        &mut self,
        key: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.preferences.dialog.is_some()
            || self.preferences.picker.is_some()
            || self.preferences.provider_color.is_some()
        {
            return false;
        }
        if key == "escape" {
            if let Some(filter) = self.preferences.inputs.get("filter-models")
                && filter.read(cx).focus_handle(cx).is_focused(w)
                && !filter.read(cx).value().is_empty()
            {
                filter.update(cx, |state, cx| state.set_value("", w, cx));
                cx.notify();
                return true;
            }
            if let Some(add) = &self.preferences.models.adding
                && (self.preferences.models.form.is_none()
                    || add.field.read(cx).focus_handle(cx).is_focused(w))
            {
                self.preferences.models.adding = None;
                self.focus.focus(w, cx);
                cx.notify();
                return true;
            }
        }
        let Some(form) = self.preferences.models.form.as_ref() else {
            return false;
        };
        let Some(which) = form.popup else {
            if key != "escape" {
                return false;
            }
            if w.viewport_size().width >= px(1024.)
                && let Some(focus) = self
                    .after_model_editor(form, w, cx)
                    .or_else(|| self.add_variable_focus(cx))
            {
                self.preferences.models.form = None;
                focus.focus(w, cx);
            } else {
                self.close_custom_editor(w, cx);
            }
            cx.notify();
            return true;
        };
        let Some(p) = self
            .state
            .providers
            .iter()
            .find(|p| p.name == form.provider)
        else {
            return false;
        };
        let len = self.custom_choices(p, which).len();
        let form = self.preferences.models.form.as_mut().unwrap();
        match key {
            "escape" | "tab" => {
                form.popup = None;
                self.custom_select_focus(which, cx).focus(w, cx);
                // Shift+Tab exits to the button, Tab continues to the next
                // field. No selection is committed in either direction.
                if key == "tab" && !w.modifiers().shift {
                    w.focus_next(cx);
                }
                cx.notify();
                return true;
            }
            "home" if len > 0 => form.cursor = Some(0),
            "end" if len > 0 => form.cursor = Some(len - 1),
            "up" if len > 0 => {
                form.cursor = Some(
                    form.cursor
                        .map_or(len - 1, |i| i.saturating_sub(1).min(len - 1)),
                );
            }
            "down" if len > 0 => {
                form.cursor = Some(form.cursor.map_or(0, |i| (i + 1).min(len - 1)));
            }
            "enter" | "space" => {
                if let Some(index) = form.cursor {
                    self.choose_custom_option(which, index, w, cx);
                }
                return true;
            }
            _ => return false,
        }
        if let Some(i) = form.cursor {
            form.scroll.scroll_to_item(i);
        }
        cx.notify();
        true
    }

    fn option_select(
        &self,
        p: &Provider,
        form: &ModelForm,
        which: Popup,
        label: String,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let (width, tip) = match which {
            Popup::Copy => (176., "Copy options from a built-in model"),
            Popup::Id(_) => (160., "Option id"),
            Popup::Kind(_) => (144., "Option type"),
        };
        let open = form.popup == Some(which);
        let initial = match which {
            // Copy from… is a placeholder. Wait until a choice is highlighted.
            Popup::Copy => None,
            Popup::Id(_) => {
                let presets = presets(p.driver_name());
                Some(
                    presets
                        .iter()
                        .position(|v| v.id == label)
                        .unwrap_or(presets.len()),
                )
            }
            Popup::Kind(n) => Some(usize::from(form.options[n].toggle)),
        };
        let focus = self.custom_select_focus(which, cx);
        let target = focus.clone();
        let trigger = self
            .settings_button(
                format!("select-option-{which:?}"),
                cx,
                move |this, w, cx| {
                    this.edit_option(|form| {
                        form.popup = (!open).then_some(which);
                        form.cursor = initial;
                        form.scroll = ScrollHandle::new();
                    });
                    target.focus(w, cx);
                },
            )
            .track_focus(&focus)
            .tab_index(0)
            .when(open, |s| s.focus_visible(|s| s.shadow(Vec::new())))
            .w_full()
            .aria_label(tip)
            .rounded(px(6.))
            .font_weight(FontWeight::NORMAL)
            .text_size(px(14.))
            .child(div().flex_1().min_w_0().truncate().child(label))
            .child(icon("chevron-down").size(px(12.)));
        let mut wrap = div()
            .relative()
            .w(px(width))
            .h(px(28.))
            .flex_none()
            .when(
                focus.is_focused(window) && window.last_input_was_keyboard(),
                |s| self.reveal_option_control(s, window, false),
            )
            .child(trigger);
        if open {
            let values = self.custom_choices(p, which);
            let mut pop = col()
                .id("custom-definition-menu")
                .occlude()
                .shadow_lg()
                .rounded(px(8.))
                .border_1()
                .border_color(self.fg().opacity(0.10))
                .p(px(4.))
                .bg(self.scheme_color(
                    "surface",
                    if self.state.options.light {
                        rgb(0xffffff)
                    } else {
                        rgb(0x121212)
                    },
                ))
                .max_h((window.viewport_size().height - px(16.)).clamp(px(40.), px(486.)))
                .w(px(match which {
                    Popup::Id(_) => 210.,
                    Popup::Copy | Popup::Kind(_) => width,
                }))
                .text_size(px(14.))
                .overflow_y_scroll()
                .track_scroll(&form.scroll);
            for (i, (id, text)) in values.into_iter().enumerate() {
                let selected = form.cursor == Some(i);
                let item = self
                    .settings_click(
                        format!("custom-select-option-{i}"),
                        cx,
                        move |this, w, cx| this.choose_custom_option(which, i, w, cx),
                    )
                    .tab_stop(false)
                    .rounded(px(4.))
                    .w_full()
                    .px(px(8.))
                    .justify_start()
                    .gap(px(8.))
                    .font_weight(FontWeight::NORMAL)
                    .when(selected, |s| s.bg(self.over()))
                    .on_mouse_move(cx.listener(move |this, _, _, cx| {
                        if let Some(form) = this.preferences.models.form.as_mut()
                            && form.cursor != Some(i)
                        {
                            form.cursor = Some(i);
                            cx.notify()
                        }
                    }));
                pop = pop.child(if matches!(which, Popup::Id(_)) && !id.is_empty() {
                    item.child(
                        div()
                            .font_family(self.code_font().to_owned())
                            .text_size(px(12.))
                            .child(id),
                    )
                    .child(div().flex_none().text_color(self.dim()).child(text))
                } else {
                    item.child(div().truncate().child(text))
                });
            }
            let (anchor, corner) = if matches!(which, Popup::Id(_)) {
                (Anchor::TopLeft, Anchor::BottomLeft)
            } else {
                (Anchor::TopRight, Anchor::BottomRight)
            };
            let popup = anchored()
                .anchor(anchor)
                .position_mode(AnchoredPositionMode::Local)
                .attach(
                    Bounds::new(point(px(0.), px(0.)), size(px(width), px(28.))),
                    corner,
                )
                .offset(point(px(0.), px(4.)))
                .snap_to_window_with_margin(px(8.))
                .child(pop);
            wrap = wrap.child(deferred(div().absolute().top_0().left_0().child(popup)).priority(5));
        }
        wrap
    }

    fn custom_field(
        &self,
        field: &Entity<InputState>,
        mono: bool,
        width: Option<f32>,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let mut input = self
            .editable_input(field, cx)
            .appearance(false)
            .bordered(false)
            .w_full()
            .h(px(26.))
            .text_size(px(12.));
        if mono {
            input = input.font_family(self.code_font().to_owned());
        }
        let focused = field.read(cx).focus_handle(cx).is_focused(window);
        let name = width == Some(288.);
        let opening = name
            && self
                .preferences
                .models
                .form
                .as_ref()
                .is_some_and(|f| f.reveal.replace(false));
        self.model_input_frame(focused)
            .when_some(width, |s, width| s.w(px(width)).max_w_full().flex_none())
            .when(width.is_none(), |s| s.flex_1().min_w_0())
            .when(
                focused && (opening || window.last_input_was_keyboard()),
                |s| self.reveal_option_control(s, window, opening),
            )
            .h(px(if name { 28. } else { 30. }))
            .child(input.text_size(px(if name { 14. } else { 12. })))
    }

    fn add_option_button(&self, data: Definition, window: &Window, cx: &Context<Self>) -> Div {
        let label = if data.id.is_empty() {
            "Custom option".into()
        } else {
            data.label.clone()
        };
        let id: SharedString = format!("add-option-{}", data.id).into();
        let focus = self.preferences.discovery.control(&id, cx);
        let button = self
            .settings_click(id, cx, move |this, w, cx| {
                let Some(form) = this.preferences.models.form.as_ref() else {
                    return;
                };
                let i = form.options.len();
                let draft = Draft::new(data.clone(), w, cx);
                // Adding a preset removes the button that owned focus. The
                // reasoning preset continues at High's default switch, Speed
                // at Add choice. Neither operation changes the selected default.
                let target = if data.toggle {
                    this.custom_select_focus(Popup::Kind(i), cx)
                } else if data.id.is_empty() {
                    draft.id.read(cx).focus_handle(cx)
                } else if let Some(j) = data.choices.iter().position(|c| c.id == "high") {
                    this.preferences
                        .discovery
                        .control(&format!("default-option-{i}-{j}").into(), cx)
                } else {
                    this.preferences
                        .discovery
                        .control(&format!("new-choice-{i}").into(), cx)
                };
                this.edit_option(|form| form.options.push(draft));
                target.focus(w, cx);
            })
            .track_focus(&focus)
            .tab_index(0)
            .h(px(22.))
            .pl(px(6.))
            .pr(px(6.))
            .text_color(self.dim())
            .gap(px(4.))
            .child(icon("plus").size(px(12.)))
            .child(label);
        div()
            .when(
                focus.is_focused(window) && window.last_input_was_keyboard(),
                |s| self.reveal_option_control(s, window, false),
            )
            .child(button)
    }

    fn render_option(
        &self,
        p: &Provider,
        form: &ModelForm,
        i: usize,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let draft = &form.options[i];
        let id = value(&draft.id, cx);
        let custom = !presets(p.driver_name())
            .iter()
            .any(|preset| preset.id == id);
        let header = row()
            .w_full()
            .flex_wrap()
            .gap(px(8.))
            .text_size(px(14.))
            .child(
                div()
                    .flex_none()
                    .w(px(56.))
                    .text_size(px(11.))
                    .text_color(self.dim())
                    .child(format!("Option {}", i + 1)),
            )
            .when(!presets(p.driver_name()).is_empty(), |s| {
                s.child(self.option_select(
                    p,
                    form,
                    Popup::Id(i),
                    if custom { "Custom…".into() } else { id },
                    window,
                    cx,
                ))
            })
            .when(custom, |s| {
                s.child(self.custom_field(&draft.id, true, Some(144.), window, cx))
            })
            .child(self.custom_field(&draft.label, false, None, window, cx))
            .child(self.option_select(
                p,
                form,
                Popup::Kind(i),
                if draft.toggle { "Toggle" } else { "Choices" }.into(),
                window,
                cx,
            ))
            .child(
                self.settings_click(format!("remove-option-{i}"), cx, move |this, w, cx| {
                    this.edit_option(|form| {
                        form.options.remove(i);
                    });
                    if this.preferences.models.adding.is_none() {
                        this.add_custom_model_focus(cx).focus(w, cx);
                    }
                })
                .size(px(20.))
                .aria_label(format!("Remove option {}", i + 1))
                .child(icon("x").size(px(12.))),
            );
        let mut box_ = col()
            .flex_none()
            .w_full()
            .gap(px(8.))
            .p(px(10.))
            .border_1()
            .border_color(self.edge().opacity(0.6))
            .rounded(px(6.))
            .bg(self.bg().opacity(0.4))
            .child(header);
        if !draft.toggle {
            let mut choices = col().pl(px(64.)).w_full().gap(px(6.));
            for (j, c) in draft.choices.iter().enumerate() {
                let checked = c.default;
                let default_id: SharedString = format!("default-option-{i}-{j}").into();
                let remove_id: SharedString = format!("remove-option-{i}-{j}").into();
                let default = self.preferences.discovery.control(&default_id, cx);
                let remove = self.preferences.discovery.control(&remove_id, cx);
                choices = choices.child(
                    row()
                        .w_full()
                        .gap(px(8.))
                        .when(
                            remove.is_focused(window) && window.last_input_was_keyboard(),
                            |s| self.reveal_option_control(s, window, false),
                        )
                        .child(self.custom_field(&c.value, true, Some(112.), window, cx))
                        .child(self.custom_field(&c.label, false, None, window, cx))
                        .child(
                            self.settings_control(default_id, cx, move |this, _, _| {
                                this.edit_option(|form| {
                                    for (k, c) in form.options[i].choices.iter_mut().enumerate() {
                                        c.default = !checked && j == k;
                                    }
                                });
                            })
                            .track_focus(&default)
                            .tab_index(0)
                            .aria_label("Default choice")
                            .gap(px(6.))
                            .text_size(px(11.))
                            .font_weight(FontWeight::NORMAL)
                            .text_color(self.dim())
                            .child(self.toggle_track(checked).w(px(26.)).h(px(16.)))
                            .child("Default"),
                        )
                        .child(
                            self.settings_click(remove_id, cx, move |this, _, _| {
                                this.edit_option(|form| {
                                    form.options[i].choices.remove(j);
                                })
                            })
                            .track_focus(&remove)
                            .tab_index(0)
                            .size(px(20.))
                            .aria_label("Remove choice")
                            .child(icon("x").size(px(12.))),
                        ),
                );
            }
            let id: SharedString = format!("new-choice-{i}").into();
            let focus = self.preferences.discovery.control(&id, cx);
            let add = self
                .settings_click(id, cx, move |this, w, cx| {
                    let choice = ChoiceDraft::new(Choice::default(), w, cx);
                    this.edit_option(|form| form.options[i].choices.push(choice));
                })
                .track_focus(&focus)
                .tab_index(0)
                .h(px(24.))
                .ml(px(-6.))
                .px(px(6.))
                .gap(px(4.))
                .text_color(self.dim())
                .child(icon("plus").size(px(12.)))
                .child("Add choice");
            box_ = box_.child(
                choices.child(
                    div()
                        .self_start()
                        .when(
                            focus.is_focused(window) && window.last_input_was_keyboard(),
                            |s| self.reveal_option_control(s, window, false),
                        )
                        .child(add),
                ),
            );
        }
        box_
    }

    pub(in crate::ui::settings::provider_models) fn custom_editor(
        &self,
        p: &Provider,
        form: &ModelForm,
        previous: Option<&Entry>,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let previous = previous.map(|row| self.model_row_focus("info", &row.slug, cx));
        let mut block = col()
            .flex_none()
            .mx(px(1.))
            .mt(px(4.))
            .mb(px(8.))
            .gap(px(12.))
            .p(px(12.))
            .rounded(px(6.))
            .border_1()
            .border_color(self.edge())
            .when(!self.state.options.light, |s| {
                s.bg(self.over().opacity(0.2))
            })
            .text_size(px(12.))
            .line_height(px(16.))
            .child(
                col()
                    .gap(px(4.))
                    .child(div().text_color(self.dim()).child("Display name"))
                    .child(self.custom_field(&form.field, false, Some(288.), window, cx)),
            );
        let mut options = col().gap(px(8.)).child(
            row()
                .w_full()
                .child(
                    div()
                        .text_color(self.dim())
                        .child("Options shown in the composer"),
                )
                .child(spacer())
                .when(
                    editor_models(p).iter().any(|m| !built_in(p, m).is_empty()),
                    |s| {
                        s.child(self.option_select(
                            p,
                            form,
                            Popup::Copy,
                            "Copy from…".into(),
                            window,
                            cx,
                        ))
                    },
                ),
        );
        if form.options.is_empty() {
            options = options.child(
                div()
                    .text_color(self.dim().opacity(0.7))
                    .child("No custom options. The composer uses the provider's default options."),
            );
        }
        for i in 0..form.options.len() {
            options = options.child(self.render_option(p, form, i, window, cx));
        }
        let mut add = row().flex_wrap().gap(px(4.));
        for preset in presets(p.driver_name()) {
            if !form.options.iter().any(|d| value(&d.id, cx) == preset.id) {
                add = add.child(self.add_option_button(preset, window, cx));
            }
        }
        block = block.child(options.child(add.child(self.add_option_button(
            Definition::default(),
            window,
            cx,
        ))));
        if let Some(error) = &form.error {
            block = block.child(div().text_color(rgb(0xf87171)).child(error.clone()));
        }
        block.child(
            row()
                .gap(px(8.))
                .text_size(px(14.))
                .child(
                    self.settings_button("save-custom-options", cx, move |this, w, cx| {
                        this.commit_model(previous.as_ref(), w, cx)
                    })
                    .child("Save"),
                )
                .child(
                    self.settings_click("cancel-custom-options", cx, Self::close_custom_editor)
                        .px(px(10.))
                        .child("Cancel"),
                ),
        )
    }
}
