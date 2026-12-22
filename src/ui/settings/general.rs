use super::navigation::TypedPrefix;
use super::*;
use std::sync::LazyLock;

#[cfg(target_os = "linux")]
fn parse_t_fmt_24h(fmt: &str) -> Option<bool> {
    let mut chars = fmt.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '%' {
            continue;
        }
        while matches!(chars.peek(), Some('-' | '_' | '0' | '^' | '#' | 'E' | 'O')) {
            chars.next();
        }
        match chars.next() {
            Some('%') => continue,
            Some('H' | 'k' | 'T' | 'R') => return Some(true),
            Some('I' | 'l' | 'r' | 'p' | 'P') => return Some(false),
            _ => {}
        }
    }
    None
}

fn locale_env_24h(value: &str) -> Option<bool> {
    let tag = value.trim();
    if tag.is_empty() {
        return None;
    }
    let base = tag
        .split(['.', '@'])
        .next()
        .unwrap_or_default()
        .replace('-', "_");
    if base.eq_ignore_ascii_case("C") || base.eq_ignore_ascii_case("POSIX") {
        return Some(true);
    }
    let mut parts = base.split('_');
    let lang = parts.next().unwrap_or_default().to_ascii_lowercase();
    let region = parts.next().map(|r| r.to_ascii_uppercase());
    match region.as_deref() {
        Some("CA") => Some(lang == "fr"),
        Some(
            "US" | "AU" | "NZ" | "PH" | "IN" | "EG" | "SA" | "CO" | "PK" | "MY" | "BD" | "JM"
            | "TT" | "BZ" | "GT" | "HN" | "NI" | "SV" | "MX" | "PR" | "GU" | "VI" | "AS" | "MP",
        ) => Some(false),
        Some(r) if r.len() == 2 && r.bytes().all(|b| b.is_ascii_alphabetic()) => Some(true),
        _ => match lang.as_str() {
            "en" => Some(false),
            "" => None,
            _ => Some(true),
        },
    }
}

#[cfg(target_os = "linux")]
fn unix_nl_langinfo_24h() -> Option<bool> {
    // Query LC_TIME thread-safely without mutating the process global locale.
    unsafe {
        let loc = libc::newlocale(libc::LC_TIME_MASK, c"".as_ptr(), std::ptr::null_mut());
        if loc.is_null() {
            return None;
        }
        let ptr = libc::nl_langinfo_l(libc::T_FMT, loc);
        let result = if ptr.is_null() {
            None
        } else {
            std::ffi::CStr::from_ptr(ptr)
                .to_str()
                .ok()
                .and_then(parse_t_fmt_24h)
        };
        libc::freelocale(loc);
        result
    }
}

#[cfg(target_os = "macos")]
fn macos_24_hour_clock() -> Option<bool> {
    use std::ffi::{CStr, c_char, c_void};
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFLocaleCopyCurrent() -> *const c_void;
        fn CFStringCreateWithCString(
            alloc: *const c_void,
            c_str: *const c_char,
            encoding: u32,
        ) -> *const c_void;
        fn CFDateFormatterCreateDateFormatFromTemplate(
            alloc: *const c_void,
            tmplate: *const c_void,
            options: usize,
            locale: *const c_void,
        ) -> *const c_void;
        fn CFStringGetCString(
            string: *const c_void,
            buffer: *mut c_char,
            buffer_size: isize,
            encoding: u32,
        ) -> u8;
        fn CFRelease(cf: *const c_void);
    }
    const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
    unsafe {
        let locale = CFLocaleCopyCurrent();
        if locale.is_null() {
            return None;
        }
        let template =
            CFStringCreateWithCString(std::ptr::null(), c"j".as_ptr(), K_CF_STRING_ENCODING_UTF8);
        if template.is_null() {
            CFRelease(locale);
            return None;
        }
        let format =
            CFDateFormatterCreateDateFormatFromTemplate(std::ptr::null(), template, 0, locale);
        CFRelease(template);
        CFRelease(locale);
        if format.is_null() {
            return None;
        }
        let mut buf = [0 as c_char; 64];
        let result = if CFStringGetCString(
            format,
            buf.as_mut_ptr(),
            buf.len() as isize,
            K_CF_STRING_ENCODING_UTF8,
        ) != 0
            && let Ok(pattern) = CStr::from_ptr(buf.as_ptr()).to_str()
        {
            Some(pattern.contains('H') || pattern.contains('k'))
        } else {
            None
        };
        CFRelease(format);
        result
    }
}

static SYSTEM_24_HOUR_CLOCK: LazyLock<bool> = LazyLock::new(|| {
    #[cfg(target_os = "macos")]
    {
        if let Some(twenty_four) = ["LC_ALL", "LC_TIME"]
            .iter()
            .filter_map(|key| std::env::var(key).ok())
            .find_map(|value| locale_env_24h(&value))
        {
            return twenty_four;
        }
        if let Some(twenty_four) = macos_24_hour_clock() {
            return twenty_four;
        }
    }
    #[cfg(target_os = "linux")]
    if let Some(twenty_four) = unix_nl_langinfo_24h() {
        return twenty_four;
    }
    ["LC_ALL", "LC_TIME", "LANG"]
        .iter()
        .filter_map(|key| std::env::var(key).ok())
        .find_map(|value| locale_env_24h(&value))
        .unwrap_or(false)
});

#[derive(Default)]
pub(super) struct RowSelect {
    key: &'static str,
    typing: Option<TypedPrefix>,
    pub(super) left_item: bool,
    pub(super) align_start: bool,
}

impl RowSelect {
    // A closed Select commits the matching value as the user types. The
    // open menu keeps its own prefix and waits for Enter to commit.
    pub(super) fn typeahead(
        &mut self,
        key: &'static str,
        stroke: &Keystroke,
        labels: &[String],
        selected: usize,
    ) -> Option<usize> {
        if self.key != key {
            self.key = key;
            self.typing = None;
        }
        if !TypedPrefix::accepts(stroke, self.typing.as_ref()) {
            self.typing = None;
            return None;
        }
        // A trailing space still belongs to the prefix when there is no
        // longer matching label. Keep the selection and consume the key.
        TypedPrefix::find(&mut self.typing, stroke, labels, selected + 1).or(Some(selected))
    }
}

impl Workspace {
    pub(in crate::ui) fn uses_24_hour_clock(&self) -> bool {
        match self.preference("time-format", "System default") {
            "24-hour" => true,
            "12-hour" => false,
            _ => *SYSTEM_24_HOUR_CLOCK,
        }
    }

    pub(in crate::ui) fn project_order(&self) -> &str {
        self.preference(
            "project-order",
            if self.state.options.sort_projects_by_name {
                "Alphabetical"
            } else {
                "Last user message"
            },
        )
    }

    pub(in crate::ui) fn ordered_projects(&self) -> Vec<&Project> {
        self.projects_by(self.project_order(), true)
    }

    pub(in crate::ui) fn home_project(&self) -> Option<Id> {
        // The home link follows recent activity even when the sidebar is sorted manually.
        self.projects_by("Last user message", false)
            .into_iter()
            .find(|p| !self.project_archived(p.id))
            .map(|p| p.id)
    }

    fn projects_by(&self, order: &str, group: bool) -> Vec<&Project> {
        let mut projects: Vec<_> = self.state.projects.iter().collect();
        match order {
            "Manual" => {
                let ranks = self.device_sidebar.manual_ranks();
                projects.sort_by_key(|p| {
                    ranks
                        .get(&self.scope_key(p.id))
                        .copied()
                        .unwrap_or(usize::MAX)
                });
            }
            "Created at" => projects.reverse(),
            // Keep the order of older G3 profiles until the next explicit choice.
            "Alphabetical" => {
                projects.sort_by_cached_key(|p| self.group_label(p.id).to_lowercase())
            }
            _ => {
                let mut latest = HashMap::new();
                for t in &self.state.threads {
                    if !t.unsent
                        && t.section != Section::Archived
                        && let Some(id) = t.project
                    {
                        let key = if group { self.project_group_id(id) } else { id };
                        let time = t.latest_user_at.unwrap_or(t.updated);
                        let updated = latest.entry(key).or_insert(time);
                        *updated = (*updated).max(time);
                    }
                }
                projects.sort_by_cached_key(|p| {
                    // With no messages, T3 falls back to project activity,
                    // including pin/unpin. Break ties by title and project ID.
                    let updated = latest.get(&p.id).copied().unwrap_or_else(|| {
                        let pin = self.preference(&format!("project.pin-updated.{}", p.id), "");
                        p.updated.max(pin.parse::<i64>().unwrap_or_default())
                    });
                    (std::cmp::Reverse(updated), p.name.to_lowercase(), p.id)
                });
            }
        }
        projects
    }

    pub(super) fn reset_general(
        &self,
        key: &'static str,
        changed: bool,
        label: &'static str,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        changed.then(|| {
            let extra_focus = matches!(key, "shared-panel-width" | "composer-collapse");
            let reset_id: SharedString = format!("reset-{key}").into();
            let handle = extra_focus.then(|| self.preferences.discovery.control(&reset_id, cx));
            let keyboard = handle.is_some() && handle == self.preferences.row_focus;
            let retained = extra_focus && handle == self.preferences.nav_focus;
            self.settings_click(reset_id.clone(), cx, move |this, win, cx| {
                if extra_focus {
                    this.preferences
                        .discovery
                        .control(&format!("row-{key}").into(), cx)
                        .tab_stop(false)
                        .focus(win, cx);
                }
                this.preferences.picker = None;
                let opt = &mut this.state.options;
                opt.preferences.remove(key);
                match key {
                    "navigation" => {
                        opt.hide_navigation = false;
                        for (entry, _) in components::NAV_ITEMS {
                            opt.preferences.remove(&format!("nav.{entry}"));
                        }
                    }
                    "branch-name-instructions" => this.preferences.branch_instructions = None,
                    "browser-viewport" => this.select_viewport("Fill panel"),
                    "engine" => {
                        opt.preferences.remove("search-template");
                        this.preferences.inputs.remove("search-template");
                    }
                    "activity" => opt.hide_activity = false,
                    "skills" => opt.hide_skills = false,
                    "send" => opt.send_with_modifier = false,
                    "space" => opt.ignore_whitespace = true,
                    "diff-colors" => opt.accessible_diff = false,
                    "project-order" => opt.sort_projects_by_name = false,
                    "working" => opt.hide_working = false,
                    "quit-shortcut" => this.cancel_quit_hint(),
                    _ => {}
                }
                if sidebar::device::is_display_key(key) {
                    this.save_sidebar_preferences();
                    if key == "project-grouping" {
                        this.refresh_sidebar_grouping(cx);
                    }
                } else {
                    this.save_settings();
                }
            })
            .when_some(handle, |s, h| s.track_focus(&h).tab_index(0))
            .when(extra_focus, |s| {
                self.usage_hint(
                    s.when_else(
                        retained,
                        |s| s.shadow(self.inset_focus_ring(1.)),
                        |s| s.focus_visible(|s| s.shadow(self.inset_focus_ring(1.))),
                    ),
                    reset_id.to_string(),
                    self.tr("Reset to default"),
                    keyboard || retained,
                    cx,
                )
            })
            .size(px(18.))
            .when(
                matches!(
                    self.settings,
                    Some("General" | "Chat" | "Diffs & pull requests" | "Appearance")
                ),
                |s| s.size(px(20.)).rounded(px(3.)),
            )
            .aria_label(format!("Reset {label} to default"))
            .child(icon("undo-2").size(px(12.)).text_color(self.dim()))
        })
    }

    pub(super) fn general_switch(
        &self,
        key: &'static str,
        label: &'static str,
        detail: &'static str,
        default: bool,
        cx: &Context<Self>,
    ) -> Div {
        let opt = &self.state.options;
        let on = match key {
            "working" => !opt.hide_working,
            "skills" => !opt.hide_skills,
            "space" => opt.ignore_whitespace,
            "toasts" => opt.in_app_notifications,
            _ => self.pref_on(key, default),
        };
        if key == "notifications-only-when-needed" && self.notification_mode() == "Off" {
            return self.settings_row(label, detail, self.toggle_track(on).opacity(0.55));
        }
        let focus = if matches!(
            self.settings,
            Some("General" | "Chat" | "Diffs & pull requests" | "Appearance")
        ) {
            &self.preferences.nav_focus
        } else {
            &self.preferences.row_focus
        };
        let focused = focus
            .as_ref()
            .is_some_and(|handle| *handle == self.preferences.discovery.control(&key.into(), cx));
        let extra_focus = matches!(key, "shared-panel-width" | "composer-collapse");
        let extra_handle = extra_focus.then(|| self.preferences.discovery.control(&key.into(), cx));
        let extra_reveal = extra_handle.is_some()
            && extra_handle == self.preferences.row_focus
            && self.preferences.reveal_row_control;
        self.settings_row_with_reset(
            label,
            detail,
            self.settings_click(key, cx, move |this, win, cx| {
                if extra_focus {
                    this.preferences
                        .discovery
                        .control(&key.into(), cx)
                        .focus(win, cx);
                }
                this.apply_setting(key, if on { "false" } else { "true" }, win, cx)
            })
            .when_some(extra_handle, |s, h| s.track_focus(&h).tab_index(0))
            .when(extra_reveal, |s| {
                let bounds = div().absolute().inset_0().child(div().size_full());
                s.relative()
                    .child(self.reveal_settings_control(bounds, false))
            })
            .aria_label(label)
            .h(px(if self.preferences.phone { 22. } else { 18. }))
            .rounded_full()
            // Draw the inset outline on the opaque track, underneath the thumb.
            .child(
                self.toggle_track(on)
                    .when(focused, |s| s.shadow(self.inset_focus_ring(1.))),
            ),
            self.reset_general(
                key,
                !matches!(key, "toasts" | "notifications-only-when-needed") && on != default,
                label,
                cx,
            ),
        )
    }

    pub(super) fn general_sections_deferred(&self, viewport_height: f32, window: &Window) -> bool {
        viewport_height < 760.
            && !window.last_input_was_keyboard()
            && self.preferences.scroll.offset().y > px(-20.)
            && self.preferences.target.is_none()
            && self.preferences.selected_labels.is_none()
            && self.preferences.picker.is_none()
            && self
                .preferences
                .nav_focus
                .as_ref()
                .is_none_or(|f| f == &self.focus)
            && !self.preferences.stacked
    }

    pub(super) fn general(
        &self,
        viewport_height: f32,
        window: &Window,
        cx: &Context<Self>,
    ) -> Vec<Div> {
        let notifications = self.notification_mode();
        let nav = components::NAV_ITEMS;
        let active = nav
            .iter()
            .filter(|(name, _)| self.nav_enabled(name))
            .count();
        let order = self.project_order();
        let nav_label = self
            .localized("{1} of {2} on")
            .replace("{1}", &active.to_string())
            .replace("{2}", &nav.len().to_string());
        let deferred = self.general_sections_deferred(viewport_height, window);
        let mut sections = vec![
            self.preference_section("Notifications",vec![
                self.settings_row("Thread notifications", "System alerts when a thread finishes, fails, or needs input or approval. Applies to this device while G3 Code is open.",
                    self.choice("notifications",notifications,&["Off","Notifications only","Sound only","Notifications with sound"],224.,cx)),
                self.general_switch("notifications-only-when-needed","Only when a thread needs you","Approvals, questions and failures. Finished turns stay quiet.",false,cx),
                self.general_switch("toasts","In-app notifications","Show a toast when another thread finishes, fails, or needs input or approval while this app has focus.",false,cx)
            ], &["notifications","notifications-only-when-needed","toasts"],cx),
            self.preference_section("Sidebar",vec![
                self.settings_row_with_reset("Navigation entries","Choose which links appear in the sidebar. Settings always stays visible. Saved on this device.",
                    self.choice("navigation",&nav_label,&["Pull requests","Issues","Usage"],176.,cx), self.reset_general("navigation",active != nav.len(),"navigation entries",cx)),
                self.general_switch("project-grouping","Project grouping","Combine matching repositories across environments.",true,cx),
                self.settings_row_with_reset("Project order","Order of projects in the sidebar project picker and command palette.",
                    self.choice("project-order",order,&["Last user message","Created at","Manual"],176.,cx), self.reset_general("project-order",order!="Last user message","project order",cx)),
                self.general_switch("working","Working section","Fold working and monitoring threads into a Working section. They return to the top of the inbox when they need you. The boring sidebar in Labs has no Working section.",true,cx),
            ], &["navigation","project-grouping","project-order","working"],cx),
        ];
        if deferred && viewport_height < 640. {
            sections.push(div().flex_none().w_full().h(px(410.)));
            sections.push(div().flex_none().w_full().h(px(250.)));
            return sections;
        }
        let quit = self.quit_shortcut_mode();
        sections.push(self.preference_section("Confirmations",vec![
            self.general_switch("confirm-unpin","Unpin confirmation","Ask before unpinning a thread from the pinned section.",false,cx),
            self.general_switch("confirm-archive","Archive confirmation","Require a second click on the inline archive action before a thread is archived.",false,cx),
            self.general_switch("confirm-delete","Delete confirmation","Ask before deleting a thread and its chat history.",true,cx),
            self.general_switch("confirm-terminal","Terminal close confirmation","Ask before closing terminals and stopping their running processes.",true,cx),
            self.settings_row_with_reset("Quit shortcut","Hold mode also quits on two quick presses.",self.choice("quit-shortcut",quit,&["Direct","Hold","Double press"],160.,cx),self.reset_general("quit-shortcut",quit!=DEFAULT_QUIT_SHORTCUT,"quit shortcut behavior",cx)),
        ], &["confirm-unpin","confirm-archive","confirm-delete","confirm-terminal","quit-shortcut"],cx));
        if deferred {
            sections.push(div().flex_none().w_full().h(px(250.)));
            return sections;
        }
        let time = self.preference("time-format", "System default");
        let language = locale::name(self.preference("language", "en"));
        sections.push(self.preference_section("Display",vec![
            self.general_switch("usage-limits-show-used","Show usage consumed","Fill usage limit bars from 0% to 100% used instead of draining the remaining allowance.",false,cx),
            self.settings_row_with_reset("Language","System default follows your browser or OS language.",
                self.choice("language",language,&locale::names().collect::<Vec<_>>(),160.,cx),
                self.reset_general("language",language!="English","language",cx)),
            self.settings_row_with_reset("Time format","System default follows your browser or OS clock preference.",self.choice("time-format",time,&["System default","12-hour","24-hour"],160.,cx),self.reset_general("time-format",time!="System default","time format",cx))
        ], &["usage-limits-show-used","language","time-format"],cx));
        sections
    }

    pub(in crate::ui) fn send_requires_modifier(&self, window: &Window, cx: &App) -> bool {
        if !self.state.options.send_with_modifier {
            return false;
        }
        if !self
            .preference("send", "")
            .ends_with(" for multiline prompts")
        {
            return true;
        }
        if self.side_input_focused(window, cx) {
            self.side_prompt_multiline(cx)
        } else {
            self.queue_input().read(cx).value().contains('\n')
        }
    }

    // A reset removes its own button. The surrounding row keeps focus until Tab
    // advances to the control, even when the row is below the initial viewport.
    pub(super) fn preference_section(
        &self,
        label: &'static str,
        rows: Vec<Div>,
        keys: &[&str],
        cx: &Context<Self>,
    ) -> Div {
        let last = rows.len().saturating_sub(1);
        let rows = rows
            .into_iter()
            .zip(keys)
            .enumerate()
            .map(|(index, (row, key))| {
                self.focus_settings_row(row, key, cx)
                    .when(index == 0, |s| s.rounded_t(px(11.)))
                    .when(index == last, |s| s.rounded_b(px(11.)))
            })
            .collect();
        self.section(label, rows)
    }

    pub(super) fn chat_preferences(&self, cx: &Context<Self>) -> Vec<Div> {
        let opt = &self.state.options;
        let modifier = if cfg!(target_os = "macos") {
            "⌘"
        } else {
            "Ctrl"
        };
        let multi = format!("{modifier} + Enter for multiline prompts");
        let always = format!("{modifier} + Enter always");
        let (shortcut, alternate) = if !opt.send_with_modifier {
            ("Enter", format!("{modifier} + Enter"))
        } else if self
            .preference("send", "")
            .ends_with(" for multiline prompts")
        {
            (
                multi.as_str(),
                format!(
                    "{modifier} + Enter for single-line prompts or {modifier} + Shift + Enter for multiline prompts"
                ),
            )
        } else {
            (always.as_str(), format!("{modifier} + Shift + Enter"))
        };
        let follow = self.preference("follow-up", "Steer");
        let side = self.preference("side-chat-view", "Side panel");
        let alternate_side = if side == "Side panel" {
            "main view"
        } else {
            "side panel"
        };
        let activity = self.preference(
            "activity",
            if opt.hide_activity { "Zen" } else { "Show all" },
        );
        let reader = self.preference("reader-announcements", "Status only");
        let mut composer = vec![
            self.general_switch(
                "rich-text",
                "Rich text composer",
                "Show formatted Markdown as you type.",
                true,
                cx,
            ),
            self.general_switch(
                "composer-collapse",
                "Collapse composer on scroll",
                "Rest the composer of an existing thread into a single line when you scroll the conversation. Focus the composer or start typing to expand it again.",
                false,
                cx,
            ),
            self.settings_row_with_reset(
                "Send shortcut",
                "Choose when Enter sends a prompt or inserts a new line",
                self.choice(
                    "send",
                    shortcut,
                    &["Enter", &multi, &always],
                    if shortcut == multi {
                        if cfg!(target_os = "macos") {
                            246.
                        } else {
                            252.
                        }
                    } else {
                        160.
                    },
                    cx,
                ),
                self.reset_general("send", opt.send_with_modifier, "send shortcut", cx),
            ),
            self.general_switch(
                "resize-image-attachments",
                "Resize image attachments",
                "Scale attached images to at most 2000px on the longest edge. Turn off to keep original dimensions up to 10 MB; some providers reject oversized images in long threads. Saved on this device.",
                true,
                cx,
            ),
            self.advanced("advanced-chat", "Advanced", cx),
        ];
        if self.preferences.expanded.contains("advanced-chat") {
            composer.push(self.general_switch(
                "skills",
                "Show skills in slash menu",
                "Also include skills in the / command menu. Skills always appear when you type $.",
                true,
                cx,
            ));
        }
        vec![
            self.preference_section(
                "Composer",
                composer,
                &[
                    "rich-text",
                    "composer-collapse",
                    "send",
                    "resize-image-attachments",
                    "advanced-chat",
                    "skills",
                ],
                cx,
            ),
            self.preference_section("Follow-ups",vec![self.settings_row_with_reset("Follow-up behavior",
                format!("Queue follow-ups while the agent runs or steer the current run. Press {alternate} to do the opposite for one message."),
                self.choice("follow-up",follow,&["Queue","Steer"],160.,cx),self.reset_general("follow-up",follow!="Steer","follow-up behavior",cx))], &["follow-up"],cx),
            self.preference_section("Subagents and side chats",vec![self.settings_row_with_reset("Open subagents and side chats in",
                format!("Where a click opens a subagent, a side chat, or a thread on a linked environment. {modifier}-click or middle-click opens it in the {alternate_side} instead."),
                self.choice("side-chat-view",side,&["Side panel","Main view"],160.,cx),self.reset_general("side-chat-view",side!="Side panel","where subagents and side chats open",cx))], &["side-chat-view"],cx),
            self.preference_section("Opening threads",vec![
                self.general_switch(
                    "open-threads-at-last-user-message",
                    "Open threads at your last message",
                    "Show your last message at the top with the reply below it, instead of jumping to the end.",
                    false,
                    cx,
                ),
            ], &["open-threads-at-last-user-message"],cx),
            self.preference_section("Activity",vec![self.settings_row_with_reset("Tool calls in chat","Hide the commands, edits, and searches agents run. Hide successful keeps failures. Zen shows only final answers. Approvals, questions, and errors always show.",
                self.choice("activity",activity,&["Show all","Hide successful","Hide all","Zen"],160.,cx),self.reset_general("activity",activity!="Show all","tool calls in chat",cx))], &["activity"],cx),
            self.preference_section("Screen reader",vec![self.settings_row_with_reset("Screen reader announcements",
                "What a screen reader hears from the open thread: a turn starting, needing you, and ending. Status and messages adds what the agent writes before its last message. Everything adds each step.",
                self.choice("reader-announcements", reader, &["Status only","Status and messages","Everything"],192.,cx),
                self.reset_general("reader-announcements",reader!="Status only","screen reader announcements",cx)),
                self.general_switch("reader-title","Screen reader window title","Start the window title with the thread's status, like Needs approval, and its name, so screen readers read them first when you switch apps. Taskbars, shared screens, and time trackers see it too.",false,cx)], &["reader-announcements","reader-title"],cx)
        ]
    }

    pub(super) fn diff_preferences(&self, cx: &Context<Self>) -> Vec<Div> {
        let opt = &self.state.options;
        vec![
            self.preference_section("Diffs",vec![
                self.settings_row_with_reset("Diff layout","Show diffs stacked or side by side. The toggle in the diff toolbar changes this too.",
                    self.choice("diff-layout",self.preference("diff-layout","Stacked"),&["Stacked","Side by side"],160.,cx),self.reset_general("diff-layout",self.preference("diff-layout","Stacked")!="Stacked","diff layout",cx)),
                self.general_switch("space","Hide whitespace changes","Set whether the diff panel ignores whitespace-only edits by default.",true,cx),
                self.settings_row_with_reset("Default diff file state","Start with files expanded or collapsed when opening diffs or a pull request's Code tab.",
                    self.choice("diff-state",self.preference("diff-state","Collapsed"),&["Expanded","Collapsed"],160.,cx),self.reset_general("diff-state",self.preference("diff-state","Collapsed")!="Collapsed","default diff file state",cx)),
                self.settings_row_with_reset("Diff colors","Choose colors for additions and deletions, including change counts.",
                    self.choice("diff-colors",if opt.accessible_diff{"Blue & orange"}else{"Red & green"},&["Red & green","Blue & orange"],160.,cx),self.reset_general("diff-colors",opt.accessible_diff,"diff colors",cx))
            ], &["diff-layout","space","diff-state","diff-colors"],cx),
            self.preference_section("Pull requests",vec![
                self.general_switch("proactive-diff","Open subagents, pull requests, and changes panels proactively","Open active subagents and linked pull requests first. Otherwise, open Changes for edits to at least 3 files or 50 lines.",false,cx),
                self.general_switch("pull-request-links","Open pull requests in G3 Code","Clicking a pull request link opens it in G3 Code. Turn off to open pull request links like any other link, on your git host.",true,cx)
            ], &["proactive-diff","pull-request-links"],cx)
        ]
    }
}
