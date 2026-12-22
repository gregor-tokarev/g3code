//! Cross-machine drops read the selected thread from its owning session.
//! Recheck the composer after each reply. Never treat a path from the
//! source as a file on the target, even for two local development servers.
use super::*;
use anyhow::{Context as _, ensure};
use g3_server::transport::pairing::Scope;
mod preview;
mod triage;
mod upload;

#[derive(Default)]
pub(in crate::ui) struct AttachmentTransfers {
    importing: HashSet<Id>,
    pub(super) skills: skill::Expansions,
    triage_pending: bool,
    pub(super) preview_caret: Option<(Id, usize)>,
    uploads: HashMap<Id, upload::UploadQueue>,
    preview: Option<preview::Preview>,
    downloads: HashMap<Id, preview::Download>,
}

impl AttachmentTransfers {
    pub(in crate::ui) fn pending(&self, owner: Id) -> bool {
        self.importing.contains(&owner)
            || self.uploads.contains_key(&owner)
            || self.skills.pending(owner)
    }

    pub(in crate::ui) fn previewing(&self) -> bool {
        self.preview.is_some()
    }

    pub(in crate::ui) fn disconnected(&mut self) {
        self.skills = Default::default();
    }
}

async fn request(
    view: &WeakEntity<Workspace>,
    request: Request,
    cx: &mut AsyncApp,
) -> anyhow::Result<api::Event> {
    Workspace::call_host(view, cx, |ws| {
        let supported = match request {
            Request::PrepareTriage => ws.can_upload_files() && ws.state.triage_version.is_some(),
            Request::StageAttachment(_) | Request::CancelUpload(_) => {
                ws.writable_host() && ws.state.file_uploads
            }
            Request::ReadAttachment(..) => ws.loaded && !ws.disconnected && ws.state.file_uploads,
            _ => ws.writable_host() && ws.state.thread_transcripts,
        };
        ensure!(
            supported,
            "This machine cannot transfer the attachment. Check its connection and version."
        );
        Ok(request)
    })
    .await
}

#[derive(Clone, Copy)]
struct Target {
    owner: Id,
    thread: Id,
    question: Option<Id>,
    input: EntityId,
}

impl Target {
    fn active(&self, ws: &Workspace, cx: &App) -> bool {
        ws.is_foreground(cx)
            && ws.writable_host()
            && ws.settings.is_none()
            && ws.inbox.is_none()
            && ws.workflows.is_none()
            && ws
                .reply_context(self.owner)
                .is_some_and(|(_, _, input)| input.entity_id() == self.input)
            && ws.draft_thread(self.owner) == self.thread
            && self
                .question
                .is_none_or(|id| ws.answer_for(self.thread) == Some(id) && ws.can_attach_answer(id))
            && ws
                .attachments
                .get(&self.owner)
                .is_none_or(|files| files.len() < 100)
            && !ws.queue_saving(self.thread)
            && !ws.submissions.values().any(|s| s.0 == self.thread)
            && ws.state.threads.iter().any(|t| {
                t.id == self.thread && t.section != Section::Archived && !t.conversation_locked()
            })
    }

    async fn attach(
        self,
        dest: &WeakEntity<Workspace>,
        host: EntityId,
        id: Id,
        cx: &mut AsyncApp,
    ) -> anyhow::Result<()> {
        let Some((source, key)) = dest.update(cx, |ws, cx| -> anyhow::Result<_> {
            if !self.active(ws, cx) {
                return Ok(None);
            }
            let view = ws
                .other_host(host, cx)
                .context("The source machine disconnected.")?;
            let owner = view.read(cx);
            ensure!(
                owner.state.threads.iter().any(|t| t.id == id
                    && !t.unsent
                    && !t.side_chat
                    && t.section != Section::Archived),
                "The dropped thread is no longer available."
            );
            Ok(Some((view.downgrade(), owner.environment_key.clone())))
        })??
        else {
            return Ok(());
        };
        let api::Event::Transcript(transcript) =
            request(&source, Request::ReadTranscript(id), cx).await?
        else {
            anyhow::bail!("Unable to read the dropped thread.");
        };
        ensure!(
            transcript.thread == id,
            "The source returned a different conversation."
        );
        if !dest.update(cx, |ws, cx| {
            self.active(ws, cx) && ws.other_host(host, cx).is_some()
        })? {
            return Ok(());
        }
        let upload = Request::AttachTranscript {
            destination: self.thread,
            source: key,
            transcript,
        };
        let api::Event::TranscriptAttached(thread, path) = request(dest, upload, cx).await? else {
            anyhow::bail!("The destination could not attach this transcript.");
        };
        ensure!(
            thread == self.thread && path.extension().is_some_and(|e| e == "jsonl"),
            "The attachment was saved for a different conversation."
        );
        dest.update(cx, |ws, cx| {
            if self.active(ws, cx) {
                ws.add_file(self.owner, path, cx);
                cx.notify();
            }
        })?;
        Ok(())
    }
}

impl Workspace {
    pub(in crate::ui) fn waiting_for_attachments(
        &mut self,
        owner: Id,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.attachment_transfers.pending(owner) {
            return false;
        }
        self.toast = Some(
            if self.attachment_transfers.uploads.contains_key(&owner) {
                "Attaching files…"
            } else if self.attachment_transfers.skills.pending(owner) {
                "Loading skill instructions…"
            } else {
                "Loading thread context…"
            }
            .into(),
        );
        cx.notify();
        true
    }

    pub(super) fn import_transcripts(
        &mut self,
        owner: Id,
        input: EntityId,
        threads: Vec<(EntityId, Id)>,
        cx: &mut Context<Self>,
    ) {
        let target = Target {
            owner,
            thread: self.queue.thread(owner).unwrap_or(owner),
            question: None,
            input,
        };
        if !self.state.thread_transcripts
            || self
                .state
                .client_scopes
                .as_ref()
                .is_some_and(|s| !s.contains(&Scope::Write) || !s.contains(&Scope::Operate))
        {
            self.toast=Some("This machine needs support for transcript attachments and permission to write files.".into());
            return;
        }
        if threads.len() + self.attachments.get(&owner).map_or(0, Vec::len) > 100 {
            self.toast = Some("Attach up to 100 files per prompt.".into());
            return;
        }
        if !target.active(self, cx) || self.waiting_for_attachments(owner, cx) {
            return;
        }
        self.attachment_transfers.importing.insert(owner);
        self.toast = Some("Loading thread context…".into());
        cx.notify();
        // Serial transfers bound memory even when a whole group was dropped.
        cx.spawn(async move |dest, cx| {
            let mut error = None;
            for (host, id) in threads {
                if let Err(e) = target.attach(&dest, host, id, cx).await {
                    error = Some(format!("Unable to attach the dropped thread. {e}"));
                    break;
                }
            }
            let _ = dest.update(cx, |ws, cx| {
                ws.attachment_transfers.importing.remove(&owner);
                if error.is_some() && target.active(ws, cx) {
                    ws.toast = error;
                } else if ws.toast.as_deref() == Some("Loading thread context…") {
                    ws.toast = None;
                }
                cx.notify();
            });
        })
        .detach();
    }
}
