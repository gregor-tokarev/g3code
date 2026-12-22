use super::*;
use g3_server::search_filter::MAX_QUERY;
mod files;
use std::{ops::Range, path::Path};
use unicode_normalization::UnicodeNormalization;
use unicode_segmentation::UnicodeSegmentation;

const SEARCH_OPTIONS: [&str; 3] = ["contents-case", "contents-word", "contents-regex"];
const MATCH_BATCH: usize = 100;

#[derive(Default)]
pub(in crate::ui) struct ProjectSearch {
    return_query: String,
    owner: Option<(Id, PathBuf)>,
    debounce: Option<Task<()>>,
    request: Option<u64>,
    error: Option<String>,
    files: Vec<PathBuf>,
    visible: Vec<usize>,
    list_hovered: bool,
    hide_bar: Option<Task<()>>,
    options: SearchOptions,
    contents: ContentResults,
    rendered_matches: usize,
    focused_match: Option<usize>,
    syntax: Vec<source::Spans>,
    highlighter: Option<Task<()>>,
}

fn relative_query(query: &str) -> &str {
    let mut text = query.trim();
    // Only strip a leading dot as a directory component. Dotfiles are searchable.
    loop {
        text = text.trim_start_matches(['@', '/']);
        if matches!(text, "." | "..") {
            return "";
        }
        if let Some(s) = text.strip_prefix("./").or_else(|| text.strip_prefix("../")) {
            text = s;
        } else {
            return text;
        }
    }
}

// The reference dialog renders snippets with four-column tab stops.
// Keep both syntax colors and search ranges on their original UTF-8 bytes
// until the two sets of highlights have been combined.
fn result_text(
    text: &str,
    highlights: impl IntoIterator<Item = (Range<usize>, HighlightStyle)>,
) -> StyledText {
    if !text.contains('\t') {
        return StyledText::new(text.to_owned()).with_highlights(highlights);
    }
    let mut display = String::with_capacity(text.len());
    let mut positions = vec![0; text.len() + 1];
    let mut column = 0;
    for (index, ch) in text.char_indices() {
        positions[index] = display.len();
        if ch == '\t' {
            let spaces = 4 - column % 4;
            display.push_str(&"    "[..spaces]);
            column += spaces;
        } else {
            display.push(ch);
            column += 1;
        }
    }
    positions[text.len()] = display.len();
    StyledText::new(display).with_highlights(highlights.into_iter().filter_map(|(range, style)| {
        Some((
            *positions.get(range.start)?..*positions.get(range.end)?,
            style,
        ))
    }))
}

pub(super) fn file_match_query(query: &str) -> String {
    relative_query(query).split_whitespace().collect()
}

fn fold(value: &str) -> String {
    value.to_lowercase().nfd().filter(|ch| {
        !matches!(ch, '\u{300}'..='\u{36F}' | '\u{1AB0}'..='\u{1AFF}' | '\u{1DC0}'..='\u{1DFF}' | '\u{FE20}'..='\u{FE2F}')
    }).map(|ch| if ch=='ς' {'σ'} else {ch}).collect()
}

// Keep byte offsets in the original label. A typo-tolerant match can legitimately
// have no highlight when the query is not a strict subsequence of this label.
fn highlight_ranges(text: &str, query: &str) -> Vec<Range<usize>> {
    let needle = fold(query);
    let mut remaining = needle.as_str();
    let mut ranges: Vec<Range<usize>> = Vec::new();
    for (i, part) in text.grapheme_indices(true) {
        if remaining.is_empty() {
            break;
        }
        if let Some(rest) = remaining.strip_prefix(fold(part).as_str()) {
            if let Some(last) = ranges.last_mut().filter(|r| r.end == i) {
                last.end += part.len();
            } else {
                ranges.push(i..i + part.len());
            }
            remaining = rest;
        }
    }
    if !remaining.is_empty() {
        ranges.clear();
    }
    ranges
}

impl ProjectSearch {
    fn loading(&self) -> bool {
        self.request.is_some() || self.debounce.is_some()
    }
}

impl Workspace {
    fn search_owner(&self) -> Option<(Id, PathBuf)> {
        self.current().map(|t| (t.id, t.cwd.clone()))
    }

    pub(super) fn begin_search(&mut self, menu: Menu, cx: &App) -> String {
        let return_query = if matches!(
            self.back_menu.last(),
            Some((Menu::Palette | Menu::PaletteThread(..), _))
        ) {
            self.query.read(cx).value().to_string()
        } else {
            String::new()
        };
        self.back_menu.clear();
        self.search = ProjectSearch {
            owner: self.search_owner(),
            return_query,
            ..Default::default()
        };
        if menu == Menu::Files {
            self.search_request(WorkspaceAction::RecentFiles);
            "Search files…".into()
        } else if let Some(thread) = self.current() {
            format!("Search in {}", self.project_name(thread.project))
        } else {
            "Search project contents…".into()
        }
    }

    fn search_request(&mut self, action: WorkspaceAction) {
        if let Some((id, _)) = &self.search.owner
            && self.search.owner == self.search_owner()
        {
            match self.client.send(Request::Workspace(*id, action)) {
                Ok(serial) => self.search.request = Some(serial),
                Err(error) => self.search.error = Some(error.to_string()),
            }
        }
    }

    pub(in crate::ui) fn search_changed(&mut self, text: &str, cx: &mut Context<Self>) {
        if self.menu == Some(Menu::Files) {
            self.search.filter_files(text, &self.status);
            return;
        }
        if self.menu != Some(Menu::Contents) {
            return;
        }
        self.search.debounce = None;
        self.search.request = None;
        self.search.error = None;
        if self.search.owner.is_none() || text.trim().is_empty() {
            self.search.contents = Default::default();
            self.search.rendered_matches = 0;
            self.search.focused_match = None;
            self.search.syntax.clear();
            self.search.highlighter = None;
            self.cursor = 0;
            self.menu_scroll.set_offset(Point::default());
            return;
        }
        if text.encode_utf16().count() > MAX_QUERY {
            self.search.contents = Default::default();
            self.search.rendered_matches = 0;
            self.search.focused_match = None;
            self.search.syntax.clear();
            self.search.highlighter = None;
            self.cursor = 0;
            self.menu_scroll.set_offset(Point::default());
            self.search.error = Some(format!("Search is limited to {MAX_QUERY} characters."));
            return;
        }
        let request = WorkspaceAction::SearchContents(text.to_owned(), self.search.options);
        self.search.debounce = Some(cx.spawn(async move |weak, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(120))
                .await;
            let _ = weak.update(cx, |this, cx| {
                if this.menu == Some(Menu::Contents) {
                    this.search.debounce = None;
                    this.search_request(request);
                    cx.notify();
                }
            });
        }));
    }

    pub(in crate::ui) fn search_reply(
        &mut self,
        serial: u64,
        event: &api::Event,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.search.request != Some(serial) {
            return false;
        }
        self.search.request = None;
        if self.search.owner == self.search_owner() {
            match event {
                api::Event::Workspace(_, WorkspaceResult::RecentFiles(files)) => {
                    // The host ranks the workspace and includes mtimes for
                    // older clients. A second sort here would undo that order.
                    self.search.files = files.iter().map(|(path, _)| path.clone()).collect();
                    self.search
                        .filter_files(&self.query.read(cx).value(), &self.status);
                }
                api::Event::Workspace(_, WorkspaceResult::Contents(results)) => {
                    self.search.contents.clone_from(results);
                    self.search.rendered_matches = 0;
                    self.search.focused_match = None;
                    self.search.syntax.clear();
                    self.search.highlighter = None;
                    self.cursor = 0;
                    self.menu_scroll.set_offset(Point::default());
                    self.extend_search_results(MATCH_BATCH, cx);
                }
                api::Event::Error(message) => {
                    if self.menu == Some(Menu::Contents) {
                        self.search.contents = Default::default();
                        self.search.rendered_matches = 0;
                        self.search.focused_match = None;
                        self.search.syntax.clear();
                        self.search.highlighter = None;
                        self.cursor = 0;
                        self.menu_scroll.set_offset(Point::default());
                    }
                    self.search.error = Some(message.clone());
                }
                _ => {}
            }
        }
        true
    }

    // Tab traverses rendered rows only. The total count and the search
    // field's up/down arrows include matches beyond this batch.
    fn extend_search_results(&mut self, end: usize, cx: &mut Context<Self>) {
        let results = &self.search.contents.matches;
        let end = end.min(results.len());
        if end <= self.search.rendered_matches {
            return;
        }
        self.search.rendered_matches = end;
        let lines = results[self.search.syntax.len()..end]
            .iter()
            .map(|hit| (hit.path.clone(), hit.text.clone()))
            .collect::<Vec<_>>();
        // Keep parsing off the UI thread. Replacing the query drops this task.
        self.search.highlighter = Some(cx.spawn(async move |weak, cx| {
            let spans = cx
                .background_executor()
                .spawn(async move {
                    lines
                        .iter()
                        .map(|(path, text)| panels::search_spans(path, text))
                        .collect::<Vec<_>>()
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.search.syntax.extend(spans);
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn toggle_search_option(&mut self, index: usize, cx: &mut Context<Self>) {
        let options = &mut self.search.options;
        let flag = match index {
            0 => &mut options.case_sensitive,
            1 => &mut options.whole_word,
            _ => &mut options.regex,
        };
        *flag = !*flag;
        self.search_changed(&self.query.read(cx).value(), cx);
        cx.notify();
    }

    fn content_search_key(
        &mut self,
        key: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if key.modifiers.control || key.modifiers.alt || key.modifiers.platform {
            return false;
        }
        let nav = &self.area_focus.navigation;
        let matches = &self.search.contents.matches;
        let viewport = &nav["project-results"];
        let scrolling = viewport.is_focused(window);
        let option = SEARCH_OPTIONS
            .iter()
            .position(|id| nav[id].is_focused(window));
        let active = self
            .search
            .focused_match
            .filter(|&i| i < matches.len() && nav["contents-match"].is_focused(window));
        if key.key == "tab" {
            if self.current().is_none() {
                return true;
            }
            // Distinguish the tab stop from the highlighted match. The search
            // input's arrows change the latter, even after tabbing through rows.
            let overflow = !matches.is_empty() && self.menu_scroll.max_offset().y > px(1.);
            let list_stop = 1 + SEARCH_OPTIONS.len();
            let row_start = list_stop + usize::from(overflow);
            let count = row_start + self.search.rendered_matches;
            let current = option
                .map(|i| i + 1)
                .or_else(|| active.map(|i| i + row_start))
                .unwrap_or(if scrolling && overflow { list_stop } else { 0 });
            let next = (current + if key.modifiers.shift { count - 1 } else { 1 }) % count;
            self.search.focused_match = next.checked_sub(row_start);
            if next == 0 {
                self.query.update(cx, |q, cx| q.focus(window, cx));
            } else if let Some(row) = self.search.focused_match {
                nav["contents-match"].focus(window, cx);
                self.reveal_content_match(row, true);
            } else if next == list_stop {
                viewport.focus(window, cx);
            } else {
                nav[SEARCH_OPTIONS[next - 1]].focus(window, cx);
            }
            cx.notify();
            return true;
        }
        if scrolling {
            if Self::dialog_scroll_key(&self.menu_scroll, &key.key, key.modifiers.shift) {
                self.reveal_file_scrollbar(cx);
                cx.notify();
            }
            return true;
        }
        if let Some(i) = option {
            if matches!(key.key.as_str(), "enter" | "space") {
                self.toggle_search_option(i, cx);
            }
            return true;
        }
        if let Some(i) = active {
            if matches!(key.key.as_str(), "enter" | "space") {
                if !self.search.loading() {
                    let hit = &matches[i];
                    self.act(Act::Jump(hit.path.clone(), hit.line), window, cx);
                }
            } else if Self::dialog_scroll_key(&self.menu_scroll, &key.key, key.modifiers.shift) {
                self.reveal_file_scrollbar(cx);
                cx.notify();
            }
            return true;
        }
        if matches!(key.key.as_str(), "up" | "down") && !matches.is_empty() {
            let count = matches.len();
            self.cursor = (self.cursor + if key.key == "up" { count - 1 } else { 1 }) % count;
            if self.cursor >= self.search.rendered_matches {
                self.extend_search_results(self.cursor + MATCH_BATCH, cx);
                self.menu_scroll.scroll_to_item(self.cursor);
            } else {
                self.reveal_content_match(self.cursor, false);
            }
            cx.notify();
            return true;
        }
        self.query_menu_key(&key.key, window, cx)
    }

    fn reveal_content_match(&self, row: usize, tab: bool) {
        let list = &self.menu_scroll;
        let Some(bounds) = list.bounds_for_item(row) else {
            return;
        };
        let view = list.bounds();
        let mut offset = list.offset();
        let top = view.top() + px(32.);
        let bottom = view.bottom() - px(24.).min((view.size.height - px(60.)).max(px(0.)));
        // Each entry ends with a 28px button and can start with a heading.
        let y = bounds.bottom() + offset.y;
        if tab && (y > view.bottom() || y - px(28.) < view.top()) {
            // The row has an 8px scroll margin above it.
            offset.y += view.top() + view.size.height / 2. + px(18.) - y;
        } else if y > bottom {
            offset.y -= y - bottom;
        } else if y - px(28.) < top {
            offset.y += top + px(28.) - y;
        }
        offset.y = offset.y.clamp(-list.max_offset().y, px(0.));
        list.set_offset(offset);
    }

    pub(in crate::ui) fn search_shortcut(
        &mut self,
        key: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let child = matches!(self.menu, Some(Menu::Files | Menu::Contents));
        if child && key.key == "escape" {
            let query = std::mem::take(&mut self.search.return_query);
            self.switch_search_dialog(Menu::Palette, window, cx);
            if !query.is_empty() {
                self.query
                    .update(cx, |q, cx| q.set_value(query, window, cx));
                cx.defer_in(window, |this, _, cx| {
                    if this.menu == Some(Menu::Palette) {
                        this.menu_navigated = true;
                        cx.notify();
                    }
                });
            }
            return true;
        }
        if self.menu == Some(Menu::Contents) && self.content_search_key(key, window, cx) {
            return true;
        }
        if self.menu == Some(Menu::Files)
            && !key.modifiers.control
            && !key.modifiers.platform
            && !key.modifiers.alt
        {
            let list = &self.area_focus.navigation["project-results"];
            let in_list = list.is_focused(window);
            if key.key == "tab" {
                // Keep both tab directions inside the modal, even if the
                // query has no results or the list fits without scrolling.
                if !in_list
                    && self.menu_scroll.max_offset().y > px(1.)
                    && !self.search.visible.is_empty()
                {
                    list.focus(window, cx);
                } else if self.current().is_some() {
                    self.query.update(cx, |input, cx| input.focus(window, cx));
                }
                cx.notify();
                return true;
            }
            if in_list {
                // With focus on the viewport, arrows scroll without changing
                // which file will be selected when focus returns to Search.
                let before = self.menu_scroll.offset();
                if Self::dialog_scroll_key(&self.menu_scroll, &key.key, key.modifiers.shift) {
                    if self.menu_scroll.offset() != before {
                        self.reveal_file_scrollbar(cx);
                    }
                    cx.notify();
                }
                return true;
            }
            if !key.modifiers.shift && matches!(key.key.as_str(), "home" | "end") {
                self.cursor = usize::MAX;
                self.move_menu_selection(key.key == "end", cx);
                cx.notify();
                // Let the editor move its caret as well.
                return false;
            }
            if self.query_menu_key(&key.key, window, cx) {
                return true;
            }
        }
        if self.finding_thread() && key.modifiers.modified() {
            match self.bound_command(&shortcuts::chord(key), window, cx) {
                Some("palette.open") => self.show_menu(Menu::Palette, window, cx),
                Some("settings.open") => self.act(Act::Settings("General"), window, cx),
                _ => return false,
            }
            return true;
        }
        let palette_submenu = self.in_palette_submenu();
        if !key.modifiers.modified()
            || !(child
                || self.menu == Some(Menu::Palette)
                || palette_submenu
                || (self.menu.is_none() && self.welcome))
        {
            return false;
        }
        let command = self.bound_command(&shortcuts::chord(key), window, cx);
        let Some((_, target)) = [
            ("files.open", Menu::Files),
            ("files.search", Menu::Contents),
            ("palette.open", Menu::Palette),
        ]
        .into_iter()
        .find(|(id, _)| command == Some(*id)) else {
            return false;
        };
        if self.menu == Some(target) || (target == Menu::Palette && palette_submenu) {
            self.act(Act::Dismiss, window, cx);
        } else {
            self.switch_search_dialog(target, window, cx);
        }
        true
    }

    // The palette and its search pages share one return target. Keep it
    // through Back and the shortcuts that switch pages within the dialog.
    fn switch_search_dialog(&mut self, target: Menu, window: &mut Window, cx: &mut Context<Self>) {
        let origin = self
            .area_focus
            .palette_return
            .take()
            .filter(|_| self.menu.is_some());
        self.act(Act::Dismiss, window, cx);
        self.show_menu(target, window, cx);
        if origin.is_some() {
            self.area_focus.palette_return = origin;
        }
    }

    pub(super) fn search_items(&self, menu: Menu) -> Vec<Item> {
        if self.search.owner != self.search_owner() || self.search.loading() {
            return vec![];
        }
        if menu == Menu::Files {
            return self
                .search
                .visible
                .iter()
                .map(|&index| {
                    let path = &self.search.files[index];
                    Item {
                        icon: "file",
                        title: path
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned(),
                        hint: path.display().to_string(),
                        action: Act::Work(WorkspaceAction::Read(path.clone())),
                    }
                })
                .collect();
        }
        self.search
            .contents
            .matches
            .iter()
            .map(|hit| Item {
                icon: "file",
                title: String::new(),
                hint: String::new(),
                action: Act::Jump(hit.path.clone(), hit.line),
            })
            .collect()
    }
}

impl Workspace {
    fn reveal_file_scrollbar(&mut self, cx: &mut Context<Self>) {
        self.search.hide_bar = Some(cx.spawn(async move |weak, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(420))
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.search.hide_bar = None;
                cx.notify();
            });
        }));
    }

    pub(super) fn file_search_results(
        &self,
        list: Stateful<Div>,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let focus = &self.area_focus.navigation["project-results"];
        let handle = self.menu_scroll.clone();
        let focused = focus.is_focused(window) && window.last_input_was_keyboard();
        let overflow = handle.max_offset().y > px(1.);
        let scroll = handle.clone();
        col()
            .id("file-search-viewport")
            .hover_listener_mode(HoverListenerMode::InputModalityIndependent)
            .on_hover(cx.listener(|this, inside: &bool, _, cx| {
                this.search.list_hovered = *inside;
                if !*inside {
                    this.reveal_file_scrollbar(cx);
                }
                cx.notify();
            }))
            .relative()
            .min_h_0()
            .child(
                list.track_focus(focus)
                    .when(overflow, |s| s.pr(px(14.)))
                    .on_scroll(cx.listener(|_, _, _, cx| cx.notify())),
            )
            .child(
                canvas(
                    |_, _, _| (),
                    move |_, _, window, _| {
                        if overflow != (scroll.max_offset().y > px(1.)) {
                            window.on_next_frame(|w, _| w.refresh());
                        }
                    },
                )
                .absolute()
                .inset_0(),
            )
            .when(!focused, |s| {
                s.child(settings::scroll_fade(handle.clone(), self.bg()))
            })
            .when(focused, |s| {
                s.child(
                    div()
                        .absolute()
                        .inset(px(1.))
                        .rounded_t(px(11.))
                        .border_2()
                        .border_color(self.settings_accent()),
                )
            })
            .when(
                overflow && (self.search.list_hovered || self.search.hide_bar.is_some()),
                |s| {
                    let view = handle.bounds().size;
                    let range = handle.max_offset().y;
                    let track = (view.height - px(16.)).max(px(0.));
                    let length = ((track + px(4.)) * (view.height / (view.height + range)))
                        .round()
                        .max(px(17.));
                    s.child(
                        div()
                            .absolute()
                            .top(px(8.))
                            .bottom(px(8.))
                            .right(px(1.))
                            .w(px(6.))
                            .child(
                                settings::settings_scrollbar(&handle)
                                    .scroll_size(size(view.width, track + range))
                                    .styles(|s| {
                                        s.thumb(|t| t.min_length(length))
                                            .thumb_hover(|t| t.min_length(length))
                                            .thumb_active(|t| t.min_length(length))
                                    })
                                    .viewport_from_layout(),
                            ),
                    )
                },
            )
    }

    pub(super) fn search_controls(&self, narrow: bool, above: bool, cx: &Context<Self>) -> Div {
        let options = self.search.options;
        let mut controls = row()
            .h(px(30.))
            .gap(px(2.))
            .p(px(2.))
            .border_1()
            .border_color(self.edge())
            .rounded(px(8.))
            .bg(self.over().opacity(0.12));
        for (i, (label, title, active)) in [
            ("Aa", "Match case", options.case_sensitive),
            ("ab", "Match whole word", options.whole_word),
            (".*", "Use regular expression", options.regex),
        ]
        .into_iter()
        .enumerate()
        {
            let trigger = SEARCH_OPTIONS[i];
            let button = row()
                .id(("contents-option", i))
                .track_focus(&self.area_focus.navigation[trigger])
                .focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
                .aria_label(title)
                .justify_center()
                .h(px(24.))
                .w(px(if narrow { 36.4 } else { 38.8 }))
                .rounded(px(6.))
                .text_size(px(if narrow { 12. } else { 14. }))
                .text_color(if active { self.fg() } else { self.dim() })
                .when(active, |s| s.bg(self.over()))
                .when(!active, |s| {
                    s.hover(|s| s.bg(self.over().opacity(0.44)).text_color(self.fg()))
                })
                .on_mouse_down(MouseButton::Left, |_, window, cx| {
                    cx.stop_propagation();
                    window.prevent_default();
                })
                .on_click(cx.listener(move |this, _, w, cx| {
                    cx.stop_propagation();
                    this.query.update(cx, |q, cx| q.focus(w, cx));
                    this.toggle_search_option(i, cx);
                }))
                .child(
                    div()
                        .font_family(self.code_font().to_owned())
                        .line_height(px(if narrow { 16. } else { 20. }))
                        .when(i == 1, |s| {
                            s.relative().child(
                                div()
                                    .absolute()
                                    .bottom(px(if narrow { 1. } else { 2. }))
                                    .w_full()
                                    .h(px(2.))
                                    .bg(if active { self.fg() } else { self.dim() }),
                            )
                        })
                        .child(label),
                );
            controls = controls.child(self.with_hint(button, trigger, title.to_owned(), above, cx));
        }
        controls
    }

    pub(super) fn file_result_label(&self, name: &str, path: &str, query: &str) -> Div {
        let name = panels::path_label(name);
        let path = panels::path_label(path);
        let name_hits = highlight_ranges(&name, query);
        // When the basename matches, the path repeats those exact letters.
        // Only use directory characters when the filename alone won't match.
        let path_hits = if let Some(folder) = path.strip_suffix(&name)
            && !name_hits.is_empty()
        {
            name_hits
                .iter()
                .map(|r| r.start + folder.len()..r.end + folder.len())
                .collect()
        } else {
            highlight_ranges(&path, query)
        };
        let highlight = |text: String, ranges: Vec<Range<usize>>| {
            StyledText::new(text).with_highlights(ranges.into_iter().map(|range| {
                (
                    range,
                    HighlightStyle {
                        color: Some(self.fg().into()),
                        font_weight: Some(FontWeight::SEMIBOLD),
                        ..Default::default()
                    },
                )
            }))
        };
        row()
            .flex_1()
            .min_w_0()
            .gap(px(6.))
            .font_weight(FontWeight::NORMAL)
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .when(!query.is_empty(), |s| s.text_color(self.dim()))
                    .child(highlight(name, name_hits)),
            )
            .child(
                small()
                    .max_w(relative(0.45))
                    .min_w_0()
                    .flex_none()
                    .truncate()
                    .text_color(if query.is_empty() {
                        self.dim().opacity(0.72)
                    } else {
                        self.dim()
                    })
                    .child(highlight(path, path_hits)),
            )
    }

    pub(super) fn file_search_empty(&self, cx: &App) -> Div {
        let typed = !self.query.read(cx).value().trim().is_empty();
        let message = self.search.error.clone().unwrap_or_else(|| {
            match (self.current().is_some(), self.search.loading(), typed) {
                (false, _, _) => "Open a project to search its files.",
                (_, true, true) => "Searching workspace files…",
                (_, true, false) => "Indexing workspace files…",
                (_, false, true) => "No matching files.",
                (_, false, false) => "No files found.",
            }
            .to_string()
        });
        row()
            .h(px(100.))
            .justify_center()
            .text_color(self.dim())
            .child(message)
    }

    fn content_heading(&self, path: &Path, count: usize) -> Div {
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let parent = path
            .parent()
            .unwrap_or_else(|| Path::new(""))
            .display()
            .to_string();
        row()
            .h(px(32.))
            .line_height(px(16.))
            .px(px(12.))
            .gap(px(8.))
            .bg(self.surface())
            .text_size(px(12.))
            .child(panels::file_icon(path, 14., !self.state.options.light))
            .child(div().font_weight(weight()).child(name))
            .child(
                div()
                    .flex_1()
                    .truncate()
                    .text_color(self.dim())
                    .child(parent),
            )
            .child(
                row()
                    .flex_none()
                    .h(px(18.))
                    .px(px(6.))
                    .rounded_full()
                    .text_size(px(10.))
                    .text_color(self.dim())
                    .bg(self.over())
                    .child(count.to_string()),
            )
    }

    pub(super) fn content_search_results(&self, cx: &Context<Self>) -> Div {
        let matches = &self.search.contents.matches;
        let mut panel = col().flex_1().min_h_0();
        let loading = self.search.loading();
        let mut totals = HashMap::<&Path, usize>::new();
        for hit in matches {
            *totals.entry(&hit.path).or_default() += 1;
        }
        let searched = !self.query.read(cx).value().trim().is_empty();
        if self.current().is_some() && searched {
            let error = self.search.error.is_some() || self.search.contents.invalid_regex;
            let count = matches.len();
            let total = totals.len();
            let label = if loading {
                "Searching…".to_owned()
            } else if let Some(error) = &self.search.error {
                error.clone()
            } else if self.search.contents.invalid_regex {
                "Invalid regular expression".to_owned()
            } else {
                let plus = if self.search.contents.truncated {
                    "+"
                } else {
                    ""
                };
                let results = if count == 1 && plus.is_empty() {
                    "result"
                } else {
                    "results"
                };
                let files = if total == 1 { "file" } else { "files" };
                format!("{count}{plus} {results} in {total} {files}")
            };
            let spinner = if loading {
                let glyph = icon("loader-circle").size(px(12.)).text_color(self.dim());
                Some(if cx.reduce_motion() {
                    glyph.into_any_element()
                } else {
                    glyph
                        .with_animation(
                            "content-search-spin",
                            Animation::new(std::time::Duration::from_millis(800)).repeat(),
                            |glyph, phase| {
                                glyph.with_transformation(Transformation::rotate(radians(
                                    phase * std::f32::consts::TAU,
                                )))
                            },
                        )
                        .into_any_element()
                })
            } else {
                None
            };
            panel = panel.child(
                row()
                    .flex_none()
                    .h(px(36.))
                    .px(px(12.))
                    .gap(px(8.))
                    .text_size(px(12.))
                    .text_color(if error && !loading {
                        rgb(0xe7000b)
                    } else {
                        self.dim()
                    })
                    .border_b_1()
                    .border_color(self.edge())
                    .children(spinner)
                    .child(label),
            );
        }
        if matches.is_empty() {
            let empty_message = if self.current().is_none() {
                Some("Open a project to search its files.")
            } else if !searched {
                Some("Type to search across your project.")
            } else if !loading && self.search.error.is_none() {
                Some("No results found.")
            } else {
                None
            };
            return panel.child(
                row()
                    .flex_1()
                    .justify_center()
                    .text_color(self.dim())
                    .when_some(empty_message, |r, message| r.child(message)),
            );
        }
        let mut list = col()
            .id("project-matches")
            .track_focus(&self.area_focus.navigation["project-results"])
            .focus_visible(|s| s.rounded_t(px(11.)).shadow(self.inset_focus_ring(1.)))
            .when(cfg!(target_os = "linux"), |s| s.line_height(px(40.)))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.menu_scroll)
            .pt(px(8.))
            .pb(px(16.));
        let mut previous = None;
        let mut pinned = None;
        let highlight = self.scheme_color("accent", rgb(0x3265f5)).opacity(0.25);
        let rendered = self.search.rendered_matches;
        let has_more = rendered < matches.len();
        for (index, hit) in matches.iter().take(rendered).enumerate() {
            let mut item = col().w_full().flex_none();
            let path = hit.path.as_path();
            if previous != Some(path) {
                let count = totals[path];
                if let Some(entry) = self.menu_scroll.bounds_for_item(index) {
                    let y =
                        entry.top() + self.menu_scroll.offset().y - self.menu_scroll.bounds().top();
                    if y < px(0.) {
                        let height = px(count.min(rendered - index) as f32 * 28.);
                        pinned = Some((path, count, (y + height).min(px(0.))));
                    }
                }
                item = item
                    .when(previous.is_some(), |s| s.mt(px(8.)))
                    .child(self.content_heading(path, count));
                previous = Some(path);
            }
            let syntax = &Theme::global(cx).highlight_theme.style.syntax;
            let ink = self
                .search
                .syntax
                .get(index)
                .into_iter()
                .flatten()
                .filter_map(|(range, token)| Some((range.clone(), syntax.style(token)?)));
            let text = result_text(
                &hit.text,
                combine_highlights(
                    ink,
                    hit.ranges
                        .iter()
                        .filter(|range| hit.text.get((*range).clone()).is_some())
                        .map(|range| {
                            (
                                range.clone(),
                                HighlightStyle {
                                    background_color: Some(highlight.into()),
                                    ..Default::default()
                                },
                            )
                        }),
                ),
            );
            let match_row = if loading {
                row()
                    .id(format!("file-match-{index}"))
                    .flex_none()
                    .whitespace_nowrap()
                    .cursor_default()
            } else {
                self.button_base(
                    format!("file-match-{index}"),
                    Act::Jump(path.to_owned(), hit.line),
                    cx,
                )
            };
            list = list.child(
                item.child(
                    match_row
                        .justify_start()
                        .gap(px(12.))
                        .w_full()
                        .h(px(28.))
                        .px(px(12.))
                        .rounded_none()
                        .font_family(self.code_font().to_owned())
                        .text_size(px(12.))
                        .line_height(px(15.))
                        .font_weight(FontWeight::NORMAL)
                        .when(self.search.focused_match == Some(index), |s| {
                            s.track_focus(&self.area_focus.navigation["contents-match"])
                                .focus_visible(|s| {
                                    s.rounded(px(5.)).shadow(self.project_focus_outline())
                                })
                        })
                        .when(self.cursor == index, |s| {
                            s.bg(self.project_form_selection())
                        })
                        .on_mouse_move(cx.listener(move |this, _, _, cx| {
                            if this.cursor != index {
                                this.cursor = index;
                                cx.notify();
                            }
                        }))
                        .child(
                            div()
                                .w(px(40.))
                                .flex_none()
                                .text_right()
                                .text_color(self.dim().opacity(0.70))
                                .child(hit.line.to_string()),
                        )
                        .child(div().min_w_0().flex_1().truncate().child(text)),
                ),
            );
        }
        if has_more {
            list = list.child(div().h(px(32.)).flex_none());
        }
        let handle = self.menu_scroll.clone();
        let scroll = handle.clone();
        let owner = cx.weak_entity();
        let range = handle.max_offset().y;
        let view = handle.bounds().size;
        let bar = range > px(1.) && (self.search.list_hovered || self.search.hide_bar.is_some());
        panel.child(
            col()
                .relative()
                .flex_1()
                .min_h_0()
                .overflow_hidden()
                .id("content-viewport")
                .hover_listener_mode(HoverListenerMode::InputModalityIndependent)
                .on_hover(cx.listener(|this, inside: &bool, _, cx| {
                    this.search.list_hovered = *inside;
                    if !*inside {
                        this.reveal_file_scrollbar(cx);
                    }
                    cx.notify();
                }))
                .child(list.on_scroll(cx.listener(|_, _, _, cx| cx.notify())))
                .child(
                    canvas(
                        |_, _, _| (),
                        move |_, _, window, _| {
                            let end = scroll.max_offset().y;
                            // Include the 32px loading sentinel and bottom padding.
                            if has_more && end + scroll.offset().y <= px(40.) {
                                window.on_next_frame(move |_, cx| {
                                    let _ = owner.update(cx, |this, cx| {
                                        if this.menu == Some(Menu::Contents)
                                            && this.search.rendered_matches == rendered
                                            && this.menu_scroll.max_offset().y
                                                + this.menu_scroll.offset().y
                                                <= px(40.)
                                        {
                                            this.extend_search_results(rendered + MATCH_BATCH, cx);
                                        }
                                    });
                                });
                            } else if range != end || view != scroll.bounds().size {
                                window.on_next_frame(|w, _| w.refresh());
                            }
                        },
                    )
                    .absolute()
                    .inset_0(),
                )
                .when_some(pinned, |s, (path, count, y)| {
                    s.child(
                        self.content_heading(path, count)
                            .absolute()
                            .left_0()
                            .right_0()
                            .top(y)
                            .occlude(),
                    )
                })
                .when(
                    self.area_focus.keyboard_hint != Some("project-results"),
                    |s| s.child(settings::scroll_fade(handle.clone(), self.bg())),
                )
                .when(bar, |s| {
                    let track = (view.height - px(16.)).max(px(0.));
                    let length = ((track + px(4.)) * (view.height / (view.height + range)))
                        .round()
                        .max(px(17.));
                    s.child(
                        div()
                            .absolute()
                            .top(px(8.))
                            .bottom(px(8.))
                            .right(px(1.))
                            .w(px(6.))
                            .child(
                                settings::settings_scrollbar(&handle)
                                    .scroll_size(size(view.width, track + range))
                                    .viewport_from_layout()
                                    .styles(|s| {
                                        s.thumb(|t| t.min_length(length))
                                            .thumb_hover(|t| t.min_length(length))
                                            .thumb_active(|t| t.min_length(length))
                                    }),
                            ),
                    )
                }),
        )
    }
}
