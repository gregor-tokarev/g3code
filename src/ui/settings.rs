use super::*;
mod device_theme;
mod palette;
pub(super) use device_theme::{DeviceTheme, HostTheme};
mod themes;
pub(super) use palette::THEMES;
mod appearance;
pub(super) use appearance::system_light;
pub(super) use appearance::theme_orb;
mod cli_command;
mod components;
mod dialog;
mod discovery;
mod general;
mod generators;
mod hosting;
mod keybindings;
mod monitor;
mod navigation;
pub(in crate::ui) use navigation::TypedPrefix;
mod search;
pub(super) use search::normalized;
mod system;
pub(super) use navigation::{rounded_scroll_fade, scroll_fade, settings_scrollbar};
pub(super) use system::Desktop;
mod grouping;
mod pages;
mod provider_advanced;
mod provider_form;
mod provider_models;
mod provider_runtime;
mod providers;
mod quotas;
mod reader;
mod removal;
mod rows;
mod scheduled;
mod scope;
mod snooze;
mod stage;
mod thread_defaults;
mod thread_details;
mod tracked;
pub(super) use thread_defaults::{ModelMenu, ThreadDefaults};
mod typography;
mod usage;
mod usage_prices;
mod usage_report;
mod welcome;
mod workspace;
mod worktrees;
mod writing;

const PRIVACY: &str = "https://github.com/gregor-tokarev/g3code/blob/main/docs/analytics.md";
const DEFAULT_QUIT_SHORTCUT: &str = if cfg!(target_os = "macos") {
    "Direct"
} else {
    "Hold"
};
const SETTLE_DAYS: &str = "7";
const SETTLE_DEFAULTS: [(&str, &str); 4] = [
    ("settle-merged", "true"),
    ("auto-settle", "true"),
    ("settle-days", SETTLE_DAYS),
    ("keep-pr", "false"),
];

// Existing profiles used different implicit defaults. Seed only a first launch
// or an explicit reset, leaving the old server and existing choices intact.
pub(super) fn seed_settle_defaults(prefs: &mut std::collections::BTreeMap<String, String>) {
    for (key, value) in SETTLE_DEFAULTS {
        prefs
            .entry(key.to_owned())
            .or_insert_with(|| value.to_owned());
    }
}

#[derive(Default)]
pub(super) struct SettingsState {
    cli_command: cli_command::CommandState,
    themes: themes::ThemeState,
    pub(super) selected_labels: Option<std::cell::RefCell<Vec<String>>>,
    pub(super) license_selection: Option<kit::base::TextSelectionHandle>,
    pub(super) keys: keybindings::KeyEditor,
    pub(super) open_model: Option<ModelMenu>,
    pub(super) model_return: Option<ModelMenu>,
    model_controls: std::cell::RefCell<HashMap<(thread_defaults::ModelTarget, bool), FocusHandle>>,
    trait_return: Option<thread_defaults::TraitsMenu>,
    phone: bool,
    pub(in crate::ui) stacked: bool,
    row_width: f32,
    focus_snooze: Option<usize>,
    snooze_rows: Option<snooze::Rows>,
    snooze_clock: Option<(usize, scheduled::Clock)>,
    snooze_digit: Option<(FocusHandle, u32, std::time::Instant)>,
    settle_scroll: Option<Pixels>,
    thread_traits: Option<thread_defaults::TraitsMenu>,
    this_machine: bool,
    previous_thread_default: Option<(Id, Selection)>,
    default_source: Option<&'static str>,
    worktree: Option<worktrees::Draft>,
    cleanup: worktrees::Cleanup,
    maintenance: system::Maintenance,
    pub(super) monitor: monitor::Monitor,
    gateway: system::GatewayState,
    schedule: Option<scheduled::Editor>,
    new_task: std::cell::OnceCell<FocusHandle>,
    task_menu: Option<(Id, bool)>,
    font_preview: Option<Entity<TextareaState>>,
    fonts: typography::FontState,
    title_instructions: Option<Entity<TextareaState>>,
    branch_instructions: Option<Entity<TextareaState>>,
    tall_popup_height: f32,
    picker_above: bool,
    inputs: HashMap<&'static str, Entity<InputState>>,
    discovery: discovery::Discovery,
    environment: system::EnvironmentState,
    pairing: system::PairingForm,
    browser: system::BrowserSettings,
    devices: system::DeviceSettings,
    more: bool,
    pub(super) provider: Option<String>,
    provider_setup_targeted: bool,
    models: provider_models::ModelEditor,
    runtime: provider_runtime::ProviderState,
    project_name: Option<(Id, String, Entity<InputState>)>,
    project_icon: Option<workspace::IconPicker>,
    generators: generators::Generators,
    hosting: hosting::Discovery,
    writing_areas: HashMap<&'static str, Entity<TextareaState>>,
    provider_color: Option<(String, provider_form::accent::Accent)>,
    quota: Option<quotas::Form>,
    usage: usage::UsageView,
    checked: bool,
    updating: bool,
    update_result: Option<String>,
    wizard: Option<provider_form::ProviderForm>,
    adding_provider: Option<(u64, provider_form::Identity)>,
    registry: provider_form::Registry,
    install: Option<String>,
    codex_login: Option<welcome::CodexLogin>,
    expanded: HashSet<&'static str>,
    settle_days_dirty: bool,
    machine_menu: system::MachineMenu,
    scope: Option<Id>,
    checkout_only: bool,
    grouping_target: Option<Id>,
    tracked: Option<tracked::Form>,
    tracked_trigger: Option<(Id, FocusHandle)>,
    // Preserve row identities while the menu is open, even if projects reorder.
    scope_ids: Vec<Option<Id>>,
    project_menu: scope::ProjectMenu,
    scope_navigating: bool,
    scope_scroll: ScrollHandle,
    language_scroll: ScrollHandle,
    title_height: Option<f32>,
    title_resize: Option<(Pixels, f32)>,
    compact_search: bool,
    nav_hovered: Option<SharedString>,
    nav_focus: Option<FocusHandle>,
    picker: Option<Picker>,
    navigation_item_active: bool,
    row_select: general::RowSelect,
    details_scroll: ScrollHandle,
    details_keyboard: bool,
    dialog: Option<Dialog>,
    confirmation_controls: std::cell::OnceCell<[FocusHandle; 3]>,
    row_scope: std::cell::OnceCell<[FocusHandle; 2]>,
    row_focus: Option<FocusHandle>,
    reveal_row_control: bool,
    removal: removal::Removal,
    rows: rows::Editor,
    reader: reader::Reader,
    result: usize,
    scroll: ScrollHandle,
    target: Option<SettingsTarget>,
    tabs: ScrollHandle,
}

struct SettingsTarget {
    label: String,
    focus: FocusHandle,
    started: std::time::Instant,
    centered: std::rc::Rc<std::cell::Cell<bool>>,
}

impl SettingsState {
    pub(super) fn theme_draft_fingerprint(&self) -> u64 {
        self.themes.draft_fingerprint()
    }

    fn targets(&self, label: &str) -> bool {
        self.target.as_ref().is_some_and(|t| t.label == label)
    }

    pub(super) fn select_setup_provider(&mut self, provider: String) {
        // A setup link targets the provider on this machine. Opening the
        // Providers page from the sidebar leaves the previous scope intact.
        self.this_machine = true;
        self.provider = Some(provider);
        self.provider_setup_targeted = true;
    }

    pub(super) fn model_button(&self, menu: &ModelMenu) -> Option<FocusHandle> {
        self.model_controls
            .borrow()
            .get(&(menu.target, false))
            .cloned()
    }

    pub(super) fn model_button_clipped(&self, menu: &ModelMenu) -> bool {
        if self.dialog.is_some() || menu.align_left() {
            return false;
        }
        self.trigger_clipped(menu.anchor.get())
    }

    fn trigger_clipped(&self, button: Bounds<Pixels>) -> bool {
        let viewport = self.scroll.bounds();
        // The measured child is inside the trigger's one-pixel border.
        viewport.size.height > px(0.)
            && button.size.height > px(0.)
            && (button.top() - px(1.) >= viewport.bottom()
                || button.bottom() + px(1.) <= viewport.top())
    }

    fn reveal_search_caret(&self) {
        // Keep the 18 px line visible inside the 32 px field below 8 px of padding.
        let mut offset = self.tabs.offset();
        offset.y = offset.y.max(-px(8. + (32. - 18.) / 2.));
        self.tabs.set_offset(offset);
    }

    pub(super) fn search_changed(&mut self) {
        self.result = 0;
        self.reveal_search_caret();
    }

    pub(super) fn dialog_visible(&self) -> bool {
        self.dialog.is_some() || self.usage.prices.is_some() || self.themes.modal()
    }

    pub(super) fn glass_menu_open(&self) -> bool {
        self.thread_traits.is_some()
            || self.picker.as_ref().is_some_and(|p| {
                components::blocks_settings_page(p.key)
                    && !(p.key == "scope" && self.project_menu.search.is_some())
            })
    }

    pub(super) fn input_focused(&self, window: &Window, cx: &App) -> bool {
        self.inputs
            .values()
            .any(|input| input.read(cx).focus_handle(cx).is_focused(window))
    }
    pub(super) fn start_page(&mut self, page: &str, opening: bool) {
        self.selected_labels = None;
        self.license_selection = None;
        self.fonts = Default::default();
        self.keys = Default::default();
        self.inputs.remove("key-search");
        self.project_menu = Default::default();
        if opening {
            self.tabs = ScrollHandle::new();
            self.nav_hovered = None;
            self.checkout_only = false;
        }
        self.quota = None;
        self.hosting = Default::default();
        self.expanded.remove("text-generation");
        self.row_select = Default::default();
        if page != "Chat" || opening {
            self.expanded.remove("advanced-chat");
        }
        self.models = Default::default();
        self.runtime = Default::default();
        self.gateway = Default::default();
        self.inputs.remove("filter-models");
        self.inputs.remove("power.provider-interval");
        self.default_source = None;
        self.title_resize = None;
        self.title_height = None;
        self.inputs.remove("settle-days");
        if page == "Worktrees" {
            self.inputs.remove("worktree-prefix");
            self.branch_instructions = None;
        }
        self.project_icon = None;
        self.title_instructions = None;
        self.open_model = None;
        self.model_return = None;
        self.model_controls.get_mut().clear();
        self.trait_return = None;
        self.clear_snooze_editor();
        self.settle_scroll = None;
        self.thread_traits = None;
        self.machine_menu = Default::default();
        self.environment.close_form();
        if page != "Environments" || opening {
            self.environment.reset_view();
            self.inputs.remove("machine-search");
        }
        if page != "Sharing & access" || opening {
            self.pairing = Default::default();
            self.expanded.remove("authorized-clients");
            self.expanded.remove("access-perms");
        }
        self.browser.close_menu();
        self.devices.close_menu();
        self.usage.prices = None;
        self.target = None;
        self.scroll = ScrollHandle::new();
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Dialog {
    Gateway,
    Quota,
    RemoveQuota(Id),
    ProjectIcon,
    Tracked,
    RemoveProject(Id),
    ForgetLink(Id),
    Generator,
    Scheduled,
    Rows,
    Defaults,
    Connect,
    Environment,
    Pairing,
    Mcp,
    RenameMachine,
    Provider,
    ProviderUpdate(bool),
    ProviderReset(&'static str),
    RemoveProvider,
    BrowserData(Id, bool),
    DeviceHost,
    RemoveWorktree(Id),
    Power,
}

struct Picker {
    key: &'static str,
    options: Vec<String>,
    index: usize,
    typing: Option<navigation::TypedPrefix>,
}

impl Workspace {
    pub(super) fn mcp_dialog(&self, window: &Window, cx: &Context<Self>) -> Stateful<Div> {
        self.sharing_dialog(Dialog::Mcp, window, cx)
    }

    pub(super) fn open_project_settings(
        &mut self,
        project: Option<Id>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.preferences.scope = project.map(|id| self.project_group_id(id));
        self.preferences.checkout_only = false;
        self.navigate_settings("Projects", "", window, cx);
    }

    pub(in crate::ui) fn machine(&self) -> &str {
        if let Some(name) = self
            .state
            .options
            .preferences
            .get("environment.name")
            .filter(|s| !s.trim().is_empty())
        {
            name
        } else if self.state.machine.is_empty() {
            if self.client.remote {
                "Remote"
            } else {
                "This device"
            }
        } else {
            &self.state.machine
        }
    }
    pub(super) fn notification(&mut self, id: Id, event: &str, window: &Window) {
        let Some(thread) = self.state.threads.iter().find(|t| t.id == id) else {
            return;
        };
        let active = window.is_window_active();
        if self.state.options.in_app_notifications && active && self.selected != Some(id) {
            self.toast = Some(format!("{event} · {}", thread.title));
        }
        let mode = self.preference(
            "notifications",
            if self.state.options.system_notifications {
                "Notifications only"
            } else {
                "Off"
            },
        );
        let sound = matches!(
            mode,
            "Sound only" | "Notifications with sound" | "Notifications and sound"
        );
        let notify = mode != "Off" && mode != "Sound only" && !active;
        if sound || notify {
            let body = event.to_string();
            std::thread::spawn(move || {
                if sound {
                    #[cfg(target_os = "linux")]
                    let _ = std::process::Command::new("canberra-gtk-play")
                        .args(["-i", "message-new-instant"])
                        .status()
                        .or_else(|_| {
                            std::process::Command::new("paplay")
                                .arg("/usr/share/sounds/freedesktop/stereo/message-new-instant.oga")
                                .status()
                        });
                    #[cfg(target_os = "macos")]
                    let _ = std::process::Command::new("afplay")
                        .arg("/System/Library/Sounds/Glass.aiff")
                        .status();
                }
                if !notify {
                    return;
                }
                #[cfg(target_os = "linux")]
                let mut cmd = {
                    let mut c = std::process::Command::new("notify-send");
                    c.args(["--app-name=G3 Code", "G3 Code", &body]);
                    c
                };
                #[cfg(target_os = "macos")]
                let mut cmd = {
                    let mut c = std::process::Command::new("osascript");
                    c.args([
                        "-e",
                        "on run argv",
                        "-e",
                        r#"display notification (item 1 of argv) with title "G3 Code""#,
                        "-e",
                        "end run",
                        &body,
                    ]);
                    c
                };
                #[cfg(any(target_os = "linux", target_os = "macos"))]
                let _ = cmd
                    .env_remove("G3_TOKEN")
                    .env_remove("G3_READ_TOKEN")
                    .status();
            });
        }
    }
    fn separate_fonts(&self) -> bool {
        let prefs = &self.state.options.preferences;
        // Retain independently configured faces from profiles created before this switch.
        prefs.get("separate-fonts").map_or_else(
            || {
                [
                    "prompt-font",
                    "prompt-size",
                    "terminal-font",
                    "terminal-size",
                ]
                .iter()
                .any(|key| prefs.contains_key(*key))
            },
            |value| value == "true",
        )
    }

    pub(super) fn preference<'a>(&'a self, key: &str, fallback: &'a str) -> &'a str {
        if key == "theme-name" {
            return self.theme_for_mode(self.state.options.light);
        }
        let prefs = &self.state.options.preferences;
        let lookup = |name: &str| prefs.get(name).map(String::as_str);
        if matches!(
            key,
            "prompt-font" | "prompt-size" | "terminal-font" | "terminal-size"
        ) {
            if !self.separate_fonts() {
                return match key {
                    "prompt-font" => lookup("interface-font").unwrap_or(fallback),
                    "prompt-size" => {
                        typography::scaled_prompt(lookup("interface-size").unwrap_or("16"))
                    }
                    "terminal-font" => lookup("code-font").unwrap_or(fallback),
                    _ => lookup("code-size").unwrap_or("13"),
                };
            }
            if key == "terminal-size" {
                return lookup(key).unwrap_or("12");
            }
            if key == "prompt-font" {
                return lookup(key)
                    .or_else(|| lookup("interface-font"))
                    .unwrap_or(fallback);
            }
        }
        match (key, lookup(key)) {
            ("link-target", Some("T3 Code")) => "G3 Code",
            (_, value) => value.unwrap_or(fallback),
        }
    }
    pub(super) fn quit_shortcut_mode(&self) -> &'static str {
        match self.preference("quit-shortcut", DEFAULT_QUIT_SHORTCUT) {
            "Press" | "Direct" => "Direct",
            "Hold" => "Hold",
            "Double press" => "Double press",
            _ => DEFAULT_QUIT_SHORTCUT,
        }
    }
    pub(super) fn pref_on(&self, key: &str, fallback: bool) -> bool {
        self.preference(key, if fallback { "true" } else { "false" }) == "true"
    }
    pub(super) fn nav_enabled(&self, name: &str) -> bool {
        !self.state.options.hide_navigation && self.pref_on(&format!("nav.{name}"), true)
    }
    pub(super) fn provider_enabled(&self, name: &str) -> bool {
        let default = if self.state.options.onboarded {
            !self.pref_on("agents.configured", false)
        } else {
            self.state.providers.iter().any(|p| {
                p.name == name
                    && p.installed
                    && (p.ready
                        || (welcome::PRIMARY.contains(&name)
                            && !matches!(p.driver_name(), "Codex" | "Claude")))
            })
        };
        self.pref_on(&format!("agent.{name}"), default)
    }
}
