use super::*;
use std::cell::Cell;
use std::time::{Duration, Instant};

thread_local! {
    static COMPOSER_MENU_SOURCE: Cell<Option<&'static str>> = const { Cell::new(None) };
}

fn composer_menu_source() -> Option<&'static str> {
    COMPOSER_MENU_SOURCE.with(Cell::get)
}

fn set_composer_menu_source(source: Option<&'static str>) {
    COMPOSER_MENU_SOURCE.with(|cell| cell.set(source));
}

fn composer_menu_command(menu: Menu) -> Option<&'static str> {
    match menu {
        Menu::Models => Some("composer.model"),
        Menu::Effort => Some("composer.effort"),
        Menu::Permissions => Some("composer.permissions"),
        Menu::Branches => Some("composer.branch"),
        Menu::DraftWorkspace | Menu::Git => Some("composer.workspace"),
        Menu::DraftHost => Some("composer.host"),
        _ => None,
    }
}

fn composer_on_edge(input: &TextareaState, top: bool) -> bool {
    let range = input.selected_range();
    if !range.is_empty() {
        return false;
    }
    let text = input.value();
    if text.is_empty() {
        return true;
    }
    let caret = range.start.min(text.len());
    if top {
        if text[..caret].contains('\n') {
            return false;
        }
        match (
            input.range_to_bounds(&(caret..caret)),
            input.range_to_bounds(&(0..0)),
        ) {
            (Some(caret_bounds), Some(start_bounds)) => {
                (caret_bounds.origin.y - start_bounds.origin.y).abs() < raw_px(1.)
            }
            (Some(_), None) => false,
            _ => true,
        }
    } else {
        if text[caret..].contains('\n') {
            return false;
        }
        let end = text.len();
        match (
            input.range_to_bounds(&(caret..caret)),
            input.range_to_bounds(&(end..end)),
        ) {
            (Some(caret_bounds), Some(end_bounds)) => {
                (caret_bounds.origin.y - end_bounds.origin.y).abs() < raw_px(1.)
            }
            (Some(_), None) => false,
            _ => true,
        }
    }
}

#[cfg(target_os = "linux")]
fn pick_linux_x11_files(start: &std::path::Path) -> anyhow::Result<Option<Vec<PathBuf>>> {
    let program = if std::path::Path::new("/usr/bin/zenity").is_file() {
        "/usr/bin/zenity"
    } else {
        "zenity"
    };
    let mut cmd = std::process::Command::new(program);
    cmd.args([
        "--file-selection",
        "--multiple",
        "--separator=\n",
        "--title=Attach",
        "--ok-label=Open",
    ]);
    if start.is_dir() {
        cmd.arg(format!("--filename={}/", start.display()));
    }
    let result = cmd
        .env_remove("G3_TOKEN")
        .env_remove("G3_READ_TOKEN")
        .env_remove("GH_TOKEN")
        .env_remove("GITHUB_TOKEN")
        .env("GDK_BACKEND", "x11")
        .env("GTK_USE_PORTAL", "0")
        .env("GDK_DEBUG", "no-portals")
        .output()?;
    if result.status.code() == Some(1) {
        return Ok(None);
    }
    anyhow::ensure!(result.status.success(), "Could not open the file picker");
    let stdout = String::from_utf8(result.stdout)?;
    let paths: Vec<PathBuf> = stdout
        .split('\n')
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .collect();
    Ok((!paths.is_empty()).then_some(paths))
}

pub(super) struct QuitPress {
    started: Instant,
    down: bool,
    hold: bool,
    hint: String,
    _timer: Task<()>,
}

impl QuitPress {
    pub(super) fn hint(&self) -> &str {
        &self.hint
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Field {
    Project,
    Create,
    Clone(bool),
    Schedule,
    Compare,
    CommitDiff,
    ProjectName(Id),
    Promote(Option<EntityId>, Id),
    Wake(Id),
    Import,
    Worktree,
    Commit,
    CommitChanges,
    Model,
    Ask(Id, Id),
    Comment(Id),
    Labels(Id),
    Attach,
    AttachFolder,
    Pr,
    LinkPull(Id),
}
#[derive(Clone, Copy, PartialEq)]
pub(super) enum ThreadSubmenu {
    Copy,
    Snooze,
    AutoSettle,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum HostConfirmation {
    Unpin,
    Archive,
    Delete,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Menu {
    HostThread(EntityId, Id),
    ConfirmHost(EntityId, Id, HostConfirmation),
    Group(GroupMenu),
    Folder(sidebar::Folder),
    Attachments,
    AddProject,
    ProjectHosts,
    Pull(Id, Id),
    FilterProjects,
    Themes,
    Appearance,
    PaletteThread(Id, ThreadSubmenu),
    Palette,
    Mcp,
    DeviceSetup,
    FindHere,
    ConfirmRewind(Id, Id),
    Projects,
    NewThread,
    Thread(Id),
    Title(Id),
    Header(Id),
    CopyThread(Id),
    Organize(Id),
    ThreadGroups(Id),
    SelectionGroups,
    Snooze(Id),
    AutoSettle(Id),
    Move(Id),
    Transfer(Id),
    ConfirmOrganize(Id, Section),
    ConfirmTerminal(Id),
    Models,
    Permissions,
    Effort,
    DraftWorkspace,
    DraftHost,
    Branches,
    Git,
    Files,
    Contents,
    Scripts,
    Field(Field),
    ConfirmDelete(Id),
    ConfirmSelection(sidebar::selection::Operation),
    ConfirmPush,
    ConfirmQuit { restart: bool },
    ConfirmInstallUpdate,
    ConfirmReload(Id),
    ConfirmScript(usize),
}
#[derive(Clone)]
pub(super) enum AfterSend {
    Models(Box<multiple_models::Choices>),
    Backup(String),
    // Stashing and scheduling store a draft without sending it now.
    Store,
    Stay,
    New,
    RepeatWorkspace {
        plan: Option<WorktreePlan>,
        checkout: Option<Id>,
    },
    Next(Option<EntityId>, Id),
}

#[derive(Clone)]
pub(super) enum Act {
    OnHost(EntityId, Box<Act>),
    PopOut(Id),
    BringBack(Id),
    Unavailable,
    Group(GroupAction),
    Sidebar,
    Home,
    Settle(Id, bool),
    UndoThread,
    DiscardDraft(Id),
    PinProject(Id),
    FocusArea(bool),
    OpenPull(String),
    Inbox(bool),
    Workflows,
    InboxBack,
    Theme(&'static str),
    Appearance(&'static str),
    CheckUpdates,
    UpdateAction,
    InstallUpdate,
    SetUnread(Id, bool),
    NavigateTurn(bool),
    RecentThread { backwards: bool, hold: bool },
    AdjustEffort(Option<Id>, Selection),
    ApplySelection(sidebar::selection::Operation),
    Rename(Id, bool),
    Triage,
    CopyTriage,
    MenuBack,
    Filter(Option<menus::ScopeProject>),
    ShowAllEnvironments,
    HostProjectSettings(EntityId, Id),
    Record(shortcuts::BindingId),
    Unassign(shortcuts::BindingId),
    ResetKey(shortcuts::BindingId),
    RevealLine(usize),
    DiffPage(usize),
    FindPage(usize),
    Comment(Option<usize>),
    AppendComment(String),
    Jump(PathBuf, usize),
    Complete(usize),
    Insert(String),
    Stash,
    Reply(Id, Option<Id>),
    Back,
    Forward,
    Settings(&'static str),
    ProjectSettings(Option<Id>),
    Setting(&'static str, &'static str),
    Welcome,
    ReviewProjects,
    Start,
    Menu(Menu),
    Close,
    Dismiss,
    New(Option<Id>),
    NewOnCheckout(Id, Id),
    ChangeHost(EntityId, Option<Id>),
    BalanceDraft(bool),
    HostProject(EntityId, Option<Id>),
    Retarget(EntityId, Option<Id>),
    HostAdd(EntityId),
    HostClone(EntityId),
    HostThread(EntityId, Id),
    HostMatch(EntityId, Box<MessageMatch>),
    HostOpen(EntityId),
    NewDefault,
    Fork(Id, Option<Id>),
    ShowSide(Id),
    SideControl(Id, Menu),
    Open(Id),
    OpenMatch(Box<MessageMatch>),
    Request(Request),
    RecoverFolder(Id),
    LeaveMissing(Id),
    Work(WorkspaceAction),
    Panel(Panel),
    HidePanel,
    MaximizePanel,
    NewSurface,
    Save,
    Terminal,
    NewTerminal,
    PickTerminal(Id),
    SplitTerminal(bool),
    CloseTerminal(Id),
    CloseTerminalTabs(Id),
    Script(usize),
    Send(bool),
    SendNext,
    Steer,
    Stop,
    Choose(Selection),
    ToggleLegacyModels,
    AddFile(PathBuf),
    Detach(Id, PathBuf),
    Browse(bool),
    TogglePublish,
    BrowseFolder,
    Copy(String),
    CopyPromptLink(String),
    OpenLink(String),
    CopyReference,
    Expand(Id),
    Minimize,
    Maximize,
    Quit,
    DiscardAndQuit { restart: bool },
    SaveAnswersAndQuit { restart: bool },
    Reload(Id),
    Review(Id),
    Fold(String),
    ToggleBoringSidebar,
    Submit,
    OpenFolder,
    TextSize(i8),
    UiScale(i8),
}
impl Workspace {
    pub(super) fn temporary_notice(&mut self, label: String, cx: &mut Context<Self>) {
        self.toast = Some(label.clone());
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(3))
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.toast.as_ref() == Some(&label) {
                    this.toast = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn act(&mut self, action: Act, window: &mut Window, cx: &mut Context<Self>) {
        use Act as A;
        if self.handle_popout_action(&action, window, cx) {
            return;
        }
        let mut action = action;
        if self.route_project_action(&mut action, window, cx) {
            return;
        }
        if !self.can_use_terminal()
            && matches!(
                action,
                A::NewTerminal | A::SplitTerminal(_) | A::CloseTerminal(_) | A::Script(_)
            )
        {
            self.temporary_notice("This connection cannot control terminals.".into(), cx);
            return;
        }
        if !self.can_operate_threads()
            && matches!(
                action,
                A::Send(_)
                    | A::Steer
                    | A::SendNext
                    | A::Stop
                    | A::Stash
                    | A::Request(Request::Answer(..))
                    | A::Request(Request::AnswerText(..))
            )
        {
            self.temporary_notice("This connection cannot change threads.".into(), cx);
            return;
        }
        if let Some(Menu::Transfer(id)) = self.menu {
            if self.transfer.sending() && !matches!(action, A::Quit) {
                return;
            }
            if matches!(action, A::Submit) {
                self.submit_transfer(id, window, cx);
                return;
            }
        }
        if self.current().is_some_and(Thread::conversation_locked)
            && matches!(
                action,
                A::Send(_)
                    | A::SendNext
                    | A::Steer
                    | A::Stash
                    | A::Insert(_)
                    | A::Reply(..)
                    | A::AppendComment(_)
                    | A::Terminal
                    | A::NewTerminal
            )
        {
            self.temporary_notice("This copy of the thread is read-only.".into(), cx);
            return;
        }
        if let Some(Menu::Move(id)) = self.menu {
            if self.move_thread.pending.is_some() && !matches!(action, A::Quit) {
                return;
            }
            if matches!(action, A::Submit) {
                self.submit_thread_move(id, window, cx);
                return;
            }
        }
        if self.guard_workflows(&action, cx) {
            return;
        }
        if matches!(
            action,
            A::Open(_)
                | A::New(_)
                | A::NewOnCheckout(..)
                | A::NewDefault
                | A::Menu(
                    Menu::Palette
                        | Menu::AddProject
                        | Menu::ProjectHosts
                        | Menu::Move(_)
                        | Menu::Transfer(_)
                )
                | A::Settings(_)
                | A::ProjectSettings(_)
                | A::Inbox(_)
                | A::Workflows
                | A::InboxBack
                | A::Home
        ) {
            self.sidebar_drawer = false;
        }
        self.hint = None;
        self.thread_hint = Default::default();
        if matches!(action, A::Filter(_) | A::Home | A::New(_) | A::NewDefault) {
            self.thread_selection.clear();
        }
        if self.settings.is_none() {
            self.area_focus.settings_row = None;
        }
        if matches!(action, A::TogglePublish) {
            self.toggle_publish(window, cx);
            return;
        }
        if self.menu == Some(Menu::FilterProjects)
            && let A::Filter(Some(project)) = action
            && window.modifiers().shift
        {
            self.toggle_project_scope(project.key, window, cx);
            return;
        }
        if matches!(action, A::Browse(true)) && self.menu == Some(Menu::Field(Field::Project)) {
            self.pick_project_path(window, cx);
            return;
        }
        if matches!(action, A::ToggleLegacyModels) {
            self.toggle_legacy_models(window, cx);
            return;
        }
        let opens_settings = matches!(action, A::Settings(page) if page != "Create theme")
            || matches!(action, A::Setting(..) | A::ProjectSettings(_));
        if self.finding_thread() {
            self.highlight = None;
            self.find = if opens_settings {
                self.suspended_find(cx)
            } else {
                Default::default()
            };
        } else if self.menu.is_some()
            && !opens_settings
            && !matches!(action, A::Dismiss | A::Menu(_) | A::MenuBack)
        {
            // A different command ends the search. Don't resurrect it on a later Settings close.
            self.find = Default::default();
        }
        let previous = self.menu.take();
        if matches!(previous, Some(Menu::Field(Field::Ask(..)))) {
            self.query.update(cx, |q, cx| {
                q.set_value("", window, cx);
                q.set_masked(false, window, cx);
            });
        }
        if previous == Some(Menu::Group(GroupMenu::Edit)) {
            self.finish_group_editor();
        }
        if opens_settings && self.settings.is_none() {
            let provider_link = matches!(action, A::Settings("Providers"))
                && previous.is_none()
                && self.area_focus.rest_model.is_focused(window);
            if provider_link {
                self.preferences
                    .select_setup_provider(self.composer_selection().provider.clone());
            }
            // Keep the underlying tab stop across Settings page changes.
            // Menus manage their own return targets and can unmount here.
            self.area_focus.settings_return = window.focused(cx).filter(|origin| {
                previous.is_none()
                    && (provider_link || window.last_input_was_keyboard())
                    && origin != &self.focus
            });
        }
        let pick = (previous == Some(Menu::Palette))
            .then(|| {
                let (host, id) = match &action {
                    A::Open(id) => (None, *id),
                    A::OpenMatch(hit) => (None, hit.thread),
                    A::HostThread(host, id) => (Some(*host), *id),
                    A::HostMatch(host, hit) => (Some(*host), hit.thread),
                    _ => return None,
                };
                let value = self.query.read(cx).value();
                (!value.trim().is_empty() && (host.is_some() || self.selected != Some(id)))
                    .then_some((host, id, value))
            })
            .flatten();
        let detail_git = previous.is_some() && self.take_detail_git_dialog();
        if previous.is_none() && matches!(action, A::Menu(_)) && self.current().is_none() {
            self.area_focus.home_return = window.focused(cx);
        }
        if matches!(previous, Some(Menu::Files | Menu::Contents)) {
            self.search = Default::default();
        }
        let side = self.model_picker.side.take().filter(|_| previous.is_some());
        if let (Some(menu), Act::Menu(next)) = (previous, &action) {
            if matches!(menu, Menu::Projects | Menu::FilterProjects)
                && matches!(next, Menu::AddProject | Menu::ProjectHosts)
            {
                self.back_menu.clear();
                self.project_sources.source_filter.clear();
            } else {
                // A submenu can search the full palette, including another submenu.
                // Save the query with its level so Back can unwind that route.
                let filter = if matches!(
                    menu,
                    Menu::Palette | Menu::PaletteThread(..) | Menu::ProjectHosts
                ) {
                    self.query.read(cx).value().to_string()
                } else {
                    if menu == Menu::AddProject
                        && matches!(
                            *next,
                            Menu::Field(Field::Create | Field::Clone(_) | Field::Project)
                        )
                    {
                        self.project_sources.source_filter =
                            self.query.read(cx).value().to_string();
                    }
                    String::new()
                };
                self.back_menu.push((menu, filter));
            }
        } else if !matches!(action, Act::MenuBack) {
            self.back_menu.clear();
            self.project_sources.source_filter.clear();
        }
        if matches!(
            previous,
            Some(Menu::Pull(..) | Menu::Field(Field::LinkPull(_)))
        ) && matches!(self.panel, Some(Panel::Linked | Panel::Launcher))
        {
            self.panel_state.request_focus = true;
        } else if let Some(Menu::ConfirmTerminal(id)) = previous {
            if self
                .panel_state
                .terminal_close
                .as_ref()
                .is_some_and(|close| close.token == id)
            {
                if !matches!(action, A::CloseTerminalTabs(_)) {
                    self.finish_terminal_tabs(id, false, window, cx);
                }
            } else if self.console.is_some() {
                self.focus.focus(window, cx);
            }
        } else if detail_git && matches!(action, A::Dismiss) && window.last_input_was_keyboard() {
            self.area_focus.details.focus(window, cx);
        } else if matches!(previous, Some(Menu::Palette | Menu::Files | Menu::Contents))
            && (matches!(
                action,
                A::Jump(..)
                    | A::Work(WorkspaceAction::Read(_))
                    | A::Menu(Menu::Files | Menu::Contents | Menu::Palette)
            ) || (matches!(action, A::Dismiss)
                && (self.inbox.is_some() || self.workflows.is_some() || self.settings.is_some())))
            && let Some(origin) = self
                .area_focus
                .palette_return
                .take()
                .filter(|h| h.is_rendered(window))
        {
            origin.focus(window, cx);
        } else if matches!(previous, Some(Menu::Thread(_) | Menu::HostThread(..)))
            && matches!(action, A::Dismiss | A::Copy(_))
            && self.thread_search.active(cx)
            && (self.sidebar || self.sidebar_drawer)
        {
            self.thread_search
                .input
                .update(cx, |input, cx| input.focus(window, cx));
        } else if let Some(Menu::HostThread(host, id) | Menu::ConfirmHost(host, id, _)) = previous
            && matches!(action, A::Dismiss | A::Copy(_))
            && window.last_input_was_keyboard()
        {
            self.focus_sidebar_thread(Some(host), id, window, cx);
        } else if (matches!(previous, Some(Menu::Thread(_)))
            && matches!(
                action,
                A::Dismiss
                    | A::Copy(_)
                    | A::Settle(_, false)
                    | A::Request(Request::Edit(
                        _,
                        Edit::Unpin | Edit::Organize(Section::Active, _) | Edit::NeverSettle(_)
                    ))
            )
            || matches!(
                previous,
                Some(Menu::ConfirmSelection(_) | Menu::Field(Field::Wake(_)))
            ) && matches!(action, A::Dismiss)
                && window.last_input_was_keyboard())
            && let Some((host, id)) = self.thread_selection.menu_row
        {
            self.focus_sidebar_thread(host, id, window, cx);
        } else if let Some(Menu::ConfirmDelete(id) | Menu::ConfirmOrganize(id, _)) = previous
            && matches!(action, A::Dismiss)
            && self.sidebar
            && window.last_input_was_keyboard()
            && self
                .state
                .threads
                .iter()
                .any(|t| t.id == id && !t.side_chat && !t.unsent && t.section != Section::Archived)
        {
            let handle = cx.focus_handle();
            handle.focus(window, cx);
            self.area_focus.settings_row = Some((id, handle));
        } else if let Some(Menu::Snooze(id) | Menu::Field(Field::Wake(id))) = previous
            && matches!(action, A::Dismiss)
            && window.last_input_was_keyboard()
            && let Some(origin) = self
                .custom_snooze
                .origin
                .as_ref()
                .filter(|o| o.thread == id)
        {
            origin.clock.focus(window, cx);
            self.restore_clock_hint(window, cx);
        } else if previous == Some(Menu::Models)
            && let Some(button) = self.scheduled_model_button()
        {
            button.focus(window, cx);
        } else if matches!(action, A::Dismiss)
            && let (Some(id), Some(menu)) = (side, previous)
            && let Some(button) = self.side_menu_trigger(id, menu)
        {
            button.focus(window, cx);
        } else if matches!(previous, Some(Menu::Models | Menu::Permissions))
            && side.is_none()
            && self.model_picker.resting
            && window.viewport_size().width < px(640.)
        {
            if previous == Some(Menu::Permissions) {
                self.area_focus.rest_permission.focus(window, cx);
            } else {
                self.area_focus.rest_model.focus(window, cx);
            }
        } else if previous.is_some()
            && matches!(action, A::Dismiss)
            && self.current().is_none()
            && let Some(focus) = self.area_focus.home_return.take()
        {
            // Resizing can hide the sidebar that opened Add project.
            // Restore focus to the same action in the empty workspace.
            if !focus.is_rendered(window) && self.area_focus.conversation.is_rendered(window) {
                self.area_focus.conversation.focus(window, cx);
            } else {
                focus.focus(window, cx);
            }
        } else if previous.is_some() && !side.is_some_and(|id| self.focus_side(id, window, cx)) {
            self.focus_composer(window, cx);
        }
        self.toast = None;
        self.project_sources.notice = None;
        self.recording = None;
        set_composer_menu_source(match &action {
            A::Menu(menu) | A::SideControl(_, menu) => composer_menu_command(*menu),
            _ => None,
        });
        if matches!(action, A::Dismiss) {
            self.thread_selection.dismiss();
        }
        if matches!(
            action,
            A::Open(_)
                | A::OpenMatch(_)
                | A::New(_)
                | A::NewDefault
                | A::NewOnCheckout(..)
                | A::Home
                | A::Back
                | A::Forward
                | A::Settings(_)
                | A::Inbox(_)
                | A::Workflows
        ) {
            self.cancel_pending_host_switch(cx);
        }
        match action {
            A::ToggleLegacyModels | A::TogglePublish => {
                unreachable!("handled before dismissing the picker")
            }
            A::MenuBack => {
                if let Some((menu, filter)) = self.back_menu.pop() {
                    self.open_menu(menu, side, filter, window, cx);
                }
            }
            A::OpenPull(url) => {
                if LinkedPull::reference(&url, None).is_ok()
                    && !self.open_pr_link(&url, window, cx)
                    && let Err(err) = open::that_detached(url)
                {
                    self.toast = Some(err.to_string());
                }
            }
            A::Panel(Panel::Linked) if !self.has_links() => {}
            A::Theme(name) => self.apply_theme(name),
            A::CheckUpdates => self.check_updates(cx),
            A::UpdateAction => self.apply_app_update(window, cx),
            A::InstallUpdate => self.install_app_update(window, cx),
            A::Appearance(mode) => {
                self.apply_setting("scheme", mode, window, cx);
                if !matches!(previous, Some(Menu::Palette | Menu::Appearance)) {
                    self.temporary_notice(format!("Appearance: {mode}"), cx);
                }
            }
            A::Triage => self.start_triage(window, cx),
            A::CopyTriage => {
                cx.write_to_clipboard(ClipboardItem::new_string("g3code triage".into()));
                self.temporary_notice("Command copied".into(), cx);
            }
            A::ApplySelection(operation) => self.apply_thread_selection(operation, window, cx),
            A::Group(action) => self.group_action(action, window, cx),
            A::SetUnread(id, unread) => self.set_unread(id, unread),
            A::NavigateTurn(next) => self.navigate_turn(next, window, cx),
            A::RecentThread { backwards, hold } => {
                self.open_recent_threads(backwards, hold, window, cx)
            }
            A::AdjustEffort(owner, choice) => self.apply_selection(owner, choice),
            A::Record(id) => {
                self.recording = Some(id);
                self.preferences.keys.refocused = Some(id);
                self.preferences.keys.restore_focus(id, window, cx);
            }
            A::Unassign(id) => self.remove_binding(id, false),
            A::ResetKey(id) => self.remove_binding(id, true),
            A::Comment(line) => {
                if let Some(id) = self.selected
                    && let Some(context) = self.review_context(id, line, cx)
                {
                    self.review_line = Some(context);
                    self.show_menu(Menu::Field(Field::Comment(id)), window, cx);
                }
            }
            A::AppendComment(comment) => {
                let draft = self.composer.read(cx).value();
                let separator = if draft.is_empty() { "" } else { "\n\n" };
                self.replace_draft(format!("{draft}{separator}{comment}"), window, cx);
            }
            A::FindPage(offset) => {
                self.find_offset = offset;
                self.cursor = usize::from(offset > 0);
                self.menu = Some(Menu::FindHere);
                self.query.update(cx, |q, cx| q.focus(window, cx));
            }
            A::DiffPage(page) => {
                self.diff_page = page;
                self.diff_scroll.scroll_to_top_of_item(0);
            }
            A::RevealLine(line) => {
                self.highlight_line = Some(line);
                self.diff_page = line / panels::PAGE_LINES;
                self.diff_scroll
                    .scroll_to_top_of_item(line % panels::PAGE_LINES + 1);
            }
            A::Unavailable => {}
            A::OnHost(host, action) => self.background_thread_action(host, *action, window, cx),
            A::PopOut(id) => self.pop_out(id, window, cx),
            A::BringBack(id) => self.popouts.bring_back(id, cx),
            A::Rename(id, header) => {
                if let Some(t) = self.state.threads.iter().find(|t| t.id == id && !t.unsent) {
                    let label = t.title.clone();
                    self.rename_host = None;
                    self.renaming = Some((id, header));
                    self.rename_input.update(cx, |input, cx| {
                        input.set_value(label, window, cx);
                        input.focus(window, cx);
                        input.select_all(window, cx);
                    });
                }
            }
            A::Dismiss if previous.is_some() => self.resume_find(window, cx),
            A::Dismiss => {}
            A::Insert(text) => self.replace_draft(text, window, cx),
            A::Complete(i) => self.complete(i, window, cx),
            A::Stash => self.stash(window, cx),
            A::Reply(id, target) => self.set_reply(id, target, window, cx),
            A::Close => {
                let origin = self.area_focus.settings_return.take();
                self.settings = None;
                if self.welcome {
                    self.return_to_welcome(window, cx);
                } else if let Some((id, handle)) = &self.area_focus.settings_row
                    && self.sidebar
                    && self
                        .state
                        .threads
                        .iter()
                        .any(|t| t.id == *id && !t.unsent && t.section != Section::Archived)
                {
                    handle.focus(window, cx);
                } else if let Some(origin) = origin.filter(|handle| handle.is_rendered(window)) {
                    origin.focus(window, cx);
                } else {
                    self.focus_composer(window, cx);
                }
                self.resume_find(window, cx);
            }
            A::Jump(path, line) => {
                if self
                    .selected
                    .is_some_and(|id| self.jump_in_open_document(id, &path, line, window, cx))
                {
                    self.jump = None;
                } else {
                    self.jump = Some(path.clone());
                    self.jump_line = line;
                    self.workspace(WorkspaceAction::Read(path));
                }
            }
            A::ShowAllEnvironments => self.show_all_environments(cx),
            A::Filter(filter) => {
                self.project_filter = filter.map(|p| p.key).into_iter().collect();
                self.save_project_filter();
                if self.sidebar_drawer {
                    self.focus.focus(window, cx);
                }
            }
            A::Workflows => {
                self.navigation.clear_forward();
                self.open_workflows(window, cx);
            }
            A::Inbox(pulls) => {
                self.navigation.clear_forward();
                self.settings = None;
                self.leave_workflows();
                self.open_inbox(pulls, window, cx);
            }
            A::InboxBack => {
                if self.in_workflow_transcript() {
                    self.close_workflow_transcript(window, cx);
                    cx.notify();
                    return;
                }
                self.leave_workflows();
                self.inbox = None;
                self.focus_composer(window, cx);
            }
            A::Sidebar if window.viewport_size().width < px(768.) => {
                self.sidebar_drawer = !self.sidebar_drawer;
                if self.sidebar_drawer {
                    self.focus.focus(window, cx);
                } else {
                    self.focus_composer(window, cx);
                }
            }
            A::Sidebar => self.sidebar = !self.sidebar,
            A::Home => {
                self.settings = None;
                if let Some(project) = self.home_project() {
                    self.new_thread(Some(project), window, cx);
                } else {
                    self.open_home(true, window, cx);
                }
            }
            A::UndoThread => self.undo_thread_action(window, cx),
            A::DiscardDraft(id) => self.discard_draft(id, window, cx),
            A::PinProject(id) => {
                let host = match previous {
                    Some(Menu::Folder(folder)) => folder.host,
                    _ => None,
                };
                self.toggle_picker_pin(host, id, cx)
            }
            A::FocusArea(forward) => self.focus_area(forward, window, cx),
            A::Settle(id, true) => {
                let leave = !matches!(previous, Some(Menu::Title(_) | Menu::Header(_)));
                if !leave || self.guard_document(id, window, cx) {
                    self.organize_thread(id, Section::Settled, None, leave);
                }
            }
            A::Request(Request::Edit(id, edit @ (Edit::Unpin | Edit::Place { .. }))) => {
                self.submit_organization(id, edit, false)
            }
            A::Request(Request::Edit(id, Edit::Organize(section, wake))) => {
                let from_header = matches!(previous, Some(Menu::Title(_) | Menu::Header(_)));
                let leave = self.selected == Some(id)
                    && (section == Section::Archived
                        || (section == Section::Snoozed && !from_header));
                if !leave || self.guard_document(id, window, cx) {
                    self.organize_thread(id, section, wake, leave);
                }
            }
            A::Settle(id, false) => {
                self.request(Request::Edit(id, Edit::Organize(Section::Active, None)))
            }
            A::Setting(page, key) => {
                self.navigate_settings(page, key, window, cx);
                if let Some(Menu::Field(Field::Wake(thread))) = previous {
                    self.area_focus.settings_row = Some((thread, cx.focus_handle()));
                }
            }
            A::HostProjectSettings(host, id) => {
                self.switch_host(host, Some(A::ProjectSettings(Some(id))), window, cx)
            }
            A::ProjectSettings(id) => {
                if let Some(Menu::Folder(sidebar::Folder {
                    host: Some(host), ..
                })) = previous
                {
                    self.switch_host(host, Some(A::ProjectSettings(id)), window, cx);
                    return;
                }
                self.open_project_settings(id, window, cx);
                if let Some(Menu::Thread(thread)) = previous {
                    self.area_focus.settings_row = Some((thread, cx.focus_handle()));
                }
            }
            A::Settings("Create theme") => {
                if self.theme_editor_open() {
                    self.dismiss_theme_layer(window, cx);
                } else {
                    self.new_theme(window, cx);
                }
            }
            A::Settings(page) => {
                self.preferences.start_page(page, self.settings.is_none());
                if page == "About" {
                    self.refresh_cli_command(cx);
                }
                if page == "Usage" {
                    self.open_usage(cx);
                }
                self.settings = Some(page);
                self.focus.focus(window, cx);
            }
            A::ReviewProjects => self.review_projects(window, cx),
            A::Welcome => {
                self.settings = None;
                self.welcome = true;
                if !self.client.remote {
                    self.refresh_cli_command(cx);
                }
                self.focus.focus(window, cx);
            }
            A::Start => {
                self.welcome = false;
                // Reopening setup from a saved chat must not replace that
                // chat's model or permissions with the new-thread defaults.
                if self.current().is_none_or(|t| {
                    self.clean_draft(t, cx)
                        && !self.model_history.has_model_seed(t)
                        && self.model_history.draft_permission(t.id).is_none()
                }) {
                    self.selection = self.state.options.selection.clone();
                }
                if !self.state.options.onboarded && self.state.threads.is_empty() {
                    settings::seed_settle_defaults(&mut self.state.options.preferences);
                }
                self.state.options.onboarded = true;
                self.save_settings();
                if self.current().is_none() && self.state.projects.is_empty() {
                    self.area_focus.conversation.focus(window, cx);
                }
            }
            A::Menu(menu @ Menu::Field(Field::Model | Field::Attach | Field::AttachFolder)) => {
                self.composer_menu(menu, side, window, cx)
            }
            A::Menu(Menu::DraftWorkspace) if self.has_multiple_models() => {
                self.toast = Some("Each model starts in its own worktree.".into());
                set_composer_menu_source(None);
            }
            A::Menu(Menu::Branches | Menu::DraftWorkspace)
                if self.current().is_none_or(|t| t.project.is_none())
                    || self.status.branch.is_empty() =>
            {
                set_composer_menu_source(None);
            }
            A::Menu(menu) => self.show_menu(menu, window, cx),
            A::New(project)
                if previous == Some(Menu::Projects)
                    && self.current().is_some_and(|t| t.project == project) => {}
            A::New(project) => {
                self.settings = None;
                self.start_project_draft(self.host_id, project, window, cx);
            }
            A::BalanceDraft(automatic) => self.set_draft_routing(automatic, window, cx),
            A::HostOpen(id) => self.switch_host(id, None, window, cx),
            A::HostProject(id, p)
                if previous == Some(Menu::Projects) && self.current().is_some_and(|t| t.unsent) =>
            {
                self.switch_host(id, Some(A::Retarget(id, p)), window, cx)
            }
            A::ChangeHost(id, _)
            | A::Retarget(id, _)
            | A::HostThread(id, _)
            | A::HostMatch(id, _)
            | A::HostClone(id) => self.switch_host(id, Some(action), window, cx),
            A::HostAdd(_) => unreachable!("handled before leaving the host chooser"),
            A::HostProject(id, project) => self.start_project_draft(id, project, window, cx),
            A::NewOnCheckout(project, source) => self.new_thread_in(Some(project), Some(source)),
            A::SideControl(id, menu) => {
                if self.panel == Some(Panel::Side(id)) && self.side_selection(id).is_some() {
                    self.composer_menu(menu, Some(id), window, cx);
                }
            }
            A::ShowSide(id) => self.show_side_chat(id, window, cx),
            A::Fork(source, through) => {
                let id = Id::new_v4();
                self.pending = Some(id);
                self.request(Request::Fork(source, id, through));
            }
            A::NewDefault => {
                let mods = window.modifiers();
                let projects = self.scope_project_ids();
                if mods.shift && !mods.control && !mods.platform {
                    self.start_project_draft(
                        self.host_id,
                        self.current()
                            .map(|t| t.project)
                            .unwrap_or_else(|| projects.first().copied().filter(|p| !p.is_nil())),
                        window,
                        cx,
                    );
                } else if let [key] = self.project_filter.as_slice()
                    && let Some(target) = self
                        .visible_scope_projects(cx)
                        .into_iter()
                        .find(|p| p.key == *key)
                {
                    let project = (!target.id.is_nil()).then_some(target.id);
                    self.start_project_draft(
                        target.host.unwrap_or(self.host_id),
                        project,
                        window,
                        cx,
                    );
                } else if !self.other_hosts(cx).is_empty() {
                    self.show_menu(Menu::NewThread, window, cx);
                } else if projects.is_empty() {
                    if self.selected.is_some() {
                        self.new_thread(None, window, cx);
                    } else {
                        self.show_menu(Menu::NewThread, window, cx);
                    }
                } else if let [id] = projects.as_slice() {
                    self.new_thread((!id.is_nil()).then_some(*id), window, cx);
                } else {
                    self.show_menu(Menu::NewThread, window, cx);
                }
            }
            A::OpenMatch(hit) => {
                self.settings = None;
                let target = hit.thread;
                self.open_message_match(hit.thread, hit.message, hit.query, window, cx);
                if self.selected == Some(target)
                    && let Some(saved) = self.model_history.draft_permission(target)
                {
                    self.selection.permission = saved.permission.clone();
                }
                if self.finding_thread() && self.selected == Some(target) {
                    self.query.update(cx, |field, cx| {
                        field.focus(window, cx);
                        field.select_all(window, cx);
                    });
                }
            }
            A::Open(id) => {
                self.settings = None;
                self.select(id, true, window, cx);
                if self.selected == Some(id)
                    && let Some(saved) = self.model_history.draft_permission(id)
                {
                    self.selection.permission = saved.permission.clone();
                }
            }
            A::Back | A::Forward => {
                let back = matches!(action, A::Back);
                if self.navigate_reader(back, window, cx) {
                    return;
                }
                if self.inbox.is_some() || self.workflows.is_some() {
                    if back {
                        self.act(Act::InboxBack, window, cx);
                        return;
                    }
                    if !self.navigation.has_forward() {
                        return;
                    }
                    self.leave_workflows();
                    self.inbox = None;
                }
                self.navigate_history(back, window, cx);
            }
            A::Request(req @ (Request::Task(_, TaskAction::Create(..)) | Request::Stash(..))) => {
                if let Request::Task(id, TaskAction::Create(_, prompt))
                | Request::Stash(id, prompt) = &req
                {
                    if self.waiting_for_rewind(*id, cx)
                        || self.submissions.values().any(|s| s.0 == *id)
                    {
                        return;
                    }
                    self.save_draft_for(*id);
                    let submitted_id = *id;
                    let stashing = matches!(req, Request::Stash(..));
                    let data = (
                        *id,
                        prompt.text.clone(),
                        prompt.files.clone(),
                        AfterSend::Store,
                    );
                    match self.client.send(req) {
                        Ok(serial) => {
                            if stashing {
                                self.pulse_stash(submitted_id, cx);
                            }
                            self.submissions.insert(serial, data);
                            self.clear_submitted(submitted_id, window, cx);
                        }
                        Err(e) => self.toast = Some(e.to_string()),
                    }
                }
            }
            A::Request(Request::Edit(id, edit @ (Edit::Delete | Edit::Move(_)))) => {
                if self.guard_document(id, window, cx) {
                    self.request(Request::Edit(id, edit));
                }
            }
            A::Request(
                req @ Request::Edit(id, Edit::Rewind(key) | Edit::RewindWithFiles { key, .. }),
            ) => self.rewind_thread(id, key, req, cx),
            A::Request(req @ Request::Edit(id, Edit::PlanWorktree(None))) => {
                if let Some(plan) = self
                    .current()
                    .filter(|t| t.id == id)
                    .and_then(|t| t.planned_worktree.clone())
                {
                    self.parked_worktrees.insert(id, plan);
                }
                self.request(req);
            }
            A::Request(req @ Request::Edit(id, Edit::PlanWorktree(Some(_))))
                if self.current().is_some_and(|t| {
                    t.id == id
                        && self
                            .state
                            .projects
                            .iter()
                            .any(|p| Some(p.id) == t.project && p.path != t.cwd)
                }) =>
            {
                if self.guard_document(id, window, cx) {
                    self.request(req);
                }
            }
            A::RecoverFolder(id) => self.choose_replacement_folder(id, window, cx),
            A::LeaveMissing(id) => self.leave_missing_workspace(id, window, cx),
            A::Request(req) => self.request(req),
            A::Work(WorkspaceAction::Worktree(request))
                if self.has_multiple_models() && previous == Some(Menu::Field(Field::Worktree)) =>
            {
                self.send_message(AfterSend::Stay, false, Some(request), window, cx);
            }
            A::Work(
                job @ (WorkspaceAction::Switch(_)
                | WorkspaceAction::SwitchRemote(_)
                | WorkspaceAction::UseCheckout(_)
                | WorkspaceAction::UsePreviousCheckout(_)
                | WorkspaceAction::Branch(_)
                | WorkspaceAction::Pull
                | WorkspaceAction::Worktree(_)),
            ) => {
                if let Some(id) = self.selected
                    && self.guard_document(id, window, cx)
                {
                    self.docs.remove(&id);
                    self.panel = None;
                    self.workspace(job);
                }
            }
            A::Work(WorkspaceAction::Files(query)) => {
                self.workspace(WorkspaceAction::Files(query));
                self.retry_missing_file();
            }
            A::Work(WorkspaceAction::Push) if previous == Some(Menu::ConfirmPush) => {
                self.confirm_push()
            }
            A::Work(job) => self.workspace(job),
            A::Panel(panel) => {
                self.open_panel(panel);
                if panel == Panel::Details {
                    self.restore_detail_stop(window, cx);
                }
            }
            A::MaximizePanel => self.toggle_panel_maximized(),
            A::NewSurface => self.toggle_surface_launcher(),
            A::HidePanel => self.hide_panel(window, cx),
            A::Save => self.save_file(cx),
            A::Terminal => self.toggle_terminal(false, window, cx),
            A::NewTerminal => self.toggle_terminal(true, window, cx),
            A::SplitTerminal(vertical) => self.split_terminal(vertical, window, cx),
            A::PickTerminal(id) => {
                self.console = Some(id);
                self.focus.focus(window, cx);
            }
            A::CloseTerminalTabs(token) => self.finish_terminal_tabs(token, true, window, cx),
            A::CloseTerminal(id) if self.pref_on("confirm-terminal", true) => {
                self.show_menu(Menu::ConfirmTerminal(id), window, cx)
            }
            A::CloseTerminal(id) => {
                if let Some(t) = self.selected {
                    self.request(Request::Terminal(t, id, TerminalAction::Close));
                }
            }
            A::Script(i) => {
                if let Some((_, cmd)) = self.scripts.get(i).cloned() {
                    let previous = self.console;
                    self.open_terminal(true, self.stop_action_on_settle(i), window, cx);
                    if self.console == previous {
                        return;
                    }
                    // Shells configured with ignorespace omit this history entry.
                    self.write_terminal(format!(" {cmd}\r").into_bytes());
                    self.action_preview(i, window, cx);
                }
            }
            A::Send(background) => self.send_message(
                if background && let Some(t) = self.current().filter(|t| t.unsent) {
                    // Capture the starting ref before worktree setup replaces the draft.
                    let checkout = (t.has_checkout_selection()
                        && t.planned_worktree.is_none()
                        && self
                            .state
                            .projects
                            .iter()
                            .any(|p| Some(p.id) == t.project && p.path != t.cwd))
                    .then_some(t.id);
                    AfterSend::RepeatWorkspace {
                        plan: t.planned_worktree.clone(),
                        checkout,
                    }
                } else if background {
                    AfterSend::New
                } else {
                    AfterSend::Stay
                },
                false,
                None,
                window,
                cx,
            ),
            A::SendNext => {
                let next = self
                    .next_sidebar_thread(cx)
                    .map_or(AfterSend::New, |(host, id)| AfterSend::Next(host, id));
                self.send_message(next, false, None, window, cx);
            }
            A::Steer => self.send_message(AfterSend::Stay, true, None, window, cx),
            A::Stop => {
                if let Some(id) = self.selected {
                    self.request(Request::Interrupt(id));
                }
            }
            A::Choose(sel) => self.apply_selection(side, sel),
            A::AddFile(path) => {
                if let Some(id) = side.or(self.selected) {
                    self.add_file(self.queue_owner(id), path, cx);
                }
            }
            A::Detach(id, path) => self.detach_file(id, path, window, cx),
            A::Browse(project) if self.client.remote && (project || !self.can_upload_files()) => {
                self.composer_menu(
                    Menu::Field(if project {
                        Field::Project
                    } else {
                        Field::Attach
                    }),
                    side,
                    window,
                    cx,
                )
            }
            A::BrowseFolder if self.client.remote => {
                self.composer_menu(Menu::Field(Field::AttachFolder), side, window, cx)
            }
            A::Browse(_) | A::BrowseFolder => {
                let project = matches!(action, A::Browse(true));
                let folder = matches!(action, A::BrowseFolder);
                let selected = side
                    .or(self.selected)
                    .map(|id| self.answer_for(id).unwrap_or_else(|| self.queue_owner(id)));
                #[cfg(target_os = "linux")]
                let native = {
                    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
                    let parent = match HasWindowHandle::window_handle(window).map(|h| h.as_raw()) {
                        Ok(RawWindowHandle::Xcb(h)) => h.window.get(),
                        Ok(RawWindowHandle::Xlib(h)) => h.window as u32,
                        _ => 0,
                    };
                    let start = self
                        .current()
                        .filter(|_| !self.client.remote)
                        .map(|t| t.cwd.clone())
                        .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
                        .unwrap_or_default();
                    if project || folder {
                        Some(cx.background_executor().spawn(async move {
                            crate::gtk_folder::select(parent, &start)
                                .map(|picked| picked.map(|path| vec![path]))
                        }))
                    } else if parent != 0 {
                        Some(
                            cx.background_executor()
                                .spawn(async move { pick_linux_x11_files(&start) }),
                        )
                    } else {
                        None
                    }
                };
                cx.spawn_in(window, async move |weak, cx| {
                    #[cfg(target_os = "linux")]
                    if let Some(task) = native
                        && let Ok(picked) = task.await
                    {
                        let _ = weak.update_in(cx, |this, window, cx| {
                            if let Some(paths) = picked {
                                if project {
                                    for path in paths {
                                        this.request(Request::AddProject(path));
                                    }
                                } else if let Some(id) = selected {
                                    this.attach_desktop_files(id, paths, window, cx);
                                }
                            }
                            cx.notify();
                        });
                        return;
                    }
                    let Ok(paths) = weak.update(cx, |_, cx| {
                        cx.prompt_for_paths(PathPromptOptions {
                            files: !project && !folder,
                            directories: project || folder,
                            multiple: !project && !folder,
                            prompt: Some(if project { "Add project" } else { "Attach" }.into()),
                        })
                    }) else {
                        return;
                    };
                    let result = paths.await;
                    let _ = weak.update_in(cx, |this, window, cx| {
                        match result {
                            Ok(Ok(Some(paths))) => {
                                if project {
                                    for path in paths {
                                        this.request(Request::AddProject(path));
                                    }
                                } else if let Some(id) = selected {
                                    this.attach_desktop_files(id, paths, window, cx);
                                }
                            }
                            Ok(Ok(None)) => {}
                            _ if project
                                || (side.is_none()
                                    && selected
                                        == this.selected.map(|id| this.queue_owner(id)))
                                || side.is_some_and(|id| this.panel == Some(Panel::Side(id))) =>
                            {
                                let field = if project {
                                    Field::Project
                                } else if folder {
                                    Field::AttachFolder
                                } else {
                                    Field::Attach
                                };
                                this.composer_menu(Menu::Field(field), side, window, cx);
                                this.toast =
                                    Some("File picker unavailable. Enter a path instead.".into())
                            }
                            _ => this.toast = Some("File picker unavailable.".into()),
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
            A::OpenLink(url) => self.open_shared_link(&url, window, cx),
            A::CopyPromptLink(url) => cx.write_to_clipboard(ClipboardItem::new_string(url)),
            A::Copy(text) => {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                if !matches!(
                    previous,
                    Some(
                        Menu::Thread(_)
                            | Menu::Header(_)
                            | Menu::Palette
                            | Menu::Title(_)
                            | Menu::CopyThread(_)
                            | Menu::PaletteThread(..)
                    )
                ) {
                    self.toast = Some("Copied".into());
                }
            }
            A::CopyReference => {
                if let Some(target) = self.active_reference() {
                    cx.write_to_clipboard(ClipboardItem::new_string(target.value));
                }
            }
            A::Expand(id) => {
                if !self.expanded.remove(&id) {
                    self.expanded.insert(id);
                }
            }
            A::Minimize => window.minimize_window(),
            A::Maximize => window.zoom_window(),
            A::Quit => {
                if self.can_close(window, cx) {
                    window.remove_window();
                }
            }
            A::SaveAnswersAndQuit { restart } => {
                if self.save_answer_edits(window, cx) {
                    // File edits need their own explicit discard confirmation.
                    if self.unfinished_diff(cx)
                        || self.docs.values().any(|d| d.dirty(cx) || d.reviewing(cx))
                    {
                        self.show_menu(Menu::ConfirmQuit { restart }, window, cx);
                    } else if self.desktop_ready_to_close(window, cx) {
                        let ready = self.flush_and_close(cx);
                        self.finish_quit(ready, restart, window, cx);
                    }
                }
            }
            A::DiscardAndQuit { restart } => {
                // Disconnected hosts offer local recovery instead of discard.
                if (!self.disconnected || self.save_answer_edits(window, cx))
                    && self.desktop_ready_to_close(window, cx)
                {
                    let ready = self.flush_and_close(cx);
                    self.finish_quit(ready, restart, window, cx);
                }
            }
            A::Reload(id) => {
                if let Some(doc) = self.docs.get(&id)
                    && doc.saving.is_none()
                {
                    let path = doc.path.clone();
                    self.docs.remove(&id);
                    self.panel = Some(Panel::Files);
                    self.request_file(id, path, false);
                }
            }
            A::Review(id) => {
                self.select(id, true, window, cx);
                if self.selected == Some(id)
                    && let Some(saved) = self.model_history.draft_permission(id)
                {
                    self.selection.permission = saved.permission.clone();
                }
                self.settings = None;
                self.panel = Some(Panel::Document);
            }
            A::ToggleBoringSidebar => {
                let value = if self.state.options.group_by_project {
                    "false"
                } else {
                    "true"
                };
                self.apply_setting("group", value, window, cx);
            }
            A::Fold(name)
                if matches!(name.as_str(), "Pinned" | "Working" | "Snoozed" | "Settled") =>
            {
                let key = format!("sidebar-expanded.{name}");
                let expanded = self.pref_on(&key, name == "Pinned");
                self.state
                    .options
                    .preferences
                    .insert(key, (!expanded).to_string());
                self.save_sidebar_preferences();
            }
            A::Fold(name) => {
                if !self.folded.remove(&name) {
                    self.folded.insert(name);
                }
            }
            A::TextSize(delta) => {
                let size = self.state.options.font_size;
                self.state.options.font_size = (if size == 0 { 14 } else { size })
                    .saturating_add_signed(delta)
                    .clamp(11, 22);
                self.save_settings();
            }
            A::UiScale(delta) => {
                self.adjust_ui_scale(delta, window, cx);
            }
            A::OpenFolder if self.client.remote => {
                self.toast = Some("Remote workspace. Use the server’s file panel.".into())
            }
            A::OpenFolder => self.open_in_preferred_editor(window, cx),
            A::Submit => {}
        }
        if let Some((host, id, query)) = pick {
            match host {
                Some(host) if settings::Desktop::foreground(cx).entity_id() == host => {
                    settings::Desktop::foreground(cx).update(cx, |owner, _| {
                        if owner.selected == Some(id) {
                            owner.thread_search.usage.record(id, Some(&query));
                        }
                    });
                }
                None if self.selected == Some(id) => {
                    self.thread_search.usage.record(id, Some(&query))
                }
                _ => {}
            }
        }
        cx.notify();
    }
    // Choosing a model in a side chat must never change the parent's permissions or defaults.
    pub(super) fn apply_selection(&mut self, side: Option<Id>, selection: Selection) {
        if let Some(id) = side {
            if self.panel == Some(Panel::Side(id)) && self.side_selection(id).is_some() {
                self.side_choices.insert(id, selection);
            }
        } else if !self.choose_queued(&selection) {
            if let Some(id) = self.selected {
                if !multiple_models::same_model(&self.selection, &selection) {
                    self.multiple_models.remove(&id);
                } else if let Some(models) = self.multiple_models.get_mut(&id) {
                    models.update(&selection);
                }
            }
            if self.selection.permission != selection.permission
                && let Some(id) = self.selected
            {
                self.model_history
                    .remember_permission(id, &selection.permission, true);
                if let Some(t) = self
                    .state
                    .threads
                    .iter_mut()
                    .find(|t| t.id == id && !t.unsent)
                {
                    t.selection.permission = selection.permission.clone();
                }
            }
            if self.selection.plan != selection.plan
                && let Some(id) = self.selected
                && let Some(t) = self.state.threads.iter_mut().find(|t| t.id == id)
            {
                t.selection.plan = selection.plan;
            }
            self.remember_model(&selection);
            self.selection = selection;
        }
    }

    pub(super) fn save_settings(&mut self) {
        if self
            .state
            .client_scopes
            .as_ref()
            .is_some_and(|s| !s.contains(&g3_server::transport::pairing::Scope::Settings))
        {
            return;
        }
        self.request(Request::Settings(self.server_settings()));
    }
    pub(super) fn focus_composer(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.composer_scroll_collapsed.set(None);
        if self.selected.is_some_and(|id| !self.popouts.contains(id))
            && !self.current().is_some_and(Thread::conversation_locked)
            && self.settings.is_none()
            && self.inbox.is_none()
            && self.workflows.is_none()
        {
            let input = self
                .selected
                .and_then(|id| self.answer_for(id))
                .and_then(|q| self.answer_drafts.get(&q))
                .map(|draft| &draft.input)
                .unwrap_or_else(|| self.queue_input());
            input.update(cx, |s, cx| s.focus(window, cx));
        } else {
            self.focus.focus(window, cx);
        }
    }
    pub(super) fn waiting_for_rewind(&mut self, id: Id, cx: &mut Context<Self>) -> bool {
        if self.rewinding.values().any(|&thread| thread == id) {
            self.toast = Some("Please wait for the conversation to rewind.".into());
            cx.notify();
            true
        } else {
            false
        }
    }

    fn rewind_thread(&mut self, id: Id, key: Id, req: Request, cx: &mut Context<Self>) {
        if self.selected != Some(id) || self.waiting_for_rewind(id, cx) {
            return;
        }
        if self.submissions.values().any(|s| s.0 == id) {
            self.still_sending(cx);
            return;
        }
        let rollback = matches!(
            req,
            Request::Edit(
                _,
                Edit::RewindWithFiles {
                    rollback_files: true,
                    ..
                }
            )
        );
        let Some(thread) = self.state.threads.iter().find(|t| t.id == id).cloned() else {
            return;
        };
        if self
            .state
            .threads
            .iter()
            .any(|t| t.is_running_delegation(id))
        {
            self.toast = Some("Wait for the delegated agents to finish or stop them first.".into());
            return;
        }
        if thread.has_live_provider() || !thread.queue.is_empty() {
            self.toast = Some("Finish the current turn and queue first.".into());
            return;
        }
        let Some(target) = self
            .messages
            .iter()
            .find(|m| m.id == key && matches!(m.role, api::Role::User))
        else {
            self.toast = Some("Prompt no longer exists.".into());
            return;
        };
        if rollback {
            if !self.state.isolated_for_restore(&thread) {
                self.toast = Some(
                    "Restoring files requires an isolated worktree. Rewind messages only to keep other conversations’ changes.".into(),
                );
                return;
            }
            if !thread
                .rollback_turns(&self.messages, key)
                .is_some_and(|turns| thread.rollback_matches_branch(&turns, &self.status.branch))
            {
                self.toast = Some(
                    "No complete file snapshot is available for this prompt and all later turns. Rewind messages only instead."
                        .into(),
                );
                return;
            }
        }
        let existing_files = self.attachments.get(&id).cloned().unwrap_or_default();
        if existing_files.len() + target.files.len() > 100 {
            self.toast = Some("Attach up to 100 files per prompt.".into());
            return;
        }
        let existing_body = self.composer.read(cx).value().to_string();
        let has_reply = self.replies.contains_key(&id);
        let has_local_draft = !existing_body.is_empty() || has_reply || !existing_files.is_empty();
        let has_server_draft = !thread.draft.is_empty() || !thread.draft_files.is_empty();
        let rewound_has_text = {
            let body = ReplyTo::split(&target.text).map_or(target.text.as_str(), |(_, body)| body);
            !body.is_empty()
        };
        if has_local_draft || has_server_draft || self.drafts.contains_key(&id) {
            self.draft_generation += 1;
            if let Err(e) = self
                .client
                .send(Request::Edit(id, Edit::Compose(String::new(), Vec::new())))
            {
                self.toast = Some(e.to_string());
                return;
            }
            if !existing_body.is_empty() || has_reply {
                // `Event::Rewound` joins the rewound prompt and the pending draft with
                // `merge_prompts` (a single `\n`). Prefix an extra `\n` when both sides
                // have body text so the merged draft separates them with `\n\n`.
                let tail = if !existing_body.is_empty() && rewound_has_text {
                    format!("\n{existing_body}")
                } else {
                    existing_body.clone()
                };
                let text = self.reply_prompt(id, &tail);
                self.drafts.insert(id, LocalDraft { text, saving: None });
            } else {
                self.drafts.remove(&id);
            }
        } else {
            self.save_draft();
        }
        match self.client.send(req) {
            Ok(serial) => {
                self.rewinding.insert(serial, id);
            }
            Err(e) => {
                if !existing_body.is_empty() || has_reply {
                    let text = self.reply_prompt(id, &existing_body);
                    self.drafts.insert(id, LocalDraft { text, saving: None });
                }
                self.toast = Some(e.to_string());
            }
        }
    }
    fn clear_submitted(&mut self, id: Id, window: &mut Window, cx: &mut Context<Self>) {
        self.replies.remove(&id);
        self.attachments.remove(&id);
        if self.selected == Some(id) {
            self.replace_draft(String::new(), window, cx);
        } else {
            self.restore_side_input(id, String::new(), window, cx);
            self.drafts.insert(
                id,
                LocalDraft {
                    text: String::new(),
                    saving: None,
                },
            );
            self.draft_generation += 1;
        }
    }
    fn send_message(
        &mut self,
        mut background: AfterSend,
        steer: bool,
        manual: Option<WorktreeRequest>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_operate_threads() {
            self.temporary_notice("This connection cannot change threads.".into(), cx);
            return;
        }
        let Some(id) = self.selected else {
            return;
        };
        if self.popouts.contains(id)
            || self.has_pending_host_switch(cx)
            || self.waiting_for_attachments(self.queue_owner(id), cx)
        {
            return;
        }
        if self.queue.editing(id).is_some() {
            self.save_queue_edit(id, false, window, cx);
            return;
        }
        if self.status.missing && !self.status.restore_worktree {
            return;
        }
        if self.waiting_for_rewind(id, cx) {
            return;
        }
        let text = self.composer.read(cx).value().to_string();
        if !self.has_multiple_models()
            && !self
                .current()
                .is_some_and(|thread| self.has_composer_model(thread, &self.selection))
        {
            self.preferences.provider = Some(self.selection.provider.clone());
            self.act(Act::Settings("Providers"), window, cx);
            return;
        }
        let files = self.attachments.get(&id).cloned().unwrap_or_default();
        if text.trim().is_empty() && files.is_empty() {
            return;
        }
        if self.submissions.values().any(|pending| pending.0 == id) {
            self.still_sending(cx);
            return;
        }
        // Completing a slash command only edits the draft. Handle local commands
        // here, on explicit submission, without forwarding them to the provider.
        let trimmed = text.trim();
        let (cmd, arg) = trimmed
            .split_once(char::is_whitespace)
            .unwrap_or((trimmed, ""));
        if trimmed.eq_ignore_ascii_case("/plan")
            || trimmed.eq_ignore_ascii_case("/default")
            || trimmed.eq_ignore_ascii_case("/usage-limits")
        {
            if !files.is_empty()
                || self.replies.contains_key(&id)
                || self.questions.contains_key(&id)
            {
                self.toast =
                    Some("Use this command in a separate message without attachments.".into());
                cx.notify();
                return;
            }
            self.clear_submitted(id, window, cx);
            if trimmed.eq_ignore_ascii_case("/usage-limits") {
                self.act(Act::Settings("Usage"), window, cx);
            } else {
                let plan = trimmed.eq_ignore_ascii_case("/plan");
                self.apply_selection(
                    None,
                    Selection {
                        plan,
                        ..self.selection.clone()
                    },
                );
                cx.notify();
            }
            return;
        }
        if matches!(cmd, "/side" | "/btw") || trimmed == "/clear" {
            if !files.is_empty()
                || self.replies.contains_key(&id)
                || self.questions.contains_key(&id)
            {
                self.toast =
                    Some("Use this command in a separate message without attachments.".into());
                return;
            }
            self.save_draft();
            let serial = if cmd == "/clear" {
                if self
                    .current()
                    .is_none_or(|t| t.unsent || t.has_live_provider() || !t.queue.is_empty())
                {
                    self.toast = Some("Finish the current conversation and queue first.".into());
                    return;
                }
                match self.client.send(Request::Edit(id, Edit::ClearSession)) {
                    Ok(n) => Some(n),
                    Err(e) => {
                        self.toast = Some(e.to_string());
                        None
                    }
                }
            } else {
                self.start_side_draft(id, arg.trim().to_owned())
            };
            if let Some(serial) = serial {
                self.submissions
                    .insert(serial, (id, text, files, AfterSend::Store));
                self.clear_submitted(id, window, cx);
            }
            cx.notify();
            return;
        }
        if !self.routing_ready(id, cx) {
            return;
        }
        let files = match self.prepare_image_attachments(files) {
            Ok(files) => files,
            Err(error) => {
                self.toast = Some(error);
                cx.notify();
                return;
            }
        };
        let text = self.reply_prompt(id, &text);
        let command =
            ProviderCommand::for_driver(self.driver_for(&self.selection.provider), &text, &files);
        if matches!(command, Some(ProviderCommand::Feedback(_)))
            && self
                .current()
                .is_none_or(|t| !t.sessions.contains_key(&self.selection.provider))
        {
            self.toast = Some(
                "Start a Codex thread first. Send a message before you submit feedback.".into(),
            );
            cx.notify();
            return;
        }
        let steer = steer && command.is_none_or(ProviderCommand::during_turn);
        let can_steer = files.is_empty()
            && self.readable_threads(id, cx).is_empty()
            && !self.replies.contains_key(&id)
            && api::side_links(&text).next().is_none()
            && api::reviews(&text).next().is_none()
            && !self.questions.contains_key(&id)
            && self.current().is_some_and(|thread| {
                thread.running
                    && self.driver_for(&thread.selection.provider) == "Codex"
                    && thread.selection == self.selection
            });
        let request = if let Some(submitted) = self.multiple_models.get(&id).cloned() {
            let Some(request) =
                self.prepare_model_batch(&submitted, &text, &files, manual, window, cx)
            else {
                return;
            };
            background = AfterSend::Models(Box::new(submitted));
            request
        } else if steer && can_steer {
            let Some(turn) = self.current().and_then(|thread| thread.active_turn) else {
                return;
            };
            Request::Steer(id, turn, text.clone())
        } else {
            let prompt = api::Prompt {
                readable_threads: self.readable_threads(id, cx),
                agent_origin: false,
                id: Id::new_v4(),
                text: text.clone(),
                files: files.clone(),
                selection: self.selection.clone(),
            };
            if command.is_none()
                && steer
                && let Some(q) = self.questions.get(&id).filter(|q| q.can_redirect())
            {
                Request::Redirect(id, q.id, prompt)
            } else if self.current().is_some_and(|t| t.planned_worktree.is_some()) {
                if !self.guard_document(id, window, cx) {
                    return;
                }
                let request = match self.prepare_draft_worktree(cx) {
                    Ok(request) => request,
                    Err(reason) => {
                        self.show_menu(Menu::Field(Field::Worktree), window, cx);
                        self.toast = Some(reason);
                        return;
                    }
                };
                Request::SubmitInWorktree(id, Box::new(request), prompt)
            } else {
                Request::SubmitDraft(id, prompt)
            }
        };
        self.save_draft();
        let worktree = if let Request::SubmitInWorktree(_, _, prompt) = &request {
            Some(chat::Setup {
                prompt: prompt.id,
                started: std::time::Instant::now(),
                title: prompt.preview_title(),
                stage: 0,
                labels: Default::default(),
                details: false,
                info: Default::default(),
            })
        } else {
            None
        };
        let pending = self.pending_follow_up(&request);
        match self.client.send(request) {
            Ok(serial) => {
                if let Some(pending) = pending {
                    self.show_pending_follow_up(serial, pending);
                }
                if let Some(worktree) = worktree {
                    self.setting_up.insert(id, worktree);
                }
                self.submissions
                    .insert(serial, (id, text, files, background));
                if self.has_multiple_models() {
                    self.toast = Some("Preparing a worktree for each model…".into());
                }
                self.clear_submitted(id, window, cx);
            }
            Err(error) => self.toast = Some(error.to_string()),
        }
    }
    pub(super) fn cancel_quit_hint(&mut self) {
        self.quit_key = None;
    }

    pub(super) fn release_quit_key(&mut self, cx: &mut Context<Self>) {
        const HOLD_LINGER: Duration = Duration::from_millis(1500);
        let Some(press) = &mut self.quit_key else {
            return;
        };
        if !press.down {
            return;
        }
        press.down = false;
        if press.hold {
            let started = press.started;
            press._timer = cx.spawn(async move |weak, cx| {
                cx.background_executor().timer(HOLD_LINGER).await;
                let _ = weak.update(cx, |this, cx| {
                    if this.quit_key.as_ref().is_some_and(|p| p.started == started) {
                        this.cancel_quit_hint();
                        cx.notify();
                    }
                });
            });
        }
    }

    fn quit_shortcut(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        const DOUBLE_PRESS: Duration = Duration::from_millis(500);
        const HOLD: Duration = Duration::from_millis(1200);
        if self.quit_key.as_ref().is_some_and(|p| p.down) {
            return; // Key repeat is not a second press.
        }
        let mode = self.quit_shortcut_mode();
        if mode == "Direct"
            || self
                .quit_key
                .as_ref()
                .is_some_and(|p| p.started.elapsed() <= DOUBLE_PRESS)
        {
            self.cancel_quit_hint();
            self.act(Act::Quit, window, cx);
            return;
        }
        let hold = mode == "Hold";
        let started = Instant::now();
        let key = shortcuts::label("Mod+Q");
        let hint = if hold {
            format!("Hold {key} to quit, or press twice")
        } else {
            format!("Press {key} again to quit")
        };
        let timer = cx.spawn_in(window, async move |weak, cx| {
            cx.background_executor()
                .timer(if hold { HOLD } else { DOUBLE_PRESS })
                .await;
            let _ = weak.update_in(cx, |this, window, cx| {
                let Some(press) = this.quit_key.as_ref().filter(|p| p.started == started) else {
                    return;
                };
                let quit = hold && press.down && window.is_window_active();
                this.cancel_quit_hint();
                if quit {
                    this.act(Act::Quit, window, cx);
                }
                cx.notify();
            });
        });
        self.quit_key = Some(QuitPress {
            started,
            down: true,
            hold,
            hint,
            _timer: timer,
        });
        cx.notify();
    }

    /// Read-only fast-path check for unmodified character typing in the focused
    /// main composer so `intercept_keystrokes` does not call `Entity::update`
    /// (`note_update`) on `Workspace` for every typed character.
    pub(in crate::ui) fn can_skip_key_intercept(
        &self,
        e: &KeystrokeEvent,
        window: &Window,
        cx: &App,
    ) -> bool {
        let k = &e.keystroke;
        let mods = &k.modifiers;
        if mods.platform || mods.control || mods.alt || mods.function {
            return false;
        }
        let key = k.key.as_str();
        let plain_char = k.key_char.is_some()
            && !matches!(
                key,
                "enter" | "escape" | "tab" | "up" | "down" | "left" | "right" | "backspace"
            );
        let non_empty_backspace = key == "backspace"
            && !self.composer_text_state.is_empty
            && self
                .selected
                .is_some_and(|id| !self.replies.contains_key(&id));
        if !(plain_char || non_empty_backspace) {
            return false;
        }
        if !self.composer_focus.is_focused(window) {
            return false;
        }
        if self.client.chooser
            || self.welcome
            || self.menu.is_some()
            || self.settings.is_some()
            || self.inbox.is_some()
            || self.workflows.is_some()
            || self.recording.is_some()
            || self.renaming.is_some()
            || self.completion.is_some()
            || self.removing_image.is_some()
            || self.attachment_transfers.previewing()
            || self.review_preview.is_some()
            || self.skill_preview.is_some()
            || self.model_preview.is_some()
            || self.html_expanded.is_some()
            || self.media.is_some()
            || self.quit_key.is_some()
            || self.closing.is_some()
            || self.edit_menu.is_some()
            || self.branch_copy.is_some()
            || self.pull_preview.is_some()
            || self.pr_checkout.is_some()
            || self.push_review.is_some()
            || self.stash_drawer.held.is_some()
            || self.stash_drawer.open.is_some()
            || self.thread_undo.claimed()
            || self.recall != 0
            || self.resources.popup_open()
            || self.terminal_state.popup_open()
            || self.panel_popup_open()
            || self.github_prompt.visible()
            || self.preferences.dialog_visible()
            || self.settings_action_open()
            || self.default_ref_warning().is_some()
            || self.selected.is_some_and(|id| {
                self.questions.contains_key(&id) || self.queue.editing(id).is_some()
            })
        {
            return false;
        }
        if self.state.options.shortcut_rules.is_empty() && self.state.options.keybindings.is_empty()
        {
            return true;
        }
        self.bound_command(&shortcuts::chord(k), window, cx)
            .is_none()
    }

    pub(super) fn terminal_focused(&self, window: &Window) -> bool {
        self.console.is_some()
            && self.focus.is_focused(window)
            && self.settings.is_none()
            && self.menu.is_none()
            && self.inbox.is_none()
            && self.workflows.is_none()
            && !self.welcome
    }

    fn handle_composer_menu_shortcut(
        &mut self,
        k: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(menu) = self.menu else {
            return false;
        };
        if self.settings.is_some()
            || self.welcome
            || self.model_picker.setting.is_some()
            || !matches!(
                menu,
                Menu::Models
                    | Menu::Permissions
                    | Menu::Branches
                    | Menu::DraftWorkspace
                    | Menu::Git
                    | Menu::DraftHost
            )
        {
            return false;
        }
        let Some(cmd) = self.bound_command(&shortcuts::chord(k), window, cx) else {
            return false;
        };
        if !matches!(
            cmd,
            "composer.model"
                | "composer.effort"
                | "composer.permissions"
                | "composer.branch"
                | "composer.workspace"
                | "composer.host"
        ) {
            return false;
        }
        let same = match cmd {
            "composer.model" => menu == Menu::Models,
            "composer.effort" => {
                menu == Menu::Models && composer_menu_source() == Some("composer.effort")
            }
            "composer.permissions" => {
                menu == Menu::Permissions
                    || (menu == Menu::Models
                        && composer_menu_source() == Some("composer.permissions"))
            }
            "composer.branch" => menu == Menu::Branches,
            "composer.workspace" => matches!(menu, Menu::DraftWorkspace | Menu::Git),
            "composer.host" => menu == Menu::DraftHost,
            _ => false,
        };
        if same {
            self.act(Act::Dismiss, window, cx);
            return true;
        }
        let Some(Act::Menu(target)) = self.shortcut(k, window, cx) else {
            return true;
        };
        if matches!(target, Menu::Models | Menu::Effort | Menu::Permissions)
            && !self.has_picker_trigger(window, cx)
        {
            return true;
        }
        let side = self.model_picker.side;
        self.act(Act::Dismiss, window, cx);
        if target == Menu::Permissions {
            if let Some(id) = side {
                self.act(Act::SideControl(id, Menu::Permissions), window, cx);
            } else {
                self.permissions_shortcut(window, cx);
                set_composer_menu_source(Some("composer.permissions"));
            }
        } else if let Some(id) = side
            && matches!(target, Menu::Models | Menu::Effort)
        {
            self.act(Act::SideControl(id, target), window, cx);
        } else {
            self.act(Act::Menu(target), window, cx);
        }
        true
    }

    pub(super) fn key(&mut self, e: &KeystrokeEvent, window: &mut Window, cx: &mut Context<Self>) {
        let k = &e.keystroke;
        self.github_prompt.activity();
        if self.attachment_transfers.previewing() {
            if self.attachment_shortcut(k, window, cx) {
                cx.stop_propagation();
                window.prevent_default();
            }
            return;
        }
        if self.recent_thread_key(k, window, cx) {
            cx.stop_propagation();
            window.prevent_default();
            return;
        }
        if self.pull_popup_key(k, window, cx) {
            cx.stop_propagation();
            window.prevent_default();
            return;
        }
        if k.key == "escape" && self.cancel_thread_drag(window, cx) {
            cx.stop_propagation();
            window.prevent_default();
            return;
        }
        if self.pressure_key(k, window, cx) {
            window.prevent_default();
            cx.stop_propagation();
            return;
        }
        if self.edit_menu_key(k, window, cx) || self.branch_copy_key(k, cx) {
            window.prevent_default();
            cx.stop_propagation();
            return;
        }
        if k.key == "escape" && self.menu.is_none() && self.github_prompt.visible() {
            self.github_prompt.dismiss();
            cx.notify();
            cx.stop_propagation();
            window.prevent_default();
            return;
        }
        // The keybinding field takes precedence over app shortcuts, including
        // Find, Quit and Tab. Tab navigates again after capturing a chord.
        if let Some(command) = self.recording {
            self.record_key(command, k, window, cx);
            cx.notify();
            cx.stop_propagation();
            window.prevent_default();
            return;
        }
        if (self.menu.is_none() || self.finding_thread())
            && self.settings.is_none()
            && self.citation_key(k, window, cx)
        {
            window.prevent_default();
            cx.stop_propagation();
            return;
        }
        if self.menu.is_some_and(Menu::asks_confirmation) {
            self.confirmation_key(&k.key, window, cx);
            window.prevent_default();
            cx.stop_propagation();
            return;
        }
        if self.removing_image.is_some() {
            self.remove_image_key(k, window, cx);
            window.prevent_default();
            cx.stop_propagation();
            return;
        }
        if self.terminal_find_key(k, window, cx) || self.terminal_popup_key(k, window, cx) {
            cx.stop_propagation();
            window.prevent_default();
            return;
        }
        if self.review_preview.take().is_some()
            || self.skill_preview.take().is_some()
            || self.model_preview.take().is_some()
        {
            cx.notify();
            if k.key == "escape" {
                cx.stop_propagation();
                window.prevent_default();
                return;
            }
        }
        if self
            .stash_drawer
            .held
            .as_ref()
            .is_some_and(|held| held.key.eq_ignore_ascii_case(&k.key))
        {
            cx.stop_propagation();
            window.prevent_default();
            return;
        }
        if self.html_expanded.is_some() {
            if k.key == "escape" {
                self.close_html(window, cx);
                cx.stop_propagation();
                window.prevent_default();
            }
            return;
        }
        if self.media.is_some() {
            self.media_key(k, window, cx);
            return;
        }
        let mods = &k.modifiers;
        let primary = if cfg!(target_os = "macos") {
            mods.platform
        } else {
            mods.control
        };
        let key = k.key.as_str();
        if self.answer_key(k, window, cx)
            || self.timeline_key(k, window, cx)
            || self.queue_key(k, window, cx)
            || self.stash_key(k, window, cx)
        {
            cx.stop_propagation();
            window.prevent_default();
            cx.notify();
            return;
        }
        if self.thread_undo.claimed() && shortcuts::chord(k) != self.binding("thread.undo") {
            self.thread_undo.release_claim();
        }
        if (self.client.chooser || self.settings == Some("Environments"))
            && self.ssh_suggestion_shortcut(k, window, cx)
        {
            cx.stop_propagation();
            window.prevent_default();
            cx.notify();
            return;
        }
        if self.client.chooser && !(primary && key == "q") {
            if self.environment_key(key, primary, mods.shift, window, cx) {
                cx.stop_propagation();
                window.prevent_default();
                cx.notify();
            }
            return;
        }
        if primary && !mods.alt && !mods.shift && key == "q" {
            self.quit_shortcut(window, cx);
            cx.stop_propagation();
            window.prevent_default();
            return;
        }
        if !self.terminal_focused(window)
            && let Some(delta) = self.ui_scale_shortcut(k, window, cx)
        {
            self.adjust_ui_scale(delta, window, cx);
            cx.stop_propagation();
            window.prevent_default();
            return;
        }
        if self.quit_key.is_some() {
            self.cancel_quit_hint();
            cx.notify();
        }
        if self.welcome
            && self.settings.is_none()
            && self.menu.is_none()
            && !self.preferences.dialog_visible()
            && self.bound_command(&shortcuts::chord(k), window, cx) == Some("settings.open")
        {
            self.act(Act::Settings("General"), window, cx);
            cx.stop_propagation();
            window.prevent_default();
            return;
        }
        if self.sheet_dialog_key(k, window, cx) {
            cx.stop_propagation();
            window.prevent_default();
            cx.notify();
            return;
        }
        if let Some(Menu::Transfer(id)) = self.menu {
            self.transfer_key(id, k, window, cx);
            cx.stop_propagation();
            window.prevent_default();
            cx.notify();
            return;
        }
        if let Some(Menu::Move(id)) = self.menu {
            if self.move_thread_key(id, k, window, cx) {
                cx.stop_propagation();
                window.prevent_default();
                cx.notify();
            }
            return;
        }
        if self.menu.is_none()
            && self.settings.is_none()
            && !self.welcome
            && self.theme_editor_open()
        {
            if key == "escape" {
                // `capture_key_down` on `#theme-editor` still runs in
                // `finish_dispatch_key_event` after `intercept_keystrokes`
                // stops propagation. Defer our fallback to the end of this
                // effect cycle and only invoke `theme_key` if `#theme-editor`
                // did not already handle and prevent default for this Escape.
                let stroke = k.clone();
                let weak = cx.weak_entity();
                window.defer(cx, move |window, cx| {
                    if !window.default_prevented() {
                        let _ = weak.update(cx, |this, cx| {
                            if this.menu.is_none()
                                && this.settings.is_none()
                                && !this.welcome
                                && this.theme_editor_open()
                            {
                                this.theme_key(&stroke, window, cx);
                            }
                        });
                    }
                });
                cx.stop_propagation();
                return;
            }
            if self.theme_key(k, window, cx) {
                cx.stop_propagation();
                window.prevent_default();
                return;
            }
        }
        if self.workflows.is_some()
            && self.menu.is_none()
            && self.settings.is_none()
            && !(self.in_workflow_transcript()
                && self.composer.read(cx).focus_handle(cx).is_focused(window)
                && (key != "escape" || self.completion.is_some()))
        {
            if self.workflow_key(key, primary, window, cx) {
                cx.stop_propagation();
                window.prevent_default();
                cx.notify();
            } else if self
                .workflows
                .as_ref()
                .is_some_and(|page| !page.confirming())
                && let Some(
                    action @ (Act::Settings(_)
                    | Act::Menu(Menu::Themes | Menu::Palette)
                    | Act::Appearance(_)
                    | Act::Sidebar
                    | Act::FocusArea(_)
                    | Act::Back),
                ) = self.shortcut(k, window, cx)
            {
                self.act(action, window, cx);
                cx.stop_propagation();
                window.prevent_default();
                cx.notify();
            }
            return;
        }
        if self.menu == Some(Menu::DeviceSetup) {
            if !primary && !mods.alt {
                self.device_setup_key(key, mods.shift, window, cx);
            }
            cx.stop_propagation();
            window.prevent_default();
            return;
        }
        if !primary && !mods.alt && self.mcp_key(key, mods.shift, window, cx) {
            cx.stop_propagation();
            window.prevent_default();
            return;
        }
        if self.sidebar_search_key(k, window, cx) || self.search_shortcut(k, window, cx) {
            cx.stop_propagation();
            window.prevent_default();
            return;
        }
        if self.menu.is_some_and(|menu| {
            matches!(
                menu,
                Menu::Appearance
                    | Menu::Themes
                    | Menu::AddProject
                    | Menu::ProjectHosts
                    | Menu::NewThread
                    | Menu::PaletteThread(..)
                    | Menu::Field(Field::Create | Field::Project | Field::Clone(_))
            ) || self
                .back_menu
                .iter()
                .any(|(parent, _)| *parent == Menu::Palette)
        }) && self.bound_command(&shortcuts::chord(k), window, cx) == Some("palette.open")
        {
            self.act(Act::Dismiss, window, cx);
            cx.stop_propagation();
            window.prevent_default();
            return;
        }
        if self.settings_action_open() {
            if self.editor_key(k, window, cx) {
                cx.stop_propagation();
                window.prevent_default();
            }
            return;
        }
        if matches!(
            self.menu,
            Some(Menu::Projects | Menu::FilterProjects | Menu::NewThread)
        ) && self.project_picker_key(k, window, cx)
        {
            cx.stop_propagation();
            window.prevent_default();
            return;
        }
        if self.menu.is_none()
            && self.settings.is_none()
            && !self.welcome
            && self.sidebar_row_key(k, window, cx)
        {
            cx.stop_propagation();
            window.prevent_default();
            cx.notify();
            return;
        }
        if self.menu == Some(Menu::Group(GroupMenu::Edit)) && !(primary && key == "q") {
            if self.group_editor_key(k, window, cx) {
                window.prevent_default();
                cx.stop_propagation();
            }
            return;
        }
        if matches!(self.menu, Some(Menu::Field(Field::Wake(_)))) && !(primary && key == "q") {
            if self.custom_snooze_key(k, window, cx) {
                cx.stop_propagation();
                window.prevent_default();
            }
            return;
        }
        if self.default_ref_warning().is_some() && !(primary && key == "q") {
            self.default_ref_key(key, mods.shift, window, cx);
            cx.stop_propagation();
            window.prevent_default();
            return;
        }
        if matches!(
            self.menu,
            Some(Menu::Field(Field::CommitChanges | Field::Pr))
        ) {
            if self.change_dialog_key(k, window, cx) {
                cx.stop_propagation();
                window.prevent_default();
            }
            return;
        }
        if self.menu == Some(Menu::Field(Field::Create)) && primary && key == "enter" {
            self.submit_field(window, cx);
            cx.stop_propagation();
            window.prevent_default();
            return;
        }
        if self.menu == Some(Menu::Field(Field::Project))
            && self.folder_key(key, primary, window, cx)
        {
            cx.stop_propagation();
            window.prevent_default();
            return;
        }
        if let Some((id, header)) = self.renaming
            && self
                .rename_input
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
            && !(primary && key == "q")
        {
            if matches!(key, "escape" | "enter") {
                let host = self.rename_host;
                self.finish_rename(key == "enter", cx);
                if header {
                    self.focus_thread_title(id, true, window, cx);
                } else {
                    self.focus_sidebar_thread(host, id, window, cx);
                }
                cx.stop_propagation();
                window.prevent_default();
            }
            return;
        }
        let terminal = self.terminal_focused(window);
        if self.menu.is_none()
            && (self.settings.is_some() || self.welcome)
            && (self.scope_pin_key(k, cx)
                || self.keybindings_find_key(k, primary, window, cx)
                || self.settings_key(k, primary, window, cx)
                || self.settings_global_shortcut(k, window, cx))
        {
            cx.stop_propagation();
            window.prevent_default();
            return;
        }
        if self.menu.is_none()
            && self.settings.is_none()
            && !self.welcome
            && !terminal
            && self.bound_command(&shortcuts::chord(k), window, cx) == Some("chat.copy")
        {
            self.act(Act::CopyReference, window, cx);
            cx.stop_propagation();
            window.prevent_default();
            return;
        }
        if self.inbox.is_some()
            && self.menu.is_none()
            && self.settings.is_none()
            && !(primary && key == "q")
        {
            if self.inbox_key(key, primary, window, cx) {
                cx.stop_propagation();
                window.prevent_default();
            } else if self
                .inbox
                .as_ref()
                .is_some_and(|page| page.target.is_none() && !page.saving)
                && let Some(
                    action @ (Act::Settings(_)
                    | Act::Menu(Menu::Themes | Menu::Palette)
                    | Act::Appearance(_)
                    | Act::Sidebar
                    | Act::FocusArea(_)
                    | Act::Back),
                ) = self.shortcut(k, window, cx)
            {
                self.act(action, window, cx);
                cx.stop_propagation();
                window.prevent_default();
                cx.notify();
            }
            return;
        }
        if key == "tab"
            && !primary
            && !mods.control
            && !mods.alt
            && self.menu.is_none()
            && self.settings.is_none()
            && !self.welcome
            && self.current().is_none()
        {
            if mods.shift {
                window.focus_prev(cx);
            } else {
                window.focus_next(cx);
            }
            cx.notify();
            cx.stop_propagation();
            window.prevent_default();
            return;
        }
        if self.handle_composer_menu_shortcut(k, window, cx) {
            cx.stop_propagation();
            window.prevent_default();
            return;
        }
        if matches!(self.menu, Some(Menu::Models | Menu::Permissions))
            && self.picker_key(k, primary, window, cx)
        {
            cx.stop_propagation();
            window.prevent_default();
            return;
        }
        if let Some(Panel::Side(owner)) = self.panel
            && self.completing(owner)
            && self.side_input_focused(window, cx)
            && !k.modifiers.modified()
            && self.completion_key(key, window, cx)
        {
            cx.stop_propagation();
            window.prevent_default();
            return;
        }
        if (terminal && self.terminal_shortcut(k, window, cx)) || self.panel_shortcut(k, window, cx)
        {
            cx.stop_propagation();
            window.prevent_default();
            return;
        }
        if self.details_editing() {
            return;
        }
        if self.side_input_focused(window, cx)
            && !mods.alt
            && !mods.shift
            && key == "enter"
            && (primary || !self.send_requires_modifier(window, cx))
        {
            self.send_side(window, cx);
            cx.stop_propagation();
            window.prevent_default();
            return;
        }
        let shortcut = if self.menu.is_none() && self.settings.is_none() && !self.welcome {
            self.shortcut(k, window, cx).filter(|action| {
                if terminal && matches!(action, Act::OpenFolder | Act::UiScale(_)) {
                    return false;
                }
                if matches!(action, Act::Stash) {
                    return self.composer.read(cx).focus_handle(cx).is_focused(window)
                        || self.side_input_focused(window, cx)
                        || self.area_focus.conversation.is_focused(window)
                        || self.focus.is_focused(window);
                }
                !matches!(action, Act::UndoThread)
                    || self.thread_undo.claimed()
                    || self.focus.is_focused(window)
            })
        } else {
            None
        };
        if matches!(
            shortcut,
            Some(Act::Menu(Menu::Permissions | Menu::Models | Menu::Effort))
        ) && !self.has_picker_trigger(window, cx)
        {
            cx.stop_propagation();
            window.prevent_default();
            return;
        }
        if matches!(shortcut, Some(Act::Menu(Menu::Permissions))) {
            self.permissions_shortcut(window, cx);
            set_composer_menu_source(Some("composer.permissions"));
            cx.stop_propagation();
            window.prevent_default();
            return;
        }
        if let Some(Act::Menu(menu @ (Menu::Models | Menu::Effort | Menu::Attachments))) = &shortcut
            && let Some(Panel::Side(id)) = self.panel
            && self.side_input_focused(window, cx)
        {
            self.act(Act::SideControl(id, *menu), window, cx);
            cx.stop_propagation();
            window.prevent_default();
            return;
        }
        if terminal && shortcut.is_none() {
            self.terminal_key(k, cx);
            cx.notify();
            cx.stop_propagation();
            window.prevent_default();
            return;
        }
        let composing = self.composer.read(cx).focus_handle(cx).is_focused(window)
            && self.settings.is_none()
            && self.menu.is_none();
        let approving = composing
            && self
                .selected
                .and_then(|id| self.questions.get(&id))
                .is_some_and(Question::can_redirect);
        if composing && !primary && !mods.shift && !mods.alt {
            if (self.selected.is_some_and(|id| self.completing(id))
                && self.completion_key(key, window, cx))
                || (!mods.control && !mods.platform && self.prediction_key(key, window, cx))
            {
                cx.stop_propagation();
                window.prevent_default();
                return;
            }
            if matches!(key, "up" | "down")
                && !approving
                && self.selected.is_none_or(|id| {
                    self.attachments.get(&id).is_none_or(Vec::is_empty)
                        && !self.questions.contains_key(&id)
                })
                && {
                    let input = self.composer.read(cx);
                    (self.recall > 0
                        || (key == "up" && input.value().is_empty() && input.tokens().is_empty()))
                        && composer_on_edge(input, key == "up")
                }
            {
                self.recall(key == "up", window, cx);
                cx.stop_propagation();
                window.prevent_default();
                return;
            }
        }
        if key == "escape"
            && self.menu.is_none()
            && self.settings.is_none()
            && !self.welcome
            && self.renaming.is_none()
            && self.inbox.is_none()
            && self.workflows.is_none()
            && !self.thread_selection.is_empty()
        {
            self.thread_selection.clear();
            cx.stop_propagation();
            window.prevent_default();
            cx.notify();
            return;
        }
        if self.draft_strip_key(k, window, cx) {
            cx.stop_propagation();
            window.prevent_default();
            return;
        }
        if self.finding_thread()
            && key == "escape"
            && self.composer.read(cx).focus_handle(cx).is_focused(window)
        {
            // Following a sidebar match into a different thread leaves
            // focus in the composer. Escape there belongs to the editor.
            return;
        }
        if self.finding_thread() && !primary && !mods.alt && self.find_control_key(k, window, cx) {
            cx.notify();
            cx.stop_propagation();
            window.prevent_default();
            return;
        }
        if self.finding_thread() && matches!(key, "up" | "down") {
            if !mods.modified() {
                self.query.update(cx, |q, cx| {
                    let at = if key == "up" { 0 } else { q.value().len() };
                    q.set_selected_range(at..at, cx);
                });
                cx.stop_propagation();
                window.prevent_default();
            }
            return;
        }
        if self.finding_thread() && (key == "enter" || primary && key == "f") {
            if key == "f" {
                self.find_in_thread(&self.query.read(cx).value(), true);
                self.query.update(cx, |q, cx| {
                    q.focus(window, cx);
                    q.select_all(window, cx);
                });
            } else {
                self.select_hit(if mods.shift { -1 } else { 1 });
            }
            cx.notify();
            cx.stop_propagation();
            window.prevent_default();
            return;
        }
        if self.menu.is_some() && self.menu_navigation_key(k, window, cx) {
            window.prevent_default();
            cx.stop_propagation();
            return;
        }
        let action = if self.menu.is_some() {
            match key {
                "escape"
                    if !self.back_menu.is_empty()
                        && matches!(
                            self.menu,
                            Some(
                                Menu::Field(
                                    Field::Import
                                        | Field::Labels(_)
                                        | Field::Attach
                                        | Field::AttachFolder
                                        | Field::Schedule
                                        | Field::ProjectName(_)
                                        | Field::Compare
                                        | Field::CommitDiff
                                        | Field::Promote(..)
                                        | Field::Model
                                        | Field::LinkPull(_)
                                ) | Menu::Scripts
                            )
                        ) =>
                {
                    Some(Act::MenuBack)
                }
                "escape" => Some(Act::Dismiss),
                "backspace"
                    if !self.back_menu.is_empty() && self.query.read(cx).value().is_empty() =>
                {
                    Some(Act::MenuBack)
                }
                "up" | "down" => {
                    self.move_menu_selection(key == "up", cx);
                    cx.notify();
                    cx.stop_propagation();
                    window.prevent_default();
                    return;
                }
                "enter" => self
                    .items(cx)
                    .get(self.cursor)
                    .map(|item| item.action.clone()),
                _ => None,
            }
        } else if key == "escape" && self.settings.is_some() {
            Some(Act::Close)
        } else if self.welcome || self.settings.is_some() {
            None
        } else if matches!(key, "enter" | "space" | "escape")
            && let Some(id) = self.focused_thread_row(window)
        {
            if key == "escape" {
                self.focus_composer(window, cx);
                Some(Act::Dismiss)
            } else {
                Some(Act::Open(id))
            }
        } else if matches!(key, "enter" | "space")
            && self.area_focus.project_filter.is_focused(window)
        {
            Some(Act::Menu(Menu::FilterProjects))
        } else if matches!(key, "enter" | "space")
            && self.area_focus.navigation["square-pen"].is_focused(window)
        {
            Some(Act::NewDefault)
        } else if matches!(key, "enter" | "space") && self.area_focus.rest_model.is_focused(window)
        {
            Some(Act::Menu(Menu::Models))
        } else if matches!(key, "enter" | "space")
            && self.area_focus.rest_permission.is_focused(window)
        {
            Some(Act::Menu(Menu::Permissions))
        } else if matches!(key, "enter" | "space")
            && self.current().is_none()
            && self.area_focus.conversation.is_focused(window)
        {
            Some(Act::Menu(Menu::AddProject))
        } else if matches!(key, "tab" | "space" | "enter")
            && !primary
            && !mods.alt
            && self.draft_project_key(k, window, cx)
        {
            cx.stop_propagation();
            window.prevent_default();
            cx.notify();
            return;
        } else if shortcut.is_some() {
            shortcut
        } else if approving
            && key == "enter"
            && !mods.alt
            && (primary || (!mods.shift && !self.send_requires_modifier(window, cx)))
        {
            Some(
                if primary && (mods.shift || !self.send_requires_modifier(window, cx)) {
                    Act::Send(false)
                } else {
                    Act::Steer
                },
            )
        } else if primary {
            match key {
                "s" => Some(Act::Save),
                "enter" if composing && !mods.alt && !mods.shift => Some(
                    if self.current().is_some_and(|t| {
                        t.running && self.driver_for(&t.selection.provider) == "Codex"
                    }) && self.preference("follow-up", "Steer") == "Steer"
                    {
                        Act::Steer
                    } else {
                        Act::Send(false)
                    },
                ),
                _ => None,
            }
        } else if key == "enter"
            && !mods.shift
            && !self.send_requires_modifier(window, cx)
            && self.composer.read(cx).focus_handle(cx).is_focused(window)
        {
            Some(
                if self
                    .current()
                    .is_some_and(|t| t.running && self.driver_for(&t.selection.provider) == "Codex")
                    && self.preference("follow-up", "Steer") == "Steer"
                {
                    Act::Steer
                } else {
                    Act::Send(false)
                },
            )
        } else if key == "escape"
            && self.area_focus.hint_shown.get()
            && self.settings.is_none()
            && self.menu.is_none()
        {
            self.area_focus.dismissed_hint = self.area_focus.keyboard_hint;
            self.hint = None;
            cx.stop_propagation();
            window.prevent_default();
            cx.notify();
            return;
        } else if key == "escape" && self.sidebar_drawer {
            Some(Act::Sidebar)
        } else if key == "escape" && self.toast.is_some() {
            Some(Act::Dismiss)
        } else if key == "escape" && self.panel.is_some() && self.panel_sheet(window) {
            Some(Act::HidePanel)
        } else {
            None
        };
        if let Some(action) = action {
            cx.stop_propagation();
            window.prevent_default();
            if matches!(action, Act::Stash) {
                self.stash_drawer.held = Some(k.clone());
            }
            let toggling_details = matches!(action, Act::Panel(Panel::Details));
            self.activate(action, window, cx);
            if toggling_details {
                if self.details_open() {
                    self.area_focus.details.focus(window, cx);
                } else if self.area_focus.details.is_focused(window) {
                    self.focus_composer(window, cx);
                }
            }
        } else if !primary
            && !mods.alt
            && !mods.control
            && !mods.platform
            && !mods.function
            && self.settings.is_none()
            && self.menu.is_none()
            && self.inbox.is_none()
            && self.workflows.is_none()
            && !self.welcome
            && self.renaming.is_none()
            && self.focus.is_focused(window)
            && !self.terminal_focused(window)
            && !self.current().is_some_and(Thread::conversation_locked)
            && self
                .selected
                .is_some_and(|id| self.composer_scroll_collapsed.get() == Some(id))
            && let Some(ch) = k.key_char.as_deref()
            && !ch.is_empty()
            && !matches!(
                key,
                "enter"
                    | "escape"
                    | "tab"
                    | "backspace"
                    | "delete"
                    | "up"
                    | "down"
                    | "left"
                    | "right"
            )
        {
            self.composer_scroll_collapsed.set(None);
            let input = self.queue_input().clone();
            input.update(cx, |s, cx| {
                s.focus(window, cx);
                s.replace_text_in_range(None, ch, window, cx);
            });
            cx.stop_propagation();
            window.prevent_default();
            cx.notify();
        }
    }
    pub(super) fn activate(&mut self, action: Act, window: &mut Window, cx: &mut Context<Self>) {
        if self.disabled_result(&action) {
            return;
        }
        if matches!(action, Act::Submit)
            && !matches!(self.menu, Some(Menu::Move(_) | Menu::Transfer(_)))
        {
            self.submit_field(window, cx);
        } else {
            self.act(action, window, cx);
        }
    }
}
