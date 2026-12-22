//! Offline USD prices per million tokens, from the public LiteLLM model list.
//! Regenerate with scripts/refresh-usage-prices.py. Source and license appear
//! in About. Neither session data nor model identifiers leave the machine.
use crate::{Usage, UsageSample, UsageSpeed};
use serde::Deserialize;
use std::{collections::HashMap, sync::LazyLock};

pub const SOURCE: &str =
    "https://raw.githubusercontent.com/BerriAI/litellm/main/model_prices_and_context_window.json";

#[derive(Copy, Clone, Deserialize)]
pub struct Rates {
    pub input: f64,
    pub output: f64,
    pub read: Option<f64>,
    pub write: f64,
    pub write_hour: f64,
}

#[derive(Deserialize)]
struct Tier {
    above: u64,
    standard: Rates,
    fast: Option<Rates>,
    ultrafast: Option<Rates>,
}

impl Tier {
    fn price(&self, speed: UsageSpeed) -> Option<Rates> {
        match speed {
            UsageSpeed::Standard => Some(self.standard),
            UsageSpeed::Fast => self.fast,
            UsageSpeed::Ultrafast => self.ultrafast,
        }
    }
}

#[derive(Deserialize)]
struct Group {
    models: Vec<String>,
    rates: Vec<Tier>,
}

#[derive(Deserialize)]
struct Catalog {
    date: String,
    groups: Vec<Group>,
    #[serde(skip)]
    by_name: HashMap<String, usize>,
}

static PRICES: LazyLock<Catalog> = LazyLock::new(|| {
    let mut data: Catalog =
        serde_json::from_str(include_str!("usage-prices.json")).expect("bundled model prices");
    for (index, group) in data.groups.iter_mut().enumerate() {
        data.by_name.extend(
            std::mem::take(&mut group.models)
                .into_iter()
                .map(|model| (model, index)),
        );
    }
    data
});

pub fn date() -> &'static str {
    &PRICES.date
}
pub fn count() -> usize {
    PRICES.by_name.len()
}

fn lookup(model: &str) -> Option<&'static [Tier]> {
    let name = model.split('[').next()?.trim().to_ascii_lowercase();
    match name.rsplit('/').next()? {
        "" | "synthetic" | "<synthetic>" | "sonnet" | "opus" | "haiku" | "fable" => return None,
        _ => {}
    }
    PRICES
        .by_name
        .get(&name)
        .map(|index| PRICES.groups[*index].rates.as_slice())
}

fn tier(model: &str, prompt: u64) -> Option<(&'static Tier, &'static Tier)> {
    let tiers = lookup(model)?;
    let base = tiers.last()?;
    Some((
        tiers.iter().find(|t| prompt > t.above).unwrap_or(base),
        base,
    ))
}

impl Usage {
    pub fn prompt_tokens(self, driver: &str) -> u64 {
        if matches!(driver, "Claude" | "Pi") {
            self.input
                .saturating_add(self.cached)
                .saturating_add(self.cache_write)
        } else {
            self.input
        }
    }
}

impl UsageSample {
    // Legacy hourly aggregates have no call count. Use standard context
    // pricing for those so a busy hour doesn't trigger a long-context tier.
    fn prompt(&self, driver: &str) -> u64 {
        self.usage
            .prompt_tokens(driver)
            .checked_div(self.calls)
            .unwrap_or(0)
    }

    fn rates_for(&self, model: &str, driver: &str) -> Option<(&'static Tier, &'static Tier)> {
        let prompt = self.prompt(driver);
        if driver == "Pi"
            && let Some((_, rate_model)) = model.split_once('/')
        {
            return tier(rate_model, prompt).or_else(|| tier(model, prompt));
        }
        tier(model, prompt)
    }
    pub(crate) fn price_band(&self, driver: &str) -> u64 {
        self.rates_for(&self.model, driver)
            .map_or(0, |(level, _)| level.above)
    }

    pub fn list_rates(&self, model: &str, driver: &str) -> Option<(Rates, Rates)> {
        let (level, base) = self.rates_for(model, driver)?;
        let effective = level
            .price(self.speed)
            .or_else(|| base.price(self.speed))
            .unwrap_or(level.standard);
        Some((effective, level.standard))
    }

    pub(crate) fn merge_usage(&mut self, other: &Self) {
        self.usage.accumulate(other.usage);
        self.calls = self.calls.saturating_add(other.calls);
        self.timestamp = self.timestamp.max(other.timestamp);
        self.cost_usd = self
            .cost_usd
            .zip(other.cost_usd)
            .map(|(a, b)| a + b)
            .filter(|v| v.is_finite());
    }
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Bucket {
    start: i64,
    native_session: Option<crate::Id>,
    provider: String,
    model: String,
    speed: UsageSpeed,
    price_band: u64,
    reported: bool,
}

impl UsageSample {
    pub(crate) fn bucket(&self, driver: &str, now: i64) -> Bucket {
        let unit = if self.timestamp >= now.saturating_sub(86460) {
            60
        } else {
            3600
        };
        Bucket {
            native_session: self.native_session,
            start: self.timestamp.div_euclid(unit).saturating_mul(unit),
            provider: self.provider.clone(),
            model: self.model.clone(),
            price_band: self.price_band(driver),
            speed: self.speed,
            reported: self.cost_usd.is_some(),
        }
    }

    // Keep minute precision for the moving 24-hour report. Fold expired
    // minutes back into hourly buckets on the next active hour. Older builds
    // and explicitly imported samples retain their original attribution.
    pub(crate) fn record(self, dst: &mut Vec<Self>, driver: &str) {
        let now = self.timestamp;
        let this_hour = now.div_euclid(3600);
        let previous = dst
            .iter()
            .rev()
            .find(|s| s.imported_session.is_none() && s.provider == self.provider)
            .map(|s| s.timestamp.div_euclid(3600));
        if let Some(prev) = previous.filter(|h| *h < this_hour) {
            let mut compact = std::collections::BTreeMap::<Bucket, Self>::new();
            dst.retain(|s| {
                if s.imported_session.is_some() || s.calls == 0 || s.provider != self.provider {
                    return true;
                }
                let hour = s.timestamp.div_euclid(3600);
                if hour < prev - 25 || hour >= this_hour - 25 {
                    return true;
                }
                compact
                    .entry(s.bucket(driver, now))
                    .and_modify(|first| first.merge_usage(s))
                    .or_insert_with(|| s.clone());
                false
            });
            if !compact.is_empty() {
                dst.extend(compact.into_values());
                dst.sort_by_key(|s| s.timestamp);
            }
        }
        let band = self.price_band(driver);
        if let Some(bucket) = dst.iter_mut().rev().find(|s| {
            s.imported_session.is_none()
                && s.native_session == self.native_session
                && s.timestamp.div_euclid(60) == now.div_euclid(60)
                && s.provider == self.provider
                && s.model == self.model
                && s.calls > 0
                && s.speed == self.speed
                && s.cost_usd.is_some() == self.cost_usd.is_some()
                && s.price_band(driver) == band
        }) {
            bucket.merge_usage(&self);
        } else {
            dst.push(self);
        }
    }
}

use std::collections::{BTreeMap, HashSet};
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, PartialEq)]
pub struct Price {
    pub target: String,
    pub rates: Option<[f64; 4]>,
    // Older profiles saved the input rate for both blank cache fields.
    // Only new rows can distinguish those from explicitly entered rates.
    #[serde(default)]
    pub implicit_cache: [bool; 2],
}
pub type Prices = BTreeMap<String, Price>;

pub(crate) fn validate_prices(prices: &Prices) -> anyhow::Result<String> {
    use anyhow::ensure;
    let mut validated = HashSet::new();
    for (key, price) in prices {
        ensure!(
            !key.is_empty()
                && key.trim() == key
                && !key.contains(char::is_control)
                && price.target.trim() == price.target
                && !price.target.contains(char::is_control),
            "Use a valid model ID."
        );
        ensure!(
            price.target.is_empty() == price.rates.is_some(),
            "Set a mapping or input and output prices."
        );
        if let Some(rates) = price.rates {
            ensure!(
                rates.into_iter().all(|n| n.is_finite() && n >= 0.),
                "Prices must be finite and non-negative."
            );
        }
        let mut seen = HashSet::new();
        let mut name = key;
        while !validated.contains(name)
            && let Some(row) = prices.get(name)
        {
            ensure!(seen.insert(name), "Model mappings cannot form a cycle.");
            if row.target.is_empty() {
                break;
            }
            name = &row.target;
        }
        validated.extend(seen);
    }
    Ok(serde_json::to_string(prices)?)
}
