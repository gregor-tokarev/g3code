use super::*;
use kit::component::tooltip::Tooltip;

mod blocks;
mod editor;
mod git;
mod keyboard;
use keyboard::Stop;
mod publish;
mod resources;
pub(in crate::ui) mod tasks;
use editor::{ActionEditor, ProjectAction};

pub(super) struct LastFocus(Id, Stop);

#[derive(Default)]
pub(super) struct DetailsState {
    thread: Option<Id>,
    git: git::GitPreview,
    git_dialog: bool,
    git_refresh: Option<(std::time::Instant, Option<u64>)>,
    git_success: Option<(String, std::time::Instant)>,
    last_quota_refresh: Option<std::time::Instant>,
    tasks_expanded: bool,
    anchors: [std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>; 5],
    menu: Option<DetailMenu>,
    menu_row: Option<usize>,
    navigation: menus::MenuNavigation,
    keyboard: keyboard::Keyboard,
    list_scroll: ScrollHandle,
    visibility: Option<Point<Pixels>>,
    visibility_row: Option<usize>,
    visibility_scroll: ScrollHandle,
    visibility_typing: Option<settings::TypedPrefix>,
    refs: Option<Entity<InputState>>,
    editor: Option<ActionEditor>,
    publish: Option<publish::Wizard>,
}

pub(super) const VISIBILITY_ITEMS: &[(&str, &str, bool)] = &[
    ("environment", "Environment and worktree", true),
    ("openIn", "Open in editor", true),
    ("scripts", "Project scripts", true),
    ("branch", "Branch and pull request", true),
    ("gitActions", "Git actions", true),
    ("changes", "Changes", true),
    ("servers", "Servers", true),
    ("automations", "Automations", true),
    ("lineage", "Lineage", true),
    ("sideChats", "Side chats", true),
    ("tasks", "Agent tasks", false),
    ("usage", "Usage limits", false),
    ("context", "Context window", false),
    ("machineLoad", "Machine load", false),
];

#[derive(Clone)]
pub(super) struct ExternalEditor {
    pub(super) id: &'static str,
    pub(super) label: &'static str,
    pub(super) icon: &'static str,
    command: Option<PathBuf>,
    base_args: &'static [&'static str],
    terminal: bool,
}

struct EditorSpec {
    id: &'static str,
    label: &'static str,
    icon: &'static str,
    commands: &'static [&'static str],
    base_args: &'static [&'static str],
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    mac_apps: &'static [&'static str],
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    win_dirs: &'static [&'static str],
    jetbrains: bool,
    terminal: bool,
}

const EDITOR_SPECS: &[EditorSpec] = &[
    EditorSpec {
        id: "cursor",
        label: "Cursor",
        icon: "file-code-corner",
        commands: &["cursor"],
        base_args: &[],
        mac_apps: &["Cursor"],
        win_dirs: &["Cursor"],
        jetbrains: false,
        terminal: false,
    },
    EditorSpec {
        id: "vscode",
        label: "VS Code",
        icon: "file-code-corner",
        commands: &["code"],
        base_args: &[],
        mac_apps: &["Visual Studio Code"],
        win_dirs: &["Microsoft VS Code"],
        jetbrains: false,
        terminal: false,
    },
    EditorSpec {
        id: "vscode-insiders",
        label: "VS Code Insiders",
        icon: "file-code-corner",
        commands: &["code-insiders"],
        base_args: &[],
        mac_apps: &["Visual Studio Code - Insiders"],
        win_dirs: &["Microsoft VS Code Insiders"],
        jetbrains: false,
        terminal: false,
    },
    EditorSpec {
        id: "vscodium",
        label: "VSCodium",
        icon: "file-code-corner",
        commands: &["codium"],
        base_args: &[],
        mac_apps: &["VSCodium"],
        win_dirs: &["VSCodium"],
        jetbrains: false,
        terminal: false,
    },
    EditorSpec {
        id: "zed",
        label: "Zed",
        icon: "file-code-corner",
        commands: &["zed", "zeditor"],
        base_args: &[],
        mac_apps: &["Zed"],
        win_dirs: &["Zed"],
        jetbrains: false,
        terminal: false,
    },
    EditorSpec {
        id: "windsurf",
        label: "Windsurf",
        icon: "file-code-corner",
        commands: &["windsurf"],
        base_args: &[],
        mac_apps: &["Windsurf"],
        win_dirs: &["Windsurf"],
        jetbrains: false,
        terminal: false,
    },
    EditorSpec {
        id: "trae",
        label: "Trae",
        icon: "file-code-corner",
        commands: &["trae"],
        base_args: &[],
        mac_apps: &["Trae"],
        win_dirs: &["Trae"],
        jetbrains: false,
        terminal: false,
    },
    EditorSpec {
        id: "kiro",
        label: "Kiro",
        icon: "file-code-corner",
        commands: &["kiro"],
        base_args: &[],
        mac_apps: &["Kiro"],
        win_dirs: &["Kiro"],
        jetbrains: false,
        terminal: false,
    },
    EditorSpec {
        id: "antigravity",
        label: "Antigravity",
        icon: "file-code-corner",
        commands: &["antigravity-ide", "agy-ide"],
        base_args: &[],
        mac_apps: &["Antigravity IDE"],
        win_dirs: &["Antigravity IDE"],
        jetbrains: false,
        terminal: false,
    },
    EditorSpec {
        id: "subl",
        label: "Sublime Text",
        icon: "file-code-corner",
        commands: &["subl"],
        base_args: &[],
        mac_apps: &["Sublime Text"],
        win_dirs: &["Sublime Text"],
        jetbrains: false,
        terminal: false,
    },
    EditorSpec {
        id: "idea",
        label: "IntelliJ IDEA",
        icon: "app-window",
        commands: &["idea"],
        base_args: &[],
        mac_apps: &[
            "IntelliJ IDEA",
            "IntelliJ IDEA CE",
            "IntelliJ IDEA Ultimate",
        ],
        win_dirs: &["IntelliJ IDEA", "IntelliJ IDEA Community Edition"],
        jetbrains: true,
        terminal: false,
    },
    EditorSpec {
        id: "clion",
        label: "CLion",
        icon: "app-window",
        commands: &["clion"],
        base_args: &[],
        mac_apps: &["CLion"],
        win_dirs: &["CLion"],
        jetbrains: true,
        terminal: false,
    },
    EditorSpec {
        id: "rustrover",
        label: "RustRover",
        icon: "app-window",
        commands: &["rustrover"],
        base_args: &[],
        mac_apps: &["RustRover"],
        win_dirs: &["RustRover"],
        jetbrains: true,
        terminal: false,
    },
    EditorSpec {
        id: "pycharm",
        label: "PyCharm",
        icon: "app-window",
        commands: &["pycharm"],
        base_args: &[],
        mac_apps: &["PyCharm", "PyCharm CE"],
        win_dirs: &["PyCharm", "PyCharm Community Edition"],
        jetbrains: true,
        terminal: false,
    },
    EditorSpec {
        id: "goland",
        label: "GoLand",
        icon: "app-window",
        commands: &["goland"],
        base_args: &[],
        mac_apps: &["GoLand"],
        win_dirs: &["GoLand"],
        jetbrains: true,
        terminal: false,
    },
    EditorSpec {
        id: "webstorm",
        label: "WebStorm",
        icon: "app-window",
        commands: &["webstorm"],
        base_args: &[],
        mac_apps: &["WebStorm"],
        win_dirs: &["WebStorm"],
        jetbrains: true,
        terminal: false,
    },
    EditorSpec {
        id: "phpstorm",
        label: "PhpStorm",
        icon: "app-window",
        commands: &["phpstorm"],
        base_args: &[],
        mac_apps: &["PhpStorm"],
        win_dirs: &["PhpStorm"],
        jetbrains: true,
        terminal: false,
    },
    EditorSpec {
        id: "rider",
        label: "Rider",
        icon: "app-window",
        commands: &["rider"],
        base_args: &[],
        mac_apps: &["Rider", "JetBrains Rider"],
        win_dirs: &["JetBrains Rider", "Rider"],
        jetbrains: true,
        terminal: false,
    },
    EditorSpec {
        id: "rubymine",
        label: "RubyMine",
        icon: "app-window",
        commands: &["rubymine"],
        base_args: &[],
        mac_apps: &["RubyMine"],
        win_dirs: &["RubyMine"],
        jetbrains: true,
        terminal: false,
    },
    EditorSpec {
        id: "datagrip",
        label: "DataGrip",
        icon: "app-window",
        commands: &["datagrip"],
        base_args: &[],
        mac_apps: &["DataGrip"],
        win_dirs: &["DataGrip"],
        jetbrains: true,
        terminal: false,
    },
    EditorSpec {
        id: "dataspell",
        label: "DataSpell",
        icon: "app-window",
        commands: &["dataspell"],
        base_args: &[],
        mac_apps: &["DataSpell"],
        win_dirs: &["DataSpell"],
        jetbrains: true,
        terminal: false,
    },
    EditorSpec {
        id: "aqua",
        label: "Aqua",
        icon: "app-window",
        commands: &["aqua"],
        base_args: &[],
        mac_apps: &["Aqua"],
        win_dirs: &["Aqua"],
        jetbrains: true,
        terminal: false,
    },
    EditorSpec {
        id: "nvim",
        label: "Neovim",
        icon: "terminal",
        commands: &["nvim"],
        base_args: &[],
        mac_apps: &[],
        win_dirs: &[],
        jetbrains: false,
        terminal: true,
    },
    EditorSpec {
        id: "hx",
        label: "Helix",
        icon: "terminal",
        commands: &["hx", "helix"],
        base_args: &[],
        mac_apps: &[],
        win_dirs: &[],
        jetbrains: false,
        terminal: true,
    },
];

fn file_manager_label() -> &'static str {
    if cfg!(target_os = "macos") {
        "Finder"
    } else if cfg!(target_os = "windows") {
        "File Explorer"
    } else {
        "Files"
    }
}

fn is_executable_file(path: &std::path::Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

fn find_in_path(command: &str) -> Option<PathBuf> {
    let direct = std::path::Path::new(command);
    if direct.is_absolute() || command.contains(std::path::MAIN_SEPARATOR) {
        return is_executable_file(direct).then(|| direct.to_path_buf());
    }
    let path_var = std::env::var_os("PATH")?;
    #[cfg(windows)]
    let exts: Vec<String> = std::env::var("PATHEXT")
        .unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into())
        .split(';')
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(command);
        if is_executable_file(&candidate) {
            return Some(candidate);
        }
        #[cfg(windows)]
        for ext in &exts {
            let with_ext = dir.join(format!("{command}{ext}"));
            if is_executable_file(&with_ext) {
                return Some(with_ext);
            }
        }
    }
    None
}

fn resolve_editor_binary(spec: &EditorSpec) -> Option<PathBuf> {
    for &cmd in spec.commands {
        if let Some(found) = find_in_path(cmd) {
            return Some(found);
        }
    }
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let mut candidates = Vec::new();
    #[cfg(not(target_os = "linux"))]
    let primary = spec.commands[0];

    #[cfg(target_os = "macos")]
    {
        let mut roots = vec![PathBuf::from("/Applications")];
        if let Some(h) = &home {
            roots.insert(0, h.join("Applications"));
        }
        for root in roots {
            for &app in spec.mac_apps {
                let contents = root.join(format!("{app}.app")).join("Contents");
                if spec.id == "zed" {
                    candidates.push(contents.join("MacOS").join("cli"));
                } else if spec.id == "subl" {
                    candidates.push(contents.join("SharedSupport/bin/subl"));
                } else if spec.jetbrains {
                    candidates.push(contents.join("MacOS").join(primary));
                } else {
                    candidates.push(contents.join("Resources/app/bin").join(primary));
                    candidates.push(contents.join("Resources/app/bin/code"));
                }
            }
        }
        if spec.jetbrains
            && let Some(h) = &home
        {
            candidates.push(
                h.join("Library/Application Support/JetBrains/Toolbox/scripts")
                    .join(primary),
            );
        }
    }

    #[cfg(target_os = "linux")]
    {
        let mut dirs = vec![
            PathBuf::from("/usr/local/bin"),
            PathBuf::from("/usr/bin"),
            PathBuf::from("/snap/bin"),
        ];
        if let Some(h) = &home {
            dirs.insert(0, h.join(".local/bin"));
        }
        if spec.jetbrains {
            let data = std::env::var_os("XDG_DATA_HOME")
                .map(PathBuf::from)
                .or_else(|| home.as_ref().map(|h| h.join(".local/share")));
            if let Some(d) = data {
                dirs.push(d.join("JetBrains/Toolbox/scripts"));
            }
        }
        if spec.id == "subl" {
            candidates.push(PathBuf::from("/opt/sublime_text/sublime_text"));
        } else if spec.id == "vscode" {
            candidates.push(PathBuf::from("/usr/share/code/bin/code"));
        }
        for dir in dirs {
            for &cmd in spec.commands {
                candidates.push(dir.join(cmd));
            }
        }
    }

    #[cfg(target_os = "windows")]
    {
        let mut roots = Vec::new();
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            let local = PathBuf::from(local);
            roots.push(local.join("Programs"));
            if spec.jetbrains {
                candidates.push(
                    local
                        .join("JetBrains/Toolbox/scripts")
                        .join(format!("{primary}.cmd")),
                );
            }
        }
        for var in ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"] {
            if let Some(v) = std::env::var_os(var) {
                roots.push(PathBuf::from(v));
            }
        }
        for root in &roots {
            if spec.jetbrains {
                for base in [root.clone(), root.join("JetBrains")] {
                    if let Ok(entries) = std::fs::read_dir(base) {
                        for entry in entries.flatten() {
                            let name = entry.file_name();
                            let name = name.to_string_lossy();
                            if spec
                                .win_dirs
                                .iter()
                                .any(|d| name == *d || name.starts_with(&format!("{d} ")))
                            {
                                candidates.push(
                                    entry.path().join("bin").join(format!("{primary}64.exe")),
                                );
                                candidates
                                    .push(entry.path().join("bin").join(format!("{primary}.exe")));
                            }
                        }
                    }
                }
            } else {
                for &dir in spec.win_dirs {
                    let base = root.join(dir);
                    candidates.push(
                        base.join("resources/app/bin")
                            .join(format!("{primary}.cmd")),
                    );
                    candidates.push(base.join("resources/app/bin/code.cmd"));
                    candidates.push(base.join("bin").join(format!("{primary}.cmd")));
                    candidates.push(base.join("bin/code.cmd"));
                    if spec.id == "zed" {
                        candidates.push(base.join("bin/zed.exe"));
                        candidates.push(base.join("zed.exe"));
                    } else if spec.id == "subl" {
                        candidates.push(base.join("subl.exe"));
                    }
                }
            }
        }
    }

    candidates.into_iter().find(|p| is_executable_file(p))
}

fn detect_installed_editors(force_refresh: bool) -> Vec<ExternalEditor> {
    static CACHE: std::sync::OnceLock<
        std::sync::Mutex<Option<(std::time::Instant, Vec<ExternalEditor>)>>,
    > = std::sync::OnceLock::new();
    let cache = CACHE.get_or_init(|| std::sync::Mutex::new(None));
    if !force_refresh
        && let Ok(guard) = cache.lock()
        && let Some((at, list)) = guard.as_ref()
        && at.elapsed() < std::time::Duration::from_secs(60)
    {
        return list.clone();
    }
    let mut found = Vec::new();
    for spec in EDITOR_SPECS {
        if let Some(command) = resolve_editor_binary(spec) {
            found.push(ExternalEditor {
                id: spec.id,
                label: spec.label,
                icon: spec.icon,
                command: Some(command),
                base_args: spec.base_args,
                terminal: spec.terminal,
            });
        }
    }
    found.push(ExternalEditor {
        id: "file-manager",
        label: file_manager_label(),
        icon: "folder-closed",
        command: None,
        base_args: &[],
        terminal: false,
    });
    if let Ok(mut guard) = cache.lock() {
        *guard = Some((std::time::Instant::now(), found.clone()));
    }
    found
}

fn spawn_detached(
    program: &std::path::Path,
    args: &[std::ffi::OsString],
    cwd: &std::path::Path,
) -> std::io::Result<()> {
    let mut cmd = std::process::Command::new(program);
    cmd.args(args)
        .current_dir(cwd)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        cmd.creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS);
    }
    cmd.spawn().map(|_| ())
}

fn spawn_terminal_editor(
    editor_bin: &std::path::Path,
    target: &std::path::Path,
    cwd: &std::path::Path,
) -> Result<bool, std::io::Error> {
    #[cfg(target_os = "linux")]
    {
        let has_gui = std::env::var_os("DISPLAY").is_some_and(|v| !v.is_empty())
            || std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty());
        if !has_gui {
            return Ok(false);
        }
        let mut candidates: Vec<(String, &'static str)> = Vec::new();
        if let Some(term) = std::env::var("TERMINAL")
            .ok()
            .filter(|s| !s.trim().is_empty())
        {
            candidates.push((term, "generic"));
        }
        for &(name, kind) in &[
            ("ghostty", "dash-e"),
            ("kitty", "kitty"),
            ("alacritty", "alacritty"),
            ("wezterm", "wezterm"),
            ("gnome-terminal", "dash-dash"),
            ("konsole", "dash-e"),
            ("xfce4-terminal", "dash-e"),
            ("x-terminal-emulator", "dash-e"),
            ("foot", "dash-e"),
            ("xterm", "dash-e"),
        ] {
            candidates.push((name.to_owned(), kind));
        }
        for (name, kind) in candidates {
            let Some(term_bin) = find_in_path(&name) else {
                continue;
            };
            let args: Vec<std::ffi::OsString> = match kind {
                "kitty" => vec![
                    "--directory".into(),
                    cwd.as_os_str().to_owned(),
                    editor_bin.as_os_str().to_owned(),
                    target.as_os_str().to_owned(),
                ],
                "alacritty" => vec![
                    "--working-directory".into(),
                    cwd.as_os_str().to_owned(),
                    "-e".into(),
                    editor_bin.as_os_str().to_owned(),
                    target.as_os_str().to_owned(),
                ],
                "wezterm" => vec![
                    "start".into(),
                    "--cwd".into(),
                    cwd.as_os_str().to_owned(),
                    "--".into(),
                    editor_bin.as_os_str().to_owned(),
                    target.as_os_str().to_owned(),
                ],
                "dash-dash" => vec![
                    "--working-directory".into(),
                    cwd.as_os_str().to_owned(),
                    "--".into(),
                    editor_bin.as_os_str().to_owned(),
                    target.as_os_str().to_owned(),
                ],
                _ => vec![
                    "-e".into(),
                    editor_bin.as_os_str().to_owned(),
                    target.as_os_str().to_owned(),
                ],
            };
            spawn_detached(&term_bin, &args, cwd)?;
            return Ok(true);
        }
        Ok(false)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (editor_bin, target, cwd);
        Ok(false)
    }
}

fn posix_shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

struct DetailQuotaWindow {
    label: String,
    left: u8,
    reset: Option<i64>,
    color: Rgba,
}

enum DetailQuotaState {
    Windows(Vec<DetailQuotaWindow>),
    Refreshing,
    Unavailable,
}

fn quota_duration(seconds: i64) -> String {
    match seconds {
        86400.. => format!("{}d {}h", seconds / 86400, seconds / 3600 % 24),
        3600.. => format!("{}h {}m", seconds / 3600, seconds / 60 % 60),
        _ => format!("{}m", (seconds / 60).max(1)),
    }
}

fn quota_reset_time(reading: &QuotaReading) -> Option<i64> {
    Some(
        chrono::DateTime::parse_from_rfc3339(reading.reset.as_ref()?)
            .ok()?
            .timestamp(),
    )
}

fn quota_weight(plan: Option<&str>, label: &str) -> f64 {
    match (plan, label) {
        (Some("ChatGPT Plus Subscription"), "Session" | "Weekly") => 1.,
        (Some("ChatGPT Pro 100 Subscription"), "Session" | "Weekly") => 5.,
        (Some("ChatGPT Pro 200 Subscription"), "Session" | "Weekly") => 20.,
        _ => 0.,
    }
}

fn quota_label_order(label: &str) -> u8 {
    match label {
        "Session" => 0,
        "Weekly" => 1,
        l if l.starts_with("Weekly · ") => 2,
        _ => 3,
    }
}

#[derive(Clone, Copy, PartialEq)]
enum DetailMenu {
    Checkout,
    Files,
    Scripts,
    Branch,
    Commit,
}

fn context_tokens(tokens: u64) -> String {
    match tokens {
        ..1000 => tokens.to_string(),
        1000..10000 => format!("{}k", (tokens as f64 / 100.).round() / 10.),
        10000..999500 => format!("{}k", (tokens as f64 / 1000.).round()),
        _ => format!("{}m", (tokens as f64 / 100_000.).round() / 10.),
    }
}

impl Workspace {
    pub(in crate::ui) fn details_open(&self) -> bool {
        !self.welcome && self.selected.is_some() && self.panel_state.details.thread == self.selected
    }

    pub(in crate::ui) fn take_detail_git_dialog(&mut self) -> bool {
        std::mem::take(&mut self.panel_state.details.git_dialog) && self.details_open()
    }

    pub(in crate::ui) fn floating_details(&self, window: &Window) -> bool {
        self.details_open() && !self.inline_details_fit(window)
    }

    fn inline_details_fit(&self, window: &Window) -> bool {
        self.details_canvas(window) >= 1012.
            && window.viewport_size().height >= px(236.)
            && !self.panel_maximized()
    }

    /// Inline cards are on by default. The floating card at narrower widths
    /// is independent and doesn't change the saved per-thread choice.
    pub(in crate::ui) fn sync_details(&mut self, window: &Window) {
        self.sync_terminal_layout();
        let inline = self.inline_details_fit(window);
        let changed = self.panel_state.inline != inline;
        self.panel_state.inline = inline;
        if self.details_editing() {
            return;
        }
        if self.panel_state.details.thread != self.selected || changed {
            // This decision belongs to the card that opened it. Its source
            // disappears when the layout crosses the inline threshold.
            if self.panel_state.details.git_dialog
                && (self.default_ref_warning().is_some()
                    || changed
                        && self.menu == Some(Menu::Field(Field::CommitChanges))
                        && self
                            .change_draft
                            .as_mut()
                            .is_some_and(|draft| draft.dismiss_on_resize()))
            {
                self.menu = None;
                self.push_review = None;
            }
            self.panel_state.details = DetailsState::default();
        }
        if inline
            && !self.details_open()
            && !self.welcome
            && self.inbox.is_none()
            && self.workflows.is_none()
            && self
                .current()
                .is_some_and(|t| !self.panel_state.hidden_details.contains(&t.id))
        {
            self.show_details();
        }
    }

    fn save_detail_visibility(&mut self, thread: Id, hidden: bool) {
        let Some(dir) = self.client.recovery_dir.parent() else {
            return;
        };
        let path = dir.join("hidden-details.json");
        // Other connected windows share these client-side preferences.
        if let Ok(bytes) = std::fs::read(&path)
            && let Ok(fresh) = serde_json::from_slice(&bytes)
        {
            self.panel_state.hidden_details = fresh;
        }
        let closed = &mut self.panel_state.hidden_details;
        if hidden {
            closed.insert(thread);
        } else {
            closed.remove(&thread);
        }
        let tmp = path.with_extension(format!("{}.tmp", Id::new_v4()));
        if let Ok(data) = serde_json::to_vec(closed)
            && (std::fs::write(&tmp, data).is_err() || std::fs::rename(&tmp, path).is_err())
        {
            let _ = std::fs::remove_file(tmp);
            self.toast = Some("Could not save thread details visibility.".into());
        }
    }

    pub(in crate::ui) fn details_editing(&self) -> bool {
        self.details_open()
            && (self.panel_state.details.editor.is_some()
                || self.panel_state.details.publish.is_some()
                || self.panel_state.details.menu == Some(DetailMenu::Branch))
    }

    fn details_panel_width(&self, window: &Window) -> f32 {
        if self.panel.is_some() && !self.panel_sheet(window) {
            self.panel_width(window)
        } else {
            0.
        }
    }

    fn details_canvas(&self, window: &Window) -> f32 {
        unscale_px(window.viewport_size().width)
            - self.details_panel_width(window)
            - self.sidebar_space(window)
    }

    // Upstream reserves a 640px chat lane, 48px outer padding and 32px
    // clearance from the card. On narrower canvases the card floats instead.
    pub(in crate::ui) fn details_inset(&self, window: &Window) -> f32 {
        let width = self.details_canvas(window);
        if !self.details_open() || width < 1012. {
            return 0.;
        }
        let lane = match self.preference("chat-width", "Default") {
            "Narrow" => 608.,
            "Wide" => 1152.,
            "Full width" => width,
            _ => 736.,
        };
        (2. * (280. + 12. + 32.) + lane - width).clamp(0., 276.)
    }

    pub(super) fn toggle_details(&mut self) {
        if self.panel_state.inline
            && let Some(thread) = self.selected
        {
            self.save_detail_visibility(thread, self.details_open());
        }
        if self.details_open() {
            self.panel_state.details = DetailsState::default();
            return;
        }
        self.show_details();
    }

    pub(in crate::ui) fn restore_detail_stop(&self, window: &mut Window, cx: &mut Context<Self>) {
        // Reopening the floating card restores its last control. On the
        // first mouse open the composer retains focus.
        if self.floating_details(window)
            && window.last_input_was_keyboard()
            && self.panel_state.details.keyboard.active.is_some()
        {
            self.area_focus.details.focus(window, cx);
        }
    }

    pub(super) fn available_editors(&self) -> Vec<ExternalEditor> {
        detect_installed_editors(false)
    }

    pub(super) fn preferred_editor(&self) -> ExternalEditor {
        let editors = self.available_editors();
        let preferred = self.preference("preferred-editor", "");
        editors
            .iter()
            .find(|e| e.id == preferred)
            .or_else(|| editors.first())
            .cloned()
            .unwrap_or(ExternalEditor {
                id: "file-manager",
                label: file_manager_label(),
                icon: "folder-closed",
                command: None,
                base_args: &[],
                terminal: false,
            })
    }

    pub(in crate::ui) fn open_in_preferred_editor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let editor = self.preferred_editor();
        self.open_in_editor(editor.id, window, cx);
    }

    pub(in crate::ui) fn open_in_editor(
        &mut self,
        editor_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(cwd) = self.current().map(|t| t.cwd.clone()) else {
            self.panel_state.details.menu = None;
            self.panel_state.details.menu_row = None;
            cx.notify();
            return;
        };
        self.open_path_in_editor(editor_id, cwd, window, cx);
    }

    pub(in crate::ui) fn open_path_in_editor(
        &mut self,
        editor_id: &str,
        target: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.panel_state.details.menu = None;
        self.panel_state.details.menu_row = None;
        let editors = detect_installed_editors(false);
        let Some(editor) = editors.into_iter().find(|e| e.id == editor_id) else {
            return;
        };
        if self.preference("preferred-editor", "") != editor.id {
            self.state
                .options
                .preferences
                .insert("preferred-editor".into(), editor.id.to_owned());
            self.save_settings();
        }
        if self.client.remote {
            self.toast = Some("Remote workspace. Use the server’s file panel.".into());
            cx.notify();
            return;
        }
        let Some(cwd) = self.current().map(|t| t.cwd.clone()) else {
            cx.notify();
            return;
        };
        if let Some(binary) = editor.command {
            if editor.terminal {
                match spawn_terminal_editor(&binary, &target, &cwd) {
                    Ok(true) => {}
                    Ok(false) => {
                        let cmd_name = binary
                            .file_name()
                            .map(|s| s.to_string_lossy().into_owned())
                            .unwrap_or_else(|| editor.id.to_owned());
                        let arg = if target == cwd {
                            ".".to_owned()
                        } else {
                            posix_shell_quote(&target.to_string_lossy())
                        };
                        self.open_terminal(true, false, window, cx);
                        self.write_terminal(format!(" {cmd_name} {arg}\r").into_bytes());
                    }
                    Err(e) => {
                        self.toast = Some(format!("Failed to open in {}: {e}", editor.label));
                    }
                }
            } else {
                let mut args: Vec<std::ffi::OsString> =
                    editor.base_args.iter().map(Into::into).collect();
                args.push(target.as_os_str().to_owned());
                if let Err(e) = spawn_detached(&binary, &args, &cwd) {
                    self.toast = Some(format!("Failed to open in {}: {e}", editor.label));
                }
            }
        } else if let Err(e) = open::that_detached(&target) {
            self.toast = Some(e.to_string());
        }
        cx.notify();
    }

    pub(super) fn details_is_customized(&self) -> bool {
        self.state.options.preferences.contains_key("details.order")
            || VISIBILITY_ITEMS
                .iter()
                .any(|&(id, _, on)| self.detail_enabled(id) != on)
    }

    pub(super) fn toggle_detail_visibility_item(&mut self, id: &str) {
        if id == "reset" {
            self.state
                .options
                .preferences
                .retain(|key, _| !key.starts_with("details."));
        } else if let Some(&(_, _, default)) =
            VISIBILITY_ITEMS.iter().find(|&&(key, _, _)| key == id)
        {
            let key = format!("details.{id}");
            let on = !self.detail_enabled(id);
            if on == default {
                self.state.options.preferences.remove(&key);
            } else {
                self.state.options.preferences.insert(key, on.to_string());
            }
        } else {
            return;
        }
        self.save_settings();
    }

    fn active_quota_provider(&self) -> Option<QuotaProvider> {
        let driver = self
            .state
            .providers
            .iter()
            .find(|p| p.name == self.selection.provider)
            .map(Provider::driver_name)
            .unwrap_or(self.selection.provider.as_str());
        match driver {
            "Claude" => Some(QuotaProvider::Claude),
            "Codex" => Some(QuotaProvider::Codex),
            "Grok Build" | "Grok" => Some(QuotaProvider::Grok),
            _ => None,
        }
    }

    fn detail_quota_state(&self) -> DetailQuotaState {
        let time = now();
        let target = self.active_quota_provider();
        if let Some(driver) = target {
            let mut accounts: HashMap<
                Id,
                HashMap<&str, (&QuotaSource, &HubAccount, &QuotaReading)>,
            > = HashMap::new();
            for source in self
                .state
                .quota_sources
                .iter()
                .filter(|s| s.enabled && s.hub)
            {
                for reading in &source.readings {
                    let Some(account) = &reading.hub_account else {
                        continue;
                    };
                    if account.provider != driver {
                        continue;
                    }
                    let windows = accounts.entry(account.id).or_default();
                    if windows
                        .get(reading.label.as_str())
                        .is_none_or(|(prev, _, _)| source.checked_at > prev.checked_at)
                    {
                        windows.insert(&reading.label, (source, account, reading));
                    }
                }
            }
            if !accounts.is_empty() {
                let mut labels: Vec<&str> =
                    accounts.values().flat_map(|w| w.keys().copied()).collect();
                labels.sort_by_key(|l| (quota_label_order(l), *l));
                labels.dedup();
                let mut result = Vec::new();
                for label in labels {
                    let mut entries = Vec::new();
                    for windows in accounts.values() {
                        let Some(&(source, account, reading)) = windows.get(label) else {
                            continue;
                        };
                        let mut used = reading.used.clamp(0., 100.);
                        let mut reset = quota_reset_time(reading);
                        if reading.label == "Session"
                            && let Some(weekly) = source.readings.iter().find(|r| {
                                r.label == "Weekly"
                                    && r.used >= 100.
                                    && r.hub_account.as_ref().is_some_and(|a| {
                                        a.id == account.id && a.provider == account.provider
                                    })
                            })
                        {
                            let cutoff = source.checked_at.max(time);
                            reset = match (reset, quota_reset_time(weekly)) {
                                (Some(s), Some(w)) if s > cutoff && w > cutoff => {
                                    if s <= w || used >= 100. {
                                        Some(s.max(w))
                                    } else {
                                        Some(w)
                                    }
                                }
                                _ => None,
                            };
                            used = 100.;
                        }
                        let w = quota_weight(account.plan.as_deref(), &reading.label);
                        entries.push((used, w, reset));
                    }
                    if entries.is_empty() {
                        continue;
                    }
                    let equal = entries.iter().any(|&(_, w, _)| w == 0.);
                    let mut total = 0.;
                    let mut used_sum = 0.;
                    let mut next_reset = None;
                    for (u, w, r) in entries {
                        let weight = if equal { 1. } else { w };
                        total += weight;
                        used_sum += u * weight;
                        if let Some(at) = r
                            && at > time
                        {
                            next_reset = Some(next_reset.map_or(at, |prev: i64| prev.min(at)));
                        }
                    }
                    let left = (100. - used_sum / total).round().clamp(0., 100.) as u8;
                    let color = if left <= 10 {
                        rgb(0xff5353)
                    } else if left <= 20 {
                        rgb(0xfd9e28)
                    } else if driver == QuotaProvider::Claude {
                        rgb(0xd97757)
                    } else {
                        self.fg().opacity(0.65)
                    };
                    result.push(DetailQuotaWindow {
                        label: label.to_owned(),
                        left,
                        reset: next_reset,
                        color,
                    });
                }
                if !result.is_empty() {
                    return DetailQuotaState::Windows(result);
                }
            }
        }
        // Fall back to enabled non-hub HTTP quota feeds when present.
        let mut feed_windows = Vec::new();
        let mut refreshing = false;
        for source in self.state.quota_sources.iter().filter(|s| s.enabled) {
            if source.readings.is_empty() && source.status.is_empty() {
                refreshing = true;
            }
            if !source.hub || !source.readings.iter().any(|r| r.hub_account.is_some()) {
                for reading in &source.readings {
                    let left = (100. - reading.used.clamp(0., 100.)).round() as u8;
                    let color = if left <= 10 {
                        rgb(0xff5353)
                    } else if left <= 20 {
                        rgb(0xfd9e28)
                    } else {
                        self.fg().opacity(0.65)
                    };
                    feed_windows.push(DetailQuotaWindow {
                        label: reading.label.clone(),
                        left,
                        reset: quota_reset_time(reading),
                        color,
                    });
                }
            }
        }
        if !feed_windows.is_empty() {
            return DetailQuotaState::Windows(feed_windows);
        }
        if refreshing {
            DetailQuotaState::Refreshing
        } else {
            DetailQuotaState::Unavailable
        }
    }

    fn detail_usage_rows(&self, over: Rgba, cx: &Context<Self>) -> Div {
        let highlighted = self.panel_state.details.keyboard.highlighted(Stop::Usage);
        let time = now();
        match self.detail_quota_state() {
            DetailQuotaState::Windows(windows) => {
                let mut group = col()
                    .id("details-limits")
                    .relative()
                    .rounded(px(8.))
                    .cursor_pointer()
                    .hover(move |s| s.bg(over))
                    .when(highlighted, |s| s.child(self.detail_ring(0., false)))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.detail_action(Act::Settings("Usage"), window, cx);
                    }));
                for (i, w) in windows.into_iter().take(4).enumerate() {
                    let reset_text = w.reset.map(|at| {
                        if at > time {
                            format!(" · resets in {}", quota_duration(at - time))
                        } else {
                            " · resets now".into()
                        }
                    });
                    let tip = format!(
                        "{}: {}% left{}\nOpen usage",
                        w.label,
                        w.left,
                        reset_text.as_deref().unwrap_or("")
                    );
                    let ink = if w.left <= 20 { w.color } else { self.dim() };
                    group = group.child(
                        row()
                            .id(("details-limit-row", i))
                            .flex_none()
                            .h(px(24.))
                            .px(px(10.))
                            .gap(px(10.))
                            .text_size(px(12.))
                            .text_color(self.dim())
                            .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                            .child(
                                div()
                                    .max_w(px(88.))
                                    .truncate()
                                    .font_weight(FontWeight::NORMAL)
                                    .child(w.label),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(24.))
                                    .h(px(3.))
                                    .rounded_full()
                                    .bg(self.dim().opacity(if self.state.options.light {
                                        0.3
                                    } else {
                                        0.2
                                    }))
                                    .when(w.left > 0, |s| {
                                        s.child(
                                            div()
                                                .h_full()
                                                .min_w(px(6.))
                                                .w(relative(f32::from(w.left) / 100.))
                                                .rounded_full()
                                                .bg(w.color),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .whitespace_nowrap()
                                    .text_color(if w.left <= 20 {
                                        ink
                                    } else {
                                        self.fg().opacity(0.8)
                                    })
                                    .child(format!("{}% left", w.left)),
                            ),
                    );
                }
                col().child(group)
            }
            DetailQuotaState::Refreshing => col().child(
                row()
                    .id("details-limits")
                    .relative()
                    .when(highlighted, |s| s.child(self.detail_ring(0., false)))
                    .h(px(24.))
                    .px(px(10.))
                    .rounded(px(8.))
                    .text_size(px(12.))
                    .text_color(self.dim())
                    .cursor_pointer()
                    .hover(move |s| s.bg(over))
                    .tooltip(|window, cx| Tooltip::new("Open usage").build(window, cx))
                    .child(div().font_weight(FontWeight::NORMAL).child("Limits"))
                    .child(spacer())
                    .child("Refreshing…")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.detail_action(Act::Settings("Usage"), window, cx);
                    })),
            ),
            DetailQuotaState::Unavailable => col().child(
                row()
                    .id("details-limits")
                    .relative()
                    .when(highlighted, |s| s.child(self.detail_ring(0., false)))
                    .h(px(24.))
                    .px(px(10.))
                    .rounded(px(8.))
                    .text_size(px(12.))
                    .text_color(self.dim())
                    .cursor_pointer()
                    .hover(move |s| s.bg(over))
                    .tooltip(|window, cx| Tooltip::new("Open usage").build(window, cx))
                    .child(div().font_weight(FontWeight::NORMAL).child("Limits"))
                    .child(spacer())
                    .child("Unavailable")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.detail_action(Act::Settings("Usage"), window, cx);
                    })),
            ),
        }
    }

    fn details_visibility_menu(&self, window: &Window, cx: &Context<Self>) -> Stateful<Div> {
        let edge = if !self.state.options.light {
            self.scheme_color("edge", rgb(0x252525))
        } else {
            self.edge()
        };
        let over = self.over();
        let selected = self.panel_state.details.visibility_row;
        let mut items = col()
            .id("thread-visibility-items")
            .occlude()
            .w(px(232.))
            .max_h((window.viewport_size().height - px(16.)).min(px(468.)))
            .track_scroll(&self.panel_state.details.visibility_scroll)
            .overflow_y_scroll()
            .p(px(4.))
            .bg(self.dropdown_glass(self.surface()))
            .text_color(self.fg())
            .border_1()
            .border_color(edge)
            .rounded(px(8.))
            .shadow_lg()
            .text_size(px(14.))
            .child(muted_label("Show in thread details").px(px(8.)).py(px(6.)));
        for (i, &(id, label, _)) in VISIBILITY_ITEMS.iter().enumerate() {
            items = items.child(
                row()
                    .id(format!("detail-{id}"))
                    .flex_none()
                    .h(px(28.))
                    .px(px(8.))
                    .gap(px(8.))
                    .rounded(px(5.))
                    .cursor_pointer()
                    .font_weight(FontWeight::NORMAL)
                    .when(selected == Some(i), |s| s.bg(over))
                    .hover(move |s| s.bg(over))
                    .on_mouse_move(cx.listener(move |this, _, _, cx| {
                        if this.panel_state.details.visibility_row != Some(i) {
                            this.panel_state.details.visibility_row = Some(i);
                            cx.notify();
                        }
                    }))
                    .child(
                        icon("check")
                            .size(px(16.))
                            .text_color(self.fg())
                            .when(!self.detail_enabled(id), |s| s.opacity(0.)),
                    )
                    .child(label)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.toggle_detail_visibility_item(id);
                        cx.notify();
                    })),
            );
        }
        let modified = self.details_is_customized();
        let reset_idx = VISIBILITY_ITEMS.len();
        items
            .child(div().flex_none().h(px(1.)).bg(edge).my(px(4.)).mx(px(8.)))
            .child(
                row()
                    .id("reset-thread-visibility")
                    .flex_none()
                    .h(px(28.))
                    .px(px(8.))
                    .rounded(px(5.))
                    .font_weight(FontWeight::NORMAL)
                    .when(modified, |s| {
                        s.cursor_pointer()
                            .when(selected == Some(reset_idx), |s| s.bg(over))
                            .hover(move |s| s.bg(over))
                            .on_mouse_move(cx.listener(move |this, _, _, cx| {
                                if this.panel_state.details.visibility_row != Some(reset_idx) {
                                    this.panel_state.details.visibility_row = Some(reset_idx);
                                    cx.notify();
                                }
                            }))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.toggle_detail_visibility_item("reset");
                                this.panel_state.details.visibility_row = None;
                                cx.notify();
                            }))
                    })
                    .when(!modified, |s| s.opacity(0.55).cursor_default())
                    .child("Reset to default"),
            )
    }

    fn show_details(&mut self) {
        self.panel_state.details = DetailsState {
            thread: self.selected,
            ..Default::default()
        };
        if let Some(LastFocus(id, stop)) = self.panel_state.last_detail_focus
            && self.selected == Some(id)
        {
            self.panel_state.details.keyboard.active = Some(stop);
        }
        self.workspace(WorkspaceAction::Status);
        if self.current().is_some() {
            self.workspace(WorkspaceAction::Scripts);
        }
    }

    pub(in crate::ui) fn load_project_actions(&mut self, scripts: Vec<(String, String)>) {
        self.scripts = self
            .project_actions()
            .into_iter()
            .map(|s| (s.name, s.command))
            .chain(scripts)
            .collect();
    }

    pub(super) fn details_shortcut(
        &mut self,
        k: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let nav = &self.area_focus.navigation;
        if !k.modifiers.control
            && !k.modifiers.platform
            && !k.modifiers.alt
            && self.selected.is_some()
        {
            if nav["square-menu"].is_focused(window) {
                match k.key.as_str() {
                    "enter" | "space" => {
                        self.toggle_details();
                        if self.details_open() {
                            self.area_focus.details.focus(window, cx);
                        }
                        cx.notify();
                        return true;
                    }
                    "tab" if self.floating_details(window) => {
                        if k.modifiers.shift {
                            self.toggle_details();
                            window.focus_prev(cx);
                        } else {
                            let kb = &mut self.panel_state.details.keyboard;
                            kb.active = kb.stops.first().copied();
                            self.area_focus.details.focus(window, cx);
                        }
                        cx.notify();
                        return true;
                    }
                    _ => {}
                }
            }
            if matches!(k.key.as_str(), "enter" | "space") {
                if nav["panel-bottom"].is_focused(window) {
                    self.activate(Act::Terminal, window, cx);
                    return true;
                }
                if nav["panel-right"].is_focused(window) {
                    let action = if self.panel.is_some() {
                        Act::HidePanel
                    } else {
                        Act::Panel(Panel::Launcher)
                    };
                    self.activate(action, window, cx);
                    return true;
                }
            }
        }
        if self.details_open() {
            if self.panel_state.details.publish.is_some() {
                return self.publish_key(k, window, cx);
            }
            if self.panel_state.details.editor.is_some() {
                return self.editor_key(k, window, cx);
            }
            if self.detail_keys(k, window, cx) {
                return true;
            }
            if k.key == "escape" {
                if self.panel_state.details.visibility.take().is_none()
                    && self.panel_state.details.menu.take().is_none()
                {
                    if self.panel_state.inline {
                        return false;
                    }
                    self.toggle_details();
                    self.area_focus.navigation["square-menu"].focus(window, cx);
                } else {
                    self.focus_composer(window, cx);
                }
                cx.notify();
                return true;
            }
            if self.panel_state.details.menu == Some(DetailMenu::Branch) {
                return false;
            }
        }
        if self.console.is_some() && self.focus.is_focused(window) {
            return false;
        }
        if !k.modifiers.control && !k.modifiers.alt && !k.modifiers.platform {
            // Match the focus handle itself. A descendant can be an editor,
            // a search field or a terminal and must keep ordinary typing.
            let area = &self.area_focus;
            let button = self.focused_thread_row(window).is_some();
            if self.current().is_none()
                || self.panel_state.popup.is_some()
                || self.panel_state.details.menu.is_some()
                || (button && matches!(k.key.as_str(), "space" | "enter"))
                || !(button
                    || self.focus.is_focused(window)
                    || area.conversation.is_focused(window)
                    || area.details.is_focused(window)
                    || (area.panel.is_focused(window)
                        && !self.terminal_in_panel()
                        && !matches!(self.panel, Some(Panel::Browser | Panel::Launcher))))
            {
                return false;
            }
        }
        let chord = shortcuts::chord(k);
        let favorite = self.binding("editor.favorite");
        if !favorite.is_empty() && chord == favorite && self.current().is_some() {
            self.open_in_preferred_editor(window, cx);
            return true;
        }
        // The application's own accelerators take precedence if a later
        // keybinding change introduces a conflict.
        if self
            .state
            .options
            .keybindings
            .iter()
            .any(|(id, key)| id.starts_with("project-action.") && key == &chord)
            && !shortcuts::COMMANDS
                .iter()
                .any(|c| self.binding(c.0) == chord)
        {
            let actions = self.project_actions();
            if let Some(index) = actions.iter().position(|s| s.chord == chord) {
                let server: Vec<_> = self
                    .scripts
                    .iter()
                    .filter(|(name, cmd)| {
                        !actions.iter().any(|a| &a.name == name && &a.command == cmd)
                    })
                    .cloned()
                    .collect();
                // The shortcut is available before the first server script listing.
                self.load_project_actions(server);
                self.detail_action(Act::Menu(Menu::ConfirmScript(index)), window, cx);
                return true;
            }
        }
        false
    }

    fn detail_action(&mut self, action: Act, window: &mut Window, cx: &mut Context<Self>) {
        self.panel_state.details = Default::default();
        self.act(action, window, cx);
    }

    fn toggle_detail_menu(
        &mut self,
        menu: DetailMenu,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if menu == DetailMenu::Checkout && !self.detail_workspace_selectable() {
            return;
        }
        if menu == DetailMenu::Commit && self.panel_state.details.menu != Some(menu) {
            self.workspace(WorkspaceAction::Status);
            if !self.git_menu_available() {
                return;
            }
        }
        if menu == DetailMenu::Files && self.panel_state.details.menu != Some(menu) {
            let _ = detect_installed_editors(true);
        }
        self.hint = None;
        let workspace_index = self.draft_selection(Menu::DraftWorkspace, cx);
        let state = &mut self.panel_state.details;
        state.visibility = None;
        state.visibility_row = None;
        state.visibility_typing = None;
        state.navigation = Default::default();
        state.menu_row = None;
        state.list_scroll = ScrollHandle::new();
        if window.last_input_was_keyboard() {
            state.keyboard.active = Some(
                if matches!(
                    menu,
                    DetailMenu::Files | DetailMenu::Scripts | DetailMenu::Commit
                ) {
                    Stop::Menu(menu)
                } else {
                    Stop::Control(menu)
                },
            );
        }
        state.menu = (state.menu != Some(menu)).then_some(menu);
        if state.menu == Some(DetailMenu::Checkout) {
            state.menu_row = Some(workspace_index);
            self.area_focus.details.focus(window, cx);
            if self.previous_worktree().is_some() {
                self.workspace(WorkspaceAction::Branches);
            }
        } else if state.menu == Some(DetailMenu::Branch) {
            let refs = cx.new(|cx| InputState::new(window, cx).placeholder("Search refs..."));
            state.menu_row = None;
            cx.subscribe(&refs, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.panel_state.details.menu_row = Some(0);
                    this.panel_state.details.list_scroll.scroll_to_item(0);
                }
                cx.notify()
            })
            .detach();
            refs.update(cx, |r, cx| r.focus(window, cx));
            state.refs = Some(refs);
            self.workspace(WorkspaceAction::Branches);
        }
        cx.notify();
    }

    fn select_detail_ref(&mut self, action: Act, window: &mut Window, cx: &mut Context<Self>) {
        self.panel_state.details.menu = None;
        self.panel_state.details.menu_row = None;
        self.act(action, window, cx);
        if self.menu.is_none() {
            self.focus_composer(window, cx);
        }
        cx.notify();
    }

    fn branch_matches(&self, cx: &App) -> Vec<menus::Item> {
        self.panel_state
            .details
            .refs
            .as_ref()
            .map(|r| self.branch_items(&r.read(cx).value()))
            .unwrap_or_default()
    }

    fn detail_workspace_selectable(&self) -> bool {
        !self.has_multiple_models()
            && self.current().is_some_and(|t| {
                t.unsent
                    && t.project.is_some()
                    && (!self.status.branch.is_empty() || t.planned_worktree.is_some())
            })
    }

    fn checkout_content(
        &self,
        control: Stateful<Div>,
        label: String,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let Some(thread) = self.current() else {
            return control;
        };
        let planned = self.draft_worktree_plan(thread).is_some();
        let identified = thread.project.is_some() || !thread.unsent;
        let linked = self
            .state
            .projects
            .iter()
            .any(|p| Some(p.id) == thread.project && p.path != thread.cwd);
        let folder = if planned {
            "folder-git-2"
        } else if linked {
            "folder-git"
        } else {
            "folder"
        };
        let path = thread.cwd.to_string_lossy().to_string();
        let tip = if self.has_multiple_models() {
            "Each model starts in its own worktree.".to_owned()
        } else if planned {
            "New worktree".to_owned()
        } else if identified {
            path.clone()
        } else {
            "Current checkout".to_owned()
        };
        let control = control
            .child(
                self.with_hint(
                    row()
                        .id("details-machine")
                        .justify_center()
                        .size(px(16.))
                        .child(icon("monitor").size(px(18.)).text_color(self.dim())),
                    "details-machine",
                    label.clone(),
                    false,
                    cx,
                ),
            )
            .child(div().truncate().flex_1().child(self.desktop_label(label)))
            .child(
                self.with_hint(
                    row()
                        .id("details-folder")
                        .justify_center()
                        .size(px(16.))
                        .child(icon(folder).size(px(16.)).text_color(self.dim())),
                    "details-folder",
                    tip,
                    false,
                    cx,
                ),
            );
        if identified && !planned {
            self.with_ref_copy(control, "Copy full path", path, cx)
        } else {
            control
        }
    }

    fn details_control(
        &self,
        menu: DetailMenu,
        name: &'static str,
        label: String,
        action: Option<Act>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let (over, hover) = if self.state.options.light {
            (self.over(), self.fg().opacity(0.1))
        } else {
            (rgb(0x212121), rgb(0x313131))
        };
        let state = &self.panel_state.details;
        let active = state.menu == Some(menu);
        let kb = &state.keyboard;
        let blocked = (menu == DetailMenu::Commit)
            .then(|| self.git_blocked(self.quick_git()))
            .flatten();
        let disabled_menu = menu == DetailMenu::Commit && !self.git_menu_available();
        let preferred_editor_tip = (menu == DetailMenu::Files)
            .then(|| format!("Open in {}", self.preferred_editor().label));
        let hints: Option<(&'static str, String, &'static str)> = match menu {
            DetailMenu::Scripts => Some((
                "Run project script",
                "Run project script".into(),
                "Project scripts",
            )),
            DetailMenu::Files => Some((
                "details-open-in",
                preferred_editor_tip.unwrap_or_else(|| format!("Open in {}", file_manager_label())),
                "Choose editor",
            )),
            DetailMenu::Commit => Some((
                if blocked.is_some() {
                    "details-git-blocked"
                } else {
                    self.quick_git().label()
                },
                blocked.unwrap_or_else(|| self.quick_git().label()).into(),
                "Git action options",
            )),
            _ => None,
        };
        let locked = menu == DetailMenu::Checkout && !self.detail_workspace_selectable();
        let anchor = state.anchors[menu as usize].clone();
        let mut control = row()
            .relative()
            .child(
                canvas(move |b, _, _| anchor.set(b), |_, _, _, _| {})
                    .absolute()
                    .inset_0(),
            )
            .id(("detail-menu", menu as usize))
            .h(px(32.))
            .flex_none()
            .rounded(px(8.))
            .when(!locked, |s| {
                s.cursor_pointer()
                    .when(active, |s| s.bg(over))
                    .hover(move |s| s.bg(over))
            });
        let mut primary = row()
            .id(("detail-primary", menu as usize))
            .h_full()
            .flex_1()
            .min_w_0()
            .rounded_l(px(8.))
            .pl(px(11.))
            .pr(px(10.))
            .gap(px(10.))
            .when(!locked, |s| s.hover(move |s| s.bg(hover)));
        if menu == DetailMenu::Checkout {
            primary = self.checkout_content(primary, label, cx);
            if locked {
                return control.text_color(self.dim()).child(primary);
            }
        } else {
            primary = primary
                .when(blocked.is_some(), |s| {
                    s.cursor(CursorStyle::OperationNotAllowed)
                })
                .child(icon(name).size(px(16.)).text_color(
                    if menu == DetailMenu::Commit && name == "check" {
                        rgb(0x00bc7d)
                    } else if blocked.is_some() {
                        self.dim().opacity(0.6)
                    } else {
                        self.dim()
                    },
                ))
                .child(
                    div()
                        .truncate()
                        .flex_1()
                        .when(blocked.is_some(), |s| s.opacity(0.55))
                        .child(self.desktop_label(label)),
                );
        }
        if menu == DetailMenu::Branch
            && let Some(t) = self.current()
        {
            control = self.with_branch_copy(control, self.draft_branch(t).into(), cx);
        }
        let mut arrow = row()
            .id(("detail-chevron", menu as usize))
            .justify_center()
            .size(px(32.))
            .flex_none()
            .relative()
            .rounded_r(px(8.))
            .when(active && hints.is_some(), |s| s.bg(hover))
            .when(!disabled_menu, |s| s.hover(move |s| s.bg(hover)))
            .when(disabled_menu, |s| s.opacity(0.5).cursor_default())
            .child(icon("chevron-down").text_color(self.dim()))
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.toggle_detail_menu(menu, window, cx);
            }));
        let has_hints = hints.is_some();
        if let Some((trigger, main_tip, chooser)) = hints
            && state.menu.is_none()
        {
            primary = self.with_hint(primary, trigger, main_tip, blocked.is_none(), cx);
            if !disabled_menu {
                arrow = self.with_hint(arrow, chooser, chooser.into(), true, cx);
            }
        }
        control
            .child(primary)
            .child(arrow.when(kb.highlighted(Stop::Menu(menu)), |s| {
                s.child(self.detail_ring(0., true))
            }))
            .when(kb.highlighted(Stop::Control(menu)), |s| {
                s.child(self.detail_ring(if has_hints { 32. } else { 0. }, false))
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                if menu == DetailMenu::Files {
                    this.open_in_preferred_editor(window, cx);
                } else if menu == DetailMenu::Commit {
                    if blocked.is_some() {
                        this.workspace(WorkspaceAction::Status);
                        return;
                    }
                    if window.last_input_was_keyboard() {
                        this.panel_state.details.keyboard.active = Some(Stop::Control(menu));
                    }
                    this.run_git_control(this.quick_git(), window, cx);
                } else if let Some(act) = &action {
                    this.detail_action(act.clone(), window, cx);
                } else {
                    this.toggle_detail_menu(menu, window, cx);
                }
            }))
    }

    fn detail_item(
        &self,
        id: usize,
        name: &'static str,
        title: &str,
        action: Option<Act>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let over = self.over();
        row()
            .id(("detail-item", id))
            .when(
                self.panel_state.details.menu_row == Some(id)
                    && self.panel_state.details.menu.is_some()
                    && title != "Initialize Git",
                |s| s.bg(over),
            )
            .cursor_pointer()
            .rounded(px(4.))
            .h(px(28.))
            .flex_none()
            .px(px(6.))
            .gap(px(6.))
            .hover(move |s| s.bg(over))
            .child(icon(name).text_color(self.dim()))
            .child(div().truncate().child(title.to_owned()))
            .on_click(cx.listener(move |this, _, window, cx| {
                if let Some(act) = &action {
                    this.detail_action(act.clone(), window, cx);
                } else {
                    this.panel_state.details.menu = None;
                    cx.notify();
                }
            }))
    }

    fn details_menu_view(
        &self,
        choice: DetailMenu,
        local: &[ProjectAction],
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let mut body = col()
            .w(px(262.))
            .occlude()
            .bg(self.surface())
            .text_color(self.fg())
            .font_weight(FontWeight::NORMAL)
            .shadow_lg()
            .p(px(4.))
            .border_1()
            .border_color(if self.state.options.light {
                self.edge()
            } else {
                rgb(0x282828)
            })
            .rounded(px(8.))
            .text_size(px(14.));
        match choice {
            DetailMenu::Checkout => {
                body = body.child(
                    row()
                        .h(px(28.))
                        .px(px(8.))
                        .text_size(px(12.))
                        .text_color(self.dim())
                        .child("Workspace"),
                );
                let selected = self.draft_selection(Menu::DraftWorkspace, cx);
                for (index, item) in self
                    .items_for(Menu::DraftWorkspace, cx)
                    .into_iter()
                    .enumerate()
                {
                    let hint = !item.hint.is_empty();
                    let over = self.fg().opacity(0.08);
                    body = body.child(
                        row()
                            .id(("detail-workspace", index))
                            .flex_none()
                            .h(px(if hint { 46. } else { 28. }))
                            .px(px(6.))
                            .gap(px(5.))
                            .rounded(px(4.))
                            .cursor_pointer()
                            .when(selected == index, |s| s.bg(over))
                            .when(
                                selected != index
                                    && self.panel_state.details.menu_row == Some(index),
                                |s| s.bg(self.over()),
                            )
                            .on_mouse_move(cx.listener(move |this, _, _, cx| {
                                if this.panel_state.details.menu_row != Some(index) {
                                    this.panel_state.details.menu_row = Some(index);
                                    cx.notify();
                                }
                            }))
                            .child(
                                icon(item.icon)
                                    .size(px(12.))
                                    .text_color(self.dim())
                                    .when(hint, |s| s.mb(px(17.))),
                            )
                            .child(
                                col()
                                    .flex_1()
                                    .min_w_0()
                                    .child(div().truncate().child(item.title))
                                    .when(hint, |s| {
                                        s.child(
                                            small()
                                                .truncate()
                                                .text_color(self.dim())
                                                .child(item.hint),
                                        )
                                    }),
                            )
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.select_detail_ref(item.action.clone(), window, cx)
                            })),
                    );
                }
            }
            DetailMenu::Files => {
                let editors = self.available_editors();
                let preferred = self.preferred_editor().id;
                let shortcut = shortcuts::label(self.binding("editor.favorite"));
                let over = self.over();
                let mut list = col()
                    .id("editor-list")
                    .track_scroll(&self.panel_state.details.list_scroll)
                    .max_h(px(
                        (unscale_px(window.viewport_size().height) - 220.).clamp(80., 360.)
                    ))
                    .overflow_y_scroll();
                for (index, editor) in editors.into_iter().enumerate() {
                    let editor_id = editor.id;
                    let is_preferred = editor_id == preferred;
                    list = list.child(
                        row()
                            .id(("detail-editor", index))
                            .when(self.panel_state.details.menu_row == Some(index), |s| {
                                s.bg(over)
                            })
                            .cursor_pointer()
                            .rounded(px(4.))
                            .h(px(28.))
                            .flex_none()
                            .px(px(6.))
                            .gap(px(6.))
                            .hover(move |s| s.bg(over))
                            .on_mouse_move(cx.listener(move |this, _, _, cx| {
                                if this.panel_state.details.menu_row != Some(index) {
                                    this.panel_state.details.menu_row = Some(index);
                                    cx.notify();
                                }
                            }))
                            .child(icon(editor.icon).text_color(self.dim()))
                            .child(div().truncate().child(editor.label))
                            .child(spacer())
                            .when(is_preferred && !shortcut.is_empty(), |s| {
                                s.child(small().text_color(self.dim()).child(shortcut.clone()))
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.open_in_editor(editor_id, window, cx);
                            })),
                    );
                }
                body = body.child(list);
            }
            DetailMenu::Commit => {
                let compact = window.viewport_size().width < px(640.);
                body = body
                    .when(compact, |s| s.text_size(px(16.)))
                    .children(self.git_items(compact, cx));
            }
            DetailMenu::Scripts => {
                let mut scripts = col()
                    .id("action-list")
                    .track_scroll(&self.panel_state.details.list_scroll)
                    .max_h(px(
                        (unscale_px(window.viewport_size().height) - 220.).clamp(80., 320.)
                    ))
                    .overflow_y_scroll();
                for (i, (name, _)) in self.scripts.iter().enumerate() {
                    let script = local.get(i);
                    let label = script.map(ProjectAction::menu_label);
                    let mut item = self
                        .detail_item(
                            i,
                            script.map_or("play", ProjectAction::icon_name),
                            label.as_deref().unwrap_or(name),
                            Some(Act::Menu(Menu::ConfirmScript(i))),
                            cx,
                        )
                        .group("detail-script")
                        .relative()
                        .h(px(32.))
                        .when(self.panel_state.details.menu_row.unwrap_or(0) == i, |s| {
                            s.bg(self.over())
                        })
                        .child(spacer());
                    if let Some(script) = script {
                        if !script.chord.is_empty() {
                            item = item.child(
                                small()
                                    .text_color(self.dim())
                                    .child(shortcuts::label(&script.chord))
                                    .group_hover("detail-script", |s| s.opacity(0.)),
                            );
                        }
                        item = item.child(
                            row()
                                .id(("edit-script", i))
                                .absolute()
                                .right(px(8.))
                                .opacity(0.)
                                .group_hover("detail-script", |s| s.opacity(1.))
                                .size(px(24.))
                                .justify_center()
                                .child(icon("settings").size(px(14.)))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.start_action(Some(i), window, cx);
                                })),
                        );
                    }
                    scripts = scripts.child(item);
                }
                body = body.child(scripts).child(self.add_script_row(false, cx));
            }
            DetailMenu::Branch => {
                let Some(refs) = self.panel_state.details.refs.as_ref() else {
                    return body;
                };
                let mut list = col()
                    .id("branch-list")
                    .track_scroll(&self.panel_state.details.list_scroll)
                    .max_h(px(
                        (unscale_px(window.viewport_size().height) - 294.).clamp(50., 300.)
                    ))
                    .overflow_y_scroll();
                let matches = self.branch_matches(cx);
                if matches.is_empty() {
                    list = list.child(
                        div()
                            .h(px(36.))
                            .text_center()
                            .text_color(self.dim())
                            .child("No refs found."),
                    );
                }
                let active = self.current().map(|t| self.draft_branch(t));
                for (index, item) in matches.into_iter().enumerate() {
                    let over = self.over();
                    let mut entry = row().id(("detail-branch", index));
                    if item.icon == "git-branch" {
                        entry = self.with_branch_copy(entry, item.title.clone(), cx);
                    }
                    list = list.child(
                        entry
                            .h(px(28.))
                            .rounded(px(4.))
                            .flex_none()
                            .px(px(8.))
                            .cursor_pointer()
                            .when(Some(index) == self.panel_state.details.menu_row, |s| {
                                s.bg(over)
                            })
                            .when(active == Some(item.title.as_str()), |s| {
                                s.bg(self.fg().opacity(0.07))
                            })
                            .hover(move |s| s.bg(over))
                            .on_mouse_move(cx.listener(move |this, _, _, cx| {
                                if this.panel_state.details.menu_row != Some(index) {
                                    this.panel_state.details.menu_row = Some(index);
                                    cx.notify();
                                }
                            }))
                            .child(menus::branch_label(item.title))
                            .when(!item.hint.is_empty(), |s| {
                                s.child(
                                    small()
                                        .ml(px(4.))
                                        .text_size(px(11.))
                                        .text_color(self.dim().opacity(0.45))
                                        .child(item.hint),
                                )
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.select_detail_ref(item.action.clone(), window, cx);
                                cx.notify();
                            })),
                    );
                }
                body = body
                    .px(px(8.))
                    .pt(px(3.))
                    .pb(px(12.))
                    .child(
                        row()
                            .h(px(39.))
                            .mx(px(4.))
                            .mb(px(13.))
                            .border_b_1()
                            .border_color(if refs.read(cx).focus_handle(cx).is_focused(window) {
                                self.settings_accent()
                            } else {
                                self.edge()
                            })
                            .child(icon("search").size(px(14.)).opacity(0.65))
                            .child(
                                div().flex_1().ml(px(-4.)).child(
                                    self.editable_input(refs, cx)
                                        .appearance(false)
                                        .bordered(false)
                                        .w_full(),
                                ),
                            ),
                    )
                    .child(list);
                if let Some(plan) = self.current().and_then(|t| self.draft_worktree_plan(t)) {
                    body = body.pb(px(0.)).child(
                        div()
                            .mx(px(-8.))
                            .mt(px(12.))
                            .child(self.start_ref_toggle(plan.from_remote, cx)),
                    );
                }
            }
        }
        body
    }

    fn add_script_row(&self, first: bool, cx: &Context<Self>) -> Stateful<Div> {
        let over = if first && !self.state.options.light {
            rgb(0x212121)
        } else {
            self.over()
        };
        row()
            .id("add-project-script")
            .relative()
            .when(
                first
                    && self
                        .panel_state
                        .details
                        .keyboard
                        .highlighted(Stop::AddScript),
                |s| s.child(self.detail_ring(0., false)),
            )
            .when(
                !first && self.panel_state.details.menu_row == Some(self.scripts.len()),
                |s| s.bg(over),
            )
            .cursor_pointer()
            .flex_none()
            .h(px(if first { 32. } else { 28. }))
            .px(px(if first { 11. } else { 6. }))
            .rounded(px(6.))
            .gap(px(if first { 10. } else { 6. }))
            .hover(move |s| s.bg(over))
            .child(icon("plus").size(px(16.)).text_color(self.dim()))
            .child(self.desktop_label("Add project script"))
            .when(first && self.panel_state.details.menu.is_none(), |s| {
                self.with_hint(
                    s,
                    "Add project script",
                    "Add project script".into(),
                    true,
                    cx,
                )
            })
            .on_click(cx.listener(|this, _, window, cx| this.start_action(None, window, cx)))
    }

    fn context_row(&self, context: &api::ContextWindow) -> Stateful<Div> {
        let used = context.used_tokens;
        let limit = context.max_tokens.filter(|&n| n > 0);
        let fill = limit.map(|n| (used as f32 * 100. / n as f32).round().min(100.));
        let color = match fill {
            Some(percent) if percent >= 90. => rgb(0xff5353),
            Some(percent) if percent >= 80. => rgb(0xfd9e28),
            _ => self.dim(),
        };
        let tip = match limit {
            Some(n) => format!("{} of {n} tokens used", used),
            None => format!("{used} tokens used"),
        };
        let over = self.over();
        row()
            .id("details-context")
            .flex_none()
            .h(px(24.))
            .px(px(10.))
            .gap(px(12.))
            .rounded(px(8.))
            .text_size(px(12.))
            .text_color(self.dim())
            .hover(move |s| s.bg(over))
            .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            .child(div().font_weight(FontWeight::NORMAL).child("Context"))
            .child(match fill {
                Some(percent) => div()
                    .flex_1()
                    .h(px(3.))
                    .rounded_full()
                    .bg(self.dim().opacity(0.2))
                    .when(percent > 0., |s| {
                        s.child(
                            div()
                                .h_full()
                                .w(relative(percent / 100.))
                                .min_w(px(6.))
                                .rounded_full()
                                .bg(color),
                        )
                    }),
                None => spacer(),
            })
            .child(div().text_color(color).child(match limit {
                Some(n) => format!("{} / {}", context_tokens(used), context_tokens(n)),
                None => context_tokens(used),
            }))
    }

    pub(in crate::ui) fn details_overlay(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let covered = self.settings.is_some() || self.menu.is_some();
        if !self.details_open() || covered || self.panel_maximized() {
            if !self.details_open()
                || (!self.panel_state.inline && !self.panel_state.details.git_dialog)
            {
                self.panel_state.details = Default::default();
            } else {
                self.panel_state.details.menu = None;
                self.panel_state.details.visibility = None;
            }
            // The inline card belongs to the workspace behind the menu.
            // Only the floating card competes with other popovers.
            if !self.details_open() || !self.panel_state.inline || self.panel_maximized() {
                return None;
            }
        }
        self.poll_resources(window);
        self.update_git_preview(false);
        if self.detail_enabled("usage") {
            let now_ts = now();
            let needs_refresh = self
                .state
                .quota_sources
                .iter()
                .any(|s| s.enabled && (s.checked_at == 0 || now_ts - s.checked_at > 60));
            let cooled_down = self
                .panel_state
                .details
                .last_quota_refresh
                .is_none_or(|at| at.elapsed() >= std::time::Duration::from_secs(60));
            if needs_refresh && cooled_down && !self.disconnected {
                self.panel_state.details.last_quota_refresh = Some(std::time::Instant::now());
                self.request(Request::RefreshQuotas);
            }
        }
        let d = &mut self.panel_state.details;
        if !covered {
            d.git_dialog = false;
        }
        d.keyboard.visible = !covered
            && d.visibility.is_none()
            && d.menu.is_none()
            && self.area_focus.details.is_focused(window)
            && (window.last_input_was_keyboard() || d.keyboard.moving_to.is_some());
        if !d.keyboard.visible {
            d.keyboard.moving_to = None;
        }
        let thread = self.current()?;
        let context = thread.context_window.as_deref().filter(|_| {
            self.detail_enabled("context")
                && thread.selection.provider == self.selection.provider
                && thread.selection.model == self.selection.model
        });
        // Profiles can move while an existing thread still points at its
        // previous workspace. Only the current scratch root and its children
        // are shared scratch storage. A fresh draft has no workspace yet.
        let offers_git = thread.project.is_some()
            || (!thread.unsent
                && self
                    .state
                    .scratch_workspace_root
                    .as_ref()
                    .is_some_and(|root| !thread.cwd.starts_with(root)));
        let repo = offers_git && !self.status.branch.is_empty();
        let quiet = self.quiet_git_thread();
        let summary = self.panel_state.details.git.summary.as_ref();
        let (added, removed) = summary
            .map(|s| (s.added, s.removed))
            .unwrap_or((self.status.added, self.status.removed));
        let quick = self.quick_git();
        let show_git = repo
            && (!quiet
                || added > 0
                || removed > 0
                || quick == git::GitCommand::Pulling
                || self.panel_state.details.git_success.is_some()
                || self.git_blocked(quick).is_none());
        let usage = self.detail_enabled("usage");
        let state = &self.panel_state.details;
        let local = self.project_actions();
        let inline = self.inline_details_fit(window);
        let over = self.over();
        let mut card = col()
            .id("thread-details-card")
            // Only the card owns keyboard focus. The full-window overlay
            // would also take focus from right-clicks inside the composer.
            .track_focus(&self.area_focus.details)
            .max_h((window.viewport_size().height - app_menu::height() - px(78.)).max(px(120.)))
            .overflow_y_scroll()
            .absolute()
            .occlude()
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, e: &MouseDownEvent, window, cx| {
                    this.panel_state.details.menu = None;
                    this.panel_state.details.visibility = Some(e.position);
                    this.panel_state.details.visibility_row = None;
                    this.panel_state.details.visibility_scroll = ScrollHandle::new();
                    this.panel_state.details.visibility_typing = None;
                    this.area_focus.details.focus(window, cx);
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .right(px(12. + self.details_panel_width(window)))
            .top(app_menu::height() + px(if inline { 64. } else { 60. }))
            .w(px(280.))
            .p(px(8.))
            .rounded(px(16.))
            .border_1()
            .border_color(if self.state.options.light {
                self.edge()
            } else {
                rgb(0x282828)
            })
            .bg(self.surface())
            .shadow_lg()
            .text_color(if self.state.options.light {
                self.fg()
            } else {
                rgb(0xc4c4c4)
            })
            .text_size(px(13.))
            .font_weight(weight());
        if !inline {
            let size = window.viewport_size();
            let left = unscale_px(size.width) - self.details_panel_width(window) - 292.;
            if let Some(background) = self.backdrop.picker_region(
                left,
                60.,
                unscale_px(size.width),
                unscale_px(size.height),
                self.picker_tint(self.surface()),
            ) {
                card = card.child(background.rounded(px(15.)));
            }
        }
        let mut blocks = Vec::new();
        if self.detail_enabled("environment") {
            blocks.push((
                "environment",
                col().child(self.details_control(
                    DetailMenu::Checkout,
                    "monitor",
                    self.machine().to_owned(),
                    None,
                    cx,
                )),
            ));
        }
        if self.detail_enabled("openIn") {
            let preferred = self.preferred_editor();
            blocks.push((
                "openIn",
                col().child(self.details_control(
                    DetailMenu::Files,
                    preferred.icon,
                    format!("Open in {}", preferred.label),
                    None,
                    cx,
                )),
            ));
        }
        if self.detail_enabled("scripts") {
            blocks.push((
                "scripts",
                col().child(if let Some((name, _)) = self.scripts.first() {
                    self.details_control(
                        DetailMenu::Scripts,
                        local.first().map_or("play", ProjectAction::icon_name),
                        name.clone(),
                        Some(Act::Menu(Menu::ConfirmScript(0))),
                        cx,
                    )
                } else {
                    self.add_script_row(true, cx)
                }),
            ));
        }

        if repo && self.detail_enabled("branch") {
            blocks.push((
                "branch",
                col()
                    .child(self.details_control(
                        DetailMenu::Branch,
                        "git-branch",
                        self.draft_branch_label(thread),
                        None,
                        cx,
                    ))
                    .when_some(self.current_pull(), |block, p| {
                        let (glyph, color) = linked::indicator(p);
                        let url = p.url.clone();
                        let (status_icon, status_color) = match p.checks.as_str() {
                            "success" => ("circle-check", rgb(0x16a34a)),
                            "failure" => ("circle-x", rgb(0xef4444)),
                            _ => ("clock", rgb(0xd97706)),
                        };
                        let label = match p.state.as_str() {
                            "CLOSED" => "Closed",
                            "MERGED" => "Merged",
                            "UNKNOWN" => "",
                            _ if p.is_draft => "Draft",
                            _ if p.mergeable == "CONFLICTING" => "Conflicts",
                            _ if p.checks == "failure" => "Checks failed",
                            _ if p.checks == "pending" => "Checks pending",
                            _ => "Merge",
                        };
                        block.child(
                            row()
                                .id("detail-pr")
                                .relative()
                                .items_start()
                                .flex_none()
                                .when(state.keyboard.highlighted(Stop::Pull), |s| {
                                    s.child(self.detail_ring(0., false))
                                })
                                .rounded(px(8.))
                                .px(px(11.))
                                .py(px(6.))
                                .gap(px(10.))
                                .cursor_pointer()
                                .hover(move |s| s.bg(over))
                                .child(icon(glyph).mt(px(2.)).text_color(color))
                                .child(
                                    col()
                                        .flex_1()
                                        .min_w_0()
                                        .child(
                                            div()
                                                .line_height(px(18.))
                                                .line_clamp(2)
                                                .child(self.desktop_label(p.title.clone())),
                                        )
                                        .child(
                                            row()
                                                .h(px(20.))
                                                .gap(px(5.))
                                                .text_size(px(12.))
                                                .text_color(self.dim())
                                                .child(format!("#{}", p.number))
                                                .when(!p.checks.is_empty(), |s| {
                                                    s.child(
                                                        icon(status_icon)
                                                            .size(px(12.))
                                                            .text_color(status_color),
                                                    )
                                                })
                                                .child(spacer())
                                                .when(!label.is_empty(), |s| {
                                                    s.child(
                                                        div()
                                                            .rounded(px(6.))
                                                            .bg(over)
                                                            .px(px(7.))
                                                            .text_color(self.fg())
                                                            .child(label),
                                                    )
                                                }),
                                        ),
                                )
                                .on_click(cx.listener(move |this, _, w, cx| {
                                    this.detail_action(Act::OpenPull(url.clone()), w, cx)
                                })),
                        )
                    }),
            ));
        }
        if show_git && self.detail_enabled("gitActions") {
            let (icon, label) = state.git_success.as_ref().map_or_else(
                || (quick.icon(), quick.label().into()),
                |(label, _)| ("check", label.clone()),
            );
            blocks.push((
                "git",
                col().child(self.details_control(DetailMenu::Commit, icon, label, None, cx)),
            ));
        }
        if show_git && self.detail_enabled("changes") {
            let (comparison, added, removed, has_counts) = if let Some(s) = summary {
                let label = match s.base.as_deref() {
                    Some(base) if !base.is_empty() && s.ahead_of_default == Some(true) => {
                        format!("vs {base}")
                    }
                    _ => "Uncommitted".to_owned(),
                };
                (label, s.added, s.removed, true)
            } else if self.status.added > 0 || self.status.removed > 0 || self.status_loaded {
                (
                    "Uncommitted".to_owned(),
                    self.status.added,
                    self.status.removed,
                    true,
                )
            } else {
                (String::new(), 0, 0, false)
            };
            blocks.push((
                "changes",
                col().child(
                    row()
                        .id("details-changes")
                        .relative()
                        .when(state.keyboard.highlighted(Stop::Changes), |s| {
                            s.child(self.detail_ring(0., false))
                        })
                        .cursor_pointer()
                        .flex_none()
                        .h(px(32.))
                        .rounded(px(8.))
                        .px(px(11.))
                        .gap(px(6.))
                        .hover(move |s| s.bg(over))
                        .child(icon("file-diff").mr(px(4.)).text_color(self.dim()))
                        .child(self.desktop_label("Changes"))
                        .child(
                            div()
                                .font_weight(FontWeight::NORMAL)
                                .text_color(self.dim())
                                .min_w_0()
                                .truncate()
                                .child(self.desktop_label(comparison)),
                        )
                        .child(spacer())
                        .child(
                            row()
                                .flex_none()
                                .when(!has_counts, |s| s.hidden())
                                .font_family("monospace")
                                .text_size(px(12.))
                                .gap(px(8.))
                                .child(
                                    div()
                                        .text_color(if added == 0 {
                                            self.dim()
                                        } else {
                                            rgb(0x00d697)
                                        })
                                        .child(self.desktop_label(format!("+{added}"))),
                                )
                                .child(
                                    div()
                                        .text_color(if removed == 0 {
                                            self.dim()
                                        } else {
                                            rgb(0xff5353)
                                        })
                                        .child(self.desktop_label(format!("-{removed}"))),
                                ),
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.open_git_preview(cx))),
                ),
            ));
        } else if offers_git && !repo && self.status_loaded && self.detail_enabled("gitActions") {
            blocks.push((
                "git",
                col().child(
                    self.detail_item(
                        0,
                        "git-branch-plus",
                        "Initialize Git",
                        Some(Act::Work(WorkspaceAction::Init)),
                        cx,
                    )
                    .relative()
                    .when(state.keyboard.highlighted(Stop::Init), |s| {
                        s.child(self.detail_ring(0., false))
                    })
                    .h(px(32.))
                    .px(px(11.))
                    .gap(px(10.)),
                ),
            ));
        }

        if usage {
            blocks.push(("usage", self.detail_usage_rows(over, cx)));
        }
        if let Some(context) = context {
            blocks.push(("context", col().child(self.context_row(context))));
        }
        if let Some(load) = self.resource_rows() {
            blocks.push(("machineLoad", load));
        }
        if let Some(tasks) = self.agent_tasks_row(cx) {
            blocks.push(("tasks", tasks));
        }
        if let Some(automations) = self.automations_row(cx) {
            blocks.push(("automations", automations));
        }
        if let Some(links) = self.relationships_row(cx) {
            blocks.push(("relationships", links));
        }
        if let Some(servers) = self.server_rows() {
            blocks.push(("servers", servers));
        }

        let stops = self.detail_stops(&blocks);
        if blocks.is_empty() {
            card = card.child(
                row()
                    .id("details-choose")
                    .relative()
                    .when(state.keyboard.highlighted(Stop::Choose), |s| {
                        s.child(self.detail_ring(0., false))
                    })
                    .h(px(32.))
                    .px(px(11.))
                    .gap(px(10.))
                    .rounded(px(8.))
                    .cursor_pointer()
                    .hover(move |s| s.bg(over))
                    .child(icon("sliders-horizontal").text_color(self.dim()))
                    .child("Choose what to show")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.panel_state.details.visibility = Some(window.mouse_position());
                        this.panel_state.details.visibility_row = None;
                        this.panel_state.details.visibility_scroll = ScrollHandle::new();
                        this.panel_state.details.visibility_typing = None;
                        cx.notify();
                    })),
            );
        } else {
            card = card.children(self.ordered_details(blocks, state.keyboard.visible, cx));
        }
        let mut overlay = div().absolute().inset_0();
        if !inline || state.menu.is_some() {
            overlay = overlay.child(div().absolute().inset_0().occlude().on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    if this.panel_state.details.menu.take().is_none() {
                        this.panel_state.details = Default::default();
                    }
                    this.focus_composer(window, cx);
                    cx.stop_propagation();
                    cx.notify();
                }),
            ));
        }
        overlay = overlay.child(card.pb(px(10.)));
        if let Some(position) = state.visibility {
            overlay = overlay
                .child(div().absolute().inset_0().occlude().on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.panel_state.details.visibility = None;
                        this.panel_state.details.visibility_row = None;
                        this.panel_state.details.visibility_typing = None;
                        cx.stop_propagation();
                        cx.notify();
                    }),
                ))
                .child(
                    deferred(
                        anchored()
                            .position(position + point(px(0.), px(4.)))
                            .anchor(if position.x + px(240.) > window.viewport_size().width {
                                Anchor::TopRight
                            } else {
                                Anchor::TopLeft
                            })
                            .snap_to_window_with_margin(px(8.))
                            .child(self.details_visibility_menu(window, cx)),
                    )
                    .priority(4),
                );
        }
        if let Some(menu) = state.menu {
            let bounds = state.anchors[menu as usize].get();
            overlay = overlay.child(
                deferred(
                    anchored()
                        .position(point(bounds.origin.x, bounds.bottom() + px(4.)))
                        .snap_to_window_with_margin(px(8.))
                        .child(self.details_menu_view(menu, &local, window, cx)),
                )
                .priority(3),
            );
        }
        if let Some(editor) = &state.editor {
            overlay = overlay.child(self.action_dialog(editor, window, cx));
        }
        if let Some(form) = &state.publish {
            overlay = overlay.child(self.publish_dialog(form, window, cx));
        }
        let keyboard = &mut self.panel_state.details.keyboard;
        // An initial keyboard open focuses the card without highlighting
        // a control. Tab moves from the first grip to the checkout, or to
        // the next grip on a started thread. Restore only an actual visit.
        keyboard.active = keyboard.active.filter(|s| stops.contains(s));
        keyboard.stops = stops;
        if let Some(id) = self.selected
            && let Some(stop) = keyboard.active
            && keyboard.stops.contains(&stop)
        {
            self.panel_state.last_detail_focus = Some(LastFocus(id, stop));
        }
        Some(overlay)
    }
}
