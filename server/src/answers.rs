//! Answers resume a pending provider request. They never start a new turn.
use super::*;
use std::collections::HashSet;

impl Engine {
    pub(crate) fn file_question(&self, thread: Id, id: Id) -> Result<&Question> {
        let question = self
            .runs
            .get(&thread)
            .and_then(|run| run.pending.as_ref())
            .filter(|q| q.id == id && q.thread == thread)
            .context("Question no longer active")?;
        ensure!(!question.expired(), "Question has expired.");
        ensure!(
            question.attachment_limit() > 0,
            "This question does not accept files."
        );
        Ok(question)
    }

    pub(super) fn answer_question(
        &mut self,
        thread: Id,
        id: Id,
        text: String,
        files: Vec<StagedFile>,
        literal: bool,
    ) -> Result<()> {
        let run = self.runs.get_mut(&thread).context("No active turn")?;
        let q = run
            .pending
            .as_ref()
            .filter(|q| q.id == id && q.thread == thread && q.turn == run.id)
            .context("Question no longer active")?;
        ensure!(!q.expired(), "Question has expired.");
        ensure!(
            !literal || q.literal_text,
            "This question does not accept a private text reply."
        );
        ensure!(
            q.allows_text() || q.choices.contains(&text),
            "Choose one of the offered answers."
        );
        ensure!(fits_message(&text), "Answer too long.");
        ensure!(
            !text.trim().is_empty()
                || q.allows_empty()
                || !files.is_empty()
                || q.choices.contains(&text),
            "Enter an answer."
        );
        ensure!(
            files.len() <= q.attachment_limit(),
            "This question accepts up to {} more files.",
            q.attachment_limit()
        );
        let mut answer = text.clone();
        let mut paths = Vec::with_capacity(files.len());
        if !files.is_empty() {
            let folder = transcript::attachment_directory(&self.root)?;
            let mut seen = HashSet::new();
            if !answer.is_empty() {
                answer.push_str("\n\n");
            }
            for file in &files {
                ensure!(seen.insert(file.id), "Duplicate answer attachment.");
                let path = self.db.answer_path(&folder, id, file)?;
                if !paths.is_empty() {
                    answer.push('\n');
                }
                let kind = if matches!(
                    path.extension()
                        .and_then(|v| v.to_str())
                        .unwrap_or_default()
                        .to_ascii_lowercase()
                        .as_str(),
                    "png" | "jpg" | "jpeg" | "gif" | "webp"
                ) {
                    "image"
                } else {
                    "file"
                };
                answer.push_str(&format!(
                    "Attached {kind} {}: {}",
                    serde_json::to_string(&file.name)?,
                    serde_json::to_string(&path)?
                ));
                paths.push(path);
            }
        }
        let slot = run
            .answers
            .try_reserve()
            .context("The agent is no longer waiting for this answer.")?;
        let message = if q.form().is_some() {
            let mut m = Message::new(thread, Role::Notice, text);
            m.question = Some(q.prompt.clone().into());
            m.files = paths;
            self.db.answer_message(&m, id)?;
            Some(m)
        } else {
            // Private input and approvals are never copied to the transcript.
            None
        };
        slot.send(provider::Reply {
            id,
            text: answer,
            files: files.len(),
            literal,
        });
        run.pending = None;
        if let Some(m) = message {
            self.emit(Event::Message(m));
        }
        self.emit(Event::Answered(thread, id));
        Ok(())
    }

    pub(super) fn reclaim_answer_files(&self) {
        if let Err(error) = self.db.reclaim_answer_files(&self.root, &self.state) {
            eprintln!("Could not clean up answer files. {error}");
        }
    }
}
