use super::*;
use chrono::{DateTime, Local};
use std::collections::BTreeMap;
use usage::Metric;

use crate::usage::{Totals, driver, priced};
mod breakdown;
mod chart;
pub(super) use breakdown::ModelDialog;

impl Totals {
    fn is_all_unpriced(&self) -> bool {
        self.records > 0 && self.unpriced_records >= self.records
    }
    fn unpriced_share(&self) -> f64 {
        if self.records == 0 {
            0.
        } else {
            self.unpriced_records as f64 / self.records as f64
        }
    }
    // Monetary totals sum the priced part of the window. The drawer
    // identifies excluded records, and individual models say "Unpriced".
    fn cost(&self) -> String {
        format!("${:.2}", self.usd)
    }
    fn value(&self, metric: Metric) -> String {
        if metric == Metric::Cost {
            self.cost()
        } else {
            compact(self.tokens())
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

fn compact(n: u64) -> String {
    if n < 1000 {
        return n.to_string();
    }
    for (i, unit) in ["K", "M", "B", "T"].into_iter().enumerate() {
        let divisor = 1000u64.pow(i as u32 + 1);
        let value = n as f64 / divisor as f64;
        if value >= 999.5 && unit != "T" {
            continue;
        }
        let digits = if value >= 100. {
            0
        } else if value >= 10. {
            1
        } else {
            2
        };
        let factor = 10u64.pow(digits as u32);
        let step = divisor / factor;
        let rounded = (n / step + u64::from(n % step >= step / 2)) as f64 / factor as f64;
        return if rounded.fract() == 0. {
            format!("{rounded:.0}{unit}")
        } else {
            format!("{rounded:.digits$}{unit}")
        };
    }
    n.to_string()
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

fn percent(share: f64) -> String {
    let value = 100. * share;
    if value > 0. && value < 0.1 {
        "<0.1%".into()
    } else if value > 99.9 && value < 100. {
        ">99.9%".into()
    } else {
        format!("{value:.1}%")
    }
}

struct Series {
    name: String,
    totals: Totals,
    sessions: HashSet<Id>,
    buckets: Vec<Totals>,
}

struct Report {
    labels: Vec<String>,
    hours: bool,
    sessions: usize,
    totals: Totals,
    providers: Vec<Series>,
    models: BTreeMap<(String, String), Totals>,
    selected: Option<Series>,
    bars: Vec<Totals>,
    earlier: BTreeMap<String, Totals>,
}

impl Workspace {
    fn usage_summary(&self, cx: &App) -> Report {
        let u = &self.preferences.usage;
        let days = u.days();
        let hours = days == 1;
        let buckets = if hours { 24 } else { days };
        let mut bars = vec![Totals::default(); buckets];
        let now = DateTime::from_timestamp(u.reference_time, 0)
            .map(|d| d.with_timezone(&Local))
            .unwrap_or_else(Local::now);
        // The hourly window ends at the last complete minute. The first
        // sample is 24 hours ago, even across daylight-saving changes.
        let until = now.timestamp().div_euclid(60) * 60;
        let labels = (0..buckets)
            .rev()
            .map(|offset| {
                if hours {
                    (now - chrono::Duration::hours(offset as i64 + 1))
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
        let mut totals = Totals::default();
        let mut models = BTreeMap::<_, Totals>::new();
        // Only the open model needs a time series. Avoid keeping 90 days
        // of empty buckets per model for large imported histories.
        let mut selected = u.model.as_ref().map(|model| Series {
            name: model.key.0.clone(),
            totals: Totals::default(),
            sessions: HashSet::new(),
            buckets: vec![Totals::default(); buckets],
        });
        let mut providers = BTreeMap::<String, Series>::new();
        let mut earlier = BTreeMap::<String, Totals>::new();
        let mut sessions = crate::usage::Sessions::default();
        let hosts = self.report_hosts(cx);
        for host in &hosts {
            sessions.register(&host.state, |name| {
                !u.hidden.contains(name) && host.pref_on(&format!("usage.show.{name}"), false)
            });
        }
        for host in hosts {
            let prices = host.usage_prices();
            let show =
                |p: &str| !u.hidden.contains(p) && host.pref_on(&format!("usage.show.{p}"), false);
            let threads = host
                .state
                .threads
                .iter()
                .map(|t| (t.id, t.usage_samples.as_slice(), Some(&t.usage_by_provider)));
            let files = u
                .local_history(host)
                .map(|h| (Id::nil(), h.samples.as_slice(), None));
            for (thread_id, samples, provider_totals) in threads.chain(files) {
                let mut reported = BTreeMap::<&str, Usage>::new();
                for item in samples {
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
                        (until - 1).saturating_sub(item.timestamp).div_euclid(3600)
                    } else {
                        now.date_naive()
                            .signed_duration_since(utc.with_timezone(&Local).date_naive())
                            .num_days()
                    };
                    if !(0..buckets as i64).contains(&offset) {
                        continue;
                    }
                    if !sessions.include(host.state.environment_id, thread_id, item) {
                        continue;
                    }
                    let (label, amount) =
                        priced(&prices, item, driver(&host.state, &item.provider));
                    let index = buckets - 1 - offset as usize;
                    bars[index].merge(&amount);
                    totals.merge(&amount);
                    let key = (item.provider.clone(), label.into_owned());
                    if u.model.as_ref().is_some_and(|m| m.key == key)
                        && let Some(series) = &mut selected
                    {
                        series.buckets[index].merge(&amount);
                        series.totals.merge(&amount);
                    }
                    models.entry(key).or_default().merge(&amount);
                    let series = providers
                        .entry(item.provider.clone())
                        .or_insert_with(|| Series {
                            name: item.provider.clone(),
                            totals: Totals::default(),
                            sessions: HashSet::new(),
                            buckets: vec![Totals::default(); buckets],
                        });
                    series.totals.merge(&amount);
                    series.buckets[index].merge(&amount);
                    series
                        .sessions
                        .insert(item.imported_session.unwrap_or(thread_id));
                }
                for (provider, usage) in provider_totals.into_iter().flatten() {
                    if !show(provider) {
                        continue;
                    }
                    let known = reported.get(provider.as_str()).copied().unwrap_or_default();
                    let item = UsageSample {
                        provider: provider.clone(),
                        usage: Usage {
                            input: usage.input.saturating_sub(known.input),
                            output: usage.output.saturating_sub(known.output),
                            reasoning: usage.reasoning.saturating_sub(known.reasoning),
                            cached: usage.cached.saturating_sub(known.cached),
                            cache_write: usage.cache_write.saturating_sub(known.cache_write),
                            cache_write_hour: usage
                                .cache_write_hour
                                .saturating_sub(known.cache_write_hour),
                        },
                        ..Default::default()
                    };
                    let historic = Totals::unpriced(&item, driver(&host.state, provider));
                    if historic.tokens() > 0 {
                        earlier
                            .entry(provider.clone())
                            .or_default()
                            .merge(&historic);
                    }
                }
            }
        }
        let mut providers = providers.into_values().collect::<Vec<_>>();
        providers.sort_by(|a, b| {
            b.totals
                .amount(u.metric)
                .total_cmp(&a.totals.amount(u.metric))
                .then_with(|| b.totals.tokens().cmp(&a.totals.tokens()))
        });
        Report {
            labels,
            hours,
            sessions: providers.iter().map(|s| s.sessions.len()).sum(),
            totals,
            models,
            selected,
            providers,
            bars,
            earlier,
        }
    }

    pub(super) fn usage_report(
        &self,
        width: f32,
        window: &Window,
        cx: &Context<Self>,
    ) -> (Div, Option<Stateful<Div>>) {
        let r = self.usage_summary(cx);
        let metric = self.preferences.usage.metric;
        let sessions = format!(
            "{} session{}{}",
            count(r.sessions as u64),
            if r.sessions == 1 { "" } else { "s" },
            if metric == Metric::Cost {
                " · API estimate"
            } else {
                ""
            },
        );
        let mut subtitle = row()
            .gap(px(4.))
            .text_color(self.dim())
            .child(small().child(sessions));
        if metric == Metric::Cost && r.totals.has_unpriced() {
            let notice = format!(
                "API estimate excludes {} unpriced records.",
                percent(r.totals.unpriced_share())
            );
            let id: SharedString = "unpriced-usage".into();
            let trigger = self.preferences.discovery.control(&id, cx);
            let info = div()
                .id(id.clone())
                .track_focus(&trigger)
                .tab_index(0)
                .aria_label("Unpriced usage details")
                .focus_visible(|s| s.shadow(self.inset_focus_ring(1.)))
                .child(icon("info").size(px(12.)));
            subtitle = subtitle.child(self.usage_hint(
                info,
                id.to_string(),
                broadcast::label(notice, cx),
                trigger.is_focused(window),
                cx,
            ));
        }
        let mut summary = col()
            .w(px(288.))
            .gap(px(4.))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(36.))
                    .line_height(px(40.))
                    .child(broadcast::label(r.totals.value(metric), cx)),
            )
            .child(subtitle);
        for series in &r.providers {
            let name = &series.name;
            let amount = &series.totals;
            let number = series.sessions.len();
            let (units, other) = if metric == Metric::Cost {
                ("cost", format!("{} tokens", compact(amount.tokens())))
            } else {
                ("tokens", amount.cost())
            };
            let total = r.totals.amount(metric);
            let share = if total > 0. {
                amount.amount(metric) / total
            } else {
                0.
            };
            let subtitle = format!("{} of {units} · {other}", percent(share));
            summary =
                summary
                    .child(
                        row()
                            .gap(px(7.))
                            .mt(px(14.))
                            .child(
                                div()
                                    .size(px(8.))
                                    .flex_none()
                                    .rounded_full()
                                    .bg(self.series_color(name)),
                            )
                            .child(self.logo(name, 16.))
                            .child(div().min_w_0().truncate().child(broadcast::label(
                                usage::provider_label(name).to_owned(),
                                cx,
                            )))
                            .child(small().text_color(self.dim()).child(format!(
                                "{number} session{}",
                                if number == 1 { "" } else { "s" }
                            )))
                            .child(spacer())
                            .child(broadcast::label(amount.value(metric), cx)),
                    )
                    .child(
                        small()
                            .text_color(self.dim())
                            .child(broadcast::label(subtitle, cx)),
                    );
        }
        let chart = self.usage_chart(&r, None, cx);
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
            .children(self.history_notices(cx))
            .child(top.flex_none())
            .child(self.usage_totals(&r.totals, "overall", cx))
            .child(self.usage_breakdown(&r, cx));
        if r.totals.has_unpriced() || r.totals.unknown_savings() {
            body = body.child(
                row()
                    .flex_wrap()
                    .gap(px(8.))
                    .child(
                        muted_label("Estimates exclude usage without a known price.")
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
        let detail = self
            .preferences
            .usage
            .model
            .as_ref()
            .filter(|dialog| r.models.contains_key(&dialog.key))
            .map(|dialog| self.model_dialog(&r, dialog, window, cx));
        (body, detail)
    }
}
