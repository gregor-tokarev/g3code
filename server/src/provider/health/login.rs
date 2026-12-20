//! Only the embedded desktop can request sign-in. The browser challenge
//! and optional key never travel through workspace events, storage or logs.
use super::*;
use tokio::sync::oneshot;

impl crate::Server {
    pub async fn sign_in_codex(
        &self,
        key: Option<String>,
        browser: oneshot::Sender<String>,
        cancelled: oneshot::Receiver<()>,
    ) -> bool {
        let provider = {
            let engine = self.inner.lock().unwrap();
            engine
                .state
                .providers
                .iter()
                .find(|p| p.name == "Codex" && !p.custom && p.installed)
                .and_then(|p| {
                    let runtime = Runtime::load(&engine.db, p).ok()?;
                    Some((runtime, p.arguments.get(2..)?.to_vec()))
                })
        };
        let Some(mut process) = provider.and_then(|(runtime, args)| codex_child(&runtime, &args))
        else {
            return false;
        };
        let started = std::time::Instant::now();
        let chatgpt = key.is_none();
        if chatgpt {
            self.analytics.login(None);
        }
        let mut outcome = "failed";
        let result = login(&mut process, key, browser, cancelled, &mut outcome).await;
        if chatgpt {
            self.analytics.login(Some((
                if result.is_some() {
                    "succeeded"
                } else {
                    outcome
                },
                started,
            )));
        }
        let _ = process.kill().await;
        result.is_some()
    }
}

async fn send(input: &mut ChildStdin, frame: Value) -> Option<()> {
    let mut line = serde_json::to_vec(&frame).ok()?;
    line.push(b'\n');
    input.write_all(&line).await.ok()
}

async fn login(
    process: &mut tokio::process::Child,
    key: Option<String>,
    browser: oneshot::Sender<String>,
    mut cancelled: oneshot::Receiver<()>,
    outcome: &mut &'static str,
) -> Option<()> {
    let mut input = process.stdin.take()?;
    let mut output = BufReader::new(process.stdout.take()?.take(1024 * 1024)).lines();
    let mut browser = Some(browser);
    let mut key = key;
    let api_key = key.is_some();
    let mut pending = None::<String>;
    let mut completed = None;
    let mut expected = 1;
    send(
        &mut input,
        json!({
            "id":1, "method":"initialize",
            "params":{"clientInfo":{"name":"g3code","version":env!("CARGO_PKG_VERSION")}}
        }),
    )
    .await?;
    let mut deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    loop {
        let line = tokio::select! {
            biased;
            _ = &mut cancelled => {*outcome="cancelled";None},
            _ = tokio::time::sleep_until(deadline) => {if pending.is_some(){*outcome="expired";}None},
            frame = output.next_line() => frame.ok().flatten(),
        };
        let Some(line) = line else {
            if let Some(id) = pending {
                let _ = send(
                    &mut input,
                    json!({
                        "id":4,"method":"account/login/cancel","params":{"loginId":id}
                    }),
                )
                .await;
            }
            return None;
        };
        let frame: Value = serde_json::from_str(&line).ok()?;
        if frame["method"] == "account/login/completed" && !api_key {
            // The notification can arrive before the corresponding response.
            let params = &frame["params"];
            completed = Some((
                params["loginId"].as_str()?.to_owned(),
                params["success"].as_bool()?,
            ));
        } else if frame.get("method").is_some() || frame["id"] != expected {
            continue;
        } else {
            let result = frame.get("result")?;
            match expected {
                1 => {
                    send(&mut input, json!({"method":"initialized"})).await?;
                    let params = match key.take() {
                        Some(value) => json!({"type":"apiKey","apiKey":value}),
                        None => json!({"type":"chatgpt"}),
                    };
                    send(
                        &mut input,
                        json!({"id":2,"method":"account/login/start","params":params}),
                    )
                    .await?;
                    expected = 2;
                    continue;
                }
                2 if !api_key => {
                    let url = result["authUrl"].as_str()?;
                    if !url.starts_with("https://auth.openai.com/") {
                        return None;
                    }
                    pending = Some(result["loginId"].as_str()?.to_owned());
                    browser.take()?.send(url.to_owned()).ok()?;
                    deadline = tokio::time::Instant::now() + Duration::from_secs(15 * 60);
                }
                2 => {}
                3 => return result["account"]["type"].as_str().map(|_| ()),
                _ => return None,
            }
        }
        if !api_key {
            let (Some(id), Some((finished, ok))) = (&pending, &completed) else {
                continue;
            };
            if finished != id {
                continue;
            }
            if !ok {
                return None;
            }
            pending = None;
        }
        expected = 3;
        deadline = tokio::time::Instant::now() + Duration::from_secs(20);
        send(
            &mut input,
            json!({
                "id":3,"method":"account/read","params":{"refreshToken":false}
            }),
        )
        .await?;
    }
}
