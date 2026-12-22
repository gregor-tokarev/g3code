//! Shared by Usage and the CLI so an alias, a cache read or a custom
//! instance is accounted for the same way in both places.
pub(crate) use g3_server::usage_rates::{Price, Prices};
use g3_server::{Id, Snapshot, UsageSample};
use std::collections::HashMap;

/// A transcript can be imported on more than one host or appear in a
/// provider folder while its native thread is still updating. Prefer live
/// usage, then an import, then a single copy of the other local counts.
#[derive(Default)]
pub(crate) struct Sessions(HashMap<Id, (Id, Id)>);

impl Sessions {
    pub(crate) fn register(&mut self, state: &Snapshot, show: impl Fn(&str) -> bool) {
        for thread in &state.threads {
            for item in &thread.usage_samples {
                if let Some(id) = item.native_session.or(item.imported_session)
                    && show(&item.provider)
                {
                    let source = (state.environment_id, thread.id);
                    if item.native_session.is_some() {
                        self.0.insert(id, source);
                    } else {
                        self.0.entry(id).or_insert(source);
                    }
                }
            }
        }
    }

    pub(crate) fn include(&mut self, host: Id, thread: Id, item: &UsageSample) -> bool {
        let source = (host, thread);
        item.imported_session
            .is_none_or(|id| *self.0.entry(id).or_insert(source) == source)
    }
}

pub(crate) fn driver<'a>(state: &'a Snapshot, name: &'a str) -> &'a str {
    state
        .providers
        .iter()
        .find(|p| p.name == name)
        .map_or(name, |p| p.driver_name())
}

pub(crate) fn priced<'a>(
    prices: &'a Prices,
    item: &'a UsageSample,
    driver: &str,
) -> (std::borrow::Cow<'a, str>, Totals) {
    let mut label = item.model.trim();
    // Bound traversal for profiles edited outside of the prices editor.
    for _ in 0..prices.len() {
        let Some(price) = prices.get(label).filter(|p| !p.target.is_empty()) else {
            break;
        };
        label = price.target.trim();
    }
    let custom = prices
        .get(label)
        .and_then(|p| p.rates)
        .map(|[input, output, read, write]| Rates {
            input,
            output,
            read: Some(read),
            write,
            write_hour: write,
        });
    let reported = item
        .cost_usd
        .filter(|usd| custom.is_none() && usd.is_finite() && *usd >= 0.);
    let rates = custom
        .map(|r| (r, r))
        .or_else(|| item.list_rates(label, driver));
    let mut amount = Totals::from_sample(item, rates, reported, driver);
    if amount.has_unpriced() {
        amount.unpriced_tokens = amount.tokens();
    }
    match item.speed {
        g3_server::UsageSpeed::Fast => amount.fast = amount.usd,
        g3_server::UsageSpeed::Ultrafast => amount.ultrafast = amount.usd,
        _ => {}
    }
    if label.is_empty() {
        (
            format!("{} · Model not recorded", item.provider).into(),
            amount,
        )
    } else {
        (label.into(), amount)
    }
}

use g3_server::usage_rates::Rates;

#[derive(Clone, Default)]
pub(crate) struct Totals {
    pub(crate) input: u64,
    pub(crate) output: u64,
    pub(crate) reasoning: u64,
    pub(crate) cached: u64,
    pub(crate) write: u64,
    pub(crate) usd: f64,
    pub(crate) categories: [f64; 4],
    pub(crate) speed_premium: f64,
    pub(crate) fast: f64,
    pub(crate) ultrafast: f64,
    pub(crate) unsplit: f64,
    pub(crate) savings: f64,
    pub(crate) records: u64,
    pub(crate) reported_records: u64,
    pub(crate) unpriced_records: u64,
    pub(crate) unpriced_tokens: u64,
    pub(crate) priced_cache: u64,
}

impl Totals {
    pub(crate) fn has_unpriced(&self) -> bool {
        self.unpriced_records > 0
    }
    pub(crate) fn unpriced(item: &UsageSample, driver: &str) -> Self {
        Self::from_sample(item, None, None, driver)
    }

    fn from_sample(
        item: &UsageSample,
        rates: Option<(Rates, Rates)>,
        reported: Option<f64>,
        driver: &str,
    ) -> Self {
        let u = item.usage;
        // Claude and Pi report disjoint input counts. Codex includes cache
        // reads and writes in its input and reasoning in its output.
        let input = if matches!(driver, "Claude" | "Pi") {
            u.input
        } else {
            u.input
                .saturating_sub(u.cached)
                .saturating_sub(u.cache_write)
        };
        let mut amount = Self {
            input,
            cached: u.cached,
            write: u.cache_write,
            output: u.output,
            reasoning: u.reasoning.min(u.output),
            records: item.calls.max(1),
            ..Default::default()
        };
        if let Some(actual) = reported {
            amount.usd = actual;
            amount.reported_records = amount.records;
        }
        let Some((rates, standard)) = rates else {
            if reported.is_none() {
                amount.unpriced_records = amount.records;
            }
            amount.unsplit = amount.usd;
            return amount;
        };
        let hourly = u.cache_write_hour.min(u.cache_write);
        let costs = |rate: Rates| {
            [
                rate.input * input as f64 / 1e6,
                rate.read.unwrap_or(rate.input) * u.cached as f64 / 1e6,
                (rate.write * (u.cache_write - hourly) as f64 + rate.write_hour * hourly as f64)
                    / 1e6,
                rate.output * u.output as f64 / 1e6,
            ]
        };
        let parts = costs(rates);
        let listed = parts.iter().sum::<f64>();
        if let Some(read) = rates.read {
            amount.priced_cache = u.cached;
            amount.savings = (rates.input - read) * u.cached as f64 / 1e6;
        }
        if !listed.is_finite() {
            if reported.is_none() {
                amount.unpriced_records = amount.records;
            }
            amount.unsplit = amount.usd;
        } else if listed > 0. {
            // Keep actual cost when provided, splitting it proportionally
            // according to published rates. A custom row overrides both.
            amount.usd = reported.unwrap_or(listed);
            amount.categories = if reported.is_some() {
                parts.map(|v| (v / listed) * amount.usd)
            } else {
                parts
            };
            amount.speed_premium = (1. - costs(standard).iter().sum::<f64>() / listed) * amount.usd;
        } else {
            amount.unsplit = amount.usd;
        }
        amount
    }

    pub(crate) fn merge(&mut self, other: &Self) {
        self.input = self.input.saturating_add(other.input);
        self.output = self.output.saturating_add(other.output);
        self.reasoning = self.reasoning.saturating_add(other.reasoning);
        self.cached = self.cached.saturating_add(other.cached);
        self.write = self.write.saturating_add(other.write);
        self.usd += other.usd;
        self.savings += other.savings;
        self.speed_premium += other.speed_premium;
        self.fast += other.fast;
        self.ultrafast += other.ultrafast;
        self.unpriced_tokens = self.unpriced_tokens.saturating_add(other.unpriced_tokens);
        self.unsplit += other.unsplit;
        for (part, addition) in self.categories.iter_mut().zip(other.categories) {
            *part += addition;
        }
        self.priced_cache = self.priced_cache.saturating_add(other.priced_cache);
        self.records = self.records.saturating_add(other.records);
        self.reported_records = self.reported_records.saturating_add(other.reported_records);
        self.unpriced_records = self.unpriced_records.saturating_add(other.unpriced_records);
    }

    pub(crate) fn unknown_savings(&self) -> bool {
        self.priced_cache < self.cached
    }
    pub(crate) fn tokens(&self) -> u64 {
        self.input
            .saturating_add(self.cached)
            .saturating_add(self.write)
            .saturating_add(self.output)
    }
}
