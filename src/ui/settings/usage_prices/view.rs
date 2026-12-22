use super::*;
use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};

const MONO: &str = if cfg!(target_os = "macos") {
    "Menlo"
} else {
    "DejaVu Sans Mono"
};

impl Workspace {
    fn price_entry(
        &self,
        field: &Entity<InputState>,
        column: usize,
        width: f32,
        invalid: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let focused = field.read(cx).focus_handle(cx).is_focused(window);
        let color = if invalid {
            rgb(0xff3344)
        } else {
            self.settings_accent()
        };
        div()
            .w(px(width))
            .h(px(30.))
            .px(px(9.))
            .flex_none()
            .rounded(px(6.))
            .border_1()
            .border_color(if focused && !invalid {
                color
            } else if invalid {
                color.opacity(0.42)
            } else {
                self.fg().opacity(0.14)
            })
            .bg(if self.state.options.light {
                self.surface()
            } else {
                self.scheme_color("card", rgb(0x090909))
            })
            .when(focused, |s| {
                s.shadow(vec![BoxShadow {
                    color: color.opacity(0.24).into(),
                    spread_radius: px(3.),
                    offset: Point::default(),
                    blur_radius: px(0.),
                    inset: true,
                }])
            })
            .child(
                Input::new(field)
                    .aria_label(if column == 0 {
                        "New model ID"
                    } else {
                        HEADERS[column]
                    })
                    .appearance(false)
                    .bordered(false)
                    .disabled(
                        self.preferences
                            .usage
                            .prices
                            .as_ref()
                            .is_some_and(Editor::locked),
                    )
                    .p_0()
                    .text_size(px(12.))
                    .w_full()
                    .h(px(28.))
                    .when(column >= 2, |i| i.font_family(MONO)),
            )
    }

    fn price_table(
        &self,
        edit: &Editor,
        changes: &Changes,
        available: f32,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let width = (available - 2.).max(720.);
        let price = (width * 0.60 - 40.) / 4.;
        let columns = [
            0.,
            width * 0.22,
            width * 0.40,
            width * 0.40 + price,
            width * 0.40 + 2. * price,
            width * 0.40 + 3. * price,
            width - 40.,
        ];
        let widths: [f32; 6] =
            std::array::from_fn(|col| columns[col + 1].round() - columns[col].round() - 16.);
        let locked = edit.locked();
        let mut table = col()
            .id("price-table")
            .w_full()
            .min_w_0()
            .overflow_x_scroll()
            .track_scroll(&edit.horizontal)
            .text_size(px(12.))
            .line_height(px(16.))
            .child(
                row()
                    .flex_none()
                    .w(px(width))
                    .h(px(39.))
                    .gap(px(16.))
                    .px(px(8.))
                    .font_weight(weight())
                    .children(
                        HEADERS
                            .iter()
                            .enumerate()
                            .map(|(i, label)| div().flex_none().w(px(widths[i])).child(*label)),
                    )
                    .child(
                        self.settings_click("price-add", cx, |this, w, cx| {
                            if let Some(edit) = &mut this.preferences.usage.prices
                                && !edit.locked()
                            {
                                let row = Row::new(None, [false; 6], w, cx);
                                row.fields[0].read(cx).focus_handle(cx).focus(w, cx);
                                edit.horizontal.set_offset(Point::default());
                                edit.rows.push(row);
                                edit.status = None;
                                let scroll = edit.vertical.clone();
                                w.on_next_frame(move |w, _| {
                                    scroll.scroll_to_bottom();
                                    w.refresh();
                                });
                            }
                        })
                        .aria_label("Add model price")
                        .track_focus(&edit.add)
                        .focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
                        .size(px(if window.viewport_size().width < px(640.) {
                            28.
                        } else {
                            24.
                        }))
                        .rounded(px(6.))
                        .when(locked, |s| s.opacity(0.64).cursor_default())
                        .child(icon("plus").size(px(14.)).text_color(self.dim())),
                    ),
            );
        if edit.rows.is_empty() {
            table = table.child(
                row()
                    .w(px(width))
                    .h(px(81.))
                    .border_t_1()
                    .border_color(self.settings_line())
                    .justify_center()
                    .text_color(self.dim())
                    .child("No custom prices or mappings. Add a row to set one."),
            );
        }
        for (idx, item) in edit.rows.iter().enumerate() {
            let error = changes.errors.get(&idx);
            let alias = item.fields[1].read(cx).value().trim().to_string();
            let entry = |c: usize| {
                self.price_entry(
                    &item.fields[c],
                    c,
                    widths[c],
                    c == 0 && error.is_some(),
                    window,
                    cx,
                )
            };
            let model = col()
                .gap(px(4.))
                .flex_none()
                .w(px(widths[0]))
                .map(|s| {
                    if let Some(original) = &item.original {
                        s.child(
                            div()
                                .whitespace_normal()
                                .when(item.removed, |s| s.line_through().text_color(self.dim()))
                                .child(original[0].clone()),
                        )
                    } else {
                        s.child(entry(0))
                    }
                })
                .when_some(error, |s, e| {
                    s.child(
                        div()
                            .whitespace_normal()
                            .w(px(widths[0] + 2.))
                            .text_color(rgb(0xff3344))
                            .child(e.clone()),
                    )
                });
            let line = row()
                .w(px(width))
                .flex_none()
                .border_t_1()
                .border_color(self.settings_line())
                .px(px(8.))
                .py(px(8.))
                .gap(px(16.))
                .child(model);
            let line = if item.removed {
                line.child(
                    div()
                        .flex_1()
                        .text_color(self.dim())
                        .child("Automatic pricing after saving"),
                )
            } else if !alias.is_empty() {
                line.child(entry(1)).child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .whitespace_normal()
                        .text_color(self.dim())
                        .child(format!("Counted as {alias}")),
                )
            } else {
                line.children((1..6).map(entry))
            };
            let (label, symbol) = if item.original.is_none() {
                ("Remove row", "x")
            } else if item.removed {
                ("Undo reset", "rotate-ccw")
            } else {
                ("Reset to automatic", "rotate-ccw")
            };
            let id = format!("price-reset-{idx}");
            let reset = self
                .settings_click(id.clone(), cx, move |this, w, cx| {
                    if let Some(edit) = &mut this.preferences.usage.prices
                        && !edit.locked()
                        && idx < edit.rows.len()
                    {
                        if edit.rows[idx].original.is_none() {
                            edit.rows.remove(idx);
                            edit.dialog.focus(w, cx);
                        } else {
                            edit.rows[idx].removed = !edit.rows[idx].removed;
                        }
                        edit.status = None;
                    }
                })
                .aria_label(label)
                .size(px(if window.viewport_size().width < px(640.) {
                    28.
                } else {
                    24.
                }))
                .rounded(px(6.))
                .track_focus(&item.reset)
                .focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
                .when(locked, |s| s.opacity(0.64).cursor_default())
                .child(icon(symbol).size(px(14.)).text_color(self.dim()));
            let focused = item.reset.is_focused(window) && window.last_input_was_keyboard();
            table = table.child(line.child(self.usage_hint(reset, id, label, focused, cx)));
        }
        col()
            .w_full()
            .flex_none()
            .border_1()
            .rounded(px(8.))
            .border_color(self.settings_line())
            .overflow_hidden()
            .child(table)
            .when(available < 722., |s| {
                s.child(
                    div().relative().h(px(15.)).flex_none().child(
                        Scrollbar::horizontal(&edit.horizontal)
                            .id("price-table-scroll")
                            .viewport_from_layout()
                            .mode(ScrollbarMode::Always)
                            .styles(|s| {
                                s.track(|s| s.width(px(15.)).bg(transparent_black()))
                                    .thumb(|s| {
                                        s.width(px(15.))
                                            .inset(px(0.))
                                            .radius(px(3.))
                                            .bg(rgba(0x888888aa))
                                    })
                            }),
                    ),
                )
            })
    }

    pub(in crate::ui::settings) fn price_dialog(
        &self,
        edit: &Editor,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let viewport = window.viewport_size();
        let phone = viewport.width < px(640.);
        let width = if phone {
            unscale_px(viewport.width)
        } else {
            (unscale_px(viewport.width) - 32.).min(896.)
        };
        let available = width - if phone { 48. } else { 50. };
        let changes = edit.changes(cx);
        let pending = edit.pending.is_some();
        let changed = changes.dirty && !edit.no_targets();
        let failed = matches!(edit.status, Some(Err(_)));
        let enabled = changes.valid() && !edit.no_targets() && !pending;
        let apply = row()
            .flex_wrap()
            .gap(px(8.))
            .justify_between()
            .flex_none()
            .child(
                row()
                    .min_w_0()
                    .gap(px(8.))
                    .font_weight(weight())
                    .when(phone, |s| s.text_size(px(16.)))
                    .child("Apply to")
                    .child(self.prices_filter(cx)),
            )
            .child(
                small()
                    .line_height(px(16.))
                    .text_color(self.dim())
                    .child("USD / million tokens"),
            );
        let mut note = String::from(
            "Blank cache rates use the input price. Enter 0 for free tokens. A mapped model’s usage counts as the model it maps to.",
        );
        if edit.rows.iter().any(|r| r.mixed.contains(&true)) {
            note.push_str(" Mixed cells keep each environment’s rate until you edit them.");
        }
        let body = col()
            .id("price-body")
            .min_h_0()
            .w_full()
            .gap(px(16.))
            .py(px(4.))
            .px(px(24.))
            .overflow_y_scroll()
            .track_scroll(&edit.vertical)
            .child(apply)
            .map(|s| {
                if edit.no_targets() {
                    let message = "Select an environment to see and change its model prices.";
                    return s.child(div().flex_none().text_color(self.dim()).child(message));
                }
                s.child(self.price_table(edit, &changes, available, window, cx))
                    .child(
                        small()
                            .flex_none()
                            .whitespace_normal()
                            .line_height(px(16.))
                            .text_color(self.dim())
                            .child(note),
                    )
            })
            .when(pending || edit.status.is_some(), |s| {
                let status = match &edit.status {
                    Some(Err(error)) => format!("Not saved · {error}"),
                    Some(Ok(_)) => "Saved".to_owned(),
                    None => "Saving…".into(),
                };
                s.child(
                    row()
                        .flex_none()
                        .text_size(px(12.))
                        .line_height(px(16.))
                        .gap(px(12.))
                        .text_color(self.dim())
                        .child(div().min_w_0().flex_1().truncate().child(
                            if let Some(Ok(destinations)) = &edit.status {
                                broadcast::label(destinations.clone(), cx)
                            } else if edit.saved.is_empty() {
                                String::new()
                            } else {
                                format!("{} saved", edit.saved.len())
                            },
                        ))
                        .child(
                            div()
                                .when(failed, |s| s.text_color(rgb(0xff3344)))
                                .child(broadcast::label(status, cx)),
                        ),
                )
            });
        let buttons = row()
            .justify_end()
            .flex_wrap()
            .gap(px(8.))
            .flex_none()
            .when(phone, |s| s.w_full().text_size(px(16.)))
            .when(changed, |s| {
                s.child(
                    self.settings_click("price-discard", cx, |this, w, cx| {
                        if this
                            .preferences
                            .usage
                            .prices
                            .as_ref()
                            .is_some_and(|e| e.pending.is_none())
                        {
                            this.edit_prices(w, cx);
                        }
                    })
                    .track_focus(&edit.discard)
                    .focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
                    .when(pending, |s| s.opacity(0.64).cursor_default())
                    .h(px(if phone { 36. } else { 32. }))
                    .px(px(12.))
                    .child(if failed {
                        "Discard pending changes"
                    } else {
                        "Discard changes"
                    }),
                )
            })
            .child(
                self.settings_control("save-prices", cx, |this, w, cx| this.save_prices(w, cx))
                    .track_focus(&edit.save)
                    .when(enabled, |s| {
                        s.focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
                            .hover(|s| s.bg(self.settings_accent().opacity(0.9)))
                    })
                    .when(!enabled, |s| s.opacity(0.64).cursor_default())
                    .h(px(if phone { 36. } else { 32. }))
                    .px(px(12.))
                    .bg(self.settings_accent())
                    .text_color(rgb(0xffffff))
                    .child(if pending {
                        "Saving…"
                    } else if failed {
                        "Retry failed saves"
                    } else {
                        "Save changes"
                    }),
            );
        let footer = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .px(px(24.))
            .py(px(16.))
            .when(phone, |s| s.flex_col_reverse())
            .when(!phone, |s| s.justify_between())
            .child(
                small()
                    .line_height(px(16.))
                    .text_color(self.dim())
                    .when(!phone, |s| s.flex_1())
                    .when(changed, |s| {
                        let targets = edit
                            .targets
                            .iter()
                            .filter(|h| h.selected)
                            .map(|h| h.label.as_str())
                            .collect::<Vec<_>>();
                        let label = if targets.len() > 2 {
                            format!("{} environments", targets.len())
                        } else {
                            targets.join(", ")
                        };
                        s.min_w_0()
                            .truncate()
                            .child(broadcast::label(format!("Changes apply to {label}"), cx))
                    }),
            )
            .child(buttons);
        let description = "Prices and mappings apply to all past and future usage on the environments you select.";
        let header = col()
            .flex_none()
            .px(px(24.))
            .pt(px(24.))
            .pb(px(if phone { 16. } else { 12. }))
            .gap(px(8.))
            .child(
                title("Custom model prices")
                    .text_size(px(20.))
                    .line_height(px(28.)),
            )
            .child(
                div()
                    .whitespace_normal()
                    .text_color(self.dim())
                    .child(description),
            );
        let close = self
            .settings_click("price-close", cx, |this, w, cx| this.close_prices(w, cx))
            .track_focus(&edit.close)
            .aria_label("Close")
            .focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
            .absolute()
            .right(px(8.))
            .top(px(8.))
            .size(px(if phone { 36. } else { 32. }))
            .child(icon("x").size(px(16.)).text_color(self.dim()));
        let frame = col()
            .id("price-dialog")
            .track_focus(&edit.dialog)
            .relative()
            .max_h_full()
            .w(px(width))
            .overflow_hidden()
            .border_color(self.settings_line())
            .bg(self.bg())
            .line_height(px(20.))
            .when(phone, |s| s.border_t_1())
            .when(!phone, |s| s.border_1().rounded(px(16.)))
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(header)
            .child(
                col()
                    .min_h_0()
                    .relative()
                    .child(body)
                    .child(settings_scrollbar(&edit.vertical)),
            )
            .child(footer)
            .child(close);
        col()
            .id("prices-backdrop")
            .absolute()
            .inset_0()
            .occlude()
            .items_center()
            .when(phone, |s| s.pt(px(48.)).justify_end())
            .when(!phone, |s| s.p(px(16.)).justify_center())
            .bg(self.dialog_tint(true, 0x000000b0))
            .on_click(cx.listener(|this, _, w, cx| {
                this.close_prices(w, cx);
                cx.stop_propagation();
                cx.notify();
            }))
            .child(frame)
    }
}
