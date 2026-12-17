use super::*;
use std::{cell::OnceCell, collections::VecDeque};

pub(super) type Key = (u32, u64);

#[derive(Default, Clone, Copy)]
pub(super) struct Usage {
    pub cpu_us: u64,
    pub read: Option<u64>,
    pub written: Option<u64>,
    pub memory: Option<u64>,
}

fn sum(a: Option<u64>, b: Option<u64>) -> Option<u64> {
    a.or(b)
        .map(|_| a.unwrap_or_default().saturating_add(b.unwrap_or_default()))
}

impl Usage {
    fn add(&mut self, other: Self) {
        self.cpu_us = self.cpu_us.saturating_add(other.cpu_us);
        self.read = sum(self.read, other.read);
        self.written = sum(self.written, other.written);
        self.memory = sum(self.memory, other.memory);
    }

    pub fn rates(&self, ms: u64) -> [String; 3] {
        let rate = |n: Option<u64>| match n {
            Some(n) if ms > 0 => format!("{}/s", bytes(n.saturating_mul(1000) / ms)),
            _ => "—".into(),
        };
        [
            if ms > 0 {
                cpu(percent(self.cpu_us, ms))
            } else {
                "—".into()
            },
            rate(self.read),
            rate(self.written),
        ]
    }
}

fn percent(us: u64, ms: u64) -> f64 {
    us as f64 / (10. * ms.max(1) as f64)
}

pub(super) struct Point {
    pub at: i64,
    pub ms: u64,
    pub rows: Vec<(Key, String, bool, Usage)>,
    pub total: Usage,
    pub children: Usage,
}

#[derive(Default)]
pub(super) struct Process {
    pub name: String,
    pub root: bool,
    pub total: Usage,
    pub peak_cpu: f64,
    pub samples: usize,
    pub ms: u64,
}

#[derive(Default)]
pub(super) struct Bucket {
    pub peak_cpu: f64,
    pub total: Usage,
    pub ms: u64,
}

pub(super) struct Timeline {
    pub samples: usize,
    pub buckets: Vec<Bucket>,
    pub rows: Vec<(Key, Process)>,
    pub total: Usage,
}

#[derive(Default)]
pub(in crate::ui) struct Monitor {
    history: VecDeque<Point>,
    previous: Option<ProcessSnapshot>,
    received: Option<std::time::Instant>,
    painted: std::cell::Cell<Option<i64>>,
    rows: usize,
    pub(super) observed: Usage,
    pub(super) starts: usize,
    pub(super) exits: usize,
    minutes: [Option<u32>; 2],
    chart: [OnceCell<Timeline>; 2],
    pub(super) closed: HashSet<Key>,
}

impl Monitor {
    pub(in crate::ui) fn record(&mut self, sample: &ProcessSnapshot) {
        if sample.rows.len() > 64 {
            return;
        }
        let Some(root) = sample.rows.first() else {
            return;
        };
        if let Some(old) = &self.previous {
            if old.rows.first().is_none_or(|p| key(p) != key(root)) || sample.at_ms < old.at_ms {
                *self = Self::default();
            } else if sample.at_ms == old.at_ms {
                return;
            }
        }
        // Keep gaps in the chart after sleep or loss of a connection.
        let before = self.previous.as_ref();
        let ms = before
            .filter(|s| sample.at_ms.saturating_sub(s.at_ms) <= 15000)
            .map_or(0, |s| sample.at_ms.saturating_sub(s.at_ms) as u64);
        let mut total = Usage::default();
        let mut children = Usage::default();
        let mut rows = Vec::with_capacity(sample.rows.len());
        let mut matches = 0;
        for p in &sample.rows {
            let prev = before.and_then(|s| s.rows.iter().find(|old| key(old) == key(p)));
            matches += usize::from(prev.is_some());
            let prev = prev.filter(|_| ms > 0);
            let usage = Usage {
                cpu_us: prev.map_or(0, |v| p.cpu_us.saturating_sub(v.cpu_us)),
                read: prev.and_then(|v| p.read_bytes?.checked_sub(v.read_bytes?)),
                written: prev.and_then(|v| p.write_bytes?.checked_sub(v.write_bytes?)),
                memory: p.resident,
            };
            if p.parent.is_some() {
                children.add(usage);
            }
            total.add(usage);
            rows.push((key(p), p.name.clone(), p.parent.is_none(), usage));
        }
        self.closed.retain(|k| rows.iter().any(|r| r.0 == *k));
        self.rows += rows.len();
        self.observed.add(total);
        self.starts += rows.len() - matches;
        self.exits += before.map_or(0, |s| s.rows.len().saturating_sub(matches));
        self.history.push_back(Point {
            at: sample.at_ms,
            ms,
            rows,
            total,
            children,
        });
        self.received = Some(std::time::Instant::now());
        self.previous = Some(sample.clone());
        while self.history.len() > 3600
            || self.rows > 16384
            || self
                .history
                .front()
                .is_some_and(|p| sample.at_ms.saturating_sub(p.at) > 3600000)
        {
            let Some(old) = self.history.pop_front() else {
                break;
            };
            self.rows -= old.rows.len();
        }
        self.chart = Default::default();
    }

    pub(super) fn checked(&self, label: &str) -> String {
        match self.received.map(|t| t.elapsed().as_secs()) {
            Some(0..3) => format!("{label} just now"),
            Some(s) => format!("{label} {s}s ago"),
            None => "Waiting for data".into(),
        }
    }

    // A process can start or exit while the user is inspecting a section
    // below its table. Keep that section stationary as the rows change.
    pub(in crate::ui::settings) fn preserve_scroll(
        &self,
        window: &mut Window,
        scroll: &ScrollHandle,
    ) {
        let at = self.latest().map(|p| p.at);
        if at.is_none() || self.painted.replace(at) == at {
            return;
        }
        let index = scroll.top_item();
        if index == 0 {
            return;
        }
        let Some(before) = scroll.bounds_for_item(index) else {
            return;
        };
        let scroll = scroll.clone();
        window.on_next_frame(move |w, _| {
            if let Some(after) = scroll.bounds_for_item(index)
                && after.size.width == before.size.width
                && after.top() != before.top()
            {
                let mut offset = scroll.offset();
                offset.y =
                    (offset.y + before.top() - after.top()).clamp(-scroll.max_offset().y, px(0.));
                scroll.set_offset(offset);
                w.refresh();
            }
        });
    }

    pub(super) fn latest(&self) -> Option<&Point> {
        self.history.back()
    }

    pub(super) fn minutes(&self, history: bool) -> u32 {
        self.minutes[usize::from(history)].unwrap_or(15)
    }

    pub(super) fn select(&mut self, history: bool, minutes: u32) {
        self.minutes[usize::from(history)] = Some(minutes);
        self.chart[usize::from(history)].take();
    }

    // Reuse the same aggregation across paints until data or range changes.
    pub(super) fn timeline(&self, history: bool) -> &Timeline {
        if history && self.minutes(true) == self.minutes(false) {
            return self.timeline(false);
        }
        self.chart[usize::from(history)].get_or_init(|| {
            let mut samples = 0;
            let count = if self.minutes(history) == 5 { 20 } else { 30 };
            let mut buckets: Vec<Bucket> = (0..count).map(|_| Bucket::default()).collect();
            let mut processes: HashMap<Key, Process> = HashMap::new();
            let mut total = Usage::default();
            let end = self.latest().map_or(0, |p| p.at);
            let width = i64::from(self.minutes(history)) * 60000 / count as i64;
            for point in self.history.iter().rev() {
                let age = (end.saturating_sub(point.at) / width) as usize;
                if age >= count {
                    break;
                }
                let bucket = &mut buckets[count - 1 - age];
                bucket.total.add(point.total);
                bucket.ms += point.ms;
                bucket.peak_cpu = bucket.peak_cpu.max(percent(point.total.cpu_us, point.ms));
                samples += point.rows.len();
                total.add(point.total);
                for (key, name, root, reading) in &point.rows {
                    let p = processes.entry(*key).or_insert_with(|| Process {
                        name: name.clone(),
                        root: *root,
                        ..Default::default()
                    });
                    p.samples += 1;
                    p.ms += point.ms;
                    let peak = p.total.memory.max(reading.memory);
                    p.total.add(*reading);
                    p.total.memory = peak;
                    p.peak_cpu = p.peak_cpu.max(percent(reading.cpu_us, point.ms));
                }
            }
            let mut rows = processes.into_iter().collect::<Vec<_>>();
            rows.sort_by_key(|(k, p)| (std::cmp::Reverse((p.total.cpu_us, p.total.memory)), *k));
            rows.truncate(64);
            Timeline {
                samples,
                buckets,
                rows,
                total,
            }
        })
    }
}
