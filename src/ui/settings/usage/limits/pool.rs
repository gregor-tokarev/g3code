use super::*;

pub(super) struct Provider<'a> {
    pub driver: QuotaProvider,
    pub windows: Vec<Pool<'a>>,
}

pub(super) struct Pool<'a> {
    pub label: &'a str,
    pub columns: Vec<Option<Member<'a>>>,
    pub left: u8,
    pub pace: Option<&'static str>,
    pub next: Option<(i64, u8)>,
}

pub(super) struct Member<'a> {
    pub account: &'a HubAccount,
    pub source: &'a QuotaSource,
    pub email: &'a str,
    pub left: u8,
    pub reset: Option<i64>,
    pub even: Option<u8>,
    pub refill: f64,
    pub restores: u8,
    used: f64,
    weight: f64,
    time_left: Option<f64>,
}

pub(super) fn reset_time(reading: &QuotaReading) -> Option<i64> {
    Some(
        chrono::DateTime::parse_from_rfc3339(reading.reset.as_ref()?)
            .ok()?
            .timestamp(),
    )
}

fn capacity(plan: Option<&str>, label: &str) -> f64 {
    match (plan, label) {
        (Some("ChatGPT Plus Subscription"), "Session" | "Weekly") => 1.,
        (Some("ChatGPT Pro 100 Subscription"), "Session" | "Weekly") => 5.,
        (Some("ChatGPT Pro 200 Subscription"), "Session" | "Weekly") => 20.,
        _ => 0.,
    }
}

impl<'a> Member<'a> {
    fn new(
        source: &'a QuotaSource,
        account: &'a HubAccount,
        reading: &'a QuotaReading,
        time: i64,
    ) -> Self {
        let mut used = reading.used.clamp(0., 100.);
        let mut refill = used;
        let mut reset = reset_time(reading);
        let mut duration = reading.duration_seconds.filter(|s| *s > 0);
        // Weekly exhaustion blocks the session too. A session reset alone
        // cannot make any allowance usable while the weekly cap still applies.
        if reading.label == "Session"
            && let Some(weekly) = source.readings.iter().find(|r| {
                r.label == "Weekly"
                    && r.used >= 100.
                    && r.hub_account
                        .as_ref()
                        .is_some_and(|a| a.id == account.id && a.provider == account.provider)
            })
        {
            let cutoff = source.checked_at.max(time);
            (reset, refill) = match (reset, reset_time(weekly)) {
                (Some(s), Some(w)) if s > cutoff && w > cutoff => {
                    if s <= w || used >= 100. {
                        (Some(s.max(w)), 100.)
                    } else {
                        (Some(w), 100. - used)
                    }
                }
                _ => (None, 0.),
            };
            used = 100.;
            duration = None;
        }
        let time_left = reset
            .zip(duration)
            .map(|(at, d)| ((at - time) as f64 / d as f64).clamp(0., 1.) * 100.);
        Self {
            account,
            source,
            email: &reading.account,
            left: (100. - used).round() as u8,
            reset,
            even: time_left.map(|p| p.round() as u8),
            refill,
            restores: 0,
            used,
            weight: capacity(account.plan.as_deref(), &reading.label),
            time_left,
        }
    }
}

impl<'a> Pool<'a> {
    fn new(label: &'a str, mut columns: Vec<Option<Member<'a>>>, time: i64) -> Self {
        let equal = columns.iter().flatten().any(|m| m.weight == 0.);
        let mut total = 0.;
        let mut used = 0.;
        let mut timed = 0.;
        let mut gap = 0.;
        for member in columns.iter_mut().flatten() {
            if equal {
                member.weight = 1.;
            }
            total += member.weight;
            used += member.used * member.weight;
            if let Some(left) = member.time_left {
                gap += (member.used + left - 100.) * member.weight;
                timed += member.weight;
            }
        }
        let pace = (timed > 0.).then(|| {
            if gap > 5. * timed {
                "trending-up"
            } else if gap < -5. * timed {
                "trending-down"
            } else {
                "gauge"
            }
        });
        let next = columns
            .iter_mut()
            .flatten()
            .filter_map(|m| {
                let at = m.reset?;
                m.restores = (m.refill * m.weight / total).round() as u8;
                (at > time && m.restores > 0).then_some((at, m.restores))
            })
            .min_by_key(|(at, _)| *at);
        Self {
            label,
            columns,
            left: (100. - used / total).round() as u8,
            pace,
            next,
        }
    }
}

fn order(label: &str) -> u8 {
    match label {
        "Session" => 0,
        "Weekly" => 1,
        l if l.starts_with("Weekly · ") => 2,
        _ => 3,
    }
}

// Keep each account in one column across all its windows, even if another
// account lacks a particular window or the next weekly reset is earlier.
pub(super) fn collect<'a>(sources: &[&'a QuotaSource], time: i64) -> Vec<Provider<'a>> {
    let mut drivers = Vec::new();
    let mut groups = HashMap::<QuotaProvider, HashMap<Id, HashMap<&str, Member>>>::new();
    for source in sources.iter().copied().filter(|s| s.enabled && s.hub) {
        for reading in &source.readings {
            let Some(account) = &reading.hub_account else {
                continue;
            };
            let accounts = groups.entry(account.provider).or_insert_with(|| {
                drivers.push(account.provider);
                HashMap::new()
            });
            let windows = accounts.entry(account.id).or_default();
            if windows
                .get(reading.label.as_str())
                .is_none_or(|m| source.checked_at > m.source.checked_at)
            {
                windows.insert(&reading.label, Member::new(source, account, reading, time));
            }
        }
    }
    drivers
        .into_iter()
        .map(|driver| {
            let mut accounts: Vec<_> = groups.remove(&driver).unwrap().into_values().collect();
            let mut labels: Vec<_> = accounts.iter().flat_map(|a| a.keys().copied()).collect();
            labels.sort_by_key(|l| (order(l), *l));
            labels.dedup();
            accounts.sort_by_cached_key(|a| {
                let first = a.values().next().unwrap();
                (
                    a.get(labels[0]).and_then(|m| m.reset).unwrap_or(i64::MAX),
                    first.email.to_lowercase(),
                    first.account.id,
                )
            });
            let windows = labels
                .into_iter()
                .map(|label| {
                    Pool::new(
                        label,
                        accounts.iter_mut().map(|a| a.remove(label)).collect(),
                        time,
                    )
                })
                .collect();
            Provider { driver, windows }
        })
        .collect()
}
