// A search stays mounted while the user compares the matching conversations.
// Focusing an empty field shows the recent searches in place of the thread list.
use super::*;
use std::time::Duration;
use unicode_normalization::UnicodeNormalization;

mod hosts;
mod ranking;
pub(in crate::ui) use hosts::Matches;

pub(in crate::ui) struct SearchCarry {
    query: SharedString,
    selected: Option<(EntityId, Id)>,
    history: Vec<String>,
}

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
    selected: Option<(EntityId, Id)>,
    matches: Matches,
    routes: HashMap<u64, hosts::Destination>,
    search: Option<Task<()>>,
    pub(super) scroll: ScrollHandle,
    history: Vec<String>,
    history_file: PathBuf,
    clear_history: FocusHandle,
    clear: FocusHandle,
    history_cursor: Option<usize>,
    history_in_toolbar: bool,

    history_scroll: ScrollHandle,
}

pub(super) fn fold(text: &str) -> String {
    text.to_lowercase()
        .nfd()
        .filter(|ch| !matches!(*ch, '\u{0300}'..='\u{036f}'))
        .collect()
}

impl ThreadSearch {
    pub(in crate::ui) fn carry(&self) -> SearchCarry {
        SearchCarry {
            query: self.cached_value.clone(),
            selected: self.selected,
            history: self.history.clone(),
        }
    }

    pub(in crate::ui) fn restore(
        &mut self,
        carry: SearchCarry,
        w: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        self.history = carry.history;
        if self.cached_value != carry.query {
            self.cached_value = carry.query;
            self.input
                .update(cx, |q, cx| q.set_value(self.cached_value.clone(), w, cx));
        }
        self.changed(self.cached_value.trim().to_string(), cx);
        self.selected = carry.selected;
    }

    pub(in crate::ui) fn fingerprint(&self, window: &Window) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.cached_value.hash(&mut h);
        self.input_focus.is_focused(window).hash(&mut h);
        self.clear_history.is_focused(window).hash(&mut h);
        self.clear.is_focused(window).hash(&mut h);
        self.compact.hash(&mut h);
        self.drawer_open.hash(&mut h);
        self.selected.hash(&mut h);
        self.matches.hits.len().hash(&mut h);
        self.matches.pending.len().hash(&mut h);
        self.matches.failed.hash(&mut h);
        self.search.is_some().hash(&mut h);
        self.history.len().hash(&mut h);
        self.history_cursor.hash(&mut h);
        self.history_in_toolbar.hash(&mut h);
        h.finish()
    }

    pub(super) fn show_history(&self, w: &Window) -> bool {
        !self.history.is_empty()
            && self.cached_value.trim().is_empty()
            && (self.input_focus.is_focused(w)
                || self.clear_history.is_focused(w)
                || self.history_in_toolbar)
    }

    pub fn new(client: &Client, window: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Search"));
        let input_focus = input.read(cx).focus_handle(cx);
        let clear_history = cx.focus_handle().tab_stop(true);
        for focus in [&input_focus, &clear_history] {
            cx.on_focus(focus, window, |_, _, cx| cx.notify()).detach();
            cx.on_blur(focus, window, |this, w, cx| {
                this.update_history_focus(w, cx)
            })
            .detach();
        }
        cx.subscribe(&input, |this, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let value = input.read(cx).value();
                this.thread_search.cached_value = value.clone();
                this.thread_search.changed(value.trim().to_owned(), cx);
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
            usage: ranking::Usage::load(if client.remote {
                client
                    .local_state_path("thread-visits")
                    .with_extension("json")
            } else {
                dir.join("thread-visits.json")
            }),
            compact: window.viewport_size().width < px(768.),
            drawer_open: false,
            selected: None,
            matches: Matches::default(),
            routes: HashMap::new(),
            search: None,
            scroll: Default::default(),
            history,
            history_file,
            clear_history,
            clear: cx.focus_handle().tab_stop(true),
            history_cursor: None,
            history_in_toolbar: false,

            history_scroll: Default::default(),
        }
    }

    fn changed(&mut self, query: String, cx: &mut Context<Workspace>) {
        let state = self;
        state.selected = None;
        state.history_cursor = None;
        state.matches = Matches::default();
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
                    this.thread_search.matches = this.start_message_search(query, false, cx);
                    this.thread_search.search = None;
                    cx.notify();
                });
            })
        });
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
    owner: &'a Workspace,
    thread: &'a Thread,
    matched: Option<&'a MessageMatch>,
}

impl Workspace {
    pub(in crate::ui) fn update_history_focus(&mut self, w: &Window, cx: &mut Context<Self>) {
        let state = &mut self.thread_search;
        state.history_in_toolbar = !state.history.is_empty()
            && state.cached_value.trim().is_empty()
            && (self.area_focus.project_filter.is_focused(w)
                || self.area_focus.navigation["square-pen"].is_focused(w));
        if !state.show_history(w) {
            state.history_cursor = None;
        }
        cx.notify();
    }

    pub(in crate::ui) fn refresh_thread_search(&mut self, cx: &mut Context<Self>) {
        if self.thread_search.active(cx) {
            let query = self.thread_search.cached_value.trim().to_owned();
            self.thread_search.changed(query, cx);
        }
    }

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
                || state.clear_history.is_focused(window)
                || state.clear.is_focused(window))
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

    fn sidebar_matches<'a>(&'a self, cx: &'a App) -> Vec<ResultRow<'a>> {
        let state = &self.thread_search;
        let query = fold(state.cached_value.trim());
        if query.is_empty() {
            return vec![];
        }
        let mut titles = Vec::new();
        let mut content = HashMap::new();
        let filter = menus::PaletteQuery::thread_filter(&query);
        let mut misses = Vec::new();
        let owners = self
            .search_hosts(cx)
            .into_iter()
            .filter(|owner| owner.sidebar_visible())
            .collect::<Vec<_>>();
        let listed = |owner: &'a Workspace| {
            owner.state.threads.iter().filter(move |t| {
                !t.unsent
                    && !t.side_chat
                    && t.section != Section::Archived
                    && self.in_owner_scope(owner, t.project)
            })
        };
        let hidden =
            sidebar::moved_copies(owners.iter().flat_map(|&o| listed(o).map(move |t| (o, t))));
        for &owner in &owners {
            let host = (owners.len() > 1).then(|| fold(&owner.desktop_host_name(cx)));
            for t in listed(owner).filter(|t| !hidden.contains(&(owner.host_id, t.id))) {
                content.insert((owner.host_id, t.id), (owner, t));
                let title = fold(&t.title);
                let mut fields = Vec::new();
                if let Some(project) = t.project {
                    fields.push(fold(owner.group_label(project)));
                }
                if let Some(host) = &host {
                    fields.push(host.clone());
                }
                if let Some(branch) = owner.thread_branch(t) {
                    fields.push(fold(branch));
                }
                for p in &t.linked_pulls {
                    fields.push(fold(&format!(
                        "#{} {} {}",
                        p.number, p.title, p.head_ref_name
                    )));
                }
                if let Some(score) = filter.score(&title, &fields, false) {
                    titles.push((score, owner, t));
                } else if filter.matches_thread_id(t.id) {
                    titles.push((600, owner, t));
                } else {
                    misses.push((owner, t, title, fields));
                }
            }
        }
        let typos = titles.is_empty();
        let interior = !query.starts_with('"') && query.chars().count() >= 4;
        for (owner, t, title, fields) in misses {
            if typos && let Some(score) = filter.score(&title, &fields, true) {
                titles.push((score, owner, t));
            } else if interior && title.contains(&query) {
                titles.push((300, owner, t));
            }
        }
        let time = now();
        titles.sort_by_cached_key(|(score, owner, t)| {
            std::cmp::Reverse(owner.thread_search.usage.title_key(t, *score, time, None))
        });
        titles.truncate(50);
        for (_, owner, t) in &titles {
            content.remove(&(owner.host_id, t.id));
        }
        titles
            .into_iter()
            .map(|(_, owner, thread)| ResultRow {
                owner,
                thread,
                matched: None,
            })
            .chain(state.matches.hits.iter().filter_map(|hit| {
                let (owner, thread) = *content.get(&(hit.host, hit.message.thread))?;
                Some(ResultRow {
                    owner,
                    thread,
                    matched: Some(&hit.message),
                })
            }))
            .collect()
    }

    fn choose_search_thread(
        &mut self,
        host: EntityId,
        id: Id,
        hit: Option<MessageMatch>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.thread_search.remember(cx);
        self.thread_search.selected = Some((host, id));
        if host != self.host_id {
            let action = hit.map_or(Act::HostThread(host, id), |m| {
                Act::HostMatch(host, Box::new(m))
            });
            self.act(action, w, cx);
        } else if let Some(hit) = hit {
            self.open_message_match(id, hit.message, hit.query, w, cx);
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
        let state = &mut self.thread_search;
        let clear = state.clear.is_focused(w);
        let clear_history = state.clear_history.is_focused(w);
        if key == "tab"
            && state.show_history(w)
            && !k.modifiers.control
            && !k.modifiers.platform
            && !k.modifiers.alt
        {
            let mut order = vec![&state.input_focus];
            if self.area_focus.project_filter.is_rendered(w) {
                order.push(&self.area_focus.project_filter);
            }
            order.extend([
                &self.area_focus.navigation["square-pen"],
                &state.clear_history,
            ]);
            if let Some(i) = order.iter().position(|h| h.is_focused(w)) {
                if k.modifiers.shift && i == 0 {
                    w.focus_prev(cx);
                } else if k.modifiers.shift {
                    order[i - 1].focus(w, cx);
                } else if let Some(next) = order.get(i + 1) {
                    next.focus(w, cx);
                } else {
                    w.focus_next(cx);
                }
                cx.notify();
                return true;
            }
        }
        if (clear || clear_history)
            && !k.modifiers.control
            && !k.modifiers.alt
            && !k.modifiers.platform
        {
            match key {
                "tab" if k.modifiers.shift => {
                    state.input.update(cx, |input, cx| input.focus(w, cx))
                }
                "tab" => w.focus_next(cx),
                "escape" => self.focus.focus(w, cx),
                "enter" | "space" if clear => {
                    state.remember(cx);
                    state.replace(String::new(), w, cx);
                }
                "enter" | "space" => {
                    let count = state.history.len();
                    self.recent_action(count, w, cx);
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
        if state.show_history(w) {
            let count = state.history.len();
            match key {
                "escape" => self.focus.focus(w, cx),
                "down" | "up" => {
                    let index = match (key, state.history_cursor) {
                        ("down", None) => 0,
                        ("down", Some(i)) => (i + 1) % count,
                        (_, i) => (i.unwrap_or(0) + count - 1) % count,
                    };
                    state.history_cursor = Some(index);
                    state.history_scroll.scroll_to_item(index);
                }
                "enter" => {
                    if let Some(index) = state.history_cursor {
                        self.recent_action(index, w, cx);
                    }
                }
                _ => return false,
            }
            cx.notify();
            return true;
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
                    .position(|r| {
                        Some((r.owner.host_id, r.thread.id)) == self.thread_search.selected
                    })
                    .unwrap_or_default();
                if key == "enter" {
                    let item = &rows[index];
                    self.choose_search_thread(
                        item.owner.host_id,
                        item.thread.id,
                        item.matched.cloned(),
                        w,
                        cx,
                    );
                } else {
                    let idx = (index + if key == "down" { 1 } else { rows.len() - 1 }) % rows.len();
                    self.thread_search.selected =
                        Some((rows[idx].owner.host_id, rows[idx].thread.id));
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
        let focused = state.input_focus.is_focused(w) || state.clear.is_focused(w);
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
            .when(focused, |s| s.bg(bg))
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

    pub(super) fn recent_search_rows(&self, cx: &Context<Self>) -> Stateful<Div> {
        let state = &self.thread_search;
        let count = state.history.len();
        let hover = self.sidebar_hover();
        let mut list = col()
            .id("recent-searches")
            .aria_label("Recent searches")
            .flex_1()
            .min_h_0()
            .gap(px(1.))
            .px(px(8.))
            .overflow_y_scroll()
            .track_scroll(&state.history_scroll);
        for (idx, query) in state.history.iter().enumerate() {
            let selected = state.history_cursor == Some(idx);
            list = list.child(
                row()
                    .id(("recent", idx))
                    .w_full()
                    .flex_none()
                    .h(px(32.))
                    .px(px(10.))
                    .gap(px(8.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .text_color(if selected {
                        self.fg()
                    } else {
                        self.fg().opacity(0.78)
                    })
                    .when(selected, |s| s.bg(hover))
                    .on_mouse_down(MouseButton::Left, |_, w, cx| {
                        w.prevent_default();
                        cx.stop_propagation();
                    })
                    .on_mouse_move(cx.listener(move |this, _, _, cx| {
                        if this.thread_search.history_cursor != Some(idx) {
                            this.thread_search.history_cursor = Some(idx);
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |this, _, w, cx| this.recent_action(idx, w, cx)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(broadcast::label(query.clone(), cx)),
                    )
                    .child(icon("arrow-up-left").size(px(14.)).opacity(if selected {
                        1.
                    } else {
                        0.6
                    })),
            );
        }
        list.child(
            row().mt(px(8.)).pl(px(2.)).child(
                row()
                    .id("clear-search-history")
                    .track_focus(&state.clear_history)
                    .cursor_pointer()
                    .flex_none()
                    .h(px(26.))
                    .px(px(8.))
                    .rounded(px(6.))
                    .text_size(px(12.))
                    .text_color(self.dim().opacity(0.75))
                    .focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
                    .hover(move |s| s.bg(hover))
                    .on_mouse_down(MouseButton::Left, |_, w, cx| {
                        w.prevent_default();
                        cx.stop_propagation();
                    })
                    .on_click(cx.listener(move |this, _, w, cx| this.recent_action(count, w, cx)))
                    .child("Clear search history"),
            ),
        )
    }
}

impl Workspace {
    pub(super) fn search_snippet(&self, hit: &MessageMatch, query: &str, cx: &App) -> StyledText {
        let text = broadcast::label(hit.excerpt.clone(), cx);
        if text != hit.excerpt {
            return StyledText::new(text);
        }
        let style = HighlightStyle {
            font_weight: Some(FontWeight::SEMIBOLD),
            color: Some(self.fg().into()),
            ..Default::default()
        };
        StyledText::new(text).with_highlights(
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
            let status = if !state.matches.pending.is_empty() || state.search.is_some() {
                "Searching thread messages…"
            } else if state.matches.failed {
                "Couldn't search thread messages"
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
        let selected = results
            .iter()
            .find(|r| Some((r.owner.host_id, r.thread.id)) == state.selected)
            .unwrap_or(&results[0]);
        let active = (selected.owner.host_id, selected.thread.id);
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
            let owner = result.owner;
            let host = owner.host_id;
            let local = host == self.host_id;
            let lit = (host, id) == active || local && self.selected == Some(id);
            let muted = !lit && t.section == Section::Settled;
            let age = now().saturating_sub(t.activity_at()).max(0);
            let when = match age {
                0..60 => "now".to_owned(),
                60..3600 => format!("{}m", age / 60),
                3600..86400 => format!("{}h", age / 3600),
                _ => format!("{}d", age / 86400),
            };
            let hit = result.matched.cloned();
            let mut details = col().flex_1().min_w_0().child(
                row()
                    .gap(px(10.))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .when(t.section != Section::Settled, |s| s.font_weight(weight()))
                            .child(broadcast::label(t.title.clone(), cx)),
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
                                .child(self.search_snippet(m, &query, cx)),
                        ),
                );
            }
            let item = row()
                .id(format!("sidebar-result-{}-{id}", host.as_u64()))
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
                    if this.thread_search.selected != Some((host, id)) {
                        this.thread_search.selected = Some((host, id));
                        cx.notify();
                    }
                }))
                .on_click(cx.listener(move |this, _, w, cx| {
                    this.choose_search_thread(host, id, hit.clone(), w, cx)
                }))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, _, w, cx| {
                        this.act(
                            Act::Menu(if local {
                                Menu::Thread(id)
                            } else {
                                Menu::HostThread(host, id)
                            }),
                            w,
                            cx,
                        )
                    }),
                )
                .child(
                    owner
                        .badge_variant(t.project, 16., muted)
                        .when(muted, |s| s.opacity(0.4)),
                )
                .child(details);
            let item = item.when(!local, |s| {
                s.aria_label(format!("{} · {}", t.title, owner.desktop_host_name(cx)))
            });
            list = list.child(self.with_thread_hint(item, owner, t, w, cx));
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
