use super::*;
use chart::BarKind;

// A model name by itself is ambiguous when multiple providers offer it.
pub(in crate::ui::settings) struct ModelDialog {
    pub(super) key: (String, String),
    trigger: FocusHandle,
    close: FocusHandle,
    price: Option<FocusHandle>,
    scroll: ScrollHandle,
}

impl Workspace {
    pub(super) fn usage_breakdown(&self, report: &Report, cx: &Context<Self>) -> Div {
        let view = &self.preferences.usage;
        let interval = if report.hours { "Hour" } else { "Day" };
        let title = if view.by_date { interval } else { "Model" };
        let controls = self.usage_segments(
            &[
                ("Model", 64.),
                (interval, if report.hours { 55. } else { 49. }),
            ],
            title,
            cx,
        );
        let head = row()
            .h(px(28.))
            .justify_between()
            .child(div().font_weight(weight()).child("Breakdown"))
            .child(controls);
        let body = col().flex_none().gap(px(12.)).child(head);
        if view.by_date {
            return body.child(self.period_table(report, cx));
        }
        let header = row()
            .h(px(33.))
            .px(px(8.))
            .text_size(px(12.))
            .text_color(self.dim())
            .border_b_1()
            .border_color(self.settings_line())
            .child(div().w(px(20.)).child("#"))
            .child(div().flex_1().child("Model"))
            .child(div().w(px(84.)).text_right().child("Cost"))
            .when(!view.phone, |s| {
                s.child(div().w(px(66.)).text_right().child("Share"))
            })
            .child(div().w(px(70.)).text_right().child("Tokens"));
        let mut table = col().child(header);
        let mut items = report.models.iter().collect::<Vec<_>>();
        items.sort_by(|(_, a), (_, b)| {
            b.amount(view.metric)
                .total_cmp(&a.amount(view.metric))
                .then_with(|| b.tokens().cmp(&a.tokens()))
                .then_with(|| b.usd.total_cmp(&a.usd))
        });
        if items.is_empty() {
            return body.child(table.child(self.no_activity()));
        }
        let peak = items[0].1.amount(view.metric);
        let total = report.totals.amount(view.metric);
        for (index, (key, value)) in items.into_iter().enumerate() {
            let (provider, name) = key;
            let amount = value.amount(view.metric);
            let unpriced = value.is_all_unpriced();
            let share = if view.metric == Metric::Cost && unpriced {
                "—".to_owned()
            } else if total > 0. {
                percent(amount / total)
            } else {
                percent(0.)
            };
            let price = if unpriced {
                "Unpriced".to_owned()
            } else {
                value.cost()
            };
            let can_price = value.unpriced_tokens > 0 && !name.ends_with(" · Model not recorded");
            let id: SharedString = format!("usage-model-{key:?}").into();
            let trigger = self.preferences.discovery.control(&id, cx);
            let origin = trigger.clone();
            let key = key.clone();
            let label = row().gap(px(7.)).child(self.logo(provider, 14.)).child(
                div()
                    .min_w_0()
                    .truncate()
                    .child(broadcast::label(name.clone(), cx)),
            );
            let title = col().flex_1().min_w_0().gap(px(6.)).child(label).when(
                peak > 0. && amount > 0.,
                |s| {
                    s.child(
                        div().w_full().max_w(px(192.)).child(
                            div()
                                .rounded_full()
                                .w(relative((amount / peak) as f32))
                                .min_w(px(8.))
                                .h(px(2.))
                                .bg(self.series_color(provider)),
                        ),
                    )
                },
            );
            table = table.child(
                self.settings_click(id, cx, move |this, w, cx| {
                    let close = cx.focus_handle();
                    close.focus(w, cx);
                    this.preferences.usage.model = Some(ModelDialog {
                        key: key.clone(),
                        trigger: origin.clone(),
                        close,
                        price: can_price.then(|| cx.focus_handle()),
                        scroll: ScrollHandle::new(),
                    });
                })
                .track_focus(&trigger)
                .tab_index(0)
                .focus_visible(|s| s.shadow(self.inset_focus_ring(1.)))
                .w_full()
                .justify_start()
                .gap_0()
                .rounded_none()
                .font_weight(FontWeight::NORMAL)
                .h(px(50.))
                .px(px(8.))
                .border_b_1()
                .border_color(self.settings_line())
                .child(
                    small()
                        .w(px(20.))
                        .text_color(self.dim())
                        .child((index + 1).to_string()),
                )
                .child(title)
                .child(
                    div()
                        .w(px(84.))
                        .text_right()
                        .when(unpriced, |s| s.text_color(self.dim()))
                        .child(broadcast::label(price, cx)),
                )
                .when(!view.phone, |s| {
                    s.child(
                        div()
                            .w(px(66.))
                            .text_right()
                            .text_color(self.dim())
                            .child(broadcast::label(share, cx)),
                    )
                })
                .child(
                    div()
                        .w(px(70.))
                        .text_right()
                        .text_color(self.dim())
                        .child(broadcast::label(compact(value.tokens()), cx)),
                ),
            );
        }
        body.child(table)
    }

    fn no_activity(&self) -> Div {
        row()
            .h(px(68.))
            .justify_center()
            .text_color(self.dim())
            .child("No activity in this window.")
    }

    fn period_table(&self, report: &Report, cx: &Context<Self>) -> Stateful<Div> {
        let column = |text: String| {
            div()
                .ml(px(16.))
                .min_w(px(84.))
                .flex_1()
                .text_right()
                .truncate()
                .child(broadcast::label(text, cx))
        };
        let line = || {
            row()
                .px(px(8.))
                .border_b_1()
                .border_color(self.settings_line())
                .text_color(self.dim())
        };
        let mut providers = report.providers.iter().collect::<Vec<_>>();
        providers.sort_by_key(|p| usage::provider_order(&p.name));
        let header = line()
            .h(px(33.))
            .text_size(px(12.))
            .child(
                div()
                    .min_w(px(80.))
                    .w(relative(0.4))
                    .child(if report.hours { "Hour" } else { "Day" }),
            )
            .children(
                providers
                    .iter()
                    .map(|p| column(usage::provider_label(&p.name).to_owned())),
            )
            .child(column("Total".into()))
            .child(column("Tokens".into()));
        let mut table = col()
            .flex_none()
            .w_full()
            .min_w(px(296. + 100. * providers.len() as f32))
            .child(header);
        for (i, totals) in report
            .bars
            .iter()
            .enumerate()
            .rev()
            .filter(|(_, v)| v.records > 0)
        {
            let label = &report.labels[i];
            table = table.child(
                line()
                    .h(px(37.))
                    .hover(|s| s.bg(self.over()))
                    .child(
                        div()
                            .min_w(px(80.))
                            .w(relative(0.4))
                            .text_color(self.fg())
                            .child(label.clone()),
                    )
                    .children(providers.iter().map(|p| column(p.buckets[i].cost())))
                    .child(column(totals.cost()).text_color(self.fg()))
                    .child(column(compact(totals.tokens()))),
            );
        }
        if report.models.is_empty() {
            table = table.child(self.no_activity());
        }
        div()
            .id("usage-period-table")
            .overflow_x_scroll()
            .child(table)
    }

    fn close_model_dialog(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(dialog) = self.preferences.usage.model.take() {
            dialog.trigger.focus(w, cx);
        }
        cx.notify();
    }

    pub(in crate::ui::settings) fn model_dialog_key(
        &mut self,
        key: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(dialog) = self.preferences.usage.model.as_ref() else {
            return false;
        };
        match key {
            "escape" => self.close_model_dialog(w, cx),
            "tab" => {
                if let Some(price) = &dialog.price
                    && dialog.close.is_focused(w)
                {
                    price.focus(w, cx);
                } else {
                    dialog.close.focus(w, cx);
                }
            }
            "space" | "enter" if dialog.close.is_focused(w) => self.close_model_dialog(w, cx),
            "space" | "enter" if dialog.price.as_ref().is_some_and(|f| f.is_focused(w)) => {
                let model = dialog.key.1.clone();
                self.set_usage_price(&model, w, cx);
            }
            _ => return false,
        }
        cx.notify();
        true
    }

    pub(super) fn model_dialog(
        &self,
        report: &Report,
        dialog: &ModelDialog,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let series = report.selected.as_ref().expect("selected model");
        let (provider, model) = &dialog.key;
        let width = (unscale_px(window.viewport_size().width) - 32.).clamp(200., 768.);
        let columns = if width >= 608. { 4. } else { 2. };
        let stat_width = (width - 50. - (columns - 1.) * 16.) / columns;
        let totals = &series.totals;
        let tokens = totals.tokens();
        let priced = tokens.saturating_sub(totals.unpriced_tokens);
        let prompt = totals
            .input
            .saturating_add(totals.cached)
            .saturating_add(totals.write);
        let subtitle = if report.totals.usd > 0. && !totals.is_all_unpriced() {
            format!(
                "{} · {} of cost",
                usage::provider_label(provider),
                percent(totals.usd / report.totals.usd)
            )
        } else {
            usage::provider_label(provider).to_owned()
        };
        let cell = |title: &'static str, value: String| {
            col()
                .w(px(stat_width))
                .min_w_0()
                .flex_none()
                .gap(px(2.))
                .child(small().text_color(self.dim()).child(title))
                .child(
                    div()
                        .text_size(px(24.))
                        .line_height(px(32.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(broadcast::label(value, cx)),
                )
        };
        let stats = row()
            .gap(px(16.))
            .flex_wrap()
            .child(cell(
                "Cost",
                if totals.is_all_unpriced() {
                    "Unpriced".into()
                } else {
                    totals.cost()
                },
            ))
            .child(cell("Tokens", compact(tokens)))
            .when(priced > 0, |s| {
                s.child(cell(
                    "Per 1M tokens",
                    format!("${:.2}", totals.usd / priced as f64 * 1e6),
                ))
            })
            .when(prompt > 0, |s| {
                s.child(cell(
                    "Cache hit",
                    percent(totals.cached as f64 / prompt as f64),
                ))
            });
        let header = col()
            .flex_none()
            .gap(px(8.))
            .px(px(24.))
            .pt(px(24.))
            .pr(px(48.))
            .child(
                row().gap(px(8.)).child(self.logo(provider, 20.)).child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(px(20.))
                        .line_height(px(28.))
                        .font_weight(weight())
                        .child(broadcast::label(model.clone(), cx)),
                ),
            )
            .child(
                div()
                    .text_color(self.dim())
                    .child(broadcast::label(subtitle, cx)),
            );
        let mut breakdowns = row().w_full().flex_wrap().items_start().gap(px(40.));
        for kind in [BarKind::Cost, BarKind::Tokens, BarKind::Speed] {
            if let Some(bar) = self.usage_share(totals, kind, "model", cx) {
                breakdowns = breakdowns
                    .child(bar.when(columns == 4., |bar| bar.max_w(px((width - 90.) / 2.))));
            }
        }
        let content = col()
            .id("model-details")
            .overflow_y_scroll()
            .track_scroll(&dialog.scroll)
            .min_h_0()
            .w_full()
            .px(px(24.))
            .pt(px(16.))
            .pb(px(24.))
            .gap(px(28.))
            .child(stats.flex_none())
            .child(self.usage_chart(report, Some(series), cx).w_full())
            .child(breakdowns.flex_none());
        let close = self
            .settings_click("close-model-details", cx, |this, w, cx| {
                this.close_model_dialog(w, cx)
            })
            .track_focus(&dialog.close)
            .aria_label("Close")
            .focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
            .absolute()
            .right(px(8.))
            .top(px(8.))
            .size(px(32.))
            .child(icon("x").size(px(16.)).text_color(self.dim()));
        let frame = col()
            .id("model-dialog")
            .relative()
            .max_h_full()
            .w(px(width))
            .overflow_hidden()
            .rounded(px(16.))
            .border_1()
            .border_color(self.settings_line())
            .bg(self.bg())
            .line_height(px(20.))
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(header)
            .child(
                col()
                    .min_h_0()
                    .relative()
                    .child(content)
                    .child(settings_scrollbar(&dialog.scroll)),
            )
            .when_some(dialog.price.as_ref(), |s, f| {
                let model = model.clone();
                let footer = row()
                    .flex_none()
                    .gap(px(12.))
                    .px(px(24.))
                    .pb(px(20.))
                    .child(
                        small()
                            .flex_1()
                            .text_color(self.dim())
                            .child(broadcast::label(
                                if totals.unpriced_tokens == 1 {
                                    "1 token has no known price".into()
                                } else {
                                    format!(
                                        "{} tokens have no known price",
                                        compact(totals.unpriced_tokens)
                                    )
                                },
                                cx,
                            )),
                    )
                    .child(
                        self.settings_button("price-this-model", cx, move |this, w, cx| {
                            this.set_usage_price(&model, w, cx)
                        })
                        .track_focus(f)
                        .focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
                        .px(px(12.))
                        .h(px(32.))
                        .bg(self.settings_accent())
                        .text_color(rgb(0xffffff))
                        .child("Set price"),
                    );
                s.child(footer)
            })
            .child(close);
        col()
            .id("model-detail-backdrop")
            .absolute()
            .inset_0()
            .occlude()
            .items_center()
            .justify_center()
            .p(px(16.))
            .bg(self.dialog_tint(true, 0x000000b0))
            .on_click(cx.listener(|this, _, w, cx| {
                this.close_model_dialog(w, cx);
                cx.stop_propagation();
            }))
            .child(frame)
    }
}
