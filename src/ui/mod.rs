mod actions;
mod app_menu;
mod backdrop;
mod broadcast;
mod chat;
mod chrome;
mod composer;
mod find;
mod github_prompt;
mod host_pressure;
mod host_requests;
mod inbox;
mod linked;
#[cfg(target_os = "linux")]
pub(crate) mod linux_links;
mod locale;
mod math;
mod menus;
mod model_history;
mod multiple_models;
mod navigation;
mod notifications;
mod panels;
mod popout;
mod prompt_links;
mod scale;
mod settings;
mod shortcuts;
mod sidebar;
mod source;
mod ssh_recovery;
mod terminal;
mod textarea;
mod thread_search;
mod updates;
mod window_state;
mod workflows;

use crate::client::Client;
use actions::{Act, Field, Menu};
use chrome::*;
use g3_server::protocol::{self as api, *};
use gpui_kit::{
    self as kit,
    component::{
        Theme, ThemeMode,
        input::{Editor, EditorState, Input, InputEvent, InputState, Textarea, TextareaState},
    },
    prelude::*,
    *,
};
use panels::Panel;
use scale::{px, raw_px, unscale_px};
use sidebar::groups::{GroupAction, GroupMenu};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
};
use terminal::Console;
use updates::Updates;

fn canonicalize_startup_path(
    remote: bool,
    path: Option<PathBuf>,
) -> anyhow::Result<Option<PathBuf>> {
    if remote
        || path
            .as_deref()
            .and_then(|p| p.to_str())
            .is_some_and(|p| p.starts_with("g3code://") || prompt_links::recognizes(p))
    {
        Ok(path)
    } else {
        path.map(|p| p.canonicalize())
            .transpose()
            .map_err(Into::into)
    }
}

fn init_app(cx: &mut App) {
    kit::init(cx);
    app_menu::init(cx);
    #[cfg(not(target_os = "macos"))]
    cx.bind_keys([KeyBinding::new(
        "ctrl-shift-z",
        kit::base::input::Redo,
        Some("Input"),
    )]);
    #[cfg(target_os = "linux")]
    cx.set_text_rendering_mode(TextRenderingMode::Grayscale);
    // Linux font selection needs a face for each weight to resolve bold text.
    #[cfg(not(target_os = "macos"))]
    let _ = cx.text_system().add_fonts(vec![
        std::borrow::Cow::Borrowed(include_bytes!("../../assets/Inter-400.ttf")),
        std::borrow::Cow::Borrowed(include_bytes!("../../assets/Inter-500.ttf")),
        std::borrow::Cow::Borrowed(include_bytes!("../../assets/Inter-600.ttf")),
        std::borrow::Cow::Borrowed(include_bytes!("../../assets/Inter-700.ttf")),
    ]);
}

pub fn launch(client: Client, path: Option<PathBuf>) -> anyhow::Result<()> {
    let path = canonicalize_startup_path(client.remote, path)?;
    let (app, links) = application();
    app.run(move |cx| {
        init_app(cx);
        open_workspace(client, path, links, cx).detach_and_log_err(cx);
    });
    Ok(())
}

pub fn launch_pending(
    pending: crate::client::PendingDesktopClient,
    path: Option<PathBuf>,
) -> anyhow::Result<()> {
    let path = canonicalize_startup_path(false, path)?;
    let startup_error: std::sync::Arc<std::sync::Mutex<Option<anyhow::Error>>> =
        std::sync::Arc::new(std::sync::Mutex::new(None));
    let err_slot = startup_error.clone();
    let (app, links) = application();
    app.run(move |cx| {
        init_app(cx);
        let client = match pending.wait() {
            Ok(client) => client,
            Err(err) => {
                *err_slot.lock().unwrap() = Some(err);
                cx.quit();
                return;
            }
        };
        open_workspace(client, path, links, cx).detach_and_log_err(cx);
    });
    if let Some(err) = startup_error.lock().unwrap().take() {
        return Err(err);
    }
    Ok(())
}

// Launch Services can deliver a URL before the first window exists.
struct ThreadLinks {
    rx: async_channel::Receiver<String>,
    #[cfg(target_os = "linux")]
    tx: async_channel::Sender<String>,
}

fn application() -> (Application, ThreadLinks) {
    let app = kit::application()
        .with_assets(ChromeAssets)
        .with_quit_mode(QuitMode::LastWindowClosed);
    let (tx, rx) = async_channel::bounded(32);
    let links = ThreadLinks {
        rx,
        #[cfg(target_os = "linux")]
        tx: tx.clone(),
    };
    app.on_open_urls(move |urls| {
        for url in urls.into_iter().filter(|url| prompt_links::recognizes(url)) {
            let _ = tx.try_send(url);
        }
    });
    (app, links)
}

fn open_workspace(
    client: Client,
    path: Option<PathBuf>,
    links: ThreadLinks,
    cx: &mut App,
) -> Task<anyhow::Result<(AnyWindowHandle, Entity<settings::Desktop>)>> {
    let base = client.recovery_dir.parent().unwrap().to_path_buf();
    #[cfg(target_os = "linux")]
    if let Err(e) = linux_links::listen(&base, links.tx) {
        eprintln!("Cannot receive thread links from other processes: {e}");
    }
    let placement = window_state::Placement::load(&client, cx);
    let options = WindowOptions {
        window_bounds: Some(placement.initial_bounds()),
        window_min_size: Some(size(raw_px(400.), raw_px(360.))),
        titlebar: Some(TitlebarOptions {
            title: Some("G3 Code".into()),
            appears_transparent: true,
            traffic_light_position: Some(point(raw_px(16.), raw_px(19.))),
        }),
        window_decorations: Some(WindowDecorations::Client),
        app_id: Some("dev.g3code.Desktop".into()),
        ..Default::default()
    };
    let task = kit::open_window(options, cx, move |window, cx| {
        cx.new(|cx| {
            Updates::start(base, cx);
            placement.observe(window, cx);
            settings::Desktop::new(client, path, window, cx)
        })
    });
    cx.spawn(async move |cx| {
        let res = task.await;
        if let Ok((handle, _)) = &res {
            crate::updater::confirm_startup();
            let handle = *handle;
            cx.update(|cx| {
                cx.activate(true);
                cx.spawn(async move |cx| {
                    while let Ok(url) = links.rx.recv().await {
                        if handle
                            .update(cx, |_, window, cx| {
                                if let Some(id) = composer::thread::link_id(&url) {
                                    settings::Desktop::open_link(id, window, cx);
                                } else {
                                    cx.activate(true);
                                    window.activate_window();
                                    settings::Desktop::foreground(cx).update(cx, |ws, cx| {
                                        ws.act(Act::OpenLink(url), window, cx)
                                    });
                                }
                            })
                            .is_err()
                        {
                            break;
                        }
                    }
                })
                .detach();
            });
        }
        res
    })
}

#[derive(Clone, PartialEq, Eq)]
pub(in crate::ui) struct ComposerTextSummary {
    pub is_empty: bool,
    pub is_blank: bool,
    pub starts_slash: bool,
    pub has_newline: bool,
    pub has_inline_refs: bool,
    pub code_only: bool,
    pub rich_tokens: usize,
    pub content_height_px: i32,
    pub height_tier: u8,
    pub slash_text: Option<SharedString>,
}

impl Default for ComposerTextSummary {
    fn default() -> Self {
        Self {
            is_empty: true,
            is_blank: true,
            starts_slash: false,
            has_newline: false,
            has_inline_refs: false,
            code_only: false,
            rich_tokens: 0,
            content_height_px: 0,
            height_tier: 0,
            slash_text: None,
        }
    }
}

impl ComposerTextSummary {
    pub(in crate::ui) fn from_state(state: &TextareaState, prompt_size: f32) -> Self {
        let value = state.value();
        let is_empty = value.is_empty();
        let trimmed = value.trim();
        let is_blank = trimmed.is_empty();
        let starts_slash = trimmed.starts_with('/');
        let has_newline = value.contains('\n');
        let has_inline_refs = !is_empty
            && value.contains("[[")
            && (api::side_links(&value).next().is_some() || api::reviews(&value).next().is_some());
        let code_only = !is_empty && composer::rich::solo(state).is_some();
        let rich_tokens = state.tokens().len();
        let content_height = state.content_height_f64();
        let content_height_px = content_height.round() as i32;
        let max_height = f64::from(prompt_size * 1.625 * 8. * scale::current());
        let height_tier =
            if value.lines().nth(8).is_some() || (!is_empty && content_height > max_height) {
                2
            } else if value.lines().nth(2).is_some() {
                1
            } else {
                0
            };
        let slash_text = starts_slash.then(|| value.clone());
        Self {
            is_empty,
            is_blank,
            starts_slash,
            has_newline,
            has_inline_refs,
            code_only,
            rich_tokens,
            content_height_px,
            height_tier,
            slash_text,
        }
    }
}

struct RetainedPaneSlot {
    key: std::cell::Cell<u64>,
    fallback_ran: std::cell::Cell<bool>,
    built: std::cell::RefCell<Option<AnyElement>>,
}

/// View wrapper that lets GPUI Fast retain heavy subtrees (sidebar, chat
/// timeline) across `Workspace::notify()` frames when their own inputs have
/// not changed, without creating mutual dependencies between `Workspace` and
/// the pane entity.
pub(in crate::ui) struct RetainedPane {
    token: Entity<u64>,
    slot: std::rc::Rc<RetainedPaneSlot>,
    fallback: Box<dyn Fn(&mut Window, &mut App) -> AnyElement>,
}

pub(in crate::ui) struct RetainedPaneHandle {
    view: Entity<RetainedPane>,
    token: Entity<u64>,
    slot: std::rc::Rc<RetainedPaneSlot>,
}

impl RetainedPaneHandle {
    pub(in crate::ui) fn new(
        cx: &mut App,
        fallback: impl Fn(&mut Window, &mut App) -> AnyElement + 'static,
    ) -> Self {
        let token = cx.new(|_| 0u64);
        let slot = std::rc::Rc::new(RetainedPaneSlot {
            key: std::cell::Cell::new(u64::MAX),
            fallback_ran: std::cell::Cell::new(false),
            built: std::cell::RefCell::new(None),
        });
        let view_token = token.clone();
        let view_slot = slot.clone();
        let view = cx.new(move |_| RetainedPane {
            token: view_token,
            slot: view_slot,
            fallback: Box::new(fallback),
        });
        Self { view, token, slot }
    }

    pub(in crate::ui) fn needs_rebuild(&self, key: u64) -> bool {
        self.slot.key.get() != key || self.slot.fallback_ran.get()
    }

    pub(in crate::ui) fn mark_unmounted(&self) {
        self.slot.key.set(u64::MAX);
        self.slot.fallback_ran.set(false);
        *self.slot.built.borrow_mut() = None;
    }

    pub(in crate::ui) fn replace_built(&self, key: u64, element: AnyElement, cx: &mut App) {
        self.slot.key.set(key);
        self.slot.fallback_ran.set(false);
        *self.slot.built.borrow_mut() = Some(element);
        // Stamp `token` as changed during draw without reading it in the
        // caller's dependency recording or scheduling an extra frame.
        cx.notify(self.token.entity_id());
    }

    pub(in crate::ui) fn element(&self, style: StyleRefinement) -> AnyElement {
        self.view.clone().cached(style).into_any_element()
    }
}

impl Render for RetainedPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _ = *self.token.read(cx);
        if let Some(el) = self.slot.built.borrow_mut().take() {
            el
        } else {
            self.slot.fallback_ran.set(true);
            (self.fallback)(window, cx)
        }
    }
}

struct Document {
    path: PathBuf,
    editor: Entity<EditorState>,
    syntax: kit::component::input::TextDecorationCollection,
    syntax_task: std::cell::RefCell<Option<Task<()>>>,
    syntax_rev: std::cell::Cell<u64>,
    hash: String,
    saved: String,
    saving: Option<(u64, String)>,
    autosave: panels::Autosave,
    review: Option<panels::FileReview>,
}

struct PendingClose {
    restart: bool,
    serial: u64,
    confirmed_running: bool,
    generation: u64,
    documents: HashMap<Id, SharedString>,
}
struct LocalDraft {
    text: String,
    saving: Option<u64>,
}
#[derive(Default)]
struct InitialDraft {
    link: Option<prompt_links::Details>,
    playbook: Option<PathBuf>,
    pull: Option<String>,
    text: String,
    source: Option<(EntityId, Id, DraftContents)>,
}
struct DraftContents {
    text: String,
    playbook: Option<PathBuf>,
}
impl DraftContents {
    fn matches(&self, thread: &Thread) -> bool {
        thread.draft == self.text && thread.draft_files == self.playbook.as_slice()
    }
}
struct DraftTransfer {
    source: EntityId,
    original: Id,
    previous: DraftContents,
    expected: DraftContents,
}
struct ReviewRequest {
    repository: Option<PathBuf>,
    patch: bool,
    visible: bool,
}

struct Workspace {
    host_id: EntityId,
    popout: Option<popout::Origin>,
    popouts: popout::Windows,
    environment_key: String,
    device_theme: settings::DeviceTheme,
    thread_defaults: settings::ThreadDefaults,
    host_theme: settings::HostTheme,
    catalog: locale::Catalog,
    backdrop: backdrop::Backdrop,
    github_prompt: github_prompt::Prompt,
    resources: host_pressure::ResourceState,
    maximized: bool,
    hint: Option<HoverHint>,
    thread_hint: sidebar::ThreadHint,
    device_sidebar: sidebar::device::DeviceSidebar,
    host_sidebar: sidebar::device::SidebarOptions,
    group_dialog: sidebar::groups::GroupDialog,
    thread_selection: sidebar::selection::Selection,
    recent_threads: sidebar::recent::RecentThreads,
    thread_drag: Option<sidebar::ThreadDrag>,
    attachment_transfers: composer::AttachmentTransfers,
    settled_page: Option<(Vec<Id>, usize)>,
    media: Option<chat::MediaPreview>,
    removing_image: Option<composer::ImageRemoval>,
    review_preview: Option<(api::ReviewNote, Bounds<Pixels>)>,
    model_preview: Option<(kit::component::input::InlineToken, Bounds<Pixels>)>,
    skill_preview: Option<(Id, String, Bounds<Pixels>)>,
    skill_hover: Option<(Id, usize)>,
    html_expanded: Option<chat::Expanded>,
    inbox: Option<inbox::Inbox>,
    workflows: Option<workflows::Page>,
    pull_preview: Option<linked::PullPreview>,
    branch_pull: Option<linked::BranchPull>,
    pr_checkout: Option<(u64, String)>,
    link_checkout: Option<prompt_links::PullRequest>,
    change_draft: Option<menus::ChangeDraft>,
    push_review: Option<menus::PushReview>,
    pull_avatars: HashMap<String, Option<std::sync::Arc<Image>>>,
    preferences: settings::SettingsState,
    binding_file: shortcuts::file::BindingFile,
    model_picker: menus::ModelPickerState,
    multiple_models: HashMap<Id, multiple_models::Choices>,
    parked_worktrees: HashMap<Id, WorktreePlan>,
    folders: menus::FolderBrowser,
    custom_snooze: menus::CustomSnooze,
    move_thread: menus::MoveThread,
    transfer: menus::TransferDialog,
    routed_moves: HashMap<u64, WeakEntity<Self>>,
    sidebar_requests: HashSet<u64>,
    host_requests: host_requests::Requests,
    project_sources: menus::ProjectSources,
    project_return: Option<settings::ProjectReturn>,
    back_menu: Vec<(Menu, String)>,
    after_new: Option<(Id, InitialDraft)>,
    creating: HashMap<u64, (Id, Option<Option<Id>>)>,
    transfers: HashMap<u64, DraftTransfer>,
    retire_drafts: HashMap<Id, DraftContents>,
    retiring_drafts: HashMap<u64, Id>,
    panel_state: panels::PanelState,
    terminal_state: terminal::TerminalState,
    drafts: HashMap<Id, LocalDraft>,
    replies: HashMap<Id, ReplyTo>,
    citations: chat::Citations,
    queue: chat::Queue,
    stash_drawer: chat::StashDrawer,
    reply_highlight: Option<(Id, Task<()>)>,
    reply_details: Option<(Id, bool, Option<Task<()>>)>,
    selected_draft_preview: Option<(Id, String)>,
    opening: HashMap<u64, Id>,
    recovery: Vec<String>,
    uncertain: HashMap<Id, Vec<serde_json::Value>>,
    rewinding: HashMap<u64, Id>,
    client: Client,
    setting_up: HashMap<Id, chat::Setup>,
    dismissed_provider_setup: HashSet<(String, bool)>,
    dismissed_provider_failures: HashSet<(String, String)>,
    dismissed_thread_errors: HashSet<Id>,
    submissions: HashMap<u64, (Id, String, Vec<PathBuf>, actions::AfterSend)>,
    state: Snapshot,
    loaded: bool,
    recovered_drafts: bool,
    composer_text_state: ComposerTextSummary,
    composer_focus: FocusHandle,
    selected: Option<Id>,
    pending: Option<Id>,
    // A remote client can open a different draft in the same checkout.
    // Only reuse drafts opened by this window.
    project_drafts: HashMap<Option<Id>, Id>,
    // None records the home page when there are no projects.
    navigation: navigation::History,
    messages: Vec<Message>,
    expanded: HashSet<Id>,
    expanded_prompts: HashSet<Id>,
    tall_prompts: HashSet<Id>,
    prompt_preview: Option<Id>,
    copied_messages: HashMap<(Id, &'static str), Task<()>>,
    questions: HashMap<Id, Question>,
    answer_drafts: HashMap<Id, chat::AnswerDraft>,
    expanded_statuses: HashSet<Id>,
    attachments: HashMap<Id, Vec<PathBuf>>,
    selection: Selection,
    side_choices: HashMap<Id, Selection>,
    model_history: model_history::ModelHistory,
    composer: Entity<TextareaState>,
    query: Entity<InputState>,
    thread_search: thread_search::ThreadSearch,
    renaming: Option<(Id, bool)>,
    rename_host: Option<EntityId>,
    rename_input: Entity<InputState>,
    title_bounds: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
    settings_search: Entity<InputState>,
    matches: Vec<(PathBuf, usize, String)>,
    search: menus::ProjectSearch,
    jump: Option<PathBuf>,
    jump_line: usize,
    menu: Option<Menu>,
    branch_copy: Option<menus::BranchCopy>,
    edit_menu: Option<menus::EditMenu>,
    selected_labels: Option<std::rc::Rc<std::cell::RefCell<Vec<String>>>>,
    cursor: usize,
    menu_navigated: bool,
    select_nav: menus::MenuNavigation,
    palette_search: menus::PaletteSearch,
    settings: Option<&'static str>,
    welcome: bool,
    sidebar: bool,
    sidebar_drawer: bool,
    sidebar_width: f32,
    title_press: Option<Point<Pixels>>,
    resizing: bool,
    folded: HashSet<String>,
    thread_undo: sidebar::undo::ThreadUndo,
    // An empty list shows all projects. The scratch project uses the same
    // nil ID as the project settings picker, never as a real thread owner.
    project_filter: Vec<Id>,
    picker_projects: Vec<Option<Id>>,
    composer_bounds: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
    compact_composer: std::cell::Cell<Option<chat::CompactComposer>>,
    composer_scroll_collapsed: std::cell::Cell<Option<Id>>,
    model_bounds: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
    permissions_bounds: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
    host_bounds: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
    workspace_bounds: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
    branch_bounds: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
    draft_picker: menus::DraftProjectPicker,
    flyout: Option<(Menu, usize)>,
    desktop_menu: menus::DesktopMenu,
    menu_anchor: Point<Pixels>,
    menu_scroll: ScrollHandle,
    follow_turn: bool,
    shown_turn: Option<(Id, bool)>,
    last_live_review: Option<std::time::Instant>,
    pending_patch: Option<u64>,
    linking: Option<u64>,
    window_title: String,
    panel: Option<Panel>,
    files: Vec<PathBuf>,
    tree_request_serial: Option<u64>,
    mention_paths: Vec<(PathBuf, bool)>,
    catalogs: HashMap<Id, composer::skill::Catalog>,
    pending_paths: Option<u64>,
    completion: Option<composer::Completion>,
    completion_dismissed: Option<(Id, char, usize)>,
    dismissed_prompts: HashMap<Id, Id>,
    recall: usize,
    docs: HashMap<Id, Document>,
    status: GitStatus,
    status_loaded: bool,
    checkout_branches: HashMap<PathBuf, String>,
    checkout_statuses: HashMap<PathBuf, GitStatus>,
    checkout_scripts: HashMap<PathBuf, Vec<(String, String)>>,
    diff: String,
    diff_page: usize,
    find_offset: usize,
    find: find::ThreadFind,
    diff_source: Option<WorkspaceAction>,
    review_repository: Option<PathBuf>,
    review_requests: HashMap<u64, ReviewRequest>,
    branches: Vec<LocalRef>,
    output: (String, String),
    scripts: Vec<(String, String)>,
    consoles: Vec<Console>,
    console: Option<Id>,
    focus: FocusHandle,
    area_focus: shortcuts::AreaFocus,
    timeline: ScrollHandle,
    timeline_layout: std::cell::Cell<Option<chat::TimelineLayout>>,
    sidebar_pane: Option<RetainedPaneHandle>,
    timeline_pane:
        std::cell::RefCell<Option<(RetainedPaneHandle, std::rc::Rc<std::cell::Cell<(f32, f32)>>)>>,
    diff_scroll: ScrollHandle,
    recording: Option<shortcuts::BindingId>,
    highlight: Option<Id>,
    highlight_line: Option<usize>,
    review_line: Option<String>,
    toast: Option<String>,
    scale_hint: Option<Task<()>>,
    draft_generation: u64,
    startup_path: Option<PathBuf>,
    quit_key: Option<actions::QuitPress>,
    closing: Option<PendingClose>,
    disconnected: bool,
    access_revoked: bool,
    disconnect_available: bool,
    disconnect_delay: Option<Task<()>>,
    resume_thread: Option<(Id, Id)>,
}

impl Workspace {
    fn new(
        mut client: Client,
        foreground: bool,
        path: Option<PathBuf>,
        popout: Option<popout::Origin>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let composer = cx.new(|cx| Self::composer_input(window, cx));
        let composer_focus = composer.read(cx).focus_handle(cx);
        let query = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Search commands, projects, and threads…")
        });
        let rename_input = cx.new(|cx| InputState::new(window, cx));
        cx.on_blur(
            &rename_input.read(cx).focus_handle(cx),
            window,
            |this, window, cx| {
                // The menu borrows focus, then dispatches Edit to this input.
                if app_menu::focused(window) {
                    return;
                }
                // Activating a different button or sidebar row cancels a header edit.
                // Sidebar edits commit on blur, even when changing threads.
                let cancel = matches!(this.renaming, Some((_, true)))
                    && (this
                        .area_focus
                        .navigation
                        .values()
                        .any(|h| h.is_focused(window))
                        || this.area_focus.project_filter.is_focused(window)
                        || this.area_focus.rows.focused_handle(window).is_some());
                this.finish_rename(!cancel, cx);
            },
        )
        .detach();
        let thread_search = thread_search::ThreadSearch::new(&client, window, cx);
        let settings_search = cx.new(|cx| InputState::new(window, cx).placeholder("Search"));
        cx.subscribe(&settings_search, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.preferences.search_changed();
            }
            cx.notify();
        })
        .detach();
        let focus = cx.focus_handle();
        cx.observe_window_appearance(window, |this, window, cx| {
            if this.preference("scheme", "") == "System" {
                let light = settings::system_light(window);
                if this.state.options.light != light && this.is_foreground(cx) {
                    this.state.options.light = light;
                    Theme::change(
                        if light {
                            ThemeMode::Light
                        } else {
                            ThemeMode::Dark
                        },
                        Some(window),
                        cx,
                    );
                    cx.notify();
                }
            }
        })
        .detach();
        cx.observe_window_activation(window, |this, window, cx| {
            this.github_prompt.activity();
            if !window.is_window_active() {
                if this.recent_threads.cancel() {
                    cx.notify();
                }
                if this.thread_drag.take().is_some() {
                    cx.notify();
                }
                if this.desktop_menu.open() {
                    this.menu = None;
                    this.flyout = None;
                    this.thread_selection.dismiss();
                    cx.notify();
                }
                if this.edit_menu.take().is_some() {
                    cx.notify();
                }
                this.stash_drawer.held = None;
            } else if this.settings == Some("Keybindings") {
                this.poll_keybindings();
                this.preferences.keys.refocused = this.recording;
                cx.notify();
            } else if this.settings == Some("Environments") && !this.state.links.is_empty() {
                this.request(Request::Link(api::LinkRequest::Refresh));
            }
        })
        .detach();
        #[cfg(feature = "capture")]
        if let Some(path) = std::env::var_os("G3_CAPTURE") {
            cx.spawn_in(window, async move |weak, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(2))
                    .await;
                let _ = weak.update_in(cx, |_, window, _| {
                    if let Err(error) = window.render_to_image().and_then(|img| Ok(img.save(path)?))
                    {
                        eprintln!("Cannot export window: {error:#}");
                    }
                });
            })
            .detach();
        }
        cx.subscribe_in(
            &query,
            window,
            |this, query, event: &InputEvent, win, cx| {
                if matches!(event, InputEvent::Focus)
                    && this.menu == Some(Menu::Models)
                    && query.read(cx).focus_handle(cx).is_focused(win)
                {
                    this.model_picker.search_focused();
                    cx.notify();
                }
                if matches!(event, InputEvent::Change) {
                    this.menu_navigated = false;
                    if matches!(this.menu, Some(Menu::Field(Field::Wake(_)))) {
                        this.custom_snooze.error = None;
                    }
                    let value = query.read(cx).value().to_string();
                    this.cursor = match this.menu {
                        Some(Menu::Projects) => this.draft_picker_cursor(&value),
                        _ => 0,
                    };
                    this.find_offset = 0;
                    // Keep the command list at its current offset until the
                    // user picks a result. Shorter lists clamp it during layout.
                    if this.menu != Some(Menu::Palette) {
                        this.menu_scroll.set_offset(Point::default());
                    }
                    if this.menu == Some(Menu::FilterProjects) && value.trim().is_empty() {
                        this.cursor = this.scope_cursor();
                    }
                    if this.menu == Some(Menu::Models) {
                        this.model_picker.reveal_search_caret();
                        if value.is_empty() {
                            this.focus_selected_model(cx);
                        }
                    }
                    this.search_changed(&value, cx);
                    this.folder_input(&value, win, cx);
                    if this.finding_thread() {
                        this.find_in_thread(&value, true);
                    }
                    if matches!(this.menu, Some(Menu::Palette | Menu::PaletteThread(..))) {
                        this.palette_search.changed(&value, cx);
                    }
                    cx.notify();
                }
            },
        )
        .detach();
        composer::rich::observe(&composer, window, cx);
        let composer_ws = cx.weak_entity();
        let draft_timer: std::rc::Rc<std::cell::RefCell<Option<Task<()>>>> = Default::default();
        window
            .subscribe(
                &composer,
                cx,
                move |_composer, event: &InputEvent, win, cx| {
                    let Some(ws_entity) = composer_ws.upgrade() else {
                        return;
                    };
                    if matches!(event, InputEvent::Focus | InputEvent::Blur) {
                        if win.viewport_size().width < px(640.) {
                            ws_entity.update(cx, |_, cx| cx.notify());
                        }
                        return;
                    }
                    if !matches!(event, InputEvent::Change) {
                        return;
                    }
                    let generation = ws_entity.update(cx, |this, cx| {
                        let prompt_size = this
                            .preference("prompt-size", "14")
                            .parse::<f32>()
                            .unwrap_or(14.)
                            .clamp(10., 28.);
                        let input = this.composer.read(cx);
                        let next = ComposerTextSummary::from_state(input, prompt_size);
                        let value = input.value();
                        let can_fast = next == this.composer_text_state
                            && this.recall == 0
                            && this.completion.is_none()
                            && this.completion_dismissed.is_none()
                            && this.review_preview.is_none()
                            && this.model_preview.is_none()
                            && this.skill_preview.is_none()
                            && this.stash_drawer.open.is_none()
                            && !value.contains(['@', '#', '/'])
                            && !composer::trigger::has_symbol(&value)
                            && !(this.sidebar
                                && this.selected_draft_preview.is_none()
                                && this.current().is_some_and(|t| t.unsent));
                        if can_fast
                            && let Some(id) = this.selected
                            && !this.replies.contains_key(&id)
                        {
                            this.edited_draft(cx);
                            return this.draft_generation;
                        }
                        let prev_recall = this.recall;
                        let had_completion = this.completion.is_some();
                        let had_stash = this.stash_drawer.open.is_some();
                        let had_preview = this.review_preview.is_some()
                            || this.model_preview.is_some()
                            || this.skill_preview.is_some();
                        if (next.height_tier != this.composer_text_state.height_tier
                            || next.content_height_px != this.composer_text_state.content_height_px
                            || next.has_newline != this.composer_text_state.has_newline
                            || next.code_only != this.composer_text_state.code_only)
                            && this.near_bottom()
                            && !this.finding_thread()
                        {
                            this.timeline.scroll_to_bottom();
                        }
                        let prev_unsent_preview = (this.sidebar
                            && this.selected_draft_preview.is_none())
                        .then(|| {
                            this.current()
                                .filter(|t| t.unsent)
                                .and_then(|t| this.draft_preview(t))
                        })
                        .flatten();
                        if this.recall > 0
                            && this
                                .messages
                                .iter()
                                .rev()
                                .filter(|m| {
                                    matches!(m.role, api::Role::User) && m.resumed_from.is_none()
                                })
                                .nth(this.recall - 1)
                                .is_none_or(|m| m.text != this.composer.read(cx).value().as_ref())
                        {
                            this.recall = 0;
                        }
                        this.suggest(true, cx);
                        this.edited_draft(cx);
                        let generation = this.draft_generation;
                        let prev = std::mem::replace(&mut this.composer_text_state, next);
                        let unsent_preview_changed = this.sidebar
                            && this.selected_draft_preview.is_none()
                            && this.current().is_some_and(|t| t.unsent)
                            && prev_unsent_preview
                                != this.current().and_then(|t| this.draft_preview(t));
                        if prev != this.composer_text_state
                            || had_completion
                            || this.completion.is_some()
                            || had_stash
                            || had_preview
                            || this.recall != prev_recall
                            || unsent_preview_changed
                        {
                            cx.notify();
                        }
                        generation
                    });
                    let weak = composer_ws.clone();
                    *draft_timer.borrow_mut() = Some(win.spawn(cx, async move |cx| {
                        cx.background_executor()
                            .timer(std::time::Duration::from_millis(400))
                            .await;
                        let _ = weak.update(cx, |this, _| {
                            if this.draft_generation == generation {
                                this.save_draft();
                            }
                        });
                    }));
                },
            )
            .detach();
        cx.spawn_in(window, async move |weak, cx| {
            let mut minute = now() / 60;
            let mut delay = std::time::Duration::from_secs(5);
            loop {
                cx.background_executor().timer(delay).await;
                let next_minute = now() / 60;
                let minute_changed = next_minute != minute;
                minute = next_minute;
                let Ok(next_delay) = weak.update_in(cx, |this, window, cx| {
                    let foreground = !this.client.chooser && this.is_foreground(cx);
                    let balancing = this.balance_polling(cx);
                    if foreground || balancing {
                        this.poll_host_load(window, balancing);
                    }
                    if !foreground {
                        return std::time::Duration::from_secs(5);
                    }
                    if balancing && this.retry_draft_routing(window, cx) {
                        return std::time::Duration::from_secs(5);
                    }
                    this.refresh_visible_git(window, cx);
                    this.poll_turn_review(window);
                    if this.loaded && this.poll_keybindings() {
                        cx.notify();
                    }
                    this.maintain(window);
                    this.check_github_prompt(window, cx);
                    let active_tick = this.settings == Some("Sharing & access")
                        || this.settings == Some("Diagnostics")
                        || this.settings == Some("Keybindings")
                        || this.details_open()
                        || (this.sidebar && this.consoles.iter().any(|c| c.process.is_some()))
                        || !this.setting_up.is_empty()
                        || this.state.threads.iter().any(|t| t.has_live_provider())
                        || (this.sidebar
                            && this.other_hosts(cx).iter().any(|(_, view)| {
                                view.state.threads.iter().any(|t| t.has_live_provider())
                            }))
                        || matches!(this.menu, Some(Menu::Field(Field::Wake(_))));
                    if this.settings == Some("Sharing & access")
                        || (this.sidebar && this.consoles.iter().any(|c| c.process.is_some()))
                        || (minute_changed
                            && (this.sidebar
                                || this
                                    .current()
                                    .is_some_and(|t| t.section == Section::Snoozed)
                                || matches!(this.menu, Some(Menu::Snooze(_)))))
                        || !this.setting_up.is_empty()
                        || this.state.threads.iter().any(|t| t.has_live_provider())
                        || (this.sidebar
                            && this.other_hosts(cx).iter().any(|(_, view)| {
                                view.state.threads.iter().any(|t| t.has_live_provider())
                            }))
                        || (matches!(this.menu, Some(Menu::Field(Field::Wake(_))))
                            && this.custom_snooze.calendar_changed())
                    {
                        cx.notify();
                    }
                    if active_tick {
                        std::time::Duration::from_secs(1)
                    } else {
                        std::time::Duration::from_secs(5)
                    }
                }) else {
                    break;
                };
                delay = next_delay;
            }
        })
        .detach();
        let target_thread = if foreground && !client.chooser {
            path.as_deref()
                .and_then(|p| p.to_str())
                .filter(|s| s.starts_with("g3code://"))
                .and_then(composer::thread::link_id)
        } else {
            None
        };
        // A pop-out's snapshot must follow any draft writes already queued
        // on the main connection, even on an embedded server.
        let initial = (!client.chooser && popout.is_none())
            .then(|| {
                client
                    .local
                    .as_ref()
                    .map(|server| server.initial_snapshot_and_history(target_thread))
            })
            .flatten();
        if !client.chooser && initial.is_none() {
            let _ = client.send(Request::Snapshot);
        }
        let rx = client.rx.clone();
        cx.spawn_in(window, async move |weak, cx| {
            while let Ok(event) = rx.recv().await {
                let mut delayed = Vec::new();
                if weak
                    .update_in(cx, |this, window, cx| {
                        let previous = (!this.is_foreground(cx)).then(|| window.focused(cx));
                        let mut changed = this.receive(event, &mut delayed, window, cx);
                        for _ in 0..63 {
                            if !delayed.is_empty() {
                                break;
                            }
                            let Ok(event) = rx.try_recv() else {
                                break;
                            };
                            changed |= this.receive(event, &mut delayed, window, cx);
                        }
                        if !this.is_foreground(cx) {
                            if let Some(Some(focus)) = previous
                                && !focus.is_focused(window)
                            {
                                focus.focus(window, cx);
                            }
                            if changed {
                                this.refresh_foreground(cx);
                            }
                        }
                        if changed {
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
                // Backpressure outside the GPUI update. Deliver the entire
                // event in order before reading more from the shared socket.
                for (sender, event) in delayed {
                    let _ = sender.send(event).await;
                }
            }
        })
        .detach();
        let device_theme = cx.global::<settings::DeviceTheme>().clone();
        let sidebar_width = Self::load_sidebar_width(&client).unwrap_or(256.);
        let state = api::Snapshot::default();
        let mut ws = Self {
            host_id: cx.entity_id(),
            sidebar: popout.is_none(),
            popout,
            popouts: Default::default(),
            environment_key: client.environment_key(),
            device_theme,
            thread_defaults: cx.global::<settings::ThreadDefaults>().clone(),
            host_theme: Default::default(),
            host_sidebar: Default::default(),
            catalog: locale::Catalog::default(),
            github_prompt: github_prompt::Prompt::new(&client),
            resources: host_pressure::ResourceState::load(&client, cx),
            model_history: model_history::ModelHistory::load(&client),
            panel_state: panels::PanelState::load(&client),
            client,
            media: None,
            removing_image: None,
            review_preview: None,
            model_preview: None,
            skill_preview: None,
            skill_hover: None,
            html_expanded: None,
            inbox: None,
            workflows: None,
            pull_preview: None,
            branch_pull: None,
            pr_checkout: None,
            link_checkout: None,
            change_draft: None,
            push_review: None,
            pull_avatars: Default::default(),
            preferences: Default::default(),
            binding_file: Default::default(),
            model_picker: Default::default(),
            multiple_models: HashMap::new(),
            parked_worktrees: HashMap::new(),
            folders: Default::default(),
            custom_snooze: Default::default(),
            move_thread: Default::default(),
            transfer: Default::default(),
            routed_moves: Default::default(),
            sidebar_requests: Default::default(),
            host_requests: Default::default(),
            project_sources: Default::default(),
            project_return: None,
            back_menu: Vec::new(),
            backdrop: backdrop::Backdrop::new(window),
            maximized: window.is_maximized(),
            hint: None,
            thread_hint: Default::default(),
            device_sidebar: cx.global::<sidebar::device::DeviceSidebar>().clone(),
            group_dialog: Default::default(),
            thread_selection: Default::default(),
            recent_threads: Default::default(),
            thread_drag: None,
            attachment_transfers: Default::default(),
            settled_page: None,
            after_new: None,
            creating: HashMap::new(),
            transfers: HashMap::new(),
            retire_drafts: HashMap::new(),
            retiring_drafts: HashMap::new(),
            terminal_state: Default::default(),
            drafts: HashMap::new(),
            replies: HashMap::new(),
            citations: Default::default(),
            queue: Default::default(),
            stash_drawer: Default::default(),
            reply_highlight: None,
            reply_details: None,
            selected_draft_preview: None,
            opening: HashMap::new(),
            recovery: Vec::new(),
            uncertain: HashMap::new(),
            rewinding: HashMap::new(),
            submissions: HashMap::new(),
            setting_up: HashMap::new(),
            dismissed_provider_setup: HashSet::new(),
            dismissed_provider_failures: HashSet::new(),
            dismissed_thread_errors: HashSet::new(),
            state,
            loaded: false,
            recovered_drafts: false,
            composer_text_state: ComposerTextSummary::default(),
            composer_focus,
            selected: None,
            pending: None,
            project_drafts: HashMap::new(),
            navigation: Default::default(),
            messages: vec![],
            expanded: HashSet::new(),
            expanded_prompts: HashSet::new(),
            tall_prompts: HashSet::new(),
            prompt_preview: None,
            copied_messages: HashMap::new(),
            questions: HashMap::new(),
            answer_drafts: HashMap::new(),
            expanded_statuses: HashSet::new(),
            attachments: HashMap::new(),
            selection: Default::default(),
            composer,
            query,
            thread_search,
            renaming: None,
            rename_host: None,
            rename_input,
            title_bounds: Default::default(),
            settings_search,
            matches: vec![],
            search: Default::default(),
            jump: None,
            jump_line: 0,
            menu: None,
            branch_copy: None,
            edit_menu: None,
            selected_labels: None,
            cursor: 0,
            menu_navigated: false,
            select_nav: Default::default(),
            palette_search: Default::default(),
            settings: None,
            welcome: false,
            sidebar_drawer: false,
            sidebar_width,
            title_press: None,
            resizing: false,
            folded: HashSet::new(),
            thread_undo: sidebar::undo::ThreadUndo::for_window(cx),
            project_filter: Vec::new(),
            picker_projects: Vec::new(),
            composer_bounds: Default::default(),
            compact_composer: Default::default(),
            composer_scroll_collapsed: Default::default(),
            side_choices: Default::default(),
            model_bounds: Default::default(),
            permissions_bounds: Default::default(),
            host_bounds: Default::default(),
            workspace_bounds: Default::default(),
            branch_bounds: Default::default(),
            draft_picker: Default::default(),
            flyout: None,
            desktop_menu: Default::default(),
            menu_anchor: point(px(0.), px(0.)),
            menu_scroll: ScrollHandle::new(),
            follow_turn: false,
            shown_turn: None,
            last_live_review: None,
            pending_patch: None,
            linking: None,
            window_title: "G3 Code".into(),
            panel: None,
            files: vec![],
            tree_request_serial: None,
            mention_paths: vec![],
            catalogs: HashMap::new(),
            pending_paths: None,
            completion: None,
            completion_dismissed: None,
            dismissed_prompts: HashMap::new(),
            recall: 0,
            docs: HashMap::new(),
            status: Default::default(),
            status_loaded: false,
            checkout_branches: HashMap::new(),
            checkout_statuses: HashMap::new(),
            checkout_scripts: HashMap::new(),
            diff: String::new(),
            diff_page: 0,
            find_offset: 0,
            find: Default::default(),
            diff_source: None,
            review_repository: None,
            review_requests: HashMap::new(),
            branches: vec![],
            output: Default::default(),
            scripts: vec![],
            consoles: vec![],
            console: None,
            focus,
            area_focus: shortcuts::AreaFocus::new(window, cx),
            timeline: ScrollHandle::new(),
            timeline_layout: Default::default(),
            sidebar_pane: None,
            timeline_pane: Default::default(),
            diff_scroll: ScrollHandle::new(),
            recording: None,
            highlight: None,
            highlight_line: None,
            review_line: None,
            toast: None,
            scale_hint: None,
            draft_generation: 0,
            startup_path: path,
            quit_key: None,
            closing: None,
            disconnected: false,
            access_revoked: false,
            disconnect_available: false,
            disconnect_delay: None,
            resume_thread: None,
        };
        if ws.popout.is_some() {
            ws.model_history.for_window();
            ws.recovered_drafts = true;
        }
        if let Some((snapshot, preloaded_history)) = initial {
            ws.apply_snapshot(
                snapshot,
                false,
                foreground,
                preloaded_history,
                true,
                window,
                cx,
            );
        } else {
            ws.device_theme.apply(&mut ws.state.options, window);
            let mode = if ws.state.options.light {
                ThemeMode::Light
            } else {
                ThemeMode::Dark
            };
            if foreground && Theme::global(cx).mode != mode {
                Theme::change(mode, Some(window), cx);
            }
        }
        if foreground && ws.selected.is_none() {
            ws.focus.focus(window, cx);
        }
        ws
    }

    fn request(&mut self, req: Request) {
        use g3_server::transport::pairing::Scope;
        // Navigation refreshes these in the background. A restricted
        // connection may have neither file nor terminal access.
        if matches!(req, Request::Terminals(_)) && !self.has_scope(Scope::TerminalRead)
            || matches!(
                req,
                Request::Workspace(_, WorkspaceAction::Status)
                    | Request::RefreshProjectFile(_)
                    | Request::ProjectSources
                    | Request::SourceTools
            ) && !self.has_scope(Scope::Read)
        {
            return;
        }
        if let Err(e) = self.client.send(req) {
            self.toast = Some(format!("Cannot contact the server. {e}"));
        }
    }
    fn current(&self) -> Option<&api::Thread> {
        self.state
            .threads
            .iter()
            .find(|t| Some(t.id) == self.selected)
    }

    // Imported and moved conversations can share a directory with a checkout
    // without having chosen its branch. Keep search and visible metadata in sync.
    fn thread_branch(&self, thread: &api::Thread) -> Option<&str> {
        if !thread.has_checkout_selection() {
            return None;
        }
        self.checkout_branches
            .get(&thread.cwd)
            .map(String::as_str)
            .filter(|branch| !branch.is_empty())
    }
    fn project_name(&self, id: Option<Id>) -> String {
        self.state
            .projects
            .iter()
            .find(|p| Some(p.id) == id)
            .map(|p| p.name.clone())
            .unwrap_or_else(|| "No project".into())
    }
    pub(in crate::ui) fn sync_composer_text_state(&mut self, cx: &App) {
        let prompt_size = self
            .preference("prompt-size", "14")
            .parse::<f32>()
            .unwrap_or(14.)
            .clamp(10., 28.);
        self.composer_text_state =
            ComposerTextSummary::from_state(self.composer.read(cx), prompt_size);
    }
    fn edited_draft(&mut self, cx: &App) {
        self.review_preview = None;
        self.model_preview = None;
        self.skill_preview = None;
        self.stash_drawer.open = None;
        self.draft_generation += 1;
        if let Some(id) = self.selected {
            self.retire_drafts.remove(&id);
            self.drafts.insert(
                id,
                LocalDraft {
                    text: self.reply_prompt(id, &self.composer.read(cx).value()),
                    saving: None,
                },
            );
        }
    }
    fn files_changed(&mut self, id: Id, cx: &App) {
        if self.answer_drafts.contains_key(&id) {
            self.draft_generation += 1;
            return;
        }
        if self
            .selected
            .is_some_and(|thread| self.queue_owner(thread) == id)
            && self.near_bottom()
            && !self.finding_thread()
        {
            self.timeline.scroll_to_bottom();
        }
        if self.queue.input(id).is_some() {
            self.draft_generation += 1;
            return;
        }
        if self.selected == Some(id) {
            self.edited_draft(cx);
        } else if let Some(thread) = self.state.threads.iter().find(|t| t.id == id) {
            let draft = self.drafts.entry(id).or_insert_with(|| LocalDraft {
                text: thread.draft.clone(),
                saving: None,
            });
            draft.saving = None;
            self.draft_generation += 1;
        } else {
            self.detach_workspace(id, true, cx);
            return;
        }
        self.save_draft_for(id);
    }
    fn add_file(&mut self, id: Id, path: PathBuf, cx: &App) {
        let thread = self.draft_thread(id);
        let Some(thread) = self.state.threads.iter().find(|t| t.id == thread) else {
            // The originating queued editor or thread closed while the file picker was open.
            return;
        };
        let path = thread.cwd.join(path);
        let files = self.attachments.entry(id).or_default();
        if files.contains(&path) {
            return;
        }
        if files.len() >= 100 {
            self.toast = Some("Attach up to 100 files per prompt.".into());
            return;
        }
        files.push(path);
        self.files_changed(id, cx);
    }
    fn save_draft(&mut self) {
        if let Some(id) = self.selected {
            self.save_draft_for(id);
        }
    }
    fn save_draft_for(&mut self, id: Id) {
        if self.queue.input(id).is_some() {
            // Tokens can trigger the ordinary draft helpers as well. They
            // belong to the edit until the user explicitly updates it.
            self.drafts.remove(&id);
            return;
        }
        if (self.disconnected && self.can_operate_threads())
            || self.submissions.values().any(|s| s.0 == id)
        {
            return;
        }
        if let Some(d) = self.drafts.get_mut(&id)
            && d.saving.is_none()
        {
            match self.client.send(Request::Edit(
                id,
                Edit::Compose(
                    d.text.clone(),
                    self.attachments.get(&id).cloned().unwrap_or_default(),
                ),
            )) {
                Ok(key) => d.saving = Some(key),
                Err(e) => self.toast = Some(e.to_string()),
            }
        }
    }
    fn detach_workspace(&mut self, id: Id, removed: bool, cx: &App) {
        self.clear_workspace(id, removed, false, cx);
    }
    fn clear_workspace(&mut self, id: Id, removed: bool, keep_terminal: bool, cx: &App) {
        self.parked_worktrees.remove(&id);
        if removed {
            self.multiple_models.remove(&id);
            self.thread_selection.remove(id);
            self.preserve_queue_edit(id, cx);
        }
        self.forget_panels(id);
        self.forget_side(id);
        let doc = self.docs.remove(&id);
        let document = doc.filter(|d| d.dirty(cx) || d.reviewing(cx)).map(
            |d| serde_json::json!({"path":d.path,"text":d.editor.read(cx).value().to_string(),"comment":d.review_text(cx)}),
        );
        let draft = if removed {
            self.model_history.clear_draft(id);
            self.replies.remove(&id);
            self.drafts.remove(&id).map(|d| d.text)
        } else {
            None
        };
        let files = if removed {
            self.attachments.remove(&id).unwrap_or_default()
        } else {
            Vec::new()
        };
        let pending = if removed {
            self.uncertain.remove(&id).unwrap_or_default()
        } else {
            vec![]
        };
        let diff_comment = self.take_diff_comment(id, cx);
        if document.is_some()
            || diff_comment.is_some()
            || draft.is_some()
            || !files.is_empty()
            || !pending.is_empty()
        {
            let data = serde_json::json!({
                "thread":id,"draft":draft,"files":files,"document":document,
                "diff_comment":diff_comment,"unacknowledged":pending
            });
            self.recover_local_work(id, data);
        }
        if !keep_terminal {
            self.consoles.retain(|term| term.thread != id);
        }
        if removed {
            self.forget_question(id);
        }
        if self.selected == Some(id) {
            self.pull_preview = None;
            self.branch_pull = None;
            self.pending_patch = None;
            self.shown_turn = None;
            self.files.clear();
            self.mention_paths.clear();
            self.catalogs.clear();
            self.pending_paths = None;
            self.model_preview = None;
            self.skill_preview = None;
            self.completion = None;
            self.completion_dismissed = None;
            self.matches.clear();
            self.scripts.clear();
            self.branches.clear();
            if !keep_terminal || self.panel != Some(Panel::Terminal) {
                self.panel = None;
            }
            self.menu = None;
            if !keep_terminal {
                self.console = None;
            }
            self.status = Default::default();
            self.status_loaded = false;
            if removed {
                self.selected = None;
                self.messages.clear();
            }
        }
    }
    fn recover_local_work(&mut self, id: Id, data: serde_json::Value) {
        let dir = &self.client.recovery_dir;
        let path = dir.join(format!("{}-{}.json", id, Id::new_v4()));
        let result = (|| -> anyhow::Result<()> {
            let mut folder = std::fs::DirBuilder::new();
            let mut file = std::fs::File::options();
            #[cfg(unix)]
            {
                use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
                folder.mode(0o700);
                file.mode(0o600);
            }
            folder.recursive(true).create(dir)?;
            let output = file.create_new(true).write(true).open(&path)?;
            serde_json::to_writer_pretty(&output, &data)?;
            output.sync_all()?;
            Ok(())
        })();
        self.toast = Some(match result {
            Ok(()) => format!("Unsaved work recovered in {}", path.display()),
            Err(e) => {
                self.recovery.push(data.to_string());
                format!(
                    "Recovery file failed ({e}). Copy unsaved work from the command palette before quitting."
                )
            }
        });
    }
    fn receive(
        &mut self,
        reply: g3_server::transport::Reply,
        delayed: &mut Vec<popout::Delivery>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let reply = if self.popout.is_none() {
            let Some(reply) = self.popouts.forward(reply, &self.state, delayed) else {
                return false;
            };
            reply
        } else {
            reply
        };
        let mut event = reply.event;
        self.receive_answer(reply.serial, &event);
        if self.receive_reader(reply.serial, &mut event) {
            return true;
        }
        if self.receive_skill_text(reply.serial, &event, window, cx) {
            return true;
        }
        if matches!(event, api::Event::Disconnected(_)) {
            self.attachment_transfers.disconnected();
        }
        if self.host_requests.receive(reply.serial, &mut event) {
            return false;
        }
        if let Some(serial) = reply.serial {
            if self.sidebar_requests.remove(&serial)
                && let api::Event::Error(reason) = &event
                && !self.is_foreground(cx)
            {
                let label = format!("{} · {reason}", self.desktop_host_name(cx));
                settings::Desktop::foreground(cx).update(cx, |view, cx| {
                    view.toast = Some(label);
                    cx.notify();
                });
            }
            if self.linked_checkout_reply(serial, &event, cx) {
                return true;
            }
            if let Some((_, url)) = self.pr_checkout.take_if(|(key, _)| *key == serial) {
                let still_viewing = self
                    .inbox
                    .as_ref()
                    .is_some_and(|i| i.selected.as_ref() == Some(&url));
                match &event {
                    api::Event::Thread(t) if still_viewing => {
                        self.inbox = None;
                        self.pending = Some(t.id);
                        self.project_drafts.insert(t.project, t.id);
                    }
                    api::Event::Error(reason) if still_viewing => {
                        if let Some(p) = self.inbox.as_mut().and_then(|i| i.preview.as_mut()) {
                            p.error = Some(reason.clone());
                        }
                        return true;
                    }
                    api::Event::Thread(_) => self
                        .temporary_notice("Pull request checked out in a new thread.".into(), cx),
                    _ => {}
                }
            }
            if let Some((id, _)) = self.creating.remove(&serial)
                && let api::Event::Error(reason) = &event
            {
                self.pending.take_if(|pending| *pending == id);
                self.after_new.take_if(|(draft, ..)| *draft == id);
                self.model_history.clear_draft(id);
                self.project_drafts.retain(|_, draft| *draft != id);
                self.fail_pending_host_switch(Some(id), reason.clone(), window, cx);
            }
            if self.retiring_drafts.remove(&serial).is_some() {
                self.refresh_foreground(cx);
            }
            if let Some(moved) = self.transfers.remove(&serial) {
                if matches!(&event, api::Event::Thread(t) if moved.expected.matches(t)) {
                    self.finish_host_transfer(moved, window, cx);
                } else {
                    self.refresh_foreground(cx);
                }
            }
        }
        if let Some(serial) = reply.serial
            && (self.completion_result(serial, &mut event, cx)
                || self.search_reply(serial, &event, cx))
        {
            return true;
        }
        self.queue_response(reply.serial, &event, window, cx);
        if self.receive_message_search(reply.serial, &event, cx) {
            return true;
        }
        if self.transfer_reply(reply.serial, &event, window, cx)
            || self.move_thread_reply(reply.serial, &event, window, cx)
        {
            return true;
        }
        // A listing for a previously shown root can arrive while another
        // folder is open. Do not replace either the rows or their actions.
        if matches!(
            event,
            api::Event::Workspace(
                _,
                WorkspaceResult::Paths { .. } | WorkspaceResult::ExplorerPaths { .. }
            )
        ) && self.tree_request_serial != reply.serial
        {
            return false;
        }
        let restoring = self.restored_tab_reply(
            reply.serial,
            match &event {
                api::Event::Error(reason) => Some(reason),
                _ => None,
            },
        );
        if restoring == Some(false) {
            return false;
        }
        let file_mode = match self.file_open_reply(reply.serial, &mut event, cx) {
            panels::FileOpenReply::Proceed(mode) => mode,
            panels::FileOpenReply::Handled => return true,
            panels::FileOpenReply::Ignore => return false,
        };
        if self.detail_git_reply(reply.serial, &event, cx)
            || self.change_reply(reply.serial, &event, window, cx)
        {
            return true;
        }
        if self.generator_response(reply.serial, &event, window, cx) {
            return true;
        }
        if self.link_response(reply.serial, &event, window, cx) {
            return true;
        }
        if self.discovery_reply(reply.serial, &event, window, cx) {
            return true;
        }
        self.cleanup_response(reply.serial, &event);
        self.project_removal_response(reply.serial, &event);
        if self.tracked_response(reply.serial, &event, window, cx) {
            return true;
        }
        self.receive_side(reply.serial, &event, window, cx);
        self.schedule_response(reply.serial, &event);
        if let Some(serial) = reply.serial {
            if let Some(request) = self.review_requests.remove(&serial) {
                if request.patch {
                    if self.pending_patch != Some(serial) {
                        return false;
                    }
                    self.pending_patch = None;
                    if request.visible && self.panel != Some(Panel::Diff) {
                        self.shown_turn = None;
                        return false;
                    }
                }
                if request.repository != self.review_repository {
                    return false;
                }
            }
            if self.runtime_response(serial, &event, cx) {
                return true;
            }
            if self.publish_response(serial, &event, cx) {
                return true;
            }
            if self.preview_response(serial, &event, cx) {
                return true;
            }
            if self.folder_response(serial, &event, window, cx) {
                return true;
            }
            if self.workflow_reply(serial, &event, window, cx) {
                return true;
            }
            self.organization_reply(serial, &event, window, cx);
            if let Some(inbox) = &mut self.inbox
                && inbox.pending.remove(&serial)
            {
                match event {
                    api::Event::Inbox(id, rows) => {
                        inbox.rows.extend(rows.into_iter().map(|row| (id, row)));
                        self.load_linked_avatars(cx);
                    }
                    api::Event::Error(err) => inbox.error = Some(err),
                    _ => {}
                }
                return true;
            }
            if self.linking == Some(serial) {
                self.linking = None;
                if let api::Event::Workspace(id, WorkspaceResult::Linked(pull)) = &event
                    && self.menu == Some(Menu::Field(Field::LinkPull(*id)))
                {
                    self.act(Act::Dismiss, window, cx);
                    if self.selected == Some(*id) && self.panel != Some(Panel::Linked) {
                        self.inspect_pull(pull.url.clone());
                    }
                }
            }
            if self.settings_response(serial, &event) {
                return true;
            }
            self.rewinding.remove(&serial);
            self.stash_drawer.restoring.remove(&serial);
            if let Some(id) = self.opening.remove(&serial)
                && matches!(event, api::Event::Error(_))
            {
                self.consoles.retain(|t| t.id != id);
                if self.console == Some(id) {
                    self.console = self.next_terminal();
                    self.focus_composer(window, cx);
                }
            }
            if let Some((&id, d)) = self
                .drafts
                .iter_mut()
                .find(|(_, d)| d.saving == Some(serial))
            {
                if matches!(&event,api::Event::Thread(t) if t.id==id && t.draft==d.text) {
                    self.drafts.remove(&id);
                } else {
                    d.saving = None;
                    if self
                        .retire_drafts
                        .get(&id)
                        .is_some_and(|expected| expected.text == d.text)
                        && let Some(expected) = self.retire_drafts.remove(&id)
                    {
                        self.retire_transferred_draft(id, expected, window, cx);
                    }
                }
            }
            if let Some(id) = self.popouts.waiting.remove(&serial)
                && !self.drafts.contains_key(&id)
                && matches!(&event,api::Event::Thread(t) if t.id==id)
            {
                self.pop_out(id, window, cx);
            }
            if let Some(pending) = self.closing.take_if(|p| p.serial == serial)
                && pending.generation == self.draft_generation
                && let api::Event::Snapshot(snapshot) = &event
                && self.is_foreground(cx)
                && self.drafts.is_empty()
                && self.unsaved_queue(cx).is_none()
                && self.submissions.is_empty()
                && self.rewinding.is_empty()
                && self.docs.iter().all(|(id, doc)| {
                    doc.saving.is_none()
                        && pending.documents.get(id) == Some(&doc.editor.read(cx).value())
                })
            {
                // The reply can overtake a scheduled turn's broadcast.
                let started = self.popout.is_none()
                    && !matches!(
                        self.client.endpoint,
                        Some(crate::client::Endpoint::Direct(_))
                    )
                    && snapshot
                        .threads
                        .iter()
                        .any(|thread| thread.has_live_provider());
                if !pending.confirmed_running && (started || self.desktop_running_agents(cx)) {
                    self.show_menu(
                        Menu::ConfirmQuit {
                            restart: pending.restart,
                        },
                        window,
                        cx,
                    );
                } else if self.desktop_ready_to_close(window, cx) {
                    self.finish_quit(true, pending.restart, window, cx);
                }
                return true;
            }
            self.file_save_reply(serial, &event, window, cx);
        }
        if let Some(serial) = reply.serial
            && let Some((id, text, files, background)) = self.submissions.remove(&serial)
        {
            if let actions::AfterSend::Backup(reason) = &background {
                if let api::Event::Error(message) = &event {
                    self.keep_failed_prompt(id, &text, &files, message);
                    event = api::Event::Ok;
                } else {
                    self.pulse_stash(id, cx);
                    self.toast = Some(format!("{reason} Saved a copy in Stash."));
                }
            } else if !matches!(background, actions::AfterSend::Store)
                && !matches!(event, api::Event::Error(_) | api::Event::Disconnected(_))
            {
                self.github_prompt.sent();
            }
            self.setting_up.remove(&id);
            if let actions::AfterSend::Models(submitted) = &background {
                self.finish_model_batch(id, submitted, &text, &files, &mut event, cx);
            }
            // The visible draft is already the *next* prompt. An acknowledgement
            // must leave it intact, even when it repeats the same text or files.
            if matches!(event, api::Event::Error(_)) {
                let draft = self.drafts.entry(id).or_insert_with(|| LocalDraft {
                    text: String::new(),
                    saving: None,
                });
                draft.text = Self::merge_prompts(&text, &draft.text);
                draft.saving = None;
                let restored = draft.text.clone();
                let restored = self.load_reply(id, restored);
                let attached = self.attachments.entry(id).or_default();
                for path in files.into_iter().rev() {
                    if !attached.contains(&path) {
                        attached.insert(0, path);
                    }
                }
                self.draft_generation += 1;
                if self.selected == Some(id) {
                    self.composer.update(cx, |s, cx| {
                        s.set_value(self.draft_content(restored), window, cx)
                    });
                    self.sync_composer_text_state(cx);
                } else {
                    self.restore_side_input(id, restored, window, cx);
                }
                if !self.state.threads.iter().any(|t| t.id == id) {
                    self.detach_workspace(id, true, cx);
                } else if self.selected == Some(id)
                    && self.has_scope(g3_server::transport::pairing::Scope::Read)
                    && matches!(&event,api::Event::Error(error) if error=="Workspace folder is missing")
                {
                    self.request(Request::Workspace(id, WorkspaceAction::Status));
                    event = api::Event::Ok;
                }
            } else if self.selected == Some(id) {
                self.timeline.scroll_to_bottom();
                if self.composer.read(cx).value().is_empty()
                    && !self.attachments.get(&id).is_some_and(|f| !f.is_empty())
                {
                    match background {
                        actions::AfterSend::New => {
                            self.new_thread(self.current().and_then(|t| t.project), window, cx)
                        }
                        actions::AfterSend::RepeatWorkspace { plan, checkout } => {
                            let project = self.current().and_then(|t| t.project);
                            self.create_configured_draft(project, checkout, None, None, plan);
                        }
                        actions::AfterSend::Next(Some(host), next) => {
                            self.act(Act::HostThread(host, next), window, cx)
                        }
                        actions::AfterSend::Next(None, next)
                            if self
                                .state
                                .threads
                                .iter()
                                .any(|t| t.id == next && t.section != Section::Archived) =>
                        {
                            self.act(Act::Open(next), window, cx)
                        }
                        _ => {}
                    }
                }
            }
            self.save_draft_for(id);
        }
        use api::Event as E;
        if let E::History(id, messages) = &event
            && !self.disconnected
            && matches!(
                self.client.endpoint,
                Some(crate::client::Endpoint::Ssh { .. })
            )
        {
            self.reconcile_ssh_sends(*id, messages);
        }
        let refresh = matches!(event, E::Resync(..));
        let mut reconnected = false;
        let event = if let E::Resync(state, questions) = event {
            if self.disconnected
                && matches!(
                    self.client.endpoint,
                    Some(crate::client::Endpoint::Ssh { .. })
                )
            {
                self.disconnected = false;
                self.disconnect_delay = None;
                self.disconnect_available = false;
                self.toast = Some("SSH reconnected.".into());
                reconnected = true;
                settings::Desktop::sidebar_membership_changed(true, cx);
            }
            let pending: HashSet<_> = questions.iter().map(|q| q.id).collect();
            let closed: Vec<_> = self
                .questions
                .values()
                .filter(|q| !pending.contains(&q.id))
                .map(|q| q.thread)
                .collect();
            for id in closed {
                if let Some(thread) = state
                    .threads
                    .iter()
                    .find(|t| t.id == id && !t.has_live_provider())
                {
                    self.close_unanswered(thread, window, cx);
                } else {
                    self.forget_question(id);
                }
            }
            for q in questions {
                self.open_question(q, window, cx);
            }
            E::Snapshot(state)
        } else {
            event
        };
        match event {
            E::UnusedWorktrees(_) | E::RemovedWorktree(_) => {}
            E::WorkflowChanged => self.workflow_send(WorkflowRequest::List),
            E::Workflows(_) | E::WorkflowFile { .. } | E::WorkflowResult(_) => {}
            E::SettingUp {
                thread,
                prompt,
                stage,
                labels,
                details,
            } => {
                if let Some(job) = self.setting_up.get_mut(&thread)
                    && job.prompt == prompt
                {
                    job.stage = stage;
                    job.labels = labels;
                    job.info = details;
                }
            }
            E::HostResources(sample) => {
                return self.receive_resources_changed(reply.serial, sample);
            }
            E::Snapshot(state) => {
                let foreground = self.is_foreground(cx);
                self.apply_snapshot(state, refresh, foreground, None, false, window, cx);
                if reconnected {
                    self.resume_ssh_drafts();
                }
            }
            E::Stash(prompts) => {
                if prompts.is_empty() {
                    self.stash_drawer.open = None;
                }
                self.state.stash = prompts;
            }
            E::Rewound(id, prompt) => {
                // Keep input and picker results arriving after rewind was confirmed.
                self.attachments.entry(id).or_default().extend(prompt.files);
                let mut text = prompt.text;
                if let Some(draft) = self.drafts.get(&id)
                    && !draft.text.is_empty()
                {
                    text = Self::merge_prompts(&text, &draft.text);
                }
                if self.selected == Some(id) {
                    let body = self.load_reply(id, text);
                    self.replace_draft(body, window, cx);
                    self.request(Request::History(id));
                } else {
                    self.drafts.insert(id, LocalDraft { text, saving: None });
                    self.save_draft_for(id);
                }
            }
            E::ProjectSources {
                root,
                github,
                github_unknown,
            } => {
                self.project_sources.root = Some(root);
                self.project_sources.github = github;
                self.project_sources.github_unknown = github_unknown;
            }
            E::AutoPulled(project) => {
                if self.current().is_some_and(|thread| {
                    thread.project == Some(project)
                        && self
                            .state
                            .projects
                            .iter()
                            .any(|p| p.id == project && p.path == thread.cwd)
                }) {
                    self.workspace(WorkspaceAction::Status);
                }
            }
            E::Project(project) | E::CreatedProject(project, _) => {
                let id = project.id;
                if !self.state.projects.iter().any(|p| p.id == id) {
                    self.state.projects.push(project);
                    self.normalize_project_filters();
                }
                self.settings = None;
                self.new_thread(Some(id), window, cx);
            }
            E::PromptSuggestion(id, suggestion) => {
                if let Some(suggestion) = suggestion {
                    self.state.suggestions.insert(id, suggestion);
                } else {
                    self.state.suggestions.remove(&id);
                }
            }
            E::Thread(thread) => {
                let mut thread = *thread;
                thread.selection.resolve_model(&self.state.providers);
                let id = thread.id;
                if self
                    .state
                    .threads
                    .iter()
                    .any(|t| t.id == id && t.revision > thread.revision)
                {
                    return false;
                }
                if thread.running {
                    self.state.suggestions.remove(&id);
                    self.dismissed_prompts.remove(&id);
                    self.model_history.accepted(id, &thread.selection);
                }
                let previous = self.state.threads.iter().find(|t| t.id == id);
                // An idle model change from another client follows the server
                // unless this composer already has a different local choice.
                if !thread.running && previous.is_some_and(|old| old.selection != thread.selection)
                {
                    self.model_history.accepted(id, &thread.selection);
                    if self.selected == Some(id)
                        && previous.is_some_and(|old| old.selection == self.selection)
                    {
                        self.selection = thread.selection.clone();
                    }
                }
                if !thread.unsent
                    || previous.is_some_and(|t| {
                        t.project != thread.project
                            || (t.cwd != thread.cwd && thread.planned_worktree.is_none())
                    })
                {
                    self.multiple_models.remove(&id);
                    self.parked_worktrees.remove(&id);
                } else if let Some(plan) = &thread.planned_worktree
                    && let Some(choices) = self.multiple_models.get_mut(&id)
                {
                    choices.plan.clone_from(plan);
                }
                let restored =
                    previous.is_some_and(|t| t.last_file_rewind != thread.last_file_rewind);
                let finished = previous.is_some_and(|t| t.running && !thread.running);
                let background_finished =
                    previous.is_some_and(|t| t.background_only && !thread.has_live_provider());
                let was_active_subagent = previous.is_some_and(|t| {
                    t.side_chat
                        && t.running
                        && t.delegation
                            .as_ref()
                            .is_some_and(|d| d.status == DelegationStatus::Running)
                });
                let now_active_subagent = thread.side_chat
                    && thread.running
                    && thread
                        .delegation
                        .as_ref()
                        .is_some_and(|d| d.status == DelegationStatus::Running);
                let started_subagent = !was_active_subagent && now_active_subagent;
                let linked = previous.is_some_and(|old| {
                    thread.linked_pulls.iter().any(|p| {
                        !old.linked_pulls
                            .iter()
                            .any(|other| other.url.eq_ignore_ascii_case(&p.url))
                    })
                });
                let review = finished
                    && thread.has_completed_run == Some(true)
                    && thread.checkpoints.last().is_some_and(|c| {
                        Some(c.turn) == previous.and_then(|t| t.active_turn)
                            && c.changes
                                .is_some_and(|s| s.files >= 3 || s.added + s.removed >= 50)
                    });
                if finished {
                    self.queue.landed = Some((id, std::time::Instant::now()));
                }
                if !thread.has_live_provider() {
                    self.close_unanswered(&thread, window, cx);
                }
                self.thread_undo
                    .changed(self.host_id, id, thread.section, thread.wake);
                if thread.unsent || thread.section == Section::Archived {
                    self.thread_selection.remove(id);
                }
                if let Some(previous) = self
                    .state
                    .threads
                    .iter()
                    .find(|t| t.id == id && t.cwd != thread.cwd)
                {
                    // Opening the first terminal allocates a private directory,
                    // even if the user has already named the scratch thread.
                    let keep_terminal = previous.project.is_none()
                        && thread.project.is_none()
                        && self.state.scratch_workspace_root.as_ref() == Some(&previous.cwd)
                        && thread.cwd.parent() == Some(&previous.cwd);
                    self.clear_workspace(id, false, keep_terminal, cx);
                    if self.selected == Some(id) {
                        self.workspace(WorkspaceAction::Status);
                    }
                }
                self.creating.retain(|_, (draft, _)| *draft != id);
                self.state.threads.retain(|t| t.id != id);
                let idx = self
                    .state
                    .threads
                    .partition_point(|t| t.updated > thread.updated);
                self.state.threads.insert(idx, thread);
                if !self.drafts.contains_key(&id)
                    && let Some(expected) = self.retire_drafts.remove(&id)
                {
                    self.retire_transferred_draft(id, expected, window, cx);
                }
                if restored {
                    self.files_restored(self.state.threads[idx].cwd.clone(), cx);
                }
                if self.selected == Some(id) {
                    self.reconcile_queue(window, cx);
                }
                self.side_ready(id, window, cx);
                if (self.pending == Some(id) || self.selected == Some(id))
                    && self.state.threads[idx].project.is_none()
                    && self.state.scratch_workspace_root.is_some()
                    && !self.pref_on("scratch-project", false)
                {
                    let prefs = &mut self.state.options.preferences;
                    prefs.insert("scratch-project".into(), "true".into());
                    prefs.insert("scratch-project.created".into(), now().to_string());
                    self.save_settings();
                }
                if self.pending == Some(id) {
                    self.pending = None;
                    let project = self.state.threads[idx].project;
                    if self.project_drafts.get(&project) == Some(&id) {
                        let automatic = self.automatic_draft(project);
                        self.model_history
                            .remember_draft(&self.state.threads[idx], automatic);
                    }
                    self.select(id, true, window, cx);
                    if let Some((_, initial)) = self.after_new.take_if(|(draft, ..)| *draft == id)
                        && self.selected == Some(id)
                        && self.composer.read(cx).value().is_empty()
                    {
                        self.apply_initial_draft(id, initial, window, cx);
                    }
                    self.complete_pending_host_switch(id, window, cx);
                }
                if finished {
                    if self.selected == Some(id)
                        && self.is_foreground(cx)
                        && window.is_window_active()
                        && self.settings.is_none()
                        && self.inbox.is_none()
                        && self.workflows.is_none()
                    {
                        self.set_unread(id, false);
                    }
                    self.notification(id, None, window, cx);
                }
                let proactive = self.pref_on("proactive-diff", false)
                    && self.inbox.is_none()
                    && self.settings.is_none();
                if started_subagent
                    && self.state.threads[idx].parent == self.selected
                    && proactive
                    && matches!(
                        self.panel,
                        None | Some(Panel::Diff | Panel::PullRequest | Panel::Linked)
                    )
                {
                    self.open_panel(Panel::Agents);
                    self.panel_state.request_focus = false;
                }
                if linked
                    && self.selected == Some(id)
                    && proactive
                    && matches!(self.panel, None | Some(Panel::Diff | Panel::PullRequest))
                {
                    if self.has_active_subagents(id) {
                        self.open_panel(Panel::Agents);
                        self.panel_state.request_focus = false;
                    } else {
                        let links = &self.state.threads[idx].linked_pulls;
                        if links.len() > 1 {
                            self.open_panel(Panel::Linked);
                        } else if let Some(p) = links.first() {
                            self.inspect_pull(p.url.clone());
                        }
                    }
                }
                if (finished || background_finished) && self.selected == Some(id) {
                    self.branch_pull = None;
                    self.workspace(WorkspaceAction::Status);
                    if finished && proactive && self.panel.is_none() {
                        if self.has_active_subagents(id) {
                            self.open_panel(Panel::Agents);
                            self.panel_state.request_focus = false;
                        } else if review {
                            self.open_turn_review();
                        }
                    }
                }
            }
            E::Removed(id) => {
                self.dismissed_prompts.remove(&id);
                self.state.suggestions.remove(&id);
                self.creating.retain(|_, (draft, _)| *draft != id);
                self.state.threads.retain(|t| t.id != id);
                self.detach_workspace(id, true, cx);
                if self
                    .popout
                    .as_ref()
                    .is_some_and(|origin| origin.thread == id)
                    && self.recovery.is_empty()
                {
                    window.remove_window();
                    return false;
                }
            }
            E::History(id, messages) if self.selected == Some(id) => {
                let opening = self.messages.is_empty();
                self.messages = messages;
                if self.finding_thread() {
                    self.find_in_thread(&self.query.read(cx).value(), false);
                    return true;
                }
                if opening {
                    self.scroll_opened_thread();
                } else {
                    self.timeline.scroll_to_bottom();
                }
            }
            E::Message(message) if self.selected == Some(message.thread) => {
                let follow = self.near_bottom() || matches!(message.role, api::Role::User);
                if let Some(m) = self.messages.iter_mut().find(|m| m.id == message.id) {
                    *m = message;
                } else {
                    self.messages.push(message);
                }
                if self.finding_thread() {
                    self.find_in_thread(&self.query.read(cx).value(), false);
                    return true;
                }
                if follow {
                    self.timeline.scroll_to_bottom();
                }
            }
            E::Delta(id, key, offset, text) if self.selected == Some(id) => {
                let follow = self.near_bottom();
                if let Some(m) = self.messages.iter_mut().find(|m| m.id == key) {
                    if offset == m.text.len() {
                        m.text.push_str(&text);
                    } else if offset > m.text.len() {
                        self.request(Request::History(id));
                    }
                }
                if follow && !self.finding_thread() {
                    self.timeline.scroll_to_bottom();
                }
            }
            E::Question(q) => {
                if self
                    .questions
                    .get(&q.thread)
                    .is_none_or(|prior| prior.id != q.id)
                {
                    self.notification(q.thread, Some(&q), window, cx);
                }
                if self.selected == Some(q.thread) && self.near_bottom() {
                    self.timeline.scroll_to_bottom();
                }
                self.open_question(q, window, cx);
            }
            E::Answered(id, question) => {
                if self.questions.get(&id).is_some_and(|q| q.id == question) {
                    let focus = self.answer_has_focus(question, window, cx);
                    self.forget_question(id);
                    if focus && self.selected == Some(id) {
                        self.focus_composer(window, cx);
                    }
                }
            }
            E::QuestionExpired(id, question) => {
                if self.questions.get(&id).is_some_and(|q| q.id == question)
                    && let Some(thread) = self.state.threads.iter().find(|t| t.id == id).cloned()
                {
                    self.close_unanswered(&thread, window, cx);
                }
            }
            E::Workspace(id, result) => {
                if let Some(cwd) = self
                    .state
                    .threads
                    .iter()
                    .find(|t| t.id == id)
                    .map(|t| t.cwd.clone())
                {
                    match &result {
                        WorkspaceResult::Status(status) => {
                            self.checkout_branches
                                .insert(cwd.clone(), status.branch.clone());
                            if self.checkout_statuses.len() >= 64
                                && !self.checkout_statuses.contains_key(&cwd)
                            {
                                self.checkout_statuses.clear();
                            }
                            self.checkout_statuses.insert(cwd, status.clone());
                        }
                        WorkspaceResult::Scripts(scripts) => {
                            if self.checkout_scripts.len() >= 64
                                && !self.checkout_scripts.contains_key(&cwd)
                            {
                                self.checkout_scripts.clear();
                            }
                            self.checkout_scripts.insert(cwd, scripts.clone());
                        }
                        _ => {}
                    }
                }
                if self.selected == Some(id) {
                    self.result(id, result, file_mode, restoring.is_some(), window, cx)
                }
            }
            E::ActionStarted {
                thread,
                terminal,
                action,
            } => {
                if self.selected == Some(thread) {
                    if !self.consoles.iter().any(|t| t.id == terminal) {
                        self.consoles
                            .push(Console::new(terminal, thread, &self.consoles));
                    }
                    // A short setup command may already have exited. The list
                    // resynchronizes active terminals without a stale read.
                    self.request(Request::Terminals(thread));
                    self.started_action_preview(action, window, cx);
                }
            }
            E::TerminalActivity(thread, id, active) => {
                if let Some(term) = self
                    .consoles
                    .iter_mut()
                    .find(|c| c.thread == thread && c.id == id)
                {
                    term.process = active;
                }
            }
            E::Terminals(thread, ids, active) => {
                // A new shell is announced to all viewers. Fetch its backlog
                // only for the visible thread, and only for newly added tabs.
                let announced = reply.serial.is_none();
                if announced && self.selected != Some(thread) {
                    return false;
                }
                self.consoles.retain(|t| {
                    t.thread != thread
                        || ids.contains(&t.id)
                        || self.opening.values().any(|&id| t.id == id)
                });
                if self
                    .console
                    .is_some_and(|id| !self.consoles.iter().any(|t| t.id == id))
                {
                    self.console = None;
                }
                for id in ids {
                    let known = self
                        .consoles
                        .iter()
                        .any(|t| t.id == id && t.thread == thread);
                    if !known {
                        self.consoles.push(Console::new(id, thread, &self.consoles));
                    }
                    if let Some(term) = self
                        .consoles
                        .iter_mut()
                        .find(|c| c.thread == thread && c.id == id)
                    {
                        term.process = active.iter().find(|p| p.0 == id).map(|p| p.1.clone());
                    }
                    if !announced || !known {
                        self.request(Request::Scrollback(thread, id));
                    }
                }
                self.reconcile_panel_terminals(thread);
                if self.terminal_state.empty_drawer == Some(thread)
                    && self.selected == Some(thread)
                    && !self.terminal_in_panel()
                    && let Some(id) = self.next_terminal()
                {
                    self.terminal_state.empty_drawer = None;
                    self.console = Some(id);
                }
            }
            E::Terminal(thread, id, start, bytes) => {
                if let Some(term) = self
                    .consoles
                    .iter_mut()
                    .find(|t| t.id == id && t.thread == thread)
                {
                    if start > term.end && reply.serial.is_none() {
                        self.request(Request::Scrollback(thread, id));
                    } else {
                        let skip = term.end.saturating_sub(start) as usize;
                        if skip < bytes.len() {
                            term.parser.process(&bytes[skip..]);
                            term.end = start + bytes.len() as u64;
                        }
                    }
                }
            }
            E::Closed(_, id) => self.terminal_closed(id, window, cx),
            E::RefreshTerminals => {
                for thread in self
                    .consoles
                    .iter()
                    .map(|c| c.thread)
                    .chain(self.selected)
                    .collect::<HashSet<_>>()
                {
                    self.request(Request::Terminals(thread));
                }
            }
            E::Disconnected(e) => {
                self.popouts.waiting.clear();
                self.sidebar_requests.clear();
                self.pr_checkout = None;
                self.link_checkout = None;
                self.disconnected = true;
                self.start_disconnect_delay(cx);
                self.access_revoked = e.ends_with("Access to this environment was revoked.");
                if self.access_revoked {
                    self.forget_revoked_session(cx);
                }
                settings::Desktop::sidebar_membership_changed(true, cx);
                self.stash_drawer.restoring.clear();
                self.review_requests.clear();
                self.pending_patch = None;
                self.rewinding.clear();
                self.closing = None;
                self.opening.clear();
                self.pending = None;
                self.creating.clear();
                let had_after_new = self.after_new.take().is_some();
                let had_transfer = !self.transfers.is_empty() || had_after_new;
                self.transfers.clear();
                self.retiring_drafts.clear();
                self.fail_pending_host_switch(
                    None,
                    format!("Lost connection to {}.", self.desktop_host_name(cx)),
                    window,
                    cx,
                );
                if had_transfer {
                    self.refresh_foreground(cx);
                }
                for doc in self.docs.values_mut() {
                    doc.saving = None;
                    doc.autosave.clear_overwriting();
                }
                self.clear_pending_file_actions();
                for draft in self.drafts.values_mut() {
                    draft.saving = None;
                }
                self.setting_up.clear();
                for (_, (id, text, files, _)) in self.submissions.drain() {
                    let previous = self
                        .state
                        .threads
                        .iter()
                        .find(|t| t.id == id)
                        .and_then(|t| t.latest_turn);
                    self.uncertain.entry(id).or_default().push(
                        serde_json::json!({"text":text, "files":files, "previousTurn":previous}),
                    );
                }
                self.toast = if !self.uncertain.is_empty()
                    || self.can_operate_threads() && !self.drafts.is_empty()
                    || self.docs.values().any(|doc| doc.dirty(cx))
                {
                    Some(format!(
                        "{}. Check pending sends before retrying. Quit to recover local edits.",
                        e.trim_end_matches('.')
                    ))
                } else if self.client.endpoint.is_none() || self.current().is_none() {
                    Some(e)
                } else {
                    None
                };
            }
            E::Error(e) => {
                if let Some(detail) = e.strip_prefix("Could not generate a thread title: ") {
                    self.title_failure(detail, cx);
                } else {
                    self.toast = Some(e);
                    if !self
                        .pending
                        .is_some_and(|id| self.creating.values().any(|(draft, _)| *draft == id))
                    {
                        self.pending = None;
                    }
                }
            }
            _ => {}
        }
        true
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_snapshot(
        &mut self,
        mut state: api::Snapshot,
        refresh: bool,
        foreground: bool,
        preloaded_history: Option<(Id, Vec<Message>)>,
        initial_open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Only the first snapshot owns membership. Every subsequent thread
        // change has its own Thread/Removed notification. Settings snapshots
        // can arrive after newer direct responses, even omitting new threads.
        if self.loaded && !refresh {
            state.threads = std::mem::take(&mut self.state.threads);
            state.suggestions = std::mem::take(&mut self.state.suggestions);
        } else {
            for thread in &mut state.threads {
                thread.selection.resolve_model(&state.providers);
            }
        }
        // Sign-in probes and settings changes also publish snapshots. Each
        // can contain a legacy blank selection until settings are saved.
        state.options.selection.resolve_model(&state.providers);
        self.device_colors(&mut state, window);
        self.receive_sidebar_preferences(&mut state.options);
        let mode = if state.options.light {
            ThemeMode::Light
        } else {
            ThemeMode::Dark
        };
        if foreground
            && ((!self.loaded && Theme::global(cx).mode != mode)
                || self.state.options.light != state.options.light)
        {
            Theme::change(mode, Some(window), cx);
        }
        if refresh {
            let paths: HashMap<_, _> = state.threads.iter().map(|t| (t.id, &t.cwd)).collect();
            let obsolete: Vec<_> = self
                .state
                .threads
                .iter()
                .filter(|t| paths.get(&t.id).copied() != Some(&t.cwd))
                .map(|t| t.id)
                .collect();
            for id in obsolete {
                self.detach_workspace(id, !paths.contains_key(&id), cx);
            }
        }
        if self.state.options.workflow_keep() != state.options.workflow_keep() {
            self.workflow_count_changed();
        }
        let refresh_references = foreground
            && self
                .completion
                .as_ref()
                .is_some_and(|menu| menu.prefix == '@')
            && (refresh
                || self.state.options.preferences.get("linked-environments")
                    != state.options.preferences.get("linked-environments")
                || !self
                    .state
                    .links
                    .iter()
                    .map(|link| (link.id, &link.name))
                    .eq(state.links.iter().map(|link| (link.id, &link.name))));
        self.state = state;
        self.reconcile_readers();
        if refresh_references {
            self.suggest(false, cx);
        }
        if refresh {
            self.multiple_models
                .retain(|id, _| self.state.threads.iter().any(|t| t.id == *id && t.unsent));
            self.parked_worktrees
                .retain(|id, _| self.state.threads.iter().any(|t| t.id == *id && t.unsent));
            self.reconcile_queue(window, cx);
        }
        self.keybindings_snapshot();
        if self
            .review_repository
            .as_ref()
            .is_some_and(|path| !self.review_roots().contains(path))
        {
            self.review_repository = None;
            self.prepare_diff("", cx);
            self.diff.clear();
            self.diff_source = None;
            if self.panel == Some(Panel::Diff) {
                self.workspace(WorkspaceAction::Diff(None));
            }
        }
        self.reconcile_project_scope();
        if !self.loaded && self.popout.is_none() {
            self.migrate_local_folders();
        }
        if self.popout.is_none() && (!self.loaded || !self.project_filter.is_empty()) {
            settings::Desktop::sidebar_membership_changed(!self.loaded, cx);
        }
        if refresh {
            let mut threads: HashSet<_> = self.consoles.iter().map(|c| c.thread).collect();
            if let Some(id) = self.selected {
                self.request(Request::History(id));
                threads.insert(id);
                self.workspace(WorkspaceAction::Status);
            }
            for id in threads {
                self.request(Request::Terminals(id));
            }
        }
        if (!self.loaded || self.state.options.onboarded)
            && !self.state.providers.iter().any(|p| {
                p.installed
                    && p.name == self.state.options.selection.provider
                    && self.provider_enabled(&p.name)
            })
            && let Some(p) = self.picker_providers().first()
        {
            self.state.options.selection = p.selection_for("", &self.state.options.selection);
        }
        if !self.recovered_drafts
            && self
                .state
                .providers
                .iter()
                .any(|p| p.installed || p.health.checked_at != 0)
        {
            self.recovered_drafts = true;
            self.recover_automatic_drafts();
        }
        if !self.loaded {
            self.loaded = true;
            self.selection = self.state.options.selection.clone();
            // History replays pending questions. A connecting client
            // missed the original approval event for a running child.
            if self.client.remote && !refresh {
                for child in self
                    .state
                    .threads
                    .iter()
                    .filter(|t| t.running && t.delegation.is_some())
                {
                    let _ = self.client.send(Request::History(child.id));
                }
            }
            // A standby connection may populate the host menu and sidebar,
            // but must not create drafts or take focus on its machine.
            if !foreground {
                return;
            }
            if let Some((environment, id)) = self.resume_thread.take()
                && self.state.environment_id == environment
                && self
                    .state
                    .threads
                    .iter()
                    .any(|t| t.id == id && t.section != Section::Archived)
            {
                self.select_with_history(id, false, None, initial_open, window, cx);
                return;
            }
            let mut path = self.startup_path.take();
            let link = path.take_if(|p| {
                p.to_str()
                    .is_some_and(|s| s.starts_with("g3code://") || prompt_links::recognizes(s))
            });
            if let Some(raw) = link.as_deref().and_then(|p| p.to_str())
                && self.popout.is_none()
                && composer::thread::link_id(raw).is_none()
                && prompt_links::recognizes(raw)
            {
                // Embedded snapshots arrive before the desktop has installed
                // its route table. Defer resolution until all owners exist.
                let action = Act::OpenLink(raw.to_owned());
                let weak = cx.weak_entity();
                window.defer(cx, move |w, cx| {
                    let _ = weak.update(cx, |ws, cx| ws.act(action, w, cx));
                });
                return;
            }
            let target = link
                .as_ref()
                .and_then(|p| p.to_str())
                .and_then(composer::thread::link_id)
                .filter(|id| self.state.threads.iter().any(|t| t.id == *id && !t.unsent));
            if link.is_some() && target.is_none() {
                if self.popout.is_some() {
                    window.remove_window();
                    return;
                }
                self.toast = Some("This thread is no longer available.".into());
            }
            if let Some(id) = target {
                let history = preloaded_history.and_then(|(hid, msgs)| (hid == id).then_some(msgs));
                self.select_with_history(id, false, history, initial_open, window, cx);
                if let Some(selection) = self
                    .popout
                    .as_mut()
                    .and_then(|origin| origin.selection.take())
                {
                    self.selection = selection;
                }
            } else if let Some(path) = path {
                self.request(Request::AddProject(path));
            } else if let Some(project) = self.draft_home_project() {
                // The index opens a clean composer in the most recent
                // project. Keep populated drafts parked in the sidebar.
                self.new_thread_with_initial(Some(project), initial_open, window, cx);
            } else if let Some(t) = self
                .state
                .threads
                .iter()
                .filter(|t| t.section != Section::Archived)
                .min_by_key(|t| t.side_chat)
            {
                let id = t.id;
                self.select_with_history(id, false, None, initial_open, window, cx);
                self.refresh_selected_draft(None, cx);
            } else {
                self.welcome = !self.state.options.onboarded
                    && self.state.projects.is_empty()
                    && !self.client.remote;
                if self.welcome && !self.client.remote {
                    self.refresh_cli_command(cx);
                }
            }
        }
    }
    fn near_bottom(&self) -> bool {
        self.timeline.max_offset().y + self.timeline.offset().y < px(60.)
    }
    fn draft_home_project(&self) -> Option<Id> {
        use g3_server::transport::pairing::Scope;

        // Viewer drafts stay on this device and never create a worktree.
        self.home_project().filter(|id| {
            !self.can_operate_threads()
                || self.new_workspace(Some(*id)) != "New worktree"
                || self.has_scope(Scope::Git)
        })
    }
    fn automatic_draft(&self, project: Option<Id>) -> bool {
        self.draft_model_seed(project).is_none()
    }

    fn new_thread(&mut self, project: Option<Id>, window: &mut Window, cx: &mut Context<Self>) {
        self.new_thread_with_initial(project, false, window, cx);
    }

    fn clean_draft(&self, t: &api::Thread, cx: &App) -> bool {
        let id = t.id;
        t.unsent
            && t.section == Section::Active
            && !t.side_chat
            && !t.running
            && t.queue.is_empty()
            && t.tasks.is_empty()
            && t.goal.is_none()
            && t.linked_pulls.is_empty()
            && t.draft.is_empty()
            && t.draft_files.is_empty()
            && !self.attachment_transfers.pending(id)
            && !self.multiple_models.contains_key(&id)
            && (self.selected == Some(id) || !t.has_checkout_selection())
            && self.draft_preview(t).is_none()
            && (self.selected != Some(id) || self.composer.read(cx).value().is_empty())
            && !self.setting_up.contains_key(&id)
            && !self.retire_drafts.contains_key(&id)
            && !self.retiring_drafts.values().any(|thread| *thread == id)
            && !self.rewinding.values().any(|thread| *thread == id)
            && !self.submissions.values().any(|entry| entry.0 == id)
    }

    pub(in crate::ui) fn reusable_draft(&self, project: Option<Id>, cx: &App) -> Option<Id> {
        let active = self.current().map(|t| t.id);
        let seed = self.selection_for_new_thread(project);
        let stored = self
            .project_drafts
            .get(&project)
            .copied()
            .or_else(|| self.model_history.last_draft(project));
        let is_clean = |id: Id| {
            let Some(t) = self.state.threads.iter().find(|t| t.id == id) else {
                return false;
            };
            t.project == project
                && t.group.is_none()
                && !self.popouts.contains(id)
                && self.clean_draft(t, cx)
                && (self.selected == Some(id)
                    || (self
                        .docs
                        .get(&id)
                        .is_none_or(|d| !d.dirty(cx) && !d.reviewing(cx))
                        && self
                            .model_history
                            .draft_permission(id)
                            .map_or(t.selection.permission == seed.permission, |saved| {
                                saved.explicit || saved.permission == seed.permission
                            })
                        && t.selection.plan == seed.plan
                        && t.planned_worktree == self.default_draft_workspace(project)
                        && project.is_none_or(|project| {
                            self.state
                                .projects
                                .iter()
                                .any(|p| p.id == project && p.path == t.cwd)
                        })))
        };
        for id in [stored, active].into_iter().flatten() {
            if is_clean(id) {
                return Some(id);
            }
        }
        self.state
            .threads
            .iter()
            .filter(|t| t.unsent && t.project == project)
            .map(|t| t.id)
            .find(|&id| is_clean(id))
    }

    pub(in crate::ui) fn apply_initial_draft(
        &mut self,
        id: Id,
        initial: InitialDraft,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let InitialDraft {
            text,
            source,
            pull,
            link,
            playbook,
        } = initial;
        if let Some(file) = &playbook {
            self.attachments.insert(id, vec![file.clone()]);
        }
        if let Some(details) = link {
            self.apply_link_details(id, details, cx);
        }
        self.replace_draft(text.clone(), window, cx);
        if let Some(url) = pull {
            self.workspace(WorkspaceAction::LinkPull(url));
        }
        if let Some((source, original, previous)) = source
            && let Some(save) = self.drafts.get(&id).and_then(|d| d.saving)
        {
            self.transfers.insert(
                save,
                DraftTransfer {
                    source,
                    original,
                    previous,
                    expected: DraftContents { text, playbook },
                },
            );
            self.refresh_foreground(cx);
        }
    }

    fn refresh_selected_draft(&mut self, previous: Option<&Selection>, cx: &App) {
        let Some(thread) = self.current().filter(|t| self.clean_draft(t, cx)) else {
            return;
        };
        let (id, project) = (thread.id, thread.project);
        let mut seed = self.selection_for_new_thread(project);
        if let Some(previous) = previous {
            if previous == &seed {
                return;
            }
            // A model-only edit must never grant access to an existing draft.
            if previous.permission == seed.permission {
                seed.permission = self.selection.permission.clone();
            }
        }
        self.refresh_empty_draft(id, project, seed);
    }

    // An empty composer may have been parked on this host before the
    // desktop defaults changed. Keep deliberate edits to this draft.
    fn refresh_empty_draft(&mut self, id: Id, project: Option<Id>, seed: Selection) {
        if self.selection.permission != seed.permission
            && !self
                .model_history
                .draft_permission(id)
                .is_some_and(|saved| saved.explicit)
        {
            self.model_history
                .remember_permission(id, &seed.permission, false);
            self.selection.permission = seed.permission;
        }
        if !self.model_history.has_draft(id)
            && (self.has_configured_model(project)
                || (self.model_history.follows_default(id)
                    && self.draft_model_seed(project).is_some()))
        {
            self.selection = Selection {
                permission: self.selection.permission.clone(),
                plan: self.selection.plan,
                ..seed
            };
            self.model_history.reseed(id, &self.selection, false);
        }
    }

    pub(in crate::ui) fn open_reusable_draft(
        &mut self,
        project: Option<Id>,
        id: Id,
        initial: Option<InitialDraft>,
        attachments: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let active = self.current().map(|t| t.id);
        let seed = self.selection_for_new_thread(project);
        self.settings = None;
        self.project_drafts.insert(project, id);
        if active != Some(id) {
            if active.is_some() || !self.model_history.has_draft(id) {
                self.model_history
                    .reseed(id, &seed, self.automatic_draft(project));
                self.inherit_unavailable_model(id, &seed);
            }
            self.select_with_history(id, true, None, false, window, cx);
        } else {
            if !self.finish_quote(window, cx) {
                return false;
            }
            self.leave_workflows();
            self.inbox = None;
            self.refresh_empty_draft(id, project, seed);
            self.request(Request::Terminals(id));
            self.workspace(WorkspaceAction::Status);
        }
        if self.selected != Some(id) {
            return false;
        }
        if let Some(initial) = initial
            && self.composer.read(cx).value().is_empty()
        {
            self.apply_initial_draft(id, initial, window, cx);
        }
        if attachments {
            self.temporary_notice(
                "The original draft keeps its local context. Only text was copied.".into(),
                cx,
            );
        }
        true
    }

    fn new_thread_with_initial(
        &mut self,
        project: Option<Id>,
        initial_open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let active = self.current().map(|t| t.id);
        let seed = self.selection_for_new_thread(project);
        let stored = self
            .project_drafts
            .get(&project)
            .copied()
            .or_else(|| self.model_history.last_draft(project));
        // Ignore a repeated shortcut before the first open has completed.
        if stored.is_some() && stored == self.pending {
            return;
        }
        if let Some(id) = self.reusable_draft(project, cx) {
            self.project_drafts.insert(project, id);
            if active != Some(id) {
                // Reopening the project's empty draft keeps its existing
                // panels. Its new model seed is local to this device.
                // Do not turn a built-in placeholder into an explicit choice
                // on restart. An intentional choice in this draft survives.
                if active.is_some() || !self.model_history.has_draft(id) {
                    self.model_history
                        .reseed(id, &seed, self.automatic_draft(project));
                    self.inherit_unavailable_model(id, &seed);
                }
            } else {
                self.refresh_empty_draft(id, project, seed);
            }
            self.select_with_history(
                id,
                true,
                initial_open.then(Vec::new),
                initial_open,
                window,
                cx,
            );
            return;
        }
        self.new_thread_in(project, None);
    }
    fn default_draft_workspace(&self, project: Option<Id>) -> Option<WorktreePlan> {
        (self.can_operate_threads()
            && project.is_some()
            && self.new_workspace(project) == "New worktree")
            .then(|| self.default_worktree_for(project))
    }
    // An untouched draft can be reused instead of allocating a new thread.
    // Preserve the outgoing conversation's model in both cases, even if
    // signing back in is required before the next turn.
    fn inherit_unavailable_model(&mut self, id: Id, selection: &Selection) {
        if self.unavailable_model(selection)
            && let Some(source) = self.conversation_model()
            && source.provider == selection.provider
            && source.model == selection.model
        {
            self.model_history.seed_draft(id);
        }
    }
    fn new_thread_in(&mut self, project: Option<Id>, checkout_from: Option<Id>) {
        self.create_draft(project, checkout_from, None);
    }
    fn create_draft(
        &mut self,
        project: Option<Id>,
        checkout_from: Option<Id>,
        initial: Option<InitialDraft>,
    ) -> Option<Id> {
        let plan = checkout_from
            .is_none()
            .then(|| self.default_draft_workspace(project))
            .flatten();
        self.create_configured_draft(project, checkout_from, initial, None, plan)
    }
    fn create_group_draft(&mut self, project: Option<Id>, group: ThreadGroup) -> Option<Id> {
        if !self.groups_enabled() {
            self.toast = Some("Turn on Thread groups on the destination machine.".into());
            return None;
        }
        self.create_configured_draft(
            project,
            None,
            None,
            Some(group),
            self.default_draft_workspace(project),
        )
    }
    fn create_configured_draft(
        &mut self,
        project: Option<Id>,
        checkout_from: Option<Id>,
        initial: Option<InitialDraft>,
        group: Option<ThreadGroup>,
        planned_worktree: Option<WorktreePlan>,
    ) -> Option<Id> {
        let ordinary = checkout_from.is_none() && group.is_none();
        if ordinary
            && let Some(&(id, _)) = self
                .creating
                .values()
                .find(|(_, target)| *target == Some(project))
        {
            self.after_new = initial.map(|draft| (id, draft));
            self.pending = Some(id);
            self.project_drafts.insert(project, id);
            return Some(id);
        }
        let id = Id::new_v4();
        let selection = self.selection_for_new_thread(project);
        self.inherit_unavailable_model(id, &selection);
        match self.client.send(Request::New {
            title: None,
            group,
            planned_worktree,
            checkout_from,
            id,
            project,
            selection,
        }) {
            Ok(serial) => {
                self.creating
                    .insert(serial, (id, ordinary.then_some(project)));
                self.after_new = initial.map(|draft| (id, draft));
                self.pending = Some(id);
                if ordinary {
                    self.project_drafts.insert(project, id);
                }
                Some(id)
            }
            Err(e) => {
                self.after_new = None;
                self.toast = Some(format!("Cannot contact the server. {e}"));
                None
            }
        }
    }
    fn has_active_subagents(&self, parent: Id) -> bool {
        self.state.threads.iter().any(|t| {
            t.parent == Some(parent)
                && t.side_chat
                && t.running
                && t.delegation
                    .as_ref()
                    .is_some_and(|d| d.status == DelegationStatus::Running)
        })
    }

    fn scroll_opened_thread(&self) {
        if self.pref_on("open-threads-at-last-user-message", false) {
            let first_child = usize::from(self.current().is_some_and(|t| t.side_chat))
                + usize::from(
                    self.selected
                        .is_some_and(|id| self.workflow_thread_marker(id).is_some()),
                );
            let mut last_own = None;
            let mut last_any_user = None;
            let mut row_index = first_child;
            for m in &self.messages {
                if self.state.options.hide_activity && matches!(m.role, api::Role::Activity) {
                    continue;
                }
                if matches!(m.role, api::Role::User) && m.resumed_from.is_none() {
                    last_any_user = Some(row_index);
                    if !m.agent_origin {
                        last_own = Some(row_index);
                    }
                }
                row_index += 1;
            }
            if let Some(row) = last_own.or(last_any_user) {
                self.timeline.scroll_to_top_of_item(row);
                return;
            }
        }
        self.timeline.scroll_to_bottom();
    }

    fn reconcile_panel_terminals(&mut self, thread: Id) {
        if !self
            .consoles
            .iter()
            .any(|c| c.thread == thread && !c.in_panel)
        {
            return;
        }
        let Some(cwd) = self
            .state
            .threads
            .iter()
            .find(|t| t.id == thread)
            .map(|t| &t.cwd)
        else {
            return;
        };
        #[derive(serde::Deserialize)]
        struct SavedTerminal {
            group: Id,
            #[serde(default)]
            shells: Vec<Id>,
        }
        #[derive(serde::Deserialize)]
        struct SavedLayout {
            cwd: PathBuf,
            #[serde(default)]
            terminals: Vec<SavedTerminal>,
        }
        let path = self
            .client
            .local_state_path("panels")
            .join(format!("{thread}.json"));
        let Ok(data) = std::fs::read(path) else {
            return;
        };
        let Ok(layout) = serde_json::from_slice::<SavedLayout>(&data) else {
            return;
        };
        if layout.cwd != *cwd {
            return;
        }
        for saved in layout.terminals {
            for console in self.consoles.iter_mut() {
                if console.thread == thread && saved.shells.contains(&console.id) {
                    console.in_panel = true;
                    console.group = saved.group;
                }
            }
        }
    }

    fn leave_conversation(&mut self, remember: bool) {
        if matches!(self.renaming, Some((_, true))) {
            self.renaming = None;
        }
        self.remember_panels();
        self.pull_preview = None;
        self.branch_pull = None;
        self.cancel_file_open();
        self.citations = Default::default();
        self.stash_drawer.open = None;
        self.reply_details = None;
        self.save_draft();
        self.draft_generation += 1;
        let mut close_unused_side = None;
        if let Some(id) = self.selected
            && let Some(t) = self
                .state
                .threads
                .iter()
                .find(|t| t.id == id && t.side_chat)
        {
            self.side_choices.insert(id, self.selection.clone());
            let draft_empty = self
                .drafts
                .get(&id)
                .map_or(t.draft.is_empty(), |d| d.text.is_empty());
            let files_empty = self
                .attachments
                .get(&id)
                .map_or(t.draft_files.is_empty(), Vec::is_empty);
            if t.delegation.is_none()
                && t.unsent
                && !t.running
                && draft_empty
                && files_empty
                && t.tasks.is_empty()
                && t.queue.is_empty()
                && !self.consoles.iter().any(|c| c.thread == id)
                && !self.submissions.values().any(|s| s.0 == id)
                && !self.disconnected
            {
                close_unused_side = Some(id);
            }
        }
        if remember {
            self.remember_visit(close_unused_side.is_some());
        }
        if let Some(id) = close_unused_side {
            self.request(Request::Edit(id, Edit::CloseUnusedSideChat));
        }
        self.media = None;
        self.review_preview = None;
        self.model_preview = None;
        self.skill_preview = None;
        self.skill_hover = None;
        self.html_expanded = None;
        self.reset_side_panel();
        self.selected_draft_preview = None;
        self.composer_scroll_collapsed.set(None);
        self.selected = None;
        self.catalogs.clear();
        self.pending_paths = None;
        self.mention_paths.clear();
        self.completion = None;
        self.completion_dismissed = None;
        self.recall = 0;
        self.panel = None;
        self.console = None;
        self.terminal_state.empty_drawer = None;
        self.status = Default::default();
        self.status_loaded = false;
        self.files.clear();
        self.matches.clear();
        self.jump = None;
        self.scripts.clear();
        self.branches.clear();
        self.highlight = None;
        self.highlight_line = None;
        self.diff.clear();
        self.diff_source = None;
        self.pending_patch = None;
        self.shown_turn = None;
        self.follow_turn = false;
        self.review_repository = None;
        self.diff_page = 0;
        self.output = Default::default();
        self.messages.clear();
    }
    fn open_home(&mut self, remember: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !self.finish_quote(window, cx) {
            return;
        }
        self.leave_workflows();
        self.inbox = None;
        if self.selected.is_some() {
            self.leave_conversation(remember);
            self.composer
                .update(cx, |s, cx| s.set_value("", window, cx));
            self.composer_text_state = ComposerTextSummary::default();
        }
        self.focus.focus(window, cx);
    }
    fn select(&mut self, id: Id, remember: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.select_with_history(id, remember, None, false, window, cx);
    }
    fn select_with_history(
        &mut self,
        id: Id,
        remember: bool,
        preloaded: Option<Vec<Message>>,
        initial_open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .popout
            .as_ref()
            .is_some_and(|origin| origin.thread != id)
        {
            self.open_in_parent(Act::Open(id), cx);
            return;
        }
        self.thread_selection.clear();
        if !self.finish_quote(window, cx) {
            return;
        }
        self.leave_workflows();
        self.inbox = None;
        if (remember || self.is_foreground(cx))
            && self
                .state
                .threads
                .iter()
                .any(|t| t.id == id && !t.unsent && t.section != Section::Archived)
        {
            self.recent_threads.visit(id);
        }
        if self.selected == Some(id) {
            if remember {
                self.set_unread(id, false);
            }
            self.focus_composer(window, cx);
            return;
        }
        let Some(t) = self.state.threads.iter().find(|t| t.id == id).cloned() else {
            return;
        };
        // Initial restoration selects a conversation without a user visit.
        if !t.unsent && !t.side_chat && (remember || self.selected.is_some()) {
            self.thread_search.usage.record(id, None);
            self.set_unread(id, false);
        }
        self.leave_conversation(remember);
        self.selected_draft_preview = t
            .unsent
            .then(|| self.draft_preview(&t))
            .flatten()
            .map(|preview| (id, preview));
        self.selected = Some(id);
        if let Some(cached) = self.checkout_statuses.get(&t.cwd).cloned() {
            self.status = cached;
            self.status_loaded = true;
        }
        if let Some(cached_scripts) = self.checkout_scripts.get(&t.cwd).cloned() {
            self.load_project_actions(cached_scripts);
        }
        self.restore_panels(id);
        if self.panel.is_none()
            && self.pref_on("proactive-diff", false)
            && self.inbox.is_none()
            && self.settings.is_none()
            && self.has_active_subagents(id)
        {
            self.open_panel(Panel::Agents);
            self.panel_state.request_focus = false;
        }
        if !self.drafts.contains_key(&id) && !self.submissions.values().any(|s| s.0 == id) {
            self.attachments.insert(id, t.draft_files);
        }
        if let Some(side_choice) = self.side_choices.get(&id).cloned() {
            self.selection = side_choice;
        } else {
            self.selection = self.model_history.restore(id, t.selection);
            if let Some(saved) = self.model_history.draft_permission(id) {
                self.selection.permission = saved.permission.clone();
            }
        }
        self.selection.resolve_model(&self.state.providers);
        self.refresh_draft_model(false);
        let stored = self.drafts.get(&id).map_or(t.draft, |d| d.text.clone());
        let body = self.load_reply(id, stored);
        if composer::trigger::has_symbol(&body)
            && self
                .current()
                .is_some_and(|t| self.has_composer_model(t, &self.selection))
        {
            self.discover_skills(id);
        }
        let end = body.len();
        let is_empty = body.is_empty();
        // Only skip `set_value` on initial startup when the freshly created
        // composer is empty; every subsequent selection resets GPUI's undo
        // history even if the previous thread was deleted or already empty.
        let needs_set = !initial_open || !is_empty || {
            let current = self.composer.read(cx);
            !current.value().is_empty() || !current.tokens().is_empty()
        };
        let content = needs_set.then(|| self.draft_content(body));
        self.composer.update(cx, |s, cx| {
            if let Some(content) = content {
                s.set_value(content, window, cx);
                s.set_selected_range(end..end, cx);
            }
            s.focus(window, cx);
        });
        self.sync_composer_text_state(cx);
        if self.queue.editing(id).is_some() {
            self.reconcile_queue(window, cx);
            self.focus_composer(window, cx);
        } else if t.section != Section::Archived {
            // The restored caret is at the end of the draft. A trailing
            // command trigger there opens its list on a fresh visit.
            self.suggest_for(id, true, cx);
        }
        let hydrated = preloaded.or_else(|| {
            initial_open
                .then(|| {
                    self.client
                        .local
                        .as_ref()
                        .and_then(|server| server.history_sync(id).ok())
                })
                .flatten()
        });
        if let Some(messages) = hydrated {
            self.messages = messages;
            if self.finding_thread() {
                self.find_in_thread(&self.query.read(cx).value(), false);
            } else {
                self.scroll_opened_thread();
            }
        } else {
            self.request(Request::History(id));
        }
        if initial_open {
            // Defer non-essential git status and terminal queries so they do
            // not spawn `git` or contend with Frame 1 layout and Metal draw.
            let target_id = id;
            cx.spawn_in(window, async move |weak, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(100))
                    .await;
                let _ = weak.update_in(cx, |this, _, _| {
                    if this.selected == Some(target_id) {
                        this.request(Request::Terminals(target_id));
                        this.workspace(WorkspaceAction::Status);
                    }
                });
            })
            .detach();
        } else {
            self.request(Request::Terminals(id));
            self.workspace(WorkspaceAction::Status);
        }
    }

    fn workspace(&mut self, action: WorkspaceAction) {
        if let Some(id) = self.selected {
            let action = match action {
                WorkspaceAction::Files(_) => {
                    self.tree_request_serial = None;
                    if let Some(request) = self.tree_request(id, action) {
                        match self.client.send(request) {
                            Ok(serial) => self.tree_request_serial = Some(serial),
                            Err(e) => self.toast = Some(format!("Cannot contact the server. {e}")),
                        }
                    }
                    return;
                }
                WorkspaceAction::Read(path) => {
                    self.request_file(id, path, false);
                    return;
                }
                WorkspaceAction::Diff(path) | WorkspaceAction::DiffIgnoringSpace(path) => {
                    if self.state.options.ignore_whitespace {
                        WorkspaceAction::DiffIgnoringSpace(path)
                    } else {
                        WorkspaceAction::Diff(path)
                    }
                }
                WorkspaceAction::TurnDiff(turn, _) => {
                    if !self.current().is_some_and(|t| {
                        t.checkpoints.iter().any(|c| c.turn == turn)
                            || self.state.live_turn_diff && t.active_turn == Some(turn)
                    }) {
                        return;
                    }
                    WorkspaceAction::TurnDiff(turn, self.state.options.ignore_whitespace)
                }
                WorkspaceAction::Uncommitted(_) => {
                    WorkspaceAction::Uncommitted(self.state.options.ignore_whitespace)
                }
                WorkspaceAction::Review { path, staged, .. } => WorkspaceAction::Review {
                    path,
                    staged,
                    ignore_space: self.state.options.ignore_whitespace,
                },
                WorkspaceAction::Compare(branch, _) => {
                    WorkspaceAction::Compare(branch, self.state.options.ignore_whitespace)
                }
                other => other,
            };
            let patch = matches!(
                action,
                WorkspaceAction::Diff(_)
                    | WorkspaceAction::DiffIgnoringSpace(_)
                    | WorkspaceAction::Review { .. }
                    | WorkspaceAction::Compare(..)
                    | WorkspaceAction::ShowCommit(_)
                    | WorkspaceAction::TurnDiff(..)
                    | WorkspaceAction::Uncommitted(_)
            );
            if patch {
                self.cancel_restored_diff();
                self.pending_patch = None;
                if !matches!(action, WorkspaceAction::TurnDiff(..)) {
                    self.follow_turn = false;
                    self.shown_turn = None;
                }
                self.diff_source = Some(action.clone());
            }
            // File reviews from the Changes panel and per-turn checkpoints
            // always name the thread's primary checkout.
            if matches!(
                action,
                WorkspaceAction::Review { .. }
                    | WorkspaceAction::TurnDiff(..)
                    | WorkspaceAction::Diff(Some(_))
                    | WorkspaceAction::DiffIgnoringSpace(Some(_))
            ) {
                self.review_repository = None;
            }
            if patch
                || matches!(
                    action,
                    WorkspaceAction::CommitList
                        | WorkspaceAction::CommitsSince(_)
                        | WorkspaceAction::ComparisonRefs
                )
            {
                let request = match &self.review_repository {
                    Some(path) => Request::Repository(id, path.clone(), action),
                    None => Request::Workspace(id, action),
                };
                match self.client.send(request) {
                    Ok(serial) => {
                        if patch {
                            self.pending_patch = Some(serial);
                        }
                        self.review_requests.insert(
                            serial,
                            ReviewRequest {
                                repository: self.review_repository.clone(),
                                patch,
                                visible: self.panel == Some(Panel::Diff),
                            },
                        );
                    }
                    Err(e) => self.toast = Some(format!("Cannot contact the server. {e}")),
                }
            } else {
                self.request(Request::Workspace(id, action));
            }
        }
    }
}
