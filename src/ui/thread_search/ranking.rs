//! Thread use is local to this workspace. Sidebar searches use visits only.
//! The command palette additionally remembers what a query opened.
use super::*;
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;

const DAY: i64 = 86_400;
const PICK_WINDOW: i64 = 21 * DAY;

#[derive(Serialize, Deserialize, Default)]
struct Visits {
    #[serde(default)]
    opened_at_ms: i64,
    scored_at: i64,
    score: f64,
    picks: Vec<(String, i64)>,
}

fn decay(at: i64, time: i64) -> f64 {
    let age = time.saturating_sub(at).max(0);
    (-(age as f64) / (14 * DAY) as f64).exp2()
}

fn pick_key(query: &str) -> String {
    let query = settings::normalized(query);
    let mut units = 0;
    query
        .trim_matches('"')
        .chars()
        .take_while(|c| {
            units += c.len_utf16();
            units <= 32
        })
        .collect::<String>()
        .trim()
        .to_owned()
}

pub(in crate::ui) struct Usage {
    visits: HashMap<Id, Visits>,
    path: PathBuf,
}

impl Usage {
    pub(super) fn load(path: PathBuf) -> Self {
        let visits = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        Self { visits, path }
    }

    pub(in crate::ui) fn recent_use(&self, thread: &Thread) -> i64 {
        let activity = thread.updated.saturating_mul(1000);
        self.visits.get(&thread.id).map_or(activity, |visit| {
            activity
                .max(visit.opened_at_ms)
                .max(visit.scored_at.saturating_mul(1000))
        })
    }

    pub(in crate::ui) fn record(&mut self, id: Id, query: Option<&str>) {
        let time = now();
        let entry = self.visits.entry(id).or_default();
        let pick = query.map(pick_key).filter(|q| !q.is_empty());
        // Every switch affects Recent Threads. Count only one visit per
        // ten minutes for ranking filtered searches.
        entry.opened_at_ms = chrono::Utc::now().timestamp_millis();
        if time.saturating_sub(entry.scored_at) >= 600 {
            entry.score = 1. + entry.score * decay(entry.scored_at, time);
            entry.scored_at = time;
        }
        if let Some(pick) = pick {
            entry.picks.retain(|(q, _)| *q != pick);
            entry.picks.insert(0, (pick, time));
            entry.picks.truncate(3);
        }
        for visit in self.visits.values_mut() {
            visit.picks.retain(|(_, at)| *at >= time - PICK_WINDOW);
        }
        if let Err(e) = save_json(&self.path, &self.visits) {
            eprintln!("Could not save conversation visits. {e}");
        }
    }

    fn weight(&self, t: &Thread, time: i64) -> f64 {
        let opens = self
            .visits
            .get(&t.id)
            .map_or(0., |v| v.score.max(0.) * decay(v.scored_at, time));
        let lifecycle = match t.section {
            Section::Pinned => 0.15,
            Section::Settled => -0.15,
            _ => 0.,
        };
        1. + decay(t.updated, time) + 0.5 * (1. + opens).log2() + lifecycle
    }

    fn pick(&self, id: Id, query: Option<&str>, time: i64) -> (bool, i64) {
        let (Some(v), Some(query)) = (self.visits.get(&id), query) else {
            return (false, 0);
        };
        let prefix = query.encode_utf16().take(3).count() == 3;
        v.picks
            .iter()
            .filter(|(q, at)| {
                *at >= time - PICK_WINDOW && (q == query || prefix && q.starts_with(query))
            })
            .map(|(q, at)| (q == query, *at))
            .max()
            .unwrap_or_default()
    }

    pub(in crate::ui) fn title_key(
        &self,
        t: &Thread,
        quality: u16,
        time: i64,
        palette: Option<&str>,
    ) -> impl Ord + Copy + use<> {
        let weight = self.weight(t, time);
        let (exact, picked) = self.pick(t.id, palette, time);
        // Keep title words above alias and interior matches. Only an
        // exact palette pick can pass an exact title. The weights are
        // positive so their bit representations sort in numerical order.
        (
            match quality {
                700.. => 2,
                400.. => 1,
                _ => 0,
            },
            if exact { picked } else { 0 },
            quality >= 1500,
            picked,
            quality >= 1000,
            (f64::from(quality) * weight.min(2.5)).to_bits(),
            weight.to_bits(),
            t.updated,
        )
    }

    pub(in crate::ui) fn rank_messages(
        &self,
        hits: &mut [MessageMatch],
        threads: &[Thread],
        palette: Option<&str>,
    ) {
        if hits.len() < 2 || hits[0].hits == 0 {
            return;
        }
        let time = now();
        let query = palette.map(pick_key);
        let threads = threads.iter().map(|t| (t.id, t)).collect::<HashMap<_, _>>();
        // Rank on receipt so opening a row cannot move the message list
        // while the same query is still visible.
        hits.sort_by_cached_key(|hit| {
            let weight = threads
                .get(&hit.thread)
                .map_or(1., |t| self.weight(t, time).min(2.5));
            let (_, picked) = self.pick(hit.thread, query.as_deref(), time);
            let source = if matches!(hit.role, api::Role::User) {
                1.35
            } else {
                1.
            };
            let score = (1. + (1. + hit.hits as f64).log2()) * weight * source;
            let tier = match hit.quality {
                125.. => 2,
                80.. => 1,
                _ => 0,
            };
            Reverse((tier, picked, hit.quality, score.to_bits(), hit.timestamp))
        });
    }
}
