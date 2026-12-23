pub(super) mod condition;
pub(super) mod file;
use super::*;

pub(super) struct AreaFocus {
    pub navigation: HashMap<&'static str, FocusHandle>,
    pub keyboard_hint: Option<&'static str>,
    pub hint_shown: std::cell::Cell<bool>,
    pub dismissed_hint: Option<&'static str>,
    pub activated_turn_button: Option<&'static str>,
    pub home_return: Option<FocusHandle>,
    pub palette_return: Option<FocusHandle>,
    pub settings_return: Option<FocusHandle>,
    pub project_filter: FocusHandle,
    pub attachments: FocusHandle,
    pub side_attachments: FocusHandle,
    pub rest_model: FocusHandle,
    pub rest_permission: FocusHandle,
    pub add_environment: FocusHandle,
    pub settings_row: Option<(Id, FocusHandle)>,
    pub rows: sidebar::SidebarRows,
    pub row_scroll: ScrollHandle,
    pub row_reveal: sidebar::RowReveal,
    pub conversation: FocusHandle,
    pub transcript: FocusHandle,
    pub side_transcript: FocusHandle,
    pub details: FocusHandle,
    pub panel: FocusHandle,
}

pub(super) struct Reference {
    pub title: &'static str,
    pub description: String,
    pub value: String,
}

impl Reference {
    fn location(title: &'static str, value: String) -> Self {
        Self {
            title,
            description: value.clone(),
            value,
        }
    }

    fn pull(url: &str) -> Self {
        Self::location("Copy PR link", url.to_owned())
    }

    fn thread(thread: &api::Thread) -> Self {
        Self {
            title: "Copy thread",
            description: thread.title.clone(),
            value: composer::thread::url(thread.id),
        }
    }
}

impl AreaFocus {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let handles = Self {
            navigation: [
                "panel-left-close",
                "panel-left",
                "square-pen",
                "project",
                "title",
                "square-menu",
                "maximize-panel",
                "panel-tabs-viewport",
                "panel-tabs-chevron-left",
                "panel-tabs-chevron-right",
                "panel-bottom",
                "panel-right",
                "settings",
                PULL_REQUEST_ICON,
                "circle-dot",
                "chart-no-axes-column",
                "refresh-cw",
                "refresh-files",
                "collapse-folders",
                "file-crumbs",
                "file-open",
                "file-editor-picker",
                "file-wrap",
                "file-markdown",
                "file-copy",
                "file-browser",
                "file-download",
                "file-explorer",
                "picture-zoom-out",
                "picture-zoom-in",
                "picture-fit",
                "picture-actual",
                "file-table",
                "file-divider",
                "open-bindings",
                "cancel-new-binding",
                "start-ref-toggle",
                "pick-project",
                "without-project",
                "project-results",
                "contents-case",
                "contents-word",
                "contents-regex",
                "contents-match",
                "project-back",
                "paperclip",
                "exit-plan",
                "draft-send",
                "branch",
                "workspace",
                "draft-host",
                "turn-prev",
                "turn-rail",
                "turn-next",
                "side-turn-prev",
                "side-turn-rail",
                "side-turn-next",
                "scroll-to-end",
                "open-provider-setup",
                "dismiss-provider-setup",
            ]
            .into_iter()
            .map(|name| (name, cx.focus_handle().tab_stop(true)))
            .collect(),
            keyboard_hint: None,
            hint_shown: std::cell::Cell::new(false),
            dismissed_hint: None,
            activated_turn_button: None,
            home_return: None,
            palette_return: None,
            settings_return: None,
            project_filter: cx.focus_handle().tab_stop(true),
            attachments: cx.focus_handle().tab_stop(false),
            side_attachments: cx.focus_handle().tab_stop(false),
            rest_model: cx.focus_handle(),
            rest_permission: cx.focus_handle(),
            add_environment: cx.focus_handle(),
            settings_row: None,
            rows: Default::default(),
            row_scroll: ScrollHandle::new(),
            row_reveal: Default::default(),
            conversation: cx.focus_handle(),
            transcript: cx.focus_handle().tab_stop(false),
            side_transcript: cx.focus_handle().tab_stop(false),
            details: cx.focus_handle(),
            panel: cx.focus_handle(),
        };
        for handle in [&handles.project_filter, &handles.navigation["square-pen"]] {
            cx.on_blur(handle, window, |this, w, cx| {
                this.update_history_focus(w, cx)
            })
            .detach();
        }
        for key in ["turn-rail", "side-turn-rail"] {
            cx.on_blur(&handles.navigation[key], window, |this, _, cx| {
                if this.prompt_preview.take().is_some() {
                    cx.notify();
                }
            })
            .detach();
        }
        handles
    }
}

impl Workspace {
    // The header paints the breadcrumb on the left, but keyboard navigation
    // goes from the sidebar through the tools before reaching the breadcrumb.
    // In split view the panel owns the last two tools and their tab stops.
    pub(super) fn header_tab_order(&self, window: &Window) -> Vec<&FocusHandle> {
        let nav = &self.area_focus.navigation;
        let mut order = vec![
            &nav[if self.sidebar_space(window) == 0. {
                "panel-left"
            } else {
                "refresh-cw"
            }],
            &nav["square-menu"],
        ];
        if self.panel.is_none() {
            order.extend([&nav["panel-bottom"], &nav["panel-right"]]);
        }
        order.push(&nav["project"]);
        order
    }

    pub(super) fn focused_thread_row(&self, window: &Window) -> Option<Id> {
        self.area_focus
            .settings_row
            .as_ref()
            .and_then(|(id, focus)| focus.is_focused(window).then_some(*id))
            .or_else(|| self.area_focus.rows.focused_thread(window))
    }

    /// The released desktop prioritizes an open PR, then a linked PR, then the conversation.
    pub(super) fn active_reference(&self) -> Option<Reference> {
        if let Some(inbox) = &self.inbox {
            let (pull, url) = inbox.selected_link(&self.state.projects)?;
            return Some(if pull {
                Reference::pull(url)
            } else {
                Reference::location("Copy issue link", url.to_owned())
            });
        }
        let thread = self.current().filter(|t| !t.unsent)?;
        if self.panel == Some(Panel::PullRequest) {
            return self.pull_preview.as_ref().map(|p| Reference::pull(&p.url));
        }
        if let Some(pull) = self.current_pull() {
            return Some(Reference::pull(&pull.url));
        }
        Some(Reference::thread(thread))
    }

    pub(super) fn focus_area(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Follow the visible workspace order. Check the composer before its
        // containing conversation, as both can be in the same focus path.
        let handles = &self.area_focus;
        let search = self.thread_search.input.read(cx).focus_handle(cx);
        let mut stops = Vec::with_capacity(6);
        if self.sidebar {
            if let Some(row) = handles.rows.focused_handle(window) {
                stops.push(row);
            } else {
                stops.push(&search);
            }
        }
        let composer = self.queue_input().read(cx).focus_handle(cx);
        if !self.panel_maximized() {
            if !self.messages.is_empty() || self.current().is_none() {
                stops.push(&handles.conversation);
            }
            if self.current().is_some() {
                stops.push(&composer);
            }
            if self.details_open() {
                stops.push(&handles.details);
            }
        }
        if self.panel.is_some() && !self.terminal_in_panel() {
            stops.push(&handles.panel);
        }
        if self.console.is_some() && (!self.panel_maximized() || self.terminal_in_panel()) {
            stops.push(&self.focus);
        }
        let count = stops.len();
        if count == 0 {
            return;
        }
        let current = stops.iter().position(|h| h.is_focused(window)).or_else(|| {
            stops
                .iter()
                .position(|h| *h != &self.focus && h.contains_focused(window, cx))
        });
        let next = match current {
            Some(i) if forward => (i + 1) % count,
            Some(i) => (i + count - 1) % count,
            None if forward => 0,
            None => count - 1,
        };
        let panel = stops[next] == &handles.panel;
        stops[next].focus(window, cx);
        if panel {
            self.request_panel_focus();
        }
    }
}

pub(super) const COMMANDS: &[(&str, &str, &str)] = &[
    ("sidebar.toggle", "Toggle sidebar", "Mod+B"),
    ("workspace.focusNext", "Focus Next Workspace Area", "F6"),
    (
        "workspace.focusPrevious",
        "Focus Previous Workspace Area",
        "Shift+F6",
    ),
    (
        "workspace.focusNextAlternate",
        "Focus Next Workspace Area",
        "Mod+F6",
    ),
    (
        "workspace.focusPreviousAlternate",
        "Focus Previous Workspace Area",
        "Mod+Shift+F6",
    ),
    ("navigation.back", "Back", "Mod+["),
    ("navigation.forward", "Forward", "Mod+]"),
    ("terminal.toggle", "Toggle terminal", "Mod+J"),
    ("rightPanel.toggle", "Toggle right panel", "Mod+Alt+B"),
    (
        "rightPanel.toggleMaximized",
        "Maximize or restore right panel",
        "Mod+Alt+E",
    ),
    ("threadPanel.toggle", "Toggle thread details", "Mod+Shift+B"),
    ("rightPanel.new", "Open a surface", "Mod+T"),
    ("terminal.split", "Terminal: Split", "Mod+D"),
    (
        "terminal.splitVertical",
        "Terminal: Split Vertical",
        "Mod+Shift+D",
    ),
    ("terminal.new", "New terminal", "Mod+N"),
    ("terminal.close", "Terminal: Close", "Mod+W"),
    ("terminal.previous", "Terminal: Previous", "Ctrl+Alt+["),
    ("terminal.next", "Terminal: Next", "Ctrl+Alt+]"),
    ("rightPanel.close", "Right Panel: Close", "Mod+W"),
    ("view.reopenClosed", "Reopen Closed Tab", "Mod+Shift+T"),
    ("diff.toggle", "Toggle diff", "Mod+D"),
    ("preview.toggle", "Preview: Toggle", "Mod+Shift+J"),
    ("preview.refresh", "Preview: Refresh", "Mod+R"),
    ("preview.focusUrl", "Preview: Focus URL", "Mod+L"),
    ("preview.zoomIn", "Preview: Zoom In", "Mod+="),
    ("preview.zoomInPlus", "Preview: Zoom In", "Mod++"),
    ("preview.zoomOut", "Preview: Zoom Out", "Mod+-"),
    ("preview.resetZoom", "Preview: Reset Zoom", "Mod+0"),
    ("view.zoomIn", "Zoom In", "Mod+="),
    ("view.zoomInPlus", "Zoom In", "Mod++"),
    ("view.zoomOut", "Zoom Out", "Mod+-"),
    ("view.resetZoom", "Reset Zoom", "Mod+0"),
    ("preview.find", "Preview: Find on Page", "Mod+F"),
    ("palette.open", "Command palette", "Mod+K"),
    ("files.open", "Go to file", "Mod+P"),
    ("files.search", "Search project", "Mod+Shift+F"),
    ("usage.open", "Usage", "Mod+U"),
    ("theme.choose", "Change theme", "Mod+Alt+A"),
    ("appearance.choose", "Change appearance", "Mod+Alt+Shift+A"),
    ("theme.editor", "Toggle theme editor", "Mod+Alt+Shift+T"),
    ("composer.stash", "Stash", "Mod+S"),
    ("thread.stop", "Interrupt turn", "Escape"),
    (
        "thread.steerQueuedMessage",
        "Queue: Send First Queued Message",
        "Mod+Shift+Enter",
    ),
    (
        "thread.editQueuedMessage",
        "Queue: Edit Last Queued Message",
        "Alt+Up",
    ),
    (
        "composer.sendAlternate",
        "Composer: Opposite Queue or Steer Action",
        "Mod+Enter",
    ),
    (
        "composer.sendBackground",
        "Composer: Start in Background",
        "Mod+Enter",
    ),
    (
        "composer.sendBackgroundAlternate",
        "Composer: Start in Background",
        "Mod+Alt+Enter",
    ),
    (
        "composer.sendAndNewThread",
        "Composer: Send and Start New Thread",
        "Mod+Alt+Enter",
    ),
    (
        "composer.sendAndNextThread",
        "Composer: Send and Go to Next Thread",
        "Mod+Enter",
    ),
    (
        "thread.steerQueuedMessageAlternate",
        "Queue: Send First Queued Message",
        "Ctrl+Enter",
    ),
    ("chat.new", "New thread", "Mod+N"),
    ("chat.newAlternate", "New thread (alternate)", "Mod+Shift+O"),
    ("chat.newLocal", "New in current project", "Mod+Shift+N"),
    ("chat.newWithoutProject", "New scratch thread", "Mod+Alt+N"),
    ("chat.find", "Find in thread or diff", "Mod+F"),
    ("composer.model", "Pick model", "Mod+Shift+M"),
    ("composer.host", "Composer: Host", "Mod+Shift+H"),
    ("composer.effort", "Pick effort", "Mod+Shift+E"),
    (
        "composer.decreaseEffort",
        "Composer: Decrease Effort",
        "Ctrl+Shift+,",
    ),
    (
        "composer.increaseEffort",
        "Composer: Increase Effort",
        "Ctrl+Shift+.",
    ),
    ("composer.permissions", "Pick permissions", "Mod+Shift+A"),
    ("composer.workspace", "Workspace", "Mod+Shift+X"),
    ("composer.branch", "Pick branch", "Mod+Shift+G"),
    (
        "composer.previousWorktree",
        "Composer: Previous Worktree",
        "Mod+Shift+L",
    ),
    (
        "pullRequest.copyNumber",
        "Pull Request: Copy Number",
        "Mod+Shift+K",
    ),
    (
        "modelPicker.previousProvider",
        "Model Picker: Previous Provider",
        "Mod+Shift+Up",
    ),
    (
        "modelPicker.nextProvider",
        "Model Picker: Next Provider",
        "Mod+Shift+Down",
    ),
    ("editor.favorite", "Open favorite editor", "Mod+O"),
    ("thread.previous", "Thread: Previous", "Mod+Shift+["),
    ("thread.next", "Thread: Next", "Mod+Shift+]"),
    ("terminal.previousMac", "Terminal: Previous", "Cmd+Shift+["),
    ("terminal.nextMac", "Terminal: Next", "Cmd+Shift+]"),
    ("thread.nextTab", "Thread: Next", "Ctrl+Tab"),
    ("thread.previousTab", "Thread: Previous", "Ctrl+Shift+Tab"),
    ("chat.copy", "Copy thread", "Mod+Shift+C"),
    ("thread.settle", "Settle thread", "Mod+Shift+S"),
    ("thread.pin", "Thread: Pin", "Mod+Shift+P"),
    ("thread.undo", "Thread: Undo", "Mod+Z"),
    ("thread.jump.1", "Thread: Jump: 1", "Mod+1"),
    ("thread.jump.2", "Thread: Jump: 2", "Mod+2"),
    ("thread.jump.3", "Thread: Jump: 3", "Mod+3"),
    ("thread.jump.4", "Thread: Jump: 4", "Mod+4"),
    ("thread.jump.5", "Thread: Jump: 5", "Mod+5"),
    ("thread.jump.6", "Thread: Jump: 6", "Mod+6"),
    ("thread.jump.7", "Thread: Jump: 7", "Mod+7"),
    ("thread.jump.8", "Thread: Jump: 8", "Mod+8"),
    ("thread.jump.9", "Thread: Jump: 9", "Mod+9"),
    ("modelPicker.jump.1", "Model Picker: Jump: 1", "Mod+1"),
    ("modelPicker.jump.2", "Model Picker: Jump: 2", "Mod+2"),
    ("modelPicker.jump.3", "Model Picker: Jump: 3", "Mod+3"),
    ("modelPicker.jump.4", "Model Picker: Jump: 4", "Mod+4"),
    ("modelPicker.jump.5", "Model Picker: Jump: 5", "Mod+5"),
    ("modelPicker.jump.6", "Model Picker: Jump: 6", "Mod+6"),
    ("modelPicker.jump.7", "Model Picker: Jump: 7", "Mod+7"),
    ("modelPicker.jump.8", "Model Picker: Jump: 8", "Mod+8"),
    ("modelPicker.jump.9", "Model Picker: Jump: 9", "Mod+9"),
    ("usage.cost", "Usage: Cost", "C"),
    ("usage.tokens", "Usage: Tokens", "T"),
    ("usage.limits", "Usage: Limits", "L"),
    ("usage.period.day", "Usage: Period: Past 24h", "Mod+Shift+1"),
    ("usage.period.week", "Usage: Period: 7 days", "Mod+Shift+2"),
    (
        "usage.period.month",
        "Usage: Period: 30 days",
        "Mod+Shift+3",
    ),
    (
        "usage.period.quarter",
        "Usage: Period: 90 days",
        "Mod+Shift+4",
    ),
    (
        "usage.period.monthMac",
        "Usage: Period: 30 days",
        "Mod+Alt+3",
    ),
    (
        "usage.period.quarterMac",
        "Usage: Period: 90 days",
        "Mod+Alt+4",
    ),
    ("chat.citeSelection", "Cite selection", ""),
    ("settings.open", "Settings", "Mod+,"),
    ("thread.rename", "Rename thread", "F2"),
    ("thread.previousTurn", "Thread: Previous Turn", ""),
    ("thread.nextTurn", "Thread: Next Turn", ""),
    ("thread.toggleRead", "Thread: Toggle Read/Unread", ""),
    ("thread.recent.next", "Recent Threads: Next", ""),
    ("thread.recent.previous", "Recent Threads: Previous", ""),
    ("thread.regenerateTitle", "Thread: Regenerate Title", ""),
    ("thread.popout", "Thread: Pop Out into Window", ""),
    ("composer.cycleHost", "Composer: Cycle Host", ""),
];

/// The desktop used internal names for some shortcuts before file editing
/// was available. Keep old profiles working and use T3 command IDs on disk.
pub(super) fn external_command(id: &'static str) -> &'static str {
    match id {
        "palette.open" => "commandPalette.toggle",
        "editor.favorite" => "editor.openFavorite",
        "files.open" => "filePicker.toggle",
        "files.search" => "projectSearch.toggle",
        "theme.choose" => "theme.select",
        "theme.editor" => "themeEditor.toggle",
        "appearance.choose" => "appearance.cycle",
        "composer.permissions" => "composer.mode",
        "composer.model" => "modelPicker.toggle",
        "chat.copy" => "thread.copyReference",
        "chat.newAlternate" => "chat.new",
        "workspace.focusNextAlternate" => "workspace.focusNext",
        "workspace.focusPreviousAlternate" => "workspace.focusPrevious",
        "preview.zoomInPlus" => "preview.zoomIn",
        "view.zoomInPlus" => "view.zoomIn",
        "composer.sendBackgroundAlternate" => "composer.sendBackground",
        "thread.steerQueuedMessageAlternate" => "thread.steerQueuedMessage",
        "terminal.previousMac" => "terminal.previous",
        "terminal.nextMac" => "terminal.next",
        "thread.previousTab" => "thread.previous",
        "thread.nextTab" => "thread.next",
        "usage.period.monthMac" => "usage.period.month",
        "usage.period.quarterMac" => "usage.period.quarter",
        _ => id,
    }
}

// Keep the palette, settings search, and editable row on the same name.
pub(super) fn binding_label(id: &str, fallback: &'static str) -> &'static str {
    match id {
        "palette.open" => "Command Palette: Toggle",
        "editor.open" | "editor.favorite" => "Editor: Open Favorite",
        "files.open" => "File Picker: Toggle",
        "files.search" => "Project Search: Toggle",
        "navigation.back" => "Navigation: Back",
        "navigation.forward" => "Navigation: Forward",
        "theme.choose" => "Theme: Select",
        "theme.editor" => "Theme Editor: Toggle",
        "appearance.choose" => "Appearance: Cycle",
        "chat.new" | "chat.newAlternate" => "Chat: New",
        "chat.newLocal" => "Chat: New Local",
        "chat.newWithoutProject" => "Chat: New Without Project",
        "chat.find" => "Chat: Find",
        "chat.citeSelection" => "Chat: Cite Selection",
        "chat.copy" => "Pull Request: Copy Link or Thread",
        "sidebar.toggle" => "Sidebar: Toggle",
        "rightPanel.toggle" => "Right Panel: Toggle",
        "rightPanel.toggleMaximized" => "Right Panel: Toggle Maximized",
        "rightPanel.new" => "Right Panel: New",
        "threadPanel.toggle" => "Thread Panel: Toggle",
        "diff.toggle" => "Diff: Toggle",
        "usage.open" => "Usage: Toggle",
        "composer.workspace" => "Composer: Workspace",
        "composer.stash" => "Composer: Stash",
        "composer.model" => "Model Picker: Toggle",
        "composer.effort" => "Composer: Effort",
        "composer.permissions" => "Composer: Mode",
        "composer.branch" => "Composer: Branch",
        "terminal.toggle" => "Terminal: Toggle",
        "terminal.new" => "Terminal: New",
        "thread.stop" => "Thread: Stop",
        "thread.settle" => "Thread: Settle",
        "view.zoomIn" | "view.zoomInPlus" => "View: Zoom In",
        "view.zoomOut" => "View: Zoom Out",
        "view.resetZoom" => "View: Reset Zoom",
        _ => fallback,
    }
}

fn shift_pair(key: &str) -> Option<&'static str> {
    match key {
        "!" => Some("1"),
        "@" => Some("2"),
        "#" => Some("3"),
        "$" => Some("4"),
        "%" => Some("5"),
        "^" => Some("6"),
        "&" => Some("7"),
        "*" => Some("8"),
        "(" => Some("9"),
        ")" => Some("0"),
        "{" => Some("["),
        "}" => Some("]"),
        "<" => Some(","),
        ">" => Some("."),
        "?" => Some("/"),
        "~" => Some("`"),
        "_" => Some("-"),
        "|" => Some("\\"),
        ":" => Some(";"),
        "\"" => Some("'"),
        _ => None,
    }
}

pub(super) fn chord(k: &Keystroke) -> String {
    let mut parts = Vec::new();
    let mods = k.modifiers;
    if if cfg!(target_os = "macos") {
        mods.platform
    } else {
        mods.control
    } {
        parts.push("Mod");
    }
    if cfg!(target_os = "macos") && mods.control {
        parts.push("Ctrl");
    }
    if !cfg!(target_os = "macos") && mods.platform {
        parts.push("Super");
    }
    if mods.alt {
        parts.push("Alt");
    }
    // On X11 GPUI consumes Shift when it turns a key into a symbol.
    // T3 records the unshifted key and the modifier separately.
    let pair = shift_pair(&k.key);
    if mods.shift || pair.is_some() {
        parts.push("Shift");
    }
    let raw = if k.key == " " {
        "space"
    } else {
        k.key.as_str()
    };
    let mut key = pair.unwrap_or(raw).to_string();
    if let Some(first) = key.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    parts.push(&key);
    parts.join("+")
}

fn recordable_chord(k: &Keystroke) -> Option<String> {
    let raw = if k.key == " " {
        "space".to_owned()
    } else {
        k.key.to_ascii_lowercase()
    };
    if raw.is_empty()
        || raw.chars().any(char::is_whitespace)
        || matches!(
            raw.as_str(),
            "meta"
                | "control"
                | "ctrl"
                | "shift"
                | "alt"
                | "option"
                | "super"
                | "cmd"
                | "command"
                | "platform"
                | "win"
                | "windows"
                | "altgraph"
                | "fn"
                | "capslock"
                | "caps_lock"
                | "numlock"
                | "num_lock"
                | "scrolllock"
                | "scroll_lock"
                | "dead"
                | "unidentified"
        )
    {
        return None;
    }
    let is_function_key = raw
        .strip_prefix('f')
        .and_then(|n| n.parse::<u8>().ok())
        .is_some_and(|n| (1..=24).contains(&n));
    let known_key = raw.chars().count() == 1
        || is_function_key
        || matches!(
            raw.as_str(),
            "space"
                | "escape"
                | "esc"
                | "enter"
                | "return"
                | "tab"
                | "backspace"
                | "delete"
                | "home"
                | "end"
                | "pageup"
                | "pagedown"
                | "up"
                | "down"
                | "left"
                | "right"
                | "arrowup"
                | "arrowdown"
                | "arrowleft"
                | "arrowright"
                | "insert"
        );
    if !known_key {
        return None;
    }
    let has_modifier = k.modifiers.control
        || k.modifiers.platform
        || k.modifiers.alt
        || k.modifiers.shift
        || shift_pair(&k.key).is_some();
    if !has_modifier && !is_function_key {
        return None;
    }
    Some(chord(k))
}

fn is_rich_text_bold_shortcut(k: &Keystroke) -> bool {
    k.key.eq_ignore_ascii_case("b")
        && (k.modifiers.control || k.modifiers.platform)
        && !k.modifiers.alt
        && !k.modifiers.shift
}

pub(super) fn platform_chord(key: &str) -> std::borrow::Cow<'_, str> {
    let primary = if cfg!(target_os = "macos") {
        "Cmd+"
    } else {
        "Ctrl+"
    };
    match key.strip_prefix(primary) {
        Some(suffix) => format!("Mod+{suffix}").into(),
        None => key.into(),
    }
}

pub(super) fn label(key: &str) -> String {
    if key.is_empty() {
        return "Unassigned".into();
    }
    key.replace(
        "Mod+",
        if cfg!(target_os = "macos") {
            "Cmd+"
        } else {
            "Ctrl+"
        },
    )
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(super) struct BindingId {
    pub command: &'static str,
    pub slot: u64,
}
impl BindingId {
    pub(super) const NEW: Self = Self::primary("");
    pub(super) const fn primary(command: &'static str) -> Self {
        Self { command, slot: 0 }
    }
    pub(super) fn of(rule: &ShortcutRule) -> Option<Self> {
        let command = COMMANDS.iter().find(|c| c.0 == rule.command)?.0;
        Some(Self {
            command,
            slot: rule.slot,
        })
    }
    pub(super) fn matches(&self, rule: &ShortcutRule) -> bool {
        rule.command == self.command && rule.slot == self.slot
    }
}

impl std::fmt::Display for BindingId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}-{}", self.command, self.slot)
    }
}

impl Workspace {
    pub(super) fn primary_rule(&self, command: &str) -> Option<&ShortcutRule> {
        self.state
            .options
            .shortcut_rules
            .iter()
            .find(|r| r.slot == 0 && r.command == command)
    }

    pub(super) fn binding(&self, command: &str) -> &str {
        self.primary_rule(command)
            .map(|r| r.key.as_str())
            .or_else(|| {
                self.state
                    .options
                    .keybindings
                    .get(command)
                    .map(String::as_str)
            })
            .or_else(|| COMMANDS.iter().find(|c| c.0 == command).map(|c| c.2))
            .unwrap_or("")
    }

    pub(super) fn binding_rule(&self, id: BindingId) -> Option<&ShortcutRule> {
        self.state
            .options
            .shortcut_rules
            .iter()
            .find(|rule| id.matches(rule))
    }

    pub(super) fn key_for(&self, id: BindingId) -> &str {
        if id.slot == 0 {
            self.binding(id.command)
        } else {
            self.binding_rule(id).map_or("", |r| &r.key)
        }
    }
    pub(super) fn when_for(&self, id: BindingId) -> &str {
        self.binding_rule(id).map_or_else(
            || condition::default_condition(id.command),
            |r| r.when.as_str(),
        )
    }

    // Commands such as chat.new have several defaults, and a custom row
    // needn't have replaced one. Prefer a missing key with the same condition.
    pub(super) fn binding_default(&self, id: BindingId) -> Option<(&'static str, &'static str)> {
        let command = external_command(id.command);
        let when = self.when_for(id);
        COMMANDS
            .iter()
            .filter(|(name, _, key)| !key.is_empty() && external_command(name) == command)
            .min_by_key(|&&(name, _, key)| {
                let bound = self.binding(name);
                let rule = BindingId::primary(name);
                let default_when = condition::default_condition(name);
                let present =
                    bound.is_empty() || (bound == key && self.when_for(rule) == default_when);
                (
                    !(rule == id && bound.is_empty()),
                    default_when != when,
                    present,
                )
            })
            .map(|&(name, _, key)| (name, key))
    }

    pub(super) fn remove_binding(&mut self, id: BindingId, reset: bool) {
        if !reset
            && self.binding_rule(id).is_none()
            && !self.state.options.keybindings.contains_key(id.command)
        {
            self.set_binding(id, String::new());
            return;
        }
        if self.remove_custom_binding(id, reset) {
            self.preferences.keys.reset_row(id);
            self.recording = None;
            self.save_settings();
        }
    }

    pub(super) fn set_binding(&mut self, id: BindingId, key: String) {
        if self.preferences.keys.has_invalid_when(id) {
            return;
        }
        let when = self
            .preferences
            .keys
            .expression(id)
            .unwrap_or_else(|| self.when_for(id));
        let Ok(parsed) = condition::Condition::parse(when) else {
            return;
        };
        let when = parsed.map(|e| e.to_string()).unwrap_or_default();
        let options = &mut self.state.options;
        let target = if id == BindingId::NEW {
            let Some(command) = self.preferences.keys.command else {
                return;
            };
            let slot = options
                .shortcut_rules
                .iter()
                .map(|r| r.slot)
                .max()
                .unwrap_or(0)
                .saturating_add(1);
            BindingId { command, slot }
        } else {
            id
        };
        options.shortcut_rules.retain(|rule| !target.matches(rule));
        if target.slot == 0 {
            options.keybindings.remove(target.command);
        }
        options.shortcut_rules.push(ShortcutRule {
            command: target.command.into(),
            slot: target.slot,
            key,
            when,
        });
        if !self.write_keybindings() {
            return;
        }
        self.preferences.keys.reset_row(id);
        self.recording = None;
        self.save_settings();
    }
    pub(super) fn record_key(
        &mut self,
        id: BindingId,
        k: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if k.key == "escape" && !k.modifiers.modified() {
            self.recording = None;
            self.preferences.keys.cancel_key(id);
            if id == BindingId::NEW {
                // Keep the field's place in the tab order after Escape.
                self.preferences.keys.cancelled_new = true;
            } else if self.binding_dirty(id) {
                self.focus.focus(window, cx);
            } else {
                self.preferences.keys.restore_focus(id, window, cx);
            }
        } else if k.key == "tab"
            && !k.modifiers.control
            && !k.modifiers.platform
            && !k.modifiers.alt
        {
            self.recording = None;
            self.preferences.keys.refocused = None;
            if k.modifiers.shift {
                window.focus_prev(cx);
            } else {
                window.focus_next(cx);
            }
        } else if let Some(recorded) = recordable_chord(k) {
            self.preferences.keys.draft(id, recorded);
            if id != BindingId::NEW && !self.binding_dirty(id) {
                self.recording = None;
                self.preferences.keys.cancel_key(id);
            }
        }
    }

    fn rich_composer_focused(&self, window: &Window, cx: &App) -> bool {
        self.settings.is_none()
            && self.menu.is_none()
            && self.inbox.is_none()
            && self.workflows.is_none()
            && (self
                .queue_input()
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
                || self.side_input_focused(window, cx))
    }

    fn condition_met(&self, command: &str, text: &str, window: &Window, cx: &App) -> bool {
        let variable = |name: &str| match name {
            // The sidebar's window listener only receives platform, panel and usage state.
            "composerFocus" | "composerEmpty" | "draftThreadRoute" | "turnRunning"
            | "editableFocus" | "modelPickerOpen"
                if command == "sidebar.toggle" =>
            {
                false
            }
            "true" | "isDesktop" => true,
            "isMac" => cfg!(target_os = "macos"),
            "modelPickerOpen" => matches!(self.menu, Some(Menu::Models | Menu::Permissions)),
            "terminalOpen" => self.console.is_some(),
            "terminalFocus" => {
                self.console.is_some()
                    && self.focus.is_focused(window)
                    && self.settings.is_none()
                    && self.menu.is_none()
                    && self.inbox.is_none()
                    && self.workflows.is_none()
                    && !self.welcome
            }
            "rightPanelOpen" => self.panel.is_some(),
            "previewOpen" => self.panel == Some(Panel::Browser),
            "previewFocus" => self.preview_has_focus(window, cx),
            "turnRunning" => self.current().is_some_and(|t| t.running),
            "draftThreadRoute" => self.current().is_some_and(|t| t.unsent),
            "composerFocus" => {
                self.queue_input()
                    .read(cx)
                    .focus_handle(cx)
                    .is_focused(window)
                    || self.side_input_focused(window, cx)
            }
            "composerEmpty" => {
                if let Some(Panel::Side(id)) = self.panel
                    && self.side_input_focused(window, cx)
                {
                    self.reply_context(id)
                        .is_some_and(|(_, _, input)| input.read(cx).value().is_empty())
                } else {
                    self.queue_input().read(cx).value().is_empty()
                }
            }
            "usagePageOpen" => self.settings == Some("Usage"),
            "editableFocus" => {
                self.queue_input()
                    .read(cx)
                    .focus_handle(cx)
                    .is_focused(window)
                    || self.side_input_focused(window, cx)
                    || self.query.read(cx).focus_handle(cx).is_focused(window)
                    || self
                        .thread_search
                        .input
                        .read(cx)
                        .focus_handle(cx)
                        .is_focused(window)
                    || self
                        .selected
                        .and_then(|id| self.docs.get(&id))
                        .is_some_and(|doc| doc.editor.read(cx).focus_handle(cx).is_focused(window))
                    || self.preferences.input_focused(window, cx)
            }
            _ => false,
        };
        match text {
            "" => true,
            "!terminalFocus" => !variable("terminalFocus"),
            "terminalFocus" => variable("terminalFocus"),
            _ => condition::Condition::parse(text)
                .is_ok_and(|expr| expr.is_none_or(|e| e.evaluate(&variable))),
        }
    }

    // Most recently saved matching rule takes precedence, including aliases.
    pub(super) fn bound_command(
        &self,
        key: &str,
        window: &Window,
        cx: &App,
    ) -> Option<&'static str> {
        let options = &self.state.options;
        let matches_key = |command: &str, binding: &str| {
            if binding == "Mod+Enter"
                && matches!(
                    command,
                    "composer.sendAlternate"
                        | "composer.sendBackground"
                        | "composer.sendAndNextThread"
                )
                && self.send_requires_modifier(window, cx)
            {
                key == "Mod+Shift+Enter"
            } else {
                platform_chord(binding) == key
            }
        };
        if let Some(id) = options
            .shortcut_rules
            .iter()
            .rev()
            .filter(|rule| {
                matches_key(&rule.command, &rule.key)
                    && self.condition_met(&rule.command, &rule.when, window, cx)
            })
            .find_map(BindingId::of)
        {
            return Some(id.command);
        }
        let alias = match key {
            "Alt+Left" => Some("navigation.back"),
            "Alt+Right" => Some("navigation.forward"),
            // On macOS these belong to the system window switcher.
            #[cfg(not(target_os = "macos"))]
            "Mod+`" => Some("terminal.toggle"),
            #[cfg(not(target_os = "macos"))]
            "Mod+Shift+`" => Some("terminal.new"),
            _ => None,
        };
        COMMANDS.iter().rev().find_map(|&(command, _, default)| {
            let legacy = options.keybindings.get(command);
            let matches = legacy.map_or_else(
                || matches_key(command, default) || alias == Some(command),
                |value| matches_key(command, value),
            );
            (matches
                && (!command.starts_with("thread.steerQueuedMessage")
                    || self.current().is_some_and(|t| !t.queue.is_empty()))
                && self.primary_rule(command).is_none()
                && (self.condition_met(command, condition::default_condition(command), window, cx)
                    // Moving the last open conversation focuses a fresh composer.
                    // Until the next edit, Undo still belongs to the sidebar notice.
                    || (command == "thread.undo"
                        && self.thread_undo.claimed()
                        && self.composer.read(cx).focus_handle(cx).is_focused(window)
                        && self.composer.read(cx).value().is_empty())))
            .then_some(command)
        })
    }
    pub(super) fn shortcut(&self, k: &Keystroke, window: &Window, cx: &App) -> Option<Act> {
        let command = self.bound_command(&chord(k), window, cx)?;
        if command.starts_with("composer.send")
            && self
                .selected
                .and_then(|id| self.queue.editing(id))
                .is_some()
        {
            return None;
        }

        Some(match command {
            "workspace.focusNext" | "workspace.focusNextAlternate" => Act::FocusArea(true),
            "workspace.focusPrevious" | "workspace.focusPreviousAlternate" => Act::FocusArea(false),
            "theme.choose" => Act::Menu(Menu::Themes),
            "theme.editor" => Act::Settings("Create theme"),
            "chat.copy" => Act::CopyReference,
            "appearance.choose" => Act::Appearance(match self.appearance_mode() {
                "System" => "Light",
                "Light" => "Dark",
                _ => "System",
            }),
            "palette.open" => Act::Menu(Menu::Palette),
            "editor.favorite" if self.current().is_some() => Act::OpenFolder,
            "chat.new" | "chat.newAlternate" => Act::NewDefault,
            "chat.newLocal" => {
                if self.state.projects.is_empty() {
                    return None;
                }
                let project = match self.current() {
                    Some(t) => t.project,
                    None => Some(self.home_project()?),
                };
                if project.is_none() && self.state.scratch_workspace_root.is_none() {
                    return None;
                }
                Act::New(project)
            }
            "chat.newWithoutProject" if self.state.scratch_workspace_root.is_some() => {
                Act::New(None)
            }
            "sidebar.toggle"
                if k.modifiers.control
                    && self.console.is_some()
                    && self.focus.is_focused(window)
                    && self.settings.is_none()
                    && self.menu.is_none()
                    && self.inbox.is_none()
                    && self.workflows.is_none()
                    && !self.welcome =>
            {
                return None;
            }
            "sidebar.toggle"
                if self.pref_on("rich-text", true)
                    && is_rich_text_bold_shortcut(k)
                    && self.rich_composer_focused(window, cx) =>
            {
                return None;
            }
            "sidebar.toggle" => Act::Sidebar,
            "rightPanel.toggle" if self.current().is_some() => {
                if self.panel.is_some() {
                    Act::HidePanel
                } else {
                    Act::Panel(Panel::Launcher)
                }
            }
            "rightPanel.toggleMaximized" if self.current().is_some() => Act::MaximizePanel,
            "rightPanel.new" if self.panel.is_some() => Act::NewSurface,
            "threadPanel.toggle" if self.current().is_some() => Act::Panel(Panel::Details),
            "diff.toggle" if self.current().is_some() => Act::Panel(Panel::Diff),
            "usage.open" => Act::Settings("Usage"),
            "composer.stash" if self.current()?.section != Section::Archived => Act::Stash,
            "thread.steerQueuedMessage" | "thread.steerQueuedMessageAlternate" => {
                let t = self.current()?;
                let queued = t.queue.first()?;
                if self.queue.editing(t.id) == Some(queued.id) || self.questions.contains_key(&t.id)
                {
                    Act::Dismiss
                } else if let Some(turn) = t.active_turn {
                    if !self.can_steer_queued(t, queued) {
                        return None;
                    }
                    Act::Request(Request::SteerQueued(t.id, turn, queued.id))
                } else {
                    Act::Request(Request::Edit(t.id, Edit::ResumeQueued(queued.id)))
                }
            }
            "composer.sendBackground"
            | "composer.sendBackgroundAlternate"
            | "composer.sendAndNewThread"
                if self
                    .queue_input()
                    .read(cx)
                    .focus_handle(cx)
                    .is_focused(window) =>
            {
                Act::Send(true)
            }
            "composer.sendAndNextThread"
                if self
                    .queue_input()
                    .read(cx)
                    .focus_handle(cx)
                    .is_focused(window) =>
            {
                Act::SendNext
            }
            "composer.sendAlternate"
                if self.current()?.running
                    && self
                        .queue_input()
                        .read(cx)
                        .focus_handle(cx)
                        .is_focused(window) =>
            {
                if self.preference("follow-up", "Steer") == "Steer"
                    || self.questions.contains_key(&self.selected?)
                {
                    Act::Send(false)
                } else {
                    Act::Steer
                }
            }
            "composer.host" if !self.draft_hosts(cx).is_empty() => Act::Menu(Menu::DraftHost),
            "composer.cycleHost" => {
                let hosts = self.draft_hosts(cx);
                let current = hosts.iter().position(|h| h.current)?;
                hosts[(current + 1) % hosts.len()].action.clone()
            }
            "composer.previousWorktree" => Act::Work(WorkspaceAction::UsePreviousCheckout(
                self.previous_worktree()?,
            )),
            "composer.workspace"
                if self.current().is_some_and(|t| t.project.is_some())
                    && !self.status.branch.is_empty() =>
            {
                Act::Menu(self.workspace_menu(self.current()?))
            }
            "chat.find" => Act::Menu(Menu::FindHere),
            "files.open" => Act::Menu(Menu::Files),
            "files.search" => Act::Menu(Menu::Contents),
            "terminal.toggle" => Act::Terminal,
            "terminal.new" => Act::NewTerminal,
            "terminal.close" => Act::CloseTerminal(self.console?),
            "terminal.next" | "terminal.previous" | "terminal.nextMac" | "terminal.previousMac" => {
                Act::PickTerminal(self.adjacent_terminal(command.starts_with("terminal.next"))?)
            }
            "terminal.split" | "terminal.splitVertical" => {
                Act::SplitTerminal(command == "terminal.splitVertical")
            }
            "preview.toggle" if self.panel == Some(Panel::Browser) => Act::HidePanel,
            "preview.toggle" if self.current().is_some() => Act::Panel(Panel::Browser),
            "settings.open" => Act::Settings("General"),
            "thread.rename" => Act::Rename(self.focused_thread_row(window)?, false),
            "thread.previous" | "thread.next" | "thread.previousTab" | "thread.nextTab" => {
                self.relative_thread_shortcut(external_command(command) == "thread.next", cx)?
            }
            "thread.nextTurn" | "thread.previousTurn" => {
                Act::NavigateTurn(command == "thread.nextTurn")
            }
            "thread.recent.next" | "thread.recent.previous" => Act::RecentThread {
                backwards: command == "thread.recent.previous",
                hold: k.modifiers.control,
            },
            "thread.toggleRead" => {
                let id = self.focused_thread_row(window).or(self.selected)?;
                let t = self.state.threads.iter().find(|t| t.id == id)?;
                if !t.can_mark_read() {
                    return None;
                }
                Act::SetUnread(id, !self.is_unread(id))
            }
            id if id.starts_with("thread.jump.") => {
                let n = id.strip_prefix("thread.jump.")?.parse::<usize>().ok()?;
                self.numbered_thread_shortcut(n.checked_sub(1)?, cx)?
            }
            "thread.pin" if !self.current()?.unsent => {
                let t = self.current()?;
                let unpin = t.underlying_section() == Section::Pinned;
                if unpin && self.pref_on("confirm-unpin", false) {
                    Act::Menu(Menu::ConfirmOrganize(t.id, Section::Active))
                } else if unpin {
                    Act::Request(Request::Edit(t.id, Edit::Unpin))
                } else {
                    Act::Request(Request::Edit(t.id, Edit::Organize(Section::Pinned, None)))
                }
            }
            "thread.popout" if self.popout.is_some() => {
                Act::BringBack(self.popout.as_ref()?.thread)
            }
            "thread.popout" if self.can_pop_out() => {
                let id = self.focused_thread_row(window).or(self.selected)?;
                self.state
                    .threads
                    .iter()
                    .find(|t| t.id == id && !t.unsent && !t.side_chat)?;
                if self.popouts.contains(id) {
                    Act::BringBack(id)
                } else {
                    Act::PopOut(id)
                }
            }
            "thread.regenerateTitle" => {
                let id = self.focused_thread_row(window).or(self.selected)?;
                self.state
                    .threads
                    .iter()
                    .find(|t| t.id == id && !t.unsent)?;
                Act::Request(Request::Edit(id, Edit::RegenerateTitle))
            }
            "pullRequest.copyNumber" => Act::Copy(self.displayed_pull_number()?.to_string()),
            "composer.increaseEffort" | "composer.decreaseEffort" => {
                let side = match self.panel {
                    Some(Panel::Side(id)) if self.side_input_focused(window, cx) => Some(id),
                    _ => None,
                };
                let selection = side
                    .and_then(|id| self.side_selection(id))
                    .unwrap_or_else(|| self.composer_selection());
                let options = self.selection_efforts(selection);
                let effort = self.resolved_effort(selection);
                let index = options.iter().position(|opt| opt == &effort)?;
                let next = if command == "composer.increaseEffort" {
                    index + 1
                } else {
                    index.checked_sub(1)?
                };
                Act::AdjustEffort(
                    side,
                    Selection {
                        effort: options.get(next)?.clone(),
                        ..selection.clone()
                    },
                )
            }
            "thread.settle" => {
                let t = self.current().filter(|t| !t.unsent)?;
                Act::Settle(t.id, t.section != Section::Settled)
            }
            // Escape interrupts a reply. Once it has arrived, require an
            // explicit Stop to avoid killing a server while dismissing UI.
            "thread.stop"
                if self.current()?.running
                    && !self.side_input_focused(window, cx)
                    && !self.sidebar_drawer
                    && self.toast.is_none()
                    && !self.questions.contains_key(&self.selected?)
                    && !(self.panel.is_some() && self.panel_sheet(window)) =>
            {
                Act::Stop
            }
            "thread.undo" if self.thread_undo.active() => Act::UndoThread,
            "composer.model" => Act::Menu(Menu::Models),
            "composer.effort" => Act::Menu(Menu::Effort),
            "composer.permissions" => Act::Menu(Menu::Permissions),
            "composer.branch"
                if self.current().is_some_and(|t| t.project.is_some())
                    && !self.status.branch.is_empty() =>
            {
                Act::Menu(Menu::Branches)
            }
            "navigation.back" => Act::Back,
            "navigation.forward" => Act::Forward,
            "view.zoomIn" | "view.zoomInPlus" => Act::UiScale(1),
            "view.zoomOut" => Act::UiScale(-1),
            "view.resetZoom" => Act::UiScale(0),
            _ => return None,
        })
    }
}
