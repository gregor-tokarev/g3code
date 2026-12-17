//! Read-only quota sources. Secrets, URL query strings and raw HTTP responses
//! stay on the host. In particular, hub responses can contain credentials.
use super::*;
use futures_util::{StreamExt, stream};
use reqwest::{Client, RequestBuilder, Url};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::Duration;

#[derive(Serialize, Deserialize)]
pub(super) struct Config {
    pub public: QuotaSource,
    url: String,
    token: String,
}

pub(super) fn configure(engine: &mut Engine, req: Request) -> Result<()> {
    let mut sources = engine.db.quota_sources()?;
    let mut replaced = None;
    match req {
        Request::AddQuotaSource {
            hub,
            url,
            token,
            label,
        } => {
            let token = token.trim();
            ensure!(!hub || !token.is_empty(), "Enter the management key.");
            ensure!(
                token.len() <= 8192 && !token.chars().any(char::is_control),
                "Invalid token."
            );
            let mut parsed = Url::parse(url.trim()).context("Invalid source URL")?;
            ensure!(
                url.len() <= 4096
                    && matches!(parsed.scheme(), "https" | "http")
                    && parsed.username().is_empty()
                    && parsed.password().is_none()
                    && parsed.host_str().is_some(),
                "Use an HTTP or HTTPS URL without a username or password."
            );
            parsed.set_fragment(None);
            let url = parsed.to_string();
            let id = sources
                .iter()
                .find(|item| item.public.hub == hub && item.url == url)
                .map_or_else(Id::new_v4, |s| s.public.id);
            replaced = Some(id);
            sources.retain(|q| q.public.id != id);
            ensure!(
                sources.len() < 32,
                "Remove an existing source before adding another."
            );
            parsed.set_query(None);
            let endpoint = parsed.as_str().trim_end_matches('/').to_owned();
            let label = label.trim().chars().take(128).collect::<String>();
            sources.push(Config {
                public: QuotaSource {
                    id,
                    hub,
                    endpoint,
                    label,
                    enabled: true,
                    readings: Vec::new(),
                    checked_at: 0,
                    status: String::new(),
                    revision: Id::new_v4(),
                },
                url,
                token: token.to_owned(),
            });
        }
        Request::RemoveQuotaSource(id) => sources.retain(|s| s.public.id != id),
        _ => unreachable!(),
    }
    engine.db.save_quota_sources(&sources)?;
    engine.state.quota_sources = sources
        .into_iter()
        .map(|config| {
            let row = config.public;
            engine
                .state
                .quota_sources
                .iter()
                .find(|q| {
                    Some(row.id) != replaced
                        && q.id == row.id
                        && q.enabled == row.enabled
                        && q.endpoint == row.endpoint
                        && q.label == row.label
                })
                .cloned()
                .unwrap_or(row)
        })
        .collect();
    engine.emit(Event::Snapshot(engine.state.clone()));
    Ok(())
}

pub(super) fn refresh(inner: &Arc<Mutex<Engine>>) {
    let sources = {
        let mut e = inner.lock().unwrap();
        if !e.state.quota_sources.iter().any(|s| s.enabled) {
            return;
        }
        let Ok(mut sources) = e.db.quota_sources() else {
            return;
        };
        sources.retain(|s| s.public.enabled);
        for s in &mut sources {
            if let Some(item) = e
                .state
                .quota_sources
                .iter_mut()
                .find(|q| q.id == s.public.id)
            {
                item.revision = Id::new_v4();
                s.public.revision = item.revision;
                s.public.readings.clone_from(&item.readings);
            }
        }
        sources
    };
    for source in sources {
        let weak = Arc::downgrade(inner);
        tokio::spawn(async move {
            let data = tokio::time::timeout(Duration::from_secs(25), source.read()).await;
            let Some(engine) = weak.upgrade() else {
                return;
            };
            let mut engine = engine.lock().unwrap();
            let Some(row) = engine
                .state
                .quota_sources
                .iter_mut()
                .find(|s| s.revision == source.public.revision && s.enabled)
            else {
                return;
            };
            row.checked_at = now();
            match data {
                Ok(Ok((values, partial))) => {
                    row.readings = values;
                    row.status = if partial {
                        "Could not refresh every account. Some limits may be missing or out of date.".into()
                    } else if row.readings.is_empty() {
                        "No quota windows reported.".into()
                    } else {
                        String::new()
                    };
                }
                _ => {
                    row.status = if !row.readings.is_empty() {
                        "Refresh failed. Showing the last available limits."
                    } else if row.hub {
                        "Could not read the CLIProxyAPI hub."
                    } else {
                        "Could not read the HTTP quota source."
                    }
                    .into();
                }
            }
            engine.emit(Event::Snapshot(engine.state.clone()));
        });
    }
}

impl Config {
    async fn fetch(&self, mut req: RequestBuilder) -> Result<Value> {
        if !self.token.is_empty() {
            req = req.bearer_auth(&self.token);
        }
        let mut response = req.send().await?.error_for_status()?;
        let mut data = Vec::new();
        while let Some(chunk) = response.chunk().await? {
            ensure!(data.len() + chunk.len() <= 1_048_576, "Response too large");
            data.extend_from_slice(&chunk);
        }
        Ok(serde_json::from_slice(&data)?)
    }
    async fn hub_usage(&self, request: RequestBuilder) -> Result<Value> {
        let result = self.fetch(request).await?;
        ensure!(
            result["status_code"]
                .as_u64()
                .is_some_and(|code| (200..300).contains(&code)),
            "Account unavailable"
        );
        let body = match result["body"].as_str() {
            Some(s) => serde_json::from_str(s)?,
            None => result["body"].clone(),
        };
        ensure!(body.is_object(), "Invalid usage data");
        Ok(body)
    }

    async fn read(&self) -> Result<(Vec<QuotaReading>, bool)> {
        let client = Client::builder()
            .redirect_policy(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(4))
            .timeout(Duration::from_secs(15))
            .build()?;
        let mut readings = vec![];
        if !self.public.hub {
            let data = self.fetch(client.get(&self.url)).await?;
            ensure!(data["version"] == 1, "Unexpected quota schema");
            for account in data["accounts"].as_array().context("Expected accounts")? {
                let name = account["label"].as_str().context("Missing account label")?;
                for item in account["windows"].as_array().context("Expected windows")? {
                    let used = item["usedPercent"].as_f64().context("Missing percent")?;
                    ensure!((0.0..=100.0).contains(&used), "Invalid percentage");
                    readings.push(QuotaReading {
                        account: name.chars().take(96).collect(),
                        hub_account: None,
                        duration_seconds: None,
                        label: item["label"]
                            .as_str()
                            .context("Missing window label")?
                            .chars()
                            .take(96)
                            .collect(),
                        used,
                        reset: item["resetsAt"].as_str().and_then(valid_reset),
                    });
                    ensure!(readings.len() <= 256, "Too many quota windows");
                }
            }
            return Ok((readings, false));
        }
        let mut base = Url::parse(&self.url)?;
        let path = base
            .path()
            .trim_end_matches('/')
            .trim_end_matches("/management.html")
            .to_owned();
        base.set_path(&format!("{path}/v0/management/"));
        let data = self.fetch(client.get(base.join("auth-files")?)).await?;
        let mut jobs = Vec::new();
        for account in data["files"]
            .as_array()
            .context("Missing account list")?
            .iter()
            .take(64)
        {
            if account["disabled"] == true {
                continue;
            }
            let Some(index) = account["auth_index"].as_str() else {
                continue;
            };
            let driver = account["provider"].as_str().unwrap_or_default();
            let (provider, url, header) = match driver {
                "codex" => {
                    let mut header = json!({"Authorization":"Bearer $TOKEN$","Content-Type":"application/json","OpenAI-Beta":"codex-1","Originator":"Codex Desktop"});
                    if let Some(id) = account["id_token"]["chatgpt_account_id"].as_str() {
                        header["Chatgpt-Account-Id"] = json!(id);
                    }
                    (
                        QuotaProvider::Codex,
                        "https://chatgpt.com/backend-api/wham/usage",
                        header,
                    )
                }
                "claude" => (
                    QuotaProvider::Claude,
                    "https://api.anthropic.com/api/oauth/usage",
                    json!({"Authorization":"Bearer $TOKEN$","anthropic-beta":"oauth-2025-04-20","User-Agent":"claude-code/2.1.273"}),
                ),
                "xai" => (
                    QuotaProvider::Grok,
                    "https://cli-chat-proxy.grok.com/v1/billing?format=credits",
                    json!({"Authorization":"Bearer $TOKEN$","x-xai-token-auth":"xai-grok-cli","x-grok-client-version":"1.0.77","User-Agent":"grok-cli/1.0.77"}),
                ),
                _ => continue,
            };
            let request = client
                .post(base.join("api-call")?)
                .json(&json!({"auth_index":index,"method":"GET","url":url,"header":header}));
            let email = account["email"].as_str().unwrap_or_default().trim();
            let id = account_id(self.public.id, index, email, account);
            jobs.push(async move { (provider, account, email, id, self.hub_usage(request).await) });
        }
        // Bound parallel requests while preserving the hub's display order.
        // Reuse only readings for accounts still present and enabled in this
        // response, never a deleted account or data from a replaced source.
        let mut results = stream::iter(jobs).buffered(4);
        let mut partial = false;
        while let Some((provider, account, email, id, result)) = results.next().await {
            let Ok(body) = result else {
                partial = true;
                readings.extend(
                    self.public
                        .readings
                        .iter()
                        .filter(|r| {
                            r.hub_account
                                .as_ref()
                                .is_some_and(|a| a.id == id && a.provider == provider)
                        })
                        .take(256 - readings.len())
                        .cloned(),
                );
                continue;
            };
            let name = if email.is_empty() {
                format!("{provider:?} {}", readings.len() + 1)
            } else {
                email.chars().take(96).collect()
            };
            let plan = body["plan_type"]
                .as_str()
                .or_else(|| account["id_token"]["plan_type"].as_str())
                .or_else(|| account["id_token"]["chatgpt_plan_type"].as_str());
            let info = HubAccount {
                provider,
                id,
                plan: match provider {
                    QuotaProvider::Claude => Some("Claude Subscription"),
                    QuotaProvider::Codex => codex_plan(plan),
                    QuotaProvider::Grok => None,
                }
                .map(str::to_owned),
            };
            let mut add = |label: &str, used: f64, reset, duration_seconds| {
                if readings.len() < 256 {
                    readings.push(QuotaReading {
                        account: name.clone(),
                        hub_account: Some(info.clone()),
                        label: label.chars().take(96).collect(),
                        used: used.clamp(0., 100.),
                        reset,
                        duration_seconds,
                    });
                }
            };
            match provider {
                QuotaProvider::Codex => {
                    // Slots have no fixed duration. Even the primary slot can
                    // be the only weekly or monthly allowance for the plan.
                    let primary = if matches!(plan, Some("free" | "go")) {
                        MONTH
                    } else {
                        SESSION
                    };
                    for (key, fallback) in [("primary_window", primary), ("secondary_window", WEEK)]
                    {
                        let item = &body["rate_limit"][key];
                        let Some(used) = item["used_percent"].as_f64() else {
                            continue;
                        };
                        let duration = item["limit_window_seconds"]
                            .as_i64()
                            .filter(|d| *d > 0)
                            .unwrap_or(fallback);
                        let label = if duration >= MONTH {
                            "Monthly"
                        } else if duration >= WEEK {
                            "Weekly"
                        } else {
                            "Session"
                        };
                        let reset = item["reset_at"]
                            .as_i64()
                            .filter(|t| *t > 0)
                            .and_then(|t| chrono::DateTime::from_timestamp(t, 0))
                            .map(|d| d.to_rfc3339());
                        add(label, used, reset, Some(duration));
                    }
                }
                QuotaProvider::Claude => {
                    for (key, label, seconds) in [
                        ("five_hour", "Session", SESSION),
                        ("seven_day", "Weekly", WEEK),
                    ] {
                        let item = &body[key];
                        if let Some(used) = item["utilization"].as_f64() {
                            add(
                                label,
                                used,
                                item["resets_at"].as_str().and_then(valid_reset),
                                Some(seconds),
                            );
                        }
                    }
                    for item in body["limits"].as_array().into_iter().flatten() {
                        if item["kind"] == "weekly_scoped"
                            && let Some(model) = item["scope"]["model"]["display_name"].as_str()
                            && let Some(used) = item["percent"].as_f64()
                        {
                            add(
                                &format!("Weekly · {model}"),
                                used,
                                item["resets_at"].as_str().and_then(valid_reset),
                                Some(WEEK),
                            );
                        }
                    }
                    if let Some(used) = claude_spend(&body) {
                        add("Monthly spend", used, None, None);
                    }
                }
                QuotaProvider::Grok => {
                    let config = &body["config"];
                    let period = &config["currentPeriod"];
                    let label = match period["type"].as_str() {
                        Some("USAGE_PERIOD_TYPE_WEEKLY") => "Weekly",
                        Some("USAGE_PERIOD_TYPE_MONTHLY") => "Monthly",
                        _ => "Subscription",
                    };
                    let date = |key: &str| {
                        chrono::DateTime::parse_from_rfc3339(period[key].as_str()?).ok()
                    };
                    let duration = date("start")
                        .zip(date("end"))
                        .map(|(a, b)| (b - a).num_seconds())
                        .filter(|s| *s > 0);
                    if let Some(used) = config["creditUsagePercent"]
                        .as_f64()
                        .or_else(|| (label != "Subscription" && duration.is_some()).then_some(0.))
                    {
                        add(label, used, date("end").map(|d| d.to_rfc3339()), duration);
                    }
                }
            }
        }
        Ok((readings, partial))
    }
}

const SESSION: i64 = 5 * 3600;
const WEEK: i64 = 7 * 86400;
const MONTH: i64 = 30 * 86400;

// Deduplicate accounts shared by multiple hubs without sending the hub's
// management index, auth-file name or ChatGPT workspace ID to the desktop.
fn account_id(source: Id, index: &str, email: &str, account: &Value) -> Id {
    use sha2::{Digest, Sha256};
    let mut key = Sha256::new();
    if email.is_empty() {
        key.update(source.as_bytes());
        key.update(index);
    } else {
        key.update(email.to_lowercase());
        if let Some(workspace) = account["id_token"]["chatgpt_account_id"].as_str() {
            key.update([0]);
            key.update(workspace);
        }
    }
    Id::from_bytes(key.finalize()[..16].try_into().unwrap())
}

fn codex_plan(plan: Option<&str>) -> Option<&'static str> {
    Some(match plan? {
        "free" => "ChatGPT Free Subscription",
        "go" => "ChatGPT Go Subscription",
        "plus" => "ChatGPT Plus Subscription",
        "prolite" => "ChatGPT Pro 100 Subscription",
        "pro" => "ChatGPT Pro 200 Subscription",
        "promax" => "ChatGPT Pro 500 Subscription",
        "self_serve_business_prolite" => "ChatGPT Business Premium Subscription",
        "team" | "business" | "self_serve_business_usage_based" => "ChatGPT Business Subscription",
        "enterprise" | "ent26" | "enterprise_cbp_automation" | "enterprise_cbp_usage_based" => {
            "ChatGPT Enterprise Subscription"
        }
        "edu" | "edu_plus" | "edu_pro" => "ChatGPT Edu Subscription",
        _ => return None,
    })
}

fn claude_spend(body: &Value) -> Option<f64> {
    let ratio = |used: &Value, limit: &Value| {
        let used = used.as_f64()?;
        let limit = limit.as_f64()?;
        (used >= 0. && limit > 0.).then(|| 100. * used / limit)
    };
    let spend = &body["spend"];
    let used = &spend["used"];
    let limit = &spend["limit"];
    if spend["enabled"] == true
        && used["currency"].as_str().is_some_and(|s| !s.is_empty())
        && used["currency"] == limit["currency"]
        && used["exponent"] == limit["exponent"]
        && let Some(percent) = ratio(&used["amount_minor"], &limit["amount_minor"])
    {
        return Some(percent);
    }
    let extra = &body["extra_usage"];
    if extra["is_enabled"] != true {
        return None;
    }
    ratio(&extra["used_credits"], &extra["monthly_limit"])
        .or_else(|| extra["utilization"].as_f64().filter(|p| *p >= 0.))
}

fn valid_reset(value: &str) -> Option<String> {
    chrono::DateTime::parse_from_rfc3339(value)
        .ok()
        .map(|d| d.to_rfc3339())
}
