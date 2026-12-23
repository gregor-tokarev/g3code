//! Pi can withdraw a prompt while the user is still typing. Keep consuming
//! its event stream, including timers and the completion of slash commands.
use super::*;
use std::{collections::VecDeque, time::Duration};
use tokio::time::Instant;

struct Dialog {
    native: String,
    question: Question,
    confirm: bool,
}

#[derive(Default)]
pub(super) struct Dialogs(VecDeque<Dialog>);

impl Dialogs {
    async fn push(&mut self, session: &mut Session, event: &Value) -> Result<()> {
        let native = s(&event["id"]).to_owned();
        if native.is_empty() || self.0.iter().any(|d| d.native == native) {
            bail!("Pi sent a missing or duplicate dialog id.");
        }
        if self.0.len() >= 64 {
            bail!("Too many concurrent Pi dialogs.");
        }
        let title = s(&event["title"]);
        let method = s(&event["method"]);
        let (prompt, choices, input) = match method {
            "confirm" => {
                let message = s(&event["message"]);
                let prompt = [title, message]
                    .into_iter()
                    .filter(|v| !v.is_empty())
                    .collect::<Vec<_>>()
                    .join("\n");
                (
                    prompt,
                    vec!["Allow once".into(), "Decline".into()],
                    QuestionInput::Choice,
                )
            }
            "select" => {
                let choices = event["options"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|o| o.as_str().map(str::to_owned))
                    .collect::<Vec<_>>();
                if choices.is_empty() {
                    return session_cancel(session, &native).await;
                }
                (title.to_owned(), choices, QuestionInput::Choice)
            }
            "input" | "editor" => {
                let title = if title.trim().is_empty() {
                    "Question"
                } else {
                    title.trim()
                };
                let detail = [s(&event["message"]), s(&event["placeholder"])]
                    .into_iter()
                    .find(|s| !s.trim().is_empty());
                let initial = if method == "editor" {
                    s(&event["prefill"])
                } else {
                    ""
                };
                if !crate::fits_message(initial) {
                    bail!("Pi's initial answer is too large to edit.");
                }
                let form = QuestionForm {
                    remaining: 100,
                    allow_empty: method == "input",
                    header: if detail.is_some() { title } else { "Question" }.to_owned(),
                    initial: initial.to_owned(),
                    ..Default::default()
                };
                (
                    detail.unwrap_or(title).to_owned(),
                    Vec::new(),
                    QuestionInput::Text(form),
                )
            }
            _ => return Ok(()),
        };
        // Pi uses JS timers. Zero means no deadline and invalid nonzero
        // delays expire immediately. Start the clock at receipt, not display.
        let deadline = event["timeout"].as_f64().filter(|ms| *ms != 0.).map(|ms| {
            let ms = if (0.0..=i32::MAX as f64).contains(&ms) {
                ms as u64
            } else {
                0
            };
            Instant::now() + Duration::from_millis(ms)
        });
        let question = Question {
            literal_text: false,
            id: Id::new_v4(),
            turn: session.run_id,
            thread: session.thread.id,
            prompt,
            choices,
            input: Some(input),
            deadline,
        };
        if self.0.is_empty() && !question.expired() {
            session.emit(Update::Question(question.clone())).await?;
        }
        self.0.push_back(Dialog {
            native,
            question,
            confirm: method == "confirm",
        });
        Ok(())
    }

    async fn advance(&mut self, session: &mut Session) -> Result<()> {
        while let Some(next) = self.0.front() {
            if !next.question.expired() {
                return session.emit(Update::Question(next.question.clone())).await;
            }
            session_cancel(session, &next.native).await?;
            self.0.pop_front();
        }
        Ok(())
    }

    async fn read(&mut self, session: &mut Session) -> Result<Option<Value>> {
        let Some(active) = self.0.front() else {
            return session.read_frame().await.map(Some);
        };
        let key = active.question.id;
        let deadline = active.question.deadline;
        let expires = async {
            match deadline {
                Some(at) => tokio::time::sleep_until(at).await,
                None => std::future::pending().await,
            }
        };
        let child = session
            .process
            .child
            .as_mut()
            .context("No active Pi process")?;
        tokio::select! {
            biased;
            _ = expires => {
                session.emit(Update::QuestionExpired(key)).await?;
                session_cancel(session, &active.native).await?;
            }
            status = child.wait() => {
                session.replies.close();
                bail!("Pi exited while waiting for an answer ({}). Retry the turn.", status?);
            }
            reply = session.replies.recv() => {
                let reply = reply.context("Question cancelled")?;
                if reply.id != key {
                    return Ok(None);
                }
                let answer = reply.text;
                let mut message = json!({"type":"extension_ui_response", "id": active.native});
                if active.confirm {
                    message["confirmed"] = json!(answer == "Allow once");
                } else {
                    message["value"] = json!(answer);
                }
                session.send(message).await?;
            }
            frame = Session::read_json(&mut session.lines) => return frame.map(Some),
        }
        self.0.pop_front();
        self.advance(session).await?;
        Ok(None)
    }

    // Pi can answer get_state or get_commands while a startup extension is
    // still asking for input. Do not send the prompt past that request.
    pub(super) async fn setup_response(
        &mut self,
        session: &mut Session,
        id: &str,
    ) -> Result<Value> {
        let mut response = None;
        let mut deadline = None;
        loop {
            if self.0.is_empty()
                && let Some(reply) = response
            {
                return Ok(reply);
            }
            // Older Pi versions can ignore get_commands. Bound only the RPC
            // read, never a pending user decision or a partially sent answer.
            let event = if self.0.is_empty() && id == "live-commands" {
                let end = *deadline.get_or_insert_with(|| Instant::now() + Duration::from_secs(12));
                tokio::time::timeout_at(end, self.read(session))
                    .await
                    .context("Pi did not return its commands. Check the Pi version and retry.")??
            } else {
                deadline = None;
                self.read(session).await?
            };
            if let Some(event) = event
                && !self.handle_ui(session, &event).await?
                && event["type"] == "response"
                && event["id"] == id
            {
                response = Some(event);
            }
        }
    }

    async fn handle_ui(&mut self, session: &mut Session, event: &Value) -> Result<bool> {
        if event["type"] != "extension_ui_request" {
            return Ok(false);
        }
        match s(&event["method"]) {
            "select" | "confirm" | "input" | "editor" => self.push(session, event).await?,
            _ => handle_extension_ui(session, event).await?,
        }
        Ok(true)
    }

    pub(super) async fn next(&mut self, session: &mut Session) -> Result<Value> {
        loop {
            let Some(event) = self.read(session).await? else {
                continue;
            };
            if self.handle_ui(session, &event).await? {
                continue;
            }
            // An AbortSignal need not carry a timeout. A terminal frame is
            // conclusive even when Pi did not separately withdraw the dialog.
            if !self.0.is_empty()
                && (event["type"] == "agent_settled"
                    || (event["type"] == "response"
                        && (event["id"] == "compact-1"
                            || (event["id"] == "prompt-1"
                                && (event["success"] == false
                                    || event["data"]["disposition"] == "handled")))))
            {
                let active = self.0.pop_front().unwrap();
                session
                    .emit(Update::QuestionExpired(active.question.id))
                    .await?;
                self.0.clear();
            }
            return Ok(event);
        }
    }
}

async fn session_cancel(session: &mut Session, id: &str) -> Result<()> {
    session
        .send(json!({"type":"extension_ui_response", "id":id, "cancelled":true}))
        .await
}
