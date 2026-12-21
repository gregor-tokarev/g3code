use super::*;
mod viewport;
use serde::{Deserialize, Serialize};
use std::{cell::OnceCell, fs, path::Path};

// The Chromium user-data directory belongs to the desktop. In particular, a remote
// server must never be able to choose a local directory for profile cleanup.
#[derive(Clone, Default, Serialize, Deserialize)]
struct Profiles {
    selected: Id,
    entries: Vec<(Id, String)>,
}

#[derive(Default)]
pub(in crate::ui::settings) struct BrowserSettings {
    profiles: OnceCell<Result<Profiles, String>>,
    names: HashMap<Id, Entity<InputState>>,
    menu: Option<MenuTarget>,
}

#[derive(Copy, Clone, PartialEq)]
enum MenuTarget {
    Add,
    Profile(Id),
}

impl BrowserSettings {
    pub(in crate::ui::settings) fn close_menu(&mut self) -> bool {
        self.menu.take().is_some()
    }

    pub(in crate::ui::settings) fn input_focused(&self, window: &Window, cx: &App) -> bool {
        self.names
            .values()
            .any(|field| field.read(cx).focus_handle(cx).is_focused(window))
    }
}

impl Profiles {
    fn read(dir: &Path) -> anyhow::Result<Self> {
        let bytes = match fs::read(dir.join("profiles.json")) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            result => result?,
        };
        let mut profiles: Self = serde_json::from_slice(&bytes)?;
        let mut seen = HashSet::new();
        profiles
            .entries
            .retain(|(id, _)| !id.is_nil() && seen.insert(*id));
        if !seen.contains(&profiles.selected) {
            profiles.selected = Id::nil();
        }
        Ok(profiles)
    }

    fn write(&self, dir: &Path) -> anyhow::Result<()> {
        fs::create_dir_all(dir)?;
        let temp = dir.join(format!(".{}.json", Id::new_v4()));
        fs::write(&temp, serde_json::to_vec_pretty(self)?)?;
        fs::rename(temp, dir.join("profiles.json"))?;
        Ok(())
    }

    fn name(&self, id: Id) -> &str {
        self.entries
            .iter()
            .find(|p| p.0 == id)
            .map_or("Default", |p| &p.1)
    }

    fn add(&mut self) {
        if self.entries.len() >= 24 {
            return;
        }
        let mut name = "New profile".to_string();
        let mut suffix = 2;
        while self.entries.iter().any(|(_, n)| n == &name) {
            name = format!("New profile {suffix}");
            suffix += 1;
        }
        self.entries.push((Id::new_v4(), name));
    }
}

fn valid_template(template: &str) -> bool {
    if !template.contains("%s") {
        return false;
    }
    let parse = |query| url::Url::parse(&template.replace("%s", query));
    matches!((parse("a"),parse("b")), (Ok(first), Ok(second))
        if matches!(first.scheme(), "http" | "https") && first.authority() == second.authority())
}

fn profile_path(dir: &Path, id: Id) -> PathBuf {
    dir.join(if id.is_nil() {
        "default".into()
    } else {
        id.to_string()
    })
}

impl Workspace {
    fn profiles_root(&self) -> Option<PathBuf> {
        self.client
            .recovery_dir
            .parent()
            .map(|p| p.join("browser-profiles"))
    }

    fn profiles(&self) -> Result<&Profiles, &str> {
        self.preferences
            .browser
            .profiles
            .get_or_init(|| {
                let root = self.profiles_root().ok_or("No local profile directory")?;
                Profiles::read(&root).map_err(|e| e.to_string())
            })
            .as_ref()
            .map_err(String::as_str)
    }

    pub(in crate::ui) fn browser_profile_dir(&self) -> Option<PathBuf> {
        Some(profile_path(
            &self.profiles_root()?,
            self.profiles().ok()?.selected,
        ))
    }

    pub(in crate::ui) fn default_browser_profile(&self) -> Option<(String, Option<PathBuf>)> {
        let profiles = self.profiles().ok()?;
        // Headless Chrome for Testing can block indefinitely on a macOS Keychain
        // prompt. Only temporary sessions may use Chromium's mock keychain.
        if profiles.selected.is_nil() && g3_server::browser::uses_chrome_for_testing() {
            return Some(("Incognito".into(), None));
        }
        Some((self.browser_profile_name(), Some(self.browser_profile_dir()?)))
    }

    pub(in crate::ui) fn available_browser_profiles(&self) -> Vec<(Id, String, PathBuf)> {
        let (Some(root), Ok(profiles)) = (self.profiles_root(), self.profiles()) else {
            return vec![];
        };
        std::iter::once((Id::nil(), "Default".to_owned()))
            .chain(profiles.entries.iter().cloned())
            .map(|(id, name)| (id, name, profile_path(&root, id)))
            .collect()
    }

    pub(in crate::ui) fn browser_profile_name(&self) -> String {
        self.profiles()
            .map_or_else(|_| "Unavailable".into(), |p| p.name(p.selected).to_owned())
    }

    pub(in crate::ui) fn browser_search_url(&self, input: &str) -> String {
        let custom = self.preference("search-template", "").trim();
        let template = match self.preference("engine", "DuckDuckGo") {
            "Google" => "https://www.google.com/search?q=%s",
            "Bing" => "https://www.bing.com/search?q=%s",
            "Brave Search" => "https://search.brave.com/search?q=%s",
            "Kagi" => "https://kagi.com/search?q=%s",
            "Ecosia" => "https://www.ecosia.org/search?q=%s",
            "Custom" if valid_template(custom) => custom,
            _ => "https://duckduckgo.com/?q=%s",
        };
        let query =
            percent_encoding::utf8_percent_encode(input.trim(), percent_encoding::NON_ALPHANUMERIC);
        template.replace("%s", &query.to_string())
    }

    fn edit_profiles(&mut self, edit: impl FnOnce(&mut Profiles)) {
        self.preferences.browser.close_menu();
        let Some(dir) = self.profiles_root() else {
            return;
        };
        let mut data = match Profiles::read(&dir) {
            Ok(data) => data,
            Err(error) => {
                self.toast = Some(format!("Could not read browser profiles: {error}"));
                return;
            }
        };
        edit(&mut data);
        match data.write(&dir) {
            Ok(()) => self.preferences.browser.profiles = OnceCell::from(Ok(data)),
            Err(error) => self.toast = Some(format!("Could not save browser profiles: {error}")),
        }
    }

    pub(in crate::ui::settings) fn profile_confirmation(
        &self,
        id: Id,
        remove: bool,
    ) -> (String, String, &'static str) {
        let name = self.profiles().map_or("profile", |p| p.name(id));
        if remove {
            (format!("Remove “{name}”?"), "This deletes the profile, its cookies, logins, and other site data. Close its browser windows first.".into(), "Remove profile")
        } else {
            (
                format!("Clear “{name}”’s cookies and cache?"),
                "You are signed out of its sites. Close its browser windows first.".into(),
                "Clear cookies and cache",
            )
        }
    }

    pub(in crate::ui::settings) fn clear_profile(
        &mut self,
        id: Id,
        remove: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(root) = self.profiles_root() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { clear_profile_data(&root, id, remove) })
                .await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(()) if remove => {
                        this.preferences.browser.names.remove(&id);
                        this.edit_profiles(|p| {
                            p.entries.retain(|(key, _)| *key != id);
                            if p.selected == id {
                                p.selected = Id::nil();
                            }
                        });
                    }
                    Ok(()) => this.toast = Some("Cookies and cache cleared".into()),
                    Err(error) => this.toast = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn profile_trigger(&self, target: MenuTarget, cx: &Context<Self>) -> Div {
        let open = self.preferences.browser.menu == Some(target);
        let click = move |this: &mut Workspace, _: &mut Window, _: &mut Context<Workspace>| {
            this.preferences.browser.menu = (!open).then_some(target);
        };
        let mut trigger = div().relative().flex_none();
        let Ok(profiles) = self.profiles() else {
            return trigger;
        };
        trigger = match target {
            MenuTarget::Add => trigger.child(
                self.settings_button("add-profile", cx, click)
                    .font_weight(FontWeight::NORMAL)
                    .when(self.preferences.phone, |s| s.h(px(32.)).text_size(px(16.)))
                    .child(icon("plus").size(px(14.)))
                    .child("Add profile"),
            ),
            MenuTarget::Profile(id) => trigger.child(
                self.settings_click(format!("profile-{id}"), cx, click)
                    .aria_label(format!("{} options", profiles.name(id)))
                    .size(px(24.))
                    .when(open, |s| s.bg(self.over()))
                    .child(icon("ellipsis-vertical").size(px(14.))),
            ),
        };
        if !open {
            return trigger;
        }
        let mut menu = col()
            .id("profile-options")
            .w(px(if target == MenuTarget::Add {
                224.
            } else {
                188.
            }))
            .p(px(4.))
            .shadow_lg()
            .border_1()
            .border_color(self.edge())
            .rounded(px(9.))
            .bg(self.dropdown_glass(self.surface()))
            .occlude()
            .on_click(|_, _, cx| cx.stop_propagation())
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.preferences.browser.close_menu();
                cx.notify();
            }));
        match target {
            MenuTarget::Add => {
                let full = profiles.entries.len() >= 24;
                menu = menu
                    .child(
                        self.settings_click("blank-profile", cx, move |this, _, _| {
                            if !full {
                                this.edit_profiles(Profiles::add);
                            }
                        })
                        .justify_start()
                        .font_weight(FontWeight::NORMAL)
                        .px(px(8.))
                        .when(full, |s| s.opacity(0.5).cursor_default())
                        .child("Blank profile"),
                    )
                    .when(full, |s| {
                        s.child(small().px(px(8.)).child("You’ve reached the profile limit"))
                    })
                    .child(
                        small()
                            .border_t_1()
                            .border_color(self.edge())
                            .mt(px(4.))
                            .p(px(8.))
                            .text_color(self.dim())
                            .child("Import from"),
                    )
                    .child(
                        div()
                            .px(px(8.))
                            .pb(px(6.))
                            .text_color(self.dim())
                            .child("Cookie import unavailable"),
                    );
            }
            MenuTarget::Profile(id) => {
                let selected = profiles.selected == id;
                menu = menu.child(
                    self.settings_click("set-default-profile", cx, move |this, _, _| {
                        if !selected {
                            this.edit_profiles(|p| p.selected = id);
                        }
                    })
                    .justify_start()
                    .font_weight(FontWeight::NORMAL)
                    .px(px(8.))
                    .when(selected, |s| s.opacity(0.5).cursor_default())
                    .child("Set as default"),
                );
                for remove in [false, true] {
                    if remove && id.is_nil() {
                        continue;
                    }
                    let label = if remove {
                        "Remove profile and data"
                    } else {
                        "Clear cookies and cache"
                    };
                    menu = menu.child(
                        self.settings_click(label, cx, move |this, _, _| {
                            this.preferences.browser.close_menu();
                            this.preferences.dialog = Some(Dialog::BrowserData(id, remove));
                        })
                        .justify_start()
                        .font_weight(FontWeight::NORMAL)
                        .px(px(8.))
                        .when(remove, |s| s.text_color(rgb(0xff6467)))
                        .child(label),
                    );
                }
            }
        }
        trigger.child(
            deferred(
                div()
                    .absolute()
                    .right_0()
                    .top(px(if target == MenuTarget::Add { 32. } else { 28. }))
                    .child(
                        anchored()
                            .anchor(Anchor::TopRight)
                            .snap_to_window_with_margin(px(8.))
                            .child(menu),
                    ),
            )
            .priority(5),
        )
    }

    pub(in crate::ui::settings) fn cancel_browser_input(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some((id, field)) = self
            .preferences
            .browser
            .names
            .iter()
            .find(|(_, field)| field.read(cx).focus_handle(cx).is_focused(window))
            .map(|(&id, field)| (id, field.clone()))
        {
            let saved = self
                .profiles()
                .map_or_else(|_| String::new(), |p| p.name(id).to_owned());
            field.update(cx, |s, cx| s.set_value(saved, window, cx));
            self.focus.focus(window, cx);
            return true;
        }
        if let Some(field) = self.preferences.inputs.get("search-template").cloned()
            && field.read(cx).focus_handle(cx).is_focused(window)
        {
            let saved = self.preference("search-template", "").to_owned();
            field.update(cx, |s, cx| s.set_value(saved, window, cx));
            self.focus.focus(window, cx);
            return true;
        }
        for key in ["browser-width", "browser-height"] {
            if let Some(field) = self.preferences.inputs.get(key).cloned()
                && field.read(cx).focus_handle(cx).is_focused(window)
            {
                if let Some((w, h)) = self.browser_viewport() {
                    let saved = if key == "browser-width" { w } else { h }.to_string();
                    field.update(cx, |s, cx| s.set_value(saved, window, cx));
                }
                self.focus.focus(window, cx);
                return true;
            }
        }
        false
    }

    fn profile_name_field(
        &mut self,
        id: Id,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        if let Some(field) = self.preferences.browser.names.get(&id) {
            return field.clone();
        }
        let input = cx.new(|cx| InputState::new(window, cx).default_value(name));
        cx.subscribe_in(
            &input,
            window,
            move |this, field, event: &InputEvent, win, cx| {
                if !matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                    return;
                }
                let next: String = field.read(cx).value().trim().chars().take(48).collect();
                if !next.is_empty() && this.profiles().is_ok_and(|p| p.name(id) != next) {
                    this.edit_profiles(|profiles| {
                        if let Some((_, current)) =
                            profiles.entries.iter_mut().find(|entry| entry.0 == id)
                        {
                            *current = next;
                        }
                    });
                }
                if let Ok(profiles) = this.profiles() {
                    let saved = profiles.name(id).to_owned();
                    if saved != field.read(cx).value().as_ref() {
                        field.update(cx, |s, cx| s.set_value(saved, win, cx));
                    }
                }
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.focus.focus(win, cx);
                }
                cx.notify();
            },
        )
        .detach();
        self.preferences.browser.names.insert(id, input.clone());
        input
    }

    fn profile_list(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let profiles = match self.profiles() {
            Ok(profiles) => profiles.clone(),
            Err(error) => {
                return self.settings_row(
                    "Browser profiles",
                    format!("Could not read profiles: {error}"),
                    div(),
                );
            }
        };
        let mut list = col()
            .rounded(px(8.))
            .border_1()
            .border_color(self.settings_line());
        let entries = std::iter::once((Id::nil(), "Default".to_owned())).chain(profiles.entries);
        for (id, name) in entries {
            let mut line = row().py(px(8.)).px(px(12.)).gap(px(8.));
            if id.is_nil() {
                line = line.child(name);
            } else {
                let field = self.profile_name_field(id, name.clone(), window, cx);
                line = line.border_t_1().border_color(self.settings_line()).child(
                    row()
                        .max_w(px(224.))
                        .h(px(28.))
                        .flex_1()
                        .min_w_0()
                        .rounded(px(8.))
                        .border_1()
                        .border_color(if field.read(cx).focus_handle(cx).is_focused(window) {
                            self.settings_accent()
                        } else {
                            self.edge()
                        })
                        .bg(self.scheme_color(
                            "surface",
                            if self.state.options.light {
                                rgb(0xffffff)
                            } else {
                                rgb(0x0f0f0f)
                            },
                        ))
                        .child(
                            Input::new(&field)
                                .aria_label(format!("Rename {name}"))
                                .appearance(false)
                                .bordered(false)
                                .w_full()
                                .h(px(26.))
                                .text_size(px(14.)),
                        ),
                );
            }
            if profiles.selected == id {
                line = line.child(
                    small()
                        .font_weight(weight())
                        .line_height(px(18.))
                        .px(px(4.))
                        .rounded(px(4.))
                        .bg(self.settings_accent())
                        .text_color(rgb(0xffffff))
                        .child("Default"),
                );
            }
            list = list.child(
                line.child(spacer())
                    .child(self.profile_trigger(MenuTarget::Profile(id), cx)),
            );
        }
        let group=col().px(self.settings_inset()).pt(px(12.)).pb(px(12.)).gap(px(8.)).child(
            (if self.preferences.stacked {col().gap(px(12.)).items_start()}else{row().gap(px(24.))}).child(self.settings_label("Browser profiles","Profiles separate cookies and logins. Incognito data is cleared when the app closes."))
               .child(self.profile_trigger(MenuTarget::Add,cx))
        ).child(list);
        self.settings_destination(group, "Browser profiles")
    }

    fn browser_input(
        &self,
        input: &Entity<InputState>,
        label: &'static str,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let focused = input.read(cx).focus_handle(cx).is_focused(window);
        row()
            .h(px(28.))
            .border_1()
            .border_color(if focused {
                self.settings_accent()
            } else {
                self.edge()
            })
            .bg(if self.state.options.light {
                self.surface()
            } else {
                self.scheme_color("surface", rgb(0x0f0f0f))
            })
            .rounded(px(8.))
            .child(
                Input::new(input)
                    .appearance(false)
                    .bordered(false)
                    .aria_label(label)
                    .w_full()
                    .h(px(26.))
                    .text_size(px(14.)),
            )
    }

    fn custom_search_input(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let key = "search-template";
        let initial = !self.preferences.inputs.contains_key(key);
        let input = self.settings_input(key, "https://example.com/search?q=%s", window, cx);
        if initial {
            cx.subscribe_in(
                &input,
                window,
                move |this, field, event: &InputEvent, win, cx| {
                    if !matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. })
                        || this.preferences.inputs.get(key) != Some(field)
                    {
                        return;
                    }
                    let value = field.read(cx).value();
                    let template: String = value.trim().chars().take(2048).collect();
                    if template != value.as_ref() {
                        field.update(cx, |s, cx| s.set_value(template.clone(), win, cx));
                    }
                    if this.preference(key, "") != template {
                        this.apply_setting(key, &template, win, cx);
                    }
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        this.focus.focus(win, cx);
                    }
                    cx.notify();
                },
            )
            .detach();
        }
        let detail = if valid_template(input.read(cx).value().trim()) {
            "Use %s where the search terms go."
        } else {
            "Use %s where the search terms go.\nEnter an http or https URL containing %s. Searches use DuckDuckGo until then."
        };
        self.settings_row(
            "Custom search URL",
            detail,
            self.browser_input(&input, "Custom search URL", window, cx)
                .w(px(256.)),
        )
    }

    pub(in crate::ui::settings) fn browser_preferences(
        &mut self,
        width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Div> {
        let list = self.profile_list(window, cx);
        let target = self.preference("link-target", "Your default browser");
        let engine = self.preference("engine", "DuckDuckGo");
        let mut browsing = vec![list,
            self.settings_row_with_reset("Open links in","Where links in the chat and terminal open. Hold ⌘ or Ctrl while clicking a link to open it in your default browser either way.",
                self.choice("link-target",target,&["Your default browser","G3 Code"],190.,cx),
                self.reset_general("link-target",target!="Your default browser","link target",cx)),
            self.general_switch("auto-show-preview","Auto-show floating preview","Show the floating preview when an agent opens a browser or device unless the agent says otherwise, and when you close the right panel.",true,cx),
            self.settings_row_with_reset("Search engine","What the address bar searches when you type something that isn't a URL.",
                self.choice("engine",engine,&["DuckDuckGo","Google","Bing","Brave Search","Kagi","Ecosia","Custom"],160.,cx),
                self.reset_general("engine",engine!="DuckDuckGo"||!self.preference("search-template","").is_empty(),"search engine",cx)),
        ];
        if engine == "Custom" {
            browsing.push(self.custom_search_input(window, cx));
        }
        browsing.push(self.advanced("browser-advanced", "Advanced", cx));
        if self.preferences.expanded.contains("browser-advanced") {
            browsing.extend(self.browser_advanced(width, window, cx));
        }
        let rate = self.preference("recording-rate", "30 fps");
        vec![self.scope_row(false,cx),
            self.section("Agent access",vec![self.unavailable("Agent browser access","Allow agents to use the shared browser. Projects can override it.")]),
            self.section("Browsing",browsing),
            self.section("Recordings",vec![
                self.settings_row_with_reset("Browser recording frame rate","Maximum recording rate. 30 fps saves CPU and storage; 60 fps is smoother.",
                    self.choice("recording-rate", rate, &["30 fps", "60 fps"], 160., cx), self.reset_general("recording-rate",rate != "30 fps","browser recording frame rate",cx)),
                self.toggle("recording-navigation","Show key presses in recordings","Show navigation keys and shortcuts in new recordings. Typed text is excluded.", self.pref_on("recording-navigation",false),cx),
                self.toggle("recording-mouse","Show mouse presses in recordings","Highlight mouse presses and held buttons in new recordings.", self.pref_on("recording-mouse",false),cx),
            ]),
        ]
    }
}

fn clear_profile_data(root: &Path, id: Id, remove: bool) -> anyhow::Result<()> {
    let data = Profiles::read(root)?;
    anyhow::ensure!(
        (id.is_nil() && !remove) || data.entries.iter().any(|p| p.0 == id),
        "Unknown browser profile"
    );
    let dir = profile_path(root, id);
    anyhow::ensure!(
        !root.is_symlink() && !dir.is_symlink(),
        "Browser profile paths cannot be links"
    );
    if !dir.try_exists()? {
        return Ok(());
    }
    anyhow::ensure!(
        matches!(dir.join("SingletonLock").symlink_metadata(), Err(e) if e.kind()==std::io::ErrorKind::NotFound),
        "Close this profile’s browser windows first."
    );
    if remove {
        fs::remove_dir_all(dir)?;
        return Ok(());
    }
    let default = dir.join("Default");
    anyhow::ensure!(
        !default.is_symlink() && !default.join("Network").is_symlink(),
        "Browser profile paths cannot be links"
    );
    for name in [
        "Cookies",
        "Cookies-journal",
        "Network/Cookies",
        "Network/Cookies-journal",
        "Cache",
        "Code Cache",
        "GPUCache",
    ] {
        let path = default.join(name);
        match path.symlink_metadata() {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
            Ok(meta) if meta.is_dir() => fs::remove_dir_all(path)?,
            Ok(_) => fs::remove_file(path)?,
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}
