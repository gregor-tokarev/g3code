use super::*;
use gpui_kit as gpui;
use kit::component::input::TextDecoration;
use kit::component::{
    diff::{
        Diff, DiffAnnotation, DiffChangeIndicator, DiffDecoration, DiffEvent, DiffFile,
        DiffFileStatus, DiffGutterMarker, DiffHoverHighlight, DiffHunkSeparator, DiffLinePosition,
        DiffLineRange, DiffMode, DiffSide, DiffSpanHighlight, DiffState,
    },
    tooltip::Tooltip,
};
use regex::Regex;
use std::{path::Path, rc::Rc, sync::LazyLock};

mod compare;
mod context;
mod excerpt;
mod filter;
mod gutter;
mod hatching;
mod keyboard;
pub(super) use keyboard::hint as control_hint;
mod menu;
use keyboard::{Navigation, Stop};
pub(super) mod review;
mod session;
mod tabs;
mod words;
use review::{InlineReview, ReviewLayout};

// Diff computes each code row as 1.6 times its rem-based font size, ignoring
// the surrounding line_height. Match the editor grid locally to the viewer.
#[derive(gpui::IntoElement)]
struct DiffView {
    diff: Diff,
    line_height: f32,
    layout: Option<gutter::Layout>,
    rendering_bar: Rc<std::cell::Cell<bool>>,
    right: f32,
}

impl RenderOnce for DiffView {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        // GPUI computes diff font size as `rem * mono_font_size / 16`; both
        // `window.rem_size()` and `mono_font_size` already include UI scale,
        // so divide by raw `mono_font_size` to avoid scaling diff rows twice.
        let mono = f32::from(Theme::global(cx).mono_font_size);
        let rem = window.rem_size() * (self.line_height / (mono * 1.6));
        let mut diff = window.with_rem_size(Some(rem), |window| {
            RenderOnce::render(self.diff, window, cx).into_any_element()
        });
        // GPUI renders the pinned copy inside Diff::render. Ordinary
        // headers are requested later as the virtual list lays out rows.
        self.rendering_bar.set(false);
        let Some(layout) = self.layout else {
            return diff;
        };
        // Keep the 3px hunk divider and 20px of annotation padding fixed.
        // Widen the number lane independently of the vertical grid.
        canvas(
            move |bounds, w, cx| {
                w.with_rem_size(Some(px(layout.rem)), |w| {
                    let inset = px(layout.inset).min(bounds.size.width);
                    let inner = size(
                        (bounds.size.width - inset - px(self.right)).max(px(1.)),
                        bounds.size.height,
                    );
                    diff.layout_as_root(inner.map(AvailableSpace::Definite), w, cx);
                    diff.prepaint_at(bounds.origin + point(inset, px(0.)), w, cx);
                });
                diff
            },
            move |_, mut diff, w, cx| {
                w.with_rem_size(Some(px(layout.rem)), |w| diff.paint(w, cx));
            },
        )
        .size_full()
        .flex_1()
        .into_any_element()
    }
}

// X11 reports three lines per wheel notch. The source and diff panes
// both advance by 120px, independent of the editor's font size.
// Keep the list in charge of its own bounds, scrollbars and pinned header.
pub(super) fn source_wheel(inset: f32) -> impl IntoElement {
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |bounds, hitbox, window, _| {
            window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                if phase != DispatchPhase::Capture || !hitbox.should_handle_scroll(window) {
                    return;
                }
                let ScrollDelta::Lines(lines) = event.delta else {
                    return;
                };
                if lines.x != 0. || lines.y == 0. || event.modifiers.control {
                    return;
                }
                cx.stop_propagation();
                let mut scroll = event.clone();
                // The outer digits extend beyond the list's own hit box.
                // Route their wheel events to the same row inside the list.
                scroll.position.x = scroll.position.x.max(bounds.left() + px(inset));
                scroll.delta = ScrollDelta::Pixels(event.delta.pixel_delta(px(40.)));
                // Let the current dispatch finish before delivering the pixel
                // delta. Precise scrolling bypasses this conversion entirely.
                window.defer(cx, move |window, cx| {
                    window.dispatch_event(PlatformInput::Scroll(scroll), cx);
                });
            });
        },
    )
    .absolute()
    .inset_0()
}

struct HeaderMenu {
    path: SharedString,
    deleted: bool,
    position: Point<Pixels>,
    cursor: Option<usize>,
    _activation: Subscription,
}

#[derive(Default)]
pub(super) struct DiffPanelState {
    pub(super) commits: Option<Vec<(String, String, String)>>,
    pub(super) commit_subject: Option<(String, String)>,
    pub(super) comparison: compare::Comparison,
    pub(super) resolved_base: Option<String>,
    pub(super) remembered_base: Option<String>,
    pub(super) tree_preference: Option<bool>,
    word_wrap: Option<bool>,
    ignore_whitespace: Option<bool>,
    last_global_word_wrap: Option<bool>,
    last_global_ignore_whitespace: Option<bool>,
    header_menu: Option<HeaderMenu>,
    repository_index: usize,
    repository_scroll: ScrollHandle,
    menu: menu::MenuState,
    navigation: Navigation,
    context: Option<context::ContextLines>,
    owner: Option<(Id, PathBuf)>,
    session: session::Session,
    state: Option<Entity<DiffState>>,
    pub(super) show_tree: bool,
    filter: filter::FileFilter,
    folded: HashSet<PathBuf>,
    resolved_search: Option<usize>,
    review: Option<InlineReview>,
    saved_reviews: HashMap<Id, (PathBuf, InlineReview)>,
    hovered_line: Option<DiffLinePosition>,
    visible_gutter: Option<f32>,
    scrolling: bool,
    drag: gutter::Drag,
    card_offsets: review::CardOffsets,
    markers: Vec<DiffGutterMarker>,
    originals: Vec<DiffGutterMarker>,
    widths: gutter::Widths,
    pairs: HashMap<DiffLinePosition, DiffLinePosition>,
    changes: Vec<DiffLineRange>,
    syntax: Vec<DiffSpanHighlight>,
    masks: Vec<DiffSpanHighlight>,
    syntax_theme: String,
    words: words::Changes,
    tabs: tabs::Tabs,
    single_column_files: Rc<HashMap<SharedString, DiffFile>>,
}

impl DiffPanelState {
    pub(super) fn scope_focus(&self) -> Option<&FocusHandle> {
        self.menu.focus.as_ref()
    }

    fn sort_files(&mut self, files: &mut [DiffFile]) {
        // Git emits byte order. The tab and its tree both compare file
        // paths without case, so keep the matching marker lists in step.
        files.sort_by_cached_key(|file| file.path().to_lowercase());
        if self.markers.is_empty() {
            return;
        }
        let order = files
            .iter()
            .enumerate()
            .map(|(i, f)| (f.path(), i))
            .collect::<HashMap<_, _>>();
        for markers in [&mut self.markers, &mut self.originals] {
            markers.sort_by_key(|m| order.get(m.position().path()).copied());
        }
    }

    // GPUI's single-column view places every line on the modified side.
    // Keep the original patch for the file status, totals and review quotes.
    fn project_single_columns(&mut self, files: &mut [DiffFile]) {
        if self.markers.is_empty() {
            return;
        }
        let projected = Rc::make_mut(&mut self.single_column_files);
        for file in files {
            let side = match file.status() {
                DiffFileStatus::Added if file.additions() > 0 => DiffSide::Modified,
                DiffFileStatus::Deleted if file.deletions() > 0 => DiffSide::Original,
                _ => continue,
            };
            if file.is_binary()
                || !file
                    .source_lines()
                    .enumerate()
                    .all(|(i, (p, _))| p.side() == side && p.line() == i + 1)
            {
                continue;
            }
            let mut text = String::new();
            for (_, line) in file.source_lines() {
                text.push_str(line);
                text.push('\n');
            }
            let path = file.path().clone();
            let view = DiffFile::unchanged(path.clone(), &text);
            projected.insert(path, std::mem::replace(file, view));
        }
        for marker in &mut self.markers {
            let pos = marker.position();
            if pos.side() == DiffSide::Original && projected.contains_key(pos.path()) {
                let display =
                    DiffLinePosition::new(pos.path().clone(), DiffSide::Modified, pos.line());
                *marker = DiffGutterMarker::new(marker.id().clone(), display).with_label("deleted");
            }
        }
    }

    fn is_deletion(&self, path: &SharedString) -> bool {
        self.single_column_files
            .get(path)
            .is_some_and(|f| f.status() == DiffFileStatus::Deleted)
    }

    fn display_position(&self, pos: DiffLinePosition) -> DiffLinePosition {
        if pos.side() == DiffSide::Original && self.is_deletion(pos.path()) {
            DiffLinePosition::new(pos.path().clone(), DiffSide::Modified, pos.line())
        } else {
            pos
        }
    }

    fn project_range(&self, range: &DiffLineRange, side: DiffSide) -> DiffLineRange {
        if self.is_deletion(range.path()) {
            DiffLineRange::new(range.path().clone(), side, range.start(), range.end())
        } else {
            range.clone()
        }
    }

    pub(super) fn refresh_syntax(&mut self, cx: &mut App) {
        self.syntax.clear();
        self.masks.clear();
        let theme_name = Theme::global(cx).highlight_theme.name.clone();
        if self.syntax_theme != theme_name {
            self.syntax_theme = theme_name;
            if let Some(diff) = self.state.as_ref() {
                let highlighter = syntax::diff_highlighter(cx);
                diff.update(cx, |d, cx| d.set_syntax_highlighter(highlighter, cx));
            }
        }
        let mask = broadcast::enabled(cx);
        let Some(diff) = self
            .state
            .as_ref()
            .filter(|_| mask || !self.markers.is_empty())
        else {
            return;
        };
        let files = self.context.as_ref().map_or_else(
            || {
                if self.filter.hidden {
                    self.filter.complete.as_slice()
                } else {
                    diff.read(cx).files()
                }
            },
            |ctx| ctx.files.as_slice(),
        );
        let sources = files.iter().flat_map(DiffFile::source_lines);
        let mut originals = self.originals.iter();
        for (i, (pos, line)) in sources.enumerate() {
            // Context rows occur once in a unified patch, but render twice in split view.
            let opposite = if self
                .markers
                .get(i)
                .is_some_and(|marker| marker.label().is_empty())
            {
                originals.next().map(DiffGutterMarker::position)
            } else {
                None
            };
            if mask {
                for range in broadcast::sensitive(line) {
                    for position in std::iter::once(&pos).chain(opposite) {
                        self.masks
                            .push(DiffSpanHighlight::new(position.clone(), range.clone()));
                    }
                }
            }
            if self.syntax.len() >= 1024 || i >= self.markers.len() {
                if mask {
                    continue;
                }
                break;
            }
            if line.len() > 1000 || !line.contains(['!', '[', '#', '=', '*', '_', ':']) {
                continue;
            }
            let path = Path::new(pos.path().as_str());
            let mut tokens = syntax::diff_supplement(path, line, cx);
            if matches!(
                path.extension().and_then(|ext| ext.to_str()),
                Some("ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs" | "mts" | "cts")
            ) && line.contains(':')
            {
                let theme = &Theme::global(cx).highlight_theme.style;
                // A hunk can start inside an object, without the opening
                // brace that gives Syntect the context for an unquoted key.
                static KEY: LazyLock<Regex> =
                    LazyLock::new(|| Regex::new(r"^\s*([\p{L}_$][\w$]*)\s*:\s*[^:\s]").unwrap());
                if let Some(key) = KEY.captures(line).and_then(|c| c.get(1))
                    && let Some(style) = theme.syntax.style("property")
                {
                    tokens.push(TextDecoration::new(key.range(), style));
                }
                // Typed parameter declarations use muted names. Keep
                // references inside the body in the variable color.
                static FUNCTION: LazyLock<Regex> = LazyLock::new(|| {
                    Regex::new(r"^\s*(?:export\s+)?(?:default\s+)?(?:async\s+)?function\s+[\w$]+\s*\(([^(){}=]*)\)").unwrap()
                });
                static PARAMETER: LazyLock<Regex> =
                    LazyLock::new(|| Regex::new(r"(?:^|,)\s*([\w$]+)\s*(:)").unwrap());
                if let Some(args) = FUNCTION.captures(line).and_then(|c| c.get(1)) {
                    for capture in PARAMETER.captures_iter(args.as_str()) {
                        let offset =
                            |m: regex::Match<'_>| args.start() + m.start()..args.start() + m.end();
                        if let Some(name) = capture.get(1) {
                            tokens.push(TextDecoration::new(
                                offset(name),
                                HighlightStyle {
                                    color: theme.editor_line_number,
                                    ..Default::default()
                                },
                            ));
                        }
                        if let Some(colon) = capture.get(2)
                            && let Some(style) = theme.syntax.style("keyword")
                        {
                            tokens.push(TextDecoration::new(offset(colon), style));
                        }
                    }
                }
            }
            for token in tokens {
                let Some(color) = token.style.color else {
                    continue;
                };
                for position in std::iter::once(&pos).chain(opposite) {
                    self.syntax.push(
                        DiffSpanHighlight::new(position.clone(), token.range.clone())
                            .with_foreground(color)
                            .with_background(transparent_black()),
                    );
                }
            }
        }
    }
    // Stacked mode has a single gutter. Context and insertions use the new
    // file's coordinates, removals the old file's coordinates.
    fn prepare_gutter(&mut self, text: &str, files: &[DiffFile]) {
        self.markers.clear();
        self.pairs.clear();
        self.words = Default::default();
        self.visible_gutter = None;
        self.scrolling = false;
        self.widths = Default::default();
        self.card_offsets = review::CardOffsets::default();
        self.originals.clear();
        self.changes.clear();
        let mut sources = files.iter().flat_map(DiffFile::source_lines);
        for ((line, context), (_, original)) in
            review_lines(text).zip(review_lines_on_side(text, true))
        {
            let Some((_, path, number)) = context else {
                continue;
            };
            let Some((pos, _)) = sources.next() else {
                self.markers.clear();
                return;
            };
            // Keep GPUI's virtualized gutter for large or unusual patches.
            if pos.path().as_str() != path
                || pos.line() != number
                || number > 999
                || self.markers.len() >= 2048
                || (pos.side() == DiffSide::Original) != line.starts_with('-')
            {
                self.markers.clear();
                return;
            }
            let change = line.starts_with(['-', '+']);
            if change {
                self.changes.push(DiffLineRange::new(
                    pos.path().clone(),
                    pos.side(),
                    number,
                    number,
                ));
            } else if let Some((_, _, n)) = original {
                self.originals.push(DiffGutterMarker::new(
                    ("original-number", self.originals.len()),
                    DiffLinePosition::new(pos.path().clone(), DiffSide::Original, n),
                ));
            }
            let marker = DiffGutterMarker::new(("number", self.markers.len()), pos);
            self.markers.push(if change {
                marker.with_label("change")
            } else {
                marker
            });
        }
        if sources.next().is_some() {
            self.markers.clear();
        } else {
            self.index_pairs();
            self.words = words::Changes::new(files, &self.pairs);
        }
    }
}

// Identify individual files in a multi-file patch that lack a trailing
// newline so ContextLines only skips folding those specific files rather
// than falling back globally across the entire diff panel.
fn no_newline_files(text: &str) -> HashSet<String> {
    let mut files = HashSet::new();
    let mut current: Option<&str> = None;
    for line in text.lines() {
        if let Some(path) = line.strip_prefix("+++ ") {
            current = Some(path.strip_prefix("b/").unwrap_or(path));
        } else if line.starts_with("diff --git ") {
            current = None;
        } else if line == "\\ No newline at end of file"
            && let Some(path) = current
        {
            files.insert(path.to_owned());
        }
    }
    files
}

// Untracked files come from the server as a +++ header and added lines.
// Give them a complete unified hunk while keeping true Git hunks intact.
fn parse_files(text: &str) -> Option<Vec<DiffFile>> {
    if text.is_empty() {
        return Some(vec![]);
    }
    if text.contains("\nDiff truncated") || text.contains("\nBinary or too large to display") {
        return None;
    }
    let mut out = String::new();
    let mut lines = text.lines().peekable();
    let mut blank = true;
    while let Some(line) = lines.next() {
        if blank && let Some(path) = line.strip_prefix("+++ b/") {
            let mut added = String::new();
            let mut n = 0;
            while lines.peek().is_some_and(|s| s.starts_with('+')) {
                added.push_str(lines.next()?);
                added.push('\n');
                n += 1;
            }
            out.push_str(&format!("--- /dev/null\n+++ b/{path}\n@@ -0,0 +1,{n} @@\n"));
            out.push_str(&added);
        } else if !matches!(line, "Staged for commit" | "Unstaged changes") {
            out.push_str(line);
            out.push('\n');
        }
        blank = line.is_empty();
    }
    let files = DiffFile::parse(&out).ok()?;
    // The native viewer keys rows by path. Preserve both sides of a staged
    // file that also has unstaged edits via the sectioned text view.
    let mut names = HashSet::new();
    if files.iter().any(|f| !names.insert(f.path().clone())) {
        return None;
    }
    Some(files)
}

pub(in crate::ui) fn status_icon(file: &DiffFile) -> Div {
    let (name, tint) = match file.status() {
        DiffFileStatus::Added => ("plus", rgb(0x00d697)),
        DiffFileStatus::Deleted => ("minus", rgb(0xf85a5a)),
        DiffFileStatus::Renamed => ("arrow-right", rgb(0xc98eed)),
        _ => ("dot", rgb(0x287ac5)),
    };
    row()
        .justify_center()
        .flex_none()
        .size(px(16.))
        .rounded(px(4.))
        .border(px(1.5))
        .border_color(tint)
        .when(name == "dot", |s| {
            s.child(div().size(px(6.)).rounded_full().bg(tint))
        })
        .when(name != "dot", |s| {
            s.child(icon(name).size(px(13.)).text_color(tint))
        })
}

fn stats(
    file: &DiffFile,
    fg: Rgba,
    add: Rgba,
    remove: Rgba,
    face: SharedString,
    (this, cx): (&Workspace, &Context<Workspace>),
    (hovered, focus): (bool, &keyboard::HeaderFocus),
) -> Div {
    let path = PathBuf::from(file.path().as_str());
    let copy = file.path().clone();
    let active = focus.path.as_ref() == Some(&copy);
    let copying = active && focus.copy;
    let workspace = cx.weak_entity();
    let copied = this.panel_state.diff.navigation.is_copied(&copy);
    let trigger = format!("copy-diff-path-{copy}");
    let hover_bg = this.surface();
    row()
        .relative()
        .when(active && !focus.copy, |s| {
            s.child(
                div()
                    .absolute()
                    .left(px(if focus.all_collapsed { -29. } else { -20. }))
                    .top(relative(0.5))
                    .mt(px(-8.))
                    .size(px(16.))
                    .border_2()
                    .border_color(rgb(keyboard::FOCUS))
                    .child(keyboard::hint(
                        if focus.collapsed {
                            "Expand diff"
                        } else {
                            "Collapse diff"
                        },
                        Some(7.),
                    )),
            )
        })
        .w_full()
        .min_w_0()
        .text_color(fg)
        .font_weight(FontWeight::NORMAL)
        .gap(px(8.))
        .text_size(px(12.))
        .child(status_icon(file))
        .child(
            row()
                .gap(px(8.))
                .flex_1()
                .min_w_0()
                // Keep space between the copy control and the first count.
                // The end of the path (usually the filename) stays visible.
                .mr(px(18.))
                .child(
                    div()
                        .id("diff-file-title")
                        .truncate()
                        .text_ellipsis_start()
                        .line_height(px(16.))
                        .min_w_0()
                        .child(file.path().clone())
                        .when(file.status() != DiffFileStatus::Deleted, |s| {
                            s.cursor_pointer()
                                .hover(|s| s.text_color(fg.blend(rgb(0x346bf1).opacity(0.16))))
                                .on_click(move |_, _, cx| {
                                    cx.stop_propagation();
                                    let _ = workspace.update(cx, |this, cx| {
                                        if this.files.is_empty() {
                                            this.workspace(WorkspaceAction::Files(String::new()));
                                        }
                                        this.choose_file(path.clone(), false, cx);
                                    });
                                })
                        }),
                )
                .child(
                    row()
                        .id("copy-diff-path")
                        .aria_label("Copy file path")
                        .size(px(20.))
                        .mx(px(-2.))
                        .rounded(px(5.))
                        .justify_center()
                        .flex_none()
                        .cursor_pointer()
                        .when(!hovered && !copying && !copied, |s| {
                            // A fast pointer press can arrive before hover is painted.
                            // Keep it on Copy instead of toggling the entire header.
                            s.opacity(0.).group_hover("diff-header", |s| s.opacity(1.))
                        })
                        .relative()
                        .when(copying, |s| {
                            s.child(
                                div()
                                    .absolute()
                                    .inset(px(2.))
                                    .border_2()
                                    .border_color(rgb(keyboard::FOCUS)),
                            )
                            .child(keyboard::hint(
                                if copied { "Copied" } else { "Copy path" },
                                Some(5.),
                            ))
                        })
                        .group("diff-copy")
                        .child(
                            icon(if copied { "check" } else { "copy" })
                                .size(px(12.))
                                .text_color(if copied { add } else { fg.opacity(0.5) })
                                .when(!copied, |s| {
                                    s.group_hover("diff-copy", |s| s.text_color(fg.opacity(0.8)))
                                }),
                        )
                        .hover(move |s| s.bg(hover_bg))
                        .when(!copying, |s| {
                            this.with_hint(
                                s,
                                trigger,
                                if copied { "Copied" } else { "Copy path" }.into(),
                                true,
                                cx,
                            )
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.hint = None;
                            let diff = &mut this.panel_state.diff;
                            if let Some(i) = diff.state.as_ref().and_then(|state| {
                                state
                                    .read(cx)
                                    .files()
                                    .iter()
                                    .position(|f| f.path() == &copy)
                            }) {
                                diff.navigation.focus_header(i, true, window, cx);
                            }
                            diff.navigation.copy_path(copy.clone(), cx);
                        })),
                ),
        )
        .child(
            div()
                .text_size(px(11.))
                .line_height(px(11.))
                .font_family(face.clone())
                .text_color(add)
                .child(format!("+{}", file.additions())),
        )
        .child(
            div()
                .text_right()
                .text_size(px(11.))
                .line_height(px(11.))
                .font_family(face)
                .w(px(30.))
                .text_color(remove)
                .child(format!("-{}", file.deletions())),
        )
}

impl Workspace {
    pub(in crate::ui) fn review_roots(&self) -> Vec<PathBuf> {
        let Some(thread) = self.current() else {
            return Vec::new();
        };
        let Some(project) = self
            .state
            .projects
            .iter()
            .find(|p| Some(p.id) == thread.project && p.path == thread.cwd)
        else {
            return Vec::new();
        };
        let mut roots = vec![thread.cwd.clone()];
        roots.extend(
            project
                .folders
                .iter()
                .filter(|f| f.git && !f.missing)
                .map(|f| f.path.clone()),
        );
        roots
    }

    fn select_repository(&mut self, index: usize, cx: &mut Context<Self>) {
        self.panel_state.popup = None;
        let roots = self.review_roots();
        let Some(path) = roots.get(index) else { return };
        let target = (index != 0).then(|| path.clone());
        if target != self.review_repository {
            if self.panel_state.diff.review.is_some() {
                self.toast = Some(
                    "Finish or cancel your review comment before switching repositories.".into(),
                );
            } else {
                self.review_repository = target;
                self.panel_state.diff.commits = None;
                self.panel_state.diff.commit_subject = None;
                self.panel_state.diff.comparison = Default::default();
                self.panel_state.diff.remembered_base = None;
                self.panel_state.diff.resolved_base = None;
                self.prepare_diff("", cx);
                self.diff.clear();
                self.request_diff_workspace(
                    if matches!(self.diff_source, Some(WorkspaceAction::Uncommitted(_))) {
                        WorkspaceAction::Uncommitted(false)
                    } else {
                        WorkspaceAction::Diff(None)
                    },
                );
                if self.review_repository.is_some() {
                    self.workspace(WorkspaceAction::ComparisonRefs);
                }
            }
        }
        cx.notify();
    }

    pub(super) fn repository_key(&mut self, k: &Keystroke, cx: &mut Context<Self>) -> bool {
        let len = self.review_roots().len();
        let index = self.panel_state.diff.repository_index;
        match k.key.as_str() {
            "up" | "down" | "home" | "end" if len > 0 => {
                let index = match k.key.as_str() {
                    "home" => 0,
                    "end" => len - 1,
                    "up" => (index + len - 1) % len,
                    _ => (index + 1) % len,
                };
                self.panel_state.diff.repository_index = index;
                self.panel_state
                    .diff
                    .repository_scroll
                    .scroll_to_item(index);
                cx.notify();
            }
            "enter" | "space" => self.select_repository(index, cx),
            _ => return false,
        }
        true
    }

    pub(super) fn repository_choices(&self, cx: &Context<Self>) -> Div {
        let roots = self.review_roots();
        let over = self.over();
        let mut list = col()
            .id("repo-choices")
            .max_h(px(312.))
            .overflow_y_scroll()
            .track_scroll(&self.panel_state.diff.repository_scroll);
        for (index, path) in roots.iter().enumerate() {
            let label = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string();
            let hint = path.display().to_string();
            list = list.child(
                row()
                    .id(("review-repository", index))
                    .flex_none()
                    .h(px(28.))
                    .rounded(px(5.))
                    .px(px(8.))
                    .cursor_pointer()
                    .when(self.panel_state.diff.repository_index == index, |s| {
                        s.bg(over)
                    })
                    .tooltip(move |w, cx| Tooltip::new(hint.clone()).build(w, cx))
                    .child(div().truncate().child(label))
                    .on_hover(cx.listener(move |this, hover: &bool, _, cx| {
                        if *hover {
                            this.panel_state.diff.repository_index = index;
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| this.select_repository(index, cx))),
            );
        }
        div().child(list)
    }

    pub(in crate::ui) fn unfinished_diff(&self, cx: &App) -> bool {
        let diff = &self.panel_state.diff;
        !diff.saved_reviews.is_empty()
            || diff
                .review
                .as_ref()
                .is_some_and(|review| !review.input.read(cx).value().is_empty())
    }

    pub(in crate::ui) fn reviewed_threads(&self, cx: &App) -> Vec<Id> {
        let diff = &self.panel_state.diff;
        let mut ids = diff.saved_reviews.keys().copied().collect::<Vec<_>>();
        if let Some((id, _)) = &diff.owner
            && diff
                .review
                .as_ref()
                .is_some_and(|review| !review.input.read(cx).value().is_empty())
        {
            ids.push(*id);
        }
        ids
    }

    pub(in crate::ui) fn take_diff_comment(
        &mut self,
        id: Id,
        cx: &App,
    ) -> Option<serde_json::Value> {
        let diff = &mut self.panel_state.diff;
        let review = if diff.owner.as_ref().is_some_and(|(owner, _)| *owner == id) {
            diff.review.take()
        } else {
            diff.saved_reviews.remove(&id).map(|(_, r)| r)
        }?;
        let text = review.input.read(cx).value();
        (!text.is_empty()).then(|| {
            serde_json::json!({
                "path": review.position.path().as_str(),
                "line": review.position.line(),
                "original": review.range.end_side()==DiffSide::Original,
                "quote": review.quote, "comment":text.to_string(),
            })
        })
    }

    pub(in crate::ui) fn prepare_diff(&mut self, text: &str, cx: &mut Context<Self>) {
        let scope = self.current().map(|t| (t.id, t.cwd.clone()));
        let section = scope.as_ref().map(|(id, cwd)| {
            session::Scope::new(
                *id,
                self.review_repository.as_ref().unwrap_or(cwd),
                self.diff_source.as_ref(),
            )
        });
        let split = self.preference("diff-layout", "Stacked") == "Side by side";
        let collapsed = self.preference("diff-state", "Collapsed") == "Collapsed"
            && !matches!(self.diff_source, Some(WorkspaceAction::Review { .. }));
        let state = &mut self.panel_state.diff;
        state.resolved_search = None;
        state.hovered_line = None;
        state.header_menu = None;
        if state.owner != scope {
            if let (Some((id, root)), Some(review)) = (&state.owner, state.review.take())
                && !review.input.read(cx).value().is_empty()
            {
                state.saved_reviews.insert(*id, (root.clone(), review));
            }
            state.review = scope.as_ref().and_then(|(id, root)| {
                state
                    .saved_reviews
                    .remove(id)
                    .filter(|(path, _)| path == root)
                    .map(|(_, review)| review)
            });
            state.folded.clear();
            state.navigation.tree_focus = Default::default();
        } else if self.diff == text
            && state.state.is_some()
            && state.session.showing(&section, collapsed)
        {
            return;
        } else if state
            .review
            .as_ref()
            .is_some_and(|r| r.input.read(cx).value().is_empty())
        {
            state.review = None;
        }
        state.owner = scope;
        let exceptions = state.session.switch(
            section,
            collapsed,
            state.state.as_ref().map(|entity| entity.read(cx)),
            &state.filter,
        );
        state.context = None;
        state.single_column_files = Rc::default();
        let hide_tests = self
            .client
            .recovery_dir
            .parent()
            .is_some_and(|d| d.join("diff-hide-tests").is_file())
            && !matches!(self.diff_source, Some(WorkspaceAction::Review { .. }));
        state.filter = Default::default();
        state.state = parse_files(text).map(|files| {
            let mut files: Vec<_> = files
                .into_iter()
                .map(|file| {
                    if file.language().as_str() == "text"
                        && let Some(lang) =
                            source::lang_token_for_path(Path::new(file.path().as_str()))
                    {
                        file.with_language(lang)
                    } else {
                        file
                    }
                })
                .collect();
            state.tabs = tabs::Tabs::project(text, &mut files);
            state.filter = filter::FileFilter::new(&files);
            state.prepare_gutter(text, &files);
            state.sort_files(&mut files);
            state.project_single_columns(&mut files);
            let skip = no_newline_files(text);
            if !state.markers.is_empty()
                && let Some(context) = context::ContextLines::new(&files, &state.changes, &skip)
                && let Some(visible) = context.visible()
            {
                files = visible;
                state.widths = gutter::Widths::new(&files, &state.pairs);
                state.context = Some(context);
            }
            let highlighter = syntax::diff_highlighter(cx);
            state.syntax_theme = Theme::global(cx).highlight_theme.name.clone();
            let diff = cx.new(|cx| {
                let folded: Vec<_> = files
                    .iter()
                    .map(DiffFile::path)
                    .filter(|p| exceptions.contains(*p) != collapsed)
                    .cloned()
                    .collect();
                let mut d = DiffState::new(files, cx)
                    .with_syntax_highlighter(highlighter)
                    .with_context_lines(state.context.is_none().then_some(3))
                    .with_min_collapsed_lines(1)
                    .with_expansion_lines(20)
                    .with_mode(if split {
                        DiffMode::Split
                    } else {
                        DiffMode::Unified
                    });
                if !state.markers.is_empty() {
                    d = d.with_inline_unit(None);
                }
                d.set_files_collapsed(folded, true, cx);
                state.filter.set_hidden(hide_tests, &mut d, cx);
                state.navigation.tree_focus.retain(d.files());
                d
            });
            cx.subscribe(&diff, |_, _, _: &DiffEvent, cx| cx.notify())
                .detach();
            diff
        });
        state.refresh_syntax(cx);
        if let Some(mut review) = state.review.take() {
            review.position = state.display_position(excerpt::anchor(&review.range));
            state.reveal_position(&review.position, cx);
            // Never attach an in-progress comment to different source when a
            // refresh or whitespace toggle changes the patch.
            review.detached = true;
            if let Some(entity) = &state.state
                && entity.read(cx).has_line(&review.position)
                && let Some((_, quote, opposite)) = excerpt::selection(text, &review.range)
                && quote == review.quote
            {
                review.opposite = opposite;
                review.detached = false;
                entity.update(cx, |s, cx| s.scroll_to_line(review.position.clone(), cx));
            }
            state.review = Some(review);
        }
    }
    fn review_diff_range(
        &mut self,
        range: &DiffLineRange,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = &self
            .panel_state
            .diff
            .project_range(range, DiffSide::Original);
        if let Some(review) = &self.panel_state.diff.review
            && (review.range == *range || !review.input.read(cx).value().is_empty())
        {
            review.input.update(cx, |s, cx| s.focus(window, cx));
            return;
        }
        let (range, quote, opposite) = excerpt::selection(&self.diff, range).unwrap_or_else(|| {
            let side = if range.end_side() == DiffSide::Original {
                "original"
            } else {
                "modified"
            };
            (
                range.clone(),
                format!("Review {}:{} ({side})", range.path(), range.end()),
                None,
            )
        });
        let position = self
            .panel_state
            .diff
            .display_position(excerpt::anchor(&range));
        let input = cx.new(|cx| TextareaState::new(window, cx));
        input.update(cx, |s, cx| s.focus(window, cx));
        cx.subscribe(&input, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.draft_generation += 1;
            }
            cx.notify();
        })
        .detach();
        self.panel_state.diff.review = Some(InlineReview {
            size: textarea::TextareaSize::new(68.),
            range,
            position,
            opposite,
            quote,
            input,
            detached: false,
        });
        cx.notify();
    }

    fn diff_word_wrap(&self) -> bool {
        self.panel_state
            .diff
            .word_wrap
            .unwrap_or_else(|| self.pref_on("word-wrap", true))
    }

    fn diff_ignore_whitespace(&self) -> bool {
        self.panel_state
            .diff
            .ignore_whitespace
            .unwrap_or(self.state.options.ignore_whitespace)
    }

    fn request_diff_workspace(&mut self, action: WorkspaceAction) {
        let saved = self.state.options.ignore_whitespace;
        self.state.options.ignore_whitespace = self.diff_ignore_whitespace();
        self.workspace(action);
        self.state.options.ignore_whitespace = saved;
    }

    fn sync_diff_local_preferences(&mut self) {
        let global_wrap = self.pref_on("word-wrap", true);
        let global_space = self.state.options.ignore_whitespace;
        let diff = &mut self.panel_state.diff;
        if diff.last_global_word_wrap.replace(global_wrap) == Some(!global_wrap) {
            diff.word_wrap = None;
        }
        if diff.last_global_ignore_whitespace.replace(global_space) == Some(!global_space) {
            diff.ignore_whitespace = None;
        }
        if self.panel_state.popup.is_some() {
            diff.header_menu = None;
        }
        let Some(local_space) = diff.ignore_whitespace else {
            return;
        };
        let Some(source) = self.diff_source.clone() else {
            return;
        };
        let source_space = match &source {
            WorkspaceAction::Diff(_) => Some(false),
            WorkspaceAction::DiffIgnoringSpace(_) => Some(true),
            WorkspaceAction::TurnDiff(_, ignore)
            | WorkspaceAction::Uncommitted(ignore)
            | WorkspaceAction::Compare(_, ignore)
            | WorkspaceAction::Review {
                ignore_space: ignore,
                ..
            } => Some(*ignore),
            _ => None,
        };
        if source_space == Some(!local_space) {
            self.request_diff_workspace(source);
        }
    }

    fn open_header_menu(
        &mut self,
        path: SharedString,
        deleted: bool,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.hint = None;
        self.panel_state.popup = None;
        let activation = cx.observe_window_activation(window, |this, window, cx| {
            if !window.is_window_active() && this.panel_state.diff.header_menu.take().is_some() {
                cx.notify();
            }
        });
        self.panel_state.diff.header_menu = Some(HeaderMenu {
            path,
            deleted,
            position,
            cursor: None,
            _activation: activation,
        });
        cx.notify();
    }

    fn run_header_menu_action(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(menu) = self.panel_state.diff.header_menu.take() else {
            return;
        };
        match index {
            0 if !menu.deleted => {
                if self.files.is_empty() {
                    self.workspace(WorkspaceAction::Files(String::new()));
                }
                self.choose_file(PathBuf::from(menu.path.as_str()), false, cx);
            }
            1 => {
                self.panel_state.diff.navigation.copy_path(menu.path, cx);
            }
            2 => {
                if let Some(entity) = self.panel_state.diff.state.clone() {
                    entity.update(cx, |s, cx| {
                        let was_all_collapsed =
                            s.files().iter().all(|f| s.is_file_collapsed(f.path()));
                        let collapsed = s.is_file_collapsed(&menu.path);
                        s.set_file_collapsed(&menu.path, !collapsed, cx);
                        if was_all_collapsed && collapsed {
                            self.panel_state.diff.navigation.restore_header(s, cx);
                        }
                    });
                    window.on_next_frame(|w, _| w.refresh());
                }
            }
            _ => {}
        }
        cx.notify();
    }

    fn diff_header_menu(
        &self,
        entity: &Entity<DiffState>,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        if self.panel_state.popup.is_some() {
            return None;
        }
        let menu = self.panel_state.diff.header_menu.as_ref()?;
        let state = entity.read(cx);
        if !state.files().iter().any(|f| f.path() == &menu.path) {
            return None;
        }
        let collapsed = state.is_file_collapsed(&menu.path);
        let over = self.over();
        let items = [
            (0usize, "file", "Open file", !menu.deleted),
            (1usize, "copy", "Copy file path", true),
            (
                2usize,
                if collapsed {
                    "chevrons-up-down"
                } else {
                    "chevrons-down-up"
                },
                if collapsed { "Expand" } else { "Collapse" },
                true,
            ),
        ];
        let mut list = col()
            .id("diff-header-context-menu")
            .occlude()
            .w(px(164.))
            .p(px(4.))
            .rounded(px(8.))
            .border_1()
            .border_color(if self.state.options.light {
                self.edge()
            } else {
                rgb(0x282828)
            })
            .bg(self.surface())
            .text_color(self.fg())
            .text_size(px(13.))
            .font_weight(FontWeight::NORMAL)
            .shadow_lg()
            .on_mouse_down_out(cx.listener(|this, e: &MouseDownEvent, window, cx| {
                if this.panel_state.diff.header_menu.take().is_some() {
                    if e.button != MouseButton::Right {
                        window.prevent_default();
                        cx.stop_propagation();
                    }
                    cx.notify();
                }
            }));
        for (index, glyph, label, enabled) in items {
            let highlighted = menu.cursor == Some(index);
            list = list.child(
                row()
                    .id(("diff-header-menu-item", index))
                    .h(px(28.))
                    .px(px(8.))
                    .gap(px(8.))
                    .rounded(px(4.))
                    .text_color(if enabled {
                        self.fg()
                    } else {
                        self.dim().opacity(0.55)
                    })
                    .child(icon(glyph).size(px(13.)).text_color(if enabled {
                        self.dim()
                    } else {
                        self.dim().opacity(0.55)
                    }))
                    .child(label)
                    .when(enabled, |s| {
                        s.cursor_pointer()
                            .when(highlighted, |s| s.bg(over))
                            .hover(move |s| s.bg(over))
                            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                                window.prevent_default();
                                cx.stop_propagation();
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.run_header_menu_action(index, window, cx);
                            }))
                    }),
            );
        }
        Some(
            deferred(
                anchored()
                    .anchor(Anchor::TopLeft)
                    .attach(
                        Bounds::new(menu.position, size(px(0.), px(0.))),
                        Anchor::TopLeft,
                    )
                    .snap_to_window_with_margin(px(8.))
                    .child(list),
            )
            .priority(5)
            .into_any_element(),
        )
    }

    pub(super) fn diff_shortcut(
        &mut self,
        k: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some(menu) = self.panel_state.diff.header_menu.as_mut() {
            let first = usize::from(menu.deleted);
            let last = 2usize;
            match k.key.as_str() {
                "escape" => {
                    self.panel_state.diff.header_menu = None;
                }
                "down" => {
                    menu.cursor = Some(menu.cursor.filter(|&i| i < last).map_or(first, |i| i + 1));
                }
                "up" => {
                    menu.cursor = Some(menu.cursor.filter(|&i| i > first).map_or(last, |i| i - 1));
                }
                "home" => menu.cursor = Some(first),
                "end" => menu.cursor = Some(last),
                "enter" | "space" => {
                    if let Some(index) = menu.cursor {
                        self.run_header_menu_action(index, window, cx);
                        return true;
                    }
                    self.panel_state.diff.header_menu = None;
                }
                _ => return false,
            }
            cx.notify();
            return true;
        }
        if !self
            .panel_state
            .diff
            .review
            .as_ref()
            .is_some_and(|r| r.input.read(cx).focus_handle(cx).is_focused(window))
        {
            return false;
        }
        if k.key == "escape" {
            self.finish_review(false, window, cx);
        } else if k.key == "enter" && (k.modifiers.control || k.modifiers.platform) {
            self.finish_review(true, window, cx);
        } else {
            return false;
        }
        true
    }

    fn finish_review(&mut self, submit: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(review) = &self.panel_state.diff.review else {
            return;
        };
        if submit {
            let text = review.input.read(cx).value();
            if text.trim().is_empty() {
                return;
            }
            let position = review.position.clone();
            self.add_review_note(
                api::ReviewNote {
                    id: Id::new_v4(),
                    path: self.review_repository.as_ref().map_or_else(
                        || review.position.path().to_string(),
                        |path| {
                            path.join(review.position.path().to_string())
                                .display()
                                .to_string()
                        },
                    ),
                    line: review.position.line(),
                    original: review.range.end_side() == DiffSide::Original,
                    section: Some(
                        self.diff_source
                            .as_ref()
                            .map_or_else(|| "Changes".to_owned(), |s| self.diff_label(s)),
                    ),
                    quote: review.quote.clone(),
                    comment: text.trim().to_owned(),
                },
                window,
                cx,
            );
            self.panel_state.diff.review_context(&position, cx);
        }
        self.panel_state.diff.review = None;
        if !submit && let Some(focus) = &self.panel_state.diff.menu.focus {
            focus.focus(window, cx);
        } else {
            self.focus_composer(window, cx);
        }
        cx.notify();
    }

    fn diff_button(
        &self,
        stop: Stop,
        name: &'static str,
        label: impl Into<String>,
        active: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let over = self.over();
        let label = label.into();
        let button = row()
            .id(name)
            .aria_label(label.clone())
            .flex_none()
            .justify_center()
            .rounded(px(7.))
            .size(px(28.))
            .when(active, |s| s.bg(self.surface()))
            .cursor_pointer()
            .hover(move |s| s.bg(over))
            .child(icon(name).size(px(14.)).text_color(self.dim()));
        let button = self
            .panel_state
            .diff
            .navigation
            .button(stop, button, &label);
        if matches!(stop, Stop::Stacked | Stop::Split | Stop::Folders)
            || self.panel_state.diff.navigation.current == Some(stop)
        {
            button
        } else {
            self.with_hint(button, format!("diff-{name}-{label}"), label, false, cx)
        }
    }
    fn diff_toolbar(
        &self,
        width: f32,
        entity: &Entity<DiffState>,
        add: Rgba,
        remove: Rgba,
        cx: &Context<Self>,
    ) -> Div {
        let state = entity.read(cx);
        let filter = &self.panel_state.diff.filter;
        let files = if filter.hidden {
            filter.complete.as_slice()
        } else {
            state.files()
        };
        let has_files = !files.is_empty();
        let collapsed = !state.files().is_empty()
            && state
                .files()
                .iter()
                .all(|file| state.is_file_collapsed(file.path()));
        let split = state.mode() == DiffMode::Split;
        let projected = &self.panel_state.diff.single_column_files;
        let added = files
            .iter()
            .map(|file| projected.get(file.path()).unwrap_or(file).additions())
            .sum::<usize>();
        let removed = files
            .iter()
            .map(|file| projected.get(file.path()).unwrap_or(file).deletions())
            .sum::<usize>();
        let over = self.over();
        let source = self
            .diff_source
            .clone()
            .unwrap_or(WorkspaceAction::Diff(None));
        let roots = self.review_roots();
        let has_choice = roots.len() > 1
            && !matches!(
                source,
                WorkspaceAction::TurnDiff(..) | WorkspaceAction::Review { .. }
            );
        let commit = matches!(source, WorkspaceAction::ShowCommit(_));
        // With two pickers the upstream toolbar drops the stats and
        // layout switch at 30rem. A commit SHA also tightens the gaps.
        // At 320-385px sheet widths (761-919px windows), compact toolbar
        // buttons and hide inline totals so #diff-source keeps its label.
        let compact_bar = width < 386.;
        let show_layout = !has_choice || width >= 480.;
        let show_stats = show_layout && width >= 430.;
        let btn_size = px(if compact_bar { 24. } else { 28. });
        let mut bar = row()
            .flex_none()
            .h(px(28.))
            .mb(px(12.))
            .px(px(if compact_bar { 6. } else { 8. }))
            .gap(px(if commit {
                0.
            } else if compact_bar {
                2.
            } else {
                4.
            }))
            .text_size(px(12.))
            .child(
                row()
                    .id("diff-source")
                    .flex_shrink(1.)
                    .when(!commit && !has_choice && width >= 386., |s| s.flex_none())
                    .min_w(px(if has_choice {
                        56.
                    } else if commit {
                        72.
                    } else {
                        88.
                    }))
                    .max_w(px(178.))
                    .h(px(24.))
                    .px(px(if commit && width < 348. {
                        2.
                    } else if compact_bar {
                        6.
                    } else {
                        8.
                    }))
                    .overflow_hidden()
                    .justify_center()
                    .gap(px(5.))
                    .rounded(px(6.))
                    .bg(self.surface())
                    .cursor_pointer()
                    .hover(move |s| s.bg(over))
                    .child(div().min_w_0().truncate().child(self.diff_label(&source)))
                    .child(icon("chevron-down").size(px(12.)).flex_none())
                    .when_some(self.panel_state.diff.menu.focus.as_ref(), |s, focus| {
                        s.track_focus(&focus.clone().tab_stop(true)).when(
                            self.panel_state.diff.navigation.current == Some(Stop::Scope),
                            |s| {
                                s.relative().child(
                                    div()
                                        .absolute()
                                        .inset(px(2.))
                                        .rounded(px(5.))
                                        .border_2()
                                        .border_color(rgb(keyboard::FOCUS)),
                                )
                            },
                        )
                    })
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.toggle_diff_menu(window, cx);
                    })),
            );
        if has_choice {
            let selected = self.review_repository.as_ref().unwrap_or(&roots[0]);
            let name = selected
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string();
            let hint = selected.display().to_string();
            bar = bar.child(
                self.panel_state
                    .diff
                    .navigation
                    .button(Stop::Repository, row().id("review-repository"), &name)
                    .flex_shrink(1.)
                    .when(self.panel_state.popup == Some(Popup::Repository), |s| {
                        s.bg(self.surface())
                    })
                    .ml(px(if width < 443. { 0. } else { 8. }))
                    .min_w(px(if width < 443. { 22. } else { 56. }))
                    .max_w(px(if width < 530. { 56. } else { 192. }))
                    .h(px(24.))
                    .px(px(if width < 443. { 3. } else { 8. }))
                    .gap(px(if width < 443. { 0. } else { 4. }))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .text_color(self.dim())
                    .hover(move |s| s.bg(over))
                    .tooltip(move |w, cx| {
                        kit::component::tooltip::Tooltip::new(hint.clone()).build(w, cx)
                    })
                    .child(div().min_w_0().truncate().child(name))
                    .child(icon("chevron-down").size(px(14.)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        let roots = this.review_roots();
                        let selected = roots
                            .iter()
                            .position(|path| Some(path) == this.review_repository.as_ref())
                            .unwrap_or_default();
                        this.panel_state.diff.repository_index = selected;
                        this.panel_state
                            .diff
                            .repository_scroll
                            .scroll_to_item(selected);
                        this.panel_state.toggle(Popup::Repository);
                        cx.notify();
                    })),
            );
        }
        if let WorkspaceAction::ShowCommit(ref hash) = source {
            let url = self
                .status
                .github
                .as_ref()
                .filter(|_| {
                    self.review_repository.is_none() && hash.chars().all(|c| c.is_ascii_hexdigit())
                })
                .map(|repo| format!("https://github.com/{repo}/commit/{hash}"));
            bar = bar.child(
                div()
                    .id("review-commit-hash")
                    .flex_none()
                    .ml(px(12.))
                    .mr(px(if width < 348. { -6. } else { 6. }))
                    .font_family(self.code_font().to_owned())
                    .text_color(self.dim())
                    .when_some(url, |s, url| {
                        self.with_hint(
                            s.cursor_pointer().underline().on_click({
                                let url = url.clone();
                                move |_, _, cx| cx.open_url(&url)
                            }),
                            "review-commit-hash",
                            url,
                            false,
                            cx,
                        )
                    })
                    .child(hash.chars().take(7).collect::<String>()),
            );
        } else if width >= (if has_choice { 465. } else { 445. })
            && matches!(
                source,
                WorkspaceAction::Compare(..)
                    | WorkspaceAction::Diff(_)
                    | WorkspaceAction::DiffIgnoringSpace(_)
            )
        {
            let label = if let WorkspaceAction::Compare(branch, _) = &source {
                branch.clone()
            } else {
                self.panel_state
                    .diff
                    .resolved_base
                    .clone()
                    .unwrap_or_else(|| "Automatic".into())
            };
            let head = &self.panel_state.diff.comparison.head;
            let head = if !head.is_empty() {
                head.as_str()
            } else if self.review_repository.is_none()
                && !self.status.branch.is_empty()
                && !self.status.branch.starts_with("HEAD ")
            {
                self.status.branch.as_str()
            } else {
                "HEAD"
            };
            let comparison_hint = format!("{head} → {label}");
            let mut refs = row()
                .ml(px(8.))
                .min_w_0()
                .gap(px(8.))
                .overflow_hidden()
                .text_color(self.dim());
            if width >= 600. {
                refs = refs
                    .child(
                        self.with_hint(
                            div()
                                .id("comparison-head")
                                .min_w(px(32.))
                                .max_w(px(192.))
                                .truncate()
                                .child(head.to_owned()),
                            "comparison-head",
                            comparison_hint,
                            false,
                            cx,
                        ),
                    )
                    .child(icon("arrow-right").size(px(14.)));
            } else {
                refs = refs.child(self.with_hint(
                    div().id("comparison-vs").flex_none().child("vs"),
                    "comparison-vs",
                    comparison_hint,
                    false,
                    cx,
                ));
            }
            bar = bar.child(refs.child(self.comparison_button(label, cx)));
        }
        bar = bar
            .child(spacer())
            .when(has_files && show_stats, |s| {
                s.child(
                    div()
                        .when(commit, |s| s.mr(px(4.)))
                        .font_family(self.code_font().to_owned())
                        .text_size(px(11.))
                        .text_color(add)
                        .child(format!("+{added}")),
                )
                .child(
                    div()
                        .mr(px(4.))
                        .font_family(self.code_font().to_owned())
                        .text_size(px(11.))
                        .text_color(remove)
                        .child(format!("-{removed}")),
                )
            })
            .when(!matches!(source, WorkspaceAction::TurnDiff(..)), |s| {
                s.child(
                    self.diff_button(Stop::Refresh, "refresh-cw", "Refresh diff", false, cx)
                        .size(btn_size)
                        .on_click(cx.listener({
                            let source = source.clone();
                            move |this, _, _, cx| {
                                this.request_diff_workspace(source.clone());
                                cx.notify();
                            }
                        })),
                )
            })
            .when(has_files, |s| {
                s.child(
                    self.diff_button(
                        Stop::Collapse,
                        if collapsed {
                            "chevrons-up-down"
                        } else {
                            "chevrons-down-up"
                        },
                        if collapsed {
                            "Expand all files"
                        } else {
                            "Collapse all files"
                        },
                        false,
                        cx,
                    )
                    .size(btn_size)
                    .on_click(cx.listener({
                        let entity = entity.clone();
                        move |this, _, _, cx| {
                            entity.update(cx, |s, cx| {
                                s.set_all_files_collapsed(!collapsed, cx);
                                if collapsed {
                                    this.panel_state.diff.navigation.restore_header(s, cx);
                                }
                            });
                            cx.notify();
                        }
                    })),
                )
            });
        let mut layout = row()
            .bg(self.surface())
            .rounded(px(8.))
            .p(px(2.))
            .gap(px(2.));
        for (stop, active, name, label, mode) in [
            (
                Stop::Stacked,
                !split,
                "rows-3",
                "Stacked",
                DiffMode::Unified,
            ),
            (
                Stop::Split,
                split,
                "columns-2",
                "Side by side",
                DiffMode::Split,
            ),
        ] {
            let entity = entity.clone();
            layout = layout.child(
                self.diff_button(stop, name, label, false, cx)
                    .w(px(if compact_bar { 24. } else { 32. }))
                    .h(px(24.))
                    .rounded(px(5.))
                    .when(active, |s| s.bg(over))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        entity.update(cx, |s, cx| s.set_mode(mode, cx));
                        this.state
                            .options
                            .preferences
                            .insert("diff-layout".into(), label.into());
                        this.save_settings();
                        cx.notify();
                    })),
            );
        }
        let wrap = self.diff_word_wrap();
        let ignore_whitespace = self.diff_ignore_whitespace();
        bar.when(show_layout, |bar| bar.child(layout))
            .child(
                self.diff_button(
                    Stop::Wrap,
                    "text-wrap",
                    if wrap {
                        "Disable line wrapping"
                    } else {
                        "Enable line wrapping"
                    },
                    wrap,
                    cx,
                )
                .size(btn_size)
                .on_click(cx.listener(|this, _, _, cx| {
                    let next = !this.diff_word_wrap();
                    this.panel_state.diff.word_wrap = Some(next);
                    cx.notify();
                })),
            )
            .child(
                self.diff_button(
                    Stop::Space,
                    "pilcrow",
                    if ignore_whitespace {
                        "Show whitespace changes"
                    } else {
                        "Hide whitespace changes"
                    },
                    ignore_whitespace,
                    cx,
                )
                .size(btn_size)
                .on_click(cx.listener(move |this, _, _, cx| {
                    let next = !this.diff_ignore_whitespace();
                    this.panel_state.diff.ignore_whitespace = Some(next);
                    let action = match source.clone() {
                        WorkspaceAction::Review { path, staged, .. } => WorkspaceAction::Review {
                            path,
                            staged,
                            ignore_space: next,
                        },
                        other => other,
                    };
                    this.request_diff_workspace(action);
                    cx.notify();
                })),
            )
            .when(!filter.tests.is_empty(), |s| {
                let count = filter.tests.len();
                let hidden = filter.hidden;
                let label = if hidden {
                    format!(
                        "Show {count} hidden test file{}",
                        if count == 1 { "" } else { "s" }
                    )
                } else {
                    "Hide test files".into()
                };
                s.child(
                    self.diff_button(Stop::Tests, "flask-conical-off", label, hidden, cx)
                        .size(btn_size)
                        .on_click(
                            cx.listener(move |this, _, _, cx| this.hide_test_files(!hidden, cx)),
                        ),
                )
            })
            .when(has_files, |s| {
                s.child(
                    self.diff_button(
                        Stop::TreeToggle,
                        "folder-tree",
                        if self.panel_state.diff.show_tree && !files.is_empty() {
                            "Hide file tree"
                        } else {
                            "Show file tree"
                        },
                        self.panel_state.diff.show_tree,
                        cx,
                    )
                    .size(btn_size)
                    .on_click(cx.listener(|this, _, _, cx| {
                        let diff = &mut this.panel_state.diff;
                        diff.show_tree = !diff.show_tree;
                        diff.tree_preference = Some(diff.show_tree);
                        if let Some(dir) = this.client.recovery_dir.parent() {
                            let _ = std::fs::write(
                                dir.join("diff-file-tree"),
                                diff.show_tree.to_string(),
                            );
                        }
                        if !diff.show_tree {
                            diff.navigation.tree_focus = Default::default();
                        }
                        cx.notify();
                    })),
                )
            })
    }
    fn diff_label(&self, source: &WorkspaceAction) -> String {
        match source {
            WorkspaceAction::ShowCommit(hash) => self
                .panel_state
                .diff
                .commit_subject
                .as_ref()
                .filter(|(id, title)| id.starts_with(hash) && !title.is_empty())
                .map(|(_, title)| title)
                .or_else(|| {
                    self.panel_state
                        .diff
                        .commits
                        .as_ref()?
                        .iter()
                        .find(|(id, _, _)| id == hash)
                        .map(|(_, name, _)| name)
                })
                .cloned()
                .unwrap_or_else(|| "Commit".into()),
            WorkspaceAction::TurnDiff(turn, _) => {
                if self
                    .current()
                    .is_some_and(|t| t.active_turn == Some(*turn) || t.unsent && self.follow_turn)
                {
                    return "Current turn".into();
                }
                if self.follow_turn {
                    return "Latest turn".into();
                }
                let turns = self.current().map_or(&[][..], |t| t.checkpoints.as_slice());
                if self.current().and_then(|t| t.review_turn()) == Some(*turn) {
                    "Latest turn".into()
                } else {
                    turns
                        .iter()
                        .find(|c| c.turn == *turn)
                        .map_or_else(|| "Turn".into(), |c| format!("Turn {}", c.number))
                }
            }
            WorkspaceAction::Uncommitted(_) => "Uncommitted".into(),
            WorkspaceAction::Review { staged: true, .. } => "Staged".into(),
            WorkspaceAction::Review { .. } => "Unstaged".into(),
            _ => "Changes".into(),
        }
    }
    fn diff_tree(
        &self,
        width: f32,
        sheet: bool,
        entity: &Entity<DiffState>,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let files = entity.read(cx).files();
        let nav = &self.panel_state.diff.navigation;
        let mut body = nav
            .track(Stop::Tree, col().id("diff-tree"))
            .group("diff-tree-guides")
            .track_scroll(&nav.tree)
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px(px(16.));
        let mut folders = HashSet::new();
        let folded = &self.panel_state.diff.folded;
        let dim = self.dim();
        let accent = rgb(if self.state.options.light {
            0x0075ad
        } else {
            0x009fff
        });
        let rows = keyboard::tree_rows(files, folded);
        let cursor = nav.tree_focus.index(&rows);
        let selection = self.fg().opacity(0.12);
        let guide = rows
            .get(cursor)
            .and_then(|entry| Some((entry.depth.checked_sub(1)?, entry.path.parent()?.to_owned())));
        for (index, entry) in rows.into_iter().enumerate() {
            let depth = entry.depth;
            // Reserve the outer border, 16px on both sides, row padding,
            // icon, two gaps and a 16px slot for the status marker.
            let room = nav.width(width) - 33. - 12. - 16. - 8. - 16. - 19. * depth as f32;
            let (label, _) = files::tree_label(&entry.label, px(room.max(0.)), window);
            let focused = nav.current == Some(Stop::Tree) && cursor == index;
            let selected = nav.tree_focus.selection.as_ref() == Some(&entry.path);
            let item = row()
                .cursor_pointer()
                .rounded(px(6.))
                .flex_none()
                .h(px(24.))
                .relative()
                .pl(px(6. + depth as f32 * 19.))
                .when(selected, |s| s.bg(selection))
                .children((0..depth).map(|level| {
                    let current = nav.current == Some(Stop::Tree)
                        && guide.as_ref().is_some_and(|(index, parent)| {
                            level == *index && entry.path.starts_with(parent)
                        });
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
                                .when(!current, |s| {
                                    s.group_hover("diff-tree-guides", |s| {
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
                });
            let Some(i) = entry.file else {
                let key = entry.path;
                let collapsed = folded.contains(&key);
                folders.insert(key.clone());
                body =
                    body.child(
                        item.id(("diff-folder", folders.len()))
                            .when(!selected, |s| s.hover(move |s| s.bg(accent.opacity(0.1))))
                            .pr(px(9.))
                            .gap(px(4.))
                            .child(
                                row().w(px(16.)).flex_none().justify_center().child(
                                    icon(if collapsed {
                                        "chevron-right"
                                    } else {
                                        "chevron-down"
                                    })
                                    .size(px(19.))
                                    .text_color(if selected { self.fg() } else { dim }),
                                ),
                            )
                            .child(label.flex_1().min_w_0().overflow_hidden())
                            .child(div().rounded_full().size(px(6.)).bg(rgba(0x00bbef88)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let state = &mut this.panel_state.diff;
                                state.navigation.tree_focus.select(&key);
                                if !state.folded.remove(&key) {
                                    state.folded.insert(key.clone());
                                }
                                cx.notify();
                            })),
                    );
                continue;
            };
            let file = &files[i];
            let path = entry.path.as_path();
            let key = file.path().clone();
            let changes = &self.panel_state.diff.single_column_files;
            let (marker, tint) = match changes.get(&key).unwrap_or(file).status() {
                DiffFileStatus::Added => ("A", rgb(0x00cab1)),
                DiffFileStatus::Deleted => ("D", rgb(0xfa5656)),
                DiffFileStatus::Renamed => ("R", rgb(0xc987ee)),
                _ => ("M", rgb(0x00bbef)),
            };
            let entity = entity.clone();
            body = body.child(
                item.id(("diff-nav", i))
                    .when(!selected, |s| s.hover(move |s| s.bg(accent.opacity(0.1))))
                    .text_color(tint)
                    .gap(px(4.))
                    .pr(px(6.))
                    .child(files::file_icon(path, 16., !self.state.options.light))
                    .child(label.flex_1().min_w_0().overflow_hidden())
                    .child(marker)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.panel_state
                            .diff
                            .navigation
                            .tree_focus
                            .select(Path::new(key.as_str()));
                        entity.update(cx, |s, cx| {
                            s.set_file_collapsed(&key, false, cx);
                            s.scroll_to_file(&key, cx);
                        });
                        cx.notify();
                    })),
            );
        }
        let expanded = folders.is_disjoint(folded);
        col()
            .w(px(nav.width(width)))
            .relative()
            .child(
                nav.track(Stop::Divider, div().id("diff-tree-divider"))
                    .absolute()
                    .left_0()
                    .top_0()
                    .bottom_0()
                    .w(px(2.))
                    .aria_label("Resize Changes files")
                    .when(nav.current == Some(Stop::Divider), |s| {
                        s.bg(rgba(0x346bf14d))
                    }),
            )
            .flex_none()
            .text_size(px(12.))
            .border_l_1()
            .border_color(self.surface())
            .child(
                row()
                    .pl(px(12.))
                    .pr(px(8.))
                    .gap(px(5.))
                    .h(px(if sheet { 40. } else { 28. }))
                    .when(sheet, |s| s.border_b_1().border_color(self.surface()))
                    .when(!sheet, |s| s.mb(px(12.)))
                    .child(div().font_weight(weight()).child("Files"))
                    .child(spacer())
                    .child(muted_label(files.len().to_string()))
                    .when(!folders.is_empty(), |s| {
                        s.child(
                            self.diff_button(
                                Stop::Folders,
                                if expanded {
                                    "chevrons-down-up"
                                } else {
                                    "chevrons-up-down"
                                },
                                if expanded {
                                    "Collapse all folders"
                                } else {
                                    "Expand all folders"
                                },
                                false,
                                cx,
                            )
                            .id("diff-tree-directories")
                            .size(px(24.))
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    let diff = &mut this.panel_state.diff;
                                    diff.folded.clear();
                                    if expanded {
                                        diff.navigation.tree_focus.fold(&folders);
                                        diff.folded.extend(folders.iter().cloned());
                                    }
                                    cx.notify();
                                },
                            )),
                        )
                    }),
            )
            .child(body)
    }
    pub(in crate::ui) fn open_turn_review(&mut self) {
        self.cancel_restored_diff();
        self.review_repository = None;
        self.panel = Some(Panel::Diff);
        self.follow_turn = true;
        self.pending_patch = None;
        self.shown_turn = None;
    }

    // A historical Turn selection stays pinned. The default review follows
    // the selected conversation through dispatch, completion and resync.
    fn sync_turn_review(&mut self, cx: &mut Context<Self>) {
        if !self.follow_turn {
            return;
        }
        let Some(t) = self.current() else { return };
        let turn = t.review_turn().unwrap_or_default();
        let active = t.active_turn == Some(turn);
        if self.shown_turn == Some((turn, active)) {
            return;
        }
        let available =
            t.checkpoints.iter().any(|c| c.turn == turn) || active && self.state.live_turn_diff;
        self.shown_turn = Some((turn, active));
        self.pending_patch = None;
        self.last_live_review = None;
        let source = WorkspaceAction::TurnDiff(turn, self.diff_ignore_whitespace());
        self.diff_source = Some(source.clone());
        self.panel_state.diff.resolved_base = None;
        self.prepare_diff("", cx);
        self.diff.clear();
        if available {
            self.last_live_review = Some(std::time::Instant::now());
            self.request_diff_workspace(source);
        }
    }

    pub(in crate::ui) fn poll_turn_review(&mut self, window: &Window) {
        if self.panel != Some(Panel::Diff)
            || !self.follow_turn
            || self.disconnected
            || !self.state.live_turn_diff
            || self.pending_patch.is_some()
            || self.settings.is_some()
            || !window.is_visible()
            || !window.is_window_active()
            || self.panel_state.diff.review.is_some()
        {
            return;
        }
        let Some((turn, true)) = self.shown_turn else {
            return;
        };
        if self.current().and_then(|t| t.active_turn) != Some(turn) {
            return;
        }
        let interval = match self.preference("background-activity", "Balanced") {
            "Battery saver" => 20,
            "Performance" => 3,
            _ => 5,
        };
        if self
            .last_live_review
            .is_some_and(|time| time.elapsed().as_secs() < interval)
        {
            return;
        }
        self.last_live_review = Some(std::time::Instant::now());
        let ignore_space = self.diff_ignore_whitespace();
        self.request_diff_workspace(WorkspaceAction::TurnDiff(turn, ignore_space));
    }

    pub(super) fn diff_view(
        &mut self,
        width: f32,
        sheet: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        self.sync_diff_local_preferences();
        self.sync_turn_review(cx);
        if !self.current().is_some_and(|t| {
            self.panel_state
                .diff
                .owner
                .as_ref()
                .is_some_and(|(id, cwd)| *id == t.id && *cwd == t.cwd)
        }) {
            return col().flex_1();
        }
        self.prepare_diff_navigation(width, window, cx);
        let mut view = self.render_diff(width, sheet, window, cx);
        if let Some(review) = &self.panel_state.diff.review
            && review.detached
        {
            view = view.child(
                col()
                    .flex_none()
                    .p(px(8.))
                    .gap(px(6.))
                    .child(
                        muted_label(format!(
                            "{}:{} changed · Comment on previous version",
                            review.position.path(),
                            review.position.line()
                        ))
                        .truncate(),
                    )
                    .child(self.review_entry(ReviewLayout::new(width - 16.), true, cx)),
            );
        }
        view
    }
    fn render_diff(
        &mut self,
        width: f32,
        sheet: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let state = &self.panel_state.diff;
        let Some(entity) = state.state.clone() else {
            return self.legacy_panel(Panel::Diff, cx);
        };
        if let Some(index) = self.highlight_line
            && state.resolved_search != Some(index)
        {
            let position = review_lines(&self.diff).nth(index).and_then(|(line, ctx)| {
                let (_, path, number) = ctx?;
                Some(DiffLinePosition::new(
                    path.to_owned(),
                    if line.starts_with('-') {
                        DiffSide::Original
                    } else {
                        DiffSide::Modified
                    },
                    number,
                ))
            });
            let position = position.map(|p| self.panel_state.diff.display_position(p));
            if let Some(pos) = &position {
                self.panel_state.diff.reveal_position(pos, cx);
            }
            if let Some(pos) = position
                && entity.read(cx).has_line(&pos)
            {
                entity.update(cx, |s, cx| s.scroll_to_line(pos, cx));
                self.panel_state.diff.resolved_search = Some(index);
            } else {
                return self.legacy_panel(Panel::Diff, cx);
            }
        }
        let fg = self.fg();
        let face = Theme::global(cx).mono_font_family.clone();
        let (add, remove) = if self.state.options.accessible_diff {
            (rgb(0x458eff), rgb(0xfd9e28))
        } else if self.state.options.light {
            (rgb(0x00804b), rgb(0xba2424))
        } else {
            (rgb(0x00dca7), rgb(0xff5959))
        };
        let mask_color = (!self.panel_state.diff.masks.is_empty()).then(|| broadcast::diff_ink(cx));
        let state = entity.read(cx);
        let files = state.files();
        let nav = &self.panel_state.diff.navigation;
        let all_collapsed = files.iter().all(|f| state.is_file_collapsed(f.path()));
        let header_focus = nav.header(state, all_collapsed);
        let mut content = row().items_stretch().flex_1().min_h_0();
        if files.is_empty() {
            let filter = &self.panel_state.diff.filter;
            let n = filter.tests.len();
            let message = if filter.hidden && n > 0 {
                format!("{n} test file{} hidden", if n == 1 { "" } else { "s" })
            } else if self.follow_turn && self.diff.is_empty() {
                if self.pending_patch.is_some() {
                    "Checking for changes…".into()
                } else if self.current().is_some_and(|t| t.unsent) {
                    "Changes will appear here when the first turn starts.".into()
                } else if self.current().is_some_and(|t| t.has_live_provider()) {
                    if self.state.live_turn_diff {
                        "No changes yet in this turn.".into()
                    } else {
                        "Changes will be available when this turn finishes.".into()
                    }
                } else if self.current().is_some_and(|t| {
                    t.review_turn()
                        .is_some_and(|id| t.checkpoints.iter().any(|c| c.turn == id))
                }) {
                    "No net changes in this turn.".into()
                } else {
                    "No recorded changes for this turn.".into()
                }
            } else if self.diff.trim().is_empty() {
                "No net changes in this selection.".into()
            } else {
                "No patch available for this selection.".into()
            };
            content = content.child(
                row()
                    .flex_1()
                    .flex_wrap()
                    .gap(px(8.))
                    .justify_center()
                    .text_size(px(12.))
                    .text_color(self.dim().opacity(0.7))
                    .child(message)
                    .when(filter.hidden && n > 0, |s| {
                        s.child(
                            div()
                                .id("reveal-test-files")
                                .cursor_pointer()
                                .font_weight(weight())
                                .text_color(self.fg())
                                .hover(|s| s.underline())
                                .child("Show test files")
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.hide_test_files(false, cx)),
                                ),
                        )
                    }),
            );
        } else if all_collapsed {
            let mut rows = col()
                .id("diff-collapsed")
                .track_scroll(&nav.headers)
                .flex_1()
                .min_w_0()
                .min_h_0()
                .overflow_y_scroll();
            for (i, file) in files.iter().enumerate() {
                let key = file.path().clone();
                let menu_path = key.clone();
                let menu_deleted = self
                    .panel_state
                    .diff
                    .single_column_files
                    .get(&key)
                    .unwrap_or(file)
                    .status()
                    == DiffFileStatus::Deleted;
                let entity = entity.clone();
                let edge = self.fg().opacity(0.24);
                rows = rows.child(
                    row()
                        .id(("diff-file", i))
                        .group("diff-header")
                        .cursor_pointer()
                        .h(px(Navigation::HEADER_HEIGHT))
                        .flex_none()
                        .pl(px(8.))
                        .pr(px(12.))
                        .gap(px(10.))
                        .relative()
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                                window.prevent_default();
                                cx.stop_propagation();
                                this.open_header_menu(
                                    menu_path.clone(),
                                    menu_deleted,
                                    e.position,
                                    window,
                                    cx,
                                );
                            }),
                        )
                        .child(
                            div()
                                .absolute()
                                .left_0()
                                .top_0()
                                .bottom_0()
                                .w(px(3.))
                                .group_hover("diff-header", move |s| s.bg(edge)),
                        )
                        .child(
                            self.with_hint(
                                row()
                                    .id(("expand-file", i))
                                    .size(px(20.))
                                    .mx(px(-2.))
                                    .rounded(px(5.))
                                    .justify_center()
                                    .hover({
                                        let fill = self.surface();
                                        move |s| s.bg(fill)
                                    })
                                    .child(
                                        icon("chevron-right").size(px(16.)).text_color(self.dim()),
                                    ),
                                format!("expand-diff-{key}"),
                                "Expand diff".into(),
                                true,
                                cx,
                            ),
                        )
                        .child(
                            div().flex_1().min_w_0().child(stats(
                                self.panel_state
                                    .diff
                                    .single_column_files
                                    .get(&key)
                                    .unwrap_or(file),
                                fg,
                                add,
                                remove,
                                face.clone(),
                                (self, cx),
                                (false, &header_focus),
                            )),
                        )
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.hint = None;
                            this.panel_state
                                .diff
                                .navigation
                                .focus_header(i, false, window, cx);
                            entity.update(cx, |s, cx| {
                                s.set_file_collapsed(&key, false, cx);
                                this.panel_state.diff.navigation.restore_header(s, cx);
                            });
                            window.on_next_frame(|w, _| w.refresh());
                            cx.notify();
                        })),
                );
            }
            content = content.child(rows);
        } else {
            let weak = cx.weak_entity();
            let weak_review = weak.clone();
            let weak_title = weak.clone();
            let header_state = entity.clone();
            let gutter = &self.panel_state.diff;
            let compact = !gutter.markers.is_empty();
            let masks = mask_color.into_iter().flat_map(|ink| {
                gutter
                    .masks
                    .iter()
                    .cloned()
                    .map(move |span| span.with_foreground(ink).with_background(ink))
            });
            let split = state.mode() == DiffMode::Split;
            let dim = self.dim();
            let dark = !self.state.options.light;
            let tint = move |side: DiffSide| {
                if side == DiffSide::Original {
                    remove
                } else {
                    add
                }
            };
            let change_color = |side| {
                if dark && !self.state.options.accessible_diff {
                    if side == DiffSide::Original {
                        rgba(0xff4e3717)
                    } else {
                        rgba(0x1affaa11)
                    }
                } else {
                    tint(side).opacity(if dark { 0.085 } else { 0.11 })
                }
            };
            let fills = gutter.changes.iter().filter(|_| compact).map(|range| {
                DiffDecoration::new(gutter.project_range(range, DiffSide::Modified))
                    .with_background(change_color(range.side()))
            });
            let review = gutter.review.as_ref().filter(|r| !r.detached);
            let primary = review.map(|r| r.position.clone());
            let opposite = review.and_then(|r| {
                r.opposite.clone().or_else(|| {
                    split
                        .then(|| gutter.pairs.get(&r.position).cloned())
                        .flatten()
                })
            });
            let selected = state.selected_lines().or_else(|| gutter.drag.pending());
            let mut active = review
                .map(|r| gutter.project_range(&r.range, DiffSide::Modified))
                .as_ref()
                .or(selected.as_ref())
                .map_or_else(HashSet::new, |range| gutter.highlighted(range, split));
            active.extend(primary.iter().chain(opposite.iter()).cloned());
            let selected = selected.map(|range| {
                // A stacked selection can cross sides. Its last displayed
                // row stays the same whichever way the pointer travelled.
                let end = if split {
                    excerpt::anchor(&range)
                } else {
                    gutter
                        .markers
                        .iter()
                        .rev()
                        .map(DiffGutterMarker::position)
                        .find(|pos| active.contains(*pos))
                        .cloned()
                        .unwrap_or_else(|| excerpt::anchor(&range))
                };
                (end, range)
            });
            let decorations = active.iter().map(|p| {
                DiffDecoration::new(DiffLineRange::new(
                    p.path().clone(),
                    p.side(),
                    p.line(),
                    p.line(),
                ))
                .with_background(review::color(dark))
            });
            let folds = gutter.context.as_ref().map_or_else(Vec::new, |context| {
                context
                    .folds
                    .iter()
                    .filter(|fold| {
                        gutter.filter.visible(fold.path()) && !state.is_file_collapsed(fold.path())
                    })
                    .cloned()
                    .collect::<Vec<_>>()
            });
            let disclosures = folds
                .iter()
                .enumerate()
                .map(|(i, f)| f.annotation(i))
                .collect::<Vec<_>>();
            let saved = self.saved_reviews(state, cx);
            // Only the first annotation on either side needs extra space
            // after a wrapped source line.
            let mut occupied = primary
                .iter()
                .chain(opposite.iter())
                .cloned()
                .collect::<HashSet<_>>();
            let first_card = saved
                .iter()
                .map(|s| occupied.insert(s.position.clone()))
                .collect::<Vec<_>>();
            let annotations = primary
                .iter()
                .map(|p| DiffAnnotation::line("review", p.clone()))
                .chain(
                    opposite
                        .iter()
                        .filter(|_| split)
                        .map(|p| DiffAnnotation::line("review-opposite", p.clone())),
                )
                .chain(saved.iter().enumerate().map(|(i, saved)| {
                    DiffAnnotation::line(("review-saved", i), saved.position.clone())
                }))
                .chain(disclosures);
            let viewport = if gutter.show_tree {
                width - gutter.navigation.width(width)
            } else {
                width
            };
            // T3 reserves a vertical scrollbar lane when the list overflows.
            // GPUI paints its scrollbar over the viewport. Keep it at the
            // window edge while sizing both columns from the usable area.
            let scrollbar = if gutter.scrolling && gutter.context.is_some() {
                6.
            } else {
                0.
            };
            let available = viewport - scrollbar;
            let column = if split {
                (available - 1.) / 2.
            } else {
                available
            };
            let wrap = self.diff_word_wrap();
            let mut metrics = gutter::Layout::new(
                gutter,
                state,
                self.code_line_height(),
                column,
                wrap,
                window,
                cx,
            );
            metrics.occluded =
                self.settings.is_some() || self.menu.is_some_and(|m| !matches!(m, Menu::FindHere));
            let comment_width = if primary
                .as_ref()
                .is_some_and(|p| gutter.single_column_files.contains_key(p.path()))
            {
                available
            } else {
                column
            };
            let comment_metrics = primary
                .as_ref()
                .map_or(metrics, |p| metrics.for_file(&gutter.widths, p.path()));
            let layout = ReviewLayout::new(comment_width - comment_metrics.width - 24.);
            let line_colors = [DiffSide::Modified, DiffSide::Original]
                .map(|side| self.bg().blend(change_color(side)));
            let hatching = hatching::Hatching::new(
                files,
                split && compact,
                comment_metrics,
                dark,
                line_colors,
                scrollbar,
                gutter.context.as_ref().map(|_| {
                    files.len()
                        + folds.len()
                        + files
                            .iter()
                            .filter(|f| !state.is_file_collapsed(f.path()))
                            .map(|f| f.source_lines().count())
                            .sum::<usize>()
                }),
            );
            let headers = hatching.clone();
            let notes = hatching.clone();
            let tops = review::CardOffsets::default();
            let release = gutter.drag.clone();
            let outside = release.clone();
            let movement = release.clone();
            let moving_rows = hatching.clone();
            let release_rows = hatching.clone();
            let drag_state = entity.clone();
            let height = self.code_line_height();
            let selection_state = entity.clone();
            let copy_state = entity.clone();
            let copy_tabs = gutter.tabs.clone();
            let selection = active
                .iter()
                .filter(|p| {
                    compact
                        && selected
                            .as_ref()
                            .is_some_and(|(_, range)| !split || p.side() == range.side())
                })
                .map(|p| {
                    // Keep DiffState's selection for Copy and keyboard navigation.
                    // Clear the text-run selection fill over the custom row tint.
                    DiffSpanHighlight::new(p.clone(), 0..usize::MAX)
                        .with_background(transparent_black())
                });
            let columns = gutter::Columns::new(gutter, state, metrics, wrap);
            let word_style = words::Style {
                colors: [add, remove],
                standard: dark && !self.state.options.accessible_diff,
                rounded: wrap && gutter.context.is_some(),
            };
            let words = gutter.words.highlights(&active, word_style);
            let marker = gutter::MarkerView {
                layout: metrics,
                widths: gutter.widths.clone(),
                columns,
                bg: self.bg(),
                height: self.code_line_height(),
                size: self.code_size(),
                line_colors,
                column,
                split,
                fg,
                words: gutter.words.clone(),
                word_style,
                drag: gutter.drag.clone(),
                hatching: hatching.clone(),
                entity: entity.clone(),
                active: active.clone(),
                reviewing: review.is_some(),
                selected: selected.clone(),
                hovered: gutter.hovered_line.clone(),
                dim,
                add,
                remove,
                dark,
            };
            // With wrapping enabled, the right column ends before the
            // scrollbar. GPUI normally lets source text flow underneath it.
            let right = if split && wrap { scrollbar } else { 0. };
            let continuations = marker.continuations(&gutter.changes, window, cx);
            let annotations = continuations
                .iter()
                .enumerate()
                .map(|(i, (pos, _, _))| DiffAnnotation::line(("diff-continuation", i), pos.clone()))
                .chain(annotations);
            let hovered = gutter.hovered_line.as_ref().map(|p| p.path().clone());
            let single_column_files = gutter.single_column_files.clone();
            let first_path = files[0].path().clone();
            let after_collapsed: HashSet<_> = files
                .windows(2)
                .filter(|pair| state.is_file_collapsed(pair[0].path()))
                .map(|pair| pair[1].path().clone())
                .collect();
            // Pinned headers render inside DiffState::update while scrolling.
            // Reading that same entity from the header would panic.
            let collapsed_paths = files
                .iter()
                .filter(|file| state.is_file_collapsed(file.path()))
                .map(|file| file.path().clone())
                .collect::<HashSet<_>>();
            let compact_context = gutter.context.is_some();
            let leading = folds
                .iter()
                .filter(|fold| fold.leading())
                .map(|fold| fold.path().clone())
                .collect::<HashSet<_>>();
            let hover = weak.clone();
            let previous_hover = gutter.hovered_line.clone();
            let rendering_bar = Rc::new(std::cell::Cell::new(compact_context));
            let pinned_header = rendering_bar.clone();
            // A tree jump aligns a regular file header with the top edge.
            // Omit the gap between files there, as on a sticky header.
            let top_file = state
                .top_visible_line(DiffSide::Modified)
                .or_else(|| state.top_visible_line(DiffSide::Original))
                .map(|p| p.path().clone());
            let sticky = std::cell::Cell::new(false);
            let bg = self.bg();
            content = content.child(
                col()
                    .relative()
                    .overflow_hidden()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .id("diff-viewport")
                    .capture_action(move |_: &kit::base::input::Copy, window, cx| {
                        copy_tabs.copy(&copy_state, window, cx)
                    })
                    .when(compact, |s| s.mb(px(8.)))
                    .on_mouse_move(move |event, _, cx| {
                        if event.pressed_button == Some(MouseButton::Left) {
                            movement.extend(event.position, &moving_rows, height, &drag_state, cx);
                        }
                    })
                    .capture_any_mouse_up(cx.listener(
                        move |this, event: &MouseUpEvent, window, cx| {
                            if event.button != MouseButton::Left {
                                return;
                            }
                            release.extend(
                                event.position,
                                &release_rows,
                                height,
                                &selection_state,
                                cx,
                            );
                            if let Some(initial) = release.finish() {
                                let range =
                                    selection_state.read(cx).selected_lines().unwrap_or(initial);
                                selection_state.update(cx, |s, cx| s.set_selected_lines(None, cx));
                                this.review_diff_range(&range, window, cx);
                            }
                        },
                    ))
                    .on_mouse_up_out(MouseButton::Left, move |_, _, _| {
                        outside.finish();
                    })
                    .when(cfg!(target_os = "linux") && review.is_none(), |s| {
                        s.child(source_wheel(metrics.inset))
                    })
                    .child(DiffView {
                        diff: Diff::new(&entity)
                            .flex_1()
                            .min_h_0()
                            .bg(self.bg())
                            .border_0()
                            .text_color(fg)
                            .text_size(px(self.code_size()))
                            .line_height(px(self.code_line_height()))
                            .syntax_highlight(true)
                            .span_highlights(
                                gutter
                                    .syntax
                                    .iter()
                                    .cloned()
                                    .chain(selection)
                                    .chain(words)
                                    .chain(masks),
                            )
                            .soft_wrap(wrap)
                            .change_background(!compact)
                            .decorations(fills.chain(decorations))
                            .line_number(!compact)
                            .split_ratio(
                                available * 0.5 / (viewport - metrics.inset - right).max(1.),
                            )
                            .change_indicator(DiffChangeIndicator::Bars)
                            .gutter_markers(
                                gutter
                                    .markers
                                    .iter()
                                    .chain(gutter.originals.iter().filter(|_| compact && split))
                                    .cloned(),
                            )
                            .render_gutter_marker(move |m, _, _| marker.render(m))
                            .hunk_separator(if gutter.context.is_some() {
                                DiffHunkSeparator::Simple
                            } else {
                                DiffHunkSeparator::LineInfo
                            })
                            .hover_highlight(DiffHoverHighlight::None)
                            .on_line_hover(move |_, _, cx| {
                                let _ = hover.update(cx, |_, cx| cx.notify());
                            })
                            .render_header(move |file, _, cx| {
                                let pinned = pinned_header.get();
                                let key = file.path().clone();
                                if pinned {
                                    sticky.set(true);
                                }
                                let at_top =
                                    pinned || (!sticky.get() && top_file.as_ref() == Some(&key));
                                let entity = header_state.clone();
                                let toggle = {
                                    let key = key.clone();
                                    let workspace = weak_title.clone();
                                    move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                                        if let Some(i) = entity
                                            .read(cx)
                                            .files()
                                            .iter()
                                            .position(|f| f.path() == &key)
                                        {
                                            let _ = workspace.update(cx, |this, cx| {
                                                this.hint = None;
                                                this.panel_state
                                                    .diff
                                                    .navigation
                                                    .focus_header(i, false, window, cx);
                                            });
                                        }
                                        entity.update(cx, |state, cx| {
                                            let collapsed = state.is_file_collapsed(&key);
                                            state.set_file_collapsed(&key, !collapsed, cx);
                                        });
                                    }
                                };
                                let title = weak_title
                                    .update(cx, |this, cx| {
                                        let collapsed = collapsed_paths.contains(&key);
                                        let arrow_hint = if collapsed {
                                            "Expand diff"
                                        } else {
                                            "Collapse diff"
                                        };
                                        let hover = this.surface();
                                        stats(
                                            single_column_files.get(&key).unwrap_or(file),
                                            fg,
                                            add,
                                            remove,
                                            face.clone(),
                                            (this, cx),
                                            (hovered.as_ref() == Some(&key), &header_focus),
                                        )
                                        .relative()
                                        // GPUI keeps the collapse button just outside the
                                        // custom title slot. Share the header's click action.
                                        .child(
                                            metrics.overlay(
                                                this.with_hint(
                                                    div()
                                                        .id("diff-chevron-hint")
                                                        .absolute()
                                                        .left(px(-16.))
                                                        .top(relative(0.5))
                                                        .mt(px(-10.))
                                                        .size(px(20.))
                                                        .cursor_pointer()
                                                        .rounded(px(5.))
                                                        .flex()
                                                        .items_center()
                                                        .justify_center()
                                                        .child(
                                                            icon(if collapsed {
                                                                "chevron-right"
                                                            } else {
                                                                "chevron-down"
                                                            })
                                                            .size(px(14.))
                                                            .text_color(dim),
                                                        )
                                                        .hover(move |s| s.bg(hover.opacity(0.2))),
                                                    format!("toggle-diff-{key}"),
                                                    arrow_hint.into(),
                                                    true,
                                                    cx,
                                                )
                                                .absolute()
                                                .on_click({
                                                    let toggle = toggle.clone();
                                                    move |event, window, cx| {
                                                        cx.stop_propagation();
                                                        toggle(event, window, cx);
                                                    }
                                                }),
                                                true,
                                            ),
                                        )
                                    })
                                    .unwrap_or_else(|_| div())
                                    .when(
                                        !at_top
                                            && key != first_path
                                            && !after_collapsed.contains(&key),
                                        |s| s.pt(px(8.)),
                                    )
                                    .pl(px(if compact_context { 12. } else { 9. }))
                                    .h_full();
                                // The kit reserves the first 27px for the
                                // disclosure arrow. Include that area and
                                // the gutters in the header hover target.
                                let separate = compact_context
                                    && !pinned
                                    && !leading.contains(&key)
                                    && !collapsed_paths.contains(&key)
                                    && file.status() != DiffFileStatus::Unchanged;
                                let menu_workspace = weak_title.clone();
                                let menu_path = key.clone();
                                let menu_deleted =
                                    single_column_files.get(&key).unwrap_or(file).status()
                                        == DiffFileStatus::Deleted;
                                div()
                                    .relative()
                                    .children(headers.boundary(metrics.separator() + 1.))
                                    .child(headers.header(separate, pinned))
                                    .child(
                                        div()
                                            .absolute()
                                            .group("diff-header")
                                            .left(px(-27. - metrics.inset))
                                            .right(px(-12.))
                                            .bg(bg)
                                            .top(px(-4.))
                                            .bottom(px(-4.))
                                            .pl(px(27.))
                                            .pr(px(12. + scrollbar - right))
                                            .py(px(4.))
                                            .on_mouse_down(
                                                MouseButton::Right,
                                                move |e: &MouseDownEvent, window, cx| {
                                                    window.prevent_default();
                                                    cx.stop_propagation();
                                                    let _ =
                                                        menu_workspace.update(cx, |this, cx| {
                                                            this.open_header_menu(
                                                                menu_path.clone(),
                                                                menu_deleted,
                                                                e.position,
                                                                window,
                                                                cx,
                                                            );
                                                        });
                                                },
                                            )
                                            .child(
                                                div()
                                                    .absolute()
                                                    .left_0()
                                                    .top_0()
                                                    .bottom_0()
                                                    .w(px(3.))
                                                    .group_hover("diff-header", move |s| {
                                                        s.bg(fg.opacity(0.24))
                                                    }),
                                            )
                                            .child(title),
                                    )
                                    .h(px({
                                        let mut height = if key == first_path {
                                            23.
                                        } else if at_top || after_collapsed.contains(&key) {
                                            22.
                                        } else {
                                            30.
                                        };
                                        if compact_context {
                                            height += 2.;
                                            if separate {
                                                height -= metrics.separator();
                                            }
                                        }
                                        height
                                    }))
                                    .id("diff-toggle-file")
                                    .cursor_pointer()
                                    .on_click(toggle)
                            })
                            .annotations(annotations)
                            .render_annotation(move |a, window, cx| {
                                weak_review
                                    .update(cx, |this, cx| {
                                        let inset = metrics.padding() + 1.;
                                        if let ElementId::NamedInteger(label, i) = a.id()
                                            && label.as_str() == "diff-continuation"
                                            && let Some((_, extra, fill)) =
                                                continuations.get(*i as usize)
                                        {
                                            return div()
                                                .h(px(*extra))
                                                .my(px(-inset))
                                                .mx(px(1. - inset))
                                                .bg(*fill);
                                        }
                                        let boundary = notes.boundary(inset);
                                        if let ElementId::NamedInteger(label, i) = a.id()
                                            && label.as_str() == "diff-context"
                                            && let Some(fold) = folds.get(*i as usize)
                                        {
                                            return this
                                                .context_control(fold, split, column, metrics, cx)
                                                .children(boundary);
                                        }
                                        let Some(pos) = a.position() else {
                                            return div();
                                        };
                                        let panel = &this.panel_state.diff;
                                        let metrics = metrics.for_file(&panel.widths, pos.path());
                                        let (card, background, first) =
                                            if let ElementId::NamedInteger(label, i) = a.id()
                                                && label.as_str() == "review-saved"
                                                && let Some(note) = saved.get(*i as usize)
                                            {
                                                let changed = panel.changes.iter().any(|r| {
                                                    r.path() == pos.path()
                                                        && r.side() == pos.side()
                                                        && r.start() == pos.line()
                                                });
                                                let fill = if changed {
                                                    line_colors[usize::from(
                                                        pos.side() == DiffSide::Original,
                                                    )]
                                                } else {
                                                    this.bg()
                                                };
                                                (
                                                    this.saved_comment(note, metrics, window, cx),
                                                    fill,
                                                    first_card[*i as usize],
                                                )
                                            } else {
                                                (
                                                    this.review_annotation(
                                                        a, layout, metrics, window, cx,
                                                    )
                                                    .child(notes.review_edges()),
                                                    review::color(dark),
                                                    true,
                                                )
                                            };
                                        let card = card.children(boundary).map(|s| {
                                            let margin =
                                                if split && pos.side() == DiffSide::Original {
                                                    metrics.inset
                                                } else {
                                                    scrollbar - right
                                                };
                                            s.mr(px(margin)).w_auto()
                                        });
                                        if split && let Some(other) = panel.pairs.get(pos) {
                                            if !first {
                                                return card;
                                            }
                                            panel
                                                .card_offsets
                                                .align(card, pos, other, &tops, background, inset)
                                        } else {
                                            card.children(notes.spacer(pos))
                                        }
                                    })
                                    .unwrap_or_else(|_| div())
                            })
                            .when(!compact, |s| {
                                s.on_add_annotation(move |range, window, cx| {
                                    let _ = weak.update(cx, |this, cx| {
                                        this.review_diff_range(range, window, cx)
                                    });
                                })
                            }),
                        line_height: self.code_line_height(),
                        right,
                        layout: compact_context.then_some(metrics),
                        rendering_bar,
                    })
                    .when(compact, |s| {
                        s.child(hatching.paint(
                            self.code_line_height(),
                            self.bg(),
                            cx.weak_entity(),
                            previous_hover,
                            gutter.widths.clone(),
                            gutter.visible_gutter,
                        ))
                    }),
            );
        }
        if !files.is_empty() {
            content = row().items_stretch().flex_1().min_h_0().child(
                nav.track(Stop::Headers, content.id("diff-headers"))
                    .min_w_0(),
            );
        }
        if self.panel_state.diff.show_tree && !files.is_empty() {
            content = content.child(self.diff_tree(width, sheet, &entity, window, cx));
        }
        col()
            .flex_1()
            .min_h_0()
            .child(
                self.diff_toolbar(width, &entity, add, remove, cx)
                    .when(sheet, |bar| bar.mt(px(6.)).mb(px(6.))),
            )
            .child(content)
            .children(self.diff_header_menu(&entity, cx))
    }
}
