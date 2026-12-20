use super::*;
use chrono::{DateTime, Local};
use std::collections::BTreeMap;
use usage::Metric;

#[derive(Clone, Default)]
struct Totals {
    input: u64,
    output: u64,
    cached: u64,
    write: u64,
    usd: f64,
    savings: f64,
    records: u64,
    unpriced_records: u64,
    unknown_savings: bool,
}

impl Totals {
    fn from_sample(item: &UsageSample, rates: Option<[f64; 4]>) -> Self {
        // Claude reports input, cache reads and creation separately. Codex's
        // input count already includes cache reads.
        let usage = item.usage;
        let input = if item.provider == "Claude" {
            usage.input
        } else {
            usage.input.saturating_sub(usage.cached)
        };
        let cached = usage.cached;
        let output = usage.output;
        let write = usage.cache_write;
        let mut totals = Self {
            input,
            output,
            cached,
            write,
            ..Default::default()
        };
        if totals.tokens() > 0 {
            totals.records = 1;
        }
        if let Some([i, o, r, w]) = rates {
            totals.usd =
                (i * input as f64 + o * output as f64 + r * cached as f64 + w * write as f64)
                    / 1_000_000.;
            totals.savings = (i - r) * cached as f64 / 1_000_000.;
        } else {
            totals.usd = item.cost_usd.unwrap_or_default();
            if item.cost_usd.is_none() && totals.tokens() > 0 {
                totals.unpriced_records = 1;
            }
            totals.unknown_savings = cached > 0;
        }
        totals
    }
    fn merge(&mut self, other: &Self) {
        self.input = self.input.saturating_add(other.input);
        self.output = self.output.saturating_add(other.output);
        self.cached = self.cached.saturating_add(other.cached);
        self.write = self.write.saturating_add(other.write);
        self.usd += other.usd;
        self.savings += other.savings;
        self.records = self.records.saturating_add(other.records);
        self.unpriced_records = self.unpriced_records.saturating_add(other.unpriced_records);
        self.unknown_savings |= other.unknown_savings;
    }
    fn is_all_unpriced(&self) -> bool {
        self.records > 0 && self.unpriced_records >= self.records
    }
    fn has_unpriced(&self) -> bool {
        self.unpriced_records > 0
    }
    fn unpriced_share(&self) -> f64 {
        if self.records == 0 {
            0.
        } else {
            self.unpriced_records as f64 / self.records as f64
        }
    }
    fn tokens(&self) -> u64 {
        self.input
            .saturating_add(self.cached)
            .saturating_add(self.write)
            .saturating_add(self.output)
    }
    fn cost(&self) -> String {
        if self.is_all_unpriced() {
            "—".into()
        } else {
            format!("${:.2}", self.usd)
        }
    }
    fn value(&self, metric: Metric) -> String {
        if metric == Metric::Cost {
            self.cost()
        } else {
            count(self.tokens())
        }
    }
    fn amount(&self, metric: Metric) -> f64 {
        if metric == Metric::Cost {
            self.usd
        } else {
            self.tokens() as f64
        }
    }
}

fn count(n: u64) -> String {
    let n = n.to_string();
    let mut out = String::new();
    for (i, c) in n.chars().enumerate() {
        if i > 0 && (n.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

struct Report {
    labels: Vec<String>,
    hours: bool,
    sessions: usize,
    totals: Totals,
    providers: BTreeMap<String, Totals>,
    models: BTreeMap<String, Totals>,
    bars: Vec<Totals>,
    earlier: BTreeMap<String, Totals>,
}

impl Workspace {
    fn usage_summary(&self) -> Report {
        let u = &self.preferences.usage;
        let days = u.days();
        let hours = days == 1;
        let buckets = if hours { 24 } else { days };
        let mut bars = vec![Totals::default(); buckets];
        let now = Local::now();
        let labels = (0..buckets)
            .rev()
            .map(|offset| {
                if hours {
                    (now - chrono::Duration::hours(offset as i64))
                        .format("%-I %p")
                        .to_string()
                } else {
                    (now.date_naive() - chrono::Duration::days(offset as i64))
                        .format("%b %-d")
                        .to_string()
                        .to_uppercase()
                }
            })
            .collect();
        let prices = self.usage_prices();
        let mut totals = Totals::default();
        let mut sessions = HashSet::new();
        let mut models = BTreeMap::<String, Totals>::new();
        let mut providers = BTreeMap::<String, Totals>::new();
        let mut earlier = BTreeMap::<String, Totals>::new();
        let show = |p: &str| {
            !u.hide_environment
                && !u.hidden.contains(p)
                && self.pref_on(&format!("usage.show.{p}"), false)
        };
        for thread in &self.state.threads {
            let mut reported = BTreeMap::<&str, Usage>::new();
            for item in &thread.usage_samples {
                if !show(&item.provider) {
                    continue;
                }
                reported
                    .entry(&item.provider)
                    .or_default()
                    .accumulate(item.usage);
                let Some(utc) = DateTime::from_timestamp(item.timestamp, 0) else {
                    continue;
                };
                let offset = if hours {
                    now.timestamp().div_euclid(3600) - item.timestamp.div_euclid(3600)
                } else {
                    now.date_naive()
                        .signed_duration_since(utc.with_timezone(&Local).date_naive())
                        .num_days()
                };
                if !(0..buckets as i64).contains(&offset) {
                    continue;
                }
                let model = if item.model.is_empty() {
                    format!("{} · Model not recorded", item.provider)
                } else {
                    item.model.clone()
                };
                let mut label = &model;
                // The editor rejects cycles. Bound traversal for profiles
                // imported or edited outside the app as well.
                for _ in 0..prices.len() {
                    let Some(price) = prices.get(label).filter(|p| !p.target.is_empty()) else {
                        break;
                    };
                    label = &price.target;
                }
                let rates = prices.get(label).and_then(|p| p.rates);
                let amount = Totals::from_sample(item, rates);
                bars[buckets - 1 - offset as usize].merge(&amount);
                totals.merge(&amount);
                models.entry(label.to_owned()).or_default().merge(&amount);
                providers
                    .entry(item.provider.clone())
                    .or_default()
                    .merge(&amount);
                sessions.insert((thread.id, item.provider.as_str()));
            }
            for (provider, usage) in &thread.usage_by_provider {
                if !show(provider) {
                    continue;
                }
                let known = reported.get(provider.as_str()).copied().unwrap_or_default();
                let item = UsageSample {
                    provider: provider.clone(),
                    usage: Usage {
                        input: usage.input.saturating_sub(known.input),
                        output: usage.output.saturating_sub(known.output),
                        cached: usage.cached.saturating_sub(known.cached),
                        cache_write: usage.cache_write.saturating_sub(known.cache_write),
                    },
                    ..Default::default()
                };
                let historic = Totals::from_sample(&item, None);
                if historic.tokens() > 0 {
                    earlier
                        .entry(provider.clone())
                        .or_default()
                        .merge(&historic);
                }
            }
        }
        Report {
            labels,
            hours,
            sessions: sessions.len(),
            totals,
            models,
            providers,
            bars,
            earlier,
        }
    }

    fn usage_chart(&self, r: &Report, cx: &Context<Self>) -> Div {
        let metric = self.preferences.usage.metric;
        let units = if metric == Metric::Cost {
            "cost"
        } else {
            "processed tokens"
        };
        let interval = if r.hours { "Hourly" } else { "Daily" };
        let max = r.bars.iter().map(|b| b.amount(metric)).fold(0., f64::max);
        let bars = row()
            .items_end()
            .gap(px(1.))
            .flex_1()
            .h_full()
            .border_b_1()
            .border_color(self.settings_line())
            .children(r.bars.iter().enumerate().map(|(i, bar)| {
                let amount = bar.amount(metric);
                let height = if amount > 0. {
                    ((amount / max) as f32 * 200.).max(2.)
                } else {
                    0.
                };
                let label = r.labels[i].clone();
                let value = bar.value(metric);
                let detail = format!("{label} · {value} {units}");
                col()
                    .id(("usage-bar", i))
                    .h_full()
                    .flex_1()
                    .min_w_0()
                    .justify_end()
                    .when(bar.tokens() > 0, |s| {
                        s.cursor_pointer()
                            .hover(|s| s.bg(rgba(0x88888822)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.toast = Some(detail.clone());
                                cx.notify();
                            }))
                    })
                    .child(
                        div()
                            .rounded_t(px(2.))
                            .w_full()
                            .h(px(height))
                            .bg(self.settings_accent()),
                    )
            }));
        let n = r.labels.len();
        col()
            .flex_1()
            .min_w_0()
            .h(px(278.))
            .flex_none()
            .child(
                div()
                    .font_weight(weight())
                    .child(format!("{interval} {units}")),
            )
            .child(
                row()
                    .mt(px(16.))
                    .flex_1()
                    .child(
                        col()
                            .w(px(64.))
                            .h_full()
                            .justify_between()
                            .items_end()
                            .pr(px(8.))
                            .text_color(self.dim())
                            .text_size(px(10.))
                            .child(if max > 0. {
                                if metric == Metric::Cost {
                                    format!("${max:.2}")
                                } else {
                                    count(max as u64)
                                }
                            } else {
                                String::new()
                            })
                            .child("0"),
                    )
                    .child(bars),
            )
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

    fn usage_totals(&self, totals: &Totals) -> Div {
        let stats = [
            ("Processed tokens", count(totals.tokens())),
            ("Cached input", count(totals.cached)),
            (
                "Uncached input",
                count(totals.input.saturating_add(totals.write)),
            ),
            ("Output", count(totals.output)),
            (
                "Cache savings",
                if totals.unknown_savings && totals.savings == 0. {
                    "—".to_string()
                } else {
                    format!("${:.2}", totals.savings)
                },
            ),
        ];
        col()
            .flex_none()
            .gap(px(12.))
            .child(div().font_weight(weight()).child("Totals"))
            .child(
                row()
                    .gap(px(24.))
                    .flex_wrap()
                    .children(stats.into_iter().map(|(title, value)| {
                        col()
                            .flex_1()
                            .min_w(px(100.))
                            .gap(px(2.))
                            .child(small().text_color(self.dim()).child(title))
                            .child(
                                div()
                                    .text_size(px(16.))
                                    .line_height(px(24.))
                                    .font_weight(weight())
                                    .child(value),
                            )
                    })),
            )
    }

    fn usage_breakdown(&self, r: &Report, cx: &Context<Self>) -> Div {
        let u = &self.preferences.usage;
        let interval = if r.hours { "Hour" } else { "Day" };
        let title = if u.by_date { interval } else { "Model" };
        let controls = self.usage_segments(
            &[("Model", 64.), (interval, if r.hours { 55. } else { 49. })],
            title,
            cx,
        );
        let head = row()
            .h(px(28.))
            .justify_between()
            .child(div().font_weight(weight()).child("Breakdown"))
            .child(controls);
        let table = row()
            .h(px(33.))
            .px(px(8.))
            .text_size(px(12.))
            .text_color(self.dim())
            .border_b_1()
            .border_color(self.settings_line())
            .when(!u.by_date, |s| s.child(div().w(px(20.)).child("#")))
            .child(div().flex_1().child(title))
            .when(u.by_date, |s| {
                s.child(div().w(relative(0.35)).child("Total"))
            })
            .when(!u.by_date, |s| {
                s.child(div().w(px(84.)).text_right().child("Cost"))
                    .child(div().w(px(58.)).text_right().child("Share"))
            })
            .child(div().w(px(70.)).text_right().child("Tokens"));
        let mut body = col().flex_none().child(head).child(table.mt(px(12.)));
        if r.sessions == 0 {
            return body.child(
                row()
                    .h(px(68.))
                    .justify_center()
                    .text_color(self.dim())
                    .child("No activity in this window."),
            );
        }
        let data = if u.by_date {
            r.labels
                .iter()
                .zip(&r.bars)
                .filter(|(_, v)| v.tokens() > 0)
                .rev()
                .collect::<Vec<_>>()
        } else {
            let mut items = r.models.iter().collect::<Vec<_>>();
            items.sort_by(|(_, a), (_, b)| {
                b.amount(u.metric)
                    .total_cmp(&a.amount(u.metric))
                    .then_with(|| b.tokens().cmp(&a.tokens()))
            });
            items
        };
        let total = r.totals.amount(u.metric);
        for (i, (name, value)) in data.into_iter().enumerate() {
            let key = name.clone();
            let unpriced_cost = u.metric == Metric::Cost && value.is_all_unpriced();
            let share = if total > 0. && !unpriced_cost {
                format!("{:.1}%", 100. * value.amount(u.metric) / total)
            } else {
                "—".into()
            };
            let item = row()
                .h(px(40.))
                .px(px(8.))
                .border_b_1()
                .border_color(self.settings_line())
                .when(!u.by_date, |s| {
                    s.child(
                        small()
                            .w(px(20.))
                            .text_color(self.dim())
                            .child((i + 1).to_string()),
                    )
                })
                .child(
                    self.settings_click(format!("usage-name-{i}"), cx, move |this, _, _| {
                        let current = &mut this.preferences.usage.model;
                        *current = if current.as_ref() == Some(&key) {
                            None
                        } else {
                            Some(key.clone())
                        };
                    })
                    .justify_start()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().child(name.clone())),
                )
                .when(u.by_date, |s| {
                    s.child(div().w(relative(0.35)).child(value.cost()))
                })
                .when(!u.by_date, |s| {
                    s.child(if value.is_all_unpriced() {
                        div()
                            .w(px(84.))
                            .text_right()
                            .text_color(self.dim())
                            .child("Unpriced")
                    } else {
                        div().w(px(84.)).text_right().child(value.cost())
                    })
                    .child(
                        small()
                            .w(px(58.))
                            .text_right()
                            .text_color(self.dim())
                            .child(share),
                    )
                })
                .child(div().w(px(70.)).text_right().child(count(value.tokens())));
            body = body.child(item);
            if u.model.as_ref() == Some(name) {
                body = body.child(
                    self.settings_card()
                        .p(px(12.))
                        .child(self.usage_totals(value)),
                );
            }
        }
        body
    }

    pub(super) fn usage_report(&self, width: f32, cx: &Context<Self>) -> Div {
        let r = self.usage_summary();
        let metric = self.preferences.usage.metric;
        let mut summary = col()
            .w(px(288.))
            .gap(px(4.))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(36.))
                    .line_height(px(40.))
                    .child(r.totals.value(metric)),
            )
            .child(small().text_color(self.dim()).child(if metric != Metric::Cost {
                format!(
                    "{} session{}",
                    r.sessions,
                    if r.sessions == 1 { "" } else { "s" }
                )
            } else if r.totals.has_unpriced() {
                let pct = r.totals.unpriced_share() * 100.;
                let share = if pct > 0. && pct < 1. {
                    "<1%".to_owned()
                } else {
                    format!("{pct:.0}%")
                };
                format!(
                    "{} session{} · API estimate excludes {share} unpriced records",
                    r.sessions,
                    if r.sessions == 1 { "" } else { "s" }
                )
            } else {
                format!(
                    "{} session{} · API estimate",
                    r.sessions,
                    if r.sessions == 1 { "" } else { "s" }
                )
            }));
        for (name, amount) in &r.providers {
            summary = summary.child(
                row()
                    .gap(px(8.))
                    .mt(px(12.))
                    .child(self.logo(name, 16.))
                    .child(usage::provider_label(name).to_owned())
                    .child(spacer())
                    .child(amount.value(metric)),
            );
        }
        let chart = self.usage_chart(&r, cx);
        let top = if width < 890. {
            col().gap(px(24.)).child(summary).child(chart.w_full())
        } else {
            row()
                .items_start()
                .gap(px(24.))
                .child(summary)
                .child(chart.flex_1())
        };
        let mut body = col()
            .flex_none()
            .gap(px(24.))
            .child(top.flex_none())
            .child(self.usage_totals(&r.totals))
            .child(self.usage_breakdown(&r, cx));
        if r.totals.has_unpriced() || r.totals.unknown_savings {
            body = body.child(
                row()
                    .flex_wrap()
                    .gap(px(8.))
                    .child(
                        muted_label(
                            "— means costs or savings are unavailable for one or more models.",
                        )
                        .whitespace_normal(),
                    )
                    .child(
                        self.settings_button("edit-prices", cx, |this, w, cx| {
                            this.edit_prices(w, cx)
                        })
                        .child("Model prices"),
                    ),
            );
        }
        if !r.earlier.is_empty() {
            body = body.child(
                self.section(
                    "Undated usage excluded from this window",
                    r.earlier
                        .iter()
                        .map(|(name, amount)| {
                            self.settings_row(
                                name.clone(),
                                "Older native sessions",
                                div().child(format!("{} tokens", count(amount.tokens()))),
                            )
                        })
                        .collect(),
                ),
            );
        }
        body
    }
}
