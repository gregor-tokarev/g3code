use super::*;

#[derive(Default)]
pub(super) enum Location {
    #[default]
    Open,
    Contents {
        index: usize,
        root: PathBuf,
        folder: PathBuf,
    },
    Entry(PathBuf, bool),
    Tab(Panel, Option<PathBuf>),
}

#[derive(Default)]
pub(super) struct FileMenu {
    target: Location,
    anchor: Point<Pixels>,
    cursor: Option<usize>,
    scroll: ScrollHandle,
    prefix: Option<settings::TypedPrefix>,
}

impl FileMenu {
    pub(super) fn highlight_first(&mut self) {
        self.cursor = Some(0);
    }
}

#[derive(Clone)]
enum Choice {
    Keep,
    Duplicate(Id),
    Mute(Id),
    MainView(Id),
    Close(TabClose),
    Disabled,
    Empty,
    Editor(&'static str, &'static str),
    Parent(PathBuf),
    Folder(PathBuf),
    File(PathBuf),
    Preview,
    Open,
    Reveal,
    Download,
    CopyPath,
    CopyMention,
    Add,
}

#[derive(Clone, Copy)]
enum TabClose {
    This,
    Selected,
    Others,
    Right,
    All,
}

impl FileState {
    pub(in crate::ui::panels) fn show_folder(&mut self, path: PathBuf, trail: PathBuf) {
        self.expanded.extend(path.ancestors().map(Path::to_owned));
        self.folders.entry(path.clone()).or_insert(trail);
        self.location = path;
        self.selected_folder = if self.location.is_absolute() {
            self.folders.get(&self.location).cloned()
        } else {
            self.folder_key().map(Path::to_owned)
        };
        self.tree_selection = None;
        self.refresh();
    }
}

impl Workspace {
    pub(in crate::ui) fn browse_reference_folder(&mut self, path: PathBuf) {
        if let Some(thread) = self.current() {
            self.panel_state.set_owner((thread.id, thread.cwd.clone()));
        }
        if self.panel != Some(Panel::Files) {
            self.open_panel(Panel::Files);
        }
        self.cancel_file_open();
        self.panel_state.remove_root_explorer();
        let first = self.panel_state.files.seen_folders.insert(path.clone());
        let crumb = first
            && path.is_absolute()
            && path.components().count() > 2
            && self.client.local.is_some();
        self.panel_state.request_focus = first && !crumb;
        self.panel_state.files.show_folder(path.clone(), path);
        self.panel_state.files.show_search = first && !crumb;
        self.panel_state.files.return_crumb = crumb.then_some(0);
        self.remember_panels();
    }

    pub(super) fn visit_crumb(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let Some(trail) = self.breadcrumb_path().map(Path::to_owned) else {
            return;
        };
        let moving = self.panel == Some(Panel::Files);
        let returning_to_file = moving
            && path == trail
            && (self.panel_state.files.tabs.contains(&path)
                || self.files.contains(&path)
                || self
                    .panel_state
                    .files
                    .previous
                    .as_ref()
                    .is_some_and(|(p, ..)| p == &path));
        if returning_to_file {
            let folder = self.panel_state.files.location.clone();
            let temporary = self.panel_state.files.preview_tab.as_ref() == Some(&path);
            // Keep the folder and trail intact until the editor can be
            // replaced. A rejected save or a superseded read must leave both.
            if self.flush_document(AfterSave::Crumb(folder.clone(), path.clone()), cx) {
                return;
            }
            self.visit_file(path.clone(), temporary, true, cx);
            if self.panel == Some(Panel::Document) && self.displayed_file_path() == Some(&path) {
                self.move_crumb_tab(&path, &trail, true, true);
            } else if self.panel == Some(Panel::Files) {
                self.panel_state.navigation.returning = Some((folder, path));
            }
        } else {
            self.cancel_file_open();
            if self.client.local.is_some()
                && path.is_absolute()
                && trail.starts_with(&path)
                && !self
                    .state
                    .projects
                    .iter()
                    .any(|p| path.starts_with(&p.path))
            {
                self.panel_state.files.local_roots.insert(path.clone());
            }
            self.move_crumb_tab(&path, &trail, moving, false);
            let first = self.panel_state.files.seen_folders.insert(path.clone());
            self.panel_state.files.show_folder(path, trail);
            self.panel_state.files.show_search = first;
            self.panel_state.request_focus = first;
            self.panel = Some(Panel::Files);
        }
        self.remember_panels();
        cx.notify();
    }

    pub(in crate::ui::panels) fn finish_crumb(&mut self, path: &Path) {
        if let Some((folder, file)) = self.panel_state.navigation.returning.take()
            && self.panel == Some(Panel::Files)
            && file == path
            && self.panel_state.files.location == folder
        {
            self.move_crumb_tab(path, path, true, true);
        }
    }

    fn move_crumb_tab(&mut self, path: &Path, trail: &Path, moving: bool, returning_to_file: bool) {
        let state = &mut self.panel_state;
        let source = if moving {
            (Panel::Files, state.files.folder_key().map(Path::to_owned))
        } else {
            (Panel::Document, Some(trail.to_owned()))
        };
        let target = if returning_to_file {
            (Panel::Document, Some(path.to_owned()))
        } else {
            (
                Panel::Files,
                (!path.as_os_str().is_empty()).then(|| path.to_owned()),
            )
        };
        // A document keeps its position. An explorer moves up or down in
        // place. If the destination already exists, reuse it and its trail.
        let exists = state.tab_order.contains(&target);
        if let Some(i) = state.tab_order.iter().position(|t| *t == source) {
            if moving {
                state.tab_order.remove(i);
            }
            if !exists {
                state.tab_order.insert(i + usize::from(!moving), target);
            }
        }
        if moving {
            if returning_to_file && path.starts_with(&state.files.location) {
                let count = state.files.location.iter().count();
                let index = if path.is_absolute() {
                    count.saturating_sub(2)
                } else {
                    count
                };
                state.files.return_crumb = Some(2 * index);
            }
            state.files.folders.remove(&state.files.location);
            state.focus_memory.remove(&source);
            if state.files.folders.is_empty() {
                state.tabs.retain(|p| *p != Panel::Files);
            }
        }
        if !exists && !path.as_os_str().is_empty() {
            state.remove_root_explorer();
        }
    }

    fn files_open_target(&self) -> Option<PathBuf> {
        let thread = self.current()?;
        if self.panel == Some(Panel::Files) {
            Some(thread.cwd.join(&self.panel_state.files.location))
        } else if let Some(path) = file_path(self) {
            Some(thread.cwd.join(path))
        } else {
            Some(thread.cwd.clone())
        }
    }

    pub(super) fn open_in_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let editor = self.preferred_editor();
        if editor.id == "file-manager" {
            self.open_in_files_manager(window, cx);
        } else if let Some(target) = self.files_open_target() {
            self.open_path_in_editor(editor.id, target, window, cx);
        }
    }

    fn open_in_files_manager(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(thread) = self.current() else { return };
        if self.client.remote {
            self.act(Act::OpenFolder, window, cx);
        } else if self.panel == Some(Panel::Files) {
            if let Err(err) = open::that_detached(thread.cwd.join(&self.panel_state.files.location))
            {
                self.toast = Some(err.to_string());
            }
        } else if let Some(path) = file_path(self) {
            cx.reveal_path(&thread.cwd.join(path));
        } else if let Err(err) = open::that_detached(&thread.cwd) {
            self.toast = Some(err.to_string());
        }
        cx.notify();
    }

    pub(in crate::ui::panels) fn show_file_tab_menu(
        &mut self,
        tab: Panel,
        path: Option<PathBuf>,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.show_files_menu(Location::Tab(tab, path), position, cx);
    }

    fn close_file_tabs(&mut self, close: TabClose, window: &mut Window, cx: &mut Context<Self>) {
        let Location::Tab(panel, path) = &self.panel_state.files.menu.target else {
            return;
        };
        let tabs = self.panel_state.visible_tabs();
        let Some(index) = tabs.iter().position(|t| *t == (*panel, path.as_deref())) else {
            return;
        };
        if let TabClose::Selected = close {
            if let Some(range) = self.selected_tabs() {
                self.close_tab_range(range, window, cx);
            }
            return;
        }
        if matches!(close, TabClose::This) && matches!(panel, Panel::TerminalTab(_)) {
            self.close_tab(*panel, window, cx);
            return;
        }
        let targets = (0..tabs.len()).filter(|&i| match close {
            TabClose::This => i == index,
            TabClose::Others => i != index,
            TabClose::Right => i > index,
            TabClose::All => true,
            TabClose::Selected => unreachable!(),
        });
        self.close_tab_range(targets, window, cx);
    }

    pub(in crate::ui::panels) fn close_tab_range(
        &mut self,
        indices: impl Iterator<Item = usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current = file_path(self);
        let active = self.active_tab_key();
        let tabs = self.panel_state.visible_tabs();
        // Only the current editor owns a buffer. Drop background references
        // first so closing the editor reopens a surviving tab, and always
        // route it through the usual review and autosave guards.
        let mut targets = indices
            .filter_map(|i| tabs.get(i).copied())
            .map(|(panel, path)| (panel, path.map(Path::to_owned)))
            .collect::<Vec<_>>();
        if self.close_terminal_tabs(&targets, false, window, cx) {
            return;
        }
        // In a mixed selection Ctrl+Shift+T brings back the browser tabs
        // first. Within each group, put the active tab on top of the stack.
        targets.sort_by_key(|(p, path)| {
            let editor = *p == Panel::Document && *path == current;
            let selected = active
                .as_ref()
                .is_some_and(|(tab, key)| *tab == *p && key == path);
            (matches!(p, Panel::BrowserTab(_)), selected, editor)
        });
        self.panel_state.tab_selection = None;
        for (panel, path) in targets {
            if panel == Panel::Files && path.as_deref() != self.panel_state.files.folder_key() {
                self.close_folder_tab(path.unwrap_or_default());
            } else if panel == Panel::Document && path != current {
                if let Some(path) = path {
                    self.close_background_file(&path);
                }
            } else {
                self.close_tab(panel, window, cx);
            }
        }
        self.remember_panels();
        cx.notify();
    }

    fn file_hint_line(&self, text: &str, window: &Window) -> ShapedLine {
        let mut run = window.text_style().to_run(text.len());
        run.font.family = self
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
        run.font.weight = FontWeight::NORMAL;
        window
            .text_system()
            .shape_line(text.to_owned().into(), px(12.), &[run], None)
    }

    // CSS pre-wrap lets the trailing space hang past the end of a line.
    // Measure the shaped text up to each space, excluding that space. Keep
    // original paths intact for actions and for matching the hover trigger.
    fn path_hint_label(&self, path: String, trigger: &SharedString, window: &Window) -> String {
        if !path.contains(' ') || self.hint.as_ref().is_none_or(|tip| tip.trigger != *trigger) {
            return path;
        }
        let mut output = String::with_capacity(path.len());
        for part in path.split_inclusive(['/', '\\', '\n']) {
            let text = part.strip_suffix('\n').unwrap_or(part);
            if !text.contains(' ') {
                output.push_str(part);
                continue;
            }
            let line = self.file_hint_line(text, window);
            let mut start = 0;
            let mut previous = 0;
            for end in text.match_indices(' ').map(|(i, _)| i).chain([text.len()]) {
                if previous > start && line.x_for_index(end) - line.x_for_index(start) > px(302.) {
                    output.push_str(&text[start..previous]);
                    output.push('\n');
                    start = previous + 1;
                }
                previous = end;
            }
            output.push_str(&part[start..]);
        }
        output
    }

    pub(super) fn breadcrumbs(
        &self,
        file: &Path,
        project: String,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let mut path = PathBuf::new();
        let files = &self.panel_state.files;
        let active = if self.panel == Some(Panel::Files) {
            files.location.as_path()
        } else {
            file
        };
        let scroll = files.crumb_scroll.clone();
        let width = files.crumb_width.clone();
        let viewport = &self.area_focus.navigation["file-crumbs"];
        let sheet = self.panel_sheet(window);
        let absolute = file.is_absolute();
        if absolute {
            path.push(std::path::MAIN_SEPARATOR_STR);
        }
        let current_index = active
            .iter()
            .count()
            .saturating_sub(usize::from(absolute) * 2)
            * 2;
        // A new path reveals the file. Tab navigation reveals the focused
        // control separately, without changing which path is active.
        let path_changed = files
            .crumb_path
            .borrow()
            .as_ref()
            .is_none_or(|(path, selected)| path != file || selected != active);
        if path_changed {
            files
                .crumb_path
                .replace(Some((file.to_owned(), active.to_owned())));
        }
        let mut crumbs = row()
            .id("file-breadcrumbs")
            .track_scroll(&scroll)
            .overflow_x_scroll()
            .h_full()
            .min_w_0()
            .w_full()
            .when(scroll.max_offset().x > px(0.), |s| {
                s.track_focus(viewport)
                    .tab_index(0)
                    .focus_visible(|s| s.shadow(self.inset_focus_ring(0.)))
            })
            .text_size(px(12.))
            .gap(px(3.));
        let over = self.over();
        let foreground = self.fg();
        for (i, name) in (!absolute)
            .then_some(project)
            .into_iter()
            .chain(
                file.iter()
                    .skip(usize::from(absolute))
                    .map(|s| s.to_string_lossy().into_owned()),
            )
            .enumerate()
        {
            if absolute || i > 0 {
                path.push(&name);
            }
            let tip = if i == 0 && !absolute {
                name.clone()
            } else {
                path.display().to_string()
            };
            let here = path.clone();
            let current = path == active;
            let target = path.clone();
            let controls = &self.panel_state.files.crumb_controls;
            let focus = &controls[2 * i];
            let show_focus = window.last_input_was_keyboard() && self.panel_state.popup.is_none();
            crumbs = crumbs.child(
                div()
                    .id(("file-crumb", i))
                    .max_w(px(160.))
                    .flex_none()
                    .line_height(px(16.))
                    .rounded(px(4.))
                    .px(px(2.))
                    .text_color(if current {
                        self.fg()
                    } else if 2 * i > current_index {
                        self.dim().opacity(0.7)
                    } else {
                        self.dim()
                    })
                    .when(current, |s| s.font_weight(weight()))
                    .when(
                        !current
                            && (!absolute
                                || self.client.local.is_some()
                                || self
                                    .state
                                    .projects
                                    .iter()
                                    .any(|p| path.starts_with(&p.path))),
                        |s| {
                            s.track_focus(focus)
                                .cursor_pointer()
                                .relative()
                                .when(show_focus && focus.is_focused(window), |s| {
                                    s.child(
                                        div()
                                            .absolute()
                                            .inset_0()
                                            .rounded(px(4.))
                                            .border_2()
                                            .border_color(rgb(0x346bf1)),
                                    )
                                    .child(diff::control_hint(&tip, sheet.then_some(4.)))
                                })
                                .hover(move |s| s.bg(over).text_color(foreground))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.visit_crumb(here.clone(), cx);
                                }))
                        },
                    )
                    .map(|label| {
                        let trigger = format!("file-path-{i}-{tip}").into();
                        let tip = self.path_hint_label(tip, &trigger, window);
                        self.with_hint(label, trigger, tip, sheet, cx)
                    })
                    .child(div().min_w_0().truncate().child(path_label(&name))),
            );
            if path != file && absolute {
                crumbs = crumbs.child(
                    row()
                        .flex_none()
                        .w(px(16.))
                        .h(px(20.))
                        .justify_center()
                        .child(icon("chevron-right").size(px(12.)).text_color(self.dim())),
                );
            } else if path != file {
                let anchor = files.crumb_buttons[i].clone();
                let open = self.panel_state.popup == Some(Popup::File)
                    && matches!(&self.panel_state.files.menu.target, Location::Contents { root, .. } if root == &target);
                crumbs = crumbs.child(
                    row()
                        .id(("breadcrumb-dropdown", i))
                        .track_focus(&controls[2 * i + 1])
                        .when(!open, |s| {
                            s.focus_visible(|s| s.shadow(self.inset_focus_ring(0.)))
                        })
                        .track_scroll(&anchor)
                        .flex_none()
                        .rounded(px(4.))
                        .w(px(16.))
                        .h(px(20.))
                        .justify_center()
                        .cursor_pointer()
                        .text_color(self.dim().opacity(0.6))
                        .when(open, |s| s.bg(self.surface()).text_color(foreground))
                        .hover(move |s| s.bg(over).text_color(foreground))
                        .child(icon("chevron-right").size(px(14.)))
                        .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                            this.show_files_menu(
                                Location::Contents {
                                    index: i,
                                    root: target.clone(),
                                    folder: target.clone(),
                                },
                                anchor.bounds().origin,
                                cx,
                            );
                            if matches!(event, ClickEvent::Keyboard(_)) {
                                this.panel_state.files.menu.highlight_first();
                            }
                        })),
                );
            }
        }
        let fade = self.bg();
        let show_fade = !viewport.is_focused(window);
        let overflow = scroll.max_offset().x > px(0.);
        let edges = canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                let bounds = scroll.bounds();
                let before = width.replace(bounds.size.width);
                let mut refresh = overflow != (scroll.max_offset().x > px(0.));
                if (path_changed || bounds.size.width < before)
                    && let Some(item) = scroll.bounds_for_item(current_index)
                {
                    let start = bounds.left() - scroll.offset().x;
                    let was_visible = item.left() >= start - px(1.)
                        && item.right() <= start + before + px(1.)
                        && item.right() > start + bounds.size.width + px(1.);
                    if path_changed || was_visible {
                        // Show the end of a long filename. When viewing a
                        // parent, retain as much of its descendant trail as
                        // fits without clipping the current folder.
                        let x = if path_changed && item.size.width <= bounds.size.width {
                            bounds.left() - item.left()
                        } else {
                            bounds.right() - item.right()
                        };
                        let x = x.clamp(-scroll.max_offset().x, px(0.));
                        if x != scroll.offset().x {
                            scroll.set_offset(point(x, px(0.)));
                            refresh = true;
                        }
                    }
                }
                if refresh {
                    window.on_next_frame(|window, _| window.refresh());
                }
                if show_fade {
                    surfaces::draw_scroll_edges(&scroll, fade, window);
                }
            },
        )
        .absolute()
        .inset_0();
        row()
            .flex_1()
            .relative()
            .min_w_0()
            .h_full()
            .child(crumbs)
            .child(edges)
    }

    pub(super) fn show_files_menu(
        &mut self,
        target: Location,
        anchor: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.hint = None;
        if !matches!(target, Location::Entry(..)) {
            self.panel_state.files.active = None;
        }
        self.panel_state.files.menu = FileMenu {
            target,
            anchor,
            ..Default::default()
        };
        self.panel_state.popup = Some(Popup::File);
        cx.notify();
    }

    pub(super) fn editor_menu_open(&self) -> bool {
        self.panel_state.popup == Some(Popup::File)
            && matches!(self.panel_state.files.menu.target, Location::Open)
    }

    pub(super) fn open_file_dropdown(
        &mut self,
        last: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let state = &self.panel_state.files;
        let (location, point) =
            if self.area_focus.navigation["file-editor-picker"].is_focused(window) {
                (Location::Open, state.editor_button.bounds().bottom_right())
            } else if let Some(index) = state
                .crumb_controls
                .iter()
                .skip(1)
                .step_by(2)
                .position(|control| control.is_focused(window))
                && let Some(file) = self.breadcrumb_path().filter(|p| p.is_relative())
            {
                let root: PathBuf = file.iter().take(index).collect();
                (
                    Location::Contents {
                        index,
                        folder: root.clone(),
                        root,
                    },
                    state.crumb_buttons[index].bounds().bottom_left(),
                )
            } else {
                return false;
            };
        self.show_files_menu(location, point, cx);
        let actions = self.file_actions();
        let mut enabled = actions
            .iter()
            .enumerate()
            .filter(|(_, (_, action))| !matches!(action, Choice::Disabled | Choice::Empty))
            .map(|(i, _)| i);
        let menu = &mut self.panel_state.files.menu;
        menu.cursor = if last {
            enabled.next_back()
        } else {
            enabled.next()
        };
        if let Some(i) = menu.cursor {
            menu.scroll.scroll_to_item(i);
        }
        true
    }

    fn file_actions(&self) -> Vec<(String, Choice)> {
        use Choice::*;
        let mut rows = Vec::new();
        match &self.panel_state.files.menu.target {
            Location::Tab(panel, path) => {
                if let Panel::BrowserTab(id) = *panel
                    && let Some(browser) = self.panel_state.browser_tab(id)
                {
                    rows.push(("Duplicate".into(), Duplicate(id)));
                    let action = if browser.muted {
                        "Unmute tab"
                    } else {
                        "Mute tab"
                    };
                    rows.push((
                        action.into(),
                        if browser.url.is_empty() && browser.file.is_none() {
                            Disabled
                        } else {
                            Mute(id)
                        },
                    ));
                }
                if let Panel::Side(id) = *panel {
                    rows.push(("Open in main view".into(), MainView(id)));
                }
                if let Some(path) = path {
                    if self.panel_state.files.preview_tab.as_ref() == Some(path) {
                        rows.push(("Keep open".into(), Keep));
                    }
                    rows.push(("Copy path".into(), CopyPath));
                }
                let tabs = self.panel_state.visible_tabs();
                let index = tabs.iter().position(|t| *t == (*panel, path.as_deref()));
                let next = index.is_some_and(|i| i + 1 < tabs.len());
                let selected =
                    index.is_some_and(|i| self.selected_tabs().is_some_and(|r| r.contains(&i)));
                rows.extend([
                    if selected {
                        ("Close selected tabs".into(), Close(TabClose::Selected))
                    } else {
                        ("Close".into(), Close(TabClose::This))
                    },
                    (
                        "Close others".into(),
                        if tabs.len() > 1 {
                            Close(TabClose::Others)
                        } else {
                            Disabled
                        },
                    ),
                    (
                        "Close to the right".into(),
                        if next {
                            Close(TabClose::Right)
                        } else {
                            Disabled
                        },
                    ),
                    ("Close all".into(), Close(TabClose::All)),
                ]);
            }
            Location::Open => {
                for editor in self.available_editors() {
                    rows.push((editor.label.into(), Editor(editor.id, editor.icon)));
                }
            }
            Location::Contents { root, folder, .. } => {
                if folder != root
                    && let Some(parent) = folder.parent()
                {
                    let name = parent
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .or_else(|| self.current().map(|t| self.project_name(t.project)))
                        .unwrap_or_default();
                    rows.push((format!("Back to {name}"), Parent(parent.to_owned())));
                }
                let mut dirs = BTreeMap::new();
                let mut files = BTreeMap::new();
                for (entries, dir) in [
                    (&self.panel_state.files.directories, true),
                    (&self.files, false),
                ] {
                    for p in entries {
                        let Ok(rel) = p.strip_prefix(folder) else {
                            continue;
                        };
                        let Some(name) = rel.iter().next() else {
                            continue;
                        };
                        let key = (
                            name.to_string_lossy().to_lowercase(),
                            name.to_string_lossy().into_owned(),
                        );
                        if dir || p.parent() != Some(folder.as_path()) {
                            dirs.insert(key, folder.join(name));
                        } else {
                            files.insert(key, p.clone());
                        }
                    }
                }
                if dirs.is_empty() && files.is_empty() {
                    rows.push(("This folder is empty.".into(), Empty));
                }
                rows.extend(
                    dirs.into_iter()
                        .map(|((_, name), p)| (path_label(&name), Folder(p))),
                );
                rows.extend(
                    files
                        .into_iter()
                        .map(|((_, name), p)| (path_label(&name), File(p))),
                );
            }
            Location::Entry(path, folder) => {
                if !folder && markdown::supported(path) {
                    rows.push(("Open preview".into(), Preview));
                }
                if !self.client.remote {
                    rows.push(("Open".into(), Open));
                    rows.push((
                        if cfg!(target_os = "macos") {
                            "Reveal in Finder"
                        } else if cfg!(target_os = "windows") {
                            "Reveal in File Explorer"
                        } else {
                            "Reveal in Files"
                        }
                        .into(),
                        Reveal,
                    ));
                }
                if !folder && (!self.client.remote || file_path(self).as_ref() == Some(path)) {
                    rows.push(("Download".into(), Download));
                }
                rows.extend([
                    ("Copy path".into(), CopyPath),
                    ("Copy mention".into(), CopyMention),
                    ("Add to chat".into(), Add),
                ]);
            }
        }
        rows
    }

    fn use_file_action(&mut self, choice: Choice, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(choice, Choice::Disabled | Choice::Empty) {
            return;
        }
        let state = &mut self.panel_state.files;
        self.panel_state.popup = None;
        match choice {
            Choice::Duplicate(id) => {
                if let Some(browser) = self.panel_state.browser_tab(id) {
                    self.new_browser(browser.bookmark(), window, cx);
                }
            }
            Choice::Mute(id) => {
                if let Some(browser) = self.panel_state.browser_tab_mut(id) {
                    browser.toggle_mute();
                }
            }
            Choice::MainView(id) => self.move_side_to_main(id, window, cx),
            Choice::Keep => {
                if let Location::Tab(_, Some(path)) = &state.menu.target {
                    state.keep_tab(&path.clone());
                    self.remember_panels();
                }
            }
            Choice::Close(group) => self.close_file_tabs(group, window, cx),
            Choice::CopyPath if matches!(state.menu.target, Location::Tab(..)) => {
                if let Location::Tab(_, Some(path)) = &state.menu.target {
                    cx.write_to_clipboard(ClipboardItem::new_string(path.display().to_string()));
                }
            }
            Choice::Parent(path) | Choice::Folder(path) => {
                if let Location::Contents { folder, .. } = &mut state.menu.target {
                    *folder = path;
                    state.menu.prefix = None;
                    state.menu.scroll = ScrollHandle::new();
                    self.panel_state.popup = Some(Popup::File);
                    // The popup stays mounted while its directory changes.
                    // Retain the same row only if that row still exists.
                    if let Some(i) = state.menu.cursor {
                        let actions = self.file_actions();
                        let menu = &mut self.panel_state.files.menu;
                        if actions.get(i).is_some_and(|(_, action)| {
                            !matches!(action, Choice::Disabled | Choice::Empty)
                        }) {
                            menu.scroll.scroll_to_item(i);
                        } else {
                            menu.cursor = None;
                        }
                    }
                }
            }
            Choice::File(p) => {
                if let Location::Contents { index, .. } = state.menu.target
                    && let Some(button) = state.crumb_controls.get(index * 2 + 1)
                {
                    button.focus(window, cx);
                }
                self.remember_tree_entry(&p, false);
                self.choose_file(p, false, cx);
            }
            Choice::Editor(editor_id, _) => {
                if editor_id == "file-manager" {
                    if self.preference("preferred-editor", "") != editor_id {
                        self.state
                            .options
                            .preferences
                            .insert("preferred-editor".into(), editor_id.to_owned());
                        self.save_settings();
                    }
                    self.open_in_files_manager(window, cx);
                } else if let Some(target) = self.files_open_target() {
                    self.open_path_in_editor(editor_id, target, window, cx);
                }
            }
            _ => {
                let Location::Entry(path, folder) = &state.menu.target else {
                    return;
                };
                let path = path.clone();
                let folder = *folder;
                if matches!(choice, Choice::Preview | Choice::Download | Choice::Add) {
                    self.remember_tree_entry(&path, folder);
                }
                let Some(thread) = self.current() else { return };
                let full = thread.cwd.join(&path);
                match choice {
                    Choice::Preview => {
                        self.prefer_markdown(true);
                        if file_path(self).as_ref() == Some(&path) {
                            self.panel_state.files.preview = true;
                        }
                        self.choose_file(path, false, cx);
                    }
                    Choice::Reveal if !self.client.remote => cx.reveal_path(&full),
                    Choice::Open if !self.client.remote => {
                        if let Err(err) = open::that_detached(&full) {
                            self.toast = Some(err.to_string());
                        }
                    }
                    Choice::Download => self.download_file(path, window, cx),
                    Choice::CopyPath => {
                        cx.write_to_clipboard(ClipboardItem::new_string(full.display().to_string()))
                    }
                    Choice::CopyMention => cx.write_to_clipboard(ClipboardItem::new_string(
                        composer::reference::mention(&path),
                    )),
                    Choice::Add => {
                        let end = self.queue_input().read(cx).value().len();
                        self.insert_reference(
                            self.queue_owner(thread.id),
                            &path,
                            folder,
                            end..end,
                            window,
                            cx,
                        );
                    }
                    _ => {}
                }
            }
        }
        cx.notify();
    }

    pub(super) fn file_menu_key(
        &mut self,
        k: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let entry = self.file_context_menu();
        if !entry && settings::TypedPrefix::accepts(k, self.panel_state.files.menu.prefix.as_ref())
        {
            let actions = self.file_actions();
            let labels = actions
                .iter()
                .map(|(label, choice)| {
                    if matches!(choice, Choice::Disabled | Choice::Empty) {
                        String::new()
                    } else {
                        label.to_lowercase()
                    }
                })
                .collect::<Vec<_>>();
            let menu = &mut self.panel_state.files.menu;
            if let Some(i) = settings::TypedPrefix::find(
                &mut menu.prefix,
                k,
                &labels,
                menu.cursor.map_or(0, |i| i + 1),
            ) {
                menu.cursor = Some(i);
                menu.scroll.scroll_to_item(i);
                cx.notify();
            }
            return true;
        }
        self.panel_state.files.menu.prefix = None;
        if k.modifiers.modified() {
            return false;
        }
        let actions = self.file_actions();
        if k.key == "space" && cfg!(target_os = "linux") && self.file_context_menu() {
            return true;
        }
        let menu = &mut self.panel_state.files.menu;
        let n = actions.len();
        match k.key.as_str() {
            "up" | "down" | "home" | "end" if n > 0 => {
                let reverse = matches!(k.key.as_str(), "up" | "end");
                let edge = if reverse { 0 } else { n - 1 };
                let start = if matches!(k.key.as_str(), "home" | "end") {
                    edge
                } else {
                    menu.cursor.unwrap_or(edge)
                };
                menu.cursor = (1..=n)
                    .map(|d| (start + if reverse { n - d } else { d }) % n)
                    .find(|&i| !matches!(actions[i].1, Choice::Disabled | Choice::Empty));
                if let Some(i) = menu.cursor {
                    menu.scroll.scroll_to_item(i);
                }
            }
            "left" => {
                if let Some((_, Choice::Parent(p))) = actions.first() {
                    self.use_file_action(Choice::Parent(p.clone()), window, cx);
                }
            }
            "enter" | "space" => {
                if let Some((_, action)) = menu.cursor.and_then(|i| actions.get(i)) {
                    self.use_file_action(action.clone(), window, cx);
                }
            }
            _ => return true,
        }
        cx.notify();
        true
    }

    pub(in crate::ui::panels) fn file_context_menu(&self) -> bool {
        matches!(
            self.panel_state.files.menu.target,
            Location::Entry(..) | Location::Tab(..)
        )
    }
    pub(in crate::ui::panels) fn dismiss_file_menu(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.panel_state.popup != Some(Popup::File) {
            return;
        }
        self.panel_state.popup = None;
        // A press outside the menu can place the caret in a visible search
        // field. It must not activate another button or close the sheet.
        let over_input = |input: &Entity<InputState>| {
            let field = input.read(cx);
            field.focus_handle(cx).is_rendered(window)
                && field.input_bounds().contains(&event.position)
        };
        let search = !self.file_context_menu()
            && (self
                .panel_state
                .files
                .search
                .as_ref()
                .is_some_and(over_input)
                || !self.panel_sheet(window) && over_input(&self.thread_search.input));
        if !search {
            cx.stop_propagation();
        }
        cx.notify();
    }
    pub(in crate::ui::panels) fn file_menu_light(&self, window: &Window) -> bool {
        if cfg!(target_os = "linux") {
            settings::system_light(window)
        } else {
            self.state.options.light
        }
    }
    fn file_dropdown_text_size(&self, window: &Window) -> Pixels {
        let base = self
            .preference("interface-size", "16")
            .parse::<f32>()
            .unwrap_or(16.)
            .clamp(11., 24.);
        px(if window.viewport_size().width < px(640.) {
            base
        } else {
            base * 0.875
        })
    }

    pub(in crate::ui::panels) fn file_menu_width(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> f32 {
        match self.panel_state.files.menu.target {
            Location::Tab(panel, _) => {
                if self
                    .file_actions()
                    .iter()
                    .any(|(_, action)| matches!(action, Choice::Close(TabClose::Selected)))
                {
                    169.
                } else if matches!(panel, Panel::Side(_)) {
                    166. // Open in main view
                } else {
                    156.
                }
            }
            Location::Entry(..) => 135.,
            Location::Contents { .. } => {
                let text = cx.text_system();
                // The outer workspace font is applied after the view is
                // built, so window.text_style() alone measures a fallback.
                let mut face = window.text_style().font();
                face.family = self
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
                let font = text.resolve_font(&face);
                let size = self.file_dropdown_text_size(window);
                self.file_actions()
                    .iter()
                    .map(|(name, item)| {
                        let inset = match item {
                            Choice::Empty => 22.,
                            Choice::Folder(_) => 66.,
                            _ => 46.,
                        };
                        let label: f32 = name
                            .chars()
                            .map(|ch| {
                                text.advance(font, size, ch)
                                    .map_or(7., |size| unscale_px(size.width))
                            })
                            .sum();
                        (inset + label).ceil()
                    })
                    .fold(160., f32::max)
                    .min((unscale_px(window.viewport_size().width) - 32.).max(1.))
            }
            Location::Open => {
                let shortcut = shortcuts::label(self.binding("editor.favorite"));
                let extra = if shortcut.is_empty() {
                    44.
                } else {
                    44. + shortcut.chars().count() as f32 * 7.5 + 12.
                };
                self.file_actions()
                    .iter()
                    .map(|(name, _)| (name.chars().count() as f32 * 7.5 + extra).ceil())
                    .fold(160., f32::max)
                    .min(260.)
            }
        }
    }
    pub(in crate::ui::panels) fn file_choices(
        &self,
        width: f32,
        menu_width: f32,
        window: &Window,
        cx: &Context<Self>,
    ) -> (f32, f32, Div) {
        let menu = &self.panel_state.files.menu;
        let actions = self.file_actions();
        let entry = self.file_context_menu();
        let over = if entry {
            rgb(if self.file_menu_light(window) {
                0xdddddd
            } else {
                0x3d3d3d
            })
        } else {
            self.over()
        };
        // A context menu opens at the pointer. Dropdowns follow the edge
        // of their trigger, including after a resize within the same layout.
        let pane = self.panel_state.panel_bounds.get();
        let x = width - unscale_px(window.viewport_size().width - menu.anchor.x);
        let y = unscale_px(menu.anchor.y - pane.top());
        let pane_height = unscale_px(window.viewport_size().height - pane.top());
        let below = |button: Bounds<Pixels>, align_end: bool| {
            let flip = button.left() + px(menu_width + 5.) > window.viewport_size().width
                && button.right() >= px(menu_width + 5.);
            let left = if align_end || flip {
                button.right() - px(menu_width)
            } else {
                button.left()
            };
            (
                unscale_px(button.bottom() - pane.top()) + 4.,
                unscale_px(left - pane.left()) - if align_end { 1. } else { 2. },
            )
        };
        let (top, left) = match &menu.target {
            Location::Open => below(self.panel_state.files.editor_button.bounds(), true),
            Location::Contents { index, .. } => self
                .panel_state
                .files
                .crumb_buttons
                .get(*index)
                .map(|button| below(button.bounds(), false))
                .unwrap_or((y, x)),
            Location::Entry(..) | Location::Tab(..) => (y, x),
        };
        let compact = window.viewport_size().width < px(640.);
        let h = if entry || compact { 32. } else { 28. };
        let available = if entry {
            (pane_height - 24.).clamp(28., 432.)
        } else {
            (pane_height - top - 2.).max(h + 10.)
        };
        let height =
            (actions.len().max(1) as f32 * h + if entry { 8. } else { 10. }).min(available);
        let top = if entry && top + height > pane_height && top >= height {
            top - height
        } else {
            top
        };
        let mut list = col()
            .id("file-options")
            .overflow_y_scroll()
            .max_h(px((available - if entry { 12. } else { 2. }).max(h)))
            .when(!entry, |s| {
                s.p(px(4.))
                    .text_size(self.file_dropdown_text_size(window))
                    .hover_listener_mode(HoverListenerMode::InputModalityIndependent)
            })
            .when(!actions.is_empty(), |s| {
                s.on_hover(cx.listener(|this, inside: &bool, _, cx| {
                    if !*inside && this.panel_state.files.menu.cursor.take().is_some() {
                        cx.notify();
                    }
                }))
            })
            .track_scroll(&menu.scroll);
        let current = file_path(self);
        let dark = !self.state.options.light;
        let preferred_editor_id = matches!(menu.target, Location::Open)
            .then(|| self.preferred_editor().id);
        let favorite_shortcut = preferred_editor_id
            .map(|_| shortcuts::label(self.binding("editor.favorite")))
            .unwrap_or_default();
        if actions.is_empty() {
            list = list.child(muted_label("This folder is empty."));
        }
        for (i, (name, action)) in actions.into_iter().enumerate() {
            let enabled = !matches!(action, Choice::Disabled | Choice::Empty);
            let mut item = row()
                .id(("file-choice", i))
                .h(px(h))
                .flex_none()
                .px(px(if entry { 20. } else { 6. }))
                .gap(px(6.))
                .when(!entry, |s| s.rounded(px(4.)))
                .when(matches!(action, Choice::Disabled), |s| s.opacity(0.45))
                .when(matches!(action, Choice::Empty), |s| {
                    s.text_color(self.dim()).bg(self.over())
                })
                .when(enabled, |s| s.cursor_pointer())
                .when(entry || enabled, |s| {
                    // Native context menus have one highlighted action. The
                    // next arrow starts where the pointer last moved, even
                    // when the pointer stays over a different item.
                    s.on_mouse_move(cx.listener(move |this, _, _, cx| {
                        let cursor = &mut this.panel_state.files.menu.cursor;
                        let next = enabled.then_some(i);
                        if *cursor != next {
                            *cursor = next;
                            cx.notify();
                        }
                    }))
                })
                .when(menu.cursor == Some(i), |s| s.bg(over))
                .when(
                    menu.cursor != Some(i)
                        && matches!(&action,Choice::File(path) if Some(path)==current.as_ref()),
                    |s| s.bg(self.fg().opacity(0.08)),
                );
            item = match &action {
                Choice::Folder(_) => item.child(icon("folder").text_color(self.dim())),
                Choice::Editor(_, glyph) => item.child(icon(glyph).text_color(self.dim())),
                Choice::Parent(_) => item.child(icon("arrow-left").text_color(self.dim())),
                Choice::File(path) => item.child(file_icon(path, 16., dark)),
                _ => item,
            };
            let label = div()
                .flex_1()
                .min_w_0()
                .child(div().min_w_0().truncate().child(name));
            item = if let Choice::File(path) | Choice::Folder(path) = &action {
                // Only the label owns this hint. The row icon and submenu
                // arrow should not cover adjacent rows with a tooltip.
                let title = path.display().to_string();
                let trigger: SharedString = format!("file-option-{title}").into();
                let mut anchor = Anchor::LeftCenter;
                if self.hint.as_ref().is_some_and(|tip| tip.trigger == trigger) {
                    let bounds = menu.scroll.bounds();
                    let right_inset = if matches!(action, Choice::Folder(_)) {
                        32.
                    } else {
                        10.
                    };
                    let width = title
                        .lines()
                        .map(|line| self.file_hint_line(line, window).width)
                        .max()
                        .unwrap_or_default();
                    let needed = width.min(px(302.)) + px(18. + 4. + 5.);
                    if bounds.right() - px(right_inset) + needed > window.viewport_size().width {
                        anchor = if bounds.left() + px(32.) >= needed {
                            Anchor::RightCenter
                        } else if window.mouse_position().y + px(45.)
                            > window.viewport_size().height
                        {
                            Anchor::BottomCenter
                        } else {
                            Anchor::TopCenter
                        };
                    }
                }
                let title = self.path_hint_label(title, &trigger, window);
                item.child(
                    self.placed_hint(
                        label
                            .id(trigger.clone())
                            .hover_listener_mode(HoverListenerMode::InputModalityIndependent),
                        trigger,
                        title,
                        anchor,
                        cx,
                    ),
                )
            } else {
                item.child(label)
            };
            if matches!(action, Choice::Folder(_)) {
                item = item.child(icon("chevron-right").size(px(16.)).text_color(self.dim()));
            }
            if let Choice::Editor(editor_id, _) = action
                && preferred_editor_id == Some(editor_id)
                && !favorite_shortcut.is_empty()
            {
                item = item.child(
                    div()
                        .text_size(px(12.))
                        .font_weight(weight())
                        .mr(px(2.))
                        .text_color(self.dim())
                        .child(favorite_shortcut.clone()),
                );
            }
            let back = matches!(action, Choice::Parent(_));
            let button = item.on_click(
                cx.listener(move |this, _, w, cx| this.use_file_action(action.clone(), w, cx)),
            );
            // Keep one scroll target per action even with the Back separator.
            list = if back {
                list.child(
                    col()
                        .flex_none()
                        .child(button)
                        .child(div().h(px(1.)).my(px(4.)).mx(px(8.)).bg(self.edge())),
                )
            } else {
                list.child(button)
            };
        }
        (
            if entry {
                top.min(pane_height - height - 6.).max(6.)
            } else {
                top
            },
            if entry {
                left.clamp(0., (width - menu_width).max(0.))
            } else {
                let min = 4. - unscale_px(pane.left());
                left.clamp(min, (width - menu_width - 6.).max(min))
            },
            col().relative().child(list).when(!entry, |content| {
                content.child(settings::settings_scrollbar(&menu.scroll))
            }),
        )
    }
}

fn file_path(view: &Workspace) -> Option<PathBuf> {
    view.displayed_file_path().map(Path::to_owned)
}
