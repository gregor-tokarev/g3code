//! Files are staged by the connection that received them. A disconnected
//! client drops its incomplete files. Only finished files have a preview ID.
use super::*;
use crate::{
    ATTACHMENT_CHUNK_BYTES, FileUpload, Id, MAX_DIRECT_FILE_BYTES, Section, StagedFile,
    transcript::attachment_directory,
};
use anyhow::Context as _;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use std::{
    collections::HashMap,
    fs,
    io::{Read, Seek, SeekFrom, Write},
    path::Path,
    time::{Duration, Instant},
};

const IDLE_LIMIT: Duration = Duration::from_secs(120);

#[derive(Default)]
pub(super) struct Uploads(HashMap<Id, Partial>);

struct Partial {
    destination: Id,
    question: Option<Id>,
    name: String,
    written: usize,
    touched: Instant,
    file: tempfile::NamedTempFile,
}

impl Uploads {
    pub(super) fn next_expiry(&self) -> Option<Duration> {
        self.0
            .values()
            .map(|file| IDLE_LIMIT.saturating_sub(file.touched.elapsed()))
            .min()
    }

    pub(super) fn expire(&mut self) {
        self.0.retain(|_, file| file.touched.elapsed() < IDLE_LIMIT);
    }

    pub(super) async fn handle(&mut self, server: &Server, request: Request) -> Result<Event> {
        // The map is private to this connection, even if two clients use the same ID.
        if let Request::CancelUpload(id) = request {
            self.0.remove(&id);
            return Ok(Event::Ok);
        }
        let question = if let Request::StageAttachment(chunk) = &request {
            chunk.question
        } else {
            None
        };
        let root = {
            let engine = server.inner.lock().unwrap();
            if let Request::StageAttachment(chunk) = &request {
                let target = engine.thread(chunk.destination)?;
                if let Some(id) = question {
                    engine.file_question(chunk.destination, id)?;
                }
                ensure!(
                    target.section != Section::Archived && !target.conversation_locked(),
                    "This conversation is read-only."
                );
            }
            if matches!(request, Request::PrepareTriage) {
                engine.scratch_root()?;
            }
            engine.root.clone()
        };
        let inner = server.inner.clone();
        let mut uploads = std::mem::take(self);
        let (next, result) = tokio::task::spawn_blocking(move || {
            uploads.expire();
            let result = (|| -> Result<Event> {
                let event = match request {
                    Request::StageAttachment(chunk) => {
                        let id = chunk.upload;
                        uploads.append(&root, chunk).inspect_err(|_| {
                            uploads.0.remove(&id);
                        })?
                    }
                    Request::PrepareTriage => {
                        let folder = attachment_directory(&root)?;
                        let mut temp = tempfile::NamedTempFile::new_in(&folder)?;
                        temp.write_all(crate::triage::playbook().as_bytes())?;
                        Event::TriageReady(persist(&folder, crate::triage::attachment(), temp)?)
                    }
                    Request::ReadAttachment(file, offset) => return read(&root, file, offset),
                    _ => unreachable!(),
                };
                if let Event::AttachmentStaged(_, path) | Event::TriageReady(path) = &event {
                    let entry = fs::symlink_metadata(path)?;
                    let engine = inner.lock().unwrap();
                    if let Err(error) = engine.db.record_upload(path, &entry, question) {
                        drop(engine);
                        let _ = fs::remove_file(path);
                        if let Some(folder) = path.parent() {
                            let _ = fs::remove_dir(folder);
                        }
                        return Err(error);
                    }
                    if let Event::AttachmentStaged(id, _) = &event {
                        if let Some(q) = question {
                            engine.file_question(*id, q)?;
                        }
                        let thread = engine.thread(*id)?;
                        ensure!(
                            !thread.conversation_locked() && thread.section != Section::Archived,
                            "This conversation is read-only."
                        );
                    }
                }
                Ok(event)
            })();
            (uploads, result)
        })
        .await?;
        *self = next;
        result
    }

    fn append(&mut self, root: &Path, chunk: FileUpload) -> Result<Event> {
        let FileUpload {
            destination,
            question,
            upload,
            name,
            offset,
            base64,
            complete,
        } = chunk;
        ensure!(StagedFile::valid_name(&name), "Invalid attachment name.");
        ensure!(
            base64.len() <= ATTACHMENT_CHUNK_BYTES.div_ceil(3) * 4,
            "Attachment chunk is too large."
        );
        let bytes = STANDARD.decode(base64)?;
        ensure!(
            bytes.len() <= ATTACHMENT_CHUNK_BYTES
                && (complete || bytes.len() == ATTACHMENT_CHUNK_BYTES),
            "Invalid attachment chunk."
        );
        ensure!(
            offset <= MAX_DIRECT_FILE_BYTES - bytes.len(),
            "This file exceeds 2 GiB."
        );
        let folder = attachment_directory(root)?;
        let mut partial = if offset == 0 {
            ensure!(
                self.0.len() < 4 && !self.0.contains_key(&upload),
                "Too many uploads in progress."
            );
            Partial {
                destination,
                question,
                name: name.clone(),
                written: 0,
                touched: Instant::now(),
                file: tempfile::NamedTempFile::new_in(&folder)?,
            }
        } else {
            self.0
                .remove(&upload)
                .context("The upload expired. Attach the file again.")?
        };
        ensure!(
            partial.destination == destination
                && partial.question == question
                && partial.name == name
                && partial.written == offset,
            "File chunks arrived out of order."
        );
        partial.file.write_all(&bytes)?;
        partial.written += bytes.len();
        if !complete {
            partial.touched = Instant::now();
            self.0.insert(upload, partial);
            return Ok(Event::Ok);
        }
        let file = StagedFile {
            id: Id::new_v4(),
            name,
        };
        Ok(Event::AttachmentStaged(
            destination,
            persist(&folder, file, partial.file)?,
        ))
    }
}

fn persist(
    folder: &Path,
    file: StagedFile,
    temp: tempfile::NamedTempFile,
) -> Result<std::path::PathBuf> {
    let path = file.path(folder).context("Invalid attachment name.")?;
    let dir = path.parent().unwrap();
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir)?;
    if let Err(e) = temp.persist_noclobber(&path) {
        let _ = fs::remove_dir(dir);
        return Err(e.into());
    }
    Ok(path)
}

fn read(root: &Path, file: StagedFile, offset: usize) -> Result<Event> {
    let path = file
        .path(&attachment_directory(root)?)
        .context("Invalid attachment name.")?;
    ensure!(
        fs::symlink_metadata(path.parent().unwrap())?.is_dir()
            && fs::symlink_metadata(&path)?.is_file(),
        "Invalid attachment."
    );
    let mut options = fs::File::options();
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(
        &mut options,
        nix::libc::O_NOFOLLOW | nix::libc::O_NONBLOCK,
    );
    let mut input = options.read(true).open(&path)?;
    let meta = input.metadata()?;
    let size = usize::try_from(meta.len())?;
    let modified = meta.modified().ok();
    ensure!(
        meta.is_file() && (offset == 0 || offset < size) && size <= MAX_DIRECT_FILE_BYTES,
        "Invalid attachment size."
    );
    input.seek(SeekFrom::Start(offset as u64))?;
    let mut bytes = vec![0; (size - offset).min(ATTACHMENT_CHUNK_BYTES)];
    input.read_exact(&mut bytes)?;
    let after = input.metadata()?;
    ensure!(
        after.len() == meta.len() && after.modified().ok() == modified,
        "The attachment changed while reading it."
    );
    Ok(Event::AttachmentChunk {
        size,
        modified,
        base64: STANDARD.encode(bytes),
    })
}
