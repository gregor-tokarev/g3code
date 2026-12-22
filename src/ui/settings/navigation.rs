use super::*;
use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode, ScrollbarTrackStyle};
use std::time::{Duration, Instant};

// Compact navigation shows a divider before Maintenance without a group label.
fn section_group(page: &str, compact: bool) -> Option<&'static str> {
    match page {
        "Providers" => Some("Agents"),
        "Projects" => Some("Code"),
        "Environments" => Some("Connections"),
        "Maintenance" if compact => Some(""),
        _ => None,
    }
}

pub(in crate::ui) struct TypedPrefix {
    text: String,
    start: usize,
    time: Instant,
}

impl TypedPrefix {
    pub(in crate::ui) fn accepts(stroke: &Keystroke, pending: Option<&Self>) -> bool {
        let m = stroke.modifiers;
        !m.control
            && !m.platform
            && !m.alt
            && (stroke.key.chars().count() == 1
                || stroke.key == "space"
                    && pending.is_some_and(|q| q.time.elapsed() < Duration::from_millis(750)))
    }

    // Keep the original starting row while refining a prefix. Repeating
    // an initial cycles unless it can be part of a doubled first letter.
    pub(in crate::ui) fn find(
        pending: &mut Option<Self>,
        stroke: &Keystroke,
        labels: &[String],
        start: usize,
    ) -> Option<usize> {
        let now = Instant::now();
        let mut query = pending
            .take()
            .filter(|q| now.duration_since(q.time) < Duration::from_millis(750))
            .unwrap_or_else(|| TypedPrefix {
                text: String::new(),
                start,
                time: now,
            });
        let letter = if stroke.key == "space" {
            " "
        } else {
            stroke.key_char.as_deref().unwrap_or(&stroke.key)
        }
        .to_lowercase();
        if query.text == letter
            && labels.iter().all(|s| {
                let mut chars = s.chars();
                chars.next().is_none_or(|first| Some(first) != chars.next())
            })
        {
            query.text.clear();
            query.start = start;
        }
        query.text.push_str(&letter);
        query.time = now;
        let hit = (query.start..query.start + labels.len())
            .map(|i| i % labels.len())
            .find(|&i| labels[i].starts_with(&query.text));
        if hit.is_some() || letter == " " {
            *pending = Some(query);
        }
        hit
    }
}

pub(in crate::ui) fn settings_scrollbar(handle: &ScrollHandle) -> Scrollbar {
    settings_scrollbar_for_scheme(handle, false)
}

fn settings_scrollbar_for_scheme(handle: &ScrollHandle, light: bool) -> Scrollbar {
    let track = |track: ScrollbarTrackStyle| {
        track
            .width(px(6.))
            .bg(transparent_black())
            .border_color(transparent_black())
    };
    Scrollbar::vertical(handle)
        .mode(ScrollbarMode::Always)
        .styles(move |styles| {
            styles
                .track(track)
                .track_hover(track)
                .track_active(track)
                .thumb(move |s| {
                    s.width(px(6.))
                        .inset(px(0.))
                        .radius(px(4.))
                        .bg(rgba(if light { 0x71717a40 } else { 0xa1a1a192 }))
                })
                .thumb_hover(|s| {
                    s.width(px(6.))
                        .inset(px(0.))
                        .radius(px(4.))
                        .bg(rgba(0x888888cc))
                })
                .thumb_active(|s| {
                    s.width(px(6.))
                        .inset(px(0.))
                        .radius(px(4.))
                        .bg(rgb(0x888888))
                })
        })
}

pub(in crate::ui) fn scroll_fade(panel_scroll: ScrollHandle, fade: Rgba) -> impl IntoElement {
    rounded_scroll_fade(panel_scroll, fade, px(0.))
}

pub(in crate::ui) fn rounded_scroll_fade(
    panel_scroll: ScrollHandle,
    fade: Rgba,
    top_radius: Pixels,
) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |_, _, window, _| {
            let bounds = panel_scroll.bounds();
            let offset = panel_scroll.offset().y;
            let max = panel_scroll.max_offset().y;
            for (top, hidden) in [(true, -offset), (false, max + offset)] {
                let height = hidden.min(px(24.)).min(bounds.size.height / 2.);
                if height <= px(0.) {
                    continue;
                }
                let y = if top {
                    bounds.top()
                } else {
                    bounds.bottom() - height
                };
                let quad = fill(
                    Bounds::new(point(bounds.left(), y), size(bounds.size.width, height)),
                    linear_gradient(
                        if top { 180. } else { 0. },
                        linear_color_stop(fade, 0.),
                        linear_color_stop(fade.opacity(0.), 1.),
                    ),
                );
                if top && top_radius > px(0.) {
                    let radius = top_radius.min(height);
                    window.paint_quad(quad.corner_radii(Corners {
                        top_left: radius,
                        top_right: radius,
                        ..Default::default()
                    }));
                } else {
                    window.paint_quad(quad);
                }
            }
        },
    )
    .absolute()
    .inset_0()
}

// The settings page fades only at the top. Draw under the scrollbar and
// above the scrolling content, leaving controls inside the fade interactive.
fn settings_top_fade(bg: Rgba) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            // Sample the desktop's 25 px topbar mask at its gradient stops.
            let stops = [
                (0., 1.),
                (2.5, 0.90),
                (6., 0.70),
                (10.5, 0.42),
                (15.5, 0.18),
                (20.5, 0.04),
                (25., 0.),
            ];
            for &[(y, alpha), (next, end)] in stops.array_windows::<2>() {
                window.paint_quad(fill(
                    Bounds::new(
                        point(bounds.left(), bounds.top() + px(y)),
                        size(bounds.size.width, px(next - y)),
                    ),
                    linear_gradient(
                        180.,
                        linear_color_stop(bg.opacity(alpha), 0.),
                        linear_color_stop(bg.opacity(end), 1.),
                    ),
                ));
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .right_0()
    .h(px(25.))
}

impl Workspace {
    /// Chromium reserves two 24 px scroll margins inside the dialog viewport.
    pub(in crate::ui) fn dialog_scroll_key(handle: &ScrollHandle, key: &str, shift: bool) -> bool {
        Self::scroll_key(handle, key, shift, px(48.))
    }

    fn scroll_key(handle: &ScrollHandle, key: &str, shift: bool, margins: Pixels) -> bool {
        let y = handle.offset().y;
        let limit = handle.max_offset().y;
        let page = ((handle.bounds().size.height - margins) * 0.875)
            .max(px(1.))
            .round();
        let offset = match key {
            "up" => y + px(40.),
            "down" => y - px(40.),
            "home" => px(0.),
            "end" => -limit,
            "pageup" => y + page,
            "pagedown" => y - page,
            "space" => {
                if shift {
                    y + page
                } else {
                    y - page
                }
            }
            "enter" => return true,
            _ => return false,
        };
        handle.set_offset(point(handle.offset().x, offset.clamp(-limit, px(0.))));
        true
    }

    // Like a row with tabindex=-1, the label and the gap before its control
    // take pointer focus. Tab then starts with the controls inside that row.
    pub(super) fn focus_settings_row(&self, row: Div, key: &str, cx: &Context<Self>) -> Div {
        let handle = self
            .preferences
            .discovery
            .control(&format!("row-{key}").into(), cx)
            .tab_stop(false);
        row.track_focus(&handle)
            .tab_index(0)
            .tab_stop(false)
            .when(self.preferences.nav_focus.as_ref() == Some(&handle), |s| {
                // The outline follows the row even at a rounded card edge.
                s.relative().child(
                    div()
                        .absolute()
                        .inset(px(1.))
                        .rounded(px(4.))
                        .border_2()
                        .border_color(self.settings_accent().opacity(0.5)),
                )
            })
            .on_key_down(cx.listener(move |this, e: &KeyDownEvent, w, cx| {
                let key = e.keystroke.key.as_str();
                let mods = e.keystroke.modifiers;
                if mods.control
                    || mods.platform
                    || mods.alt
                    || !matches!(
                        key,
                        "up" | "down" | "home" | "end" | "pageup" | "pagedown" | "space"
                    )
                    || this.menu.is_some()
                    || this.preferences.dialog_visible()
                    || this.preferences.picker.is_some()
                    || this.preferences.thread_traits.is_some()
                    || this.preferences.default_source.is_some()
                    || this.preferences.input_focused(w, cx)
                {
                    return;
                }
                // Child controls handle arrows first and keep Space for activation.
                if key == "space" && !handle.is_focused(w) {
                    return;
                }
                if Self::scroll_key(&this.preferences.scroll, key, mods.shift, px(0.)) {
                    w.prevent_default();
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
    }

    pub(in crate::ui) fn dialog_panel(
        &self,
        panel: Stateful<Div>,
        handle: &ScrollHandle,
        focused: bool,
        compact: bool,
    ) -> Div {
        col()
            .relative()
            .min_h_0()
            .child(panel)
            .when(!focused, |s| {
                s.child(scroll_fade(handle.clone(), self.bg()))
            })
            .when(focused, |s| {
                s.child(
                    div()
                        .absolute()
                        .inset(px(1.))
                        .when(!compact, |s| s.rounded(px(16.)))
                        .border_2()
                        .border_color(self.settings_accent()),
                )
            })
            .child(
                settings_scrollbar_for_scheme(handle, self.state.options.light)
                    .mode(ScrollbarMode::Hover)
                    .styles(|s| {
                        s.thumb(|t| t.min_length(px(16.)))
                            .thumb_hover(|t| t.min_length(px(16.)))
                            .thumb_active(|t| t.min_length(px(16.)))
                    }),
            )
    }

    pub(super) fn row_settings(&self) -> bool {
        matches!(
            self.settings,
            Some(
                "General"
                    | "Chat"
                    | "Diffs & pull requests"
                    | "About"
                    | "Open source licenses"
                    | "Labs"
                    | "Appearance"
                    | "Threads"
                    | "Browser"
                    | "Worktrees"
                    | "Environments"
                    | "Sharing & access"
            )
        )
    }

    fn cycle_preference_controls(
        &self,
        [scope, end]: &[FocusHandle; 2],
        reverse: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let narrow = unscale_px(window.viewport_size().width) < 768.;
        if narrow && self.preferences.compact_search {
            let overlay_scope = self
                .preferences
                .discovery
                .control(&"compact-search-scope".into(), cx)
                .tab_stop(false);
            let overlay_end = self
                .preferences
                .discovery
                .control(&"compact-search-end".into(), cx)
                .tab_stop(false);
            let first = self
                .preferences
                .discovery
                .control(&"close-compact-search".into(), cx);
            if reverse {
                if !overlay_scope.contains_focused(window, cx) || first.is_focused(window) {
                    overlay_end.focus(window, cx);
                }
                window.focus_prev(cx);
            } else if overlay_scope.contains_focused(window, cx) {
                window.focus_next(cx);
            }
            if !overlay_scope.contains_focused(window, cx) {
                first.focus(window, cx);
            }
            if self
                .settings_search
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
            {
                self.preferences.tabs.set_offset(Point::default());
            }
            return;
        }
        let compact = narrow && !self.preferences.compact_search;
        let first = if compact {
            self.preferences
                .discovery
                .control(&"find-settings".into(), cx)
        } else {
            self.settings_search.read(cx).focus_handle(cx)
        };
        if reverse {
            if !scope.contains_focused(window, cx) || first.is_focused(window) {
                end.focus(window, cx);
            }
            window.focus_prev(cx);
        } else if scope.contains_focused(window, cx) {
            window.focus_next(cx);
        }
        if !scope.contains_focused(window, cx) {
            first.focus(window, cx);
        }
        if first.is_focused(window) {
            self.preferences.tabs.set_offset(Point::default());
        }
    }

    fn clear_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings_search
            .update(cx, |q, cx| q.set_value("", window, cx));
        self.preferences.result = 0;
    }

    fn section_focus(&self, page: &str, cx: &App) -> FocusHandle {
        self.preferences
            .discovery
            .control(&format!("settings-{page}").into(), cx)
    }

    pub(super) fn scroll_section_tab(&self, page: &str, window: &Window) {
        let active_page = match page {
            "Open source licenses" => "About",
            "Diagnostics" => "Maintenance",
            name => name,
        };
        let tabs = self.settings_matches("");
        if let Some(i) = tabs.iter().position(|(_, name, _)| *name == active_page) {
            let compact =
                unscale_px(window.viewport_size().width) < 768. && !self.preferences.compact_search;
            let groups = tabs[..=i]
                .iter()
                .filter(|(_, name, _)| section_group(name, compact).is_some())
                .count();
            self.preferences.tabs.scroll_to_item(1 + i + groups);
        }
    }

    fn focus_section(&self, page: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.section_focus(page, cx).focus(window, cx);
        self.scroll_section_tab(page, window);
    }

    pub(in crate::ui) fn navigate_settings(
        &mut self,
        page: &'static str,
        label: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.preferences.picker = None;
        self.preferences.dialog = None;
        // A setup link targets a particular instance. Ordinary navigation
        // drops that target. Within an untargeted Providers page, search
        // keeps the instance the user selected in the list.
        let targeted = std::mem::take(&mut self.preferences.provider_setup_targeted);
        if page == "Providers" && (self.settings != Some(page) || targeted) {
            self.preferences.provider = None;
        }
        if label == "Repositories" && self.preferences.scope.is_none() {
            self.preferences.scope = self.current().and_then(|thread| thread.project);
        }
        if matches!(
            label,
            "Snooze options"
                | "Fallback model"
                | "Resume after usage limits"
                | "Snooze until limits reset"
                | "Add project starts in"
                | "Add project"
                | "Import projects and their threads"
                | "Clone into host folders"
        ) {
            self.preferences.scope = None;
        }
        let search_jump = !self.settings_search.read(cx).value().trim().is_empty();
        self.preferences.compact_search = false;
        self.clear_search(window, cx);
        self.act(Act::Settings(page), window, cx);
        if search_jump {
            self.scroll_section_tab(page, window);
        }
        // Routing isn't available here. As on a single-machine desktop,
        // the sharing search result opens the Environments overview.
        if label.is_empty() || (label == page && !search_jump) || label == "Pull request sharing" {
            return;
        }
        if matches!(label, "Prompt font" | "Terminal font") && !self.separate_fonts() {
            self.apply_setting("separate-fonts", "true", window, cx);
        }
        let label = match label {
            "Color scheme" | "Themes" if page == "Appearance" => "Colors & themes",
            "Default model" => "Model",
            "Default browser profile" => "Browser profiles",
            "Environment icon" => "This machine",
            // The desktop expands Advanced for this search, but anchors
            // navigation to Interface. The next Tab goes to Contrast.
            "Environment identification" => {
                self.preferences.expanded.insert("advanced-layout");
                "Interface"
            }
            "Source control" => "Version Control",
            "Git fetch interval" => {
                self.preferences.dialog = Some(Dialog::Power);
                return;
            }
            "Code font" if !self.separate_fonts() => "Monospace font",
            "Worktree cleanup" => "Cleanup",
            "Keep worktrees with local changes" => {
                // The desktop opens Advanced and starts keyboard navigation
                // at the Cleanup heading, above the entire group of switches.
                self.preferences.expanded.insert("more-cleanup");
                self.preferences.scope = None;
                "Cleanup"
            }
            "Delete settled worktrees" | "Delete unchanged worktrees" => {
                self.preferences.expanded.insert("more-cleanup");
                self.preferences.scope = None;
                label
            }
            "Delete worktrees with deleted threads"
            | "Delete merged worktrees"
            | "Delete inactive worktrees" => {
                self.preferences.scope = None;
                label
            }
            "Branch naming instructions"
                if self.thread_preference("branch-naming", "Static prefix")
                    != "Custom instructions" =>
            {
                "Worktree branch naming"
            }
            "Submodules" => {
                self.preferences.expanded.insert("more-worktree");
                "Submodules"
            }
            "GitHub" | "GitHub accounts and token" => {
                self.preferences.expanded.insert("hosting.github");
                "GitHub"
            }
            "Branch prefix"
                if self.thread_preference("branch-naming", "Static prefix") != "Static prefix" =>
            {
                "Worktree branch naming"
            }
            "Days of inactivity before auto-settle" | "Keep threads with a PR"
                if self.thread_preference("auto-settle", "false") != "true" =>
            {
                "Auto-settle inactive threads"
            }
            other => other,
        };
        if page == "Keybindings" {
            self.open_binding_result(label, window, cx);
        }
        self.preferences.target = Some(SettingsTarget {
            label: label.to_owned(),
            focus: cx.focus_handle().tab_stop(false),
            started: std::time::Instant::now(),
            centered: Default::default(),
        });
        if self.needs_overview_scope() {
            self.focus_section(page, window, cx);
            return;
        }
        // Start near the destination so a row deep inside a long page is laid out.
        // The row itself centers once its actual height and viewport are known.
        let target = match label {
            "Load balancing" => {
                self.preferences.expanded.insert("load-balancing");
                2
            }
            "Unpin confirmation"
            | "Archive confirmation"
            | "Delete confirmation"
            | "Terminal close confirmation"
            | "Quit shortcut" => 2,
            "Project grouping" | "Project order" | "Working section" | "Navigation entries" => 1,
            "Show usage consumed"
            | "Language"
            | "Time format"
            | "Open threads at your last message" => 3,
            "Tool calls in chat" | "Zen mode" => 4,
            "Show skills in slash menu" => {
                self.preferences.expanded.insert("advanced-chat");
                0
            }
            "Screen reader announcements" | "Screen reader window title" => 5,
            "Interface"
            | "Interface scale"
            | "Contrast"
            | "Glass opacity"
            | "Chat width"
            | "HTML preview width"
            | "Render math"
            | "Thread details"
            | "Sidebar thread rows"
            | "Effort display" => 1,
            "Panel animations" | "Composer context" => {
                self.preferences.expanded.insert("advanced-layout");
                1
            }
            "Separate fonts" | "Font smoothing" => {
                self.preferences.expanded.insert("advanced-fonts");
                2
            }
            "Cleanup"
            | "Delete worktrees with deleted threads"
            | "Delete merged worktrees"
            | "Delete inactive worktrees"
            | "Delete settled worktrees"
            | "Delete unchanged worktrees" => 3,
            "Source control writer model" | "Follow pull request templates" => {
                self.preferences.expanded.insert("source-advanced");
                4
            }
            "Commit and pull request writing"
            | "Review guides (beta)"
            | "Review guide model"
            | "Review guide instructions" => 4,
            "Response streaming" | "Thread title instructions" => {
                self.preferences.expanded.insert("text-generation");
                6
            }
            "Text generation model" => 6,
            "Usage providers" => 2,
            "Text generators" => 3,
            "Health check interval" | "Compact idle threads" => 4,
            "Default browser viewport" | "Default browser zoom" | "Default browser appearance" => {
                self.preferences.expanded.insert("browser-advanced");
                2
            }
            "Snooze options" => 3,
            "Resume after usage limits" | "Snooze until limits reset" => 4,
            "Auto-settle inactive threads"
            | "Auto-settle merged threads"
            | "Keep threads with a PR"
            | "Days of inactivity before auto-settle" => 5,
            "Word wrap" | "Interface font" | "Monospace font" | "Code font" | "Prompt font"
            | "Terminal font"
                if page == "Appearance" =>
            {
                2
            }
            _ => 0,
        };
        if target > 0 {
            self.preferences.scroll.scroll_to_item(target);
        }
    }

    fn picker_labels(&self, stroke: &Keystroke) -> Option<Vec<String>> {
        let picker = self.preferences.picker.as_ref()?;
        let key = picker.key;
        if !(components::blocks_settings_page(key) || key == "thread-details")
            || key == "scope" && self.preferences.project_menu.search.is_some()
            || !TypedPrefix::accepts(stroke, picker.typing.as_ref())
        {
            return None;
        }
        Some(
            picker
                .options
                .iter()
                .enumerate()
                .map(|(i, value)| {
                    let label = match key {
                        "scope" => self
                            .preferences
                            .scope_ids
                            .get(i)
                            .copied()
                            .flatten()
                            .map_or_else(
                                || value.clone(),
                                |key| {
                                    self.preferences
                                        .project_menu
                                        .projects
                                        .get(&key)
                                        .filter(|p| p.host.is_none())
                                        .map_or_else(
                                            || value.clone(),
                                            |p| {
                                                format!(
                                                    "{}{value}",
                                                    self.project_badge_text(p.id, value)
                                                )
                                            },
                                        )
                                },
                            ),
                        "thread-details" => match thread_details::ITEMS.get(i) {
                            Some((_, label, _)) => label.to_string(),
                            None if self.details_customized() => "Reset to default".into(),
                            None => String::new(),
                        },
                        "diff-layout" if value == "Side by side" => self.choice_label(key, "Split"),
                        _ => self.choice_label(key, value),
                    };
                    label.to_lowercase()
                })
                .collect(),
        )
    }

    pub(in crate::ui) fn settings_key(
        &mut self,
        stroke: &Keystroke,
        primary: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let key = stroke.key.as_str();
        let shift = stroke.modifiers.shift;
        if self.preferences.dialog == Some(Dialog::Pairing) && !primary {
            return self.pairing_key(key, shift, window, cx);
        }
        if matches!(
            self.preferences.dialog,
            Some(Dialog::Defaults | Dialog::RemoveProvider)
        ) && let Some([trigger, cancel, confirm]) = self.preferences.confirmation_controls.get()
        {
            match key {
                "tab" => {
                    if cancel.is_focused(window) {
                        confirm.focus(window, cx);
                    } else {
                        cancel.focus(window, cx);
                    }
                }
                "escape" => {
                    self.preferences.dialog = None;
                    trigger.focus(window, cx);
                }
                _ => return false,
            }
            cx.notify();
            return true;
        }
        if self.preferences.dialog.is_none() && self.labs_warning_pending() {
            let back = self
                .preferences
                .discovery
                .control(&"labs-go-back".into(), cx);
            let accept = self
                .preferences
                .discovery
                .control(&"labs-accept".into(), cx);
            match key {
                "tab" if !primary && !stroke.modifiers.alt => {
                    if back.is_focused(window) {
                        accept.focus(window, cx);
                    } else {
                        back.focus(window, cx);
                    }
                }
                "escape" => {
                    self.act(Act::Settings("General"), window, cx);
                }
                _ => return false,
            }
            cx.notify();
            return true;
        }
        if self.theme_key(stroke, window, cx) {
            return true;
        }
        if !self.theme_editor_open()
            && self.preferences.dialog.is_none()
            && self.preferences.picker.is_none()
            && self.recording.is_none()
            && self.bound_command(&shortcuts::chord(stroke), window, cx) == Some("theme.editor")
        {
            self.new_theme(window, cx);
            return true;
        }
        if self.settings == Some("About")
            && !primary
            && !stroke.modifiers.alt
            && self.about_popup_key(key, shift, window, cx)
        {
            return true;
        }
        if primary
            && (self.focus.is_focused(window)
                || self.settings == Some("Open source licenses")
                    && !self.preferences.input_focused(window, cx)
                    && !self
                        .settings_search
                        .read(cx)
                        .focus_handle(cx)
                        .is_focused(window))
            && self.preferences.dialog.is_none()
            && self.preferences.picker.is_none()
        {
            if key == "a" {
                self.select_settings_labels(window, cx);
                cx.notify();
                return true;
            }
            if key == "c" && self.preferences.selected_labels.is_some() {
                self.copy_settings_labels(cx);
                return true;
            }
        }
        if self.settings == Some("Open source licenses")
            && key == "escape"
            && self.preferences.picker.is_none()
            && self.close_license_search(window, cx)
        {
            return true;
        }
        if self.settings == Some("Keybindings")
            && key == "escape"
            && !self.preferences.keys.open()
            && let Some(field) = self.preferences.inputs.get("key-search")
            && field.read(cx).focus_handle(cx).is_focused(window)
            && !field.read(cx).value().is_empty()
        {
            field.update(cx, |f, cx| f.set_value("", window, cx));
            cx.notify();
            return true;
        }
        if self.settings == Some("Keybindings") && self.binding_menu_key(key, window, cx) {
            return true;
        }
        if self.welcome
            && self.settings.is_none()
            && self.preferences.dialog.is_none()
            && !primary
            && key == "tab"
        {
            self.preferences.discovery.advance(shift, window, cx);
            cx.notify();
            return true;
        }
        if self.welcome
            && self.settings.is_none()
            && self.preferences.dialog.is_none()
            && !primary
            && !stroke.modifiers.alt
            && key == "escape"
            && self.escape_welcome(window, cx)
        {
            return true;
        }
        if self.preferences.dialog == Some(Dialog::Provider) && !primary {
            if key == "tab" {
                self.preferences.picker = None;
            }
            if self.preferences.picker.is_none() {
                return self.provider_wizard_key(key, shift, window, cx);
            }
        }
        if matches!(self.preferences.dialog, Some(Dialog::RemoveProject(_))) {
            return self.removal_key(key, primary, window, cx);
        }
        if self.settings == Some("Tools") && !primary && self.gateway_key(key, window, cx) {
            return true;
        }
        if self.preferences.dialog == Some(Dialog::Quota) && !primary {
            return self.quota_key(key, shift, window, cx);
        }
        if self.settings == Some("Providers") && !primary && self.custom_model_key(key, window, cx)
        {
            return true;
        }
        if self.settings == Some("Providers") && !primary && self.health_key(key, window, cx) {
            return true;
        }
        if self.settings == Some("Worktrees") && !primary && self.cleanup_key(key, window, cx) {
            return true;
        }
        if !primary && self.machine_menu_key(stroke, window, cx) {
            return true;
        }
        if !primary && key == "tab" && self.tab_from_model(shift, window, cx) {
            return true;
        }
        if matches!(self.settings, Some("Threads" | "Projects"))
            && !primary
            && matches!(key, "enter" | "space")
        {
            if let Some(model) = self.preferences.model_return.take() {
                self.preferences.open_model = Some(model);
                self.show_menu(Menu::Models, window, cx);
                return true;
            }
            if let Some(mut traits) = self.preferences.trait_return.take() {
                traits.reopen();
                self.preferences.thread_traits = Some(traits);
                cx.notify();
                return true;
            }
        }
        if self.settings == Some("Providers")
            && !primary
            && self.inline_color_key(key, shift, window, cx)
        {
            cx.notify();
            return true;
        }
        if self.settings == Some("Providers")
            && key == "escape"
            && self.preferences.dialog.is_none()
            && self.preferences.picker.is_none()
            && self.cancel_runtime_entry(window, cx)
        {
            return true;
        }
        if key == "escape"
            && (self.preferences.browser.close_menu() || self.preferences.devices.close_menu())
        {
            cx.notify();
            return true;
        }
        if key == "escape" && self.preferences.default_source.take().is_some() {
            cx.notify();
            return true;
        }
        if self.settings == Some("Threads")
            && self.preferences.picker.is_none()
            && self.snooze_key(key, window, cx)
        {
            cx.notify();
            return true;
        }
        if self.traits_key(stroke)
            || (self.settings == Some("Threads")
                && key == "escape"
                && self.reset_project_input(window, cx))
        {
            cx.notify();
            return true;
        }
        if self.settings == Some("Usage") {
            return self.usage_key(stroke, window, cx);
        }
        if self.settings == Some("Appearance")
            && !primary
            && self.font_control_key(stroke, window, cx)
        {
            cx.notify();
            return true;
        }
        if self.settings == Some("Appearance")
            && key == "escape"
            && self.preferences.picker.is_none()
            && self.preferences.dialog.is_none()
            && self
                .preferences
                .font_preview
                .as_ref()
                .is_some_and(|field| field.read(cx).focus_handle(cx).is_focused(window))
        {
            self.focus.focus(window, cx);
            cx.notify();
            return true;
        }
        if self.settings == Some("Environments")
            && self.environment_key(key, primary, shift, window, cx)
        {
            cx.notify();
            return true;
        }
        if self.generator_key(key, shift, window, cx) {
            return true;
        }
        if self.preferences.dialog == Some(Dialog::ProjectIcon) {
            return self.project_icon_key(key, primary, window, cx);
        }
        if self.preferences.dialog == Some(Dialog::Tracked) {
            return self.tracked_key(key, window, cx);
        }
        if self.preferences.dialog == Some(Dialog::Rows) {
            return self.rows_key(key, shift, window, cx);
        }
        if self.preferences.dialog == Some(Dialog::Scheduled) {
            return self.schedule_key(key, primary, shift, window, cx);
        }
        if key == "escape" && self.preferences.task_menu.take().is_some() {
            cx.notify();
            return true;
        }
        // The global idle-threads selector is the last control in Providers.
        // Loop back to Search without tabbing into the workspace behind it.
        if key == "tab"
            && !primary
            && !shift
            && !stroke.modifiers.alt
            && self.settings == Some("Providers")
            && self.preferences.dialog.is_none()
            && self
                .preferences
                .discovery
                .control(&"idle-compaction".into(), cx)
                .is_focused(window)
        {
            self.preferences.picker = None;
            self.preferences.tabs.set_offset(Point::default());
            if unscale_px(window.viewport_size().width) < 768. && !self.preferences.compact_search {
                self.preferences
                    .discovery
                    .control(&"find-settings".into(), cx)
                    .focus(window, cx);
            } else {
                self.settings_search.update(cx, |q, cx| q.focus(window, cx));
            }
            cx.notify();
            return true;
        }
        if key == "tab"
            && !primary
            && !stroke.modifiers.alt
            && self.preferences.dialog.is_none()
            && self.preferences.compact_search
            && unscale_px(window.viewport_size().width) < 768.
            && self.settings_search.read(cx).value().is_empty()
            && self
                .settings_search
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
            && let Some([_, end]) = self.preferences.row_scope.get()
        {
            // Leaving an empty compact search restores the icon rail.
            self.preferences.compact_search = false;
            if shift {
                end.focus(window, cx);
                window.focus_prev(cx);
            } else {
                self.focus_section("General", window, cx);
            }
            cx.notify();
            return true;
        }
        if key == "tab"
            && !primary
            && !stroke.modifiers.alt
            && self.preferences.dialog.is_none()
            && self.preferences.picker.is_none()
            && shift
            && !self.settings_search.read(cx).value().trim().is_empty()
            && self
                .preferences
                .discovery
                .control(&"clear-search".into(), cx)
                .is_focused(window)
        {
            self.settings_search.update(cx, |q, cx| {
                q.focus(window, cx);
                q.select_all(window, cx);
            });
            self.preferences.tabs.set_offset(Point::default());
            cx.notify();
            return true;
        }
        if key == "tab"
            && !primary
            && !stroke.modifiers.alt
            && self.settings.is_some()
            && self.preferences.dialog.is_none()
            && !self.theme_editor_open()
            && !self.preferences.keys.open()
            && self.recording.is_none()
            && let Some(scope) = self.preferences.row_scope.get()
            && self.preferences.picker.as_ref().is_none_or(|p| {
                !matches!(p.key, "scope" | "machine" | "checkout" | "runtime-auth")
                    && !components::thread_choice(p.key)
            })
        {
            // Shift+Tab from a menu returns to the trigger. From the first
            // control it wraps to the last control inside the settings modal.
            if self.preferences.picker.take().is_none() || !shift {
                self.cycle_preference_controls(scope, shift, window, cx);
            }
            cx.notify();
            return true;
        }
        let labels = self.picker_labels(stroke);
        if let Some(p) = self.preferences.picker.as_mut() {
            let searchable = p.key == "scope" && self.preferences.project_menu.search.is_some();
            if searchable
                && self.preferences.project_menu.scroll_list(
                    key,
                    &self.preferences.scope_scroll,
                    window,
                )
            {
                cx.notify();
                return true;
            }
            let scope = matches!(p.key, "scope" | "machine" | "checkout");
            let details = p.key == "thread-details" && !self.preferences.details_keyboard;
            let navigation = p.key == "navigation" && !self.preferences.navigation_item_active;
            let left_item = components::row_select(p.key) && self.preferences.row_select.left_item;
            let first_move =
                details || navigation || left_item || scope && !self.preferences.scope_navigating;
            let typed = if let Some(labels) = labels {
                let start = if first_move { 0 } else { p.index + 1 };
                let Some(index) = TypedPrefix::find(&mut p.typing, stroke, &labels, start) else {
                    return true;
                };
                Some(index)
            } else {
                None
            };
            match key {
                "escape" | "enter"
                    if key == "escape"
                        || searchable
                            && (p.options.is_empty() || !self.preferences.scope_navigating) =>
                {
                    self.preferences.picker = None;
                    self.restore_scope_focus(window, cx);
                }
                // When only a checkmark remains, wait for hover, an arrow
                // key or a matching prefix to highlight a row.
                "enter" | "space"
                    if typed.is_none()
                        && (navigation
                            || left_item
                            || scope && !searchable && !self.preferences.scope_navigating) =>
                {
                    return true;
                }
                "space" | "home" | "end" if searchable => return false,
                "tab" if searchable => return self.project_scope_tab(shift, window, cx),
                "tab"
                    if matches!(p.key, "scope" | "machine" | "checkout" | "runtime-auth")
                        || components::thread_choice(p.key) =>
                {
                    self.preferences.picker = None;
                    self.restore_scope_focus(window, cx);
                    if !shift && let Some(scope) = self.preferences.row_scope.get() {
                        self.cycle_preference_controls(scope, false, window, cx);
                    }
                    cx.notify();
                    return true;
                }
                _ if !p.options.is_empty()
                    && (typed.is_some() || matches!(key, "home" | "end" | "up" | "down")) =>
                {
                    let n = p.options.len();
                    p.index = if let Some(index) = typed {
                        index
                    } else {
                        p.typing = None;
                        let bounded = components::thread_choice(p.key)
                            || components::row_menu(p.key) && p.key != "navigation";
                        match key {
                            "home" => 0,
                            "end" => n - 1,
                            "up" if first_move => n - 1,
                            "down" if first_move => 0,
                            // Select controls stop at either end. Scope and
                            // checkbox menus cycle back to the opposite end.
                            "up" if bounded => p.index.saturating_sub(1),
                            "down" if bounded => (p.index + 1).min(n - 1),
                            "up" => (p.index + n - 1) % n,
                            _ => (p.index + 1) % n,
                        }
                    };
                    if p.key == "navigation" {
                        self.preferences.navigation_item_active = true;
                    }
                    if left_item {
                        self.preferences.row_select.left_item = false;
                    }
                    if scope {
                        self.preferences.scope_navigating = true;
                        if searchable {
                            self.preferences.project_menu.reveal(
                                &self.preferences.scope_scroll,
                                &self.preferences.scope_ids,
                                p.index,
                                self.preferences.phone,
                            );
                        } else {
                            self.preferences
                                .scope_scroll
                                .scroll_to_item(p.index + usize::from(p.index > 0));
                        }
                    }
                    if p.key == "language" {
                        self.preferences.language_scroll.scroll_to_item(p.index);
                    }
                    if p.key == "thread-details" {
                        self.preferences.details_keyboard = true;
                        if p.index == 0 {
                            self.preferences.details_scroll.scroll_to_top_of_item(0)
                        } else {
                            self.preferences
                                .details_scroll
                                .scroll_to_item(p.index + 1 + usize::from(p.index == n - 1));
                        }
                    }
                }
                "enter" | "space"
                    if !p.options.is_empty()
                        && (key == "enter"
                            || matches!(
                                p.key,
                                "scope" | "machine" | "checkout" | "runtime-auth"
                            )
                            || components::thread_choice(p.key)
                            || components::row_menu(p.key)
                            || p.key == "thread-details") =>
                {
                    let k = p.key;
                    let v = p.options[p.index].clone();
                    self.apply_setting(k, &v, window, cx);
                }
                _ => return false,
            }
        } else if self.preferences.dialog.is_some() {
            if key != "escape" {
                return false;
            }
            if self.preferences.dialog == Some(Dialog::Provider)
                && let Some(wizard) = &mut self.preferences.wizard
                && wizard.accent.open
            {
                wizard.accent.open = false;
            } else {
                if self.preferences.dialog == Some(Dialog::Provider)
                    && self.preferences.adding_provider.is_none()
                {
                    self.preferences.wizard = None;
                }
                if self.preferences.dialog == Some(Dialog::DeviceHost) {
                    self.preferences.devices.clear_form();
                }
                self.preferences.dialog = None;
            }
        } else if self.settings.is_some() {
            if self.settings == Some("Threads")
                && matches!(key, "escape" | "up" | "down")
                && let Some(days) = self.preferences.inputs.get("settle-days")
                && days.read(cx).focus_handle(cx).is_focused(window)
            {
                let stored = self
                    .thread_preference("settle-days", SETTLE_DAYS)
                    .to_owned();
                let draft = days.read(cx).value();
                if key != "escape" {
                    let fallback = stored.trim().parse::<i32>().unwrap_or(7);
                    let value = draft.trim().parse::<i32>().unwrap_or(fallback);
                    let delta = if key == "up" { 1 } else { -1 };
                    let next = value.saturating_add(delta).clamp(1, 90);
                    self.preferences.settle_days_dirty |= next != value;
                    days.update(cx, |f, cx| f.set_value(next.to_string(), window, cx));
                    return true;
                }
                if std::mem::take(&mut self.preferences.settle_days_dirty)
                    || draft.as_ref() != stored
                {
                    days.update(cx, |f, cx| f.set_value(stored, window, cx));
                    return true;
                }
            }
            if self.settings == Some("Browser")
                && key == "escape"
                && self.cancel_browser_input(window, cx)
            {
                cx.notify();
                return true;
            }
            let search = self.settings_search.read(cx).value();
            let focused = self
                .settings_search
                .read(cx)
                .focus_handle(cx)
                .is_focused(window);
            let text_input = window
                .context_stack()
                .iter()
                .any(|ctx| ctx.contains("Input"))
                || self.preferences.input_focused(window, cx)
                || self.preferences.browser.input_focused(window, cx);
            let mods = stroke.modifiers;
            let slash = key == "/"
                && !focused
                && !primary
                && !mods.control
                && !mods.platform
                && !mods.alt
                && !text_input
                && self.recording.is_none()
                && !self.theme_editor_open()
                && !self.preferences.keys.open()
                && self.preferences.thread_traits.is_none()
                && self.preferences.default_source.is_none()
                && !self.preferences.models.menu_open()
                && !self.preferences.fonts.size_menu_open()
                && self.preferences.task_menu.is_none();
            if (!text_input || primary || mods.alt)
                && self.recording.is_none()
                && !self.theme_editor_open()
                && !self.preferences.themes.modal()
                && !self.preferences.keys.open()
                && self.preferences.thread_traits.is_none()
                && self.preferences.default_source.is_none()
                && !self.preferences.models.menu_open()
                && !self.preferences.fonts.size_menu_open()
                && self.preferences.task_menu.is_none()
                && self.bound_command(&shortcuts::chord(stroke), window, cx) == Some("usage.open")
            {
                self.flush_scoped_inputs(window, cx);
                self.preferences.compact_search = false;
                self.clear_search(window, cx);
                self.act(Act::Settings("Usage"), window, cx);
                cx.notify();
                return true;
            }
            // Result navigation keeps focus on Search even when it scrolls off
            // screen. Reveal the caret before the input handles its own keys.
            if focused && matches!(key, "left" | "right" | "home" | "end") {
                self.preferences.reveal_search_caret();
                cx.notify();
                return false;
            }
            if slash || (primary && key == "f") {
                self.preferences.compact_search = true;
                self.preferences.tabs.set_offset(Point::default());
                self.settings_search.update(cx, |q, cx| {
                    q.focus(window, cx);
                    q.select_all(window, cx);
                });
            } else if key == "escape" && focused && !search.is_empty() {
                self.clear_search(window, cx);
                self.settings_search.update(cx, |q, cx| q.focus(window, cx));
            } else if key == "escape"
                && self.preferences.compact_search
                && unscale_px(window.viewport_size().width) < 768.
            {
                self.clear_search(window, cx);
                self.preferences.compact_search = false;
                self.preferences
                    .discovery
                    .control(&"find-settings".into(), cx)
                    .focus(window, cx);
            } else if key == "escape" {
                self.close_scoped_settings(window, cx);
                return true;
            } else if focused && !search.trim().is_empty() && matches!(key, "up" | "down" | "enter")
            {
                let matches = self.settings_matches(&search);
                let n = matches.len();
                if n == 0 {
                    return false;
                }
                let i = self.preferences.result.min(n - 1);
                if key == "enter" {
                    let (_, page, label) = matches[i];
                    self.navigate_settings(page, label, window, cx);
                } else {
                    self.preferences.result = (i + if key == "down" { 1 } else { n - 1 }) % n;
                    self.preferences
                        .tabs
                        .scroll_to_item(self.preferences.result + 1);
                }
            } else if matches!(key, "up" | "down" | "home" | "end")
                && !primary
                && !stroke.modifiers.alt
                && !focused
                && search.is_empty()
            {
                // Moving between sections is a focus operation. Only activate
                // a page after Enter, Space or a click.
                let tabs = self.settings_matches("");
                let Some(i) = tabs
                    .iter()
                    .position(|(_, page, _)| self.section_focus(page, cx).is_focused(window))
                else {
                    return false;
                };
                let next = match key {
                    "up" => i.saturating_sub(1),
                    "down" => (i + 1).min(tabs.len() - 1),
                    "home" => 0,
                    _ => tabs.len() - 1,
                };
                self.focus_section(tabs[next].1, window, cx);
            } else {
                return false;
            }
        } else {
            return false;
        }
        cx.notify();
        true
    }

    // Typing while pointing at the list keeps the hover tint separate from
    // the active result. Only a pointer move should change the result.
    fn nav_hover(&self, row: Stateful<Div>, id: SharedString, cx: &Context<Self>) -> Stateful<Div> {
        row.when(self.preferences.nav_hovered.as_ref() == Some(&id), |s| {
            s.bg(self.scheme_color(
                "over",
                rgb(if self.state.options.light {
                    0xfcfcfc
                } else {
                    0x1a1a1a
                }),
            ))
        })
        .hover_listener_mode(gpui::HoverListenerMode::InputModalityIndependent)
        .on_hover(cx.listener(move |this, over: &bool, _, cx| {
            let hovered = &mut this.preferences.nav_hovered;
            if *over {
                *hovered = Some(id.clone());
            } else if hovered.as_ref() == Some(&id) {
                *hovered = None;
            }
            cx.notify();
        }))
    }

    fn settings_nav(
        &self,
        page: &'static str,
        compact: bool,
        expanded: bool,
        cx: &Context<Self>,
    ) -> Div {
        let search = self.settings_search.read(cx).value();
        let query = !search.trim().is_empty();
        let muted = self.scheme_color(
            "dim",
            rgb(if self.state.options.light {
                0x8c8c94
            } else {
                0x848484
            }),
        );
        let divider = self.scheme_color(
            "edge",
            rgb(if self.state.options.light {
                0xe4e4e7
            } else {
                0x242424
            }),
        );
        // Detail pages share their parent's entry in the navigation list.
        let active_page = match page {
            "Open source licenses" => "About",
            "Diagnostics" => "Maintenance",
            name => name,
        };
        let mut tabs = col()
            .id("settings-tabs")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.preferences.tabs)
            // Match the content pane's 120 px wheel step on X11. Keep each
            // child's own line box independent of the scroll conversion.
            .when(cfg!(target_os = "linux"), |s| s.line_height(px(40.)))
            .px(px(8.))
            .pt(px(8.))
            .pb(px(8.))
            .gap(px(4.));
        if compact {
            tabs = tabs.child(
                self.settings_control("find-settings", cx, |this, window, cx| {
                    this.preferences.compact_search = true;
                    this.settings_search.update(cx, |q, cx| q.focus(window, cx));
                })
                .line_height(px(20.))
                .map(|s| self.nav_hover(s, "find-settings".into(), cx))
                .h(px(32.))
                .mb(px(12.))
                .child(icon("search").text_color(muted)),
            );
        } else {
            tabs = tabs.child(
                row()
                    .id("settings-query")
                    .line_height(px(20.))
                    .rounded(px(6.))
                    .map(|s| self.nav_hover(s, "settings-query".into(), cx))
                    .on_click(cx.listener(|this, _, w, cx| {
                        this.settings_search.update(cx, |q, cx| q.focus(w, cx));
                    }))
                    .h(px(32.))
                    .mb(px(4.))
                    .flex_none()
                    .px(px(8.))
                    .gap(px(0.))
                    .child(icon("search").text_color(muted))
                    .child(
                        self.editable_input(&self.settings_search, cx)
                            .appearance(false)
                            .bordered(false)
                            .pl(px(7.))
                            .pr_0()
                            .flex_1(),
                    )
                    .child(if query {
                        self.settings_click("clear-search", cx, |this, win, cx| {
                            this.clear_search(win, cx);
                            this.settings_search.update(cx, |q, cx| q.focus(win, cx));
                        })
                        .track_focus(
                            &self
                                .preferences
                                .discovery
                                .control(&"clear-search".into(), cx),
                        )
                        .tab_index(0)
                        .aria_label("Clear search")
                        .focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
                        .rounded(px(2.))
                        .size(px(20.))
                        .child(icon("x").size(px(12.)).text_color(self.dim()))
                        .into_any_element()
                    } else {
                        row()
                            .size(px(20.))
                            .justify_center()
                            .rounded(px(4.))
                            .bg(if self.state.options.light {
                                self.over()
                            } else {
                                rgb(0x202020)
                            })
                            .child(small().text_color(self.dim()).child("/"))
                            .into_any_element()
                    }),
            );
        }
        let matches = self.settings_matches(&search);
        if matches.is_empty() {
            tabs = tabs.child(
                small()
                    .line_height(px(17.))
                    .py(px(24.))
                    .w_full()
                    .text_center()
                    .child(self.tr("No settings found")),
            );
        }
        let selected = self.preferences.result.min(matches.len().saturating_sub(1));
        let selected_fill = self.scheme_color(
            "sidebar-selected",
            if self.theme_for_mode(self.state.options.light) == "Custom" {
                self.over()
            } else if self.state.options.light {
                rgb(0xffffff)
            } else {
                rgb(0x181818)
            },
        );
        for (i, (glyph, name, label)) in matches.into_iter().enumerate() {
            if !query && let Some(group) = section_group(name, compact) {
                tabs = tabs.child(
                    row()
                        .flex_none()
                        .line_height(px(20.))
                        .h(px(if compact { 17. } else { 20. }))
                        .mt(px(if expanded { 12. } else { 8. }))
                        .when(expanded, |s| {
                            s.border_t_1()
                                .border_color(self.edge())
                                .pt(px(16.))
                                .h(px(33.))
                        })
                        .when(compact, |s| {
                            s.child(
                                div()
                                    .relative()
                                    .bottom(px(4.))
                                    .w_full()
                                    .h(px(1.))
                                    .bg(divider),
                            )
                        })
                        .when(!compact, |s| s.pl(px(8.)))
                        .when(!compact, |s| {
                            s.child(
                                small()
                                    .font_weight(weight())
                                    .relative()
                                    .top(px(2.))
                                    .child(self.settings_text(group)),
                            )
                        }),
                );
            }
            let active = if query {
                i == selected
            } else {
                name == active_page
            };
            let entry_id: SharedString = if query {
                format!("settings-result-{name}-{i}").into()
            } else {
                format!("settings-{name}").into()
            };
            let highlighted =
                active || query || self.preferences.nav_hovered.as_ref() == Some(&entry_id);
            let color = if highlighted { self.fg() } else { muted };
            let result = query.then(|| {
                self.preferences
                    .discovery
                    .control(&entry_id, cx)
                    .tab_stop(false)
            });
            let hover_id = entry_id.clone();
            let mut entry = self
                .settings_control(entry_id.clone(), cx, move |this, window, cx| {
                    // Returning focus to the selected tab keeps the mounted
                    // editor, filters and scroll position. Search still jumps.
                    if query || this.settings != Some(name) || this.preferences.compact_search {
                        this.navigate_settings(name, label, window, cx);
                    }
                    if !query {
                        this.preferences
                            .discovery
                            .control(&entry_id, cx)
                            .focus(window, cx);
                    }
                })
                .h(px(if query { 52. } else { 32. }))
                .line_height(px(20.))
                .when_some(result, |s, handle| {
                    // Search results use the input's arrow keys. Tab skips the list.
                    s.track_focus(&handle)
                        .tab_stop(false)
                        .on_mouse_move(cx.listener(move |this, _, _, cx| {
                            if this.preferences.result != i {
                                this.preferences.result = i;
                                cx.notify();
                            }
                        }))
                })
                .gap(px(8.))
                .px(px(10.))
                .text_color(color)
                .when(!compact, |s| s.justify_start())
                .when(name == "Maintenance" && !query && !compact, |s| {
                    s.mt(px(12.))
                })
                .map(|s| self.nav_hover(s, hover_id, cx))
                .when(active, |s| s.bg(selected_fill))
                .children(self.theme_marker(if active {
                    "sidebarRowSelected"
                } else {
                    "mutedForeground"
                }))
                .child(
                    icon(glyph)
                        .size(px(16.))
                        .text_color(if query { muted } else { color })
                        .when(query, |s| s.mb(px(16.))),
                );
            if !compact {
                entry = entry.child(
                    col()
                        .flex_1()
                        .min_w_0()
                        .child(div().truncate().child(self.settings_text(label)))
                        .when(query, |s| {
                            s.child(
                                div()
                                    .truncate()
                                    .font_weight(weight())
                                    .text_size(px(11.))
                                    .line_height(px(16.))
                                    .text_color(muted)
                                    .child(self.tr(name)),
                            )
                        }),
                );
            }
            tabs = tabs.child(entry);
        }
        let background = self.scheme_color(
            "sidebar",
            rgb(if self.state.options.light {
                0xfafafa
            } else {
                0x111111
            }),
        );
        col()
            .w(px(if compact { 56. } else { 240. }))
            .when(expanded, |s| s.w_full())
            .h_full()
            .flex_none()
            .border_r_1()
            .bg(background)
            .border_color(divider)
            .text_color(muted)
            .children(self.theme_marker("sidebar"))
            .when(expanded, |s| {
                s.child(
                    row()
                        .flex_none()
                        .h(px(48.))
                        .px(px(12.))
                        .gap(px(8.))
                        .border_b_1()
                        .border_color(divider)
                        .child(
                            self.settings_control(
                                "close-compact-search",
                                cx,
                                |this, window, cx| {
                                    this.clear_search(window, cx);
                                    this.preferences.compact_search = false;
                                    this.preferences
                                        .discovery
                                        .control(&"find-settings".into(), cx)
                                        .focus(window, cx);
                                },
                            )
                            .map(|s| self.nav_hover(s, "close-compact-search".into(), cx))
                            .px(px(6.))
                            .h(px(28.))
                            .gap(px(6.))
                            .text_color(self.fg())
                            .aria_label("Back to settings")
                            .child(icon("arrow-left").size(px(14.)).text_color(muted))
                            .child(self.settings_text("Back")),
                        )
                        .child(spacer())
                        .child(
                            div()
                                .truncate()
                                .font_weight(weight())
                                .text_color(muted)
                                .child(self.settings_text(page)),
                        ),
                )
            })
            .child(tabs)
            .child(scroll_fade(self.preferences.tabs.clone(), background))
            .when(!compact, |s| {
                let offline = self.preferences.environment.offline();
                let label = if !offline {
                    "Sign in to G3 Connect"
                } else if self.preferences.environment.retry_feedback.is_some() {
                    "You appear to be offline."
                } else {
                    "Check connection"
                };
                s.child(
                    row().h(px(44.)).p(px(8.)).pt(px(4.)).flex_none().child(
                        self.settings_click("connect", cx, move |this, _, cx| {
                            if offline {
                                this.check_environment_connection(cx);
                            } else {
                                this.preferences.dialog = Some(Dialog::Connect)
                            }
                        })
                        .justify_start()
                        .font_weight(weight())
                        .w_full()
                        .h(px(32.))
                        .gap(px(8.))
                        .px(px(10.))
                        .child(icon(if offline { "rotate-cw" } else { "log-in" }).text_color(muted))
                        .child(div().min_w_0().truncate().child(self.tr(label))),
                    ),
                )
            })
    }

    pub(in crate::ui) fn settings_view(
        &mut self,
        page: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let page = if page == "Create theme" {
            self.settings = Some("Appearance");
            self.new_theme(window, cx);
            "Appearance"
        } else {
            page
        };
        if let Some(labels) = &self.preferences.selected_labels {
            labels.borrow_mut().clear();
        }
        let narrow = unscale_px(window.viewport_size().width) < 768.;
        if narrow
            && (self
                .settings_search
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
                || !self.settings_search.read(cx).value().trim().is_empty())
        {
            self.preferences.compact_search = true;
        }
        let expanded = narrow && self.preferences.compact_search;
        let compact = narrow && !expanded;
        // Pointer motion and wheel scrolling leave a keyboard focus ring in
        // place until focus moves to another control.
        let focused = window.focused(cx);
        if window.last_input_was_keyboard() {
            self.preferences.nav_focus = focused;
        } else if self.preferences.nav_focus != focused {
            self.preferences.nav_focus = None;
        }
        let width = unscale_px(window.viewport_size().width);
        let height = unscale_px(window.viewport_size().height);
        let margin = if width >= 1024. {
            40.
        } else if width >= 640. {
            24.
        } else {
            0.
        };
        let min_top = if cfg!(target_os = "macos") {
            40. / scale::current()
        } else {
            0.
        };
        let top = (if width >= 1024. { 40_f32 } else { 52_f32 }).max(min_top);
        let cap = 1. / scale::current().min(1.);
        let panel_width = (width - 2. * margin).min(1280. * cap);
        let panel_height = (height - margin - top).min(960. * cap);
        if page == "Usage" {
            let top = top.max(52.);
            let height = (height - margin - top).min(960. * cap);
            return self.usage_overlay(panel_width, height, top - margin, window, cx);
        }
        let split = if narrow { 56. } else { 240. };
        let inset = if width < 640. { 26. } else { 30. };
        let content_width = (panel_width - split - inset * 2.).min(848.);
        self.preferences.phone = width < 640.;
        self.preferences.row_width = content_width - if self.preferences.phone { 26. } else { 36. };
        self.preferences.stacked = self.preferences.row_width < 512.;
        let pages = self.settings_pages(page, content_width, panel_height - 48., window, cx);
        let [group, end] = self
            .preferences
            .row_scope
            .get_or_init(|| std::array::from_fn(|_| cx.focus_handle()));
        let phone = self.preferences.phone;
        let hover = self.scheme_color(
            "over",
            rgb(if self.state.options.light {
                0xf4f4f5
            } else {
                0x0a0a0a
            }),
        );
        let header = row()
            .flex_none()
            .h(px(48.))
            .pt(px(1.))
            .pl(px(20.))
            .pr(px(8.))
            .gap(px(if phone { 8. } else { 12. }))
            .font_weight(weight())
            .border_b_1()
            .border_color(self.scheme_color(
                "edge",
                rgb(if self.state.options.light {
                    0xe4e4e7
                } else {
                    0x141414
                }),
            ))
            .child(
                div()
                    .text_color(self.dim())
                    .child(self.settings_text("Settings")),
            )
            .child(div().text_color(self.dim()).child(self.settings_text("/")))
            .child(
                div()
                    .truncate()
                    .children(self.theme_marker("text"))
                    .child(self.settings_text(page)),
            )
            .child(spacer())
            .when(page == "General", |s| {
                let [trigger, _, _] = self
                    .preferences
                    .confirmation_controls
                    .get_or_init(|| std::array::from_fn(|_| cx.focus_handle().tab_stop(true)));
                let enabled = self.has_changed_settings();
                s.child(
                    self.settings_control("restore-defaults", cx, |this, window, cx| {
                        if !this.changed_settings().is_empty() {
                            this.preferences.dialog = Some(Dialog::Defaults);
                            if let Some([_, cancel, _]) =
                                this.preferences.confirmation_controls.get()
                            {
                                cancel.focus(window, cx);
                            }
                        }
                    })
                    .track_focus(trigger)
                    .tab_stop(enabled)
                    .when(enabled, |s| {
                        s.when(self.preferences.nav_focus.as_ref() == Some(trigger), |s| {
                            s.shadow(self.inset_focus_ring(2.))
                        })
                        .hover(move |s| s.bg(hover))
                    })
                    .when(!enabled, |s| s.cursor_default().opacity(0.64))
                    .h(px(if phone { 28. } else { 24. }))
                    // Keep the two header actions 4 px apart at both breakpoints.
                    .mr(px(if phone { -4. } else { -8. }))
                    .px(px(if phone { 6. } else { 7. }))
                    .gap(px(4.))
                    .text_size(px(12.))
                    .text_color(self.fg())
                    .child(icon("rotate-ccw").size(px(14.)).text_color(self.dim()))
                    .when(!phone, |s| s.child(self.tr("Restore device defaults")))
                    .aria_label("Restore device defaults"),
                )
            })
            .child(
                self.settings_control("close-settings", cx, |this, w, cx| {
                    this.close_scoped_settings(w, cx)
                })
                .size(px(if phone { 32. } else { 28. }))
                .hover(move |s| s.bg(hover))
                .aria_label("Close settings")
                .child(icon("x").text_color(self.dim())),
            );
        let padding = (panel_width - split - content_width) / 2.;
        let general_folded =
            page == "General" && self.general_sections_deferred(panel_height - 48., window);
        let content = col()
            .id(format!("settings-content-{page}"))
            .h_full()
            .overflow_y_scroll()
            .when(page == "Diagnostics", |s| s.restrict_scroll_to_axis())
            .track_scroll(&self.preferences.scroll)
            .when(general_folded, |s| {
                s.on_scroll(cx.listener(|this, _, _, cx| {
                    if this.preferences.scroll.offset().y <= px(-20.) {
                        cx.notify();
                    }
                }))
            })
            .gap(px(32.))
            .px(px(padding))
            .pt(px(24.))
            .pb(px(48.))
            // X11 dispatches three lines per wheel detent. Electron advances 120
            // logical pixels. Only the scroll container needs this conversion.
            .when(cfg!(target_os = "linux"), |s| s.line_height(px(40.)))
            .children(pages.into_iter().map(|page| page.line_height(px(20.))));
        col()
            .id("settings-overlay")
            .absolute()
            .inset_0()
            .pt(px(top - margin))
            .items_center()
            .justify_center()
            .bg(if self.preferences.phone {
                self.bg()
            } else {
                self.dialog_tint(false, 0x000000db)
            })
            .occlude()
            .on_click(cx.listener(|this, _, win, cx| this.close_scoped_settings(win, cx)))
            .when(self.preferences.phone, |s| {
                s.child(
                    row()
                        .id("settings-titlebar")
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .h(px(top))
                        .occlude()
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .child(chrome::drag_region(cx)),
                )
            })
            .children(self.theme_marker("screen"))
            .child(
                row()
                    .id("settings-modal")
                    .track_focus(group)
                    .tab_group()
                    .tab_stop(false)
                    .when(cfg!(target_os = "linux"), |s| {
                        s.on_mouse_up(MouseButton::Right, cx.listener(Self::settings_edit_menu))
                    })
                    .when(self.preferences.selected_labels.is_some(), |s| {
                        s.capture_any_mouse_down(cx.listener(|this, e: &MouseDownEvent, _, cx| {
                            if e.button == MouseButton::Left {
                                this.preferences.selected_labels = None;
                                cx.notify();
                            }
                        }))
                    })
                    .w(px(panel_width))
                    .h(px(panel_height))
                    .when(width >= 640., |s| {
                        // AppRouteModal uses shadow-2xl/40. GPUI takes the
                        // Gaussian sigma, half the CSS shadow blur radius.
                        let shadow = BoxShadow {
                            color: rgba(0x00000066).into(),
                            offset: point(px(0.), px(25.)),
                            blur_radius: px(25.),
                            spread_radius: px(-12.),
                            inset: false,
                        };
                        s.rounded(px(16.)).border_1().shadow(vec![shadow])
                    })
                    .overflow_hidden()
                    .bg(self.bg())
                    .border_color(self.edge())
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .when(!expanded, |s| {
                        s.child(self.settings_nav(page, compact, false, cx))
                    })
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .when(expanded, |s| s.ml(px(split)))
                            .child(header)
                            .child(
                                div()
                                    .relative()
                                    .flex_1()
                                    .min_h_0()
                                    .child(content)
                                    .child(settings_top_fade(self.bg()))
                                    .child(settings_scrollbar_for_scheme(
                                        &self.preferences.scroll,
                                        self.state.options.light,
                                    )),
                            ),
                    )
                    // Keep the page mounted under the compact search. Paint
                    // the list last, and trap keyboard Tab navigation inside it.
                    .when(expanded, |s| {
                        let overlay_scope = self
                            .preferences
                            .discovery
                            .control(&"compact-search-scope".into(), cx)
                            .tab_stop(false);
                        let overlay_end = self
                            .preferences
                            .discovery
                            .control(&"compact-search-end".into(), cx)
                            .tab_stop(false);
                        s.child(
                            self.settings_nav(page, false, true, cx)
                                .track_focus(&overlay_scope)
                                .absolute()
                                .inset_0()
                                .occlude()
                                .tab_group()
                                .tab_index(-1)
                                .tab_stop(false)
                                .child(
                                    div()
                                        .id("compact-search-tab-end")
                                        .track_focus(&overlay_end)
                                        .tab_index(0)
                                        .tab_stop(false)
                                        .size_0(),
                                ),
                        )
                    })
                    .child(
                        div()
                            .id("settings-tab-end")
                            .track_focus(end)
                            .tab_index(0)
                            .tab_stop(false)
                            .size_0(),
                    ),
            )
            .when_some(self.preferences.title_resize, |s, (y, height)| {
                s.child(
                    div()
                        .absolute()
                        .inset_0()
                        .occlude()
                        .cursor_row_resize()
                        .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
                            if event.dragging() {
                                this.preferences.title_height = Some(
                                    (height + unscale_px(event.position.y - y)).clamp(72., 640.),
                                );
                            } else {
                                this.preferences.title_resize = None;
                            }
                            cx.notify();
                        }))
                        .on_mouse_up(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.preferences.title_resize = None;
                                cx.notify();
                            }),
                        ),
                )
            })
            .children(self.backdrop.layer(true))
            .when(page == "Keybindings" && self.preferences.keys.open(), |s| {
                s.child(
                    div()
                        .id("key-menu-dismiss")
                        .absolute()
                        .inset_0()
                        .occlude()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.preferences.keys.close();
                            cx.stop_propagation();
                            cx.notify();
                        })),
                )
            })
            .when(
                self.preferences.dialog.is_none()
                    && (self.preferences.thread_traits.is_some()
                        || self.preferences.models.menu_open()
                        || self.preferences.fonts.size_menu_open()
                        || self
                            .preferences
                            .picker
                            .as_ref()
                            .is_some_and(|p| components::blocks_settings_page(p.key))),
                |s| {
                    // Keep clicks and wheel events off both settings panes.
                    // The deferred menu can still scroll above this layer.
                    s.child(
                        div()
                            .id("settings-picker-dismiss")
                            .absolute()
                            .inset_0()
                            .occlude()
                            .on_click(cx.listener(|this, _, w, cx| {
                                this.preferences.picker = None;
                                this.preferences.models.close_menu();
                                this.preferences.fonts.dismiss_size_menu();
                                this.preferences.thread_traits = None;
                                this.restore_scope_focus(w, cx);
                                cx.stop_propagation();
                                cx.notify();
                            })),
                    )
                },
            )
            .children(self.theme_layers(window, cx))
            .when_some(self.preferences.dialog, |s, d| {
                if d == Dialog::RenameMachine {
                    s.child(self.rename_machine_dialog(window, cx))
                } else if d == Dialog::Environment {
                    s.child(self.environment_dialog(window, cx))
                } else if matches!(d, Dialog::Pairing | Dialog::Mcp) {
                    s.child(self.sharing_dialog(d, window, cx))
                } else {
                    s.child(self.settings_dialog(d, window, cx))
                }
            })
            .when(
                self.preferences.dialog.is_none() && self.labs_warning_pending(),
                |s| s.child(self.labs_warning_dialog(window, cx)),
            )
    }

    // Commit and detach project-scoped text inputs synchronously while
    // `preferences.scope` is still set, so deferred Blur events on close
    // or scope switches cannot write edits into global "All projects".
    pub(super) fn flush_scoped_inputs(&mut self, win: &mut Window, cx: &mut Context<Self>) {
        if let Some(field) = self.preferences.title_instructions.take() {
            let value = field.read(cx).value();
            let trimmed = value.trim();
            if self.thread_preference("title-instructions", "") != trimmed {
                self.apply_setting("title-instructions", trimmed, win, cx);
            }
        }
        if let Some(field) = self.preferences.inputs.remove("settle-days") {
            let value = field.read(cx).value();
            let dirty = std::mem::take(&mut self.preferences.settle_days_dirty);
            let valid = value
                .trim()
                .parse::<u16>()
                .ok()
                .filter(|n| (1..=90).contains(n));
            if dirty && let Some(days) = valid {
                let next = days.to_string();
                self.apply_setting("settle-days", &next, win, cx);
            }
        }
        if let Some(field) = self.preferences.branch_instructions.take() {
            let value = field.read(cx).value();
            let trimmed = value.trim();
            if self.thread_preference("branch-name-instructions", "") != trimmed {
                self.apply_setting("branch-name-instructions", trimmed, win, cx);
            }
        }
        if let Some(field) = self.preferences.inputs.remove("worktree-prefix") {
            let value = field.read(cx).value();
            let trimmed = value.trim();
            if self.thread_preference("worktree-prefix", "g3") != trimmed {
                self.apply_setting("worktree-prefix", trimmed, win, cx);
            }
        }
        for (key, field) in std::mem::take(&mut self.preferences.writing_areas) {
            let value = field.read(cx).value();
            let trimmed = value.trim();
            if self.thread_preference(key, "") != trimmed {
                if self.preferences.scope.is_none() && trimmed.is_empty() {
                    self.state.options.preferences.remove(key);
                    self.save_settings();
                } else {
                    self.apply_setting(key, trimmed, win, cx);
                }
            }
        }
    }

    pub(super) fn dismiss_settings(&mut self, win: &mut Window, cx: &mut Context<Self>) {
        self.flush_scoped_inputs(win, cx);
        self.preferences.cleanup = Default::default();
        self.preferences.devices.clear_form();
        if let Some((id, previous)) = self.preferences.previous_thread_default.take()
            && self.selected == Some(id)
        {
            self.refresh_selected_draft(Some(&previous), cx);
        }
        self.preferences.themes.leave_settings();
        self.preferences.pairing.clear_draft();
        self.preferences.scope = None;
        self.preferences.this_machine = false;
        self.preferences.scope_origin = None;
        self.preferences.provider_setup_targeted = false;
        self.preferences.gateway = Default::default();
        self.preferences.quota = None;
        self.preferences.dialog = None;
        self.preferences.usage.clear_history();
        self.preferences.usage.prices = None;
        self.preferences.usage.model = None;
        self.preferences.thread_traits = None;
        self.preferences.picker = None;
        self.preferences.compact_search = false;
        self.clear_search(win, cx);
        self.act(Act::Close, win, cx);
    }
}
