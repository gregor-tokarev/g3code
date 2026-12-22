use super::*;
use std::{cell::Cell, rc::Rc, time::Duration};

pub(in crate::ui::settings::usage) struct Detail {
    key: SharedString,
    above: bool,
    reveal: bool,
    pinned: bool,
    trigger: bool,
    card: bool,
    delay: Option<Task<()>>,
}

impl Detail {
    fn new(key: SharedString, bounds: Bounds<Pixels>, window: &Window) -> Self {
        Self {
            key,
            // Prefer the top side with room for all rows, offset and window margin.
            above: bounds.top() >= px(240.)
                || bounds.top() > window.viewport_size().height - bounds.bottom(),
            reveal: false,
            pinned: false,
            trigger: false,
            card: false,
            delay: None,
        }
    }
}

fn location(source: &QuotaSource) -> String {
    if source.label.is_empty()
        && let Ok(url) = url::Url::parse(&source.endpoint)
    {
        return url[url::Position::BeforeHost..url::Position::AfterPort].to_owned();
    }
    quotas::label(source).to_owned()
}

impl Workspace {
    fn limit_hover(&mut self, key: &SharedString, card: bool, over: bool, cx: &mut Context<Self>) {
        let Some(d) = &mut self.preferences.usage.limit_detail else {
            return;
        };
        if d.key != *key {
            return;
        }
        if card {
            d.card = over;
        } else {
            d.trigger = over;
        }
        // A deferred popup can receive enter before its trigger receives leave.
        // Bridge the gap between the two without revealing another account.
        d.delay = None;
        if !d.pinned && !d.card && !d.trigger {
            d.delay = Some(cx.spawn(async move |weak, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(140))
                    .await;
                let _ = weak.update(cx, |this, cx| {
                    this.preferences.usage.limit_detail = None;
                    cx.notify();
                });
            }));
        }
    }

    pub(super) fn limit_trigger(
        &self,
        button: Div,
        m: &Member,
        label: &str,
        legend: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let key: SharedString = format!(
            "quota-{:?}-{}-{label}-{legend}",
            m.account.provider, m.account.id
        )
        .into();
        let bounds = Rc::new(Cell::new(Bounds::<Pixels>::default()));
        let hover_key = key.clone();
        let hover_bounds = bounds.clone();
        let click_key = key.clone();
        let click_bounds = bounds.clone();
        let control = button
            .id(key.clone())
            .relative()
            .cursor_pointer()
            .tab_index(0)
            .aria_label(format!(
                "{} {label}, {}% left",
                provider(m.account.provider),
                m.left
            ))
            .focus_visible(|s| s.shadow(self.inset_focus_ring(0.)))
            .child(chat::capture_bounds(&bounds))
            .on_hover(cx.listener(move |this, over: &bool, w, cx| {
                let view = &mut this.preferences.usage;
                if view.menu.is_some() || view.limit_detail.as_ref().is_some_and(|d| d.pinned) {
                    return;
                }
                if *over
                    && view
                        .limit_detail
                        .as_ref()
                        .is_none_or(|d| d.key != hover_key)
                {
                    view.limit_detail = Some(Detail::new(hover_key.clone(), hover_bounds.get(), w));
                    cx.notify();
                }
                this.limit_hover(&hover_key, false, *over, cx);
            }))
            .on_click(cx.listener(move |this, _, w, cx| {
                let detail = &mut this.preferences.usage.limit_detail;
                if detail
                    .as_ref()
                    .is_some_and(|d| d.key == click_key && d.pinned)
                {
                    *detail = None;
                } else {
                    let mut next = Detail::new(click_key.clone(), click_bounds.get(), w);
                    next.pinned = true;
                    *detail = Some(next);
                }
                cx.stop_propagation();
                cx.notify();
            }));
        let Some(d) = self
            .preferences
            .usage
            .limit_detail
            .as_ref()
            .filter(|d| d.key == key)
        else {
            return control;
        };
        let outside = key.clone();
        let popup =
            self.limit_card(m, d, window, cx)
                .id(format!("detail-{key}"))
                .occlude()
                .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                    this.limit_hover(&key, true, *over, cx)
                }))
                .on_click(|_, _, cx| cx.stop_propagation())
                .on_mouse_down_out(cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                    let detail = &mut this.preferences.usage.limit_detail;
                    if !bounds.get().contains(&e.position)
                        && detail.as_ref().is_some_and(|d| d.key == outside)
                    {
                        *detail = None;
                        cx.notify();
                    }
                }));
        control.child(
            deferred(
                div()
                    .absolute()
                    .left(relative(0.5))
                    .when(d.above, |s| s.top(px(-6.)))
                    .when(!d.above, |s| s.bottom(px(-6.)))
                    .child(
                        anchored()
                            .anchor(if d.above {
                                Anchor::BottomCenter
                            } else {
                                Anchor::TopCenter
                            })
                            .snap_to_window_with_margin(px(8.))
                            .child(popup),
                    ),
            )
            .priority(6),
        )
    }

    fn reset_label(&self, at: i64) -> String {
        let time = self.preferences.usage.limits_now;

        let reset = chrono::DateTime::from_timestamp(at, 0)
            .unwrap()
            .with_timezone(&chrono::Local);
        let today = chrono::DateTime::from_timestamp(time, 0)
            .unwrap()
            .with_timezone(&chrono::Local);
        let clock = if self.uses_24_hour_clock() {
            "%H:%M"
        } else {
            "%-I:%M %p"
        };
        let mut result = String::new();
        if reset.date_naive() != today.date_naive() {
            result.push_str(&reset.format("%-m/%-d ").to_string());
        }
        let relative = match at - time {
            ..=0 => "resets now".to_owned(),
            1..60 => "Resets momentarily".to_owned(),
            seconds => format!("in {}", duration(seconds)),
        };
        result.push_str(&format!("{} · {relative}", reset.format(clock)));
        result
    }

    fn limit_card(&self, m: &Member, d: &Detail, window: &Window, cx: &Context<Self>) -> Div {
        let field = |label: &'static str, value: String| {
            row()
                .items_start()
                .gap(px(12.))
                .child(
                    div()
                        .flex_none()
                        .w(px(72.))
                        .text_color(self.dim())
                        .child(label),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .whitespace_normal()
                        .child(broadcast::label(value, cx)),
                )
        };
        let section = || {
            col()
                .gap(px(4.))
                .pt(px(10.))
                .border_t_1()
                .border_color(self.edge().opacity(0.6))
        };
        let email = row()
            .id("quota-email")
            .cursor_pointer()
            .h(px(16.))
            .tab_index(0)
            .max_w_full()
            .rounded(px(3.))
            .focus_visible(|s| s.shadow(self.inset_focus_ring(0.)))
            .aria_label("Toggle account email visibility")
            .when(d.reveal, |s| {
                s.child(
                    div()
                        .truncate()
                        .child(broadcast::label(m.email.to_owned(), cx)),
                )
            })
            .when(!d.reveal, |s| {
                s.child(
                    div()
                        .h(px(6.))
                        .w(px(136.))
                        .rounded_full()
                        .bg(self.dim().opacity(0.16))
                        .shadow(vec![BoxShadow {
                            inset: false,
                            color: self.fg().opacity(0.2).into(),
                            offset: Point::default(),
                            blur_radius: px(6.),
                            spread_radius: px(1.),
                        }]),
                )
            })
            .on_click(cx.listener(|this, _, _, cx| {
                if let Some(detail) = &mut this.preferences.usage.limit_detail {
                    detail.reveal = !detail.reveal;
                }
                cx.stop_propagation();
                cx.notify();
            }));
        let hint = if d.reveal {
            "Click to hide email"
        } else {
            "Click to reveal email"
        };
        col()
            .w(px(322.).min(window.viewport_size().width - px(48.)))
            .gap(px(10.))
            .p(px(16.))
            .rounded(px(8.))
            .bg(if self.state.options.light {
                self.surface()
            } else {
                self.surface().blend(self.fg().opacity(0.15))
            })
            .shadow_xl()
            .border_1()
            .border_color(self.fg().opacity(0.12))
            .text_size(px(12.))
            .line_height(px(16.))
            .font_weight(FontWeight::NORMAL)
            .text_color(self.fg())
            .child(
                col()
                    .items_start()
                    .gap(px(2.))
                    .child(
                        row()
                            .gap(px(8.))
                            .text_size(px(14.))
                            .line_height(px(20.))
                            .font_weight(weight())
                            .child(chip(m.email))
                            .child(provider(m.account.provider)),
                    )
                    .child(self.with_hint(email, "quota-email", hint.into(), true, cx)),
            )
            .child(
                section()
                    .when_some(m.account.plan.clone(), |s, plan| {
                        s.child(field("Plan", plan))
                    })
                    .child(field("Via", location(m.source))),
            )
            .child(
                section()
                    .child(field("Left", format!("{}%", m.left)))
                    .when_some(m.reset, |s, at| {
                        s.child(field("Resets", self.reset_label(at)))
                    })
                    .when_some(m.even, |s, p| {
                        s.child(field("Even pace", format!("{p}% left by now")))
                    })
                    .when(m.restores > 0, |s| {
                        s.child(field("Restores", format!("+{}% of pool", m.restores)))
                    }),
            )
    }
}
