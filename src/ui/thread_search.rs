// The sidebar filters conversations in place and clears when opening a result.
// Its query survives opening an unrelated palette or the in-thread Find bar.
use super::*;
use std::time::Duration;
use unicode_normalization::UnicodeNormalization;

mod ranking;

fn save_json(path: &std::path::Path, value: &impl serde::Serialize) -> anyhow::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
        let file = tempfile::NamedTempFile::new_in(dir)?;
        serde_json::to_writer(file.as_file(), value)?;
        file.persist(path)?;
    }
    Ok(())
}

pub(super) struct ThreadSearch {
    pub input: Entity<InputState>,
    input_focus: FocusHandle,
    cached_value: SharedString,
    pub usage: ranking::Usage,
    compact: bool,
    drawer_open: bool,
    selected: Option<Id>,
    hits: Vec<MessageMatch>,
    search: Option<Task<()>>,
    request: Option<u64>,
    error: bool,
    pub(super) scroll: ScrollHandle,
    history: Vec<String>,
    history_file: PathBuf,
    history_trigger: FocusHandle,
    clear: FocusHandle,
    history_cursor: Option<usize>,
    history_nav: menus::MenuNavigation,
    history_scroll: ScrollHandle,
    anchor: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
}

pub(super) fn fold(text: &str) -> String {
    text.to_lowercase()
        .nfd()
        .filter(|ch| !matches!(*ch, '\u{0300}'..='\u{036f}'))
        .collect()
}

impl ThreadSearch {
    pub(in crate::ui) fn fingerprint(&self, window: &Window) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.cached_value.hash(&mut h);
        self.input_focus.is_focused(window).hash(&mut h);
        self.history_trigger.is_focused(window).hash(&mut h);
        self.clear.is_focused(window).hash(&mut h);
        self.compact.hash(&mut h);
        self.drawer_open.hash(&mut h);
        self.selected.hash(&mut h);
        self.hits.len().hash(&mut h);
        self.request.hash(&mut h);
        self.error.hash(&mut h);
        self.history.len().hash(&mut h);
        self.history_cursor.hash(&mut h);
        h.finish()
    }

    pub(super) fn history_open(&self) -> bool {
        self.history_cursor.is_some()
    }

    pub fn new(client: &Client, window: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Search"));
        let input_focus = input.read(cx).focus_handle(cx);
        cx.subscribe(&input, |this, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let value = input.read(cx).value();
                this.thread_search.cached_value = value.clone();
                this.thread_search
                    .changed(value.trim().to_owned(), cx);
            }
            cx.notify();
        })
        .detach();
        let dir = client.recovery_dir.parent().unwrap_or(&client.recovery_dir);
        let history_file = dir.join("thread-search-history.json");
        let mut history: Vec<String> = std::fs::read(&history_file)
            .ok()
            .and_then(|data| serde_json::from_slice(&data).ok())
            .unwrap_or_default();
        history.retain(|s| !s.trim().is_empty());
        history.truncate(10);
        Self {
            input,
            input_focus,
            cached_value: SharedString::default(),
            usage: ranking::Usage::load(dir.join("thread-visits.json")),
            compact: window.viewport_size().width < px(768.),
            drawer_open: false,
            selected: None,
            hits: vec![],
            search: None,
            request: None,
            error: false,
            scroll: Default::default(),
            history,
            history_file,
            history_trigger: cx.focus_handle().tab_stop(true),
            clear: cx.focus_handle().tab_stop(true),
            history_cursor: None,
            history_nav: Default::default(),
            history_scroll: Default::default(),
            anchor: Default::default(),
        }
    }

    fn changed(&mut self, query: String, cx: &mut Context<Workspace>) {
        let state = self;
        state.selected = None;
        state.history_cursor = None;
        state.hits.clear();
        state.error = false;
        state.request = None;
        state.scroll.set_offset(Point::default());
        state.search = (!query.is_empty()).then(|| {
            cx.spawn(async move |weak, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(140))
                    .await;
                let _ = weak.update(cx, |this, cx| {
                    if this.thread_search.input.read(cx).value().trim() != query {
                        return;
                    }
                    let request = this.client.send(Request::SearchMessages(query)).ok();
                    this.thread_search.request = request;
                    this.thread_search.error = request.is_none();
                    this.thread_search.search = None;
                    cx.notify();
                });
            })
        });
    }

    pub fn receive(&mut self, serial: Option<u64>, event: &api::Event, threads: &[Thread]) -> bool {
        if matches!(event, api::Event::Disconnected(_)) && self.request.take().is_some() {
            self.error = true;
        }
        if serial.is_none() || serial != self.request {
            return matches!(event, api::Event::MessageMatches(..));
        }
        self.request = None;
        if let api::Event::MessageMatches(_, hits) = event {
            self.hits.clone_from(hits);
            self.usage.rank_messages(&mut self.hits, threads, None);
        } else {
            self.error = true;
        }
        true
    }

    pub fn active(&self, _cx: &App) -> bool {
        !self.cached_value.trim().is_empty()
    }

    fn remember(&mut self, cx: &App) {
        let query = self.input.read(cx).value().trim().to_owned();
        if query.is_empty() || self.history.first() == Some(&query) {
            return;
        }
        self.history.retain(|q| q != &query);
        self.history.insert(0, query);
        self.history.truncate(10);
        if let Err(e) = self.persist() {
            eprintln!("Could not save recent searches. {e}");
        }
    }

    pub(super) fn cancel_filter(&mut self, w: &mut Window, cx: &mut Context<Workspace>) {
        if self.input.read(cx).focus_handle(cx).is_focused(w) {
            self.remember(cx);
            self.replace(String::new(), w, cx);
        }
    }

    fn persist(&self) -> anyhow::Result<()> {
        save_json(&self.history_file, &self.history)
    }

    fn clear_query(&mut self, w: &mut Window, cx: &mut Context<Workspace>) {
        self.cached_value = SharedString::default();
        self.changed(String::new(), cx);
        self.input.update(cx, |i, cx| {
            i.set_value("", w, cx);
        });
    }

    fn replace(&mut self, value: String, w: &mut Window, cx: &mut Context<Workspace>) {
        // Programmatic input changes need the same reset as typed queries.
        self.cached_value = value.clone().into();
        self.changed(value.trim().to_owned(), cx);
        self.input.update(cx, |i, cx| {
            i.set_value(value, w, cx);
            i.focus(w, cx);
        });
    }
}

struct ResultRow<'a> {
    thread: &'a Thread,
    matched: Option<&'a MessageMatch>,
}

impl Workspace {
    // Crossing the desktop breakpoint remounts Search. The drawer has its
    // own visibility preference, independent of the full-width sidebar.
    pub(super) fn update_sidebar_layout(
        &mut self,
        compact: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.thread_search.compact == compact {
            return;
        }
        // Both sidebar layouts keep an open draft frozen at its value on
        // mount. Typing alone must not move the other rows or jump numbers.
        self.selected_draft_preview = self
            .current()
            .filter(|t| t.unsent)
            .and_then(|t| self.draft_preview(t).map(|label| (t.id, label)));
        let state = &mut self.thread_search;
        state.compact = compact;
        if compact {
            self.sidebar_drawer = state.drawer_open;
        } else {
            state.drawer_open = self.sidebar_drawer;
            self.sidebar_drawer = false;
        }
        self.thread_hint = Default::default();
        if !self.sidebar_drawer
            && (state.input_focus.is_focused(window)
                || state.history_trigger.is_focused(window)
                || state.clear.is_focused(window)
                || state.history_cursor.is_some())
        {
            self.focus.focus(window, cx);
        }
        state.changed(String::new(), cx);
        if !state.cached_value.is_empty() {
            state.cached_value = SharedString::default();
            state
                .input
                .update(cx, |input, cx| input.set_value("", window, cx));
        }
    }

    fn sidebar_matches(&self, _cx: &App) -> Vec<ResultRow<'_>> {
        let state = &self.thread_search;
        let query = fold(state.cached_value.trim());
        if query.is_empty() {
            return vec![];
        }
        let mut titles = Vec::new();
        let mut content = HashMap::new();
        let filter = menus::PaletteQuery::thread_filter(&query);
        let mut misses = Vec::new();
        for t in self.state.threads.iter().filter(|t| {
            !t.unsent
                && !t.side_chat
                && t.section != Section::Archived
                && self.in_project_scope(t.project)
        }) {
            content.insert(t.id, t);
            let title = fold(&t.title);
            let mut fields = Vec::new();
            if let Some(project) = t.project {
                fields.push(fold(self.group_label(project)));
            }
            if let Some(branch) = self.thread_branch(t) {
                fields.push(fold(branch));
            }
            for p in &t.linked_pulls {
                fields.push(fold(&format!(
                    "#{} {} {}",
                    p.number, p.title, p.head_ref_name
                )));
            }
            if let Some(score) = filter.score(&title, &fields, false) {
                titles.push((score, t));
            } else if filter.matches_thread_id(t.id) {
                titles.push((600, t));
            } else {
                misses.push((t, title, fields));
            }
        }
        let typos = titles.is_empty();
        let interior = !query.starts_with('"') && query.chars().count() >= 4;
        for (t, title, fields) in misses {
            if typos && let Some(score) = filter.score(&title, &fields, true) {
                titles.push((score, t));
            } else if interior && title.contains(&query) {
                titles.push((300, t));
            }
        }
        // Only exclude titles that fit in the list from the message results.
        let time = now();
        titles.sort_by_cached_key(|(score, t)| {
            std::cmp::Reverse(state.usage.title_key(t, *score, time, None))
        });
        titles.truncate(50);
        for (_, t) in &titles {
            content.remove(&t.id);
        }
        titles
            .into_iter()
            .map(|(_, thread)| ResultRow {
                thread,
                matched: None,
            })
            .chain(state.hits.iter().filter_map(|m| {
                Some(ResultRow {
                    thread: *content.get(&m.thread)?,
                    matched: Some(m),
                })
            }))
            .collect()
    }

    fn choose_search_thread(
        &mut self,
        id: Id,
        hit: Option<(Id, String)>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.thread_search.remember(cx);
        self.thread_search.clear_query(w, cx);
        if let Some((message, query)) = hit {
            self.open_message_match(id, message, query, w, cx);
        } else {
            self.act(Act::Open(id), w, cx);
        }
    }

    pub(super) fn open_message_match(
        &mut self,
        id: Id,
        message: Id,
        query: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let already_open = self.selected == Some(id);
        self.act(Act::Open(id), w, cx);
        if self.selected == Some(id) {
            self.act(Act::Menu(Menu::FindHere), w, cx);
            self.find.target = Some(message);
            self.query.update(cx, |input, cx| {
                input.set_value(query.clone(), w, cx);
                if already_open {
                    input.focus(w, cx);
                    input.select_all(w, cx);
                }
            });
            self.find_in_thread(&query, false);
            if !already_open {
                self.focus_composer(w, cx);
            }
        }
    }

    fn recent_action(&mut self, idx: usize, w: &mut Window, cx: &mut Context<Self>) {
        let state = &mut self.thread_search;
        let value = state.history.get(idx).cloned().unwrap_or_else(|| {
            state.history.clear();
            if let Err(e) = state.persist() {
                self.toast = Some(format!("Could not clear search history. {e}"));
            }
            String::new()
        });
        state.replace(value, w, cx);
        cx.notify();
    }

    fn open_search_history(&mut self, start: usize, w: &mut Window, cx: &mut Context<Self>) {
        let state = &mut self.thread_search;
        state.history_nav = Default::default();
        state.history_cursor = Some(start);
        state.history_scroll.set_offset(Point::default());
        if start == state.history.len() {
            state.history_scroll.scroll_to_item(start);
        }
        self.focus.focus(w, cx);
        cx.notify();
    }

    pub(super) fn sidebar_search_key(
        &mut self,
        k: &Keystroke,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.settings.is_some()
            || self.welcome
            || (self.menu.is_some() && !self.finding_thread())
        {
            return false;
        }
        let key = k.key.as_str();
        if self.input_menu_key(key, &self.thread_search.input.clone(), w, cx) {
            return true;
        }
        if self.thread_search.history_open() {
            match self.bound_command(&shortcuts::chord(k), w, cx) {
                // The history popup owns its keyboard session. Global
                // dialogs replace it, while panel shortcuts stay inactive.
                Some("palette.open" | "settings.open") => {
                    self.thread_search.history_cursor = None;
                    return false;
                }
                Some("rightPanel.toggle" | "rightPanel.toggleMaximized") => return true,
                _ => {}
            }
        }
        let state = &mut self.thread_search;
        if let Some(pos) = state.history_cursor {
            let labels = state
                .history
                .iter()
                .map(String::as_str)
                .chain(["Clear search history"])
                .collect::<Vec<_>>();
            if let Some(next) = state.history_nav.next(k, pos, &labels) {
                state.history_cursor = Some(next);
                if next < labels.len() {
                    state.history_scroll.scroll_to_item(next);
                }
            } else {
                match key {
                    "tab" if !k.modifiers.shift => {
                        // Forward Tab continues after the trigger. Dismissing
                        // or going backwards restores the search input.
                        state.history_cursor = None;
                        state.history_trigger.focus(w, cx);
                        w.focus_next(cx);
                    }
                    "escape" | "tab" => {
                        state.history_cursor = None;
                        state.input.update(cx, |s, cx| s.focus(w, cx));
                    }
                    "enter" | "space" if pos < labels.len() => self.recent_action(pos, w, cx),
                    _ => return false,
                }
            }
            cx.notify();
            return true;
        }
        let recent = state.history_trigger.is_focused(w);
        let clear = state.clear.is_focused(w);
        if (recent || clear) && !k.modifiers.control && !k.modifiers.alt && !k.modifiers.platform {
            match key {
                "tab" if k.modifiers.shift && (recent || state.history.is_empty()) => {
                    state.input.update(cx, |input, cx| {
                        input.focus(w, cx);
                        input.select_all(w, cx);
                    });
                }
                "tab" if k.modifiers.shift => w.focus_prev(cx),
                "tab" => w.focus_next(cx),
                "enter" | "space" if clear => {
                    state.remember(cx);
                    state.replace(String::new(), w, cx);
                }
                "enter" | "space" | "down" if recent => self.open_search_history(0, w, cx),
                "up" if recent => {
                    let last = state.history.len();
                    self.open_search_history(last, w, cx);
                }
                _ => return false,
            }
            cx.notify();
            return true;
        }
        let input = state.input.read(cx);
        if !input.focus_handle(cx).is_focused(w) || input.is_composing() {
            return false;
        }
        match key {
            "escape" if state.active(cx) => {
                state.cancel_filter(w, cx);
            }
            "enter" | "up" | "down" => {
                let rows = self.sidebar_matches(cx);
                if rows.is_empty() {
                    if key == "enter" {
                        self.thread_search.remember(cx);
                    }
                    return true;
                }
                let index = rows
                    .iter()
                    .position(|r| Some(r.thread.id) == self.thread_search.selected)
                    .unwrap_or_default();
                if key == "enter" {
                    let item = &rows[index];
                    self.choose_search_thread(
                        item.thread.id,
                        item.matched.map(|m| (m.message, m.query.clone())),
                        w,
                        cx,
                    );
                } else {
                    let idx = (index + if key == "down" { 1 } else { rows.len() - 1 }) % rows.len();
                    self.thread_search.selected = Some(rows[idx].thread.id);
                    self.thread_search.scroll.scroll_to_item(idx);
                }
            }
            _ => return false,
        }
        cx.notify();
        true
    }

    pub(super) fn thread_search_box(&self, w: &Window, cx: &Context<Self>) -> Stateful<Div> {
        let state = &self.thread_search;
        let focused = state.input_focus.is_focused(w)
            || state.history_trigger.is_focused(w)
            || state.clear.is_focused(w);
        let bg = self.scheme_color(
            "over",
            rgb(if self.state.options.light {
                0xededed
            } else if self.sidebar_drawer {
                0x252525
            } else {
                0x161616
            }),
        );
        let history = state.history_cursor.is_some();
        let anchor = state.anchor.clone();
        row()
            .id("thread-search")
            .flex_1()
            .min_w_0()
            .mr(px(4.))
            .h(px(32.))
            .rounded(px(6.))
            .px(px(8.))
            .gap(px(8.))
            .text_color(self.dim())
            .cursor_text()
            .hover(move |s| s.bg(bg))
            .when(
                focused || (history && anchor.get().contains(&w.mouse_position())),
                |s| s.bg(bg),
            )
            .when(focused, |s| {
                s.shadow(vec![BoxShadow {
                    color: self
                        .scheme_color("accent", rgb(0x346bf1))
                        .opacity(0.7)
                        .into(),
                    spread_radius: px(1.),
                    offset: Point::default(),
                    blur_radius: px(0.),
                    inset: true,
                }])
            })
            .on_click(cx.listener(|this, _, w, cx| {
                this.thread_search.input.update(cx, |q, cx| q.focus(w, cx))
            }))
            .child(icon("search"))
            .when(
                self.selected_labels.is_some() && state.cached_value.is_empty(),
                |s| {
                    s.relative().child(
                        div()
                            .absolute()
                            .left(px(32.))
                            .font_weight(weight())
                            .child(self.desktop_label(self.tr("Search"))),
                    )
                },
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .relative()
                    .top(px(1.))
                    .ml(px(-10.))
                    .mr(px(-14.))
                    .child(
                        self.editable_input(&state.input, cx)
                            .appearance(false)
                            .bordered(false)
                            .aria_label("Search threads")
                            .text_size(px(14.))
                            .font_weight(weight())
                            .w_full(),
                    ),
            )
            .when(!state.history.is_empty(), |s| {
                s.child(
                    row()
                        .id("recent-searches")
                        .track_focus(&state.history_trigger)
                        .focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
                        .relative()
                        .flex_none()
                        .size(px(20.))
                        .rounded(px(4.))
                        .justify_center()
                        .cursor_pointer()
                        .aria_label("Recent searches")
                        .when(history, |s| s.bg(self.over()).text_color(self.fg()))
                        .hover(|s| s.bg(self.over()))
                        .on_click(cx.listener(|this, _, w, cx| {
                            cx.stop_propagation();
                            this.open_search_history(usize::MAX, w, cx);
                        }))
                        .child(
                            canvas(
                                move |bounds, w, _| {
                                    // Resizing a drawer moves the trigger after
                                    // we have already positioned its popup.
                                    if anchor.replace(bounds) != bounds && history {
                                        w.on_next_frame(|w, _| w.refresh());
                                    }
                                },
                                |_, _, _, _| {},
                            )
                            .absolute()
                            .inset_0(),
                        )
                        .child(icon("history").size(px(12.))),
                )
            })
            .when(state.active(cx), |s| {
                s.child(
                    row()
                        .id("clear-search")
                        .track_focus(&state.clear)
                        .focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
                        .size(px(20.))
                        .rounded(px(4.))
                        .flex_none()
                        .justify_center()
                        .aria_label("Clear thread search")
                        .cursor_pointer()
                        .hover(|s| s.bg(self.over()))
                        .on_click(cx.listener(|this, _, w, cx| {
                            cx.stop_propagation();
                            this.thread_search.remember(cx);
                            this.thread_search.replace(String::new(), w, cx);
                            cx.notify();
                        }))
                        .child(icon("x").size(px(12.))),
                )
            })
    }

    pub(super) fn thread_history_popup(&self, w: &Window, cx: &Context<Self>) -> Option<Div> {
        let state = &self.thread_search;
        let current = state.history_cursor?;
        let anchor = state.anchor.get();
        let top = anchor.bottom() + px(4.);
        let viewport = w.viewport_size();
        let narrow = viewport.width < px(640.);
        let font_size = px(if narrow { 16. } else { 14. });
        let row_height = px(if narrow { 32. } else { 28. });
        let max_height = (viewport.height - top - px(3.)).max(px(0.));
        let scroll = row_height * (state.history.len() + 1) as f32 + px(19.) > max_height;
        let labels = state
            .history
            .iter()
            .map(String::as_str)
            .chain(["Clear search history"]);
        // The popup is measured before the workspace applies its font.
        let mut style = w.text_style();
        style.font_family = self
            .preference(
                "interface-font",
                if cfg!(target_os = "macos") {
                    ".SystemUIFont"
                } else {
                    "Inter Variable"
                },
            )
            .to_owned()
            .into();
        let width = labels
            .clone()
            .map(|label| {
                let run = style.to_run(label.len());
                let text = label.replace(['\r', '\n'], " ");
                let line = w
                    .text_system()
                    .shape_line(text.into(), font_size, &[run], None);
                line.width.ceil() + px(if scroll { 32. } else { 26. })
            })
            .fold(px(160.), Pixels::max)
            .min((viewport.width - px(32.)).max(px(0.)));
        let left = if anchor.right() >= width + px(5.) {
            anchor.right() - width
        } else if anchor.left() + width + px(5.) <= viewport.width {
            anchor.left()
        } else {
            px(5.)
        };
        let mut popup = col()
            .id("query-history")
            .w_full()
            .text_size(font_size)
            .max_h(max_height)
            .track_scroll(&state.history_scroll)
            .overflow_y_scroll()
            .p(px(4.))
            .when(scroll, |s| s.pr(px(10.)))
            .bg(self.surface())
            .border_1()
            .border_color(self.fg().opacity(0.12))
            .rounded(px(8.))
            .shadow_lg()
            .on_click(|_, _, cx| cx.stop_propagation());
        for (idx, query) in labels.enumerate() {
            let clear = idx == state.history.len();
            popup = popup.child(
                col()
                    .flex_none()
                    .when(clear, |s| {
                        s.child(div().my(px(4.)).mx(px(8.)).h(px(1.)).bg(self.edge()))
                    })
                    .child(
                        row()
                            .id(("recent", idx))
                            .flex_none()
                            .h(row_height)
                            .rounded(px(4.))
                            .px(px(8.))
                            .cursor_pointer()
                            .when(idx == current, |s| s.bg(self.over()))
                            .on_mouse_move(cx.listener(move |this, _, _, cx| {
                                if this.thread_search.history_cursor != Some(idx) {
                                    this.thread_search.history_cursor = Some(idx);
                                    cx.notify();
                                }
                            }))
                            .on_click(cx.listener(move |this, _, w, cx| {
                                cx.stop_propagation();
                                this.recent_action(idx, w, cx);
                            }))
                            .child(div().min_w_0().truncate().child(query.to_owned())),
                    ),
            );
        }
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, w, cx| {
                        this.thread_search.history_cursor = None;
                        this.thread_search.input.update(cx, |i, cx| i.focus(w, cx));
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .absolute()
                        .occlude()
                        .left(left)
                        .top(top)
                        .w(width)
                        .child(popup)
                        .when(scroll, |s| {
                            s.child(settings::settings_scrollbar(&state.history_scroll))
                        })
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()),
                ),
        )
    }
}

impl Workspace {
    pub(super) fn search_snippet(&self, hit: &MessageMatch, query: &str) -> StyledText {
        let style = HighlightStyle {
            font_weight: Some(FontWeight::SEMIBOLD),
            color: Some(self.fg().into()),
            ..Default::default()
        };
        StyledText::new(hit.excerpt.clone()).with_highlights(
            hit.snippet_ranges(query)
                .into_iter()
                .map(|range| (range, style)),
        )
    }

    pub(super) fn thread_results(&self, w: &Window, cx: &Context<Self>) -> Stateful<Div> {
        let state = &self.thread_search;
        let results = self.sidebar_matches(cx);
        let mut list = col()
            .id("thread-results")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&state.scroll)
            .px(px(8.))
            .gap(px(1.));
        if results.is_empty() {
            let status = if state.error {
                "Couldn't search thread messages"
            } else if state.request.is_some() || state.search.is_some() {
                "Searching thread messages…"
            } else {
                "No threads found"
            };
            return list.child(
                small()
                    .pt(px(24.))
                    .line_height(px(16.))
                    .text_center()
                    .text_color(self.dim())
                    .child(status),
            );
        }
        let active = results
            .iter()
            .find(|r| Some(r.thread.id) == state.selected)
            .unwrap_or(&results[0])
            .thread
            .id;
        let hover = self.scheme_color(
            "over",
            rgb(if self.state.options.light {
                0xe8e8e8
            } else if self.sidebar_drawer {
                0x2c2c2c
            } else {
                0x1e1e1e
            }),
        );
        let dim = self.dim();
        let fg = self.fg();
        let pointer = if self.sidebar_drawer && !self.state.options.light {
            self.scheme_color("over", rgb(0x252525))
        } else {
            self.over()
        };
        let query = state.cached_value.clone();
        for result in results {
            let t = result.thread;
            let id = t.id;
            let lit = id == active || self.selected == Some(id);
            let muted = !lit && t.section == Section::Settled;
            let age = (now() - t.updated).max(0);
            let when = match age {
                0..60 => "now".to_owned(),
                60..3600 => format!("{}m", age / 60),
                3600..86400 => format!("{}h", age / 3600),
                _ => format!("{}d", age / 86400),
            };
            let hit = result.matched.map(|m| (m.message, m.query.clone()));
            let mut details = col().flex_1().min_w_0().child(
                row()
                    .gap(px(10.))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .when(t.section != Section::Settled, |s| s.font_weight(weight()))
                            .child(t.title.clone()),
                    )
                    .child(
                        small()
                            .flex_none()
                            .min_w(px(32.))
                            .text_right()
                            .text_color(dim.opacity(0.55))
                            .child(when),
                    ),
            );
            if let Some(m) = result.matched {
                let user = matches!(m.role, api::Role::User);
                details = details.child(
                    row()
                        .gap(px(3.))
                        .text_size(px(12.))
                        .line_height(px(16.))
                        .child(
                            div()
                                .flex_none()
                                .text_color(if user { rgb(0x6098ff) } else { rgb(0x06d6a0) })
                                .child(if user { "You:" } else { "Agent:" }),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_color(dim.opacity(0.85))
                                .child(self.search_snippet(m, &query)),
                        ),
                );
            }
            let item = row()
                .id(format!("sidebar-result-{id}"))
                .w_full()
                .flex_none()
                .h(px(if result.matched.is_some() { 44. } else { 36. }))
                .px(px(10.))
                .gap(px(10.))
                .rounded(px(6.))
                .font_weight(FontWeight::NORMAL)
                .cursor_pointer()
                .when(lit, |s| s.bg(hover))
                .when(!lit, |s| s.hover(|s| s.bg(pointer).text_color(fg)))
                .text_color(if muted { dim.opacity(0.64) } else { fg })
                .on_mouse_move(cx.listener(move |this, _, _, cx| {
                    if this.thread_search.selected != Some(id) {
                        this.thread_search.selected = Some(id);
                        cx.notify();
                    }
                }))
                .on_click(cx.listener(move |this, _, w, cx| {
                    this.choose_search_thread(id, hit.clone(), w, cx)
                }))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, _, w, cx| this.act(Act::Menu(Menu::Thread(id)), w, cx)),
                )
                .child(
                    self.badge_variant(t.project, 16., muted)
                        .when(muted, |s| s.opacity(0.4)),
                )
                .child(details);
            list = list.child(self.with_thread_hint(item, t, w, cx));
        }
        // Keyboard selection scrolls the row to the visible edge. Keep the
        // padding below it scrollable, and fade only where more content exists.
        let scroll = state.scroll.clone();
        let background = self.scheme_color(
            "sidebar",
            rgb(if self.state.options.light {
                0xfafafa
            } else if self.sidebar_drawer {
                0x121212
            } else {
                0x000000
            }),
        );
        col()
            .id("thread-results-viewport")
            .relative()
            .flex_1()
            .min_h_0()
            .mb(px(-4.))
            .child(list.pb(px(8.)))
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, w, _| {
                        let y = -scroll.offset().y;
                        for (top, hidden) in [(true, y), (false, scroll.max_offset().y - y)] {
                            let height = hidden.min(px(12.)).min(bounds.size.height / 2.);
                            if height <= px(0.) {
                                continue;
                            }
                            let y = if top {
                                bounds.top()
                            } else {
                                bounds.bottom() - height
                            };
                            w.paint_quad(fill(
                                Bounds::new(
                                    point(bounds.left(), y),
                                    size(bounds.size.width, height),
                                ),
                                linear_gradient(
                                    if top { 0. } else { 180. },
                                    linear_color_stop(background.opacity(0.), 0.),
                                    linear_color_stop(background, 1.),
                                ),
                            ));
                        }
                    },
                )
                .absolute()
                .inset_0(),
            )
    }
}
