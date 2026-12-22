use super::*;

fn scale(max: f64, cost: bool) -> (f64, usize) {
    if max <= 0. || !max.is_finite() {
        return (1., 1);
    }
    let rough = max / 4.;
    let magnitude = 10f64.powf(rough.log10().floor());
    let step = [1., 2., 5., 10.]
        .into_iter()
        .map(|v| v * magnitude)
        .find(|v| *v >= rough)
        .unwrap_or(rough)
        .max(if cost { 0.01 } else { 1. });
    let levels = (max / step).ceil().max(1.) as usize;
    (step * levels as f64, levels)
}

// Monotone cubic interpolation keeps the line inside adjacent samples.
// Slopes use equally spaced time slots, so they are changes per bucket.
fn tangents(values: &[f64]) -> Vec<f64> {
    let mut slopes = vec![0.; values.len()];
    let last = values.len() - 1;
    slopes[0] = values[1] - values[0];
    slopes[last] = values[last] - values[last - 1];
    for i in 1..last {
        let a = values[i] - values[i - 1];
        let b = values[i + 1] - values[i];
        if a * b > 0. {
            slopes[i] = (a + b) / 2.;
        }
    }
    for i in 0..last {
        let limit = 3. * (values[i + 1] - values[i]).abs();
        let magnitude = slopes[i].hypot(slopes[i + 1]);
        if magnitude > limit {
            slopes[i] *= limit / magnitude;
            slopes[i + 1] *= limit / magnitude;
        }
    }
    slopes
}

fn usd(amount: f64) -> String {
    let text = format!("${amount:.9}");
    let trimmed = text.trim_end_matches('0');
    if trimmed.ends_with('.') || trimmed.split('.').nth(1).is_some_and(|d| d.len() < 2) {
        format!("${amount:.2}")
    } else {
        trimmed.to_owned()
    }
}

impl Workspace {
    pub(super) fn series_color(&self, name: &str) -> Rgba {
        match name {
            "Codex" => self.fg(),
            "Claude" => rgb(0xd97757),
            "Pi" => rgb(0x10b981),
            "Grok Build" => rgb(0x9f8cfa),
            "OpenCode" => rgb(0x3b82f6),
            "Antigravity" => rgb(0xe3ab2b),
            _ => self.settings_accent(),
        }
    }

    pub(super) fn usage_chart(
        &self,
        r: &Report,
        detail: Option<&Series>,
        cx: &Context<Self>,
    ) -> Div {
        let metric = if detail.is_some_and(|s| s.totals.is_all_unpriced()) {
            Metric::Tokens
        } else {
            self.preferences.usage.metric
        };
        let cost = metric == Metric::Cost;
        let n = r.labels.len();
        let providers = detail.map(std::slice::from_ref).unwrap_or(&r.providers);
        let bars = detail.map(|s| &s.buckets).unwrap_or(&r.bars);
        let scope = if detail.is_some() {
            "model-period"
        } else {
            "usage-period"
        };
        let series = providers
            .iter()
            .map(|line| {
                let data = line
                    .buckets
                    .iter()
                    .map(|v| v.amount(metric))
                    .collect::<Vec<_>>();
                (self.series_color(&line.name), data)
            })
            .collect::<Vec<_>>();
        let max = series
            .iter()
            .flat_map(|(_, values)| values)
            .copied()
            .fold(0., f64::max);
        let (ceiling, levels) = scale(max, cost);
        let grid = self.settings_line();
        let plot = canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                let x = |index: usize| {
                    bounds.left() + bounds.size.width * (index as f32 / (n - 1) as f32)
                };
                let y = |value: f64| {
                    bounds.bottom() - bounds.size.height * ((value / ceiling).clamp(0., 1.) as f32)
                };
                let mut guides = PathBuilder::stroke(px(1.));
                for i in 0..=levels {
                    let top = y(ceiling * i as f64 / levels as f64);
                    guides.move_to(point(bounds.left(), top));
                    guides.line_to(point(bounds.right(), top));
                }
                if let Ok(path) = guides.build() {
                    window.paint_path(path, grid);
                }
                for (color, values) in &series {
                    let mut line = PathBuilder::stroke(px(1.6));
                    let mut area = PathBuilder::fill();
                    area.move_to(point(x(0), bounds.bottom()));
                    let start = point(x(0), y(values[0]));
                    line.move_to(start);
                    area.line_to(start);
                    let slope = tangents(values);
                    for i in 1..n {
                        let dx = (x(i) - x(i - 1)) / 3.;
                        let to = point(x(i), y(values[i]));
                        let a = point(x(i - 1) + dx, y(values[i - 1] + slope[i - 1] / 3.));
                        let b = point(x(i) - dx, y(values[i] - slope[i] / 3.));
                        line.cubic_bezier_to(to, a, b);
                        area.cubic_bezier_to(to, a, b);
                    }
                    area.line_to(point(x(n - 1), bounds.bottom()));
                    area.close();
                    if let Ok(path) = area.build() {
                        window.paint_path(path, color.opacity(0.08));
                    }
                    if let Ok(path) = line.build() {
                        window.paint_path(path, *color);
                    }
                }
            },
        )
        .absolute()
        .inset_0();
        let interval = if r.hours { "Hourly" } else { "Daily" };
        let units = if cost { "cost" } else { "processed tokens" };
        let mut chart = row().relative().h_full().flex_1().min_w_0().child(plot);
        for (i, total) in bars.iter().enumerate() {
            let hit = div()
                .id((scope, i))
                .flex_grow(if i == 0 || i + 1 == n { 0.5 } else { 1. })
                .flex_basis(px(0.))
                .h_full();
            if total.records == 0 {
                chart = chart.child(hit);
                continue;
            }
            let mut lines = vec![r.labels[i].clone()];
            for provider in providers {
                let part = &provider.buckets[i];
                if part.records == 0 {
                    continue;
                }
                let cost = if part.is_all_unpriced() {
                    "Unpriced".to_string()
                } else {
                    usd(part.usd)
                };
                lines.push(format!(
                    "{} · {} tokens · {cost}",
                    usage::provider_label(&provider.name),
                    count(part.tokens())
                ));
            }
            let detail = broadcast::label(lines.join("\n"), cx);
            let hit = hit.hover(|s| s.bg(rgba(0x88888822)));
            chart = chart.child(self.with_hint(hit, format!("{scope}-{i}"), detail, true, cx));
        }
        let axis = col()
            .w(px(64.))
            .h_full()
            .justify_between()
            .items_end()
            .pr(px(8.))
            .text_color(self.dim())
            .text_size(px(10.))
            .children((0..=levels).rev().map(|k| {
                let value = ceiling * k as f64 / levels as f64;
                div().child(if k == 0 {
                    "0".into()
                } else if max == 0. {
                    String::new()
                } else if cost {
                    broadcast::label(format!("${value:.2}"), cx)
                } else {
                    compact(value.round() as u64)
                })
            }));
        col()
            .flex_1()
            .min_w_0()
            .h(px(if detail.is_some() { 248. } else { 278. }))
            .flex_none()
            .when(detail.is_none(), |s| {
                s.child(
                    div()
                        .font_weight(weight())
                        .child(format!("{interval} {units}")),
                )
            })
            .child(row().mt(px(16.)).flex_1().child(axis).child(chart))
            .child(
                row()
                    .h(px(18.))
                    .pl(px(64.))
                    .text_size(px(10.))
                    .text_color(self.dim())
                    .justify_between()
                    .children([0, n / 2, n - 1].map(|i| div().child(r.labels[i].clone()))),
            )
    }

    pub(super) fn usage_totals(&self, totals: &Totals, scope: &str, cx: &Context<Self>) -> Div {
        let cost = self.preferences.usage.metric == Metric::Cost;
        let data = [
            ("Processed tokens", totals.tokens()),
            ("Cached input", totals.cached),
            ("Uncached input", totals.input),
            ("Output", totals.output),
        ];
        let mut stats = row().gap(px(24.)).flex_wrap();
        let stat = |title: &str, value: String, hint: String| {
            let id = format!("usage-{scope}-{title}");
            self.with_hint(
                col()
                    .id(id.clone())
                    .flex_1()
                    .min_w(px(100.))
                    .gap(px(2.))
                    .child(small().text_color(self.dim()).child(title.to_owned()))
                    .child(
                        div()
                            .text_size(px(16.))
                            .line_height(px(24.))
                            .font_weight(weight())
                            .child(broadcast::label(value, cx)),
                    ),
                id,
                broadcast::label(hint, cx),
                true,
                cx,
            )
        };
        for (label, n) in data {
            stats = stats.child(stat(
                label,
                compact(n),
                format!("{label} · {} tokens", count(n)),
            ));
        }
        let savings = if totals.unknown_savings() && totals.priced_cache == 0 {
            (
                "Unavailable".to_owned(),
                "No cache-read price for this selection.".to_owned(),
            )
        } else {
            let suffix = if totals.unknown_savings() {
                " (partial)"
            } else {
                ""
            };
            (
                format!("${:.2}{suffix}", totals.savings),
                format!("Cache savings · {}{suffix}", usd(totals.savings)),
            )
        };
        stats = stats.child(stat("Cache savings", savings.0, savings.1));
        let mut section = col()
            .flex_none()
            .gap(px(12.))
            .child(div().font_weight(weight()).child("Totals"))
            .child(stats);
        let mut breakdowns = row().flex_wrap().items_start().gap(px(48.));
        for kind in [
            if cost { BarKind::Cost } else { BarKind::Tokens },
            BarKind::Speed,
        ] {
            if !cost && matches!(kind, BarKind::Speed) {
                continue;
            }
            if let Some(bar) = self.usage_share(totals, kind, scope, cx) {
                breakdowns = breakdowns.child(bar);
            }
        }
        section = section.child(breakdowns.mt(px(12.)));
        section
    }

    pub(super) fn usage_share(
        &self,
        totals: &Totals,
        kind: BarKind,
        scope: &str,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let other = totals.output.saturating_sub(totals.reasoning);
        let cost = !matches!(kind, BarKind::Tokens);
        let title = match kind {
            BarKind::Speed => "Cost by speed",
            BarKind::Cost => "Cost by type",
            BarKind::Tokens => "Tokens by type",
        };
        let [input, read, write, output] = totals.categories;
        let segments = if matches!(kind, BarKind::Speed) {
            if totals.fast + totals.ultrafast <= 0. {
                return None;
            }
            [
                (
                    "Standard",
                    (totals.usd - totals.fast - totals.ultrafast).max(0.),
                ),
                ("Fast", totals.fast),
                ("Ultrafast", totals.ultrafast),
                ("", 0.),
                ("", 0.),
            ]
        } else if cost {
            [
                ("Input", input),
                ("Cache read", read),
                ("Cache write", write),
                ("Output", output),
                (
                    "Other",
                    if totals.unsplit >= 0.005 {
                        totals.unsplit
                    } else {
                        0.
                    },
                ),
            ]
        } else {
            [
                ("Input", totals.input as f64),
                ("Cache read", totals.cached as f64),
                ("Cache write", totals.write as f64),
                ("Thinking", totals.reasoning as f64),
                (
                    if totals.reasoning > 0 {
                        "Other output"
                    } else {
                        "Output"
                    },
                    other as f64,
                ),
            ]
        };
        let sum = if cost {
            totals.usd
        } else {
            totals.tokens() as f64
        };
        if sum <= 0. || !sum.is_finite() {
            return None;
        }
        let mut bar = row().w_full().h(px(8.)).rounded_full().overflow_hidden();
        let mut legend = row().flex_wrap().gap_x(px(16.)).gap_y(px(6.));
        for (i, (title, value)) in segments
            .into_iter()
            .enumerate()
            .filter(|(_, (_, n))| *n > 0.)
        {
            let opacity = match kind {
                BarKind::Speed => [0.24, 0.56, 1.0, 0., 0.][i],
                BarKind::Cost => [0.48, 0.19, 0.65, 1.0, 0.32][i],
                BarKind::Tokens => [0.48, 0.19, 0.65, 0.32, 1.0][i],
            };
            let color = self.fg().opacity(opacity);
            let id = format!("usage-{scope}-{kind:?}-{i}");
            let exact = if cost {
                usd(value)
            } else {
                format!("{} tokens", count(value as u64))
            };
            let detail =
                broadcast::label(format!("{title} · {exact} · {}", percent(value / sum)), cx);
            bar = bar.child(
                div()
                    .flex_basis(px(0.))
                    .flex_grow((100. * value / sum) as f32)
                    .min_w(px(4.))
                    .h_full()
                    .bg(color)
                    .border_r_1()
                    .border_color(self.bg()),
            );
            let text = if cost {
                format!("${value:.2}")
            } else {
                compact(value as u64)
            };
            let label = row()
                .id(id.clone())
                .gap(px(6.))
                .child(div().rounded(px(1.)).size(px(8.)).bg(color))
                .child(small().text_color(self.dim()).child(title))
                .child(small().child(broadcast::label(text, cx)));
            legend = legend.child(self.with_hint(label, id, detail, true, cx));
        }
        Some(
            col()
                .flex_1()
                .min_w(px(248.))
                .max_w(px(462.))
                .gap(px(10.))
                .child(
                    row()
                        .justify_between()
                        .child(div().font_weight(weight()).child(title))
                        .when(matches!(kind, BarKind::Speed), |s| {
                            s.child(small().text_color(self.dim()).child(broadcast::label(
                                format!("Premium ${:.2}", totals.speed_premium),
                                cx,
                            )))
                        }),
                )
                .child(bar)
                .child(legend),
        )
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) enum BarKind {
    Cost,
    Tokens,
    Speed,
}
