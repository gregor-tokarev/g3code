use super::*;
mod detail;
mod pool;
pub(super) use detail::Detail;
use pool::{Member, Pool};

fn provider(driver: QuotaProvider) -> &'static str {
    match driver {
        QuotaProvider::Claude => "Claude",
        QuotaProvider::Codex => "Codex",
        QuotaProvider::Grok => "Grok Build",
    }
}

fn duration(seconds: i64) -> String {
    match seconds {
        86400.. => format!("{}d {}h", seconds / 86400, seconds / 3600 % 24),
        3600.. => format!("{}h {}m", seconds / 3600, seconds / 60 % 60),
        _ => format!("{}m", (seconds / 60).max(1)),
    }
}

fn chip(email: &str) -> Div {
    let hash = email
        .encode_utf16()
        .fold(0_i32, |h, c| h.wrapping_mul(31).wrapping_add(i32::from(c)));
    let hue = (hash.unsigned_abs() % 360) as f32;
    let initials = email
        .split('@')
        .take(2)
        .filter_map(|s| s.chars().next())
        .collect::<String>()
        .to_uppercase();
    row()
        .size(px(16.))
        .flex_none()
        .justify_center()
        .rounded_full()
        .text_size(px(10.))
        .line_height(px(12.))
        .font_weight(FontWeight::SEMIBOLD)
        .bg(palette::oklch(0.85, 0.08, hue))
        .text_color(palette::oklch(0.35, 0.1, hue))
        .child(initials)
}

fn stripes(color: Rgba, percent: f64) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let width = unscale_px(bounds.size.width);
            let height = unscale_px(bounds.size.height);
            let mut lines = PathBuilder::stroke(px(std::f32::consts::FRAC_1_SQRT_2));
            let mut offset = 2.;
            while offset < width + height {
                lines.move_to(
                    bounds.origin + point(px((offset - height).max(0.)), px(offset.min(height))),
                );
                lines.line_to(
                    bounds.origin + point(px(offset.min(width)), px((offset - width).max(0.))),
                );
                offset += 7.;
            }
            if let Ok(path) = lines.build() {
                window.paint_path(path, color.opacity(0.20));
            }
        },
    )
    .absolute()
    .top_0()
    .bottom_0()
    .right_0()
    .w(relative(percent as f32 / 100.))
}

impl Workspace {
    pub(super) fn limit_sections(
        &self,
        width: f32,
        window: &Window,
        cx: &Context<Self>,
    ) -> (Div, bool) {
        let u = &self.preferences.usage;
        let show_used = self.pref_on("usage-limits-show-used", false);
        let time = u.limits_now;
        let stacked = window.viewport_size().width < px(768.);
        let inner = (width - if u.phone { 40. } else { 50. }).min(976.) - 34.;
        let compact = inner - if stacked { 0. } else { 200. } < 672.;
        let mut list = col()
            .gap(px(32.))
            .text_size(px(14.))
            .line_height(px(20.))
            .text_color(self.fg());
        let mut any = false;
        let sources = self
            .report_hosts(cx)
            .into_iter()
            .flat_map(|host| host.state.quota_sources.iter())
            .collect::<Vec<_>>();
        for group in pool::collect(&sources, time) {
            let name = provider(group.driver);
            if u.hidden.contains(name) {
                continue;
            }
            any = true;
            let color = if group.driver == QuotaProvider::Claude {
                rgb(0xd97757)
            } else {
                self.fg()
            };
            let mut section = col().gap(px(12.)).child(
                row()
                    .gap(px(8.))
                    .h(px(20.))
                    .font_weight(weight())
                    .child(row().size(px(20.)).justify_center().child(
                        provider_icon(name).text_color(if group.driver == QuotaProvider::Claude {
                            color
                        } else {
                            self.fg().opacity(0.8)
                        }),
                    ))
                    .child(name),
            );
            for pool in &group.windows {
                let mut summary = col()
                    .gap(px(4.))
                    .flex_none()
                    .when(!stacked, |s| s.w(px(176.)))
                    .child(div().font_weight(weight()).child(pool.label.to_owned()))
                    .child(self.pool_headline(pool, group.driver, show_used, cx));
                if pool.columns.len() > 1
                    && let Some((at, part)) = pool.next
                {
                    summary = summary.child(
                        row()
                            .text_size(px(12.))
                            .line_height(px(16.))
                            .gap(px(3.))
                            .child(div().font_weight(weight()).child(format!("↻ +{part}%")))
                            .child(
                                div()
                                    .text_color(self.dim())
                                    .child(format!("in {}", duration(at - time))),
                            ),
                    );
                }
                let mut bars = row().gap(px(4.)).w_full();
                let mut legend = col().gap(px(4.)).min_w_0().when(!stacked, |s| s.flex_1());
                let mut entries = Vec::new();
                for (slot, member) in pool.columns.iter().enumerate() {
                    let Some(member) = member else {
                        bars = bars.child(spacer());
                        continue;
                    };
                    let number = slot + 1;
                    let shared = pool.columns.len() > 1;
                    let bar = self.limit_bar(member, number, color, compact, shared, show_used);
                    bars =
                        bars.child(self.limit_trigger(bar, member, pool.label, false, window, cx));
                    if compact {
                        let pct = if show_used {
                            100 - member.left
                        } else {
                            member.left
                        };
                        let label = row()
                            .h(px(28.))
                            .w_full()
                            .rounded(px(6.))
                            .gap(px(6.))
                            .px(px(8.))
                            .hover(|s| s.bg(self.over()))
                            .child(
                                row()
                                    .size(px(16.))
                                    .justify_center()
                                    .rounded(px(4.))
                                    .bg(color.opacity(0.35))
                                    .text_color(self.fg().opacity(0.8))
                                    .text_size(px(10.))
                                    .line_height(px(12.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(number.to_string()),
                            )
                            .child(chip(member.email))
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(format!("{pct}%")),
                            )
                            .child(spacer())
                            .children(self.limit_countdown(member, true));
                        entries
                            .push(self.limit_trigger(label, member, pool.label, true, window, cx));
                    }
                }
                legend = legend.child(bars).children(entries);
                let card = if stacked {
                    col().gap(px(12.))
                } else {
                    row().gap(px(24.))
                };
                section = section.child(
                    card.p(px(16.))
                        .border_1()
                        .border_color(self.edge().opacity(0.6))
                        .rounded(px(8.))
                        .child(summary)
                        .child(legend),
                );
            }
            list = list.child(section);
        }
        // A partial refresh must not make an old reading look current.
        for source in sources
            .iter()
            .filter(|s| s.enabled && !s.status.is_empty() && !s.readings.is_empty())
        {
            list = list.child(small().text_color(self.dim()).child(source.status.clone()));
        }
        // HTTP v1 feeds carry arbitrary labels and no provider or plan identity.
        for source in sources.iter().filter(|s| {
            s.enabled && (!s.hub || !s.readings.iter().any(|r| r.hub_account.is_some()))
        }) {
            any = true;
            let mut group = col()
                .gap(px(8.))
                .p(px(16.))
                .rounded(px(8.))
                .border_1()
                .border_color(self.edge().opacity(0.6))
                .child(
                    div()
                        .font_weight(weight())
                        .child(quotas::label(source).to_owned()),
                );
            if source.readings.is_empty() {
                let text = if source.status.is_empty() {
                    "Refreshing…"
                } else {
                    &source.status
                };
                group = group.child(div().text_color(self.dim()).child(text.to_owned()));
            }
            for reading in &source.readings {
                let mut line = row().gap(px(6.));
                if source.hub {
                    line = line.child(chip(&reading.account));
                } else {
                    line = line.child(broadcast::label(reading.account.clone(), cx));
                }
                let used = reading.used.clamp(0., 100.);
                group = group.child(
                    line.child(reading.label.clone())
                        .child(spacer())
                        .child(if show_used {
                            format!("{}% used", used.round())
                        } else {
                            format!("{}% left", (100. - used).round())
                        })
                        .when_some(pool::reset_time(reading), |s, t| {
                            s.child(small().text_color(self.dim()).child(if t > time {
                                format!("resets in {}", duration(t - time))
                            } else {
                                "resets now".into()
                            }))
                        }),
                );
            }
            list = list.child(group);
        }
        (list, any)
    }

    fn pool_headline(
        &self,
        pool: &Pool,
        driver: QuotaProvider,
        show_used: bool,
        cx: &Context<Self>,
    ) -> Div {
        let pct = if show_used {
            100 - pool.left
        } else {
            pool.left
        };
        row()
            .gap(px(8.))
            .h(px(36.))
            .child(
                div()
                    .text_size(px(30.))
                    .line_height(px(36.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(format!("{pct}%")),
            )
            .child(
                row()
                    .pt(px(12.))
                    .gap(px(8.))
                    .text_color(self.dim())
                    .child(if show_used { "used" } else { "left" })
                    .when_some(pool.pace, |s, pace| {
                        let id = format!("limit-pace-{driver:?}-{}", pool.label);
                        let hint = match pace {
                            "trending-up" => {
                                "Ahead of pace: spending faster than the window elapses"
                            }
                            "trending-down" => {
                                "Under pace: headroom left for the rest of the window"
                            }
                            _ => "On pace with the window",
                        };
                        s.child(
                            self.with_hint(
                                row()
                                    .id(id.clone())
                                    .child(icon(pace).size(px(14.)).text_color(self.dim())),
                                id,
                                hint.into(),
                                true,
                                cx,
                            ),
                        )
                    }),
            )
    }

    fn limit_countdown(&self, m: &Member, legend: bool) -> Option<Div> {
        let remaining = m.reset? - self.preferences.usage.limits_now;
        Some(
            div()
                .text_size(px(11.))
                .line_height(px(16.))
                .whitespace_nowrap()
                .min_w_0()
                .overflow_hidden()
                .when(legend, |s| s.text_color(self.dim()))
                .when(!legend, |s| {
                    s.px(px(6.))
                        .py(px(2.))
                        .rounded(px(4.))
                        .bg(self.bg().opacity(0.85))
                })
                .child(match remaining {
                    ..=0 => "resets now".into(),
                    1..60 => "Resets momentarily".into(),
                    _ => format!("↻ {}", duration(remaining)),
                }),
        )
    }

    fn limit_bar(
        &self,
        m: &Member,
        number: usize,
        color: Rgba,
        compact: bool,
        shared: bool,
        show_used: bool,
    ) -> Div {
        let muted = self.scheme_color(
            "muted",
            rgb(if self.state.options.light {
                0xf4f4f5
            } else {
                0x181818
            }),
        );
        let pct = if show_used { 100 - m.left } else { m.left };
        let hatch = if show_used {
            0.
        } else {
            m.refill.min(f64::from(100 - m.left))
        };
        let even = m.even.map(|p| if show_used { 100 - p } else { p });
        let bar = row()
            .relative()
            .flex_1()
            .min_w_0()
            .h(px(if compact { 20. } else { 32. }))
            .rounded(px(6.))
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .overflow_hidden()
                    .rounded(px(6.))
                    .bg(muted)
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .h_full()
                            .rounded(px(6.))
                            .w(relative(f32::from(pct) / 100.))
                            .bg(color.opacity(0.35)),
                    )
                    .when(hatch > 0. && m.reset.is_some(), |s| {
                        s.child(stripes(color, hatch))
                    })
                    .when_some(even, |s, p| {
                        s.child(
                            div().absolute().inset_0().child(
                                div().relative().h_full().child(
                                    div()
                                        .absolute()
                                        .when(p == 0, |s| s.left_0())
                                        .when(p == 100, |s| s.right_0())
                                        .when(p > 0 && p < 100, |s| {
                                            s.left(relative(f32::from(p) / 100.)).ml(px(-3.))
                                        })
                                        .h_full()
                                        .w(px(6.))
                                        .bg(muted)
                                        .child(
                                            div()
                                                .absolute()
                                                .inset(px(2.))
                                                .rounded_full()
                                                .bg(self.fg()),
                                        ),
                                ),
                            ),
                        )
                    }),
            );
        if compact {
            return bar.justify_center().child(
                div()
                    .text_size(px(10.))
                    .line_height(px(12.))
                    .text_color(self.fg().opacity(0.8))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(number.to_string()),
            );
        }
        bar.child(
            row()
                .relative()
                .px(px(8.))
                .w_full()
                .h_full()
                .gap(px(6.))
                .overflow_hidden()
                .when(shared, |s| {
                    s.child(chip(m.email)).child(
                        div()
                            .whitespace_nowrap()
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(format!("{pct}%")),
                    )
                })
                .child(spacer())
                .children(self.limit_countdown(m, false)),
        )
    }
}
