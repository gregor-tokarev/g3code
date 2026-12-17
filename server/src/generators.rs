//! Models for short text generation, never coding agents. API keys are stored
//! separately from the public catalog and can only be reused for the same URL.
use super::*;
use anyhow::{anyhow, bail};
use reqwest::{Client, Url};
use serde_json::{Value, json};
use std::{collections::BTreeMap, time::Duration};

pub(super) struct Connection {
    label: String,
    service: GeneratorService,
    endpoint: String,
    key: String,
}

impl Connection {
    pub(super) fn saved(engine: &Engine, generator: &TextGenerator) -> Result<Self> {
        ensure!(generator.enabled, "{} is turned off.", generator.name);
        Ok(Self {
            label: generator.name.clone(),
            service: generator.service,
            endpoint: generator.endpoint.clone(),
            key: engine.db.generator_key(generator.id)?,
        })
    }

    async fn send(
        &self,
        suffix: &str,
        query: &[(&str, &str)],
        body: Option<Value>,
    ) -> Result<Value> {
        let label = &self.label;
        let client = Client::builder()
            .redirect_policy(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(if body.is_some() { 45 } else { 12 }))
            .build()
            .context("Could not start the text generator client.")?;
        let url = format!("{}{suffix}", self.endpoint);
        let mut request = if let Some(body) = body {
            client.post(url).json(&body)
        } else {
            client.get(url).query(query)
        };
        if self.service == GeneratorService::Anthropic {
            request = request
                .header("x-api-key", &self.key)
                .header("anthropic-version", "2023-06-01");
        } else if !self.key.is_empty() {
            request = request.bearer_auth(&self.key);
        }
        let mut response = request.send().await.map_err(|error| {
            if error.is_timeout() {
                anyhow!("{label} took too long to respond.")
            } else {
                anyhow!("Couldn't reach {label}. Check the base URL and your connection.")
            }
        })?;
        match response.status().as_u16() {
            200..=299 => (),
            401 | 403 => bail!("{label} rejected the API key."),
            404 => bail!("{label} couldn't find that model or endpoint."),
            429 => bail!("{label} is rate-limiting requests."),
            status => bail!("{label} returned HTTP {status}."),
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| anyhow!("The response was interrupted."))?
        {
            ensure!(
                bytes.len() + chunk.len() <= 4 * 1024 * 1024,
                "The service returned too much data."
            );
            bytes.extend_from_slice(&chunk);
        }
        let body = serde_json::from_slice(&bytes).context("The service returned invalid JSON.")?;
        Ok(body)
    }

    async fn models(&self) -> Result<BTreeMap<String, String>> {
        let mut models = BTreeMap::new();
        let mut after = String::new();
        let anthropic = self.service == GeneratorService::Anthropic;
        for _ in 0..10 {
            let mut query = Vec::new();
            if anthropic {
                query.push(("limit", "1000"));
                if !after.is_empty() {
                    query.push(("after_id", after.as_str()));
                }
            }
            let result = self.send("/models", &query, None).await?;
            for entry in result["data"]
                .as_array()
                .context("The service didn't return a model list.")?
            {
                let Some(id) = entry["id"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && s.len() <= 256)
                else {
                    continue;
                };
                let name = entry[if anthropic { "display_name" } else { "name" }]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && s.len() <= 512)
                    .unwrap_or(id);
                models.insert(id.to_owned(), name.to_owned());
                ensure!(
                    models.len() <= 8192,
                    "The service returned too many models."
                );
            }
            if !anthropic || result["has_more"] != true {
                break;
            }
            let Some(cursor) = result["last_id"]
                .as_str()
                .filter(|s| !s.is_empty() && *s != after)
            else {
                break;
            };
            after = cursor.to_owned();
        }
        Ok(models)
    }

    pub(super) async fn generate(self, model: &str, text: &str) -> Result<String> {
        let mut body = json!({"model":model,"messages":[{"role":"user","content":text}]});
        let text = if self.service == GeneratorService::Anthropic {
            body["max_tokens"] = json!(8192);
            let result = self.send("/messages", &[], Some(body)).await?;
            ensure!(
                result["stop_reason"] != "max_tokens",
                "The service reached its output limit."
            );
            result["content"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|part| part["type"] == "text")
                .filter_map(|part| part["text"].as_str())
                .collect::<String>()
        } else {
            let result = self.send("/chat/completions", &[], Some(body)).await?;
            let first = &result["choices"][0];
            ensure!(
                first["finish_reason"] != "length",
                "The service reached its output limit."
            );
            first["message"]["content"]
                .as_str()
                .unwrap_or_default()
                .to_owned()
        };
        ensure!(!text.trim().is_empty(), "The service returned no text.");
        Ok(text.trim().to_owned())
    }
}

fn checked(engine: &Engine, id: Id, revision: Option<Id>) -> Result<Option<&TextGenerator>> {
    let found = engine.state.generators.iter().find(|s| s.id == id);
    ensure!(
        found.map(|g| g.revision) == revision,
        "This text generator changed. Reopen it and try again."
    );
    Ok(found)
}

impl Server {
    pub(super) async fn generator_request(&self, request: GeneratorRequest) -> Result<Event> {
        let GeneratorRequest {
            id,
            revision,
            action,
        } = request;
        let (original, mut key) = {
            let engine = self.inner.lock().unwrap();
            (
                checked(&engine, id, revision)?.cloned(),
                engine.db.generator_key(id)?,
            )
        };
        let current = || {
            original
                .clone()
                .context("This text generator no longer exists.")
        };
        let mut generator = match action {
            GeneratorAction::Connect {
                service,
                name,
                endpoint,
                key: provided,
            } => {
                let endpoint = if service == GeneratorService::Custom {
                    endpoint.trim().trim_end_matches('/')
                } else {
                    service.endpoint()
                };
                let parsed = Url::parse(endpoint).context("Enter a valid base URL.")?;
                ensure!(
                    matches!(parsed.scheme(), "http" | "https")
                        && parsed.has_host()
                        && parsed.username().is_empty()
                        && parsed.password().is_none()
                        && parsed.query().is_none()
                        && parsed.fragment().is_none()
                        && endpoint.len() <= 2048,
                    "Use an HTTP or HTTPS base URL without credentials or a query."
                );
                if let Some(value) = provided {
                    key = value.0.trim().to_owned();
                } else if !key.is_empty()
                    && original
                        .as_ref()
                        .is_some_and(|old| old.endpoint != endpoint)
                {
                    bail!("Enter a new API key before changing the base URL.");
                }
                ensure!(
                    key.len() <= 8192 && !key.chars().any(char::is_control),
                    "Check the API key."
                );
                ensure!(
                    key.is_empty()
                        || parsed.scheme() == "https"
                        || matches!(parsed.host_str(), Some("localhost" | "127.0.0.1" | "[::1]")),
                    "Use HTTPS to send a key outside this computer."
                );
                ensure!(
                    service == GeneratorService::Custom || !key.is_empty(),
                    "Enter an API key."
                );
                let label = if !name.trim().is_empty() {
                    name.trim().to_owned()
                } else if service == GeneratorService::Custom {
                    format!(
                        "{}{}",
                        parsed.host_str().unwrap_or_default(),
                        parsed.port().map(|n| format!(":{n}")).unwrap_or_default()
                    )
                } else {
                    service.label().into()
                };
                ensure!(label.len() <= 128, "Use a shorter name.");
                let catalog = Provider {
                    name: format!("generator-{id}"),
                    driver: Some(service.label().into()),
                    installed: true,
                    ready: true,
                    custom: true,
                    ..Provider::default()
                };
                TextGenerator {
                    id,
                    revision: Id::new_v4(),
                    service,
                    name: label,
                    endpoint: endpoint.to_owned(),
                    has_key: !key.is_empty(),
                    enabled: original.as_ref().is_none_or(|g| g.enabled),
                    catalog,
                }
            }
            GeneratorAction::Refresh => current()?,
            GeneratorAction::Enable(enabled) => {
                let mut generator = current()?;
                generator.enabled = enabled;
                return self.save_generator(id, revision, Some(generator), &key);
            }
            GeneratorAction::Remove => {
                current()?;
                return self.save_generator(id, revision, None, "");
            }
            GeneratorAction::Test(model) => {
                let generator = current()?;
                ensure!(
                    generator.enabled && generator.catalog.models.contains(&model),
                    "Choose an available text generator model."
                );
                let connection = Connection {
                    label: generator.name.clone(),
                    endpoint: generator.endpoint,
                    service: generator.service,
                    key,
                };
                connection.generate(&model, "Reply with OK.").await?;
                return Ok(Event::Ok);
            }
        };
        let connection = Connection {
            label: generator.name.clone(),
            endpoint: generator.endpoint.clone(),
            service: generator.service,
            key,
        };
        let models = tokio::time::timeout(Duration::from_secs(15), connection.models())
            .await
            .with_context(|| format!("{} took too long to respond.", generator.name))??;
        generator.catalog.models = models.keys().cloned().collect();
        generator.catalog.model_labels = models;
        self.save_generator(id, revision, Some(generator), &connection.key)
    }

    fn save_generator(
        &self,
        id: Id,
        revision: Option<Id>,
        entry: Option<TextGenerator>,
        key: &str,
    ) -> Result<Event> {
        let mut engine = self.inner.lock().unwrap();
        checked(&engine, id, revision)?;
        let mut generators = engine.state.generators.clone();
        let mut options = engine.state.options.clone();
        if let Some(mut generator) = entry {
            generator.revision = Id::new_v4();
            if let Some(item) = generators.iter_mut().find(|g| g.id == id) {
                *item = generator;
            } else {
                generators.push(generator);
            }
        } else {
            generators.retain(|g| g.id != id);
            let name = format!("generator-{id}");
            options.preferences.retain(|key, value| {
                let selected = matches!(key.as_str(), "thread.title-model" | "source.text-model")
                    || key.starts_with("thread.title-model.");
                !(selected
                    && serde_json::from_str::<Selection>(value).is_ok_and(|s| s.provider == name))
            });
        }
        engine.db.save_generators(&generators, id, key, &options)?;
        engine.state.generators = generators;
        engine.state.options = options;
        engine.emit(Event::Snapshot(engine.state.clone()));
        Ok(Event::Snapshot(engine.state.clone()))
    }
}
