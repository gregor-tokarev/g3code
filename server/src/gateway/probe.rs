//! Explicit owner-initiated health check. Run the same route a provider would
//! receive. No tool is called, and no upstream payload is passed to the UI.
use super::*;
use reqwest::{Client, Response, StatusCode};
use serde_json::{Value, json};
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Available,
    Unauthorized,
    MissingVariable,
    Unreachable,
}

async fn message(mut response: Response) -> Result<Value> {
    let mut data = Vec::new();
    let sse = response
        .headers()
        .get("content-type")
        .is_some_and(|v| v.as_bytes().starts_with(b"text/event-stream"));
    while let Some(bytes) = response.chunk().await? {
        ensure!(
            data.len() + bytes.len() <= 1024 * 1024,
            "Response too large"
        );
        data.extend_from_slice(&bytes);
        if sse {
            for line in data.split(|c| *c == b'\n') {
                if let Some(body) = line.strip_prefix(b"data:")
                    && let Ok(value) = serde_json::from_slice::<Value>(body)
                    && value["id"] == 1
                {
                    return Ok(value);
                }
            }
        }
    }
    Ok(serde_json::from_slice(&data)?)
}

async fn check(session: &Session, http: &Client) -> Result<Status> {
    let Some(entry) = session.entries.first() else {
        return Ok(Status::MissingVariable);
    };
    if !entry.http {
        return Ok(if which::which(&entry.address).is_ok() {
            Status::Available
        } else {
            Status::Unreachable
        });
    }
    let request = |method| {
        http.request(method, &entry.address)
            .header("Authorization", &entry.variables[0].value)
            .header("Accept", "application/json, text/event-stream")
    };
    let response = request(reqwest::Method::POST)
        .json(&json!({
            "jsonrpc":"2.0","method":"initialize","id":1,
            "params":{"protocolVersion":"2025-06-18","capabilities":{},
                      "clientInfo":{"name":"g3code","version":env!("CARGO_PKG_VERSION")}}
        }))
        .send()
        .await?;
    if response.status() == StatusCode::UNAUTHORIZED {
        return Ok(Status::Unauthorized);
    }
    ensure!(response.status().is_success(), "Unreachable");
    let id = response.headers().get("mcp-session-id").cloned();
    let result = message(response).await;
    if let Some(id) = id {
        let _ = request(reqwest::Method::DELETE)
            .header("mcp-session-id", id)
            .send()
            .await;
    }
    let value = result?;
    ensure!(
        value["id"] == 1 && value["result"]["protocolVersion"].is_string(),
        "Unexpected MCP response"
    );
    Ok(Status::Available)
}

impl Server {
    pub async fn check_gateway(&self, revision: u64, name: &str) -> Status {
        let prepared = {
            let e = self.inner.lock().unwrap();
            if e.gateway.revision != revision {
                return Status::Unreachable;
            }
            let Some(mut prepared) = e.gateway.prepare() else {
                return Status::Unreachable;
            };
            prepared.entries.retain(|e| e.name == name);
            prepared
        };
        let task = async {
            let session = Session::open(Some(prepared)).await?;
            check(&session, &super::relay::client()?).await
        };
        tokio::time::timeout(Duration::from_secs(12), task)
            .await
            .ok()
            .and_then(Result::ok)
            .unwrap_or(Status::Unreachable)
    }
}
