use super::*;

#[derive(Default)]
pub(super) struct GitPreview {
    source: Option<(Option<String>, bool)>,
    pending: Option<u64>,
    pub(super) summary: Option<BranchSummary>,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum GitCommand {
    Commit,
    CommitPush,
    CommitPushPr,
    Publish,
    Push,
    PushPr,
    Pull,
    Pulling,
    CreatePr,
    Detached,
    UpToDate,
    Diverged,
}

impl GitCommand {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Commit | Self::Detached | Self::UpToDate => "Commit",
            Self::CommitPush => "Commit & push",
            Self::CommitPushPr => "Commit, push & PR",
            Self::Publish => "Publish repository",
            Self::Push => "Push",
            Self::PushPr => "Push & create PR",
            Self::Pull => "Pull",
            Self::Pulling => "Pulling latest changes...",
            Self::CreatePr => "Create PR",
            Self::Diverged => "Sync ref",
        }
    }

    pub(super) fn icon(self) -> &'static str {
        match self {
            Self::Commit | Self::Detached | Self::UpToDate => "git-commit-horizontal",
            Self::Publish | Self::Push | Self::CommitPush => "cloud-upload",
            Self::Pull | Self::Pulling => "cloud-download",
            Self::CreatePr | Self::PushPr | Self::CommitPushPr => "github",
            Self::Diverged => "info",
        }
    }
}

impl Workspace {
    pub(super) fn quiet_git_thread(&self) -> bool {
        self.current().is_some_and(|thread| {
            thread.unsent
                || (!thread.running
                    && thread.has_completed_run == Some(false)
                    && self.messages.iter().all(|m| m.imported))
        })
    }

    pub(in crate::ui) fn git_succeeded(&mut self, label: String, cx: &mut Context<Self>) {
        if self.details_open() && self.detail_enabled("gitActions") {
            self.panel_state.details.git_success = Some((label.clone(), std::time::Instant::now()));
            if self.quiet_git_thread() {
                self.toast = Some(label);
            }
        } else {
            self.toast = Some(label);
        }
        cx.notify();
    }

    fn detail_base(&self) -> Option<&str> {
        if self.review_repository.is_some() {
            return None;
        }
        self.panel_state.diff.remembered_base.as_deref()
    }

    // The preview is only needed while the card is visible. A fresh Status
    // invalidates it, as does changing the comparison or whitespace setting.
    pub(in crate::ui::panels) fn update_git_preview(&mut self, new_status: bool) {
        if new_status {
            let git = &mut self.panel_state.details.git;
            git.source = None;
            git.pending = None;
            git.summary = None;
            if self
                .panel_state
                .details
                .git_refresh
                .is_none_or(|(_, pending)| pending.is_none())
            {
                self.panel_state.details.git_refresh = Some((std::time::Instant::now(), None));
            }
        }
        let Some(thread) = self.current() else { return };
        if self.status.branch.is_empty()
            || thread.unsent && thread.project.is_none()
            || !self.detail_enabled("changes") && !self.detail_enabled("gitActions")
        {
            return;
        }
        let ignore_space = self.state.options.ignore_whitespace;
        let base = self.detail_base();
        // Opening the card always requests Status. Wait for that reply
        // before reading the new checkout or deciding to include new files.
        if !new_status
            && self
                .panel_state
                .details
                .git
                .source
                .as_ref()
                .is_none_or(|(b, i)| b.as_deref() == base && *i == ignore_space)
        {
            return;
        }
        let base = base.map(str::to_owned);
        let action = WorkspaceAction::BranchSummary {
            base: base.clone(),
            ignore_space,
            untracked: self.status.changes.iter().any(|c| c.status == "??"),
        };
        let pending = self.client.send(Request::Workspace(thread.id, action)).ok();
        let git = &mut self.panel_state.details.git;
        git.source = Some((base, ignore_space));
        git.pending = pending;
        git.summary = None;
        if self.status.github.is_some()
            && self.project_sources.root.is_none()
            && self.offer_github()
        {
            self.request(Request::ProjectSources);
        }
    }

    // A commit, branch switch or edit in an external terminal should change
    // the visible actions while the user stays on the same thread.
    pub(in crate::ui) fn refresh_visible_git(&mut self, window: &Window, cx: &mut Context<Self>) {
        let notice = &mut self.panel_state.details.git_success;
        if notice
            .as_ref()
            .is_some_and(|(_, at)| at.elapsed().as_secs() >= 10)
        {
            *notice = None;
            cx.notify();
        }
        let Some(id) = self.selected else { return };
        if !self.details_open()
            || self.status.branch.is_empty()
            || self.disconnected
            || !window.is_visible()
            || !window.is_window_active()
            || self.menu.is_some()
            || self.settings.is_some()
            || self.panel_maximized()
            || self.review_repository.is_some()
            || self.panel_state.details.menu.is_some()
            || !["branch", "changes", "gitActions"]
                .iter()
                .any(|name| self.detail_enabled(name))
        {
            return;
        }
        let interval = match self.preference("background-activity", "Balanced") {
            "Battery saver" => 20,
            "Performance" => 3,
            _ => 5,
        };
        let poll = &mut self.panel_state.details.git_refresh;
        if poll.is_some_and(|(started, pending)| {
            pending.is_some() || started.elapsed().as_secs() < interval
        }) {
            return;
        }
        let serial = self
            .client
            .send(Request::Workspace(id, WorkspaceAction::Status))
            .ok();
        *poll = Some((std::time::Instant::now(), serial));
    }

    pub(in crate::ui) fn detail_git_reply(
        &mut self,
        serial: Option<u64>,
        event: &api::Event,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some((_, pending)) = &mut self.panel_state.details.git_refresh
            && serial.is_some()
            && *pending == serial
        {
            *pending = None;
            return match event {
                api::Event::Workspace(id, WorkspaceResult::Status(status)) => {
                    Some(*id) != self.selected || self.menu.is_some() || status == &self.status
                }
                _ => true,
            };
        }
        if let Some(id) = serial.and_then(|n| self.panel_state.detail_pulls.remove(&n)) {
            // Only this card's pull should complete inline. A command palette
            // pull still uses the output panel, even when the card is visible.
            if self.selected == Some(id) {
                self.workspace(WorkspaceAction::Status);
                if let api::Event::Workspace(_, WorkspaceResult::Output(_, text)) = event {
                    self.toast = Some(if text.trim() == "Already up to date." {
                        "Already up to date".into()
                    } else {
                        "Pulled latest changes.".into()
                    });
                }
                cx.notify();
            }
            return matches!(event, api::Event::Workspace(_, WorkspaceResult::Output(..)));
        }
        let preview = &mut self.panel_state.details.git;
        if serial.is_none() || serial != preview.pending {
            return false;
        }
        preview.pending = None;
        if let api::Event::Workspace(_, WorkspaceResult::BranchSummary(Some(summary))) = event
            && summary.branch == self.status.branch
        {
            preview.summary = Some(summary.clone());
            cx.notify();
        }
        true
    }

    pub(super) fn open_git_preview(&mut self, cx: &mut Context<Self>) {
        if !self.panel_state.inline {
            self.panel_state.details = Default::default();
        } else {
            self.panel_state.details.menu = None;
            self.panel_state.details.visibility = None;
        }
        self.panel_state.popup = None;
        self.cancel_file_open();
        if self.terminal_in_panel() {
            self.leave_side_terminal();
        }
        if let Some(t) = self.current() {
            self.panel_state.set_owner((t.id, t.cwd.clone()));
        }
        let reopening = self.panel.is_none();
        self.panel_state.restore_surface_focus = reopening;
        self.panel_state.request_focus = true;
        self.panel_state.surface_cursor = None;
        self.panel = Some(Panel::Diff);
        self.cancel_restored_diff();
        self.review_repository = None;
        self.follow_turn = false;
        self.shown_turn = None;
        let action = self
            .panel_state
            .diff
            .remembered_base
            .clone()
            .map_or(WorkspaceAction::Diff(None), |branch| {
                WorkspaceAction::Compare(branch, false)
            });
        self.workspace(action);
        cx.notify();
    }

    fn pulling(&self) -> bool {
        self.panel_state
            .detail_pulls
            .values()
            .any(|&id| self.selected == Some(id))
    }

    fn has_open_pr(&self) -> bool {
        self.open_branch_pull().is_some()
    }

    // The quick action follows branch state. Whether we can actually open a
    // pull request on that remote is checked again before any write.
    fn suggest_pr(&self) -> bool {
        self.status.github.is_some()
            && self.offer_github()
            && !self.status.default_branch
            && !self.has_open_pr()
    }

    pub(in crate::ui) fn pr_setup_problem(&self) -> Option<&'static str> {
        if self.status.github.is_none() {
            Some(
                "This repository has no GitHub remote. Add a GitHub remote before creating a pull request.",
            )
        } else if !self.offer_github() {
            Some("GitHub is turned off in Source control & issues.")
        } else if self.project_sources.github.is_none() && !self.project_sources.github_unknown {
            Some("Sign in to GitHub in Source control & issues before creating a pull request.")
        } else {
            None
        }
    }

    fn has_remote(&self) -> bool {
        // Servers predating has_remote still report origin and tracking refs.
        self.status.has_remote || self.status.has_origin || !self.status.upstream.is_empty()
    }

    pub(super) fn git_choices(&self) -> Vec<GitCommand> {
        use GitCommand::*;
        let mut choices = vec![Commit];
        if self.has_remote() {
            choices.push(Push);
            if !self.has_open_pr() {
                choices.push(CreatePr);
            }
        } else if self.offer_github() {
            choices.push(Publish);
        }
        choices
    }

    pub(super) fn quick_git(&self) -> GitCommand {
        use GitCommand::*;
        let s = &self.status;
        if self.pulling() {
            return Pulling;
        }
        if s.branch.starts_with("HEAD ") {
            return Detached;
        }
        if !s.changes.is_empty() {
            return if s.behind > 0 || s.push_target.is_none() {
                Commit
            } else if self.suggest_pr() {
                CommitPushPr
            } else {
                CommitPush
            };
        }
        if s.behind == 0
            && !s.head.is_empty()
            && self
                .open_branch_pull()
                .is_some_and(|p| p.head_ref_oid == s.head)
        {
            return UpToDate;
        }
        if !self.has_remote() && self.offer_github() {
            Publish
        } else if s.behind > 0 {
            if s.ahead > 0 { Diverged } else { Pull }
        } else if self.has_remote() && s.ahead > 0 {
            if self.suggest_pr() { PushPr } else { Push }
        } else if self.has_remote() && s.upstream.is_empty() && !self.has_open_pr() {
            Push
        } else if self.suggest_pr() && self.ahead_of_default() {
            CreatePr
        } else {
            UpToDate
        }
    }

    fn ahead_of_default(&self) -> bool {
        !self.status.default_branch
            && self
                .panel_state
                .details
                .git
                .summary
                .as_ref()
                .and_then(|summary| summary.ahead_of_default)
                .unwrap_or(self.status.ahead > 0)
    }

    pub(super) fn git_blocked(&self, command: GitCommand) -> Option<&'static str> {
        use GitCommand::*;
        use g3_server::transport::pairing::Scope;
        let s = &self.status;
        let detached = s.branch.starts_with("HEAD ");
        if self.pulling() {
            return Some("Git action in progress.");
        }
        if self.disconnected
            || self
                .state
                .client_scopes
                .as_ref()
                .is_some_and(|scopes| !scopes.contains(&Scope::Git))
        {
            return Some("This connection cannot change source control.");
        }
        match command {
            Detached => Some("Create and checkout a ref before pushing or opening a pull request."),
            UpToDate => Some("Branch is up to date. No action needed."),
            Diverged => Some("Branch has diverged from upstream. Rebase/merge first."),
            Commit | CommitPush | CommitPushPr if s.changes.is_empty() => {
                Some("Worktree is clean. Make changes before committing.")
            }
            Publish if detached => Some("Detached HEAD: check out a branch before publishing."),
            Push | PushPr | CommitPush | CommitPushPr if detached => {
                Some("Detached HEAD: check out a branch before pushing.")
            }
            Push | PushPr | CommitPush | CommitPushPr if s.behind > 0 => {
                Some("Branch is behind upstream. Pull/rebase before pushing.")
            }
            Push | PushPr | CommitPush | CommitPushPr if s.push_target.is_none() => {
                Some("Check the push remote before pushing.")
            }
            Push | PushPr if s.ahead == 0 => Some("No local commits to push."),
            CreatePr if detached => {
                Some("Detached HEAD: check out a branch before creating a pull request.")
            }
            CreatePr if !self.ahead_of_default() => Some("No local commits to include in a PR."),
            CreatePr if s.behind > 0 => {
                Some("Branch is behind upstream. Pull/rebase before creating a pull request.")
            }
            CreatePr | PushPr | CommitPushPr if !self.suggest_pr() => {
                Some("Create PR is currently unavailable.")
            }
            CreatePr if s.upstream.is_empty() || s.ahead > 0 => self.git_blocked(Push),
            _ => None,
        }
    }

    fn git_notice(&self) -> Option<&'static str> {
        let s = &self.status;
        if s.branch.starts_with("HEAD ") {
            Some(
                "Detached HEAD: create and check out a branch to enable push and pull request actions.",
            )
        } else if s.changes.is_empty() && s.behind > 0 && s.ahead == 0 {
            Some("Behind upstream. Pull/rebase first.")
        } else {
            None
        }
    }

    pub(super) fn git_menu_available(&self) -> bool {
        if self.pulling() {
            return false;
        }
        self.git_notice().is_some()
            || self
                .git_choices()
                .into_iter()
                .any(|cmd| self.git_blocked(cmd).is_none())
    }

    pub(super) fn run_git_control(
        &mut self,
        command: GitCommand,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use GitCommand::*;
        if self.git_blocked(command).is_some() {
            return;
        }
        self.panel_state.details.git_success = None;
        if matches!(command, CreatePr | PushPr)
            && let Some(reason) = self.pr_setup_problem()
        {
            self.panel_state.details.menu = None;
            self.hint = None;
            self.focus_composer(w, cx);
            self.git_action_failure(reason, cx);
            return;
        }
        // The PR dialog only opens after the user confirms a needed push.
        let command =
            if command == CreatePr && (self.status.ahead > 0 || self.status.upstream.is_empty()) {
                PushPr
            } else {
                command
            };
        let action = match command {
            Publish => return self.begin_publish(w, cx),
            Commit | CommitPush | CommitPushPr => Act::Menu(Menu::Field(Field::CommitChanges)),
            CreatePr => Act::Menu(Menu::Field(Field::Pr)),
            Push | PushPr => Act::Menu(Menu::ConfirmPush),
            Pull => {
                if let Some(id) = self.selected
                    && self.guard_document(id, w, cx)
                {
                    self.docs.remove(&id);
                    self.panel = None;
                    self.hint = None;
                    self.panel_state.details.menu = None;
                    match self
                        .client
                        .send(Request::Workspace(id, WorkspaceAction::Pull))
                    {
                        Ok(serial) => {
                            self.panel_state.detail_pulls.insert(serial, id);
                        }
                        Err(e) => self.toast = Some(e.to_string()),
                    }
                    cx.notify();
                }
                return;
            }
            Detached | UpToDate | Diverged | Pulling => return,
        };
        // Returning from a Git dialog should leave the floating card open.
        self.panel_state.details.menu = None;
        self.act(action, w, cx);
        self.panel_state.details.git_dialog = matches!(
            self.menu,
            Some(Menu::Field(Field::CommitChanges | Field::Pr) | Menu::ConfirmPush)
        );
        if matches!(command, CommitPush | CommitPushPr) {
            self.push_after_commit(command == CommitPushPr, w, cx);
        } else if command == PushPr {
            self.pr_after_push();
        }
    }

    pub(super) fn git_items(&self, compact: bool, cx: &Context<Self>) -> Vec<AnyElement> {
        let mut items: Vec<_> = self
            .git_choices()
            .into_iter()
            .enumerate()
            .map(|(i, cmd)| {
                let over = self.over();
                let label = if cmd == GitCommand::Publish {
                    "Publish repository..."
                } else {
                    cmd.label()
                };
                let item = row()
                    .id(("details-git-item", i))
                    .h(px(if compact { 32. } else { 28. }))
                    .px(px(6.))
                    .gap(px(6.))
                    .rounded(px(4.))
                    .child(icon(cmd.icon()).text_color(self.dim()))
                    .child(label);
                if let Some(reason) = self.git_blocked(cmd) {
                    self.with_hint(
                        item.cursor(CursorStyle::OperationNotAllowed).opacity(0.6),
                        format!("details-git-disabled-{i}"),
                        reason.into(),
                        false,
                        cx,
                    )
                } else {
                    item.cursor_pointer()
                        .hover(move |s| s.bg(over))
                        .when(self.panel_state.details.menu_row == Some(i), |s| s.bg(over))
                        .on_click(
                            cx.listener(move |this, _, w, cx| this.run_git_control(cmd, w, cx)),
                        )
                }
                .into_any_element()
            })
            .collect();
        if let Some(notice) = self.git_notice() {
            items.push(
                div()
                    .px(px(8.))
                    .py(px(6.))
                    .text_size(px(12.))
                    .line_height(px(16.))
                    .text_color(if self.state.options.light {
                        rgb(0xb45309)
                    } else {
                        rgb(0xffad00)
                    })
                    .child(notice)
                    .into_any_element(),
            );
        }
        items
    }
}
