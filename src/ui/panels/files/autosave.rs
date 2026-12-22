use super::*;
use std::time::Duration;

/// Each editor owns its timer. Replacing the editor cancels any stale work.
/// A write already in flight must finish before the next revision is sent.
#[derive(Default)]
pub(in crate::ui) struct Autosave {
    timer: Option<Task<()>>,
    revision: u64,
    queued: bool,
    quiet: bool,
    failed: bool,
    conflict: bool,
    overwriting: bool,
    after: Option<(Option<Panel>, AfterSave)>,
}

impl Autosave {
    pub(in crate::ui::panels) fn revision(&self) -> u64 {
        self.revision
    }
}

pub(in crate::ui::panels) enum AfterSave {
    Open(PathBuf, bool, bool),
    Crumb(PathBuf, PathBuf),
    Close,
}

impl Workspace {
    pub(in crate::ui::panels) fn file_edited(&mut self, id: Id, cx: &mut Context<Self>) {
        let promoted = if self.selected == Some(id)
            && let Some(path) = self.docs.get(&id).map(|doc| doc.path.clone())
            && self.panel_state.files.preview_tab.as_deref() == Some(path.as_path())
        {
            self.panel_state.files.keep_tab(&path);
            true
        } else {
            false
        };
        if promoted {
            self.remember_panels();
        }
        let Some(doc) = self.docs.get_mut(&id) else {
            return;
        };
        let editor = doc.editor.entity_id();
        let autosave = &mut doc.autosave;
        autosave.revision = autosave.revision.wrapping_add(1);
        autosave.after = None;
        autosave.queued = false;
        if autosave.conflict {
            autosave.timer = None;
            return;
        }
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
        let Some(id) = self.selected.filter(|id| self.can_write_workspace(*id)) else {
            return false;
        };
        let Some(doc) = self.docs.get_mut(&id) else {
            return false;
        };
        if !doc.dirty(cx)
            || doc.reviewing(cx)
            || self.disconnected
            || doc.autosave.failed
            || doc.path.is_absolute()
        {
            return false;
        }
        doc.autosave.after = Some((self.panel, action));
        self.write_document(id, true, cx);
        true
    }

    pub(in crate::ui::panels) fn write_document(&mut self, id: Id, quiet: bool, cx: &App) {
        if !self.can_write_workspace(id) {
            return;
        }
        let Some(doc) = self.docs.get_mut(&id).filter(|d| !d.path.is_absolute()) else {
            return;
        };
        doc.autosave.timer = None;
        if self.disconnected || self.closing.is_some() || (quiet && doc.autosave.conflict) {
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
            // write without another edit or an explicit Save/Overwrite request.
            let conflict = matches!(
                event,
                api::Event::Error(reason) if reason.contains("File changed on disk")
            );
            let revision = doc.autosave.revision;
            doc.autosave = Autosave {
                revision,
                failed: true,
                conflict,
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
        doc.autosave.conflict = false;
        doc.autosave.overwriting = false;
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
        if self
            .toast
            .as_deref()
            .is_some_and(|t| t.contains("File changed on disk"))
        {
            self.toast = None;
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
    pub(in crate::ui::panels) fn refresh_clean_document(&mut self, id: Id, cx: &App) {
        if self.disconnected {
            return;
        }
        let Some(doc) = self.docs.get(&id) else {
            return;
        };
        if doc.dirty(cx) || doc.reviewing(cx) || doc.saving.is_some() {
            return;
        }
        let path = doc.path.clone();
        let request = if self.client.local.is_some()
            && let Some(root) = self.panel_state.files.local_documents.get(&path)
        {
            Request::DesktopRead(id, root.clone(), path.clone())
        } else {
            Self::file_request(
                &self.state.projects,
                id,
                WorkspaceAction::Read(path.clone()),
                &self.selection.provider,
            )
        };
        if let Ok(serial) = self.client.send(request) {
            self.panel_state
                .navigation
                .refreshing
                .insert(serial, (id, path));
        }
    }

    pub(in crate::ui::panels) fn document_reloading(&self, id: Id, editor: EntityId) -> bool {
        self.panel_state
            .navigation
            .reloading
            .values()
            .any(|(owner, _, _, ed, _)| *owner == id && *ed == editor)
    }

    pub(in crate::ui::panels) fn reload_document(&mut self, id: Id, cx: &mut Context<Self>) {
        if self.disconnected || self.closing.is_some() {
            return;
        }
        let Some(doc) = self.docs.get(&id) else {
            return;
        };
        let editor = doc.editor.entity_id();
        if doc.saving.is_some() || doc.autosave.overwriting || self.document_reloading(id, editor) {
            return;
        }
        if doc.reviewing(cx) {
            self.toast = Some("Finish your file comment before reloading.".into());
            cx.notify();
            return;
        }
        let path = doc.path.clone();
        let revision = doc.autosave.revision();
        let temporary = self.panel_state.files.preview_tab.as_ref() == Some(&path);
        let request = if self.client.local.is_some()
            && let Some(root) = self.panel_state.files.local_documents.get(&path)
        {
            Request::DesktopRead(id, root.clone(), path.clone())
        } else {
            Self::file_request(
                &self.state.projects,
                id,
                WorkspaceAction::Read(path.clone()),
                &self.selection.provider,
            )
        };
        self.toast = None;
        match self.client.send(request) {
            Ok(serial) => {
                self.panel_state
                    .navigation
                    .reloading
                    .insert(serial, (id, path, temporary, editor, revision));
            }
            Err(error) => {
                self.toast = Some(format!("Cannot contact the server. {error}"));
            }
        }
        cx.notify();
    }

    pub(in crate::ui::panels) fn overwrite_document(&mut self, id: Id, cx: &mut Context<Self>) {
        if self.disconnected || self.closing.is_some() || !self.can_write_workspace(id) {
            return;
        }
        let Some((path, editor, text)) = self.docs.get(&id).and_then(|doc| {
            let editor = doc.editor.entity_id();
            if doc.saving.is_some()
                || doc.autosave.overwriting
                || self.document_reloading(id, editor)
            {
                return None;
            }
            Some((
                doc.path.clone(),
                editor,
                doc.editor.read(cx).value().to_string(),
            ))
        }) else {
            return;
        };
        if let Some(doc) = self.docs.get_mut(&id) {
            doc.autosave.timer = None;
            doc.autosave.overwriting = true;
        }
        let request = if self.client.local.is_some()
            && let Some(root) = self.panel_state.files.local_documents.get(&path)
        {
            Request::DesktopRead(id, root.clone(), path.clone())
        } else {
            Self::file_request(
                &self.state.projects,
                id,
                WorkspaceAction::Read(path.clone()),
                &self.selection.provider,
            )
        };
        match self.client.send(request) {
            Ok(serial) => {
                self.panel_state
                    .navigation
                    .overwrite_reads
                    .insert(serial, (id, path, text, editor));
            }
            Err(e) => {
                if let Some(doc) = self.docs.get_mut(&id)
                    && doc.editor.entity_id() == editor
                {
                    doc.autosave.overwriting = false;
                }
                self.toast = Some(e.to_string());
            }
        }
        cx.notify();
    }

    pub(in crate::ui::panels) fn finish_overwrite_save(
        &mut self,
        id: Id,
        path: PathBuf,
        text: String,
        editor: EntityId,
        fresh_hash: String,
    ) {
        if self.document_reloading(id, editor) {
            if let Some(doc) = self.docs.get_mut(&id)
                && doc.editor.entity_id() == editor
            {
                doc.autosave.overwriting = false;
            }
            return;
        }
        let Some(doc) = self.docs.get_mut(&id) else {
            return;
        };
        if doc.editor.entity_id() != editor {
            return;
        }
        if doc.path != path || doc.saving.is_some() {
            doc.autosave.overwriting = false;
            return;
        }
        doc.hash = fresh_hash.clone();
        let action = WorkspaceAction::Save(path, text.clone(), fresh_hash);
        match self.client.send(Request::Workspace(id, action)) {
            Ok(key) => {
                doc.autosave.quiet = true;
                doc.autosave.queued = true;
                doc.saving = Some((key, text));
            }
            Err(e) => {
                doc.autosave.overwriting = false;
                self.toast = Some(e.to_string());
            }
        }
    }
}

impl Autosave {
    pub(super) fn failed(&self) -> bool {
        self.failed
    }

    pub(super) fn conflict(&self) -> bool {
        self.conflict
    }

    pub(in crate::ui::panels) fn overwriting(&self) -> bool {
        self.overwriting
    }

    pub(in crate::ui) fn clear_overwriting(&mut self) {
        self.overwriting = false;
    }
}
