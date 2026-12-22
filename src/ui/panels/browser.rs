use super::*;
use serde_json::{Value, json};
use tokio::sync::mpsc;
mod empty;
mod find;
mod floating;
mod host;
mod inspector;
mod options;
mod recording;
mod tabs;
mod toolbar;
use host::{Action, Update, Viewport};
pub(super) use tabs::Bookmark;

#[derive(Default)]
pub(super) struct Browser {
    address: Option<Entity<InputState>>,
    focus: Option<FocusHandle>,
    more_focus: Option<FocusHandle>,
    more_keyboard_focus: bool,
    find: Option<find::Find>,
    channel: Option<mpsc::Sender<Action>>,
    generation: Id,
    recording: Option<recording::Session>,
    viewport: Option<Viewport>,
    pub(super) screen: frame::Screen,
    pub(super) url: String,
    pub(super) file: Option<std::sync::Arc<HtmlRender>>,
    previous: Option<i64>,
    next: Option<i64>,
    loading: bool,
    error: Option<String>,
    profile: Option<PathBuf>,
    chosen: Option<(String, Option<PathBuf>)>,
    pub(super) muted: bool,
    pointer_down: bool,
    annotating: bool,
    annotation_start: Option<Point<Pixels>>,
    menu_cursor: Option<usize>,
    appearance_cursor: Option<usize>,
    appearance: Option<&'static str>,
    zoom: Option<u16>,
    zoom_hint: Option<Task<()>>,
    device_toolbar: Option<bool>,
    device_size: Option<(u32, u32)>,
    device_preset: Option<&'static str>,
    device_menu_open: bool,
    device_scale: Option<u32>,
    refresh: Option<Task<()>>,
    force_refresh: bool,
    floating: Option<floating::Mini>,
    detached: Option<WindowHandle<floating::PreviewWindow>>,
}

fn unsupported_address_scheme(input: &str) -> Option<String> {
    let text = input.trim();
    let (scheme, rest) = text.split_once(':')?;
    if scheme.is_empty()
        || !scheme.as_bytes()[0].is_ascii_alphabetic()
        || !scheme
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
    {
        return None;
    }
    let lower = scheme.to_ascii_lowercase();
    if matches!(lower.as_str(), "http" | "https") {
        return None;
    }
    if rest.starts_with("//")
        || matches!(
            lower.as_str(),
            "data"
                | "javascript"
                | "vbscript"
                | "blob"
                | "file"
                | "about"
                | "mailto"
                | "tel"
                | "view-source"
                | "filesystem"
                | "chrome"
                | "devtools"
                | "ftp"
                | "ftps"
                | "ws"
                | "wss"
        )
    {
        return Some(lower);
    }
    None
}

fn is_local_host_address(input: &str) -> bool {
    let text = input.trim();
    if text.is_empty() || text.contains("://") {
        return false;
    }
    let Some(host) = text.split('/').next().and_then(|s| s.split(':').next()) else {
        return false;
    };
    host.eq_ignore_ascii_case("localhost")
        || host.parse::<std::net::Ipv4Addr>().is_ok()
        || text.starts_with("[::1]")
}

pub(super) fn parse_address(input: &str) -> Option<String> {
    let text = input.trim();
    let url = if text.contains("://") {
        url::Url::parse(text).ok()?
    } else if is_local_host_address(text) {
        url::Url::parse(&format!("http://{text}")).ok()?
    } else {
        let host = text.split('/').next()?.split(':').next()?;
        if host.contains('.') {
            url::Url::parse(&format!("https://{text}")).ok()?
        } else {
            return None;
        }
    };
    (matches!(url.scheme(), "http" | "https") && url.has_host()).then(|| url.to_string())
}

impl Browser {
    fn request(&self, method: &'static str, args: Value) {
        if let Some(input) = &self.channel {
            let _ = input.try_send(Action::Request(method, args));
        }
    }
    fn nav(&self, entry: Option<i64>) {
        if let Some(id) = entry {
            self.request("Page.navigateToHistoryEntry", json!({"entryId":id}));
        }
    }
    fn reset_address(&self, window: &mut Window, cx: &mut Context<Workspace>) {
        if let Some(input) = &self.address {
            input.update(cx, |s, cx| s.set_value(self.url.clone(), window, cx));
        }
    }
    fn send_key(&self, k: &Keystroke, cx: &mut App) -> bool {
        let key = k.key.as_str();
        let mods = k.modifiers;
        let primary = mods.control || mods.platform;
        if primary && key == "v" {
            if let Some(text) = cx.read_from_clipboard().and_then(|v| v.text()) {
                self.request("Input.insertText", json!({"text":text}));
            }
            return true;
        }
        let (name, code) = match key {
            "backspace" => ("Backspace", 8),
            "tab" => ("Tab", 9),
            "enter" => ("Enter", 13),
            "escape" => ("Escape", 27),
            "space" => (" ", 32),
            "pageup" => ("PageUp", 33),
            "pagedown" => ("PageDown", 34),
            "end" => ("End", 35),
            "home" => ("Home", 36),
            "left" => ("ArrowLeft", 37),
            "up" => ("ArrowUp", 38),
            "right" => ("ArrowRight", 39),
            "down" => ("ArrowDown", 40),
            "delete" => ("Delete", 46),
            k if k.len() == 1 => (k, k.as_bytes()[0].to_ascii_uppercase() as i32),
            _ => (key, 0),
        };
        let mut args = json!({"key":name,"windowsVirtualKeyCode":code,
            "modifiers":u8::from(mods.alt)+2*u8::from(mods.control)+4*u8::from(mods.platform)+8*u8::from(mods.shift)});
        let text = match key {
            _ if primary || mods.alt => None,
            "enter" => Some("\r"),
            "space" => Some(" "),
            _ => k
                .key_char
                .as_deref()
                .or_else(|| (key.len() == 1).then_some(key)),
        };
        if let Some(text) = text {
            args["text"] = json!(text);
        }
        args["type"] = json!(if text.is_some() {
            "keyDown"
        } else {
            "rawKeyDown"
        });
        self.request("Input.dispatchKeyEvent", args.clone());
        args["type"] = json!("keyUp");
        args.as_object_mut().unwrap().remove("text");
        self.request("Input.dispatchKeyEvent", args);
        true
    }
    fn mouse(
        &mut self,
        kind: &str,
        point: Point<Pixels>,
        count: usize,
        delta: Option<Point<Pixels>>,
    ) {
        if self.annotating {
            return;
        }
        let Some(v) = self.viewport else {
            return;
        };
        let Some((x, y)) = self.screen.position(point, (v.width, v.height)) else {
            return;
        };
        let button = kind == "mousePressed" || kind == "mouseReleased";
        if button {
            self.pointer_down = kind == "mousePressed";
        }
        if (button || self.pointer_down)
            && let Some(recorder) = &self.recording
        {
            recorder.mouse(x / v.width as f32, y / v.height as f32, self.pointer_down);
        }
        let mut args = json!({"type":kind,"x":x,"y":y,"buttons":u8::from(self.pointer_down)});
        if button {
            args["button"] = json!("left");
            args["clickCount"] = json!(count);
        }
        if let Some(delta) = delta {
            args["deltaX"] = json!(-f32::from(delta.x));
            args["deltaY"] = json!(-f32::from(delta.y));
        }
        self.request("Input.dispatchMouseEvent", args);
    }
}

impl Workspace {
    pub(in crate::ui) fn preview_has_focus(&self, window: &Window, cx: &App) -> bool {
        let browser = &self.panel_state.browser;
        self.panel == Some(Panel::Browser)
            && (browser.focus.as_ref().is_some_and(|f| f.is_focused(window))
                || browser
                    .more_focus
                    .as_ref()
                    .is_some_and(|f| f.is_focused(window))
                || browser
                    .find
                    .as_ref()
                    .is_some_and(|f| f.input.read(cx).focus_handle(cx).is_focused(window))
                || browser
                    .address
                    .as_ref()
                    .is_some_and(|a| a.read(cx).focus_handle(cx).is_focused(window)))
    }

    pub(in crate::ui) fn open_content_url(
        &mut self,
        url: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if prompt_links::recognizes(url) {
            self.act(Act::OpenLink(url.to_owned()), window, cx);
            return;
        }
        if self.open_pr_link(url, window, cx) {
            return;
        }
        if url::Url::parse(url).is_ok_and(|u| matches!(u.scheme(), "http" | "https" | "mailto")) {
            if !self.open_browser_url(url, window, cx) {
                cx.open_url(url);
            }
            return;
        }
        if is_local_host_address(url) {
            let _ = self.open_browser_url(url, window, cx);
            return;
        }
        self.open_file_link(url, window, cx);
    }
    pub(in crate::ui) fn open_browser_url(
        &mut self,
        url: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.preference("link-target", "Your default browser") != "G3 Code"
            || self.selected.is_none()
            || self.inbox.is_some()
            || window.modifiers().shift
        {
            return false;
        }
        let Some(url) = parse_address(url) else {
            return false;
        };
        if self.panel != Some(Panel::Browser) {
            self.open_panel(Panel::Browser);
        }
        let t = self.current().unwrap();
        self.panel_state.set_owner((t.id, t.cwd.clone()));
        self.navigate_preview(url, window, cx);
        true
    }
    fn browser_size_and_scale(&self, window: &Window, empty: bool) -> (Viewport, f64) {
        let size = self.panel_state.browser.screen.bounds.get().size;
        let (w, h) = self.active_preview_size().unwrap_or_else(|| {
            // An empty preview has no visible web surface to measure. Electron
            // keeps the initial guest viewport until the first navigation.
            if empty {
                (1280, 800)
            } else if size.width > px(1.) && size.height > px(1.) {
                (f32::from(size.width) as u32, f32::from(size.height) as u32)
            } else {
                (
                    f32::from(px(self.panel_width(window))) as u32,
                    f32::from(window.viewport_size().height - px(118.)).max(1.) as u32,
                )
            }
        });
        let zoom = f64::from(self.active_preview_zoom()) / 100.;
        let width = ((f64::from(w) / zoom).round() as u32).clamp(64, 3840);
        let height = ((f64::from(h) / zoom).round() as u32).clamp(64, 3840);
        let max_w = 2560.0 / f64::from(width);
        let max_h = 1920.0 / f64::from(height);
        let raw_dpr = (zoom * f64::from(window.scale_factor()))
            .min(max_w)
            .min(max_h)
            .clamp(1.0, 5.0);
        let dpr = (raw_dpr * 100.0).round() / 100.0;
        (
            Viewport {
                width,
                height,
                dark: match self.active_preview_appearance() {
                    "Dark" => Some(true),
                    "Light" => Some(false),
                    _ => None,
                },
            },
            dpr,
        )
    }
    pub(super) fn navigate_preview(
        &mut self,
        url: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Only an explicit file action can supply a local document. An
        // address typed into the toolbar must always be a normal web URL.
        if !url.is_empty() && parse_address(&url).is_none() {
            return;
        }
        self.load_preview(url, None, window, cx);
    }

    fn load_preview(
        &mut self,
        url: String,
        file: Option<std::sync::Arc<HtmlRender>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if file.is_none() && self.panel_state.browser.chosen.is_none() {
            self.panel_state.browser.chosen = self.default_browser_profile();
        }
        let chosen = self.panel_state.browser.chosen.as_ref();
        let incognito = chosen.is_some_and(|(_, path)| path.is_none());
        let Some(profile) = (if file.is_some() {
            Some(PathBuf::new())
        } else {
            chosen
                .and_then(|(_, path)| path.clone())
                .or_else(|| self.browser_profile_dir())
        }) else {
            self.toast = Some("Choose a browser profile in Settings.".into());
            cx.notify();
            return;
        };
        let (size, dpr) = self.browser_size_and_scale(window, url.is_empty());
        let dpr_key = (dpr * 100.0).round() as u32;
        let tab_id = self.panel_state.browser_id;
        let browser = &mut self.panel_state.browser;
        if file.is_some()
            || browser.file.is_some()
            || browser.profile.as_ref() != Some(&profile)
            || browser.channel.as_ref().is_none_or(|c| c.is_closed())
        {
            let generation = Id::new_v4();
            browser.generation = generation;
            browser.recording = None;
            browser.profile = file.is_none().then(|| profile.clone());
            browser.file = file.clone();
            browser.previous = None;
            browser.next = None;
            browser.screen.image = None;
            browser.refresh = None;
            browser.force_refresh = false;
            let (sender, receiver) = mpsc::channel(128);
            let (updates, output) = async_channel::bounded(4);
            browser.channel = Some(sender);
            if browser.muted
                && let Some(channel) = &browser.channel
            {
                let _ = channel.try_send(Action::Mute(true));
            }
            browser.viewport = Some(size);
            browser.device_scale = Some(if file.is_some() { 100 } else { dpr_key });
            let existing = self
                .panel_state
                .background_browsers
                .values()
                .find(|b| {
                    file.is_none()
                        && !incognito
                        && b.profile.as_ref() == Some(&profile)
                        && !b.chosen.as_ref().is_some_and(|(_, path)| path.is_none())
                        && b.channel.as_ref().is_some_and(|c| !c.is_closed())
                })
                .and_then(|b| b.channel.as_ref());
            let request = host::Attach {
                viewport: size,
                device_scale: dpr,
                input: receiver,
                updates: updates.clone(),
                inspector: false,
            };
            if let Some(existing) = existing {
                if existing.try_send(Action::Attach(request)).is_err() {
                    let _ = updates.try_send(Update::Failure(
                        "Unable to add a tab to the browser profile.".into(),
                    ));
                }
            } else {
                tokio::spawn(async move {
                    if let Err(e) = host::run(profile, incognito, request, file).await {
                        let _ = updates.send(Update::Failure(e.to_string())).await;
                    }
                });
            }
            cx.spawn_in(window, async move |weak, cx| {
                while let Ok(update) = output.recv().await {
                    if !weak
                        .update_in(cx, |this, window, cx| {
                            let Some(b) = this.panel_state.browser_tab_mut(tab_id) else {
                                return false;
                            };
                            if b.generation != generation {
                                return false;
                            }
                            match update {
                                Update::Frame(pixels) => {
                                    b.screen.present(pixels, window, cx);
                                    if b.recording
                                        .as_ref()
                                        .is_some_and(|r| r.size != b.screen.size)
                                    {
                                        b.recording = None;
                                    }
                                    if let (Some(session), Some(image)) =
                                        (&b.recording, &b.screen.image)
                                    {
                                        session.refresh(image.clone());
                                    }
                                }
                                Update::History(url, prev, next) => {
                                    b.url = url;
                                    b.previous = prev;
                                    b.next = next;
                                    if !b.address.as_ref().is_some_and(|i| {
                                        i.read(cx).focus_handle(cx).is_focused(window)
                                    }) {
                                        b.reset_address(window, cx);
                                    }
                                }
                                Update::Loading(loading) => b.loading = loading,
                                Update::Found(active, total) => {
                                    if let Some(find) = &mut b.find {
                                        find.result = Some((active, total));
                                    }
                                }
                                Update::Failure(msg) => {
                                    b.recording = None;
                                    b.loading = false;
                                    b.error = Some(msg);
                                }
                            }
                            if b.floating.is_some()
                                || b.detached.is_some()
                                || this.panel == Some(Panel::Browser)
                            {
                                cx.notify();
                            }
                            true
                        })
                        .unwrap_or(false)
                    {
                        break;
                    }
                }
            })
            .detach();
        }
        if url.is_empty() {
            return;
        }
        browser.loading = true;
        browser.error = None;
        browser.url = url;
        browser.reset_address(window, cx);
        if browser.file.is_none() {
            browser.request("Page.navigate", json!({"url":browser.url}));
        }
        browser
            .focus
            .get_or_insert_with(|| cx.focus_handle())
            .focus(window, cx);
        cx.notify();
    }
    pub(super) fn browser_shortcut(
        &mut self,
        k: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let command = self.bound_command(&shortcuts::chord(k), window, cx);
        if self.preview_find_key(command, k, window, cx) {
            return true;
        }
        match command {
            Some("preview.refresh") => {
                self.reload_preview(false, window, cx);
                return true;
            }
            Some(
                "preview.zoomIn" | "preview.zoomInPlus" | "preview.zoomOut" | "preview.resetZoom",
            ) => {
                let change = match command {
                    Some("preview.resetZoom") => 0,
                    Some("preview.zoomOut") => -1,
                    _ => 1,
                };
                self.adjust_preview_zoom(change, cx);
                return true;
            }
            _ => {}
        }
        if self.panel_state.browser.device_menu_open && k.key == "escape" {
            self.panel_state.browser.device_menu_open = false;
            cx.notify();
            return true;
        }
        if self.panel_state.browser.annotating && k.key == "escape" {
            self.panel_state.browser.annotating = false;
            self.panel_state.browser.annotation_start = None;
            cx.notify();
            return true;
        }
        let browser = &self.panel_state.browser;
        let Some(focus) = &browser.focus else {
            return false;
        };
        let address = browser
            .address
            .as_ref()
            .is_some_and(|input| input.read(cx).focus_handle(cx).is_focused(window));
        let key = k.key.as_str();
        let mods = k.modifiers;
        let primary = mods.platform || mods.control;
        if command == Some("preview.focusUrl") {
            if let Some(input) = &browser.address {
                input.update(cx, |s, cx| {
                    s.focus(window, cx);
                    s.select_all(window, cx)
                });
            }
            return true;
        }
        if browser
            .more_focus
            .as_ref()
            .is_some_and(|h| h.is_focused(window))
            && !mods.modified()
            && matches!(key, "enter" | "space" | "down" | "up")
        {
            self.panel_state.browser.more_keyboard_focus = false;
            self.panel_state.browser.device_menu_open = false;
            // Arrow Up opens at Zoom, before the separate profile group.
            self.panel_state.browser.menu_cursor = Some(if key == "up" { 5 } else { 0 });
            self.panel_state.browser.appearance_cursor = None;
            self.panel_state.popup = Some(Popup::Preview);
            cx.notify();
            return true;
        }
        if !focus.is_focused(window) && !address {
            return false;
        }
        if address {
            if key == "escape" {
                browser.reset_address(window, cx);
                focus.focus(window, cx);
                return true;
            }
            if key == "enter" {
                let value = browser.address.as_ref().unwrap().read(cx).value();
                let trimmed = value.trim();
                if !trimmed.is_empty() {
                    if let Some(url) = parse_address(trimmed) {
                        self.navigate_preview(url, window, cx);
                    } else if let Some(scheme) = unsupported_address_scheme(trimmed) {
                        let message = format!(
                            "Unsupported URL scheme \"{scheme}:\". Only http:// and https:// URLs are supported."
                        );
                        self.panel_state.browser.loading = false;
                        self.panel_state.browser.error = Some(message.clone());
                        self.temporary_notice(message, cx);
                        if let Some(focus) = &self.panel_state.browser.focus {
                            focus.focus(window, cx);
                        }
                        cx.notify();
                    } else {
                        let url = self.browser_search_url(trimmed);
                        self.navigate_preview(url, window, cx);
                    }
                }
                return true;
            }
            return false;
        }
        if command.is_some() || primary && key == "q" {
            return false;
        }
        if let Some(session) = &browser.recording {
            session.navigation(key, primary, mods.alt);
        }
        if mods.alt && matches!(key, "left" | "right") {
            browser.nav(if key == "left" {
                browser.previous
            } else {
                browser.next
            });
            return true;
        }
        browser.send_key(k, cx)
    }
    pub(super) fn browser_view(
        &mut self,
        changed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let (size, dpr) =
            self.browser_size_and_scale(window, self.panel_state.browser.url.is_empty());
        let dpr_key = (dpr * 100.0).round() as u32;
        let tab = self.panel_state.browser_id;
        let b = &mut self.panel_state.browser;
        if (b.viewport != Some(size) || b.device_scale != Some(dpr_key) || b.force_refresh)
            && let Some(input) = &b.channel
        {
            let dark_changed = b.viewport.map(|v| v.dark) != Some(size.dark);
            if input
                .try_send(Action::Request(
                    "Emulation.setDeviceMetricsOverride",
                    g3_server::browser::device_metrics_params(size, dpr),
                ))
                .is_ok()
            {
                if dark_changed {
                    let _ = input.try_send(Action::Request(
                        "Emulation.setEmulatedMedia",
                        g3_server::browser::emulated_media_params(size.dark),
                    ));
                }
                let forced = std::mem::take(&mut b.force_refresh);
                let has_page = !b.url.is_empty() && b.error.is_none();
                b.viewport = Some(size);
                b.device_scale = Some(dpr_key);
                if has_page {
                    if forced && !b.loading {
                        let _ = input.try_send(Action::RefreshFrame);
                    }
                    b.refresh = Some(cx.spawn(async move |weak, cx| {
                        cx.background_executor()
                            .timer(std::time::Duration::from_millis(160))
                            .await;
                        let _ = weak.update(cx, |this, _| {
                            if let Some(tab) = this.panel_state.browser_tab(tab)
                                && tab.viewport == Some(size)
                                && tab.device_scale == Some(dpr_key)
                                && !tab.url.is_empty()
                                && tab.error.is_none()
                                && let Some(sender) = &tab.channel
                            {
                                let _ = sender.try_send(Action::RefreshFrame);
                            }
                        });
                    }));
                }
            }
        }
        let focus = b.focus.get_or_insert_with(|| cx.focus_handle()).clone();
        b.more_focus.get_or_insert_with(|| cx.focus_handle());
        let created = b.address.is_none();
        let input = b
            .address
            .get_or_insert_with(|| {
                let input = cx.new(|cx| {
                    InputState::new(window, cx)
                        .default_value(b.url.clone())
                        .placeholder("Search or enter URL")
                });
                cx.subscribe_in(
                    &input,
                    window,
                    move |this, input, event: &InputEvent, window, cx| {
                        match event {
                            InputEvent::Focus => input.update(cx, |s, cx| s.select_all(window, cx)),
                            InputEvent::Blur => {
                                if let Some(tab) = this.panel_state.browser_tab(tab) {
                                    tab.reset_address(window, cx);
                                }
                            }
                            _ => return,
                        }
                        cx.notify();
                    },
                )
                .detach();
                input
            })
            .clone();
        if changed {
            if created && (b.url.is_empty() || b.file.is_some()) {
                input.update(cx, |s, cx| s.focus(window, cx));
            } else {
                focus.focus(window, cx);
            }
        }
        // A pointer move alone does not cancel keyboard focus returned by Escape.
        if b.more_keyboard_focus {
            b.more_keyboard_focus = b.more_focus.as_ref().is_some_and(|h| h.is_focused(window));
            if b.more_keyboard_focus && self.panel_state.popup.is_none() {
                self.area_focus.keyboard_hint = Some("preview-menu");
            }
        }
        let b = &self.panel_state.browser;
        let bar = self.browser_toolbar(&input, window, cx);
        let device_size = self.active_preview_size();
        let device_bar = device_size.map(|dims| self.browser_device_toolbar(dims, cx));
        let show_device_menu = device_size.is_some() && b.device_menu_open;
        let zoom_top = if device_size.is_some() { 84. } else { 52. };
        let page = if b.error.is_some() || b.url.is_empty() {
            self.browser_start_page(cx)
                .id("browser-start")
                .track_focus(&focus)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, w, cx| {
                        if let Some(focus) = &this.panel_state.browser.focus {
                            focus.focus(w, cx);
                        }
                    }),
                )
                .into_any_element()
        } else {
            b.screen
                .render()
                .id("browser-page")
                .track_focus(&focus)
                .when(b.annotating, |s| s.cursor(CursorStyle::Crosshair))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, e: &MouseDownEvent, w, cx| {
                        focus.focus(w, cx);
                        if this.panel_state.browser.annotating {
                            this.panel_state.browser.annotation_start = Some(e.position);
                            return;
                        }
                        this.panel_state.browser.mouse(
                            "mousePressed",
                            e.position,
                            e.click_count,
                            None,
                        );
                    }),
                )
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|this, e: &MouseUpEvent, _, cx| {
                        let b = &mut this.panel_state.browser;
                        if b.annotating {
                            if let Some(from) = b.annotation_start.take()
                                && let Some(mark) = b.screen.region(from, e.position)
                            {
                                b.annotating = false;
                                this.capture_marked_panel(Some(mark), cx);
                            }
                            return;
                        }
                        this.panel_state.browser.mouse(
                            "mouseReleased",
                            e.position,
                            e.click_count,
                            None,
                        )
                    }),
                )
                .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, _| {
                    this.panel_state
                        .browser
                        .mouse("mouseMoved", e.position, 0, None)
                }))
                .on_scroll(cx.listener(|this, e: &ScrollEvent, _, cx| {
                    this.panel_state.browser.mouse(
                        "mouseWheel",
                        e.position,
                        0,
                        Some(e.delta.pixel_delta(px(30.))),
                    );
                    cx.stop_propagation();
                }))
                .into_any_element()
        };
        col()
            .relative()
            .flex_1()
            .min_h_0()
            .child(bar)
            .children(device_bar)
            .child(page)
            .when(show_device_menu, |s| {
                s.child(
                    div()
                        .id("preview-device-backdrop")
                        .absolute()
                        .inset_0()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.panel_state.browser.device_menu_open = false;
                                cx.notify();
                            }),
                        ),
                )
                .child(self.browser_device_menu(cx))
            })
            .children(self.preview_find_bar(cx))
            .when(
                b.zoom_hint.is_some() && self.panel_state.popup.is_none(),
                |s| {
                    s.child(
                        div()
                            .absolute()
                            .right(px(12.))
                            .top(px(zoom_top))
                            .rounded_full()
                            .px(px(10.))
                            .py(px(4.))
                            .bg(self.surface())
                            .border_1()
                            .border_color(self.over())
                            .text_size(px(12.))
                            .child(format!("{}%", self.active_preview_zoom())),
                    )
                },
            )
    }
    pub(super) fn profile_arrow(&self, compact: bool, cx: &Context<Self>) -> Stateful<Div> {
        let hover = self.surface();
        let open = self.panel_state.popup == Some(Popup::Profiles);
        row()
            .id("browser-inline-profiles")
            .aria_label("Open browser in a profile")
            .relative()
            .flex_none()
            .child(crate::ui::chat::picker_anchor(
                &self.panel_state.profile_bounds,
                open,
            ))
            .size(px(if compact { 28. } else { 24. }))
            .mr(px(-8.))
            .rounded(px(7.))
            .justify_center()
            .when(open, |s| s.bg(hover))
            .when_some(self.panel_state.profile_trigger.as_ref(), |s, trigger| {
                s.track_focus(trigger)
                    .focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
            })
            .hover(move |s| s.bg(hover))
            .cursor_pointer()
            .child(icon("chevron-down").size(px(14.)).text_color(self.dim()))
            .on_click(cx.listener(|this, _, w, cx| {
                this.open_profile_choices(None, w, cx);
                cx.stop_propagation();
            }))
    }

    pub(super) fn open_profile_choices(
        &mut self,
        backwards: Option<bool>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let cursor = backwards.map(|end| {
            if end {
                self.profile_choices().count() - 1
            } else {
                0
            }
        });
        self.panel_state.profile_cursor = cursor;
        self.panel_state.surface_cursor = None;
        self.panel_state
            .profile_scroll
            .scroll_to_item(cursor.unwrap_or(0));
        self.panel_state.popup = Some(Popup::Profiles);
        if let Some(focus) = &self.panel_state.focus {
            focus.focus(w, cx);
        }
        cx.notify();
    }

    pub(super) fn profile_dimensions(&self, compact: bool, cx: &App) -> (f32, f32) {
        let text = cx.text_system();
        let face = text.resolve_font(&font(
            self.preference("interface-font", "Inter Variable")
                .to_owned(),
        ));
        let size = px(if compact { 16. } else { 14. });
        let mut width = 160_f32;
        let mut height = 0_f32;
        for (name, _) in self.profile_choices() {
            let label: f32 = name
                .chars()
                .map(|ch| {
                    text.advance(face, size, ch)
                        .map_or(7., |a| unscale_px(a.width))
                })
                .sum();
            width = width.max(label.ceil() + 26.);
            height += if compact { 32. } else { 28. };
        }
        (width.min(224.), height.min(240.) + 10.)
    }

    fn profile_choices(&self) -> impl Iterator<Item = (String, Option<PathBuf>)> + use<> {
        self.available_browser_profiles()
            .into_iter()
            .map(|(_, name, path)| (name, Some(path)))
            .chain(std::iter::once(("Incognito".to_owned(), None)))
    }

    fn choose_profile(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(choice) = self.profile_choices().nth(i) {
            self.new_browser(
                Bookmark {
                    chosen: Some(choice),
                    ..Default::default()
                },
                window,
                cx,
            );
        }
    }

    pub(super) fn profile_shortcut(
        &mut self,
        key: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if key.modifiers.modified() {
            return false;
        }
        let nested = self.panel_state.popup == Some(Popup::LauncherProfiles);
        let cursor = self.panel_state.profile_cursor;
        let count = self.profile_choices().count();
        let next = match key.key.as_str() {
            "escape" if !nested => {
                self.panel_state.popup = None;
                if let Some(trigger) = &self.panel_state.profile_trigger {
                    trigger.focus(window, cx);
                }
                cx.notify();
                return true;
            }
            "left" | "right" if !nested => {
                // Horizontal keys reach the underlying launcher while the
                // vertical keys continue to choose a browser profile.
                self.panel_state.surface_cursor.get_or_insert(0);
                self.move_launcher_highlight(key.key == "left");
                // The Browser row is highlighted by the open trigger. Once
                // back on that row, dismissing the menu clears it again.
                self.panel_state.surface_cursor.take_if(|i| *i == 0);
                cx.notify();
                return true;
            }
            "left" | "escape" if nested => {
                self.panel_state.popup = Some(Popup::Launcher);
                self.panel_state.profile_cursor = None;
                cx.notify();
                return true;
            }
            "up" | "down" | "home" | "end" if nested && cursor.is_none() => {
                self.panel_state.popup = Some(Popup::Launcher);
                return false;
            }
            "enter" | "space" => {
                if let Some(i) = cursor {
                    self.choose_profile(i, window, cx);
                } else if nested {
                    self.new_browser(Default::default(), window, cx);
                }
                return true;
            }
            "home" | "right" => 0,
            "end" => count - 1,
            "down" => cursor.map_or(0, |i| (i + 1) % count),
            "up" => (cursor.unwrap_or(0) + count - 1) % count,
            _ => return false,
        };
        self.panel_state.profile_cursor = Some(next);
        self.panel_state.profile_scroll.scroll_to_item(next);
        cx.notify();
        true
    }

    pub(super) fn browser_profiles(&self, compact: bool, height: f32, cx: &Context<Self>) -> Div {
        let mut rows = col();
        let hover = self.over();
        for (i, (name, _)) in self.profile_choices().enumerate() {
            rows = rows.child(
                row()
                    .id(("preview-profile", i))
                    .h(px(if compact { 32. } else { 28. }))
                    .text_size(px(if compact { 16. } else { 14. }))
                    .flex_none()
                    .px(px(8.))
                    .rounded(px(4.))
                    .when(self.panel_state.profile_cursor == Some(i), |s| s.bg(hover))
                    .cursor_pointer()
                    .child(div().truncate().child(name))
                    .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                        if *over {
                            this.panel_state.profile_cursor = Some(i);
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |this, _, w, cx| this.choose_profile(i, w, cx))),
            );
        }
        col().child(
            rows.id("profile-options")
                .track_scroll(&self.panel_state.profile_scroll)
                .max_h(px((height - 10.).max(1.)))
                .overflow_y_scroll(),
        )
    }
}
