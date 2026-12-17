use super::*;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Stop {
    Scope,
    Repository,
    Comparison,
    Refresh,
    Collapse,
    Stacked,
    Split,
    Wrap,
    Space,
    Tests,
    TreeToggle,
    Headers,
    Divider,
    Folders,
    Tree,
}

use Stop::*;

pub(super) const FOCUS: u32 = 0x346bf1;

impl DiffPanelState {
    pub(in crate::ui::panels) fn focus_last(&mut self, window: &mut Window, cx: &mut App) -> bool {
        let nav = &mut self.navigation;
        let Some(&last) = nav.order.last() else {
            return false;
        };
        if last == Headers
            && let Some(state) = &self.state
        {
            nav.header = (state.read(cx).files().len() * 2).saturating_sub(1);
            nav.headers.scroll_to_item(nav.header / 2);
        }
        nav.handles[&last].focus(window, cx);
        true
    }

    // A restored diff can open before its first patch has arrived. Give the
    // scope control its permanent handle now so a later reply never steals
    // focus from a control the user has moved to in the meantime.
    pub(in crate::ui::panels) fn focus_scope(&mut self, window: &mut Window, cx: &mut App) {
        let focus = self
            .navigation
            .handles
            .entry(Scope)
            .or_insert_with(|| cx.focus_handle());
        self.menu.focus = Some(focus.clone());
        focus.focus(window, cx);
    }
}

// The focus outline moves with the arrow keys. The filled row only changes
// when a file or folder is activated. Row numbers change after filtering.
#[derive(Default)]
pub(super) struct TreeFocus {
    pub cursor: Option<PathBuf>,
    pub selection: Option<PathBuf>,
}

impl TreeFocus {
    pub fn select(&mut self, path: &Path) {
        self.cursor = Some(path.to_owned());
        self.selection = self.cursor.clone();
    }

    pub fn index(&self, rows: &[TreeRow]) -> usize {
        self.cursor
            .as_ref()
            .and_then(|path| rows.iter().position(|row| row.path == *path))
            .unwrap_or(0)
    }

    pub fn retain(&mut self, files: &[DiffFile]) {
        for path in [&mut self.cursor, &mut self.selection] {
            if let Some(p) = path
                && !files
                    .iter()
                    .any(|f| Path::new(f.path().as_str()).starts_with(&*p))
            {
                *path = None;
            }
        }
    }

    pub fn fold(&mut self, folders: &HashSet<PathBuf>) {
        if let Some(cursor) = &self.cursor
            && let Some(parent) = cursor.ancestors().filter(|p| folders.contains(*p)).last()
        {
            self.cursor = Some(parent.to_owned());
        }
    }
}

#[derive(Default)]
pub(super) struct Navigation {
    sheet: bool,
    handles: HashMap<Stop, FocusHandle>,
    order: Vec<Stop>,
    pub current: Option<Stop>,
    header: usize,
    pub headers: ScrollHandle,
    copied: Option<(SharedString, std::time::Instant)>,
    pub tree_focus: TreeFocus,
    pub tree: ScrollHandle,
    tree_width: Option<f32>,
    content_width: Option<f32>,
}

#[derive(Clone, Default)]
pub(super) struct HeaderFocus {
    pub path: Option<SharedString>,
    pub copy: bool,
    pub collapsed: bool,
    pub all_collapsed: bool,
}

impl Navigation {
    const TREE_MIN: f32 = 160.;
    pub(super) const HEADER_HEIGHT: f32 = 32.;

    // The collapsed headers use a plain scroll view. Opening a file switches
    // back to the virtual diff, which remembers its previous scroll position.
    pub(super) fn restore_header(&self, state: &mut DiffState, cx: &mut Context<DiffState>) {
        let index = (-unscale_px(self.headers.offset().y) / Self::HEADER_HEIGHT) as usize;
        if let Some(file) = state.files().get(index) {
            let path = file.path().clone();
            state.scroll_to_file(&path, cx);
        }
    }

    pub(super) fn focus_header(
        &mut self,
        index: usize,
        copy: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.header = 2 * index + usize::from(copy);
        if let Some(handle) = self.handles.get(&Headers) {
            handle.focus(window, cx);
        }
    }

    fn tree_limits(panel_width: f32) -> (f32, f32) {
        // Reserve the panel border, then leave 256px for the diff unless
        // that would shrink the tree below its responsive starting size.
        let row = panel_width - 1.;
        let initial = (row * 0.4).clamp(Self::TREE_MIN, 256.);
        (initial, (row - 256.).clamp(initial, 560.))
    }

    pub fn width(&self, width: f32) -> f32 {
        let (initial, limit) = Self::tree_limits(width);
        self.tree_width
            .unwrap_or(initial)
            .clamp(Self::TREE_MIN, limit)
    }

    fn focused(&self, window: &Window) -> Option<Stop> {
        self.handles
            .iter()
            .find_map(|(id, focus)| focus.is_focused(window).then_some(*id))
    }

    pub fn track(&self, stop: Stop, button: Stateful<Div>) -> Stateful<Div> {
        button.when_some(self.handles.get(&stop), |s, focus| {
            s.track_focus(&focus.clone().tab_stop(self.order.contains(&stop)))
        })
    }

    pub fn button(&self, stop: Stop, button: Stateful<Div>, label: &str) -> Stateful<Div> {
        self.track(stop, button)
            .when(self.current == Some(stop), |s| {
                let layout = matches!(stop, Split | Stacked);
                s.relative()
                    .child(
                        div()
                            .absolute()
                            .inset(px(2.))
                            .rounded(px(if layout { 3. } else { 5. }))
                            .border_2()
                            .border_color(rgb(FOCUS)),
                    )
                    .when(!layout, |s| {
                        s.child(hint(label, (self.sheet || stop == Folders).then_some(4.)))
                    })
            })
    }

    pub(super) fn is_copied(&self, path: &SharedString) -> bool {
        self.copied.as_ref().is_some_and(|(key, _)| key == path)
    }

    pub(super) fn copy_path(&mut self, path: SharedString, cx: &mut Context<Workspace>) {
        cx.write_to_clipboard(ClipboardItem::new_string(path.to_string()));
        let now = std::time::Instant::now();
        self.copied = Some((path, now));
        cx.spawn(async move |weak, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(1000))
                .await;
            let _ = weak.update(cx, |this, cx| {
                let nav = &mut this.panel_state.diff.navigation;
                if nav.copied.as_ref().is_some_and(|(_, time)| *time == now) {
                    nav.copied = None;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub fn header(&self, state: &DiffState, all_collapsed: bool) -> HeaderFocus {
        if self.current != Some(Headers) {
            return HeaderFocus {
                all_collapsed,
                ..Default::default()
            };
        }
        let path = state
            .files()
            .get(self.header / 2)
            .map(|file| file.path().clone());
        let collapsed = path.as_ref().is_some_and(|p| state.is_file_collapsed(p));
        HeaderFocus {
            path,
            copy: self.header % 2 == 1,
            collapsed,
            all_collapsed,
        }
    }
}

pub(in crate::ui::panels) fn hint(text: &str, above_gap: Option<f32>) -> impl IntoElement + use<> {
    deferred(
        div()
            .absolute()
            .left(relative(0.5))
            .when_some(above_gap, |s, gap| s.top(px(-gap)))
            .when(above_gap.is_none(), |s| s.bottom(px(-4.)))
            .child(
                anchored()
                    .anchor(if above_gap.is_some() {
                        Anchor::BottomCenter
                    } else {
                        Anchor::TopCenter
                    })
                    .snap_to_window_with_margin(px(5.))
                    .child(
                        div()
                            .px(px(8.))
                            .pt(px(3.))
                            .pb(px(5.))
                            .rounded(px(6.))
                            .border_1()
                            .border_color(rgb(0x242424))
                            .bg(rgb(0x111111))
                            .text_color(rgb(0xf5f5f5))
                            .text_size(px(12.))
                            .font_weight(FontWeight::NORMAL)
                            .line_height(px(17.))
                            .whitespace_nowrap()
                            .child(text.to_owned()),
                    ),
            ),
    )
    .priority(6)
}

pub(super) struct TreeRow {
    pub path: PathBuf,
    pub depth: usize,
    pub label: String,
    pub file: Option<usize>,
}

// Keyboard movement and painting must agree on which compressed directories
// have rows, including when a parent folder is folded.
pub(super) fn tree_rows(files: &[DiffFile], folded: &HashSet<PathBuf>) -> Vec<TreeRow> {
    let mut children: HashMap<&Path, HashSet<&Path>> = HashMap::new();
    for file in files {
        for child in Path::new(file.path().as_str()).ancestors() {
            if let Some(parent) = child.parent() {
                children.entry(parent).or_default().insert(child);
            }
        }
    }
    let mut rows = Vec::new();
    let mut folders = HashSet::new();
    'files: for (i, file) in files.iter().enumerate() {
        let path = Path::new(file.path().as_str());
        let mut folder = PathBuf::new();
        let mut depth = 0;
        let mut label = String::new();
        for part in path.parent().unwrap_or(Path::new("")).iter() {
            folder.push(part);
            if !label.is_empty() {
                label.push_str(" / ");
            }
            label.push_str(&part.to_string_lossy());
            if children.get(folder.as_path()).is_some_and(|entries| {
                entries.len() == 1 && entries.iter().any(|p| children.contains_key(p))
            }) {
                continue;
            }
            if folders.insert(folder.clone()) {
                rows.push(TreeRow {
                    path: folder.clone(),
                    depth,
                    label: std::mem::take(&mut label),
                    file: None,
                });
            }
            if folded.contains(&folder) {
                continue 'files;
            }
            depth += 1;
            label.clear();
        }
        rows.push(TreeRow {
            path: path.to_path_buf(),
            depth,
            label: path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            file: Some(i),
        });
    }
    rows
}

impl Workspace {
    pub(super) fn prepare_diff_navigation(
        &mut self,
        width: f32,
        window: &mut Window,
        cx: &Context<Self>,
    ) {
        let sheet = self.panel_sheet(window);
        let source = self
            .diff_source
            .as_ref()
            .unwrap_or(&WorkspaceAction::Diff(None));
        let roots = self.review_roots();
        let repository = roots.len() > 1
            && !matches!(
                source,
                WorkspaceAction::TurnDiff(..) | WorkspaceAction::Review { .. }
            );
        let comparison = width >= if repository { 465. } else { 397. }
            && matches!(
                source,
                WorkspaceAction::Compare(..)
                    | WorkspaceAction::Diff(_)
                    | WorkspaceAction::DiffIgnoringSpace(_)
            );
        let diff = &mut self.panel_state.diff;
        let Some(entity) = diff.state.as_ref() else {
            return;
        };
        let state = entity.read(cx);
        let files = state.files();
        let has_files = !files.is_empty() || diff.filter.hidden && !diff.filter.complete.is_empty();
        let nav = &mut diff.navigation;
        nav.sheet = sheet;
        let content_width = if diff.show_tree && !files.is_empty() {
            width - nav.width(width)
        } else {
            width
        };
        // Diff lays out headers using the previous frame's viewport. Repaint
        // once after a resize so the counts stay visible without another key.
        if nav.content_width.replace(content_width) != Some(content_width) {
            window.on_next_frame(|window, _| window.refresh());
        }
        let mut order = vec![Scope];
        if repository {
            order.push(Repository);
        }
        if comparison {
            order.push(Comparison);
        }
        if !matches!(source, WorkspaceAction::TurnDiff(..)) {
            order.push(Refresh);
        }
        if has_files {
            order.push(Collapse);
        }
        if !repository || width >= 480. {
            order.push(if state.mode() == DiffMode::Split {
                Split
            } else {
                Stacked
            });
        }
        order.extend([Wrap, Space]);
        if !diff.filter.tests.is_empty() {
            order.push(Tests);
        }
        if has_files {
            order.push(TreeToggle);
        }
        if !files.is_empty() {
            order.push(Headers);
            nav.header = nav.header.min(files.len() * 2 - 1);
            if diff.show_tree {
                order.push(Divider);
                if files.iter().any(|file| file.path().contains('/')) {
                    order.push(Folders);
                }
                order.push(Tree);
            }
        }
        for stop in order.iter().copied().chain([Stacked, Split, Comparison]) {
            nav.handles.entry(stop).or_insert_with(|| cx.focus_handle());
        }
        diff.menu.focus = Some(nav.handles[&Scope].clone());
        diff.comparison.button_focus = Some(nav.handles[&Comparison].clone());
        nav.current = if self.panel_state.popup.is_none() {
            nav.focused(window)
                .filter(|id| *id == Tree || window.last_input_was_keyboard())
        } else {
            None
        };
        nav.order = order;
    }

    pub(super) fn diff_navigation_key(
        &mut self,
        k: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let width = self.panel_width(window);
        let diff = &mut self.panel_state.diff;
        let nav = &mut diff.navigation;
        let Some(focus) = nav.focused(window) else {
            return false;
        };
        let Some(entity) = diff.state.clone() else {
            return false;
        };
        let key = k.key.as_str();
        let n = entity.read(cx).files().len();
        if key == "tab" {
            self.hint = None;
            let back = k.modifiers.shift;
            let next_header = focus == Headers
                && if back {
                    nav.header > 0
                } else {
                    nav.header + 1 < n * 2
                };
            let next = if next_header {
                if back {
                    nav.header -= 1;
                } else {
                    nav.header += 1;
                }
                Headers
            } else {
                let Some(index) = nav.order.iter().position(|&id| {
                    id == focus || matches!((id, focus), (Stacked, Split) | (Split, Stacked))
                }) else {
                    return false;
                };
                let next = if back {
                    index.checked_sub(1)
                } else {
                    Some(index + 1)
                };
                let Some(&stop) = next.and_then(|i| nav.order.get(i)) else {
                    if back {
                        window.focus_prev(cx);
                    } else if nav.sheet
                        && let Some(first) = self.panel_state.tab_controls.first()
                    {
                        let strip = &self.area_focus.navigation["panel-tabs-viewport"];
                        if strip.is_rendered(window) {
                            strip.focus(window, cx);
                        } else {
                            first.focus(window, cx);
                        }
                    } else {
                        window.focus_next(cx);
                    }
                    cx.notify();
                    return true;
                };
                if stop == Headers {
                    nav.header = if back { n * 2 - 1 } else { 0 };
                }
                stop
            };
            if next == Headers {
                nav.headers.scroll_to_item(nav.header / 2);
                if let Some(file) = entity.read(cx).files().get(nav.header / 2) {
                    let path = file.path().clone();
                    entity.update(cx, |state, cx| state.scroll_to_file(&path, cx));
                }
            }
            nav.handles[&next].focus(window, cx);
        } else if matches!(focus, Stacked | Split)
            && matches!(key, "left" | "right" | "home" | "end")
        {
            let next = match key {
                "home" => Stacked,
                "end" => Split,
                _ if focus == Split => Stacked,
                _ => Split,
            };
            nav.handles[&next].focus(window, cx);
        } else if focus == Headers && matches!(key, "enter" | "space") {
            let Some(file) = entity.read(cx).files().get(nav.header / 2) else {
                return false;
            };
            let path = file.path().clone();
            if nav.header % 2 == 1 {
                nav.copy_path(path, cx);
            } else {
                entity.update(cx, |state, cx| {
                    let collapsed = state
                        .files()
                        .iter()
                        .all(|file| state.is_file_collapsed(file.path()));
                    state.set_file_collapsed(&path, !state.is_file_collapsed(&path), cx);
                    if collapsed {
                        nav.restore_header(state, cx);
                    }
                });
            }
        } else if focus == Divider && matches!(key, "left" | "right" | "home" | "end") {
            let (_, limit) = Navigation::tree_limits(width);
            let current = nav.width(width);
            nav.tree_width = Some(
                match key {
                    "home" => Navigation::TREE_MIN,
                    "end" => limit,
                    "left" => current + 16.,
                    _ => current - 16.,
                }
                .clamp(Navigation::TREE_MIN, limit),
            );
        } else if focus == Tree {
            let rows = tree_rows(entity.read(cx).files(), &diff.folded);
            if rows.is_empty() {
                return false;
            }
            let i = nav.tree_focus.index(&rows);
            let item = &rows[i];
            let folder = item.file.is_none();
            let collapsed = diff.folded.contains(&item.path);
            let next = match key {
                "up" => i.saturating_sub(1),
                "down" => (i + 1).min(rows.len() - 1),
                "home" => 0,
                "end" => rows.len() - 1,
                "left" if folder && !collapsed => {
                    diff.folded.insert(item.path.clone());
                    i
                }
                "left" => rows[..i]
                    .iter()
                    .rposition(|row| row.depth < item.depth)
                    .unwrap_or(i),
                "right" if folder && collapsed => {
                    diff.folded.remove(&item.path);
                    i
                }
                "right" if folder => (i + 1).min(rows.len() - 1),
                "right" => i,
                "space" | "enter" => {
                    nav.tree_focus.select(&item.path);
                    if let Some(index) = item.file {
                        let path = entity.read(cx).files()[index].path().clone();
                        entity.update(cx, |s, cx| {
                            s.set_file_collapsed(&path, false, cx);
                            s.scroll_to_file(&path, cx);
                        });
                    } else if !diff.folded.remove(&item.path) {
                        diff.folded.insert(item.path.clone());
                    }
                    i
                }
                _ => return false,
            };
            nav.tree_focus.cursor = Some(rows[next].path.clone());
            nav.tree.scroll_to_item(next);
        } else {
            // Enter and Space on actual buttons use GPUI's normal click handler.
            return false;
        }
        cx.notify();
        true
    }
}
