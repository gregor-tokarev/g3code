use super::*;
use std::time::Duration;

/// Each editor owns its timer. Replacing the editor cancels any stale work.
/// A write already in flight must finish before the next revision is sent.
#[derive(Default)]
pub(in crate::ui) struct Autosave {
    timer: Option<Task<()>>,
    queued: bool,
    quiet: bool,
    failed: bool,
    after: Option<(Option<Panel>, AfterSave)>,
}

pub(in crate::ui::panels) enum AfterSave {
    Open(PathBuf, bool, bool),
    Crumb(PathBuf, PathBuf),
    Close,
}

impl Workspace {
    pub(in crate::ui::panels) fn file_edited(&mut self, id: Id, cx: &mut Context<Self>) {
        let Some(doc) = self.docs.get_mut(&id) else {
            return;
        };
        if self.selected == Some(id) {
            self.panel_state.files.keep_tab(&doc.path);
        }
        let editor = doc.editor.entity_id();
        let autosave = &mut doc.autosave;
        autosave.after = None;
        autosave.queued = false;
        autosave.timer = Some(cx.spawn(async move |weak, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(500))
                .await;
            let _ = weak.update(cx, |this, cx| {
                if this
                    .docs
                    .get(&id)
                    .is_some_and(|doc| doc.editor.entity_id() == editor)
                {
                    this.write_document(id, true, cx);
                    cx.notify();
                }
            });
        }));
    }

    // Flush immediately when the user follows another path or closes this
    // file. Continue only on an acknowledged write to this exact editor.
    pub(in crate::ui::panels) fn flush_document(&mut self, action: AfterSave, cx: &App) -> bool {
        let Some(id) = self.selected else {
            return false;
        };
        let Some(doc) = self.docs.get_mut(&id) else {
            return false;
        };
        if !doc.dirty(cx) || doc.reviewing(cx) || self.disconnected || doc.autosave.failed {
            return false;
        }
        doc.autosave.after = Some((self.panel, action));
        self.write_document(id, true, cx);
        true
    }

    pub(in crate::ui::panels) fn write_document(&mut self, id: Id, quiet: bool, cx: &App) {
        let Some(doc) = self.docs.get_mut(&id) else {
            return;
        };
        doc.autosave.timer = None;
        if self.disconnected || self.closing.is_some() {
            return;
        }
        if doc.saving.is_some() {
            doc.autosave.queued = true;
            return;
        }
        let text = doc.editor.read(cx).value().to_string();
        if text == doc.saved {
            return;
        }
        let action = WorkspaceAction::Save(doc.path.clone(), text.clone(), doc.hash.clone());
        match self.client.send(Request::Workspace(id, action)) {
            Ok(key) => {
                doc.autosave.quiet = quiet;
                doc.autosave.queued = false;
                doc.saving = Some((key, text));
            }
            Err(e) => {
                doc.autosave.failed = true;
                doc.autosave.after = None;
                self.toast = Some(e.to_string());
            }
        }
    }

    pub(in crate::ui) fn file_save_reply(
        &mut self,
        serial: u64,
        event: &api::Event,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((&id, doc)) = self
            .docs
            .iter_mut()
            .find(|(_, doc)| doc.saving.as_ref().is_some_and(|(key, _)| *key == serial))
        else {
            return;
        };
        let (_, saved) = doc.saving.take().expect("matching save");
        let api::Event::Workspace(owner, WorkspaceResult::Saved(path, hash)) = event else {
            // A conflicting disk revision remains unsaved. Never retry a failed
            // write without another edit or an explicit Save request.
            doc.autosave = Autosave {
                failed: true,
                ..Default::default()
            };
            return;
        };
        if *owner != id || doc.path != *path {
            return;
        }
        doc.saved = saved;
        doc.hash = hash.clone();
        doc.autosave.failed = false;
        let quiet = doc.autosave.quiet;
        let queued = std::mem::take(&mut doc.autosave.queued);
        let clean = !doc.dirty(cx);
        let after = clean.then(|| doc.autosave.after.take()).flatten();
        if queued && !clean {
            self.write_document(id, true, cx);
        }
        if self.selected != Some(id) {
            return;
        }
        if !quiet {
            self.toast = Some("Saved".into());
        }
        self.workspace(WorkspaceAction::Status);
        if let Some((origin, action)) = after
            && origin == self.panel
        {
            match action {
                AfterSave::Open(path, temporary, from_tab) => {
                    self.visit_file(path, temporary, from_tab, cx)
                }
                AfterSave::Crumb(folder, path) => {
                    let state = &self.panel_state.files;
                    if folder == state.location && state.folders.get(&folder) == Some(&path) {
                        self.visit_crumb(path, cx);
                    }
                }
                AfterSave::Close => self.close_tab(Panel::Document, window, cx),
            }
        }
    }
}

impl Autosave {
    pub(super) fn failed(&self) -> bool {
        self.failed
    }
}
