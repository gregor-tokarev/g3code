use super::*;
use PickerFocus::*;

impl Workspace {
    pub(super) fn option_rows(&self) -> Vec<usize> {
        let current = self.picker_selection();
        if self.unavailable_model(current) {
            return Vec::new();
        }
        let driver = self.driver_for(&current.provider);
        self.custom_options(current)
            .into_iter()
            .enumerate()
            .filter_map(|(i, d)| (!d.reasoning(driver) && !d.speed(driver)).then_some(i))
            .collect()
    }

    pub(super) fn activate_option(
        &mut self,
        i: usize,
        index: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current = self.picker_selection();
        let Some(opt) = self.custom_options(current).into_iter().nth(i) else {
            return;
        };
        let driver = self.driver_for(&current.provider);
        let mut next = current.clone();
        if opt.toggle {
            let checked = current
                .model_options
                .get(&opt.id)
                .is_some_and(|v| v == "true");
            opt.set(&mut next, driver, if checked { "false" } else { "true" });
        } else if let Some(choice) = index.and_then(|j| opt.choices.get(j)) {
            opt.set(&mut next, driver, &choice.id);
        } else {
            let selected = opt.selected(current, driver);
            let j = opt
                .choices
                .iter()
                .position(|c| selected.is_some_and(|s| s.id == c.id))
                .unwrap_or_default();
            self.focus_picker(OptionChoice(i, j), window, cx);
            return;
        }
        self.apply_picker_choice(next, Some(OptionRow(i)), window, cx)
    }

    pub(super) fn custom_picker_options(
        &self,
        mut levels: Stateful<Div>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let current = self.picker_selection();
        let driver = self.driver_for(&current.provider);
        for (i, opt) in self.custom_options(current).into_iter().enumerate() {
            if opt.reasoning(driver) || opt.speed(driver) {
                continue;
            }
            let checked = current
                .model_options
                .get(&opt.id)
                .is_some_and(|v| v == "true");
            let selected = opt.selected(current, driver);
            let value = if opt.toggle {
                if checked {
                    "On".to_owned()
                } else {
                    "Off".to_owned()
                }
            } else {
                selected.map(|c| c.label.clone()).unwrap_or_default()
            };
            let expanded = matches!(self.model_picker.focus,OptionChoice(n,_) if i==n);
            let mut entry = row()
                .relative()
                .id(("custom-option", i))
                .h(px(40.))
                .px(px(8.))
                .flex_none()
                .rounded(px(4.))
                .aria_label(opt.label.clone())
                .aria_expanded(expanded)
                .cursor_pointer()
                .when(
                    expanded
                        || (self.model_picker.keyboard && self.model_picker.focus == OptionRow(i)),
                    |r| r.bg(self.picker_highlight()),
                )
                .hover(|r| r.bg(self.picker_highlight()))
                .child(
                    col()
                        .min_w_0()
                        .child(
                            small()
                                .truncate()
                                .text_color(self.dim())
                                .child(opt.label.clone()),
                        )
                        .child(div().line_height(px(18.)).truncate().child(value)),
                )
                .child(spacer())
                .when(opt.toggle, |r| {
                    r.child(self.toggle_track(checked).w(px(26.)).h(px(16.)))
                })
                .when(!opt.toggle, |r| {
                    r.child(icon("chevron-right").size(px(14.)).text_color(self.dim()))
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    if expanded {
                        this.focus_picker(OptionRow(i), window, cx);
                    } else {
                        this.activate_option(i, None, window, cx);
                    }
                }));
            if expanded {
                let mut popup = self
                    .picker_surface("custom-option-choices")
                    .w(px(168.))
                    .p(px(4.))
                    .max_h(px(300.))
                    .overflow_y_scroll()
                    .track_scroll(&self.model_picker.option_scroll)
                    .on_mouse_down_out(cx.listener(move |this, _, w, cx| {
                        this.focus_picker(OptionRow(i), w, cx);
                    }));
                for (j, c) in opt.choices.iter().enumerate() {
                    let chosen = selected.is_some_and(|v| v.id == c.id);
                    popup = popup.child(
                        row()
                            .id(("custom-choice", j))
                            .h(px(32.))
                            .flex_none()
                            .px(px(8.))
                            .rounded(px(4.))
                            .aria_label(c.label.clone())
                            .aria_selected(chosen)
                            .when(
                                self.model_picker.keyboard
                                    && self.model_picker.focus == OptionChoice(i, j),
                                |r| r.bg(self.picker_highlight()),
                            )
                            .cursor_pointer()
                            .hover(|r| r.bg(self.picker_highlight()))
                            .child(div().min_w_0().truncate().child(c.label.clone()))
                            .child(spacer())
                            .when(chosen, |r| r.child(icon("check").size(px(14.))))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.activate_option(i, Some(j), window, cx);
                            })),
                    );
                }
                entry = entry.child(
                    deferred(
                        div().absolute().top_0().right_full().child(
                            anchored()
                                .anchor(Anchor::TopRight)
                                .snap_to_window_with_margin(px(8.))
                                .child(popup),
                        ),
                    )
                    .priority(5),
                );
            }
            levels = levels
                .child(
                    div()
                        .mx(px(4.))
                        .my(px(4.))
                        .flex_none()
                        .h(px(1.))
                        .bg(self.picker_edge()),
                )
                .child(entry);
        }
        levels
    }
}
