//! Extract only usage metadata from imported or explicitly allowed history.
use crate::{Id, Usage, UsageSample, UsageSpeed};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap, HashSet, btree_map::Entry},
    path::Path,
};

pub(super) fn session_key(provider: &str, identity: &[u8]) -> Id {
    let mut digest = Sha256::new();
    digest.update(provider);
    digest.update([0]);
    digest.update(identity);
    let bytes: [u8; 32] = digest.finalize().into();
    Id::from_bytes(bytes[..16].try_into().unwrap())
}

pub(crate) fn native_key(driver: &str, session: &str) -> Id {
    // Live Pi sessions store the file path, while the header uses its UUID.
    let mut identity = session;
    if driver == "Pi"
        && let Some(stem) = Path::new(session).file_stem().and_then(|s| s.to_str())
        && let Some((_, uuid)) = stem.rsplit_once('_')
        && Id::parse_str(uuid).is_ok()
    {
        identity = uuid;
    }
    session_key(driver, identity.as_bytes())
}

use crate::usage_rates::Bucket;

fn valid_model(value: &Value) -> Option<&str> {
    value.as_str().map(str::trim).filter(|s| {
        !matches!(*s, "" | "<synthetic>" | "default")
            && !s.starts_with('-')
            && s.len() <= 512
            && !s.contains(char::is_control)
    })
}

pub(super) fn update_model(row: &Value, model: &mut String) {
    let field = match row["type"].as_str() {
        Some("turn_context") => &row["payload"]["model"],
        Some("assistant" | "message") if row["message"]["role"] == "assistant" => {
            &row["message"]["model"]
        }
        _ => return,
    };
    if let Some(name) = valid_model(field) {
        name.clone_into(model);
    }
}

// Pi attributes auxiliary tools and summaries to a separate row. Their
// usage may precede the first assistant response or have no model at all.
fn pi_record(row: &Value) -> Option<(&Value, String)> {
    let (source, auxiliary) = match row["type"].as_str()? {
        "message" if row["message"]["role"] == "assistant" => (&row["message"], false),
        "message" if row["message"]["role"] == "toolResult" => (&row["message"], true),
        "usage" => (row, false),
        "compaction" | "branch_summary" => (row, true),
        _ => return None,
    };
    if !source["usage"].is_object() {
        return None;
    }
    let name = if auxiliary {
        "Tools/summaries".to_owned()
    } else {
        let model =
            valid_model(&source["responseModel"]).or_else(|| valid_model(&source["model"]))?;
        if let Some(provider) = valid_model(&source["provider"]) {
            if provider.len() + model.len() >= 512 {
                return None;
            }
            format!("{provider}/{model}")
        } else {
            model.to_owned()
        }
    };
    Some((&source["usage"], name))
}

#[derive(Default)]
pub(super) struct SessionUsage {
    buckets: BTreeMap<Bucket, UsageSample>,
    clock: Option<i64>,
    keys: BTreeMap<&'static str, Id>,
    seen: HashSet<Id>,
    claude: HashMap<Id, UsageSample>,
    last_codex_total: Option<u64>,
    codex_speed: UsageSpeed,
    request_ledger: bool,
    pending: Vec<UsageSample>,
}

fn n(v: &Value) -> u64 {
    v.as_u64().unwrap_or_default()
}

fn codex_usage(u: &Value) -> Option<Usage> {
    let input = n(&u["input_tokens"]);
    let cached = n(&u["cached_input_tokens"]);
    let cache_write = n(&u["cache_write_input_tokens"]);
    let output = n(&u["output_tokens"]);
    let reasoning = n(&u["reasoning_output_tokens"]);
    (cached.saturating_add(cache_write) <= input
        && reasoning <= output
        && (input > 0 || output > 0))
        .then_some(Usage {
            input,
            cached,
            cache_write,
            output,
            reasoning,
            ..Default::default()
        })
}

impl SessionUsage {
    pub(super) fn record(&mut self, row: &Value, model: &str) {
        let ty = row["type"].as_str().unwrap_or_default();
        let payload = &row["payload"];
        let message = &row["message"];
        let identity = match ty {
            "session_meta" if payload["id"].as_str().is_none_or(|s| s.trim().is_empty()) => {
                Some(("Codex", &payload["session_id"]))
            }
            "session_meta" => Some(("Codex", &payload["id"])),
            "session" => Some(("Pi", &row["id"])),
            "user" | "assistant" => Some(("Claude", &row["sessionId"])),
            _ => None,
        };
        if let Some((provider, identity)) = identity
            && let Some(s) = identity.as_str().map(str::trim).filter(|s| !s.is_empty())
        {
            self.keys
                .entry(provider)
                .or_insert_with(|| session_key(provider, s.as_bytes()));
        }
        if payload["type"] == "thread_settings_applied" {
            self.codex_speed = match payload["thread_settings"]["service_tier"].as_str() {
                Some("priority" | "fast") => UsageSpeed::Fast,
                Some("ultrafast") => UsageSpeed::Ultrafast,
                _ => UsageSpeed::Standard,
            };
        }
        let Some(at) = row["timestamp"]
            .as_str()
            .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
        else {
            return;
        };
        if let Some((u, model)) = pi_record(row) {
            if let Some(id) = row["id"].as_str().filter(|s| !s.is_empty())
                && !self.seen.insert(session_key(
                    id,
                    format!("{}:{model}", at.timestamp_millis()).as_bytes(),
                ))
            {
                return;
            }
            let output = n(&u["output"]);
            let cache_write = n(&u["cacheWrite"]);
            self.add(UsageSample {
                calls: 1,
                timestamp: at.timestamp(),
                model,
                provider: "Pi".into(),
                usage: Usage {
                    input: n(&u["input"]),
                    cached: n(&u["cacheRead"]),
                    cache_write,
                    output,
                    cache_write_hour: n(&u["cacheWrite1h"]).min(cache_write),
                    reasoning: n(&u["reasoning"]).min(output),
                },
                cost_usd: u["cost"]["total"]
                    .as_f64()
                    .filter(|c| c.is_finite() && *c > 0.),
                ..Default::default()
            });
            return;
        }
        if model.is_empty() || message["model"] == "<synthetic>" {
            return;
        }
        let mut sample = UsageSample {
            calls: 1,
            timestamp: at.timestamp(),
            model: model.to_owned(),
            ..Default::default()
        };
        match ty {
            "token_usage_record" => {
                let Some(usage) = codex_usage(&payload["usage"]) else {
                    return;
                };
                sample.provider = "Codex".into();
                sample.usage = usage;
                sample.speed = self.codex_speed;
                let Some(id) = payload["response_id"].as_str().filter(|s| !s.is_empty()) else {
                    self.request_ledger = false;
                    self.pending.push(sample);
                    return;
                };
                self.request_ledger = true;
                self.drain_pending();
                if !self.seen.insert(session_key("Codex", id.as_bytes())) {
                    return;
                }
            }
            "event_msg" if payload["type"] == "token_count" && !self.request_ledger => {
                let info = &payload["info"];
                let Some(usage) = codex_usage(&info["last_token_usage"]) else {
                    return;
                };
                if let Some(total) = info["total_token_usage"]["total_tokens"].as_u64()
                    && self.last_codex_total.replace(total) == Some(total)
                {
                    return;
                }
                // Legacy ledgers can omit IDs and also emit the last request
                // as a token_count. Count it once, including earlier calls.
                if !self.pending.is_empty() {
                    self.pending.pop();
                    self.drain_pending();
                }
                sample.provider = "Codex".into();
                sample.usage = usage;
                sample.speed = self.codex_speed;
            }
            "assistant"
                if row["isMeta"] != true
                    && row["isSidechain"] != true
                    && message["usage"].is_object() =>
            {
                let u = &message["usage"];
                let output = n(&u["output_tokens"]);
                let cache_write = n(&u["cache_creation_input_tokens"]);
                sample.provider = "Claude".into();
                sample.usage = Usage {
                    input: n(&u["input_tokens"]),
                    cached: n(&u["cache_read_input_tokens"]),
                    cache_write,
                    cache_write_hour: n(&u["cache_creation"]["ephemeral_1h_input_tokens"])
                        .min(cache_write),
                    output,
                    reasoning: n(&u["output_tokens_details"]["thinking_tokens"]).min(output),
                };
                sample.cost_usd = row["costUSD"]
                    .as_f64()
                    .filter(|c| c.is_finite() && *c >= 0.);
                if u["speed"] == "fast" {
                    sample.speed = UsageSpeed::Fast;
                }
                let msg = message["id"].as_str().unwrap_or_default();
                let request = row["requestId"].as_str().unwrap_or_default();
                if !msg.is_empty() || !request.is_empty() {
                    // Content blocks repeat the same request, sometimes with
                    // only partial counts until the last block.
                    self.claude
                        .entry(session_key(msg, request.as_bytes()))
                        .and_modify(|first| {
                            let a = &mut first.usage;
                            let b = sample.usage;
                            a.input = a.input.max(b.input);
                            a.cached = a.cached.max(b.cached);
                            a.cache_write = a.cache_write.max(b.cache_write);
                            a.cache_write_hour = a.cache_write_hour.max(b.cache_write_hour);
                            a.output = a.output.max(b.output);
                            a.reasoning = a.reasoning.max(b.reasoning);
                            first.cost_usd = match (sample.cost_usd, first.cost_usd) {
                                (Some(a), Some(b)) => Some(a.max(b)),
                                (a, b) => a.or(b),
                            };
                        })
                        .or_insert(sample);
                    return;
                }
            }
            _ => return,
        }
        self.add(sample);
    }

    fn drain_pending(&mut self) {
        for sample in std::mem::take(&mut self.pending) {
            self.add(sample);
        }
    }

    fn add(&mut self, sample: UsageSample) {
        if sample.usage.prompt_tokens(&sample.provider) == 0
            && sample.usage.output == 0
            && sample.cost_usd.is_none()
        {
            return;
        }
        let now = *self.clock.get_or_insert_with(crate::now);
        let key = sample.bucket(&sample.provider, now);
        match self.buckets.entry(key) {
            Entry::Occupied(mut entry) => entry.get_mut().merge_usage(&sample),
            Entry::Vacant(entry) => {
                entry.insert(sample);
            }
        }
        if self.buckets.len() > 4096 {
            self.buckets.pop_first();
        }
    }

    pub(super) fn finish(mut self, provider: &str, path: &Path) -> Vec<UsageSample> {
        self.drain_pending();
        for sample in std::mem::take(&mut self.claude).into_values() {
            self.add(sample);
        }
        let key = self.keys.get(provider).copied().unwrap_or_else(|| {
            session_key(
                provider,
                super::transcript::identity(path)
                    .as_os_str()
                    .as_encoded_bytes(),
            )
        });
        self.buckets
            .into_values()
            .filter(|s| s.provider == provider)
            .map(|mut sample| {
                sample.imported_session = Some(key);
                sample
            })
            .collect()
    }
}
