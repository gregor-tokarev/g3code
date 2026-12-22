//! Reports are read-only. They use the local host's recorded usage and
//! cached quota windows, without polling sign-in, external APIs or vaults.
use super::*;
use crate::usage::{Prices, Totals, driver, priced};
use anyhow::ensure;
use chrono::{NaiveDate, SecondsFormat, Utc};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};

#[derive(Subcommand)]
pub enum Report {
    /// Read cached limits and remaining percentages.
    Limits,
    /// Show daily token totals for allowed providers.
    Tokens(Days),
    /// Show estimated API-equivalent cost in USD.
    Cost(Days),
}

#[derive(clap::Args)]
pub struct Days {
    /// Inclusive first UTC day (YYYY-MM-DD). Default is today.
    #[arg(long,value_parser=day)]
    since: Option<NaiveDate>,
    /// Inclusive last UTC day (YYYY-MM-DD). Default is today.
    #[arg(long,value_parser=day)]
    until: Option<NaiveDate>,
}

fn day(s: &str) -> std::result::Result<NaiveDate, String> {
    NaiveDate::parse_from_str(s, "%Y-%m-%d")
        .ok()
        .filter(|d| d.to_string() == s && s.len() == 10)
        .ok_or_else(|| "Expected a valid calendar date (YYYY-MM-DD).".into())
}

fn timestamp(time: i64) -> Option<String> {
    chrono::DateTime::from_timestamp(time, 0)
        .filter(|_| time > 0)
        .map(|v| v.to_rfc3339_opts(SecondsFormat::Millis, true))
}

impl Report {
    pub(super) async fn run(self, mut client: Client) -> Result<()> {
        ensure!(!client.remote, "Read usage on the host machine.");
        let state = environments::status(&mut client).await?;
        let now = Utc::now();
        let mut report = match &self {
            Self::Limits => limits(&state),
            Self::Tokens(days) | Self::Cost(days) => {
                let since = days.since.unwrap_or(now.date_naive());
                let until = days.until.unwrap_or(now.date_naive());
                ensure!(since <= until, "--since must not be after --until.");
                let history = if state.active_history_sources().is_empty() {
                    None
                } else {
                    match client.call(Request::ReadUsageHistory).await? {
                        Event::UsageHistory(history) => Some(history),
                        Event::Error(reason) => bail!("{reason}"),
                        _ => bail!("The server could not report local session counts."),
                    }
                };
                totals(
                    &state,
                    history.as_ref(),
                    since,
                    until,
                    matches!(self, Self::Cost(_)),
                )
            }
        };
        report["readAt"] = json!(now.to_rfc3339_opts(SecondsFormat::Millis, true));
        println!("{report}");
        Ok(())
    }
}

fn limits(state: &Snapshot) -> Value {
    let mut accounts = BTreeMap::new();
    let mut sources = Vec::new();
    let mut notices = Vec::new();
    for source in state.quota_sources.iter().filter(|s| s.enabled) {
        let checked = timestamp(source.checked_at);
        let mut by_name = BTreeMap::<&str, Vec<Value>>::new();
        for reading in &source.readings {
            let used = reading.used.clamp(0., 100.);
            let window = json!({"label":reading.label,"usedPercent":used,"remainingPercent":100.-used,
                "resetsAt":reading.reset,"durationSeconds":reading.duration_seconds});
            if let Some(a) = &reading.hub_account {
                let driver = match a.provider {
                    QuotaProvider::Claude => "claude",
                    QuotaProvider::Codex => "codex",
                    QuotaProvider::Grok => "grok",
                };
                let key = (driver, a.id);
                let (time, record, windows) = accounts
                    .entry(key)
                    .or_insert_with(|| (i64::MIN, Value::Null, BTreeMap::new()));
                if *time < source.checked_at {
                    *time = source.checked_at;
                    windows.clear();
                    *record = json!({"id":a.id,"driver":driver,"displayName":reading.account,"plan":a.plan,
                        "sourceLabel":source.label,"limits":{"checkedAt":checked}});
                }
                if *time == source.checked_at {
                    windows.insert((reading.label.as_str(), reading.duration_seconds), window);
                }
            } else {
                by_name.entry(&reading.account).or_default().push(window);
            }
        }
        if !source.hub || !by_name.is_empty() {
            let rows = by_name
                .into_iter()
                .map(|(name, windows)| json!({"name":name,"windows":windows}))
                .collect::<Vec<_>>();
            sources.push(
                json!({"id":source.id,"label":source.label,"checkedAt":checked,"accounts":rows}),
            );
        }
        if source.readings.is_empty() && !source.status.is_empty() {
            notices.push(json!({"sourceLabel":source.label,"message":source.status}));
        }
    }
    let accounts = accounts
        .into_values()
        .map(|(_, mut record, windows)| {
            record["limits"]["windows"] = Value::Array(windows.into_values().collect());
            record
        })
        .collect::<Vec<_>>();
    json!({"cached":true,"accounts":accounts,"quotaSources":sources,"notices":notices,"exhaustedUntil":state.exhausted_until})
}

fn tokens(total: &Totals) -> Value {
    json!({"uncachedInputTokens":total.input,"cachedInputTokens":total.cached,"cacheCreationTokens":total.write,
        "outputTokens":total.output,"reasoningTokens":total.reasoning})
}

#[derive(Default)]
struct Bucket {
    totals: Totals,
    sessions: HashSet<Id>,
}

fn totals(
    state: &Snapshot,
    history: Option<&UsageHistory>,
    since: NaiveDate,
    until: NaiveDate,
    cost: bool,
) -> Value {
    let prefs = &state.options.preferences;
    let prices: Prices = prefs
        .get("usage.prices")
        .and_then(|s| serde_json::from_str(s).ok())
        .unwrap_or_default();
    let mut totals = Totals::default();
    let mut daily = BTreeMap::<_, Bucket>::new();
    let mut pending = BTreeMap::new();

    let mut sessions = crate::usage::Sessions::default();
    sessions.register(state, |name| {
        prefs
            .get(&format!("usage.show.{name}"))
            .is_some_and(|v| v == "true")
    });
    let threads = state
        .threads
        .iter()
        .flat_map(|t| t.usage_samples.iter().map(move |s| (t.id, s)));
    let files = history
        .into_iter()
        .flat_map(|h| h.samples.iter().map(|s| (Id::nil(), s)));
    for (thread, sample) in threads.chain(files) {
        let Some(date) = chrono::DateTime::from_timestamp(sample.timestamp, 0)
            .map(|t| t.date_naive())
            .filter(|day| *day >= since && *day <= until)
        else {
            continue;
        };
        let name = &sample.provider;
        let driver = driver(state, name);
        let provider = driver.to_lowercase();
        match prefs.get(&format!("usage.show.{name}")).map(String::as_str) {
            Some("true") => {}
            None => {
                pending.entry(name).or_insert_with(
                    || json!({"instanceId":name,"driver":provider,"provider":provider,"paths":[]}),
                );
                continue;
            }
            _ => continue,
        }
        if !sessions.include(state.environment_id, thread, sample) {
            continue;
        }
        let (label, amount) = priced(&prices, sample, driver);
        let bucket = daily.entry((date, provider, label)).or_default();
        bucket
            .sessions
            .insert(sample.imported_session.unwrap_or(thread));
        bucket.totals.merge(&amount);
        totals.merge(&amount);
    }
    let buckets=daily.into_iter().map(|((day,provider,model),bucket)|{
        let t=bucket.totals;
        let kind=if t.unpriced_records==t.records{"unpriced"}else if t.reported_records==t.records{"providerReported"}else{"modelPriced"};
        let mut record=json!({"day":day,"provider":provider,"model":model,"totals":tokens(&t),"sessions":bucket.sessions.len(),
            "costUsd":t.usd,"cacheSavingsUsd":t.savings,"costSource":kind,
            "records":t.records,"unpricedRecords":t.unpriced_records,"unpricedTokens":t.unpriced_tokens});
        let round=|v:f64|(v*1e6).round()/1e6;
        if t.cached>0{record["pricedCachedInputTokens"]=json!(t.priced_cache);}
        if t.unsplit==0. && t.unpriced_records<t.records{
            let [input,read,write,output]=t.categories.map(round);
            record["categoryCostUsd"]=json!({"input":input,"cacheRead":read,"cacheWrite":write,"output":output});
        }
        for (key,amount) in [("fastCostUsd",t.fast),("ultrafastCostUsd",t.ultrafast),("speedPremiumUsd",t.speed_premium)]{
            if round(amount)!=0.{record[key]=json!(round(amount));}
        }
        record
    }).collect::<Vec<_>>();
    let mut report = json!({
        "timeZone":"UTC","sinceDay":since,"untilDay":until,"buckets":buckets,
        "historyScope":"G3 threads and imported transcripts","accessRequests":pending.into_values().collect::<Vec<_>>(),
        "pricing":{"status":"cached","source":usage_rates::SOURCE,
            "fetchedAt":null,"snapshotDay":usage_rates::date(),"knownModels":usage_rates::count()}
    });
    if let Some(history) = history {
        report["historyScope"] =
            json!("G3 threads, imported transcripts and allowed local sessions");
        report["notices"] = json!(history.notices);
    }
    if cost {
        report["costKind"] = json!("api-equivalent");
        report["costUsd"] = json!(totals.usd);
        report["unpricedRecords"] = json!(totals.unpriced_records);
        report["cacheSavingsUsd"] = json!(totals.savings);
        report["cacheSavingsStatus"] = json!(if totals.priced_cache == 0 {
            "unavailable"
        } else if totals.unknown_savings() {
            "partial"
        } else {
            "complete"
        });
    } else {
        report["totals"] = tokens(&totals);
        report["totalTokens"] = json!(totals.tokens());
    }
    report
}
