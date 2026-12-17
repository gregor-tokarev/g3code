//! The provider predicts a follow-up only after a user turn has succeeded. Keep
//! the live stream long enough to sample without delaying turn completion.
use super::*;
use tokio::process::Child;

const PREDICT: &str = "Predict the next message the user will send in this conversation. Reply with only that message, written as the user would type it, in under 20 words. Do not use tools. If there is no clear next step, reply with nothing.";

pub(crate) struct Sample {
    child: Child,
    session: Session,
}

pub(crate) struct Pending {
    pub run: Id,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Pending {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Sample {
    pub(super) fn new(child: Child, session: Session) -> Self {
        Self { child, session }
    }
    pub(crate) fn start(mut self) -> Pending {
        let run = self.session.run_id;
        let task = tokio::spawn(async move {
            let text = tokio::time::timeout(std::time::Duration::from_secs(25), self.predict())
                .await
                .ok()
                .and_then(Result::ok)
                .flatten();
            let _ = self
                .session
                .emit(Update::Suggestion(self.session.thread.id, text))
                .await;
            let _ = self.child.kill().await;
        });
        Pending { run, task }
    }
    async fn predict(&mut self) -> Result<Option<String>> {
        let session = &mut self.session;
        if let Some((thread, turn)) = &session.completed_turn {
            session
                .call(
                    90,
                    "thread/sample",
                    json!({
                        "threadId":thread, "expectedTurnId":turn,
                        "prompt":PREDICT, "effort":"low"
                    }),
                )
                .await?;
        }
        loop {
            let frame = session.next().await?;
            let value = if session.completed_turn.is_some() {
                if frame["id"] != 90 || frame.get("method").is_some() {
                    continue;
                }
                &frame["result"]["text"]
            } else {
                if frame["type"] != "prompt_suggestion" {
                    continue;
                }
                &frame["suggestion"]
            };
            let text = s(value).trim();
            if text.is_empty()
                || text.starts_with("Delegated task")
                || (!session.prompt.files.is_empty()
                    && text.to_lowercase() == session.prompt.text.trim().to_lowercase())
            {
                return Ok(None);
            }
            return Ok(Some(text.to_owned()));
        }
    }
}
