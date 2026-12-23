use super::*;
mod focus;
use focus::Stop;

#[derive(Clone, Copy)]
enum AfterCommit {
    Done,
    Push,
    PushPr,
}

pub(in crate::ui) struct PushReview {
    owner: Id,
    folder: PathBuf,
    repository: Option<String>,
    target: PushTarget,
    pub(super) warning: Option<String>,
    pending: Option<u64>,
}

impl PushReview {
    fn matches(&self, app: &Workspace) -> bool {
        app.current()
            .is_some_and(|t| t.id == self.owner && t.cwd == self.folder)
            && app.status.push_target.as_ref() == Some(&self.target)
            && self
                .repository
                .as_ref()
                .is_none_or(|repo| app.status.github.as_ref() == Some(repo))
    }
}

pub(in crate::ui) struct ChangeDraft {
    id: Id,
    owner: Id,
    folder: PathBuf,
    branch: String,
    pull: bool,
    after_commit: AfterCommit,
    pub(super) warning: Option<String>,
    feature: bool,
    refresh: Option<u64>,
    body: Entity<TextareaState>,
    body_size: textarea::TextareaSize,
    closed_by_resize: bool,
    excluded: HashSet<PathBuf>,
    editing: bool,
    writing: bool,
    load_failed: bool,
    loading: Option<u64>,
    submitting: Option<u64>,
    error: Option<String>,
    scroll: ScrollHandle,
    panel: ScrollHandle,
    cursor: Stop,
    controls: FocusHandle,
}

impl ChangeDraft {
    // The card that owned the dialog has been unmounted. Never discard a
    // pending operation. The next dialog can recover the message with Undo.
    pub(in crate::ui) fn dismiss_on_resize(&mut self) -> bool {
        if self.pull || self.writing || self.submitting.is_some() || self.refresh.is_some() {
            return false;
        }
        self.closed_by_resize = true;
        true
    }

    fn matches(&self, app: &Workspace) -> bool {
        app.current()
            .is_some_and(|t| t.id == self.owner && t.cwd == self.folder)
            && app.menu
                == Some(Menu::Field(if self.pull {
                    Field::Pr
                } else {
                    Field::CommitChanges
                }))
    }
    fn ready(&self) -> bool {
        self.loading.is_none() && !self.load_failed && self.submitting.is_none() && !self.writing
    }
}

fn find_editor_binary(name: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(name);
        if candidate.is_file() {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if std::fs::metadata(&candidate)
                    .map(|m| m.permissions().mode() & 0o111 != 0)
                    .unwrap_or(false)
                {
                    return Some(candidate);
                }
            }
            #[cfg(not(unix))]
            {
                return Some(candidate);
            }
        }
    }
    None
}

fn editor_binaries(id: &str) -> &'static [&'static str] {
    match id {
        "cursor" => &["cursor"],
        "vscode" => &["code"],
        "vscode-insiders" => &["code-insiders"],
        "vscodium" => &["codium"],
        "zed" => &["zed", "zeditor"],
        "windsurf" => &["windsurf"],
        "trae" => &["trae"],
        "kiro" => &["kiro"],
        "antigravity" => &["antigravity-ide", "agy-ide"],
        "subl" => &["subl"],
        "idea" => &["idea"],
        "clion" => &["clion"],
        "rustrover" => &["rustrover"],
        "pycharm" => &["pycharm"],
        "goland" => &["goland"],
        "webstorm" => &["webstorm"],
        "phpstorm" => &["phpstorm"],
        _ => &[],
    }
}

impl Workspace {
    pub(super) fn open_commit_file(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if self.client.remote {
            self.temporary_notice(
                "Opening files in an external editor is unavailable for remote workspaces.".into(),
                cx,
            );
            return;
        }
        let Some(folder) = self
            .change_draft
            .as_ref()
            .map(|f| f.folder.clone())
            .or_else(|| self.current().map(|t| t.cwd.clone()))
        else {
            return;
        };
        let full = folder.join(&path);
        let preferred = self.preference("preferred-editor", "");
        if preferred == "file-manager" {
            cx.reveal_path(&full);
            return;
        }
        let binary = if !preferred.is_empty() {
            editor_binaries(preferred)
                .iter()
                .find_map(|name| find_editor_binary(name))
        } else {
            [
                "cursor",
                "code",
                "code-insiders",
                "codium",
                "zed",
                "zeditor",
                "windsurf",
                "subl",
            ]
            .into_iter()
            .find_map(find_editor_binary)
        };
        if let Some(program) = binary {
            let mut cmd = std::process::Command::new(&program);
            cmd.arg(&full)
                .current_dir(&folder)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null());
            #[cfg(unix)]
            {
                use std::os::unix::process::CommandExt;
                cmd.process_group(0);
            }
            if cmd.spawn().is_ok() {
                return;
            }
        }
        if let Err(err) = open::that_detached(&full) {
            self.temporary_notice(format!("Unable to open file: {err}"), cx);
        }
    }

    pub(in crate::ui) fn push_after_commit(
        &mut self,
        create_pr: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.menu == Some(Menu::Field(Field::CommitChanges))
            && let Some(form) = &mut self.change_draft
        {
            if self.status.default_branch {
                form.warning = Some(form.branch.clone());
                self.cursor = 0;
                self.menu_navigated = w.last_input_was_keyboard();
                self.focus.focus(w, cx);
            }
            form.after_commit = if create_pr && self.status.github.is_some() {
                AfterCommit::PushPr
            } else {
                AfterCommit::Push
            };
        }
    }

    pub(super) fn prepare_push(&mut self) -> bool {
        self.push_review =
            self.current()
                .zip(self.status.push_target.clone())
                .map(|(thread, target)| PushReview {
                    owner: thread.id,
                    folder: thread.cwd.clone(),
                    warning: self.status.default_branch.then(|| target.local.clone()),
                    repository: None,
                    target,
                    pending: None,
                });
        self.push_review.is_some()
    }

    pub(in crate::ui) fn pr_after_push(&mut self) {
        if self.pr_setup_problem().is_some() {
            return;
        }
        if self.menu == Some(Menu::ConfirmPush)
            && let Some(review) = &mut self.push_review
        {
            review.repository = self.status.github.clone();
        }
    }

    pub(super) fn push_label(&self) -> Option<String> {
        let review = self.push_review.as_ref()?;
        let suffix = if review.repository.is_some() {
            " and review PR"
        } else {
            ""
        };
        Some(format!(
            "Push to {}/{}{suffix}",
            review.target.remote, review.target.branch
        ))
    }

    pub(super) fn choose_default_ref(
        &mut self,
        choice: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(branch) = self.default_ref_warning() else {
            return;
        };
        if choice == 0 || choice >= 3 || self.status.branch != branch {
            self.act(Act::Dismiss, w, cx);
            return;
        }
        if self.menu == Some(Menu::ConfirmPush) {
            if choice == 2 {
                self.act(Act::Menu(Menu::Branches), w, cx);
            } else {
                self.act(Act::Work(WorkspaceAction::Push), w, cx);
            }
        } else if let Some(form) = &mut self.change_draft {
            if form.branch != self.status.branch || self.selected != Some(form.owner) {
                self.act(Act::Dismiss, w, cx);
                return;
            }
            form.warning = None;
            form.feature = choice == 2;
            form.body.update(cx, |s, cx| s.focus(w, cx));
        }
    }

    pub(in crate::ui) fn confirm_push(&mut self) {
        let Some(mut review) = self.push_review.take() else {
            self.toast = Some("Review the push destination again.".into());
            return;
        };
        if !review.matches(self) {
            self.toast = Some("The checkout changed. Review the push again.".into());
            return;
        }
        match self.client.send(Request::Workspace(
            review.owner,
            WorkspaceAction::PushReviewed(review.target.clone()),
        )) {
            Ok(serial) => {
                review.pending = Some(serial);
                self.push_review = Some(review);
            }
            Err(error) => self.toast = Some(error.to_string()),
        }
    }

    pub(in crate::ui) fn start_change(
        &mut self,
        pull: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(t) = self.current() else {
            self.menu = None;
            self.toast = Some("Choose a project before using Git.".into());
            return;
        };
        let owner = t.id;
        let folder = t.cwd.clone();
        let id = Id::new_v4();
        let body = cx.new(|cx| {
            TextareaState::new(w, cx).placeholder(if pull {
                "Describe this pull request"
            } else {
                "Leave empty to auto-generate"
            })
        });
        if !pull
            && let Some(old) = &self.change_draft
            && old.closed_by_resize
            && old.owner == owner
            && old.folder == folder
            && old.branch == self.status.branch
        {
            let message = old.body.read(cx).value();
            if !message.is_empty() {
                body.update(cx, |state, cx| {
                    state.set_value(message, w, cx);
                    state.replace_all("", w, cx);
                });
            }
        }
        cx.subscribe(&body, move |this, _, event: &InputEvent, cx| {
            if let Some(form) = &mut this.change_draft
                && form.id == id
            {
                if matches!(event, InputEvent::Change) && !form.load_failed {
                    form.error = None;
                }
                cx.notify();
            }
        })
        .detach();
        let loading = self
            .client
            .send(Request::Workspace(owner, WorkspaceAction::Status));
        self.change_draft = Some(ChangeDraft {
            id,
            owner,
            folder,
            branch: self.status.branch.clone(),
            pull,
            after_commit: AfterCommit::Done,
            warning: None,
            feature: false,
            refresh: None,
            body: body.clone(),
            body_size: textarea::TextareaSize::new(if pull { 150. } else { 68. }),
            closed_by_resize: false,
            excluded: Default::default(),
            editing: false,
            writing: false,
            load_failed: loading.is_err(),
            loading: loading.as_ref().ok().copied(),
            submitting: None,
            error: loading.err().map(|e| e.to_string()),
            scroll: Default::default(),
            panel: Default::default(),
            cursor: if pull { Stop::Title } else { Stop::Body },
            controls: cx.focus_handle(),
        });
        if !pull {
            body.update(cx, |s, cx| s.focus(w, cx));
        }
    }

    pub(in crate::ui) fn change_reply(
        &mut self,
        serial: Option<u64>,
        event: &api::Event,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if serial.is_some()
            && self
                .push_review
                .as_ref()
                .is_some_and(|p| p.pending == serial)
        {
            let review = self.push_review.take().unwrap();
            if review.matches(self) {
                self.workspace(WorkspaceAction::Status);
            }
            if let api::Event::Workspace(owner, WorkspaceResult::Output(title, _)) = event
                && title == "Push"
                && *owner == review.owner
                && review.matches(self)
                && self.menu.is_none()
                && self.settings.is_none()
            {
                if review.repository.is_some() {
                    self.show_menu(Menu::Field(Field::Pr), w, cx);
                }
                self.git_succeeded(
                    format!(
                        "Pushed to {}/{}",
                        review.target.remote, review.target.branch
                    ),
                    cx,
                );
                return true;
            }
            return false;
        }
        if serial.is_some()
            && self
                .change_draft
                .as_ref()
                .is_some_and(|f| f.refresh == serial)
        {
            let form = self.change_draft.take().unwrap();
            if let api::Event::Workspace(id, WorkspaceResult::Status(s)) = event
                && *id == form.owner
                && self
                    .current()
                    .is_some_and(|t| t.id == *id && t.cwd == form.folder)
                && self.menu.is_none()
                && self.settings.is_none()
            {
                self.status = s.clone();
                self.show_menu(Menu::ConfirmPush, w, cx);
                if matches!(form.after_commit, AfterCommit::PushPr) {
                    self.pr_after_push();
                }
                cx.notify();
            }
            return false;
        }
        let Some(form) = self
            .change_draft
            .as_ref()
            .filter(|draft| draft.matches(self))
        else {
            return false;
        };
        let loading = serial.is_some() && form.loading == serial;
        let submitting = serial.is_some() && form.submitting == serial;
        if !loading && !submitting {
            return false;
        }
        let form = self.change_draft.as_mut().unwrap();
        form.loading = None;
        form.submitting = None;
        cx.notify();
        if let api::Event::Error(reason) = event {
            form.load_failed = loading;
            form.error = Some(reason.clone());
            if submitting {
                self.workspace(WorkspaceAction::Status);
            }
            return true;
        }
        if let api::Event::Workspace(_, WorkspaceResult::Status(status)) = event {
            form.branch = status.branch.clone();
        }
        if submitting {
            let pull = form.pull;
            let next = form.after_commit;
            let committed = matches!(event, api::Event::Workspace(owner, WorkspaceResult::Output(title, _))
                if *owner == form.owner && title == "Commit");
            let mut finished = self.change_draft.take().unwrap();
            self.act(Act::Dismiss, w, cx);
            if pull && let api::Event::Workspace(_, WorkspaceResult::Linked(p)) = event {
                self.inspect_pull(p.url.clone());
                return true;
            }
            if !pull && committed {
                self.toast = Some("Changes committed.".into());
                if matches!(next, AfterCommit::Done) {
                    self.workspace(WorkspaceAction::Status);
                } else {
                    // A feature commit can move HEAD. Bind the confirmation to the
                    // new branch, new tip and newly resolved destination.
                    match self
                        .client
                        .send(Request::Workspace(finished.owner, WorkspaceAction::Status))
                    {
                        Ok(serial) => {
                            finished.refresh = Some(serial);
                            self.change_draft = Some(finished);
                        }
                        Err(error) => self.toast = Some(error.to_string()),
                    }
                }
                return true;
            }
        }
        false
    }

    fn selected_changes(&self) -> Vec<PathBuf> {
        let Some(form) = &self.change_draft else {
            return Vec::new();
        };
        self.status
            .changes
            .iter()
            .filter(|c| !form.excluded.contains(&c.path))
            .map(|c| c.path.clone())
            .collect()
    }

    fn retry_change(&mut self) {
        let Some(form) = self.change_draft.as_mut().filter(|f| f.load_failed) else {
            return;
        };
        match self
            .client
            .send(Request::Workspace(form.owner, WorkspaceAction::Status))
        {
            Ok(serial) => {
                form.load_failed = false;
                form.loading = Some(serial);
                form.error = None;
            }
            Err(e) => form.error = Some(e.to_string()),
        }
    }

    fn submit_change(
        &mut self,
        feature: bool,
        generated_revision: Option<String>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let files = self.selected_changes();
        let Some(form) = self
            .change_draft
            .as_ref()
            .filter(|f| f.ready() && f.matches(self))
        else {
            return;
        };
        let feature = feature || form.feature;
        let body = form.body.read(cx).value().trim().to_owned();
        let title = self.query.read(cx).value().trim().to_owned();
        let pull = form.pull;
        if !pull && files.is_empty() {
            return;
        }
        if !pull && self.status.branch != form.branch {
            self.change_draft.as_mut().unwrap().error =
                Some("The branch changed. Review the commit again.".into());
            return;
        }
        if body.is_empty() && !pull || title.is_empty() && pull {
            self.write_change(feature, w, cx);
            return;
        }
        let form = self.change_draft.as_mut().unwrap();
        let action = if pull {
            WorkspaceAction::NewPullRequest(title, body)
        } else {
            WorkspaceAction::CommitChanges {
                branch: form.branch.clone(),
                files,
                message: body,
                feature,
                generated_revision,
            }
        };
        match self.client.send(Request::Workspace(form.owner, action)) {
            Ok(serial) => {
                form.submitting = Some(serial);
                form.error = None;
            }
            Err(e) => form.error = Some(e.to_string()),
        }
        self.focus.focus(w, cx);
        cx.notify();
    }

    fn write_change(&mut self, feature: bool, w: &mut Window, cx: &mut Context<Self>) {
        let files = self.selected_changes();
        let writer = self.text_writer("source.text-model");
        let Some(form) = self.change_draft.as_mut() else {
            return;
        };
        let writer = match writer {
            Ok(writer) => writer,
            Err(e) => {
                form.error = Some(e.to_string());
                cx.notify();
                return;
            }
        };
        let id = form.id;
        let folder = form.folder.clone();
        let pull = form.pull;
        let original = form.body.read(cx).value().to_string();
        let original_title = self.query.read(cx).value().to_string();
        form.error = None;
        form.writing = true;
        self.focus.focus(w, cx);
        cx.notify();
        let selected = (!pull).then(|| files.clone());
        let task = tokio::spawn(writer.change(folder, selected));
        cx.spawn_in(w, async move |weak, cx| {
            let outcome = task
                .await
                .map_err(anyhow::Error::from)
                .and_then(|result| result);
            let _ = weak.update_in(cx, move |this, w, cx| {
                let Some(form) = this
                    .change_draft
                    .as_ref()
                    .filter(|f| f.id == id && f.matches(this))
                else {
                    return;
                };
                let unchanged = form.body.read(cx).value().as_ref() == original
                    && this.query.read(cx).value().as_ref() == original_title
                    && (pull
                        || form.branch == this.status.branch && this.selected_changes() == files);
                let form = this.change_draft.as_mut().unwrap();
                form.writing = false;
                match outcome {
                    Ok(_) if !unchanged => {
                        form.error = Some(
                            "The draft or selection changed. Review it before continuing.".into(),
                        )
                    }
                    Ok((text, _)) if pull => {
                        let (title, body) = text.split_once('\n').unwrap_or((&text, ""));
                        if original_title.trim().is_empty() {
                            this.query
                                .update(cx, |s, cx| s.set_value(title.trim().to_owned(), w, cx));
                        }
                        if original.trim().is_empty() {
                            form.body
                                .update(cx, |s, cx| s.set_value(body.trim().to_owned(), w, cx));
                        }
                    }
                    Ok((text, revision)) => {
                        form.body.update(cx, |s, cx| s.set_value(text, w, cx));
                        this.submit_change(feature, revision, w, cx);
                    }
                    Err(e) => form.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn commit_box(
        &self,
        id: String,
        checked: Option<bool>,
        target: Stop,
        compact: bool,
        active: Option<&Stop>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        self.checkbox_mark(checked == Some(true), checked.is_none(), compact)
            .when(active == Some(&target), |s| {
                self.focus_checkbox(s, checked == Some(true))
            })
            .id(SharedString::from(id))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, w, cx| {
                cx.stop_propagation();
                this.change_control(target.clone(), w, cx);
            }))
    }

    fn commit_stats(&self, added: u64, removed: u64) -> Div {
        row()
            .gap(px(8.))
            .text_size(px(14.))
            .child(div().text_color(rgb(0x00dca2)).child(format!("+{added}")))
            .child(div().text_color(self.dim()).child("/"))
            .child(div().text_color(rgb(0xff5858)).child(format!("-{removed}")))
    }

    fn commit_card(
        &self,
        form: &ChangeDraft,
        count: usize,
        compact: bool,
        active: Option<&Stop>,
        cx: &Context<Self>,
    ) -> Div {
        let total = self.status.changes.len();
        let editing = form.editing;
        let mono = if cfg!(target_os = "macos") {
            "Menlo"
        } else {
            "DejaVu Sans Mono"
        };
        let ring = BoxShadow {
            color: if self.state.options.light {
                rgba(0x0000000d)
            } else {
                rgba(0xffffff0d)
            }
            .into(),
            blur_radius: px(0.),
            spread_radius: px(1.),
            offset: Point::default(),
            inset: false,
        };
        // GPUI also paints the outer shadow under the fill. Composite the
        // nested surfaces here so their one-pixel rings stay outside.
        let card_bg = if self.state.options.light {
            self.bg()
        } else {
            self.bg().blend(rgba(0xffffff09))
        };
        let mut card = col()
            .line_height(px(20.))
            .flex_none()
            .p(px(12.))
            .gap(px(4.))
            .rounded(px(12.))
            .shadow(vec![ring.clone()])
            .bg(card_bg)
            .child(
                row()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_color(self.dim())
                            .whitespace_nowrap()
                            .flex_none()
                            .w(px(47.))
                            .child("Folder"),
                    )
                    .child(
                        div().min_w_0().truncate().font_weight(weight()).child(
                            form.folder
                                .file_name()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .to_string(),
                        ),
                    ),
            )
            .child(
                row()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_color(self.dim())
                            .whitespace_nowrap()
                            .flex_none()
                            .w(px(47.))
                            .child("Branch"),
                    )
                    .child(div().min_w_0().truncate().font_weight(weight()).child(
                        if form.branch.starts_with("HEAD ") {
                            "(detached HEAD)".into()
                        } else {
                            form.branch.clone()
                        },
                    ))
                    .child(spacer())
                    .when(self.status.default_branch, |s| {
                        s.child(div().text_color(rgb(0xffbb00)).child("Default branch"))
                    }),
            );
        let mut header = row()
            .mt(px(8.))
            .gap(px(8.))
            .h(px(if compact { 28. } else { 24. }))
            .text_color(self.dim());
        if editing {
            header = header.child(
                self.commit_box(
                    "all-commit-files".into(),
                    (count == total || count == 0).then_some(count == total),
                    Stop::All,
                    compact,
                    active,
                    cx,
                )
                .aria_label("Include all files"),
            );
        }
        header = header.child("Files");
        if total > 0 && !form.load_failed {
            header = header
                .when(!editing && count < total, |s| {
                    s.child(format!("({count} of {total})"))
                })
                .child(spacer())
                .child(
                    row()
                        .id("edit-files")
                        .cursor_pointer()
                        .px(px(8.))
                        .h(px(if compact { 28. } else { 24. }))
                        .rounded(px(7.))
                        .text_size(px(if compact { 14. } else { 12. }))
                        .text_color(self.fg())
                        .font_weight(weight())
                        .hover(|s| s.bg(rgba(0x80808016)))
                        .when(active == Some(&Stop::Edit), |s| {
                            s.shadow(self.inset_focus_ring(0.))
                        })
                        .child(if editing { "Done" } else { "Edit" })
                        .on_click(cx.listener(move |this, _, w, cx| {
                            cx.stop_propagation();
                            this.change_control(Stop::Edit, w, cx);
                        })),
                );
        }
        card = card.child(header);
        if form.loading.is_some() {
            return card.child(muted_label("Loading…"));
        }
        if form.load_failed {
            return card;
        }
        if total == 0 {
            return card.child(div().font_weight(weight()).child("none"));
        }
        let mut entries = col()
            .id("commit-files")
            .h(px(176.))
            .overflow_y_scroll()
            .track_scroll(&form.scroll)
            .shadow(vec![ring])
            .gap(px(4.))
            .p(px(4.))
            .bg(if self.state.options.light {
                self.bg()
            } else {
                card_bg.blend(rgba(0xffffff06))
            })
            .rounded(px(8.))
            .font_family(mono);
        let (mut added, mut removed) = (0, 0);
        for (i, file) in self.status.changes.iter().enumerate() {
            let path = file.path.display().to_string();
            let included = !form.excluded.contains(&file.path);
            let mut entry = row()
                .h(px(28.))
                .px(px(8.))
                .gap(px(8.))
                .flex_none()
                .rounded(px(6.))
                .hover(|s| s.bg(rgba(0x8080800d)));
            if editing {
                entry = entry.child(
                    self.commit_box(
                        format!("include-{i}"),
                        Some(included),
                        Stop::Include(file.path.clone()),
                        compact,
                        active,
                        cx,
                    )
                    .aria_label(format!("Include {path}")),
                );
            }
            let file_stop = Stop::File(file.path.clone());
            let mut open = row()
                .id(SharedString::from(format!("commit-open-{i}")))
                .cursor_pointer()
                .whitespace_nowrap()
                .flex_1()
                .min_w_0()
                .h(px(20.))
                .px_0()
                .gap(px(12.))
                .rounded(px(2.))
                .justify_between()
                .font_weight(FontWeight::NORMAL)
                .text_color(if included { self.fg() } else { self.dim() })
                .aria_label(format!("Open {path} in editor"))
                .when(active == Some(&file_stop), |s| {
                    s.shadow(self.inset_focus_ring(0.))
                })
                .on_click(cx.listener(move |this, _, w, cx| {
                    cx.stop_propagation();
                    this.change_control(file_stop.clone(), w, cx);
                }))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .text_ellipsis_start()
                        .child(path),
                );
            if included {
                // This dialog shows Git numstat. Untracked files still
                // appear in the selection but have no numstat entry yet.
                let (a, r) = if file.status == "??" {
                    (0, 0)
                } else {
                    (file.added, file.removed)
                };
                added += a;
                removed += r;
                open = open.child(self.commit_stats(a, r).flex_none());
            } else {
                open = open.child(div().flex_none().text_color(self.dim()).child("Excluded"));
            }
            entry = entry.child(open);
            entries = entries.child(entry);
        }
        card.child(
            col()
                .relative()
                .child(entries)
                .child(settings::settings_scrollbar(&form.scroll)),
        )
        .child(
            row()
                .mt(px(4.))
                .font_family(mono)
                .justify_end()
                .child(self.commit_stats(added, removed)),
        )
    }

    pub(in crate::ui) fn change_dialog(&self, w: &Window, cx: &Context<Self>) -> Stateful<Div> {
        let Some(form) = self.change_draft.as_ref() else {
            return div().id("change-closed");
        };
        let pull = form.pull;
        let compact = w.viewport_size().width < px(640.);
        let active = form.active(w);
        let field = self.outline_fill();
        let line = self.scheme_color(
            "edge",
            rgb(if self.state.options.light {
                0xd4d4d8
            } else {
                0x242424
            }),
        );
        let count = self.selected_changes().len();
        let ready = form.ready() && form.matches(self) && (pull || count > 0);
        let blocked = form.writing || form.submitting.is_some();
        let mut panel = col()
            .id("commit-panel")
            .track_scroll(&form.panel)
            .when(cfg!(target_os = "linux"), |s| s.line_height(px(40.)))
            .min_h_0()
            .pt(px(4.))
            .pb(px(3.))
            .px(px(24.))
            .overflow_y_scroll()
            .gap(px(16.));
        if pull {
            panel = panel.child(Input::new(&self.query).w_full().disabled(blocked));
        } else {
            panel = panel.child(self.commit_card(form, count, compact, active, cx));
        }
        let input = div()
            .flex_none()
            .relative()
            .overflow_hidden()
            .h(px(
                form.body_size.height() + if compact && !pull { 12. } else { 0. }
            ))
            .border_1()
            .border_color(line)
            .when(form.body.read(cx).focus_handle(cx).is_focused(w), |s| {
                let accent = self.settings_accent();
                s.border_color(accent).shadow(vec![BoxShadow {
                    color: accent.opacity(0.24).into(),
                    spread_radius: px(4.),
                    blur_radius: px(0.),
                    offset: Point::default(),
                    inset: true,
                }])
            })
            .rounded(px(8.))
            .bg(field)
            .child(
                Textarea::new(&form.body)
                    .appearance(false)
                    .bordered(false)
                    .disabled(blocked)
                    .w_full()
                    .h_full()
                    .mt(px(if compact { -3. } else { -5. }))
                    .text_size(px(if compact { 16. } else { 14. })),
            )
            .child(form.body_size.handle("resize-change-message", cx));
        panel = panel.child(
            col()
                .line_height(px(20.))
                .flex_none()
                .gap(px(4.))
                .child(div().font_weight(weight()).child(if pull {
                    "Description"
                } else {
                    "Commit message (optional)"
                }))
                .child(input),
        );
        if let Some(error) = &form.error {
            panel = panel.child(
                row()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .text_color(rgb(0xff5656))
                            .child(error.clone()),
                    )
                    .when(form.load_failed, |s| {
                        s.child(
                            row()
                                .id("retry-commit")
                                .when(active == Some(&Stop::Retry), |s| {
                                    s.shadow(self.inset_focus_ring(0.))
                                })
                                .border_1()
                                .border_color(self.edge())
                                .rounded(px(6.))
                                .px(px(8.))
                                .h(px(24.))
                                .cursor_pointer()
                                .child("Retry")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.retry_change();
                                    cx.notify();
                                })),
                        )
                    }),
            );
        }
        let action = |id: &'static str, label: &'static str, target: Stop| {
            let enabled = ready || target == Stop::Cancel;
            row()
                .id(id)
                .flex_none()
                .justify_center()
                .h(px(if compact { 32. } else { 28. }))
                .px(px(if target == Stop::Submit { 10. } else { 9. }))
                .rounded(px(8.))
                .font_weight(weight())
                .when(compact, |s| s.w_full().text_size(px(16.)))
                .when(enabled, |s| s.cursor_pointer())
                .when(target == Stop::Submit, |s| {
                    s.bg(self.settings_accent()).text_color(rgb(0xffffff))
                })
                .when(target != Stop::Submit, |s| {
                    s.border_1().border_color(line).bg(field)
                })
                .when(enabled, |s| s.hover(|s| s.opacity(0.88)))
                .when(!enabled, |s| s.opacity(0.64))
                .when(active == Some(&target), |s| {
                    s.shadow(self.inset_focus_ring(1.))
                })
                .child(label)
                .on_click(cx.listener(move |this, _, win, cx| {
                    cx.stop_propagation();
                    if enabled {
                        this.change_control(target.clone(), win, cx);
                    }
                }))
        };
        let generate = pull && self.query.read(cx).value().trim().is_empty();
        let mut footer = row()
            .flex_none()
            .justify_end()
            .when(compact, |s| s.flex_col_reverse())
            .gap(px(8.))
            .px(px(24.))
            .py(px(16.))
            .child(action(
                "abandon-change",
                if form.submitting.is_some() {
                    if self.state.cancel_git {
                        "Cancel operation"
                    } else {
                        "Close"
                    }
                } else {
                    "Cancel"
                },
                Stop::Cancel,
            ));
        if !generate && !form.feature {
            footer = footer.child(action(
                "feature-commit",
                if pull {
                    "Generate"
                } else {
                    "Commit on new branch"
                },
                Stop::Alternative,
            ));
        }
        footer = footer.child(action(
            "finish-change",
            if form.writing {
                "Generating…"
            } else if generate {
                "Generate"
            } else if pull {
                "Create pull request"
            } else if form.feature {
                "Commit on new branch"
            } else {
                "Commit"
            },
            Stop::Submit,
        ));
        let description = match form.after_commit {
            _ if pull => "Review the title and description before creating your pull request.",
            AfterCommit::Done => {
                "Review and confirm your commit. Leave the message blank to auto-generate one."
            }
            AfterCommit::Push => "Review your commit. You’ll confirm the push separately.",
            AfterCommit::PushPr if self.pr_setup_problem().is_some() => {
                "You can commit and confirm the push separately. This remote is unavailable for pull requests."
            }
            AfterCommit::PushPr => {
                "Review your commit. You’ll confirm the push and pull request separately."
            }
        };
        col()
            .id("change-dialog")
            .track_focus(&form.controls)
            .relative()
            .max_w_full()
            .max_h_full()
            .w(px(512.))
            .when(compact, |s| s.w_full().border_t_1())
            .when(!compact, |s| s.rounded(px(16.)).border_1())
            .bg(self.bg())
            .border_color(self.edge())
            .occlude()
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                col()
                    .gap(px(8.))
                    .px(px(24.))
                    .pt(px(24.))
                    .pb(px(if compact { 17. } else { 13. }))
                    .flex_none()
                    .child(
                        title(if pull {
                            "Create pull request"
                        } else {
                            "Commit changes"
                        })
                        .line_height(px(27.5))
                        .text_size(px(20.)),
                    )
                    .child(div().text_color(self.dim()).child(description)),
            )
            .child(self.dialog_panel(panel, &form.panel, active == Some(&Stop::Panel), compact))
            .child(footer)
            .child(
                self.tool("x", Act::Dismiss, cx)
                    .when(active == Some(&Stop::Close), |s| {
                        s.shadow(self.inset_focus_ring(0.))
                    })
                    .absolute()
                    .top(px(10.))
                    .right(px(10.)),
            )
    }
}
