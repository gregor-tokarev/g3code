//! Only generated copies are candidates for cleanup. Ordinary prompts may
//! be restored to the draft after a rewind. An answer has its own lifetime
//! and its copies can be reclaimed after the last reference disappears.
use super::*;
use std::{collections::HashSet, fs, time::SystemTime};

#[derive(serde::Serialize, serde::Deserialize)]
struct Pending {
    file: StagedFile,
    size: u64,
    modified: SystemTime,
    expires: i64,
    #[serde(default)]
    question: Option<Id>,
    #[serde(default)]
    message: Option<Id>,
}

fn key(id: Id) -> String {
    format!("pending-upload.{id}")
}

impl Store {
    pub(crate) fn record_upload(
        &self,
        path: &Path,
        entry: &fs::Metadata,
        question: Option<Id>,
    ) -> Result<()> {
        let file = StagedFile::from_path(path).context("Invalid staged file.")?;
        self.put(
            "settings",
            &key(file.id),
            &Pending {
                file,
                question,
                message: None,
                size: entry.len(),
                modified: entry.modified()?,
                expires: now() + 24 * 60 * 60,
            },
        )
    }

    fn keep_upload(&self, id: Id) -> Result<()> {
        self.0
            .execute("DELETE FROM settings WHERE id=?1", [key(id)])?;
        Ok(())
    }

    pub(super) fn keep_attachments(&self, files: &[PathBuf]) -> Result<()> {
        for file in files.iter().filter_map(|path| StagedFile::from_path(path)) {
            self.keep_upload(file.id)?;
        }
        Ok(())
    }

    fn question_upload(&self, id: Id, question: Id) -> Result<Pending> {
        let pending = self
            .list::<Pending>("SELECT data FROM settings WHERE id=?1", [key(id)])?
            .pop()
            .context("Answer file unavailable. Attach it again.")?;
        anyhow::ensure!(
            pending.question == Some(question)
                && pending.file.id == id
                && pending.message.is_none(),
            "This file belongs to a different question."
        );
        Ok(pending)
    }

    pub(crate) fn answer_path(
        &self,
        folder: &Path,
        question: Id,
        file: &StagedFile,
    ) -> Result<PathBuf> {
        let pending = self.question_upload(file.id, question)?;
        let path = file.path(folder).context("Invalid answer file name.")?;
        anyhow::ensure!(
            pending.file == *file
                && fs::symlink_metadata(path.parent().context("Invalid attachment.")?)?.is_dir(),
            "Invalid answer file."
        );
        let entry = fs::symlink_metadata(&path)?;
        anyhow::ensure!(
            entry.is_file()
                && entry.len() > 0
                && entry.len() == pending.size
                && entry.modified()? == pending.modified,
            "Answer file changed. Attach it again."
        );
        Ok(path)
    }

    pub(crate) fn answer_message(&self, message: &Message, question: Id) -> Result<()> {
        let tx = self.0.unchecked_transaction()?;
        for path in &message.files {
            let file = StagedFile::from_path(path).context("Invalid answer attachment.")?;
            let mut upload = self.question_upload(file.id, question)?;
            upload.message = Some(message.id);
            self.put("settings", &format!("answer-upload.{}", file.id), &upload)?;
        }
        self.message(message)?;
        tx.commit()?;
        Ok(())
    }

    pub(crate) fn reclaim_uploads(&self, root: &Path, state: &Snapshot) -> Result<()> {
        let mut pending = self.list::<Pending>(
            "SELECT data FROM settings WHERE id GLOB 'pending-upload.*'",
            [],
        )?;
        pending.retain(|entry| entry.expires <= now());
        self.reclaim(root, state, pending)
    }

    pub(crate) fn reclaim_answer_files(&self, root: &Path, state: &Snapshot) -> Result<()> {
        self.reclaim(root, state, Vec::new())
    }

    fn reclaim(&self, root: &Path, state: &Snapshot, mut pending: Vec<Pending>) -> Result<()> {
        pending.extend(self.list::<Pending>(
            "SELECT s.data FROM settings s WHERE s.id GLOB 'answer-upload.*' AND NOT EXISTS
              (SELECT 1 FROM messages m WHERE m.id=json_extract(s.data,'$.message'))",
            [],
        )?);
        if pending.is_empty() {
            return Ok(());
        }
        let mut used = state
            .threads
            .iter()
            .flat_map(|t| {
                t.draft_files
                    .iter()
                    .chain(t.queue.iter().flat_map(|p| &p.files))
                    .chain(t.tasks.iter().flat_map(|task| &task.prompt.files))
            })
            .chain(state.stash.iter().flat_map(|s| &s.prompt.files))
            .filter_map(|path| StagedFile::from_path(path).map(|f| f.id))
            .collect::<HashSet<_>>();
        // A fork, resend or shared path can keep a file alive after the
        // original question was deleted. Scan only when there are candidates.
        if pending.iter().any(|entry| entry.message.is_some()) {
            let mut stmt=self.0.prepare("SELECT f.value FROM messages m,json_each(m.data,'$.files') f WHERE instr(m.data,'/attachments/file-')>0")?;
            for row in stmt.query_map([], |r| r.get::<_, String>(0))? {
                if let Some(file) = StagedFile::from_path(Path::new(&row?)) {
                    used.insert(file.id);
                }
            }
        }
        pending.retain(|entry| !used.contains(&entry.file.id));
        if pending.is_empty() {
            return Ok(());
        }
        let recovery = root.join("recovery");
        if recovery.try_exists()? {
            anyhow::ensure!(
                fs::symlink_metadata(&recovery)?.is_dir(),
                "Invalid recovery directory."
            );
            for entry in fs::read_dir(&recovery)? {
                let entry = entry?;
                if !entry.file_type()?.is_file()
                    || entry.path().extension().is_none_or(|e| e != "json")
                {
                    continue;
                }
                let data = fs::read_to_string(entry.path())?;
                pending.retain(|p| !data.contains(&p.file.id.to_string()));
                if pending.is_empty() {
                    return Ok(());
                }
            }
        }
        let folder = crate::transcript::attachment_directory(root)?;
        for item in pending {
            let Some(path) = item.file.path(&folder) else {
                continue;
            };
            let Some(dir) = path.parent() else {
                continue;
            };
            if fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir())
                && let Ok(entry) = fs::symlink_metadata(&path)
                && entry.is_file()
                && entry.len() == item.size
                && entry.modified().ok() == Some(item.modified)
            {
                if fs::remove_file(path.as_path()).is_err() {
                    continue;
                }
                let _ = fs::remove_dir(dir);
            }
            if item.message.is_some() {
                self.0.execute(
                    "DELETE FROM settings WHERE id=?1",
                    [format!("answer-upload.{}", item.file.id)],
                )?;
            } else {
                self.keep_upload(item.file.id)?;
            }
        }
        Ok(())
    }
}
