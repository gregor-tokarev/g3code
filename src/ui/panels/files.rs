mod autosave;
mod diagram;
mod find;
pub(super) use autosave::AfterSave;
pub(in crate::ui) use autosave::Autosave;
pub(super) use diagram::supported as diagram_supported;
mod icons;
mod web;
pub(super) use web::html_supported;
mod markdown;
pub(in crate::ui) use markdown::supported as markdown_supported;
mod navigation;
use navigation::{FileMenu, Location};
mod picture;
mod table;
pub(super) use table::source_fields;
pub(in crate::ui) use table::{Preview as TablePreview, supported as table_supported};
mod review;
pub(in crate::ui) use review::FileReview;

use super::*;
pub(in crate::ui) use icons::{drag_file_icon, file_icon, specific_file_icon};
use kit::component::{
    input::{GutterStyle, LineDecoration, LineDecorationProvider, RopeExt},
    tooltip::Tooltip,
};
use std::{collections::BTreeMap, path::Path, rc::Rc};
use unicode_segmentation::UnicodeSegmentation;

pub(super) fn preview_reason(error: &str) -> Option<&'static str> {
    if error.starts_with("Cannot display a binary file") {
        Some("This file contains binary data.")
    } else if error == "File is larger than 2 MB" {
        Some("This file exceeds the 2 MB text preview limit.")
    } else if error == "File is binary or larger than 2 MB" {
        Some("This file is binary or larger than 2 MB.")
    } else {
        None
    }
}

// The explorer truncates the first part of a name at its end. Prefer
// keeping short extensions. Long extensions and undotted names split
// near the middle, without cutting through combined characters.
pub(super) fn tree_label(name: &str, available: Pixels, window: &Window) -> (Div, bool) {
    let style = window.text_style();
    let shape = |text: &str| {
        window.text_system().shape_line(
            text.to_owned().into(),
            px(12.),
            &[style.to_run(text.len())],
            None,
        )
    };
    let line = shape(name);
    if line.width <= available {
        return (div().whitespace_nowrap().child(line.text), false);
    }
    if name.contains(" / ") {
        let mut label = row().min_w_0().overflow_hidden();
        for (i, part) in name.split(" / ").enumerate() {
            if i != 0 {
                label = label.child(div().flex_none().child(" / "));
            }
            label = label.child(div().min_w_0().truncate().child(part.to_owned()));
        }
        return (label, true);
    }
    let split = if name.encode_utf16().count() < 5 {
        0
    } else if let Some((stem, ext)) = name.rsplit_once('.')
        && ext.encode_utf16().count() <= 10
    {
        stem.len() + 1
    } else {
        let middle = name.graphemes(true).count().div_ceil(2);
        name.grapheme_indices(true)
            .enumerate()
            .filter(|(_, (i, _))| {
                *i != 0
                    && !name[..*i].ends_with(char::is_whitespace)
                    && !name[*i..].starts_with(char::is_whitespace)
            })
            .min_by_key(|(n, _)| n.abs_diff(middle))
            .map_or(0, |(_, (i, _))| i)
    };
    let suffix = shape(&name[split..]);
    let space = available - suffix.width;
    if space <= px(0.) {
        return (
            div()
                .min_w_0()
                .w(available)
                .truncate()
                .text_ellipsis_start()
                .child(suffix.text),
            true,
        );
    }
    // The browser reserves all of the suffix, then clips the prefix in a
    // separate box. It keeps the first character even when that clips the
    // ellipsis itself. Measure the shaped line so kerning and spaces count.
    let prefix = &name[..split];
    let limit = line.index_for_x(space - shape("…").width).unwrap_or(split);
    let end = prefix
        .grapheme_indices(true)
        .map(|(i, g)| i + g.len())
        .take_while(|i| *i <= limit)
        .last()
        .or_else(|| prefix.graphemes(true).next().map(str::len))
        .unwrap_or(0);
    let label = row()
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .child(
            div()
                .w(space)
                .flex_none()
                .overflow_hidden()
                .child(format!("{}…", &prefix[..end])),
        )
        .child(div().flex_none().child(suffix.text));
    (label, true)
}

#[derive(Default)]
pub(super) struct FileState {
    // None lists the current checkout with relative paths. A project mention
    // receives absolute paths from its own registered workspace.
    pub(super) project_root: Option<PathBuf>,
    // Extra roots are granted by a local breadcrumb click for this view.
    // Neither a saved tab nor a received Markdown path can grant one.
    pub(super) local_roots: HashSet<PathBuf>,
    listed_expansions: Option<HashSet<PathBuf>>,
    pub(super) other_expansions: HashMap<PathBuf, HashSet<PathBuf>>,
    pub(super) local_documents: HashMap<PathBuf, PathBuf>,
    pub(super) crumb_controls: Vec<FocusHandle>,
    crumb_buttons: Vec<ScrollHandle>,
    editor_button: ScrollHandle,
    pub(super) crumb_scroll: ScrollHandle,
    crumb_path: std::cell::RefCell<Option<(PathBuf, PathBuf)>>,
    crumb_width: Rc<std::cell::Cell<Pixels>>,
    pub(super) show_search: bool,
    pub(super) resizing: bool,
    pub(super) tree_width: Option<f32>,
    pub(super) wrap: Option<bool>,
    pub(super) preview: bool,
    pub(super) revealed_row: Option<usize>,
    center_reveal: Rc<std::cell::Cell<bool>>,
    // The active editor owns any unsaved changes. Reopen clean tabs through
    // the server to pick up changes made by tools or by another client.
    pub(super) tabs: Vec<PathBuf>,
    pub(super) preview_tab: Option<PathBuf>,
    // An unreadable file keeps its tab, never an editable empty buffer.
    pub(super) unavailable: Option<(PathBuf, String)>,
    picture: Option<picture::Picture>,
    finder: Option<find::Finder>,
    pub(super) directories: Vec<PathBuf>,
    pub(super) ignored: HashSet<PathBuf>,
    copied: Option<Task<()>>,
    pub(super) prefer_preview: bool,
    search: Option<Entity<InputState>>,
    active: Option<usize>,
    selected_folder: Option<PathBuf>,
    grab: Rc<std::cell::Cell<Point<Pixels>>>,
    tree_selection: Option<TreeSelection>,
    pub(super) expanded: HashSet<PathBuf>,
    pub(super) visited: HashSet<PathBuf>,
    // Each folder tab owns the breadcrumb trail it was opened from. The
    // empty path is the standalone Files explorer. Its trail may be empty.
    pub(super) folders: BTreeMap<PathBuf, PathBuf>,
    // Only the last clean preview referenced by a folder trail is retained.
    // Never serialize the file's contents or carry it into another checkout.
    pub(super) previous: Option<(PathBuf, String, String)>,
    pub(super) location: PathBuf,
    pub(super) seen_folders: HashSet<PathBuf>,
    filter_target: Option<PathBuf>,
    pub(super) tree_open: Option<PathBuf>,
    menu: FileMenu,
    pub(super) tree_focus: Option<FocusHandle>,
    pub(super) return_row: Option<PathBuf>,
    pub(super) return_crumb: Option<usize>,
    pub(super) hidden: bool,
    query: String,
    cached: Option<Rc<Vec<Entry>>>,
    scroll: UniformListScrollHandle,
    tree_hover: Option<usize>,
    tree_paged: bool,
    hovered_row: Option<usize>,
    source_bounds: Rc<std::cell::Cell<Bounds<Pixels>>>,
    preview_scroll: ScrollHandle,
    preview_positions: HashMap<PathBuf, Point<Pixels>>,
    preview_focus: Option<FocusHandle>,
    preview_cache: std::cell::RefCell<Option<markdown::Preview>>,
    diagram: Option<diagram::Diagram>,
    diagram_renderer: diagram::Renderer,
    // A new diagram may open in source mode, without creating a replacement
    // preview. Keep the renderer's idle shutdown alive across that switch.
    diagram_job: Option<Task<()>>,
    web: std::cell::RefCell<Option<web::Preview>>,
    table: std::cell::RefCell<Option<table::Preview>>,
    table_positions: HashMap<PathBuf, usize>,
    pub(super) follow_link: Option<PathBuf>,
}

struct Entry {
    path: PathBuf,
    last: PathBuf,
    depth: usize,
    folder: bool,
    open: bool,
    ignored: bool,
}

// A selection in the tree can contain several paths, or be empty after a
// drag. Neither case should replace the document being previewed.
struct TreeSelection {
    anchor: PathBuf,
    cursor: PathBuf,
    paths: Rc<[(PathBuf, bool)]>,
}

enum TreePick {
    All,
    Toggle,
    Range { additive: bool },
    Step { previous: usize },
}

impl Entry {
    fn reference(&self) -> (PathBuf, bool) {
        (self.last.clone(), self.folder)
    }
    fn represents(&self, path: &Path) -> bool {
        // A collapsed directory chain has a single row for several paths.
        path.starts_with(&self.path) && self.last.starts_with(path)
    }
}

#[derive(Default)]
struct Folder {
    dirs: BTreeMap<PathBuf, Folder>,
    files: Vec<PathBuf>,
}

impl Folder {
    fn folder(&mut self, path: &Path) -> &mut Folder {
        let mut node = self;
        let mut sub = PathBuf::new();
        for part in path {
            sub.push(part);
            node = node.dirs.entry(sub.clone()).or_default();
        }
        node
    }
    fn flatten(
        mut self,
        expanded: &HashSet<PathBuf>,
        visited: &HashSet<PathBuf>,
        filtered: &HashSet<&Path>,
        search: bool,
        depth: usize,
        rows: &mut Vec<Entry>,
    ) {
        let compare = |a: &PathBuf, b: &PathBuf| {
            g3_server::compare_file_names(
                &a.file_name().unwrap_or_default().to_string_lossy(),
                &b.file_name().unwrap_or_default().to_string_lossy(),
            )
        };
        let mut directories = self.dirs.into_iter().collect::<Vec<_>>();
        directories.sort_by(|(a, _), (b, _)| compare(a, b));
        self.files.sort_by(compare);
        for (path, mut folder) in directories {
            let open = search || expanded.contains(&path);
            let mut last = path.clone();
            // Like the lazy tree in T3, a folder is named on its own until
            // the user first opens it. Single-directory chains then share
            // the first row and their children use one indentation level.
            if open || visited.contains(&path) {
                while folder.files.is_empty()
                    && folder.dirs.len() == 1
                    && !filtered.contains(last.as_path())
                {
                    let Some((child, nested)) = folder.dirs.pop_first() else {
                        break;
                    };
                    last = child;
                    folder = nested;
                }
            }
            rows.push(Entry {
                path,
                last,
                depth,
                folder: true,
                open,
                ignored: false,
            });
            if open {
                folder.flatten(expanded, visited, filtered, search, depth + 1, rows);
            }
        }
        rows.extend(self.files.into_iter().map(|path| Entry {
            last: path.clone(),
            path,
            depth,
            folder: false,
            open: false,
            ignored: false,
        }));
    }
}

impl FileState {
    pub(super) fn scrollable_preview(&self, window: &Window) -> Option<&FocusHandle> {
        self.preview_focus.as_ref().filter(|focus| {
            focus.is_rendered(window) && self.preview_scroll.max_offset().y > px(0.)
        })
    }

    pub(super) fn focused_entry(&self) -> Option<PathBuf> {
        self.cached
            .as_ref()?
            .get(self.active?)
            .map(|row| row.last.clone())
    }

    pub(super) fn folder_key(&self) -> Option<&Path> {
        (!self.location.as_os_str().is_empty()).then_some(self.location.as_path())
    }

    pub(super) fn width_limit(width: f32) -> f32 {
        (width - 257.).clamp(160., 560.)
    }
    fn width(&self, width: f32) -> f32 {
        self.tree_width
            .unwrap_or(256.)
            .clamp(160., Self::width_limit(width))
    }

    fn clear_search(&mut self, window: &mut Window, cx: &mut App) {
        if let Some(search) = &self.search {
            search.update(cx, |q, cx| q.set_value("", window, cx));
        }
        // InputState::set_value is silent. Reset the filter and the
        // displayed value together even when the tree is hidden.
        self.query.clear();
        self.refresh();
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
    }

    pub(super) fn refresh(&mut self) {
        self.cached = None;
        self.active = None;
        self.tree_hover = None;
    }
    pub(super) fn reveal(&mut self, path: &Path, at_line: bool, temporary: bool) {
        // A temporary tab can show several documents in turn. Each keeps
        // its own reading position, including when reopened in source mode.
        if let Some(preview) = self.preview_cache.get_mut().take() {
            let offset = self.preview_scroll.offset();
            if offset.y < px(0.) {
                self.preview_positions.insert(preview.path, offset);
            } else {
                self.preview_positions.remove(&preview.path);
            }
        }
        self.preview_scroll.set_offset(
            self.preview_positions
                .get(path)
                .copied()
                .unwrap_or_default(),
        );
        self.web.get_mut().take();
        self.diagram = None;
        if !diagram_supported(path) {
            self.diagram_job = None;
            self.diagram_renderer = Default::default();
        }
        if let Some(table) = self.table.get_mut().take() {
            let (file, row) = table.position();
            self.table_positions.insert(file, row);
        }
        self.unavailable = None;
        self.picture = None;
        self.finder = None;
        self.revealed_row = None;
        self.center_reveal = Rc::new(std::cell::Cell::new(at_line));
        self.selected_folder = None;
        self.hovered_row = None;
        self.copied = None;
        self.preview = self.prefer_preview && markdown::supported(path) && !at_line;
        // A single click reuses the temporary tab. Existing kept tabs stay
        // kept even when the user selects them again from the file tree.
        if self.tabs.iter().any(|p| p == path) {
            if !temporary {
                self.keep_tab(path);
            }
        } else if temporary {
            if let Some(slot) = self
                .tabs
                .iter_mut()
                .find(|p| self.preview_tab.as_ref() == Some(p))
            {
                *slot = path.to_owned();
            } else {
                self.tabs.push(path.to_owned());
            }
            self.preview_tab = Some(path.to_owned());
        } else {
            self.tabs.push(path.to_owned());
        }
        self.expand_parents(path);
        self.refresh();
    }
    fn expand_parents(&mut self, path: &Path) {
        for parent in path.ancestors().skip(1) {
            self.expanded.insert(parent.to_owned());
            self.visited.insert(parent.to_owned());
        }
    }
    pub(super) fn keep_tab(&mut self, path: &Path) {
        if self.preview_tab.as_deref() == Some(path) {
            self.preview_tab = None;
        }
    }
    pub(super) fn close_tab(&mut self, path: &Path) {
        if self.picture.as_ref().is_some_and(|p| p.path == path) {
            self.picture = None;
        }
        if self
            .unavailable
            .as_ref()
            .is_some_and(|(file, _)| file == path)
        {
            self.unavailable = None;
        }
        self.keep_tab(path);
        self.tabs.retain(|p| p != path);
    }
    fn toggle_dir(&mut self, path: PathBuf) {
        self.visited.insert(path.clone());
        if !self.expanded.remove(&path) {
            self.expanded.insert(path);
        }
        self.cached = None;
    }
    fn entries(&mut self, files: &[PathBuf]) -> Rc<Vec<Entry>> {
        let search = !self.query.is_empty();
        self.cached
            .get_or_insert_with(|| {
                let mut tree = Folder::default();
                // A search adds results to the already listed folders. Hiding
                // siblings must not turn a known folder into a compact chain.
                let mut filtered = HashSet::new();
                for directory in &self.directories {
                    if !search
                        || directory
                            .to_string_lossy()
                            .to_lowercase()
                            .contains(&self.query)
                    {
                        tree.folder(directory);
                    } else if let Some(parent) = directory.parent()
                        && self.visited.contains(parent)
                    {
                        filtered.insert(parent);
                    }
                }
                for path in files {
                    if !search || path.to_string_lossy().to_lowercase().contains(&self.query) {
                        tree.folder(path.parent().unwrap_or(Path::new("")))
                            .files
                            .push(path.clone());
                    } else if let Some(parent) = path.parent()
                        && self.visited.contains(parent)
                    {
                        filtered.insert(parent);
                    }
                }
                let mut rows = Vec::new();
                let tree = if let Some(root) = &self.project_root {
                    std::mem::take(tree.folder(root))
                } else {
                    tree
                };
                tree.flatten(
                    &self.expanded,
                    &self.visited,
                    &filtered,
                    search,
                    0,
                    &mut rows,
                );
                if !self.ignored.is_empty() {
                    let is_ignored = |path: &Path| {
                        path.ancestors()
                            .any(|p| !p.as_os_str().is_empty() && self.ignored.contains(p))
                    };
                    for row in &mut rows {
                        row.ignored = is_ignored(&row.path) || is_ignored(&row.last);
                    }
                }
                if search {
                    self.active = rows.iter().position(|entry| {
                        entry
                            .last
                            .to_string_lossy()
                            .to_lowercase()
                            .contains(&self.query)
                    });
                }
                Rc::new(rows)
            })
            .clone()
    }
}

impl Workspace {
    pub(in crate::ui) fn tree_request(
        &mut self,
        id: Id,
        action: WorkspaceAction,
    ) -> Option<Request> {
        let files = &mut self.panel_state.files;
        let Some(root) = &files.project_root else {
            return Some(Request::Workspace(id, action));
        };
        if let Some(project) = self.state.projects.iter().find(|p| p.path == *root) {
            return Some(Request::ProjectFile(id, project.id, action));
        }
        if self.client.local.is_none() || !files.local_roots.contains(root) {
            return None;
        }
        files.listed_expansions = Some(files.expanded.clone());
        let expanded = files
            .expanded
            .iter()
            .filter(|p| p.starts_with(root))
            .cloned()
            .collect();
        Some(Request::DesktopTree(id, root.clone(), expanded))
    }

    pub(in crate::ui) fn file_request(
        projects: &[Project],
        id: Id,
        action: WorkspaceAction,
        provider: &str,
    ) -> Request {
        if let WorkspaceAction::Read(path) = &action
            && path.is_absolute()
            && let Some(project) = projects
                .iter()
                .filter(|p| path.starts_with(&p.path))
                .max_by_key(|p| p.path.components().count())
        {
            return Request::ProjectFile(id, project.id, action);
        }
        if let WorkspaceAction::Read(path) = &action
            && path.is_absolute()
            && path.ends_with("SKILL.md")
        {
            return Request::Workspace(
                id,
                WorkspaceAction::ProviderSkills {
                    provider: provider.to_owned(),
                    instructions: Some(path.clone()),
                },
            );
        }
        Request::Workspace(id, action)
    }
    pub(in crate::ui) fn displayed_file_path(&self) -> Option<&Path> {
        let files = &self.panel_state.files;
        self.selected
            .and_then(|id| self.docs.get(&id))
            .map(|doc| doc.path.as_path())
            .or_else(|| files.picture.as_ref().map(|p| p.path.as_path()))
            .or_else(|| files.unavailable.as_ref().map(|(path, _)| path.as_path()))
    }

    pub(super) fn last_tree_control(&self, window: &Window, cx: &App) -> Option<FocusHandle> {
        let state = &self.panel_state.files;
        if state.cached.as_ref().is_some_and(|rows| !rows.is_empty())
            && let Some(tree) = &state.tree_focus
            && tree.is_rendered(window)
        {
            return Some(tree.clone());
        }
        let toggle = &self.area_focus.navigation["collapse-folders"];
        if toggle.is_rendered(window) {
            return Some(toggle.clone());
        }
        let input = state.search.as_ref()?.read(cx).focus_handle(cx);
        input.is_rendered(window).then_some(input)
    }

    pub(super) fn focus_last_tree_control(&self, window: &mut Window, cx: &mut App) -> bool {
        let Some(target) = self.last_tree_control(window, cx) else {
            return false;
        };
        target.focus(window, cx);
        if let Some(input) = &self.panel_state.files.search
            && input.read(cx).focus_handle(cx) == target
        {
            input.update(cx, |input, cx| input.select_all(window, cx));
        }
        true
    }

    pub(super) fn reset_tree_layout(&mut self, resize: bool, window: &mut Window, cx: &mut App) {
        let document = (resize && self.panel == Some(Panel::Document))
            .then(|| self.displayed_file_path().map(Path::to_owned))
            .flatten();
        let state = &mut self.panel_state.files;
        if !state.query.is_empty() {
            state.clear_search(window, cx);
        }
        if resize {
            // A new sheet or dock has a fresh tree. Keep expanded folders,
            // then reveal the current tab even if its parent was collapsed.
            state.visited.clone_from(&state.expanded);
            if let Some(path) = document {
                state.expand_parents(&path);
            }
            state.filter_target = None;
            state.selected_folder = state.folder_key().map(Path::to_owned);
            state.tree_selection = None;
            state.tree_paged = false;
            state.return_row = None;
            state.refresh();
            state.scroll.scroll_to_item_strict(0, ScrollStrategy::Top);
        }
    }
    fn file_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<InputState> {
        if self.panel_state.files.search.is_none() {
            let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search files"));
            cx.subscribe_in(
                &search,
                window,
                |this, entity, event: &InputEvent, _window, cx| {
                    if matches!(event, InputEvent::Change) && !entity.read(cx).is_composing() {
                        let query = entity.read(cx).value().trim().to_lowercase();
                        let s = &mut this.panel_state.files;
                        if s.query != query {
                            s.query = query;
                            s.refresh();
                            s.scroll.scroll_to_item(0, ScrollStrategy::Top);
                        }
                    }
                    cx.notify();
                },
            )
            .detach();
            self.panel_state.files.search = Some(search);
        }
        let search = self.panel_state.files.search.clone().unwrap();
        if self.panel_state.files.show_search {
            self.panel_state.files.show_search = false;
            search.update(cx, |input, cx| input.focus(window, cx));
        }
        search
    }
    pub(super) fn save_file_tree_width(&mut self) {
        let width = self.panel_state.files.tree_width;
        self.panel_state.explorer_width = width;
        if let Some(dir) = self.client.recovery_dir.parent()
            && let Err(error) = std::fs::write(
                dir.join("file-explorer-width"),
                width.unwrap_or(256.).to_string(),
            )
        {
            self.toast = Some(format!("Could not save the file explorer width. {error}"));
        }
    }

    pub(super) fn prefer_markdown(&mut self, enabled: bool) {
        let state = &mut self.panel_state;
        state.markdown_preference = Some(enabled);
        state.files.prefer_preview = enabled;
        if let Some(dir) = self.client.recovery_dir.parent()
            && let Err(error) = std::fs::write(dir.join("render-markdown"), enabled.to_string())
        {
            self.toast = Some(format!(
                "Could not save the Markdown view preference. {error}"
            ));
        }
    }
    // A pointer click, a tree menu action and a drag all select a real
    // item from this explorer. Never infer local access from a link.
    pub(in crate::ui) fn remember_tree_entry(&mut self, path: &Path, folder: bool) {
        let state = &mut self.panel_state.files;
        let Some(root) = &state.project_root else {
            return;
        };
        if self.client.local.is_none()
            || !state.local_roots.contains(root)
            || !path.starts_with(root)
        {
            return;
        }
        if folder {
            if state.directories.iter().any(|dir| dir == path) {
                state.local_roots.insert(path.to_owned());
            }
        } else if self.files.iter().any(|file| file == path) {
            state.local_documents.insert(path.to_owned(), root.clone());
        }
    }

    // This is called only for a native pick/drop or explicit confirmation on
    // this desktop. A synchronized draft on its own cannot grant file access.
    pub(in crate::ui) fn remember_desktop_pick(&mut self, path: &Path, folder: bool) {
        let Some(thread) = self.current() else {
            return;
        };
        if self.client.local.is_none() || !path.is_absolute() || path.starts_with(&thread.cwd) {
            return;
        }
        self.panel_state.set_owner((thread.id, thread.cwd.clone()));
        if folder {
            self.panel_state.files.local_roots.insert(path.to_owned());
        } else if let Some(root) = path.parent() {
            self.panel_state
                .files
                .local_documents
                .insert(path.to_owned(), root.to_owned());
        }
    }

    pub(in crate::ui) fn open_attachment_path(
        &mut self,
        owner: Id,
        path: &Path,
        folder: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(thread) = self.current() else {
            return;
        };
        let full = thread.cwd.join(path);
        if self.reply_context(owner).is_none()
            || !self
                .attachments
                .get(&owner)
                .is_some_and(|files| files.contains(&full))
        {
            return;
        }
        let id = thread.id;
        let path = full
            .strip_prefix(&thread.cwd)
            .ok()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(&full);
        if !folder && self.preview_staged_file(Some(owner), &full, window, cx) {
            return;
        }
        if path.is_absolute()
            && self.client.local.is_some()
            && !self
                .state
                .projects
                .iter()
                .any(|p| path.starts_with(&p.path))
            && !(if folder {
                self.panel_state.files.local_roots.contains(path)
            } else {
                self.panel_state.files.local_documents.contains_key(path)
            })
        {
            // Older builds saved absolute shelf paths without recording the
            // native selection. Name the exact target before opening one.
            if path
                .to_str()
                .is_none_or(|p| p.chars().any(char::is_control))
            {
                return;
            }
            let answer = window.prompt(
                PromptLevel::Info,
                "Open this local attachment?",
                Some(&path.display().to_string()),
                &[PromptButton::cancel("Cancel"), PromptButton::new("Open")],
                cx,
            );
            cx.spawn_in(window, async move |view, cx| {
                if !matches!(answer.await, Ok(1)) {
                    return;
                }
                let _ = view.update_in(cx, |ws, window, cx| {
                    if ws.selected != Some(id)
                        || ws.client.local.is_none()
                        || !ws.is_foreground(cx)
                        || ws.reply_context(owner).is_none()
                        || !ws
                            .attachments
                            .get(&owner)
                            .is_some_and(|f| f.contains(&full))
                    {
                        return;
                    }
                    let Ok(path) = full.canonicalize() else {
                        ws.toast = Some("The attached file is no longer available.".into());
                        cx.notify();
                        return;
                    };
                    if path != full || path.is_dir() != folder {
                        ws.toast = Some("The attachment has moved. Choose it again.".into());
                        cx.notify();
                        return;
                    }
                    ws.remember_desktop_pick(&path, folder);
                    ws.open_attachment_path(owner, &path, folder, window, cx);
                });
            })
            .detach();
        } else if folder {
            self.browse_reference_folder(path.to_owned());
        } else if self.guard_document(id, window, cx) {
            self.choose_file(path.to_owned(), false, cx);
        }
        cx.notify();
    }

    fn select_entry(&mut self, path: PathBuf, folder: bool, keep: bool, cx: &mut Context<Self>) {
        self.panel_state.files.tree_selection = None;
        if folder {
            self.panel_state.files.selected_folder = Some(path.clone());
            self.panel_state.files.toggle_dir(path);
            cx.notify();
        } else {
            // Opening a match from this tree keeps the search. Selecting a
            // tab or following a link instead reveals its unfiltered path.
            // A fast read can arrive before GPUI renders another frame of
            // the folder. Capture the cursor here, while its tab is active.
            if self.panel == Some(Panel::Files)
                && let Some(key) = self.active_tab_key()
                && let Some(handle) = self.panel_state.files.tree_focus.clone()
            {
                self.panel_state.focus_memory.insert(
                    key,
                    surfaces::TabFocus {
                        handle,
                        tree_path: Some(path.clone()),
                    },
                );
            }
            self.remember_tree_entry(&path, false);
            self.choose_file(path.clone(), !keep, cx);
            self.panel_state.files.tree_open = Some(path);
        }
    }

    fn extend_tree_selection(&mut self, i: usize, pick: TreePick, cx: &mut Context<Self>) {
        let document = self.displayed_file_path().map(Path::to_owned);
        let state = &mut self.panel_state.files;
        let rows = state.entries(&self.files);
        let Some(entry) = rows.get(i) else { return };
        let selected = state.selected_folder.as_ref().or(document.as_ref());
        let anchor = state
            .tree_selection
            .as_ref()
            .map(|s| &s.anchor)
            .or(selected)
            .and_then(|p| rows.iter().position(|r| r.represents(p)))
            .unwrap_or(i);
        let mut paths = if matches!(pick, TreePick::All | TreePick::Range { additive: false }) {
            Vec::new()
        } else if let Some(old) = &state.tree_selection {
            old.paths.to_vec()
        } else {
            selected
                .and_then(|p| rows.iter().find(|row| row.represents(p)))
                .map(Entry::reference)
                .into_iter()
                .collect()
        };
        let anchor = match pick {
            TreePick::All => {
                paths.extend(rows.iter().map(Entry::reference));
                i
            }
            TreePick::Range { .. } => {
                let prior = paths.iter().map(|(p, _)| p.clone()).collect::<HashSet<_>>();
                paths.extend(
                    rows[anchor.min(i)..=anchor.max(i)]
                        .iter()
                        .filter(|row| !prior.contains(&row.last))
                        .map(Entry::reference),
                );
                anchor
            }
            TreePick::Step { previous } => {
                if previous == i {
                    return;
                }
                if paths.iter().any(|(p, _)| p == &entry.last) {
                    paths.retain(|(p, _)| p != &rows[previous].last);
                } else {
                    paths.push(entry.reference());
                }
                anchor
            }
            TreePick::Toggle => {
                if let Some(at) = paths.iter().position(|(p, _)| p == &entry.last) {
                    paths.remove(at);
                } else {
                    paths.push(entry.reference());
                }
                i
            }
        };
        if let Some((file, false)) = paths.last() {
            self.select_entry(file.clone(), false, false, cx);
        }
        let state = &mut self.panel_state.files;
        state.active = Some(i);
        state.tree_selection = Some(TreeSelection {
            anchor: rows[anchor].last.clone(),
            cursor: entry.last.clone(),
            paths: paths.into(),
        });
        cx.notify();
    }
    pub(in crate::ui) fn choose_file(
        &mut self,
        path: PathBuf,
        temporary: bool,
        cx: &mut Context<Self>,
    ) {
        self.visit_file(path, temporary, false, cx);
    }

    pub(in crate::ui::panels) fn visit_file(
        &mut self,
        path: PathBuf,
        temporary: bool,
        from_tab: bool,
        cx: &mut Context<Self>,
    ) {
        self.cancel_file_open();
        self.panel_state.files.selected_folder = None;
        self.panel_state.files.tree_selection = None;
        if self.displayed_file_path() == Some(path.as_path())
            && self.panel_state.files.unavailable.is_none()
        {
            if !temporary {
                self.panel_state.files.keep_tab(&path);
            }
            if !from_tab {
                self.panel_state.remove_root_explorer();
            }
            self.panel = Some(Panel::Document);
            if let Some(id) = self.selected {
                self.refresh_clean_document(id, cx);
            }
            self.remember_panels();
        } else if !self.flush_document(AfterSave::Open(path.clone(), temporary, from_tab), cx)
            && let Some(id) = self.selected
        {
            if self
                .docs
                .get(&id)
                .is_some_and(|doc| doc.dirty(cx) || doc.reviewing(cx))
            {
                self.toast = Some("Save or discard the open file first.".into());
                self.panel = Some(Panel::Document);
            } else if !self.client.remote && Self::picture_path(&path) {
                if !from_tab {
                    self.panel_state.remove_root_explorer();
                }
                self.open_file_picture(id, path, temporary, false);
            } else {
                self.request_file(id, path, temporary);
                self.panel_state.navigation.from_tab = from_tab;
            }
        }
        cx.notify();
    }
    fn refresh_explorer(&mut self, cx: &mut Context<Self>) {
        self.workspace(WorkspaceAction::Files(String::new()));
        self.retry_missing_file();
        if let Some(id) = self.selected {
            self.refresh_clean_document(id, cx);
        }
        cx.notify();
    }

    fn tree_menu(&mut self, cx: &mut Context<Self>) -> bool {
        let state = &mut self.panel_state.files;
        let rows = state.entries(&self.files);
        let i = state.active.unwrap_or(0);
        let Some(entry) = rows.get(i) else {
            return false;
        };
        let handle = state.scroll.0.borrow().base_handle.clone();
        let rect = handle.bounds();
        let position = point(
            rect.right(),
            rect.top() + handle.offset().y + px((i + 1) as f32 * 24. - 1.),
        );
        state.tree_hover = None;
        self.show_files_menu(
            Location::Entry(entry.last.clone(), entry.folder),
            position,
            cx,
        );
        true
    }

    pub(super) fn file_shortcut(
        &mut self,
        k: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let paged = std::mem::take(&mut self.panel_state.files.tree_paged);
        if self.panel_state.popup == Some(Popup::File) {
            return self.file_menu_key(k, window, cx);
        }
        if self.panel_state.popup.is_none()
            && !k.modifiers.modified()
            && matches!(k.key.as_str(), "up" | "down")
            && self.open_file_dropdown(k.key == "up", window, cx)
        {
            return true;
        }
        if self.table_shortcut(k, window, cx) {
            return true;
        }
        let state = &self.panel_state.files;
        if !k.modifiers.control
            && !k.modifiers.platform
            && !k.modifiers.alt
            && state
                .scrollable_preview(window)
                .is_some_and(|f| f.is_focused(window))
        {
            let scroll = &state.preview_scroll;
            let mut offset = scroll.offset();
            let page = (scroll.bounds().size.height * 0.875).floor();
            let limit = scroll.max_offset().y;
            offset.y = match k.key.as_str() {
                "up" => offset.y + px(40.),
                "down" => offset.y - px(40.),
                "home" => px(0.),
                "end" => -limit,
                "space" if k.modifiers.shift => offset.y + page,
                "pageup" => offset.y + page,
                "pagedown" | "space" => offset.y - page,
                _ => return false,
            }
            .clamp(-limit, px(0.));
            scroll.set_offset(offset);
            cx.notify();
            return true;
        }
        if self.area_focus.navigation["file-divider"].is_focused(window)
            && !k.modifiers.control
            && !k.modifiers.alt
            && !k.modifiers.platform
        {
            let width = self.panel_width(window);
            let current = self.panel_state.files.width(width);
            let max = FileState::width_limit(width);
            let next = match k.key.as_str() {
                "left" => Some(current + 16.),
                "right" => Some(current - 16.),
                "home" => Some(160.),
                "end" => Some(max),
                _ => None,
            };
            if let Some(next) = next {
                self.panel_state.files.tree_width = Some(next.clamp(160., max));
                self.save_file_tree_width();
                cx.notify();
                return true;
            }
        }
        if self.file_review_key(k, window, cx) {
            return true;
        }
        if self.file_find_key(k, window, cx) {
            return true;
        }
        let state = &mut self.panel_state.files;
        let Some(search) = state.search.clone() else {
            return false;
        };
        let tree_focus = state
            .tree_focus
            .as_ref()
            .is_some_and(|h| h.is_focused(window));
        if tree_focus
            && (k.key.eq_ignore_ascii_case("menu")
                || k.modifiers.shift && k.key.eq_ignore_ascii_case("f10"))
        {
            return self.tree_menu(cx);
        }
        if tree_focus && k.modifiers.modified() && !k.modifiers.alt {
            let rows = state.entries(&self.files);
            let i = state.active.unwrap_or(0);
            if i >= rows.len() {
                return false;
            }
            let ctrl = k.modifiers.control || k.modifiers.platform;
            state.tree_hover = None;
            let pick = match k.key.as_str() {
                "a" if ctrl && !k.modifiers.shift => TreePick::All,
                "space" if ctrl => TreePick::Toggle,
                "home" | "end" if k.modifiers.shift => {
                    let next = if k.key == "home" { 0 } else { rows.len() - 1 };
                    state.active = Some(next);
                    state.scroll.scroll_to_item(next, ScrollStrategy::Nearest);
                    cx.notify();
                    return true;
                }
                "up" | "down" if k.modifiers.shift => {
                    let next = if k.key == "up" {
                        i.saturating_sub(1)
                    } else {
                        (i + 1).min(rows.len() - 1)
                    };
                    state.scroll.scroll_to_item(next, ScrollStrategy::Nearest);
                    self.extend_tree_selection(next, TreePick::Step { previous: i }, cx);
                    return true;
                }
                _ => return false,
            };
            self.extend_tree_selection(i, pick, cx);
            return true;
        }
        if k.key == "tab" && !k.modifiers.control && !k.modifiers.alt && !k.modifiers.platform {
            let nav = &self.area_focus.navigation;
            let filter = search.read(cx).focus_handle(cx);
            let tree = state.tree_focus.as_ref();
            let mut order = vec![&nav["refresh-files"], &filter, &nav["collapse-folders"]];
            if let Some(tree) = tree
                && state.cached.as_ref().is_some_and(|r| !r.is_empty())
            {
                order.push(tree);
            }
            order.retain(|handle| handle.is_rendered(window));
            if k.modifiers.shift {
                order.reverse();
            }
            if let Some(pair) = order.windows(2).find(|pair| pair[0].is_focused(window)) {
                pair[1].focus(window, cx);
                if tree.is_some_and(|t| t.is_focused(window)) {
                    state.tree_hover = None;
                    state
                        .scroll
                        .scroll_to_item(state.active.unwrap_or(0), ScrollStrategy::Nearest);
                }
                cx.notify();
                return true;
            }
        }
        if !tree_focus && !search.read(cx).focus_handle(cx).is_focused(window)
            || k.modifiers.modified()
        {
            return false;
        }
        let rows = state.entries(&self.files);
        let selected = state.active.unwrap_or(0);
        match k.key.as_str() {
            "pageup" | "pagedown" if tree_focus => {
                // Page keys move the viewport and leave the focused entry in
                // place. The desktop viewer keeps an eighth of a page visible.
                let scroll = state.scroll.0.borrow().base_handle.clone();
                let page = (scroll.bounds().size.height * 0.875).floor();
                let mut offset = scroll.offset();
                offset.y = if k.key == "pageup" {
                    offset.y + page
                } else {
                    offset.y - page
                }
                .clamp(-scroll.max_offset().y, px(0.));
                // At a scroll limit another page key preserves the tint
                // state of the preceding movement.
                state.tree_paged = paged || offset != scroll.offset();
                scroll.set_offset(offset);
            }
            "home" | "end" | "up" | "down" if tree_focus && !rows.is_empty() => {
                state.tree_hover = None;
                let next = if k.key == "home" {
                    0
                } else if k.key == "end" {
                    rows.len() - 1
                } else if k.key == "up" {
                    selected.saturating_sub(1)
                } else {
                    (selected + 1).min(rows.len() - 1)
                };
                state.active = Some(next);
                // Paging can leave the cursor offscreen. Pressing a key
                // that cannot move it leaves the viewport in place.
                if next != selected {
                    state.scroll.scroll_to_item(next, ScrollStrategy::Nearest);
                } else {
                    state.tree_paged = paged;
                }
            }
            "left" | "right" if tree_focus && selected < rows.len() && state.query.is_empty() => {
                let entry = &rows[selected];
                if entry.folder && (k.key == "right") != entry.open {
                    state.toggle_dir(entry.path.clone());
                } else if k.key == "left" {
                    state.active = rows[..selected]
                        .iter()
                        .rposition(|e| e.depth < entry.depth)
                        .or(Some(selected));
                } else if selected + 1 < rows.len() {
                    state.active = Some(selected + 1);
                }
                state
                    .scroll
                    .scroll_to_item(state.active.unwrap_or(selected), ScrollStrategy::Nearest);
            }
            "enter" | "space" if tree_focus && selected < rows.len() => {
                let entry = &rows[selected];
                self.select_entry(entry.path.clone(), entry.folder, false, cx)
            }
            // With an empty field the sheet's own Escape handler closes it.
            "escape" if !tree_focus && search.read(cx).is_composing() => return true,
            "escape" if !search.read(cx).value().is_empty() => state.clear_search(window, cx),
            "escape" if !tree_focus && !self.panel_sheet(window) => self.focus.focus(window, cx),
            _ => return false,
        }
        cx.notify();
        true
    }
    fn file_tree(&mut self, width: f32, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let sheet = self.panel_sheet(window);
        let compact = window.viewport_size().width < px(640.);
        let tool_size = px(if compact { 28. } else { 24. });
        let target = if self.panel == Some(Panel::Files) {
            self.panel_state.files.folder_key()
        } else {
            self.displayed_file_path()
        };
        if let Some(target) = target
            && Some(target) != self.panel_state.files.filter_target.as_deref()
        {
            let path = target.to_owned();
            let state = &mut self.panel_state.files;
            let from_tree = state.tree_open.as_ref() == Some(&path);
            if !from_tree {
                state.tree_selection = None;
            }
            if self.panel == Some(Panel::Document) {
                state.selected_folder = None;
            }
            if !from_tree && !state.query.is_empty() {
                state.clear_search(window, cx);
            }
            // Returning to the tree with Tab starts at the selected row.
            // Clicking a row keeps the list still. Switching tabs centers it.
            let entries = state.entries(&self.files);
            if state.tree_selection.is_none()
                && let Some(index) = entries.iter().position(|row| row.represents(&path))
            {
                state.active = Some(index);
                if !from_tree {
                    state
                        .scroll
                        .scroll_to_item_strict(index, ScrollStrategy::Center);
                }
            }
            state.filter_target = Some(path);
        }
        if self.panel == Some(Panel::Document)
            && self.panel_state.files.tree_open.is_some()
            && self.displayed_file_path() == self.panel_state.files.tree_open.as_deref()
        {
            let files = &mut self.panel_state.files;
            files.tree_open = None;
            // Extending a selection can asynchronously replace the preview.
            // Keep the next arrow in the tree, even if the editor took
            // focus while the new document was opening.
            if files.tree_selection.is_some()
                && let Some(tree) = &files.tree_focus
            {
                files.show_search = false;
                tree.focus(window, cx);
            }
        }
        let filter = self.file_filter(window, cx);
        let tree = self
            .panel_state
            .files
            .tree_focus
            .get_or_insert_with(|| cx.focus_handle().tab_stop(true))
            .clone();
        let has_folders = self.panel_state.files.project_root.is_none()
            && !self.panel_state.files.directories.is_empty();
        let focus = filter.read(cx).focus_handle(cx).is_focused(window);
        let tree_focused = tree.is_focused(window);
        let rows = self.panel_state.files.entries(&self.files);
        let no_matches = rows.is_empty() && !self.panel_state.files.query.is_empty();
        if let Some(path) = self.panel_state.files.return_row.take()
            && tree_focused
            && let Some(index) = rows.iter().position(|entry| entry.represents(&path))
        {
            self.panel_state.files.active = Some(index);
            self.panel_state
                .files
                .scroll
                .scroll_to_item(index, ScrollStrategy::Nearest);
        }
        let collapse = self
            .panel_state
            .files
            .directories
            .iter()
            .all(|path| self.panel_state.files.expanded.contains(path));
        let tooltip = if collapse {
            "Collapse all folders"
        } else {
            "Expand all folders"
        };
        let document = self.displayed_file_path().map(Path::to_owned);
        let selected = self.panel_state.files.selected_folder.clone().or(document);
        let group = self.panel_state.files.tree_selection.as_ref();
        let selection = group.map(|s| s.paths.clone());
        let cursor = group.and_then(|s| rows.iter().position(|r| r.last == s.cursor));
        let Some(thread) = self.current() else {
            return col();
        };
        let source = Rc::new((thread.id, thread.cwd.clone()));
        let active = self.panel_state.files.active.or_else(|| {
            if cursor.is_some() {
                return cursor;
            }
            if !focus
                && (self.panel == Some(Panel::Files)
                    || self.panel_state.files.preview
                    || self.panel_state.files.picture.is_some())
            {
                rows.iter()
                    .position(|entry| selected.as_ref().is_some_and(|p| entry.represents(p)))
            } else {
                None
            }
        });
        if tree_focused && !rows.is_empty() {
            self.panel_state.files.active = Some(active.unwrap_or(0).min(rows.len() - 1));
        }
        let active = self.panel_state.files.active.or(active);
        let (dark, dim, over) = (!self.state.options.light, self.dim(), self.over());
        let foreground = self.fg();
        let selected_fill = foreground.opacity(0.12);
        let grab = self.panel_state.files.grab.clone();
        let dragging = cx.has_active_drag() && group.is_some_and(|s| s.paths.is_empty());
        let active_guide = active
            .and_then(|i| rows.get(i))
            .and_then(|e| Some((e.depth.checked_sub(1)?, e.path.parent()?.to_owned())));
        let accent = rgb(if dark { 0x009fff } else { 0x0075ad });
        let hovered = self.panel_state.files.tree_hover;
        let filtering = focus && !self.panel_state.files.query.is_empty();
        let focus_color = self.scheme_color("focus", rgb(if dark { 0x346bf1 } else { 0x1b4ed8 }));
        let weak = cx.weak_entity();
        let tree_visible =
            tree_focused && self.panel_state.popup.is_none() && !self.panel_state.files.tree_paged;
        let pointer_in_tree = window.last_input_was_keyboard()
            && window.is_window_hovered()
            && self
                .panel_state
                .files
                .scroll
                .0
                .borrow()
                .base_handle
                .bounds()
                .contains(&window.mouse_position());
        let list = uniform_list("file-tree", rows.len(), move |range, window, _| {
            range
                .map(|i| {
                    let entry = &rows[i];
                    let path = entry.path.clone();
                    let folder = entry.folder;
                    let depth = entry.depth;
                    let selected = selection.as_ref().map_or_else(
                        || selected.as_ref().is_some_and(|p| entry.represents(p)),
                        |paths| paths.iter().any(|(p, _)| *p == entry.last),
                    );
                    let paths = selection
                        .clone()
                        .filter(|_| selected)
                        .unwrap_or_else(|| Rc::from([entry.reference()]));
                    let drag = composer::reference::TreeDrag {
                        source: source.clone(),
                        paths,
                        shift: Point::default(),
                        depth,
                        open: entry.open,
                        width: px((width - 33.).max(1.)),
                        dark,
                    };
                    let focused = Some(i) == active
                        && (tree_focused || filtering && hovered.is_none_or(|j| j == i));
                    let name = entry
                        .last
                        .strip_prefix(path.parent().unwrap_or(Path::new("")))
                        .unwrap_or(&entry.last)
                        .iter()
                        .map(|part| path_label(&part.to_string_lossy()))
                        .collect::<Vec<_>>()
                        .join(" / ");
                    // Compact rows use 80% of the normal 8 px padding and
                    // 6 px gap. Each nested guide adds a half icon minus
                    // half its stroke plus the level spacing and row gap.
                    let padding = 8. * 0.8;
                    let gap = 6. * 0.8;
                    let indent = (7.5 + padding + gap) * depth as f32;
                    let available = width - 33. - 2. * padding - 16. - gap - indent;
                    let (label, clipped) = tree_label(&name, px(available.max(0.)), window);
                    let glyph = if folder {
                        row().w(px(16.)).flex_none().justify_center().child(
                            icon(if entry.open {
                                "chevron-down"
                            } else {
                                "chevron-right"
                            })
                            .size(px(19.))
                            .text_color(if selected {
                                foreground
                            } else {
                                dim
                            }),
                        )
                    } else {
                        file_icon(&path, 16., dark)
                    }
                    .when(entry.ignored, |s| s.opacity(0.6));
                    let ignored = entry.ignored;
                    let weak = weak.clone();
                    let menu = weak.clone();
                    let hover = weak.clone();
                    let drag_view = weak.clone();
                    let down = grab.clone();
                    let start = grab.clone();
                    let origin = entry.last.clone();
                    let target = entry.last.clone();
                    row()
                        .id(("file", i))
                        .relative()
                        .w_full()
                        .h(px(24.))
                        .flex_none()
                        .gap(px(gap))
                        .rounded(px(6.))
                        .pl(px(padding + indent))
                        .pr(px(padding))
                        .text_size(px(12.))
                        .when(ignored, |s| s.text_color(dim.opacity(0.65)))
                        .when(selected, |s| s.bg(selected_fill))
                        .when(dragging && Some(i) == active, |s| {
                            s.bg(selected_fill).opacity(0.5)
                        })
                        .when(!selected && tree_visible, |s| {
                            // Keyboard movement suppresses GPUI's hover style.
                            // Moving focus or dismissing a menu restores the
                            // pointer tint. Paging only shows the level guides.
                            s.child(
                                canvas(
                                    |_, _, _| {},
                                    move |bounds, _, window, _| {
                                        if window.last_input_was_keyboard()
                                            && window.is_window_hovered()
                                            && bounds.contains(&window.mouse_position())
                                        {
                                            window.paint_quad(
                                                fill(bounds, accent.opacity(0.1))
                                                    .corner_radii(px(6.)),
                                            );
                                        }
                                    },
                                )
                                .absolute()
                                .inset_0(),
                            )
                        })
                        .children((0..depth).map(|level| {
                            let current = active_guide.as_ref().is_some_and(|(index, parent)| {
                                level == *index && entry.path.starts_with(parent)
                            });
                            // The tree keeps the active parent's guide visible at
                            // rest. Hover reveals the other levels at 75% strength.
                            row()
                                .absolute()
                                .top_0()
                                .bottom_0()
                                .left(px(12. + 19. * level as f32))
                                .children([0.0625, 0.1875].map(|alpha| {
                                    div()
                                        .w(px(1.))
                                        .h_full()
                                        .flex_none()
                                        .when(current, |s| s.bg(dim.opacity(alpha)))
                                        .when(!current && pointer_in_tree, |s| {
                                            s.bg(dim.opacity(alpha * 0.75))
                                        })
                                        .when(!current && !pointer_in_tree, |s| {
                                            s.group_hover("explorer-guides", |s| {
                                                s.bg(dim.opacity(alpha * 0.75))
                                            })
                                        })
                                }))
                        }))
                        .when(focused, |s| {
                            s.child(
                                div()
                                    .absolute()
                                    .inset_0()
                                    .rounded(px(6.))
                                    .border_1()
                                    .border_color(accent),
                            )
                        })
                        .cursor_pointer()
                        .when(!selected, |s| s.hover(move |s| s.bg(accent.opacity(0.1))))
                        .on_hover(move |inside, _, cx| {
                            let _ = hover.update(cx, |this, cx| {
                                let active = &mut this.panel_state.files.tree_hover;
                                if *inside {
                                    *active = Some(i);
                                } else if *active == Some(i) {
                                    *active = None;
                                }
                                cx.notify();
                            });
                        })
                        .child(glyph)
                        .child(label)
                        .on_mouse_down(MouseButton::Left, move |event, _, _| {
                            down.set(event.position);
                        })
                        .on_drag(drag, move |drag, _, window, cx| {
                            let _ = drag_view.update(cx, |this, cx| {
                                let state = &mut this.panel_state.files;
                                state.active = Some(i);
                                state.tree_selection = Some(TreeSelection {
                                    anchor: origin.clone(),
                                    cursor: origin.clone(),
                                    paths: Rc::from([]),
                                });
                                if let Some(handle) = &state.tree_focus {
                                    handle.focus(window, cx);
                                }
                                cx.notify();
                            });
                            // GPUI anchors the drag at the first motion beyond
                            // its threshold. Keep the point originally grabbed.
                            let shift = window.mouse_position() - start.get();
                            cx.new(|_| composer::reference::TreeDrag {
                                shift,
                                ..drag.clone()
                            })
                        })
                        .when(clipped, |s| {
                            s.tooltip(move |w, cx| Tooltip::new(name.clone()).build(w, cx))
                        })
                        .on_mouse_down(MouseButton::Right, move |event, window, cx| {
                            let _ = menu.update(cx, |this, cx| {
                                let state = &mut this.panel_state.files;
                                state.active = Some(i);
                                if let Some(focus) = &state.tree_focus {
                                    focus.focus(window, cx);
                                }
                                this.show_files_menu(
                                    Location::Entry(target.clone(), folder),
                                    event.position,
                                    cx,
                                );
                            });
                        })
                        .on_click(move |event, window, cx| {
                            let _ = weak.update(cx, |this, cx| {
                                let state = &mut this.panel_state.files;
                                state.active = Some(i);
                                if let Some(handle) = &state.tree_focus {
                                    handle.focus(window, cx);
                                }
                                let mods = event.modifiers();
                                let toggle = if cfg!(target_os = "macos") {
                                    mods.platform
                                } else {
                                    mods.control
                                };
                                if mods.shift || toggle {
                                    let pick = if mods.shift {
                                        TreePick::Range { additive: toggle }
                                    } else {
                                        TreePick::Toggle
                                    };
                                    this.extend_tree_selection(i, pick, cx);
                                    return;
                                }
                                if !folder
                                    && !state.preview
                                    && let Some(doc) =
                                        this.selected.and_then(|id| this.docs.get(&id))
                                    && doc.path == path
                                {
                                    doc.editor.update(cx, |editor, cx| editor.focus(window, cx));
                                }
                                this.select_entry(
                                    path.clone(),
                                    folder,
                                    event.click_count() >= 2,
                                    cx,
                                );
                            });
                        })
                })
                .collect()
        })
        .track_scroll(&self.panel_state.files.scroll)
        .flex_1()
        .min_h_0();
        col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(
                row()
                    .flex_none()
                    .h(px(if sheet { 40. } else { 36. }))
                    .when(sheet, |s| {
                        s.pt(px(1.))
                            .border_b_1()
                            .border_color(self.edge().opacity(0.48))
                    })
                    .gap(px(4.))
                    .pl(px(8.))
                    .pr(px(8.))
                    .child(
                        self.with_hint(
                            row()
                                .id("refresh-files")
                                .cursor_pointer()
                                .justify_center()
                                .flex_none()
                                .rounded(px(7.))
                                .hover(move |s| s.bg(over))
                                .track_focus(&self.area_focus.navigation["refresh-files"])
                                .focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
                                .child(icon("refresh-cw").size(px(14.)).text_color(dim))
                                .aria_label("Refresh files")
                                .size(tool_size)
                                .on_click(cx.listener(|this, _, _, cx| this.refresh_explorer(cx))),
                            "refresh-files",
                            "Refresh files".into(),
                            self.panel == Some(Panel::Document),
                            cx,
                        ),
                    )
                    .child(
                        row()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .h(px(28.))
                            .rounded(px(7.))
                            .border_1()
                            .border_color(if focus { focus_color } else { self.bg() })
                            .when(focus, |s| {
                                s.relative().child(
                                    div()
                                        .absolute()
                                        .inset_0()
                                        .rounded(px(6.))
                                        .border(px(3.))
                                        .border_color(focus_color.opacity(0.24)),
                                )
                            })
                            .child(
                                Input::new(&filter)
                                    .appearance(false)
                                    .bordered(false)
                                    .focus_bordered(false)
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(if compact { 16. } else { 14. }))
                                    .px(px(8.)),
                            ),
                    )
                    .when(has_folders, |bar| {
                        bar.child(
                            self.with_hint(
                                row()
                                    .id("collapse-folders")
                                    .track_focus(&self.area_focus.navigation["collapse-folders"])
                                    .focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
                                    .aria_label(tooltip)
                                    .justify_center()
                                    .size(tool_size)
                                    .rounded(px(6.))
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(over))
                                    .child(
                                        icon(if collapse {
                                            "chevrons-down-up"
                                        } else {
                                            "chevrons-up-down"
                                        })
                                        .size(px(14.)),
                                    )
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let state = &mut this.panel_state.files;
                                        if collapse {
                                            state.expanded.clear();
                                        } else {
                                            state
                                                .expanded
                                                .extend(state.directories.iter().cloned());
                                            state.visited.extend(state.directories.iter().cloned());
                                        }
                                        state.refresh();
                                        cx.notify();
                                    })),
                                "collapse-folders",
                                tooltip.into(),
                                self.panel == Some(Panel::Document)
                                    || self.breadcrumb_path().is_some(),
                                cx,
                            ),
                        )
                    }),
            )
            .child(
                col()
                    .group("explorer-guides")
                    .on_action(cx.listener(
                        |this, _: &kit::component::menu::ShowContextMenu, _, cx| {
                            if this.panel_state.popup.is_none() && this.tree_menu(cx) {
                                cx.stop_propagation();
                            }
                        },
                    ))
                    .track_focus(
                        &tree.clone().tab_stop(
                            self.panel_state
                                .files
                                .cached
                                .as_ref()
                                .is_some_and(|r| !r.is_empty()),
                        ),
                    )
                    .flex_1()
                    .min_h_0()
                    .pt(px(if sheet { 0. } else { 4. }))
                    .px(px(16.))
                    .when(no_matches, |s| {
                        s.child(
                            div()
                                .ml(px(-4.))
                                .mt(px(16.))
                                .text_size(px(12.))
                                .line_height(px(16.))
                                .text_color(dim)
                                .child("No matching files."),
                        )
                    })
                    .child(list),
            )
    }
    fn export_file(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.displayed_file_path() else {
            return;
        };
        self.download_file(path.to_owned(), window, cx);
    }
    fn download_file(&self, source: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let Some(thread) = self.current() else { return };
        let text = self
            .docs
            .get(&thread.id)
            .filter(|d| d.path == source)
            .map(|doc| doc.editor.read(cx).value());
        if self.client.remote && text.is_none() {
            return;
        }
        let selected = self.panel_state.files.local_documents.get(&source);
        let direct = selected.is_some();
        let root = selected
            .or_else(|| {
                self.state
                    .projects
                    .iter()
                    .filter(|p| source.starts_with(&p.path))
                    .max_by_key(|p| p.path.components().count())
                    .map(|p| &p.path)
            })
            .unwrap_or(&thread.cwd)
            .clone();
        let destination = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        let response =
            cx.prompt_for_new_path(&destination, source.file_name().and_then(|s| s.to_str()));
        cx.spawn_in(window, async move |weak, cx| {
            let result = match response.await {
                Ok(Ok(Some(path))) => cx
                    .background_executor()
                    .spawn(async move {
                        if let Some(text) = text {
                            return Self::save_download(&path, text.as_bytes());
                        }
                        let root = root.canonicalize()?;
                        let file = root.join(&source).canonicalize()?;
                        if (direct && file != source) || !file.starts_with(&root) || !file.is_file()
                        {
                            return Err(std::io::Error::other(
                                "Choose a file inside the workspace",
                            ));
                        }
                        Self::save_download(&path, std::fs::File::open(file)?)
                    })
                    .await
                    .map_err(|e| e.to_string()),
                Ok(Ok(None)) => return,
                _ => Err("File picker unavailable".to_owned()),
            };
            if let Err(error) = result {
                let _ = weak.update_in(cx, |this, _, cx| {
                    this.toast = Some(error);
                    cx.notify();
                });
            }
        })
        .detach();
    }
    fn breadcrumb_path(&self) -> Option<&Path> {
        let state = &self.panel_state.files;
        if self.panel == Some(Panel::Files) {
            return state
                .folders
                .get(&state.location)
                .filter(|p| !p.as_os_str().is_empty())
                .map(PathBuf::as_path);
        }
        self.displayed_file_path()
    }

    fn can_edit_document(&self, doc: &Document) -> bool {
        !doc.path.is_absolute()
            && doc.review.is_none()
            && self.selected.is_some_and(|id| self.can_write_workspace(id))
    }

    fn file_bar(&self, window: &Window, cx: &Context<Self>) -> Div {
        let state = &self.panel_state.files;
        let Some(t) = self.current() else {
            return row();
        };
        let doc = self.docs.get(&t.id);
        let Some(path) = self.breadcrumb_path() else {
            return row();
        };
        let can_save = doc.is_some()
            || state.picture.as_ref().is_some_and(|p| p.loaded())
            || (self.client.local.is_some()
                && state
                    .unavailable
                    .as_ref()
                    .is_some_and(|(p, reason)| p == path && preview_reason(reason).is_some()));
        let crumbs = self.breadcrumbs(path, self.project_name(t.project), window, cx);
        let sheet = self.panel_sheet(window);
        let compact = window.viewport_size().width < px(640.);
        let editor_button = px(if compact { 26. } else { 24. });
        let mut bar = row()
            .h(px(if sheet { 40. } else { 28. }))
            .flex_none()
            .px(px(12.))
            .gap(px(8.))
            .when(sheet, |s| {
                s.pt(px(1.))
                    .border_b_1()
                    .border_color(self.edge().opacity(0.48))
            })
            .when(!sheet, |s| s.mb(px(12.)))
            .child(crumbs);
        let over = self.over();
        let pressed = self.scheme_color(
            "surface",
            rgb(if self.state.options.light {
                0xf4f4f5
            } else {
                0x0a0a0a
            }),
        );
        let icon_button = |name: &'static str, tip: &'static str, active: bool| {
            let trigger = match name {
                "chevron-down" => "file-editor-picker",
                "text-wrap" => "file-wrap",
                "eye" | "code-xml" | "table-2" => "file-markdown",
                "copy" | "check" => "file-copy",
                "earth" => "file-browser",
                "download" => "file-download",
                "folder-tree" => "file-explorer",
                _ => unreachable!(),
            };
            let button = row()
                .id(trigger)
                .when(name != "download" || can_save, |s| {
                    s.track_focus(&self.area_focus.navigation[trigger])
                })
                .when(self.panel_state.popup.is_none(), |s| {
                    s.focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
                })
                .aria_label(tip)
                .size(px(if compact { 32. } else { 28. }))
                .justify_center()
                .rounded(px(7.))
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.hint = None;
                        cx.notify();
                    }),
                )
                .hover(move |s| s.bg(over))
                .when(active, |s| s.bg(pressed))
                .child(
                    icon(name)
                        .size(px(if name == "chevron-down" { 16. } else { 14. }))
                        .text_color(self.dim()),
                );
            button.when(self.panel_state.popup.is_none(), |s| {
                self.with_hint(s, trigger, tip.into(), sheet, cx)
            })
        };
        if doc.is_some_and(|d| !self.can_edit_document(d)) {
            bar = bar.child(
                div()
                    .id("file-read-only")
                    .flex_none()
                    .text_color(self.dim())
                    .child(icon("lock").size(px(13.)))
                    .tooltip(|w, cx| Tooltip::new("Read only").build(w, cx)),
            );
        } else if doc
            .is_some_and(|doc| doc.autosave.failed() && !doc.autosave.conflict() && doc.dirty(cx))
        {
            bar = bar.child(
                self.tool("save", Act::Save, cx)
                    .tooltip(|window, cx| Tooltip::new("Save file").build(window, cx)),
            );
        }
        let preferred_editor = self.preferred_editor();
        let open_editor_label = format!("Open in {}", preferred_editor.label);
        bar = bar.child(
            row()
                .id("file-editor-group")
                .track_scroll(&state.editor_button)
                .rounded(px(7.))
                .border_1()
                .border_color(self.scheme_color(
                    "edge",
                    rgb(if self.state.options.light {
                        0xe4e4e7
                    } else {
                        0x303030
                    }),
                ))
                .bg(self.scheme_color(
                    "surface",
                    rgb(if self.state.options.light {
                        0xffffff
                    } else {
                        0x090909
                    }),
                ))
                .overflow_hidden()
                .h(px(if compact { 28. } else { 24. }))
                .child(
                    self.with_hint(
                        row()
                            .id("open-file-in-editor")
                            .track_focus(&self.area_focus.navigation["file-open"])
                            .focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
                            .aria_label(open_editor_label.clone())
                            .size(editor_button)
                            .justify_center()
                            .cursor_pointer()
                            .hover(move |s| s.bg(over))
                            .child(
                                icon(preferred_editor.icon)
                                    .size(px(14.))
                                    .text_color(self.dim()),
                            )
                            .on_click(
                                cx.listener(|this, _, window, cx| this.open_in_files(window, cx)),
                            ),
                        "file-open",
                        open_editor_label,
                        sheet,
                        cx,
                    ),
                )
                .child(
                    icon_button("chevron-down", "Choose editor", false)
                        .size(editor_button)
                        .rounded_l_none()
                        .border_l_1()
                        .border_color(over)
                        .when(self.editor_menu_open(), |s| {
                            s.bg(self.scheme_color(
                                "over",
                                rgb(if self.state.options.light {
                                    0xf4f4f5
                                } else {
                                    0x121212
                                }),
                            ))
                        })
                        .on_click(cx.listener(|this, e: &ClickEvent, _, cx| {
                            this.show_files_menu(Location::Open, e.position(), cx);
                            if matches!(e, ClickEvent::Keyboard(_)) {
                                this.panel_state.files.menu.highlight_first();
                            }
                        })),
                ),
        );
        if self.panel == Some(Panel::Files) {
            return bar;
        }
        if doc.is_some() && !state.preview {
            let wrap = self.pref_on("word-wrap", true);
            bar = bar.child(
                icon_button(
                    "text-wrap",
                    if wrap {
                        "Disable word wrap"
                    } else {
                        "Enable word wrap"
                    },
                    wrap,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.toggle_code_wrap();
                    cx.notify();
                })),
            );
        }
        let diagram = diagram_supported(path);
        let html = html_supported(path);
        let table = table::supported(path);
        if doc.is_some() && (markdown::supported(path) || table || html || diagram) {
            let (glyph, tip) = match (table, state.preview) {
                (true, true) => ("code-xml", "Show source"),
                (true, false) => ("table-2", "Show table"),
                (false, true) if diagram => ("code-xml", "Show Mermaid source"),
                (false, false) if diagram => ("eye", "Show rendered diagram"),
                (false, true) if html => ("code-xml", "Show HTML source"),
                (false, false) if html => ("eye", "Show rendered page"),
                (false, true) => ("code-xml", "Show markdown source"),
                (false, false) => ("eye", "Show rendered markdown"),
            };
            bar = bar.child(icon_button(glyph, tip, state.preview).on_click(cx.listener(
                move |this, event: &ClickEvent, window, cx| {
                    let enabled = !this.panel_state.files.preview;
                    if table {
                        this.prefer_table(enabled);
                    } else if html {
                        this.prefer_html(enabled);
                    } else if diagram {
                        this.prefer_diagram(enabled);
                    } else {
                        this.prefer_markdown(enabled);
                    }
                    this.panel_state.files.preview = enabled;
                    if matches!(event, ClickEvent::Mouse(_)) {
                        this.area_focus.navigation["file-markdown"].focus(window, cx);
                    }
                    this.remember_panels();
                    cx.notify();
                },
            )));
        }
        if doc.is_some_and(|doc| !doc.editor.read(cx).value().is_empty()) {
            let (glyph, label) = if state.copied.is_some() {
                ("check", "Copied")
            } else {
                ("copy", "Copy contents")
            };
            bar = bar.child(icon_button(glyph, label, false).on_click(cx.listener(
                |this, _, _, cx| {
                    if let Some(doc) = this.selected.and_then(|id| this.docs.get(&id)) {
                        cx.write_to_clipboard(ClipboardItem::new_string(
                            doc.editor.read(cx).value().to_string(),
                        ));
                        this.panel_state.files.copied = Some(cx.spawn(async |weak, cx| {
                            cx.background_executor()
                                .timer(std::time::Duration::from_secs(2))
                                .await;
                            let _ = weak.update(cx, |this, cx| {
                                this.panel_state.files.copied = None;
                                cx.notify();
                            });
                        }));
                        cx.notify();
                    }
                },
            )));
        }
        if html && doc.is_some() {
            bar = bar.child(
                icon_button("earth", "Open file in preview browser", false).on_click(
                    cx.listener(|this, _, window, cx| this.open_file_browser(window, cx)),
                ),
            );
        }
        let bar = bar.child(icon_button("download", "Save file", false).map(|button| {
            if !can_save {
                button.opacity(0.5).cursor_default()
            } else {
                button.on_click(cx.listener(|this, _, window, cx| this.export_file(window, cx)))
            }
        }));
        if path.is_absolute() {
            return bar;
        }
        bar.child(
            icon_button(
                "folder-tree",
                if state.hidden {
                    "Show file explorer"
                } else {
                    "Hide file explorer"
                },
                !state.hidden,
            )
            .on_click(cx.listener(|this, event: &ClickEvent, window, cx| {
                let state = &mut this.panel_state.files;
                state.hidden = !state.hidden;
                if state.hidden {
                    state.clear_search(window, cx);
                }
                if matches!(event, ClickEvent::Mouse(_)) {
                    this.area_focus.navigation["file-explorer"].focus(window, cx);
                }
                this.panel_state.explorer_hidden = Some(state.hidden);
                if let Some(dir) = this.client.recovery_dir.parent()
                    && let Err(error) =
                        std::fs::write(dir.join("file-explorer-hidden"), state.hidden.to_string())
                {
                    this.toast = Some(format!("Could not save the file explorer setting. {error}"));
                }
                this.remember_panels();
                cx.notify();
            })),
        )
    }

    fn file_editor(field: &Entity<EditorState>, cx: &Context<Self>) -> Editor {
        let editor = Editor::new(field);
        if !cfg!(target_os = "linux") {
            return editor;
        }
        // Match the desktop's four text actions. Use the editor selection
        // after it has handled the click, including for read-only sources.
        let view = cx.weak_entity();
        let field = field.downgrade();
        editor.context_menu(move |empty, window, cx| {
            let Some(field) = field.upgrade() else {
                return empty;
            };
            let state = field.read(cx);
            let focus = state.focus_handle(cx);
            let caps = state.context_menu_capabilities();
            let editable = caps.is_editable();
            let copy = caps.is_copyable();
            let select = !state.value().is_empty() && !caps.is_disabled();
            let paste = editable
                && cx
                    .read_from_clipboard()
                    .and_then(|item| item.text())
                    .is_some_and(|text| !text.is_empty());
            focus.focus(window, cx);
            let menu = menus::EditMenu::for_field(
                window.mouse_position(),
                focus,
                [editable && copy, copy, paste, select],
            );
            let _ = view.update(cx, |this, cx| {
                this.edit_menu = Some(menu);
                cx.notify();
            });
            empty
        })
    }

    pub(super) fn files_view(
        &mut self,
        panel: Panel,
        width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let visible = if panel == Panel::Files {
            Some(self.panel_state.files.location.as_path())
        } else {
            self.displayed_file_path()
        };
        let root = visible
            .filter(|p| p.is_absolute())
            .and_then(|file| {
                self.state
                    .projects
                    .iter()
                    .filter(|p| file.starts_with(&p.path))
                    .max_by_key(|p| p.path.components().count())
            })
            .map(|p| p.path.clone())
            .or_else(|| {
                visible
                    .filter(|path| {
                        panel == Panel::Files
                            && self.client.local.is_some()
                            && self.panel_state.files.local_roots.contains(*path)
                    })
                    .map(Path::to_owned)
            });
        if self.panel_state.files.project_root != root {
            // A folder and the parent reached via its breadcrumb are
            // independent trees, even where their absolute paths overlap.
            let files = &mut self.panel_state.files;
            if let Some(previous) = files.project_root.take() {
                let old = files.expanded.extract_if(|p| p.is_absolute()).collect();
                files.other_expansions.insert(previous, old);
            }
            if let Some(path) = root.as_ref() {
                let expanded = files.other_expansions.remove(path).unwrap_or_else(|| {
                    self.panel_state
                        .navigation
                        .expanded(path)
                        .into_iter()
                        .map(|p| path.join(p))
                        .collect()
                });
                files.expanded.extend(expanded);
                if let Some(trail) = files.folders.get(&files.location)
                    && trail.starts_with(path)
                    && trail != path
                {
                    files.expanded.extend(
                        trail
                            .ancestors()
                            .take_while(|p| p.starts_with(path))
                            .map(Path::to_owned),
                    );
                }
            }
            self.panel_state.files.project_root = root;
            self.panel_state.files.listed_expansions = None;
            self.files.clear();
            self.panel_state.files.directories.clear();
            self.panel_state.files.ignored.clear();
            self.panel_state.files.refresh();
            self.workspace(WorkspaceAction::Files(String::new()));
        } else if self
            .panel_state
            .files
            .listed_expansions
            .as_ref()
            .is_some_and(|old| *old != self.panel_state.files.expanded)
        {
            self.workspace(WorkspaceAction::Files(String::new()));
        }
        let depth = self
            .breadcrumb_path()
            .map_or(0, |path| path.iter().count() + 1);
        self.panel_state
            .files
            .crumb_controls
            .resize_with(depth * 2, || cx.focus_handle().tab_stop(true));
        self.panel_state
            .files
            .crumb_buttons
            .resize_with(depth, ScrollHandle::new);
        if let Some(index) = self.panel_state.files.return_crumb.take()
            && (panel == Panel::Document || panel == Panel::Files && !self.panel_sheet(window))
            && let Some(focus) = self.panel_state.files.crumb_controls.get(index)
        {
            focus.focus(window, cx);
            self.panel_state.files.show_search = false;
        }
        let state = &self.panel_state.files;
        let tree_width = state.width(width);
        let show_tree = !state.hidden
            && state.project_root.is_none()
            && !(panel == Panel::Document
                && self.displayed_file_path().is_some_and(Path::is_absolute));
        let editor_width = width - if show_tree { tree_width + 1. } else { 0. };
        if panel == Panel::Document && state.picture.is_some() {
            let preview = self.picture_view(editor_width, window, cx);
            let region = row().items_stretch().flex_1().min_h_0().child(preview);
            return self.file_region(region, show_tree, tree_width, window, cx);
        }
        let Some(doc) = self
            .selected
            .and_then(|id| self.docs.get(&id))
            .filter(|_| panel == Panel::Document)
        else {
            if panel == Panel::Document
                && let Some((path, message)) = &state.unavailable
                && let Some(thread) = self.current()
            {
                if let Some(reason) = preview_reason(message) {
                    let mut notice = col()
                        .flex_1()
                        .min_w_0()
                        .min_h_0()
                        .items_center()
                        .justify_center()
                        .px(px(16.))
                        .gap(px(10.))
                        .text_center()
                        .text_color(self.dim())
                        .text_size(px(13.))
                        .child(icon("file").size(px(34.)))
                        .child(
                            div()
                                .font_weight(weight())
                                .text_color(self.fg())
                                .child("No preview for this file"),
                        )
                        .child(reason);
                    if self.client.local.is_some()
                        && (!path.is_absolute()
                            || state.local_documents.contains_key(path)
                            || self
                                .state
                                .projects
                                .iter()
                                .any(|p| path.starts_with(&p.path)))
                    {
                        let location = thread.cwd.join(path);
                        let label = if cfg!(target_os = "macos") {
                            "Reveal in Finder"
                        } else {
                            "Show in folder"
                        };
                        notice = notice.child(
                            row()
                                .id("reveal-unpreviewable")
                                .aria_label(label)
                                .tab_index(0)
                                .cursor_pointer()
                                .gap(px(6.))
                                .rounded(px(7.))
                                .px(px(10.))
                                .py(px(5.))
                                .border_1()
                                .border_color(self.edge())
                                .text_color(self.fg())
                                .hover(|s| s.bg(self.over()))
                                .focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
                                .child(icon("folder").size(px(14.)))
                                .child(label)
                                .on_click(move |_, _, cx| cx.reveal_path(&location)),
                        );
                    }
                    let region = row().items_stretch().flex_1().min_h_0().child(notice);
                    return self.file_region(region, show_tree, tree_width, window, cx);
                }
                let attempted = thread.cwd.join(path).display().to_string();
                let root = thread.cwd.display().to_string();
                let error = col()
                    .id("file-read-error")
                    .flex_1().min_w_0().min_h_0().overflow_y_scroll()
                    .child(spacer())
                    .child(col().flex_none().px(px(31.)).py(px(24.)).gap(px(12.))
                        .font_weight(FontWeight::NORMAL)
                        .text_size(px(12.)).line_height(px(19.5)).text_center().text_color(self.dim())
                        .child(div().text_color(rgb(0xff6467)).child(message.clone()))
                        .child(col().child("Attempted path")
                            .child(div().font_family(self.code_font().to_owned()).text_color(self.fg()).child(attempted)))
                        .child(format!("Workspace folder: {root}. Check the link's path or locate the file in Files.")))
                    .child(spacer());
                let region = row().items_stretch().flex_1().min_h_0().child(error);
                return self.file_region(region, show_tree, tree_width, window, cx);
            }
            let tree = self.file_tree(width, window, cx);
            return if self.breadcrumb_path().is_some() {
                col()
                    .flex_1()
                    .min_h_0()
                    .child(self.file_bar(window, cx))
                    .child(tree)
            } else {
                tree
            };
        };
        let content = doc.editor.read(cx).value();
        if state.preview && diagram_supported(&doc.path) {
            let page = self.diagram_view(content, editor_width, cx);
            let region = row().items_stretch().flex_1().min_h_0().child(page);
            return self.file_region(region, show_tree, tree_width, window, cx);
        }
        if state.preview && html_supported(&doc.path) {
            let page = self.html_file_view(&doc.path, content);
            let region = row().items_stretch().flex_1().min_h_0().child(page);
            return self.file_region(region, show_tree, tree_width, window, cx);
        }
        if state.preview && table::supported(&doc.path) {
            let preview = self.table_preview(&doc.path, content, editor_width, window, cx);
            let region = row().items_stretch().flex_1().min_h_0().child(preview);
            return self.file_region(region, show_tree, tree_width, window, cx);
        }
        let size = self.code_size();
        let line_height = self.code_line_height();
        let wrap = self.pref_on("word-wrap", true);
        // GPUI reserves three digits even for a one-line file. The source
        // panel keeps two cells for review actions before the line number.
        let digits = doc
            .editor
            .read(cx)
            .text()
            .lines_len()
            .max(1)
            .ilog10()
            .min(2);
        let cell = size * 0.602;
        let gutter_offset = digits as f32 * cell - if doc.path.is_absolute() { 7. } else { 6. };
        let capacity = ((editor_width - 54. - gutter_offset) / cell).max(1.) as usize;
        let height = if content.len() > 32768 {
            f32::MAX
        } else {
            let lines = content
                .split('\n')
                .map(|l| {
                    if !wrap {
                        1
                    } else {
                        l.chars().count().max(1).div_ceil(capacity)
                    }
                })
                .sum::<usize>();
            (lines as f32) * line_height + 16.
        };
        let mut region = row().items_stretch().flex_1().min_h_0();
        if state.preview {
            let content = col()
                .id("markdown-preview")
                .track_scroll(&state.preview_scroll)
                .overflow_y_scroll()
                .flex_1()
                .min_h_0()
                .px(px(31.))
                .pt(px(20.))
                .pb(px(36.))
                .text_color(self.fg().opacity(0.92))
                .text_size(px(14.))
                .line_height(px(23.))
                .px(px(31.0_f32.max((editor_width - 848.) * 0.5)))
                .child(markdown::preview(
                    doc,
                    content,
                    self.math(true),
                    wrap,
                    self.selected,
                    &state.preview_cache,
                    cx,
                ));
            // A scrollbar inside the padded scroller would itself create overflow.
            let scrollbar = settings::settings_scrollbar(&state.preview_scroll);
            let focus = self
                .panel_state
                .files
                .preview_focus
                .get_or_insert_with(|| cx.focus_handle())
                .clone();
            region = region.child(
                col()
                    .id("markdown-preview-container")
                    .relative()
                    .track_focus(&focus)
                    .rounded(px(6.))
                    .focus_visible(|s| s.shadow(self.inset_focus_ring(1.)))
                    .flex_1()
                    .min_w_0()
                    .child(content)
                    .child(scrollbar),
            );
        } else {
            let theme = &Theme::global(cx).highlight_theme.style;
            let review_height = doc
                .review
                .as_ref()
                .map_or(0., |r| r.rows.get() as f32 * line_height);
            let header = if self.panel_sheet(window) { 144. } else { 92. };
            let viewport_height = unscale_px(window.viewport_size().height) - header;
            // The GPUI editor always reserves a right scrollbar lane. A short
            // wrapped document can use that space until it needs scrolling.
            let spare = if wrap && height + review_height + line_height < viewport_height {
                18.
            } else {
                0.
            };
            let background = theme
                .editor_background
                .unwrap_or_else(|| self.surface().into());
            region = region.child(
                col()
                    .id("source-file")
                    .relative()
                    .when(state.revealed_row.is_some(), |panel| panel.bg(background))
                    .child(crate::ui::chat::capture_bounds(&state.source_bounds))
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .overflow_hidden()
                    .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                        this.hover_file_row(Some(event.position), cx)
                    }))
                    .on_hover(cx.listener(|this, hovered: &bool, window, cx| {
                        if !hovered
                            && !this
                                .panel_state
                                .files
                                .source_bounds
                                .get()
                                .contains(&window.mouse_position())
                        {
                            this.hover_file_row(None, cx)
                        }
                    }))
                    .child(
                        Self::file_editor(&doc.editor, cx)
                            .readonly(!self.can_edit_document(doc))
                            .bg(background)
                            .appearance(false)
                            .bordered(false)
                            .gutter_style(
                                GutterStyle::default()
                                    .with_gap(px(18.))
                                    .with_line_number_font_size(px(size))
                                    .with_active_line_number_color(
                                        theme
                                            .editor_active_line_number
                                            .unwrap_or_else(|| self.fg().into()),
                                    ),
                            )
                            .font_family(self.code_font().to_owned())
                            .text_size(px(size))
                            .line_height(px(line_height))
                            .min_h_0()
                            .ml(px(gutter_offset))
                            .w(px(editor_width - gutter_offset + spare))
                            .h(px((height + review_height).min(viewport_height))),
                    )
                    .when_some(state.revealed_row, |panel, row| {
                        panel.child(reveal_tint(
                            doc.editor.clone(),
                            row,
                            state.center_reveal.clone(),
                            self.state.options.light,
                            self.code_font().to_owned().into(),
                            px(size),
                            px(line_height),
                        ))
                    })
                    .when(cfg!(target_os = "linux") && doc.review.is_none(), |s| {
                        s.child(diff::source_wheel(gutter_offset.max(0.)))
                    })
                    .children(self.file_review_overlay(doc, editor_width, window, cx))
                    .children(self.file_find_panel(doc, editor_width, window, cx)),
            );
        }
        self.file_region(region, show_tree, tree_width, window, cx)
    }

    fn file_region(
        &mut self,
        mut region: Div,
        show_tree: bool,
        tree_width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        if show_tree {
            let active = self.area_focus.keyboard_hint == Some("file-divider");
            let accent = self.scheme_color("accent", rgb(0x346bf1));
            region = region.child(
                col()
                    .relative()
                    .w(px(tree_width))
                    .flex_none()
                    .border_l_1()
                    .border_color(
                        if self.state.options.light {
                            self.edge()
                        } else {
                            self.scheme_color("edge", rgb(0x141414))
                        }
                        .opacity(0.6),
                    )
                    .child(self.file_tree(tree_width, window, cx))
                    .child(
                        div()
                            .id("file-divider")
                            .track_focus(&self.area_focus.navigation["file-divider"])
                            .aria_label("Resize file explorer")
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .left(px(-1.))
                            .w(px(5.))
                            .when(active, |s| {
                                s.bg(self.fg().opacity(0.065))
                                    .border_l_2()
                                    .border_color(accent.opacity(0.3))
                            })
                            .cursor_col_resize()
                            .hover(|s| s.bg(rgba(0x448aff66)))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, e: &MouseDownEvent, _, cx| {
                                    if e.click_count == 2 {
                                        this.panel_state.files.tree_width = None;
                                        this.save_file_tree_width();
                                    } else {
                                        this.panel_state.files.resizing = true;
                                    }
                                    cx.notify();
                                }),
                            ),
                    ),
            );
        }
        col()
            .flex_1()
            .min_h_0()
            .child(self.file_bar(window, cx))
            .when(
                !self.has_scope(g3_server::transport::pairing::Scope::Write)
                    && self.panel == Some(Panel::Document),
                |s| {
                    s.child(
                        row()
                            .px(px(12.))
                            .py(px(6.))
                            .flex_none()
                            .gap(px(6.))
                            .text_color(self.dim())
                            .border_b_1()
                            .border_color(self.edge())
                            .child(icon("lock").size(px(13.)))
                            .child(
                                small()
                                    .flex_1()
                                    .child("Read-only connection. This file cannot be edited."),
                            ),
                    )
                },
            )
            .children(self.conflict_banner(cx))
            .child(region)
    }

    fn conflict_banner(&self, cx: &Context<Self>) -> Option<Stateful<Div>> {
        if self.panel != Some(Panel::Document) {
            return None;
        }
        let id = self.selected?;
        let doc = self.docs.get(&id)?;
        if !doc.autosave.conflict() || !doc.dirty(cx) {
            return None;
        }
        let overwriting = doc.autosave.overwriting();
        let reloading = self.document_reloading(id, doc.editor.entity_id());
        let busy = overwriting || reloading;
        let light = self.state.options.light;
        let accent = if light { rgb(0xb45309) } else { rgb(0xf59e0b) };
        let fill = accent.opacity(if light { 0.1 } else { 0.14 });
        let border = accent.opacity(if light { 0.35 } else { 0.4 });
        let over = self.over();
        let danger = if light { rgb(0xb91c1c) } else { rgb(0xef4444) };
        let danger_over = danger.opacity(if light { 0.16 } else { 0.22 });
        Some(
            row()
                .id("file-conflict-banner")
                .flex_none()
                .flex_wrap()
                .items_center()
                .gap(px(8.))
                .mx(px(12.))
                .mb(px(8.))
                .px(px(10.))
                .py(px(7.))
                .rounded(px(7.))
                .bg(fill)
                .border_1()
                .border_color(border)
                .text_size(px(12.))
                .child(
                    row()
                        .flex_1()
                        .min_w(px(160.))
                        .gap(px(6.))
                        .items_center()
                        .child(
                            icon("circle-alert")
                                .size(px(14.))
                                .text_color(accent)
                                .flex_none(),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .text_color(self.fg())
                                .child("File changed on disk. Your edits have not been saved."),
                        ),
                )
                .child(
                    row()
                        .flex_none()
                        .gap(px(6.))
                        .child(
                            row()
                                .id("conflict-reload")
                                .h(px(24.))
                                .px(px(8.))
                                .rounded(px(5.))
                                .border_1()
                                .border_color(self.edge())
                                .bg(self.surface())
                                .text_color(self.fg())
                                .font_weight(weight())
                                .when(!busy, |s| s.cursor_pointer().hover(move |s| s.bg(over)))
                                .when(busy, |s| s.opacity(0.6))
                                .child(if reloading {
                                    "Reloading…"
                                } else {
                                    "Reload from disk"
                                })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.reload_document(id, cx);
                                })),
                        )
                        .child(
                            row()
                                .id("conflict-overwrite")
                                .h(px(24.))
                                .px(px(8.))
                                .rounded(px(5.))
                                .border_1()
                                .border_color(danger.opacity(0.45))
                                .bg(danger.opacity(if light { 0.08 } else { 0.14 }))
                                .text_color(danger)
                                .font_weight(weight())
                                .when(!busy, |s| {
                                    s.cursor_pointer().hover(move |s| s.bg(danger_over))
                                })
                                .when(busy, |s| s.opacity(0.6))
                                .child(if overwriting {
                                    "Overwriting…"
                                } else {
                                    "Overwrite"
                                })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.overwrite_document(id, cx);
                                })),
                        ),
                ),
        )
    }
}

// Keep a search result below the text and selection even when the editor
// loses focus or the caret moves to a different row.
pub(super) struct RevealedLine(pub usize);

impl LineDecorationProvider for RevealedLine {
    fn line_decorations(&self, rows: std::ops::Range<usize>, cx: &App) -> Vec<LineDecoration> {
        if !rows.contains(&self.0) {
            return Vec::new();
        }
        let light = Theme::global(cx).mode == ThemeMode::Light;
        let color = rgb(if light { 0xd7e6f4 } else { 0x1f3043 });
        vec![LineDecoration::new(self.0).with_background(color.into())]
    }
}

// Read the actual wrapped row at paint time so the tint follows scroll and zoom.
fn reveal_tint(
    editor: Entity<EditorState>,
    row: usize,
    center: Rc<std::cell::Cell<bool>>,
    light: bool,
    family: SharedString,
    font_size: Pixels,
    line_height: Pixels,
) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, cx| {
            let input = editor.read(cx);
            let (Some(line), Some(text)) = (input.row_bounds(row), input.text_bounds()) else {
                return;
            };
            // The editor first scrolls the caret into view. After layout we
            // know the full height of the match, including wrapped lines.
            // Center it once so subsequent manual scrolling stays put.
            if center.replace(false) {
                let mut offset = input.scroll_offset();
                offset.y += bounds.center().y - line.center().y;
                let field = editor.downgrade();
                window.on_next_frame(move |_, cx| {
                    let _ = field.update(cx, |input, cx| input.set_scroll_offset(offset, cx));
                });
            }
            // The editor paints its active line over line decorations.
            // Compensate only while the caret is actually on the match.
            let active = input.has_selection_focus(window, cx)
                && input.cursor_position().line as usize == row;
            let tint = if light { rgb(0x00609f) } else { rgb(0x4999ef) };
            let gutter = (text.left() + input.line_number_width() - px(10.))
                .clamp(bounds.left(), bounds.right());
            let start = (gutter + px(2.)).min(bounds.right());
            let mut band = |left, right, color: Rgba| {
                if right > left {
                    window.paint_quad(fill(
                        Bounds::from_corners(point(left, line.top()), point(right, line.bottom())),
                        color,
                    ));
                }
            };
            band(
                bounds.left(),
                gutter,
                rgb(if light { 0xc7dced } else { 0x254465 }),
            );
            band(gutter, start, rgb(if light { 0xfafafa } else { 0x101010 }));
            if active {
                band(
                    start,
                    bounds.right(),
                    tint.opacity(if light { 0.08 } else { 0.11 }),
                );
            }
            // A revealed number stays blue even when the caret leaves it.
            let label: SharedString = (row + 1).to_string().into();
            let mut run = window.text_style().to_run(label.len());
            run.font.family = family;
            run.font.weight = FontWeight::NORMAL;
            run.color = rgb(if light { 0x00609f } else { 0x72b6ff }).into();
            let number = window
                .text_system()
                .shape_line(label, font_size, &[run], None);
            let origin = point(gutter - px(8.) - number.width, line.top());
            let _ = number.paint(origin, line_height, TextAlign::Left, None, window, cx);
        },
    )
    .absolute()
    .inset_0()
}
