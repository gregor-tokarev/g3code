use super::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

impl Workspace {
    pub(super) fn welcome_section(&self, name: &'static str, controls: Div, narrow: bool) -> Div {
        row()
            .when(narrow, |s| s.flex_col())
            .flex_none()
            .py(px(16.))
            .items_start()
            .border_b_1()
            .border_color(self.settings_line())
            .child(
                div()
                    .w(px(136.))
                    .flex_none()
                    .line_height(px(40.))
                    .text_color(self.dim())
                    .child(name),
            )
            .child(
                controls
                    .flex_1()
                    .min_w_0()
                    .when(narrow, |s| s.flex_none().w_full()),
            )
    }

    pub(super) fn welcome_phone(&self, narrow: bool, cx: &Context<Self>) -> Div {
        let open = self.preferences.discovery.phone;
        let height = px(if narrow { 28. } else { 24. });
        let font = px(if narrow { 14. } else { 12. });
        let step = |number| {
            row().items_start().gap(px(12.)).child(
                div()
                    .flex_none()
                    .w(px(12.))
                    .text_color(self.dim())
                    .child(number),
            )
        };
        col().flex_none().child(row().min_h(px(40.)).py(px(4.)).gap(px(12.))
            .child(row().justify_center().size(px(20.)).flex_none().child(icon("smartphone").size(px(16.)).text_color(self.dim())))
            .child(div().flex_1().min_w_0().font_weight(weight()).child("Mobile app"))
            .child(self.settings_click("phone-setup",cx,|this,_,_| this.preferences.discovery.phone^=true)
                .px(px(7.)).gap(px(4.)).h(height).text_size(font).text_color(self.dim()).font_weight(FontWeight::NORMAL)
                .child(if open {"Hide"}else{"Learn more"})
                .child(icon(if open{"chevron-up"}else{"chevron-down"}).size(px(14.)))))
        .when(open, |s|s.child(row().pt(px(8.)).pb(px(12.)).pl(px(32.)).gap(px(32.))
            .child(col().flex_1().min_w_0().gap(px(20.))
                .child(step("1").child(div().flex_1().min_w_0().child("Scan with your phone to get the app.")))
                .child(step("2").child(col().flex_1().min_w_0().gap(px(8.)).items_start()
                    .child("The mobile app requires the original desktop app and cannot pair with G3 Code.")
                    .child(self.settings_button("phone-connect",cx,|this,_,_|this.preferences.dialog=Some(Dialog::Connect))
                        .h(height).px(px(7.)).text_size(font).child("About G3 Connect")))))
            // This is a store link, not an account token or a login action.
            .child(row().flex_none().justify_center().size(px(136.)).bg(rgb(0xffffff)).rounded(px(8.)).child(mobile_qr()))))
    }
}

// Static QR for https://t3.codes/mobile (version 2, ECC M). There is no pairing token.
fn mobile_qr() -> impl IntoElement {
    const MODULES: [u32; 25] = [
        0b1111111011001011101111111,
        0b1000001001010100101000001,
        0b1011101000111010001011101,
        0b1011101011100110101011101,
        0b1011101010101011001011101,
        0b1000001011000000101000001,
        0b1111111010101010101111111,
        0b0000000011000010100000000,
        0b1000101110111000111111001,
        0b1111010011000111110111010,
        0b0110001111000101010001100,
        0b1100000110010001001100110,
        0b0011111010011000001001111,
        0b1110000111100011100010010,
        0b0001001001000001101111100,
        0b0010010101101011011110110,
        0b1101101010010000111111100,
        0b0000000010001010100010000,
        0b1111111010111010101010000,
        0b1000001001010000100011101,
        0b1011101010001000111111111,
        0b1011101000100111111100111,
        0b1011101001000010011001010,
        0b1000001000101011010111110,
        0b1111111011011111010000111,
    ];
    canvas(
        |_, _, _| (),
        |bounds, _, window, _| {
            for (y, bits) in MODULES.into_iter().enumerate() {
                for x in 0..25 {
                    if bits & (1 << (24 - x)) == 0 {
                        continue;
                    }
                    // Match the 124-pixel SVG with a two-module quiet zone.
                    // Snap shared edges once so fractional widths leave no seams.
                    let edge = |n: usize| px(((n + 2) as f32 * 124. / 29.).round());
                    let origin = bounds.origin + point(edge(x), edge(y));
                    let extent = size(edge(x + 1) - edge(x), edge(y + 1) - edge(y));
                    window.paint_quad(fill(Bounds::new(origin, extent), rgb(0)));
                }
            }
        },
    )
    .size(px(124.))
}

#[derive(Default)]
pub(super) struct Discovery {
    pub(super) from_settings: bool,
    // Opening one missing provider from a chat must not onboard the machine.
    pub(super) from_chat: Option<(String, Option<Id>)>,
    pub(super) importing: Option<u64>,
    pub(super) installs: Vec<String>,
    pub(super) scroll: ScrollHandle,
    list_scroll: ScrollHandle,
    controls: RefCell<HashMap<SharedString, FocusHandle>>,
    reveal: Rc<Cell<bool>>,
    pub(super) scanning: Option<u64>,
    sources: Vec<String>,
    pub(super) projects: Option<Vec<HistoryProject>>,
    selected: HashSet<usize>,
    toggled: HashSet<usize>,
    error: Option<String>,
    truncated: bool,
    hide_usage: bool,
    usage_toggled: bool,
    usage_persisted: bool,
    reviewing: bool,
    phone: bool,
}

impl Discovery {
    pub(super) fn reset_view(&mut self) {
        self.phone = false;
        self.scroll.set_offset(Point::default());
    }

    pub(super) fn advance(&self, reverse: bool, w: &mut Window, cx: &mut App) {
        if reverse {
            w.focus_prev(cx);
        } else {
            w.focus_next(cx);
        }
        let controls = self.controls.borrow();
        if controls.get("privacy").is_some_and(|h| h.is_focused(w)) {
            self.scroll.scroll_to_bottom();
        } else if controls.get("all").is_some_and(|h| h.is_focused(w)) {
            self.scroll.set_offset(Point::default());
        }
        self.reveal.set(true);
    }

    pub(super) fn control(&self, id: &SharedString, cx: &App) -> FocusHandle {
        self.controls
            .borrow_mut()
            .entry(id.clone())
            .or_insert_with(|| cx.focus_handle().tab_stop(true))
            .clone()
    }

    pub(super) fn reveal_control(&self, id: &SharedString, handle: FocusHandle, view: Div) -> Div {
        let reveal = self.reveal.clone();
        let list = (id.starts_with("history-entry-")
            || id.starts_with("import-folder-")
            || id.starts_with("review-folder-"))
        .then(|| self.list_scroll.clone());
        let scroll = self.scroll.clone();
        view.on_children_prepainted(move |bounds, w, _| {
            if !reveal.get() || !handle.is_focused(w) {
                return;
            }
            reveal.set(false);
            let Some(rect) = bounds.first() else { return };
            let mut top = rect.top() - px(10.);
            let mut bottom = rect.bottom() + px(10.);
            for area in list.iter().chain([&scroll]) {
                let viewport = area.bounds();
                let dy =
                    (viewport.top() - top).max(px(0.)) + (viewport.bottom() - bottom).min(px(0.));
                if dy != px(0.) {
                    let offset = area.offset();
                    area.set_offset(point(offset.x, offset.y + dy));
                    top += dy;
                    bottom += dy;
                    w.refresh();
                }
            }
        })
    }

    fn defaults(&self, existing: &[Project], fallback: bool) -> HashSet<usize> {
        let Some(rows) = &self.projects else {
            return HashSet::new();
        };
        let fresh = rows
            .iter()
            .enumerate()
            .filter(|(_, p)| !existing.iter().any(|q| q.path == p.folder));
        let recent: HashSet<_> = fresh
            .clone()
            .filter(|(_, p)| {
                p.git && p.sessions.len() >= 3 && (0..=30 * 86400).contains(&(now() - p.latest))
            })
            .map(|(i, _)| i)
            .collect();
        if !fallback || !recent.is_empty() {
            return recent;
        }
        let all_new: HashSet<_> = fresh.map(|(i, _)| i).collect();
        if all_new.is_empty() {
            (0..rows.len()).collect()
        } else {
            all_new
        }
    }

    pub(super) fn start_label(&self, existing: &[Project]) -> String {
        if self.importing.is_some() {
            return "Importing…".into();
        }
        if self.selected.is_empty() {
            return if self.from_settings {
                "Done".into()
            } else {
                "Start".into()
            };
        }
        let added = self
            .projects
            .iter()
            .flatten()
            .enumerate()
            .filter(|(i, p)| {
                self.selected.contains(i) && !existing.iter().any(|q| q.path == p.folder)
            })
            .count();
        match added {
            0 if self.from_settings => "Import threads".into(),
            0 => "Import threads and start".into(),
            1 if self.from_settings => "Import 1 project".into(),
            1 => "Import 1 project and start".into(),
            n if self.from_settings => format!("Import {n} projects"),
            n => format!("Import {n} projects and start"),
        }
    }
}

impl Workspace {
    pub(in crate::ui) fn review_projects(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_open_projects() {
            self.temporary_notice(
                "Import requires file read and thread operation permissions.".into(),
                cx,
            );
            return;
        }
        self.act(Act::Welcome, window, cx);
        self.preferences.discovery = Discovery {
            from_settings: true,
            reviewing: true,
            ..Default::default()
        };
        self.preferences
            .discovery
            .control(&"welcome-back".into(), cx)
            .focus(window, cx);
        self.find_projects();
    }

    pub(super) fn cancel_welcome_to_settings(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.preferences.discovery.importing.is_some() {
            return;
        }
        self.welcome = false;
        self.preferences.discovery = Default::default();
        self.preferences.more = false;
        self.preferences.install = None;
        self.preferences.codex_login = None;
        self.act(Act::Settings("Projects"), window, cx);
    }

    pub(super) fn refresh_welcome_projects(&mut self) {
        let from_settings = self.preferences.discovery.from_settings;
        let discovery = &mut self.preferences.discovery;
        discovery.projects = None;
        discovery.sources.clear();
        discovery.selected.clear();
        discovery.toggled.clear();
        discovery.error = None;
        discovery.truncated = false;
        if from_settings {
            self.find_projects();
        }
    }

    fn history_sources(&self) -> Vec<String> {
        ["Claude", "Codex", "Pi"]
            .into_iter()
            .filter(|&name| {
                self.state
                    .providers
                    .iter()
                    .any(|p| p.driver_name() == name && self.welcome_agent_enabled(&p.name))
            })
            .map(str::to_owned)
            .collect()
    }

    pub(super) fn persist_usage_preference(&mut self) {
        let d = &self.preferences.discovery;
        if d.from_settings || d.usage_persisted {
            return;
        }
        if self.state.options.onboarded && self.pref_on("usage.reviewed", false) && !d.usage_toggled
        {
            return;
        }
        let sources = self.history_sources();
        if sources.is_empty() {
            return;
        }
        let allow = !d.hide_usage;
        for source in sources {
            self.state
                .options
                .preferences
                .insert(format!("usage.show.{source}"), allow.to_string());
        }
        self.state
            .options
            .preferences
            .insert("usage.reviewed".into(), "true".into());
        self.preferences.discovery.usage_persisted = true;
        self.save_settings();
    }

    fn find_with_usage_preference(&mut self) {
        self.persist_usage_preference();
        self.find_projects();
    }

    fn find_projects(&mut self) {
        if !self.can_open_projects() {
            self.preferences.discovery.error =
                Some("This connection cannot import session history.".into());
            return;
        }
        let sources = self.history_sources();
        let discovery = &mut self.preferences.discovery;
        if discovery.scanning.is_some() || discovery.importing.is_some() {
            return;
        }
        discovery.sources = sources.clone();
        discovery.error = None;
        match self.client.send(Request::ScanHistory(sources)) {
            Ok(serial) => discovery.scanning = Some(serial),
            Err(err) => discovery.error = Some(err.to_string()),
        }
    }

    pub(super) fn start_welcome(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let discovery = &mut self.preferences.discovery;
        if discovery.importing.is_some() {
            return;
        }
        let sessions: Vec<_> = discovery
            .projects
            .iter()
            .flatten()
            .enumerate()
            .filter(|(i, _)| discovery.selected.contains(i))
            .flat_map(|(_, p)| p.sessions.iter().copied())
            .collect();
        if sessions.is_empty() {
            if discovery.from_settings {
                self.cancel_welcome_to_settings(w, cx);
            } else {
                self.finish_welcome(w, cx);
            }
            return;
        }
        match self.client.send(Request::ImportHistory {
            sources: discovery.sources.clone(),
            sessions,
        }) {
            Ok(serial) => discovery.importing = Some(serial),
            Err(err) => discovery.error = Some(err.to_string()),
        }
    }

    pub(in crate::ui) fn discovery_reply(
        &mut self,
        serial: Option<u64>,
        event: &api::Event,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let discovery = &mut self.preferences.discovery;
        if matches!(event, api::Event::Disconnected(_)) {
            discovery.scanning = None;
            discovery.importing = None;
            return false;
        }
        let Some(serial) = serial else { return false };
        if discovery.scanning == Some(serial) {
            discovery.scanning = None;
            match event {
                api::Event::SessionProjects(items, truncated) => {
                    discovery.projects = Some(items.clone());
                    discovery.truncated = *truncated;
                    discovery.selected = discovery.defaults(&self.state.projects, false);
                }
                api::Event::Error(err) => discovery.error = Some(err.clone()),
                _ => discovery.error = Some("Could not check projects.".into()),
            }
            return true;
        }
        if discovery.importing != Some(serial) {
            return false;
        }
        discovery.importing = None;
        match event {
            api::Event::HistoryImported {
                first_project,
                imported,
                skipped,
            } => {
                self.finish_welcome(w, cx);
                if let Some(id) = *first_project {
                    // Start from this project's defaults. A saved conversation
                    // behind setup may use a provider that has since signed out.
                    self.leave_conversation(true);
                    self.new_thread(Some(id), w, cx);
                }
                if *skipped > 0 {
                    self.toast = Some(format!(
                        "Imported {imported} conversations. Skipped {skipped} unavailable sessions."
                    ));
                } else if *imported > 0 {
                    let noun = if *imported == 1 { "thread" } else { "threads" };
                    self.temporary_notice(format!("Imported {imported} {noun}"), cx);
                }
            }
            api::Event::Error(err) => discovery.error = Some(err.clone()),
            _ => discovery.error = Some("Could not import projects.".into()),
        }
        true
    }

    fn import_check(&self, selected: bool, partial: bool, id: &str, w: &Window) -> Div {
        let focused = w.last_input_was_keyboard()
            && self
                .preferences
                .discovery
                .controls
                .borrow()
                .get(id)
                .is_some_and(|h| h.is_focused(w));
        row()
            .flex_none()
            .justify_center()
            .size(px(16.))
            .rounded(px(4.))
            .border_1()
            .border_color(if selected && !partial {
                self.settings_accent()
            } else {
                self.scheme_color(
                    "edge",
                    if self.state.options.light {
                        self.edge()
                    } else {
                        rgb(0x303030)
                    },
                )
            })
            .bg(if selected && !partial {
                self.settings_accent()
            } else {
                self.scheme_color(
                    "surface",
                    if self.state.options.light {
                        self.surface()
                    } else {
                        rgb(0x090909)
                    },
                )
            })
            .when(focused, |s| {
                s.relative().child(
                    div()
                        .absolute()
                        .inset(px(-1.))
                        .rounded(px(4.))
                        .border_2()
                        .border_color(self.settings_accent())
                        .child(
                            div()
                                .size_full()
                                .rounded(px(2.))
                                .border_1()
                                .border_color(self.bg()),
                        ),
                )
            })
            .when(selected || partial, |s| {
                s.child(
                    icon(if partial { "minus" } else { "check" })
                        .size(px(12.))
                        .text_color(if partial { self.dim() } else { rgb(0xffffff) }),
                )
            })
    }

    fn import_meta(&self, items: &[&HistoryProject], nested: bool) -> Div {
        let count: usize = items.iter().map(|r| r.sessions.len()).sum();
        let age = now() - items.iter().map(|r| r.latest).max().unwrap_or_default();
        let when = match age {
            ..60 => "now".to_owned(),
            60..3600 => format!("{}m", age / 60),
            3600..86400 => format!("{}h", age / 3600),
            _ => format!("{}d", age / 86400),
        };
        row()
            .flex_none()
            .gap(px(4.))
            .text_color(self.dim())
            .text_size(px(12.))
            .children(["Claude", "Codex", "Pi"].map(|name| {
                row().w(px(16.)).justify_center().when(
                    !nested && items.iter().any(|r| r.sources.iter().any(|s| s == name)),
                    |el| el.child(self.agent_logo(name, 12., true).opacity(0.6)),
                )
            }))
            .child(div().w(px(40.)).text_right().child(count.to_string()))
            .child(div().w(px(36.)).text_right().child(when))
    }

    fn import_row(
        &self,
        i: usize,
        item: &HistoryProject,
        nested: bool,
        w: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let folder = item.folder.display().to_string();
        let filename = item
            .folder
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let prefix = folder
            .strip_suffix(&filename)
            .unwrap_or_default()
            .to_owned();
        let (dir_prefix, sep) = if let Some(stripped) = prefix.strip_suffix(['/', '\\']) {
            let sep = &prefix[stripped.len()..];
            (stripped.to_owned(), sep.to_owned())
        } else {
            (prefix, String::new())
        };
        let label = item
            .repository
            .as_ref()
            .map_or_else(|| filename.clone(), |r| r.label.clone());
        let selected = self.preferences.discovery.selected.contains(&i);
        let mut line = row().flex_1().min_w_0().gap(px(8.)).overflow_hidden();
        if !nested {
            line = line.child(
                div()
                    .min_w(px(26.))
                    .truncate()
                    .font_weight(weight())
                    .child(label),
            );
        }
        if nested || item.repository.is_some() {
            line = line.child(
                row()
                    .min_w_0()
                    .font_family(if cfg!(target_os = "macos") {
                        "Menlo"
                    } else {
                        "DejaVu Sans Mono"
                    })
                    .text_size(px(if nested { 12. } else { 11. }))
                    .when(!nested, |s| s.text_color(self.dim()))
                    .when(!dir_prefix.is_empty(), |s| {
                        s.child(div().min_w_0().truncate().child(dir_prefix))
                    })
                    .when(!sep.is_empty(), |s| s.child(div().flex_none().child(sep)))
                    .child(div().flex_none().max_w_full().truncate().child(filename)),
            );
        }
        self.settings_click(format!("history-entry-{i}"), cx, move |this, _, _| {
            let d = &mut this.preferences.discovery;
            if d.importing.is_none() && !d.selected.remove(&i) {
                d.selected.insert(i);
            }
        })
        .tab_index(0)
        .aria_label(folder.clone())
        .line_height(px(if nested { 16. } else { 20. }))
        .w_full()
        .h(px(if nested { 28. } else { 32. }))
        .px(px(8.))
        .when(nested, |s| s.pl(px(32.)))
        .gap(px(10.))
        .font_weight(FontWeight::NORMAL)
        .child(self.import_check(selected, false, &format!("history-entry-{i}"), w))
        .child(line)
        .child(self.import_meta(&[item], nested))
        .tooltip(move |w, cx| kit::component::tooltip::Tooltip::new(folder.clone()).build(w, cx))
    }

    fn import_list(&self, items: &[HistoryProject], w: &Window, cx: &Context<Self>) -> Div {
        let d = &self.preferences.discovery;
        let mut groups: Vec<Vec<usize>> = Vec::new();
        let mut repos = HashMap::new();
        let mut other = vec![];
        for (i, project) in items.iter().enumerate() {
            if !project.git {
                other.push(i);
                continue;
            }
            let pos = project.repository.as_ref().map_or(groups.len(), |repo| {
                *repos.entry(&repo.key).or_insert(groups.len())
            });
            if pos == groups.len() {
                groups.push(Vec::new());
            }
            groups[pos].push(i);
        }
        if !other.is_empty() {
            groups.push(other);
        }
        let mut list = col()
            .id("history-projects")
            .track_scroll(&d.list_scroll)
            .when(cfg!(target_os = "linux"), |s| s.line_height(px(40.)))
            .overflow_y_scroll()
            .max_h(px(320.))
            .gap(px(2.))
            .pr(px(12.));
        for group in groups {
            let i = group[0];
            if group.len() == 1 && items[i].git {
                list = list.child(self.import_row(i, &items[i], false, w, cx));
                continue;
            }
            let name = items[i]
                .repository
                .as_ref()
                .map_or_else(|| "Other folders".to_string(), |r| r.label.clone());
            let open = items[i].git ^ d.toggled.contains(&i);
            let n = group.iter().filter(|id| d.selected.contains(id)).count();
            let all = n == group.len();
            let keys = group.clone();
            let meta = if items[i].git {
                self.import_meta(&group.iter().map(|&j| &items[j]).collect::<Vec<_>>(), false)
            } else {
                small().text_color(self.dim()).child(format!(
                    "{} folder{}",
                    group.len(),
                    if group.len() == 1 { "" } else { "s" }
                ))
            };
            list = list.child(
                row()
                    .flex_none()
                    .line_height(px(20.))
                    .px(px(8.))
                    .h(px(32.))
                    .gap(px(10.))
                    .child(
                        self.settings_click(format!("import-folder-{i}"), cx, move |this, _, _| {
                            let d = &mut this.preferences.discovery;
                            if d.importing.is_some() {
                                return;
                            }
                            for key in &keys {
                                if all {
                                    d.selected.remove(key);
                                } else {
                                    d.selected.insert(*key);
                                }
                            }
                        })
                        .tab_index(0)
                        .aria_label(format!("Select {name}"))
                        .child(self.import_check(
                            all,
                            n > 0 && !all,
                            &format!("import-folder-{i}"),
                            w,
                        )),
                    )
                    .child(
                        self.settings_click(format!("review-folder-{i}"), cx, move |this, _, _| {
                            let expanded = &mut this.preferences.discovery.toggled;
                            if !expanded.remove(&i) {
                                expanded.insert(i);
                            }
                        })
                        .tab_index(0)
                        .flex_1()
                        .min_w_0()
                        .justify_start()
                        .when(!items[i].git, |s| {
                            s.text_color(self.dim()).font_weight(FontWeight::NORMAL)
                        })
                        .child(
                            icon(if open {
                                "chevron-down"
                            } else {
                                "chevron-right"
                            })
                            .size(px(14.)),
                        )
                        .child(div().truncate().child(name))
                        .child(spacer())
                        .child(meta),
                    ),
            );
            if open {
                for key in group {
                    list = list.child(self.import_row(key, &items[key], true, w, cx));
                }
            }
        }
        col()
            .relative()
            .child(list)
            .child(settings_scrollbar(&d.list_scroll))
    }

    pub(super) fn welcome_projects(
        &self,
        narrow: bool,
        w: &Window,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let d = &self.preferences.discovery;
        let sources = if d.sources.is_empty() {
            self.history_sources()
        } else {
            d.sources.clone()
        };
        if sources.is_empty() && d.projects.is_none() && d.error.is_none() {
            if !d.from_settings {
                return None;
            }
            return Some(
                row()
                    .min_h(px(40.))
                    .gap(px(12.))
                    .child(
                        div()
                            .flex_1()
                            .text_color(self.dim())
                            .child("Enable Claude Code, Codex, or Pi to scan session history."),
                    )
                    .child(
                        self.settings_click("retry", cx, |this, _, _| this.find_projects())
                            .tab_index(0)
                            .child("Rescan"),
                    ),
            );
        }
        let labels = sources
            .iter()
            .map(|s| {
                if s == "Claude" {
                    "Claude Code"
                } else {
                    s.as_str()
                }
            })
            .collect::<Vec<_>>();
        let sources = match labels.as_slice() {
            [] => "agent".to_string(),
            [a, b, c] => format!("{a}, {b}, and {c}"),
            _ => labels.join(" and "),
        };
        if d.scanning.is_some() {
            return Some(
                row()
                    .h(px(40.))
                    .text_color(self.dim())
                    .child(format!("Looking for projects in your {sources} history…")),
            );
        }
        if let Some(error) = &d.error {
            return Some(
                row()
                    .min_h(px(40.))
                    .gap(px(12.))
                    .child(div().flex_1().text_color(self.dim()).child(error.clone()))
                    .child(
                        self.settings_click("retry", cx, |this, _, _| this.find_projects())
                            .tab_index(0)
                            .child("Retry"),
                    ),
            );
        }
        let Some(items) = &d.projects else {
            return Some(
                col()
                    .flex_none()
                    .child(
                        row().min_h(px(40.)).py(px(4.)).gap(px(12.))
                            .child(row().justify_center().flex_none().size(px(20.)).child(icon("folder-search").size(px(16.)).text_color(self.dim())))
                            .child(col().flex_1().min_w_0()
                                .child(div().font_weight(weight()).child("Bring in your projects"))
                                .child(small().line_height(px(16.)).text_color(self.dim())
                                    .child(format!("G3 Code can read your {sources} session history to find the folders you worked in, and their git remotes."))))
                            .child(self.settings_button("find-projects",cx,|this,_,_| this.find_with_usage_preference())
                                .tab_index(0).when(narrow, |s| s.h(px(32.)).text_size(px(16.)))
                                .child("Find my projects"))
                    )
                    .child(
                        self.settings_control("usage",cx,|this,_,_| {
                            let d = &mut this.preferences.discovery;
                            d.hide_usage ^= true;
                            d.usage_toggled = true;
                            d.usage_persisted = false;
                        })
                            .ml(px(32.)).py(px(4.)).h_auto().min_h(px(28.))
                            .gap(px(12.)).justify_start().text_size(px(12.)).line_height(px(16.))
                            .whitespace_normal().font_weight(FontWeight::NORMAL).text_color(self.dim())
                            .child(row().justify_center().flex_none().size(px(20.)).child(self.import_check(!d.hide_usage,false,"usage",w)))
                            .tab_index(0)
                            .child(div().flex_1().min_w_0().child("Also show my usage stats from these agents, which can read their sign-in to check limits"))
                    )
            );
        };
        let total = items.len();
        let limit = || {
            small().pl(px(32.)).text_color(self.dim()).child(
                "Couldn’t scan all session files. Some projects or conversations may be missing.",
            )
        };
        if total == 0 {
            if d.truncated {
                return Some(limit());
            }
            if d.from_settings {
                return Some(
                    row()
                        .min_h(px(40.))
                        .gap(px(12.))
                        .child(
                            div()
                                .flex_1()
                                .text_color(self.dim())
                                .child(format!("No existing {sources} projects found.")),
                        )
                        .child(
                            self.settings_click("retry", cx, |this, _, _| this.find_projects())
                                .tab_index(0)
                                .child("Rescan"),
                        ),
                );
            }
            return None;
        }
        let count = d.selected.len();
        let added = items
            .iter()
            .enumerate()
            .filter(|(i, p)| {
                d.selected.contains(i) && !self.state.projects.iter().any(|q| q.path == p.folder)
            })
            .count();
        let label = match (count, added) {
            (0, _) => "Import projects and their threads".to_owned(),
            (1, 0) => "Import threads from 1 project".to_owned(),
            (n, 0) => format!("Import threads from {n} projects"),
            (_, 1) => "Import 1 project and its threads".to_owned(),
            (_, n) => format!("Import {n} projects and their threads"),
        };
        let partial =
            count > 0 && count < total && d.selected != d.defaults(&self.state.projects, true);
        let mut result = col().flex_none().gap(px(4.)).child(
            row()
                .min_h(px(44.))
                .gap(px(12.))
                .child(
                    self.settings_click("import-history", cx, |this, _, _| {
                        let d = &mut this.preferences.discovery;
                        if d.importing.is_some() {
                            return;
                        }
                        if d.selected.is_empty() {
                            d.selected = d.defaults(&this.state.projects, true);
                        } else {
                            d.selected.clear();
                        }
                    })
                    .tab_index(0)
                    .whitespace_normal()
                    .h_auto()
                    .py(px(4.))
                    .min_h(px(44.))
                    .flex_1()
                    .min_w_0()
                    .gap(px(12.))
                    .justify_start()
                    .child(
                        row()
                            .w(px(20.))
                            .flex_none()
                            .justify_center()
                            .child(self.import_check(count > 0, partial, "import-history", w)),
                    )
                    .child(
                        col().min_w_0().child(div().child(label)).child(
                            small()
                                .font_weight(FontWeight::NORMAL)
                                .line_height(px(16.))
                                .text_color(self.dim())
                                .child(format!("From your {sources} history")),
                        ),
                    ),
                )
                .child(
                    self.settings_click("review", cx, |this, _, _| {
                        let d = &mut this.preferences.discovery;
                        d.reviewing ^= true;
                    })
                    .tab_index(0)
                    .px(px(7.))
                    .h(px(if narrow { 28. } else { 24. }))
                    .gap(px(4.))
                    .text_size(px(if narrow { 14. } else { 12. }))
                    .font_weight(FontWeight::NORMAL)
                    .text_color(self.dim())
                    .child(if d.reviewing {
                        "Hide".to_string()
                    } else {
                        format!("Review all {total}")
                    })
                    .child(
                        icon(if d.reviewing {
                            "chevron-up"
                        } else {
                            "chevron-down"
                        })
                        .size(px(14.)),
                    ),
                ),
        );
        if d.reviewing {
            result = result.child(
                col()
                    .mx(px(-6.))
                    .gap(px(4.))
                    .child(
                        row()
                            .px(px(8.))
                            .gap(px(4.))
                            .h(px(if narrow { 28. } else { 24. }))
                            .child(
                                small()
                                    .flex_1()
                                    .text_color(self.dim())
                                    .child(format!("{count} of {total} selected")),
                            )
                            .children([true, false].map(|all| {
                                let caption = if all { "Select all" } else { "Select none" };
                                let disabled = d.importing.is_some()
                                    || (if all { count == total } else { count == 0 });
                                let over = self.over();
                                self.settings_control(caption, cx, move |this, _, _| {
                                    if !disabled {
                                        this.preferences.discovery.selected = if all {
                                            (0..total).collect()
                                        } else {
                                            HashSet::new()
                                        };
                                    }
                                })
                                .tab_index(0)
                                .track_focus(&d.control(&caption.into(), cx).tab_stop(!disabled))
                                .h(px(if narrow { 28. } else { 24. }))
                                .px(px(8.))
                                .text_size(px(if narrow { 14. } else { 12. }))
                                .when(!disabled, |s| s.hover(move |s| s.bg(over)))
                                .when(disabled, |s| s.opacity(0.5).cursor_default())
                                .child(caption)
                            })),
                    )
                    .child(self.import_list(items, w, cx)),
            );
        }
        if d.truncated {
            result = result.child(limit());
        }
        Some(result)
    }
}
