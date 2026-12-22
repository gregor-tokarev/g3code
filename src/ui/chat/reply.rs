use super::*;

use kit::base::TextViewStyle;
use kit::base::text::{CaretAffinity, RangeHighlight, SelectionFormat, TextView, TextViewState};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

pub(super) mod table;

// The same view survives streamed edits. Keep the current mapping alive for
// the selection observer even when new links appear earlier in the answer.
#[derive(Clone, Default)]
pub(super) struct Offsets(Rc<RefCell<Arc<[usize]>>>);

impl Offsets {
    pub(super) fn original(&self, offset: usize) -> usize {
        offset - self.0.borrow().partition_point(|&at| at < offset)
    }
}

const REPLY_HIGHLIGHT: std::time::Duration = std::time::Duration::from_secs(3);

// The excerpt jumps to the full answer. Its prose, code and code labels
// share one pulse, followed by a steady highlight and a short fade.
fn reply_highlight(owner: &str, accent: Rgba, window: &mut Window, cx: &mut App) -> Hsla {
    let started = window.use_keyed_state(format!("reply-pulse-{owner}"), cx, |_, _| {
        std::time::Instant::now()
    });
    let elapsed = started.read(cx).elapsed().as_secs_f32();
    let progress = (elapsed / REPLY_HIGHLIGHT.as_secs_f32()).min(1.);
    let phase = gpui::ease_in_out(progress) * REPLY_HIGHLIGHT.as_secs_f32();
    let opacity = if !cx.reduce_motion() && phase < 0.975 {
        let pulse = phase / 0.325;
        1. - (pulse % 2. - 1.).abs()
    } else {
        ((REPLY_HIGHLIGHT.as_secs_f32() - phase) / 0.45).min(1.)
    };
    if progress < 1. {
        window.request_animation_frame();
    }
    accent.opacity(0.45 * opacity).into()
}

// Use the same measured line edges as Find. Wrapped lines and large
// replies retain the native highlight instead of measuring every glyph.
pub(super) fn reply_lines(source: &str) -> Vec<(std::ops::Range<usize>, bool)> {
    let mut lines = Vec::new();
    let mut offset = 0;
    for line in source.split_inclusive('\n') {
        let end = offset + line.trim_end().len();
        if end > offset {
            lines.push((offset..end, false));
            if lines.len() > 256 {
                return Vec::new();
            }
        }
        offset += line.len();
    }
    lines
}

struct MarkdownViewCache {
    view: Entity<TextViewState>,
    last_source: String,
    has_fence: bool,
    hit_testable: bool,
    marked: Vec<RangeHighlight>,
    offsets: Offsets,
}

// The outer Markdown view treats a code fence as one opaque object. During
// Select All, highlight the individual glyphs in each view instead of painting
// a solid selection on top of the already rendered code and toolbar.
pub(super) fn markdown_view(
    id: String,
    source: &str,
    background: Option<Hsla>,
    quote: Option<(&citation::Source, usize, &Arc<[usize]>)>,
    window: &mut Window,
    cx: &mut App,
) -> (Entity<TextViewState>, bool) {
    let hit_testable = cfg!(target_os = "linux") || quote.is_some() || broadcast::enabled(cx);
    let state = window.use_keyed_state(id, cx, |_, cx| {
        let view = cx.new(|cx| TextViewState::markdown(source, cx).hit_testable(hit_testable));
        let offsets = Offsets::default();
        if let Some((source, base, _)) = quote {
            source.observe(&view, base, offsets.clone(), cx);
        }
        MarkdownViewCache {
            view,
            last_source: source.to_owned(),
            has_fence: source.contains("```") || source.contains("~~~"),
            hit_testable,
            marked: Vec::new(),
            offsets,
        }
    });
    let (view, text_changed, hit_changed, has_fence) = {
        let cache = state.read(cx);
        if let Some((_, _, inserted)) = quote {
            let mut guard = cache.offsets.0.borrow_mut();
            if !Arc::ptr_eq(&*guard, inserted) {
                *guard = inserted.clone();
            }
        }
        (
            cache.view.clone(),
            cache.last_source.as_str() != source,
            cache.hit_testable != hit_testable,
            cache.has_fence,
        )
    };
    let has_fence = if text_changed || hit_changed {
        let new_has_fence = if text_changed {
            source.contains("```") || source.contains("~~~")
        } else {
            has_fence
        };
        view.update(cx, |view, cx| {
            if text_changed {
                view.set_text(source, cx);
            }
            if hit_changed {
                view.set_hit_testable(hit_testable, cx);
            }
        });
        state.update(cx, |cache, _| {
            if text_changed {
                cache.last_source.clear();
                cache.last_source.push_str(source);
                cache.has_fence = new_has_fence;
            }
            cache.hit_testable = hit_testable;
        });
        new_has_fence
    } else {
        has_fence
    };
    let selected = has_fence && view.read(cx).selected_source_range() == Some(0..source.len());
    let mut marks = Vec::new();
    if let Some((source, base, _)) = quote
        && let Some(span) = &source.flash
        && span.start >= base
        && let Some(rendered) = view
            .read(cx)
            .rendered_text()
            .range_for_source(span.start - base..span.end - base)
    {
        marks.push(RangeHighlight::new(rendered, rgba(0x3465ef4c)));
    }
    if selected || background.is_some() {
        let rendered = view.read(cx).rendered_text();
        let color = selected.then(|| Theme::global(cx).selection).or(background);
        if let Some(color) = color
            && !rendered.is_empty()
        {
            marks = vec![RangeHighlight::new(0..rendered.len(), color)];
        }
    }
    if state.read(cx).marked != marks {
        view.update(cx, |view, cx| {
            if marks.is_empty() {
                view.clear_range_highlights(cx);
            } else {
                let _ = view.set_range_highlights(marks.clone(), cx);
            }
        });
        state.update(cx, |cache, _| cache.marked = marks);
    }
    (view, selected)
}

#[derive(Default)]
struct TranscriptState {
    views: Vec<(usize, WeakEntity<TextViewState>)>,
    select_all: bool,
}

// Message bodies are independent TextViews. Keep a scope per rendered
// timeline so Select All cannot pull in the composer, sidebar or other chat.
#[derive(Clone, Default)]
pub(super) struct Transcript(Rc<RefCell<TranscriptState>>);

// Keep GPUI's rendered text (including inline formatting, links and code),
// replacing only the separators supplied by the renderer. In a desktop copy
// paragraphs have a blank line after them and tables paste as tabular data.
fn transcript_text(view: &TextViewState) -> String {
    use markdown::mdast::Node;
    let rendered = view.rendered_text();
    let text = rendered.as_str();
    let source = rendered.source();
    if !source.contains('\n') {
        return links::plain(text.trim_end_matches('\n'));
    }
    let Ok(Ok(root)) =
        std::panic::catch_unwind(|| markdown::to_mdast(source, &markdown::ParseOptions::gfm()))
    else {
        return links::plain(text.trim_end_matches('\n'));
    };
    let mut output = String::with_capacity(text.len());
    let mut cursor = 0;
    let mut separator = |node: &Node, from: &str, to: &str| {
        let Some(pos) = node.position() else { return };
        let Some(range) = rendered.range_for_source(pos.start.offset..pos.end.offset) else {
            return;
        };
        let end = range.end;
        if end >= cursor
            && text[end..].starts_with(from)
            && !(from == "\n" && text[end..].starts_with("\n\n"))
        {
            output.push_str(&text[cursor..end]);
            output.push_str(to);
            cursor = end + from.len();
        }
    };
    let mut nodes = vec![&root];
    while let Some(node) = nodes.pop() {
        match node {
            Node::Root(_) | Node::Blockquote(_) => {
                if let Some(children) = node.children() {
                    nodes.extend(children.iter().rev());
                }
            }
            Node::Paragraph(_) => separator(node, "\n", "\n\n"),
            Node::Table(table) => {
                for row in &table.children {
                    if let Some(cells) = row.children() {
                        for cell in cells {
                            separator(cell, " ", "\t");
                        }
                    }
                }
                separator(node, "\n\n", "\n");
            }
            _ => {}
        }
    }
    output.push_str(&text[cursor..]);
    output.truncate(output.trim_end_matches('\n').len());
    links::plain(&output)
}

impl Transcript {
    fn ptr_eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    fn is_select_all_flag(&self) -> bool {
        self.0.borrow().select_all
    }

    pub(super) fn is_select_all(&self, cx: &App) -> bool {
        let mut state = self.0.borrow_mut();
        if !state.select_all {
            return false;
        }
        let still_all = !state.views.is_empty()
            && state.views.iter().all(|(_, weak)| {
                weak.upgrade().is_none_or(|view| {
                    let view = view.read(cx);
                    view.selected_source_range() == Some(0..view.rendered_text().source().len())
                })
            });
        if !still_all {
            state.select_all = false;
        }
        state.select_all
    }

    fn register(&self, order: usize, view: &Entity<TextViewState>) {
        let weak = view.downgrade();
        let mut state = self.0.borrow_mut();
        if state.views.iter().any(|(o, w)| *o == order && *w == weak) {
            return;
        }
        state
            .views
            .retain(|(o, w)| *o != order && w.upgrade().is_some());
        let pos = state.views.partition_point(|(o, _)| *o < order);
        state.views.insert(pos, (order, weak));
    }

    pub fn contains_selection(&self, view: &Entity<TextViewState>, cx: &App) -> bool {
        let state = self.0.borrow();
        let weak = view.downgrade();
        state.views.iter().any(|(_, w)| *w == weak)
            && state.views.iter().all(|(_, weak)| {
                weak.upgrade().is_some_and(|view| {
                    let view = view.read(cx);
                    view.selected_source_range() == Some(0..view.rendered_text().source().len())
                })
            })
    }

    fn actions(
        &self,
        order: usize,
        body: Div,
        view: &Entity<TextViewState>,
        workspace: WeakEntity<Workspace>,
    ) -> Div {
        self.register(order, view);
        let transcript = self.clone();
        let focus = view.clone();
        let current = view.clone();
        let copy = workspace.clone();
        body.capture_action(move |_: &kit::base::input::SelectAll, window, cx| {
            if !focus.read(cx).focus_handle().contains_focused(window, cx) {
                return;
            }
            let _ = workspace.update(cx, |this, cx| {
                this.citations.select_transcript(transcript.clone());
                let entities: Vec<_> = {
                    let mut state = transcript.0.borrow_mut();
                    state.select_all = true;
                    state.views.retain(|(_, w)| w.upgrade().is_some());
                    state
                        .views
                        .iter()
                        .filter_map(|(_, w)| w.upgrade())
                        .collect()
                };
                for entity in entities {
                    entity.update(cx, |v, cx| v.select_all(cx));
                }
                cx.notify();
            });
            cx.stop_propagation();
        })
        .capture_action(move |_: &kit::base::input::Copy, window, cx| {
            if !current.read(cx).focus_handle().contains_focused(window, cx) {
                return;
            }
            let Some(workspace) = copy.upgrade() else {
                return;
            };
            let Some(selected) = workspace
                .read(cx)
                .citations
                .selected_transcript(&current, cx)
            else {
                return;
            };
            let text = selected
                .0
                .borrow()
                .views
                .iter()
                .filter_map(|(_, w)| w.upgrade())
                .map(|view| transcript_text(view.read(cx)))
                .filter(|text| !text.is_empty())
                .collect::<Vec<_>>()
                .join("\n\n");
            if !text.is_empty() {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                cx.stop_propagation();
            }
        })
    }
}

#[derive(gpui::IntoElement)]
pub(super) struct ChatText {
    pub order: usize,
    pub find: Option<find::FindMessage>,
    pub transcript: Transcript,
    pub source: SharedString,
    pub examples: CodeExamples,
    pub math: math::Math,
    pub weak: WeakEntity<Workspace>,
    pub font: f32,
    pub foreground: Rgba,
    pub background: Option<Rgba>,
}

// Keep the list in the selectable Markdown document. Its source positions
// track the first line of each item even as the answer wraps or scrolls.
#[derive(Default)]
struct ListLayout {
    markers: Vec<(usize, Option<bool>)>,
    prefixes: usize,
    nested: Vec<std::ops::Range<usize>>,
}

impl ListLayout {
    fn parse(source: &str) -> Self {
        use markdown::mdast::Node;
        let mut layout = Self::default();
        if !source
            .lines()
            .any(|line| line.trim_start().starts_with(['-', '*', '+', '>']))
        {
            return layout;
        }
        let Ok(Ok(root)) =
            std::panic::catch_unwind(|| markdown::to_mdast(source, &markdown::ParseOptions::gfm()))
        else {
            return layout;
        };
        let mut stack = vec![&root];
        while let Some(node) = stack.pop() {
            if let Node::List(list) = node {
                for child in &list.children {
                    let Node::ListItem(item) = child else {
                        continue;
                    };
                    layout.prefixes += usize::from(item.checked.is_none());
                    for nested in &item.children {
                        if let Node::List(_) = nested
                            && let Some(pos) = nested.position()
                        {
                            layout.nested.push(pos.start.offset..pos.end.offset);
                        }
                    }
                    if (!list.ordered || item.checked.is_some())
                        && let Some(Node::Paragraph(first)) = item.children.first()
                        && let Some(pos) = first.position.as_ref()
                    {
                        layout.markers.push((pos.start.offset, item.checked));
                    }
                }
            }
            if let Some(children) = node.children() {
                stack.extend(children);
            }
        }
        layout
    }

    // SourceAcrossStyles puts an empty parent marker before a nested list
    // when only its children are selected. Copy those rows at their own level.
    fn selected_sublist(&self, view: &TextViewState) -> Option<String> {
        let range = view.selected_source_range()?;
        if !self
            .nested
            .iter()
            .any(|list| range.start >= list.start && range.end <= list.end)
        {
            return None;
        }
        let selected = links::plain(&view.selected_text());
        let (parent, children) = selected.trim().split_once('\n')?;
        let prefix = parent.trim_end();
        if !matches!(prefix, "-" | "+" | "*")
            && !prefix
                .strip_suffix('.')
                .is_some_and(|s| s.parse::<u32>().is_ok())
        {
            return None;
        }
        let indent = &children[..children.len() - children.trim_start_matches(' ').len()];
        if indent.is_empty()
            || !children
                .lines()
                .all(|line| line.is_empty() || line.starts_with(indent))
        {
            return None;
        }
        Some(
            children
                .lines()
                .map(|line| line.strip_prefix(indent).unwrap_or(line))
                .collect::<Vec<_>>()
                .join("\n"),
        )
    }

    fn paint(
        &self,
        view: &TextViewState,
        foreground: Hsla,
        background: Rgba,
        font: f32,
        window: &mut Window,
    ) {
        let rem = window.rem_size();
        for &(offset, task) in &self.markers {
            let Some(line) = view.bounds_for_source_offset(offset, CaretAffinity::Downstream)
            else {
                continue;
            };
            let middle = line.center().y.round();
            if let Some(done) = task {
                // GPUI draws an active checkbox at 15/16 rem with a half-rem
                // gap. The conversation shows a smaller read-only control.
                let x = line.left() - (rem * 1.4375).round();
                let old = (rem * 0.9375).round();
                window.paint_quad(fill(
                    Bounds::new(point(x, middle - old / 2.), size(old, old)).dilate(px(1.)),
                    background,
                ));
                let side = px(13.);
                let y = middle - px(6.);
                let box_bounds = Bounds::new(point(x, y), size(side, side));
                let shade = if done { 0.53 } else { 0.26 };
                window.paint_quad(
                    fill(box_bounds, foreground.opacity(shade))
                        .border_widths(px(1.))
                        .border_color(
                            background
                                .blend(foreground.opacity(if done { shade } else { 0.445 }).into()),
                        )
                        .corner_radii(px(2.)),
                );
                if done {
                    let mut path = PathBuilder::stroke(px(2.));
                    path.move_to(point(x + px(2.5), y + px(6.5)));
                    path.line_to(point(x + px(5.), y + px(9.)));
                    path.line_to(point(x + px(10.5), y + px(3.)));
                    if let Ok(mark) = path.build() {
                        window.paint_path(mark, background.blend(foreground.opacity(0.25).into()));
                    }
                }
            } else {
                let em = px(font);
                window.paint_quad(fill(
                    Bounds::new(
                        point(line.left() - em * 1.25, middle - em * 0.5),
                        size(em, em),
                    ),
                    background,
                ));
                let dot = (em * 0.36).round();
                window.paint_quad(
                    fill(
                        Bounds::new(
                            point(
                                (line.left() - em * 1.16).round(),
                                middle - (dot * 0.5).floor(),
                            ),
                            size(dot, dot),
                        ),
                        foreground,
                    )
                    .corner_radii(dot * 0.5),
                );
            }
        }
    }
}

#[derive(Clone)]
pub(in crate::ui) struct ChatSelection {
    pub(super) code_blocks: broadcast::CodeBlocks,
    pub(super) workspace: WeakEntity<Workspace>,
    pub(super) inserted: Arc<[usize]>,
    pub(super) selected: bool,
    pub(super) flash: Option<Hsla>,
    pub(super) prose_offset: Pixels,
    pub(super) source_len: usize,
    pub(super) matches: Arc<[(std::ops::Range<usize>, bool)]>,
    pub(super) wraps: Option<Entity<HashMap<usize, bool>>>,
}

// Double-click can stop partway through a rendered grapheme, e.g. after the
// first character of a joined emoji. Keep Markdown-aware copies unchanged.
pub(super) fn complete_grapheme(
    view: &TextViewState,
    selected: &str,
) -> Option<(std::ops::Range<usize>, String)> {
    use unicode_segmentation::UnicodeSegmentation;
    if selected.is_empty() || selected.is_ascii() {
        return None;
    }
    let rendered = view.rendered_text();
    let text = rendered.source();
    // The hit-test range can describe the complete glyph even when GPUI
    // returns only its first character. Resolve a missing range only if
    // that character sequence occurs at a single position in this view.
    let span = view
        .selected_source_range()
        .filter(|span| {
            text.get(span.clone())
                .is_some_and(|s| s.starts_with(selected))
        })
        .map(|span| span.start..span.start + selected.len())
        .or_else(|| {
            let mut hits = text.match_indices(selected);
            let (start, _) = hits.next()?;
            hits.next()
                .is_none()
                .then_some(start..start + selected.len())
        })?;
    let mut complete = span.clone();
    for (i, grapheme) in text.grapheme_indices(true) {
        if i >= span.end {
            break;
        }
        if i + grapheme.len() > span.start {
            complete.start = complete.start.min(i);
            complete.end = complete.end.max(i + grapheme.len());
        }
    }
    (complete != span).then(|| (complete.clone(), text[complete].to_owned()))
}

fn selection_contains(view: &TextViewState, at: Point<Pixels>) -> bool {
    let Some(span) = view.selected_source_range() else {
        return false;
    };
    // The nearest caret also matches clicks in empty space beyond a word.
    // Use actual letter bounds when the selection occupies a single line.
    if let Some(first) = view.bounds_for_source_offset(span.start, CaretAffinity::Downstream)
        && let Some(last) = view.bounds_for_source_offset(span.end, CaretAffinity::Upstream)
        && first.top() == last.top()
    {
        return at.y >= first.top()
            && at.y < first.bottom()
            && at.x >= first.left().min(last.left())
            && at.x < first.left().max(last.left());
    }
    view.source_offset_for_point(at)
        .is_some_and(|hit| (span.start..=span.end).contains(&hit.offset()))
}

impl ChatSelection {
    pub(super) fn menu(
        &self,
        body: Div,
        view: &Entity<TextViewState>,
        code_followed: Option<bool>,
        window: &mut Window,
        cx: &mut App,
    ) -> Div {
        let menu_view = view.clone();
        let menu_workspace = self.workspace.clone();
        let selected = self.selected;
        let copy_view = view.clone();
        // A triple-click includes the following paragraph separator, while
        // a drag or a double-click over the very same text excludes it.
        let line = window.use_keyed_state(("line-click", view.entity_id()), cx, |_, _| false);
        let clicked = line.clone();
        body.capture_any_mouse_down(move |event, _, cx| {
            if event.button == MouseButton::Left {
                clicked.update(cx, |line, _| *line = event.click_count == 3);
            }
        })
        .capture_action(move |_: &kit::base::input::Copy, window, cx| {
            // GPUI copies the window selection, which can be shorter than
            // the range recorded by the message's Markdown view.
            if !copy_view
                .read(cx)
                .focus_handle()
                .contains_focused(window, cx)
            {
                return;
            }
            let selected = kit::base::TextSelection::selected_text(window, cx);
            let clean = links::plain(&selected);
            if *line.read(cx) && !clean.trim().is_empty() {
                let view = copy_view.read(cx);
                let rendered = view.rendered_text();
                let followed = match code_followed {
                    Some(more) => more && rendered.as_str().trim_end().ends_with(clean.trim_end()),
                    None => view
                        .selected_source_range()
                        .and_then(|span| rendered.source().get(span.end..))
                        .is_some_and(|rest| rest.starts_with("\n\n") && !rest.trim().is_empty()),
                };
                if followed {
                    cx.write_to_clipboard(ClipboardItem::new_string(format!(
                        "{}\n\n",
                        clean.trim_end_matches('\n')
                    )));
                    cx.stop_propagation();
                    return;
                }
            }
            if clean != selected {
                if !clean.trim().is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(clean.trim().to_owned()));
                }
                cx.stop_propagation();
            } else if let Some((_, text)) = complete_grapheme(copy_view.read(cx), selected.trim()) {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                cx.stop_propagation();
            }
        })
        .when(cfg!(target_os = "linux"), |s| {
            let open = move |at, keyboard: bool, window: &mut Window, cx: &mut App| {
                let text = menu_view.read(cx);
                let focus = text.focus_handle().clone();
                if keyboard && !focus.is_focused(window) {
                    return;
                }
                // A pointer menu belongs to the clicked text. A keyboard
                // menu belongs to the selection even with the mouse elsewhere.
                let inside = selected || keyboard || selection_contains(text, at);
                let copyable =
                    selected || inside && !links::plain(&text.selected_text()).trim().is_empty();
                if !inside {
                    kit::base::TextSelection::clear(window, cx);
                }
                focus.focus(window, cx);
                let _ = menu_workspace.update(cx, |this, cx| {
                    let menu =
                        menus::EditMenu::for_chat_field(at, focus, [false, copyable, false, true]);
                    this.citations.dismiss_selection();
                    this.edit_menu = Some(if keyboard { menu.keyboard() } else { menu });
                    cx.stop_propagation();
                    cx.notify();
                });
            };
            let keyboard = open.clone();
            s.on_mouse_up(MouseButton::Right, move |e, window, cx| {
                open(e.position, false, window, cx);
            })
            .on_key_down(move |e, window, cx| {
                if matches!(e.keystroke.key.as_str(), "menu" | "contextmenu") {
                    keyboard(window.mouse_position(), true, window, cx);
                }
            })
        })
    }
}

// Map a quoted passage into the decorated view. Find, math and link icons
// all insert bytes that are absent from the saved Markdown.
fn quote_offsets(examples: &mut CodeExamples, inserted: &[usize]) {
    if let Some(span) = examples.quote.as_mut().and_then(|s| s.flash.as_mut()) {
        for &at in inserted {
            if at <= span.start {
                span.start += 1;
            }
            if at < span.end {
                span.end += 1;
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct ChatTextStyleKey {
    dark: bool,
    body: [u32; 4],
    heading: u32,
    selection: [u32; 4],
    font_bits: u32,
    rem_bits: u32,
    starts_h2: bool,
    marker_pb_bits: Option<u32>,
}

fn hsla_bits(color: Hsla) -> [u32; 4] {
    [
        color.h.to_bits(),
        color.s.to_bits(),
        color.l.to_bits(),
        color.a.to_bits(),
    ]
}

fn cached_text_view_style(
    theme: &Theme,
    body: Hsla,
    heading: Rgba,
    selection: Hsla,
    font: f32,
    rem: Pixels,
    starts_h2: bool,
    marker_pb: Option<f32>,
) -> TextViewStyle {
    thread_local! {
        static CACHE: RefCell<HashMap<ChatTextStyleKey, TextViewStyle>> =
            RefCell::new(HashMap::new());
    }
    let key = ChatTextStyleKey {
        dark: theme.is_dark(),
        body: hsla_bits(body),
        heading: u32::from(heading),
        selection: hsla_bits(selection),
        font_bits: font.to_bits(),
        rem_bits: f32::from(rem).to_bits(),
        starts_h2,
        marker_pb_bits: marker_pb.map(f32::to_bits),
    };
    CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some(style) = cache.get(&key) {
            return style.clone();
        }
        if cache.len() >= 32 {
            cache.clear();
        }
        let mut marker = StyleRefinement::default().text_color(body);
        if let Some(pb) = marker_pb {
            marker = marker.pb(px(pb));
        }
        let link_color = links::color(theme);
        let style = TextViewStyle::default()
            .with_dark(theme.is_dark())
            .with_foreground(body)
            .with_link(link_color)
            .with_link_hover(link_color)
            .with_selection(selection)
            .with_muted_foreground(body)
            .with_paragraph_gap(rems(font * 0.75 / unscale_px(rem)))
            .with_heading(move |level| {
                let size = match level {
                    1 => 20.,
                    2 => 18.,
                    3 => 16.,
                    _ => 14.,
                };
                let heading = StyleRefinement::default()
                    .text_color(heading)
                    .text_size(px(size * font / 14.))
                    .line_height(relative(1.4))
                    .pb(px(font * 0.6));
                if level == 2 && !starts_h2 {
                    heading.pt(px(font * 0.8))
                } else {
                    heading
                }
            })
            .with_blockquote_style(
                StyleRefinement::default()
                    .text_color(body)
                    .border_color(body.opacity(0.35)),
            )
            .with_border(body.opacity(0.07))
            .with_table(
                StyleRefinement::default()
                    .bg(transparent_black())
                    .border_0()
                    .border_b_1()
                    .text_size(px(font)),
            )
            .with_table_head(
                StyleRefinement::default()
                    .bg(transparent_black())
                    .pt(px(1.))
                    .pb(px(1.5))
                    .text_color(body)
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .with_table_cell(
                StyleRefinement::default()
                    .text_size(px(font))
                    .line_height(relative(1.625))
                    .px(px(10.))
                    .mx(px(-10.))
                    .border_color(transparent_black()),
            )
            .with_list_style(marker)
            .with_inline_code_style(
                StyleRefinement::default()
                    .bg(rgba(0x88888833))
                    .px(px(5.))
                    .py(px(2.))
                    .rounded(px(3.))
                    .text_size(px(font * 0.85)),
            );
        cache.insert(key, style.clone());
        style
    })
}

struct ChatDerived {
    raw: SharedString,
    math_enabled: bool,
    links: links::Links,
    lists: Rc<ListLayout>,
    inserted: Arc<[usize]>,
    starts_h2: bool,
    has_code: bool,
}

impl ChatDerived {
    fn build(raw: SharedString, math: math::Math) -> Self {
        let math_enabled = math.enabled();
        let has_code = raw.contains("```")
            || raw.contains("~~~")
            || raw.contains("    ")
            || raw.contains('\t');
        let (mapped, math_inserted) = math.mapped_source(raw.clone());
        let links = links::Links::new(&mapped, math_enabled);
        let lists = Rc::new(ListLayout::parse(&links.source));
        let starts_h2 = links.source.trim_start().starts_with("## ");
        let inserted: Arc<[usize]> = links.offsets(math_inserted).into();
        Self {
            raw,
            math_enabled,
            links,
            lists,
            inserted,
            starts_h2,
            has_code,
        }
    }
}

struct ChatTextProps {
    order: usize,
    transcript: Transcript,
    source: SharedString,
    owner: String,
    quote: Option<citation::Source>,
    wrap: bool,
    math: math::Math,
    flash: bool,
    shell: Option<(WeakEntity<Workspace>, Id)>,
    weak: WeakEntity<Workspace>,
    font: f32,
    foreground: Rgba,
    background: Option<Rgba>,
}

impl ChatTextProps {
    fn from_chat_text(text: ChatText) -> Self {
        Self {
            order: text.order,
            transcript: text.transcript,
            source: text.source,
            owner: text.examples.owner,
            quote: text.examples.quote,
            wrap: text.examples.wrap,
            math: text.math,
            flash: text.examples.flash,
            shell: text.examples.shell,
            weak: text.weak,
            font: text.font,
            foreground: text.foreground,
            background: text.background,
        }
    }

    fn matches(&self, other: &ChatText) -> bool {
        self.order == other.order
            && self.transcript.ptr_eq(&other.transcript)
            && self.font.to_bits() == other.font.to_bits()
            && self.foreground == other.foreground
            && self.background == other.background
            && self.math.enabled() == other.math.enabled()
            && self.wrap == other.examples.wrap
            && self.flash == other.examples.flash
            && self.shell.as_ref().map(|(_, id)| *id)
                == other.examples.shell.as_ref().map(|(_, id)| *id)
            && match (&self.quote, &other.examples.quote) {
                (None, None) => true,
                (Some(a), Some(b)) => {
                    a.thread == b.thread && a.message == b.message && a.flash == b.flash
                }
                _ => false,
            }
            && ((self.source.as_ptr() == other.source.as_ptr()
                && self.source.len() == other.source.len())
                || self.source == other.source)
    }
}

struct ChatTextView {
    props: ChatTextProps,
    derived: ChatDerived,
    wraps: Option<Entity<HashMap<usize, bool>>>,
}

impl ChatTextView {
    fn new(text: ChatText) -> Self {
        let derived = ChatDerived::build(text.source.clone(), text.math);
        Self {
            props: ChatTextProps::from_chat_text(text),
            derived,
            wraps: None,
        }
    }

    fn matches(&self, other: &ChatText) -> bool {
        self.props.matches(other)
    }

    fn update_props(&mut self, text: ChatText) {
        let raw_changed = self.derived.math_enabled != text.math.enabled()
            || !((self.derived.raw.as_ptr() == text.source.as_ptr()
                && self.derived.raw.len() == text.source.len())
                || self.derived.raw == text.source);
        if raw_changed {
            self.derived = ChatDerived::build(text.source.clone(), text.math);
        }
        self.props = ChatTextProps::from_chat_text(text);
    }
}

impl Render for ChatTextView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let weak = self.props.weak.clone();
        // Inter's default 14px line centers one pixel lower in GPUI on
        // Linux. Only move the prose, leaving independent code cards fixed.
        let prose_offset = if cfg!(target_os = "linux")
            && self.props.font == 14.
            && window.text_style().font_family.as_str() == "Inter Variable"
        {
            px(-1.)
        } else {
            px(0.)
        };
        let mut examples = CodeExamples {
            chat: None,
            quote: self.props.quote.clone(),
            owner: self.props.owner.clone(),
            wrap: self.props.wrap,
            math: self.props.math.enabled(),
            flash: self.props.flash,
            shell: self.props.shell.clone(),
        };
        let links = &self.derived.links;
        let lists = self.derived.lists.clone();
        let source = links.source.clone();
        let starts_h2 = self.derived.starts_h2;
        let inserted = self.derived.inserted.clone();
        quote_offsets(&mut examples, &inserted);
        let flash = examples.flash.then(|| {
            let accent = weak
                .upgrade()
                .map_or(rgb(0x346bf1), |owner| owner.read(cx).settings_accent());
            reply_highlight(&examples.owner, accent, window, cx)
        });
        let (view, mut selected) = markdown_view(
            format!("chat-body-{}", examples.owner),
            &source,
            flash,
            examples.quote.as_ref().map(|s| (s, 0, &inserted)),
            window,
            cx,
        );
        if self.props.transcript.is_select_all_flag()
            && !source.is_empty()
            && view.read(cx).selected_source_range() != Some(0..source.len())
        {
            view.update(cx, |v, cx| v.select_all(cx));
            selected = source.contains("```") || source.contains("~~~");
        }
        let chat = ChatSelection {
            code_blocks: broadcast::CodeBlocks::new(cx),
            workspace: weak.clone(),
            inserted,
            selected,
            flash,
            prose_offset,
            source_len: source.trim_end().len(),
            matches: Default::default(),
            wraps: self.wraps.clone(),
        };
        let quote = examples.quote.clone();
        examples.chat = Some(chat.clone());
        let theme = Theme::global(cx);
        let span = view.read(cx).selected_source_range();
        // The desktop's selection picks up the color of the prompt bubble.
        // On light backgrounds the overlay also repaints the text in white.
        let prompt = self.props.background.is_none();
        let light_selection = span.clone().filter(|range| {
            cfg!(target_os = "linux")
                && !theme.is_dark()
                && !selected
                && !range.is_empty()
                && source
                    .get(range.clone())
                    .is_some_and(|text| !text.contains('\n'))
        });
        let selected_links = links.selected(span.as_ref());
        let globes = links.plugin(
            weak.clone(),
            view.downgrade(),
            self.props.background.map(Into::into),
            span,
        );
        let body = window.text_style().color;
        let font = self.props.font;
        let heading = self.props.foreground;
        let selection_color = if selected {
            transparent_black()
        } else if cfg!(target_os = "linux") && theme.is_dark() && prompt {
            rgba(0x0041c6cc).into()
        } else {
            theme.selection
        };
        let show_markers = !lists.markers.is_empty() && examples.quote.is_some();
        let marker_pb = (!lists.nested.is_empty()).then(|| {
            // TextView uses a single marker style for every level. Share the
            // space above and below each sublist among the marker rows.
            let gap = (lists.nested.len() as f32 * 1.5 / lists.prefixes.max(1) as f32).min(0.375);
            font * gap
        });
        let style = cached_text_view_style(
            theme,
            body,
            heading,
            selection_color,
            font,
            window.rem_size(),
            starts_h2,
            marker_pb,
        );
        let decoration = globes.clone();
        let text = TextView::new(&view)
            .style(style)
            .selection_format(SelectionFormat::SourceAcrossStyles)
            .table_actions(table::actions)
            .markdown_extensions(
                self.props.math.extensions(
                    kit::component::text::MarkdownExtensions::default()
                        .plugin(globes.clone())
                        .plugin(examples),
                ),
            )
            .markdown_block_parser(|node, context| {
                matches!(node, markdown::mdast::Node::ThematicBreak(_)).then(|| {
                    kit::component::text::MarkdownNode::new("chat-rule", ())
                        .markdown(context.node_source(node).unwrap_or("---").to_owned())
                })
            })
            .markdown_block_renderer("chat-rule", move |_, _, _| {
                div().h(px(1.)).w_full().bg(body.opacity(0.75))
            })
            .link(move |link, _| (!selected_links.contains(&link.url)).then(|| link.clone()))
            .link_tooltip(move |url, window, cx| globes.hint(url, window, cx))
            .on_link_click(move |url, event, window, cx| {
                if matches!(event, ClickEvent::Mouse(click) if click.up.button == MouseButton::Right)
                {
                    return;
                }
                let _ = weak.update(cx, |this, cx| this.open_content_url(url, window, cx));
            })
            .selectable(true);
        let workspace = self.props.weak.clone();
        // Select All belongs to the whole conversation. Let it handle
        // Copy before one message normalizes selected Markdown links.
        let body_view = self.props.transcript.actions(
            self.props.order,
            div()
                .relative()
                .top(prose_offset)
                .min_w_0()
                .child(text)
                .when_some(light_selection, |s, span| {
                    s.child(find::mark_overlay(
                        &view,
                        vec![(span, false)],
                        transparent_black().into(),
                        px(font),
                        None,
                        Some(rgb(if prompt { 0x2f63ce } else { 0x3367d1 })),
                    ))
                })
                .when_some(
                    self.props
                        .background
                        .filter(|_| flash.is_some() && !selected),
                    |s, bg| {
                        s.child(find::mark_overlay(
                            &view,
                            reply_lines(&source),
                            bg,
                            px(font),
                            None,
                            Some(find::selected_mark_color()),
                        ))
                    },
                ),
            &view,
            workspace,
        );
        let body_view = broadcast::cover(body_view, &view, chat.code_blocks.clone(), window, cx);
        let body_view = chat.menu(body_view, &view, None, window, cx);
        let body_view = decoration
            .decorate(body_view)
            .when_some(quote, |s, source| {
                source.word_actions(s, &view, chat.inserted.clone())
            });
        if !show_markers {
            return body_view.into_any_element();
        }
        let selection = view.clone();
        let copy = lists.clone();
        let list_bg = self.props.background;
        body_view
            .capture_action(move |_: &kit::base::input::Copy, window, cx| {
                let view = selection.read(cx);
                if view.focus_handle().is_focused(window)
                    && let Some(text) = copy.selected_sublist(view)
                {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                    cx.stop_propagation();
                }
            })
            .child(
                canvas(
                    |_, _, _| (),
                    move |_, _, window, cx| {
                        if let Some(bg) = list_bg {
                            lists.paint(view.read(cx), body, bg, font, window);
                        }
                    },
                )
                .absolute()
                .inset_0(),
            )
            .into_any_element()
    }
}

impl RenderOnce for ChatText {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        if let Some(mut find) = self.find {
            let weak = self.weak.clone();
            let (mapped, math_inserted) = self.math.mapped_source(find.source.clone().into());
            find.shift(&math_inserted);
            let links = links::Links::new(&mapped, self.math.enabled());
            let link_inserted = links.offsets(Vec::new());
            find.shift(&link_inserted);
            let source = links.source.clone();
            let lists = Rc::new(ListLayout::parse(&source));
            let starts_h2 = source.trim_start().starts_with("## ");
            // Remember per-block choices on the message, outside both versions
            // of the Markdown view. A query can switch between them every key.
            let mut examples = self.examples;
            // Inter's default 14px line centers one pixel lower in GPUI on
            // Linux. Only move the prose, leaving independent code cards fixed.
            let prose_offset = if cfg!(target_os = "linux")
                && self.font == 14.
                && window.text_style().font_family.as_str() == "Inter Variable"
            {
                px(-1.)
            } else {
                px(0.)
            };
            // Indented code has no fence. It still needs its toolbar when the
            // only match is in surrounding prose.
            let wraps = (self.source.contains("```")
                || self.source.contains("~~~")
                || self.source.contains("    ")
                || self.source.contains('\t')
                || !find.code.is_empty())
            .then(|| {
                window.use_keyed_state(format!("chat-wrap-{}", examples.owner), cx, |_, _| {
                    HashMap::new()
                })
            });
            quote_offsets(&mut examples, &find.inserted);
            let quote = examples.quote.clone();
            let flash = quote.as_ref().and_then(|s| s.flash.clone());
            let inserted: Arc<[usize]> = std::mem::take(&mut find.inserted).into();
            let chat = ChatSelection {
                code_blocks: broadcast::CodeBlocks::new(cx),
                workspace: weak.clone(),
                inserted: inserted.clone(),
                selected: false,
                flash: None,
                prose_offset,
                source_len: source.trim_end().len(),
                matches: std::mem::take(&mut find.code).into(),
                wraps,
            };
            examples.chat = Some(chat.clone());
            let (view, marks) = find.sync_view(&source, window, cx);
            let theme = Theme::global(cx);
            let span = view.read(cx).selected_source_range();
            let prompt = self.background.is_none();
            let selected_links = links.selected(span.as_ref());
            let globes = links.plugin(
                weak.clone(),
                view.downgrade(),
                self.background.map(Into::into),
                span,
            );
            let body_color = window.text_style().color;
            let font = self.font;
            let heading = self.foreground;
            let selection_color = if cfg!(target_os = "linux") && theme.is_dark() && prompt {
                rgba(0x0041c6cc).into()
            } else {
                theme.selection
            };
            let show_markers = !lists.markers.is_empty() && quote.is_some();
            let marker_pb = (!lists.nested.is_empty()).then(|| {
                let gap =
                    (lists.nested.len() as f32 * 1.5 / lists.prefixes.max(1) as f32).min(0.375);
                font * gap
            });
            let style = cached_text_view_style(
                theme,
                body_color,
                heading,
                selection_color,
                font,
                window.rem_size(),
                starts_h2,
                marker_pb,
            );
            let decoration = globes.clone();
            let scroll = find.timeline;
            let link_owner = weak;
            let text = TextView::new(&view)
                .style(style)
                .selection_format(SelectionFormat::SourceAcrossStyles)
                .table_actions(table::actions)
                .markdown_extensions(
                    self.math.extensions(
                        kit::component::text::MarkdownExtensions::default()
                            .plugin(globes.clone())
                            .plugin(examples),
                    ),
                )
                .markdown_block_parser(|node, context| {
                    matches!(node, markdown::mdast::Node::ThematicBreak(_)).then(|| {
                        kit::component::text::MarkdownNode::new("chat-rule", ())
                            .markdown(context.node_source(node).unwrap_or("---").to_owned())
                    })
                })
                .markdown_block_renderer("chat-rule", move |_, _, _| {
                    div().h(px(1.)).w_full().bg(body_color.opacity(0.75))
                })
                .link(move |link, _| (!selected_links.contains(&link.url)).then(|| link.clone()))
                .link_tooltip(move |url, window, cx| globes.hint(url, window, cx))
                .on_link_click(move |url, event, window, cx| {
                    if matches!(event, ClickEvent::Mouse(click) if click.up.button == MouseButton::Right)
                    {
                        return;
                    }
                    let _ = link_owner.update(cx, |this, cx| this.open_content_url(url, window, cx));
                })
                .on_reveal(move |line, window, _| find::reveal_match(&scroll, line, window))
                .selectable(true);
            let mut body = div().relative().top(prose_offset).min_w_0().child(text);
            if !marks.is_empty() && marks.len() <= 256 {
                body = body.child(find::find_mark_overlay(
                    &view,
                    marks,
                    find.background,
                    px(font),
                    flash,
                    Some(find::selected_mark_color()),
                ));
            }
            let body = broadcast::cover(body, &view, chat.code_blocks.clone(), window, cx);
            let body = chat.menu(body, &view, None, window, cx);
            let mut body = decoration.decorate(body);
            if let Some(quote) = quote {
                // Observe the search view once. Its inserted mark tags move
                // between queries, while citations refer to the original text.
                let offsets =
                    window.use_keyed_state(("find-quote", view.entity_id()), cx, |_, cx| {
                        let offsets = Offsets::default();
                        quote.observe(&view, 0, offsets.clone(), cx);
                        offsets
                    });
                *offsets.read(cx).0.borrow_mut() = inserted.clone();
                body = quote.word_actions(body, &view, inserted);
            }
            if !show_markers {
                return body.into_any_element();
            }
            let selection = view.clone();
            let copy = lists.clone();
            let list_bg = self.background;
            return body
                .capture_action(move |_: &kit::base::input::Copy, window, cx| {
                    let view = selection.read(cx);
                    if view.focus_handle().is_focused(window)
                        && let Some(text) = copy.selected_sublist(view)
                    {
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                        cx.stop_propagation();
                    }
                })
                .child(
                    canvas(
                        |_, _, _| (),
                        move |_, _, window, cx| {
                            if let Some(bg) = list_bg {
                                lists.paint(view.read(cx), body_color, bg, font, window);
                            }
                        },
                    )
                    .absolute()
                    .inset_0(),
                )
                .into_any_element();
        }
        let owner = self.examples.owner.clone();
        let mut incoming = Some(self);
        let mut created = false;
        let view_entity = window.use_keyed_state(format!("chat-text-view-{owner}"), cx, |_, _| {
            created = true;
            ChatTextView::new(incoming.take().unwrap())
        });
        let mut changed = false;
        if let Some(text) = incoming
            && !view_entity.read(cx).matches(&text)
        {
            changed = true;
            view_entity.update(cx, |view, cx| {
                view.update_props(text);
                cx.notify();
            });
        }
        // Keep per-block wrap choices outside both versions of the Markdown
        // view so Find queries preserve local wrap toggles.
        let has_code = view_entity.read(cx).derived.has_code;
        let wraps = has_code.then(|| {
            window.use_keyed_state(format!("chat-wrap-{owner}"), cx, |_, _| HashMap::new())
        });
        if view_entity.read(cx).wraps.as_ref().map(Entity::entity_id)
            != wraps.as_ref().map(Entity::entity_id)
        {
            view_entity.update(cx, |view, cx| {
                view.wraps = wraps;
                if !created && !changed {
                    cx.notify();
                }
            });
        }
        view_entity.into_any_element()
    }
}

fn excerpt(text: &str, limit: usize, ellipsis: bool) -> String {
    let mut units = 0;
    for (index, c) in text.char_indices() {
        units += c.len_utf16();
        if units > limit {
            let mut result = text[..index].to_owned();
            if ellipsis {
                result.push('…');
            }
            return result;
        }
    }
    text.to_owned()
}

impl Workspace {
    // A failed submission or rewind may bring back an earlier prompt after
    // the user has already begun writing its successor. Keep a newer reply
    // active and turn the older reference into visible quoted text.
    pub(in crate::ui) fn merge_prompts(earlier: &str, later: &str) -> String {
        if earlier.is_empty() {
            return later.to_owned();
        }
        if later.is_empty() {
            return earlier.to_owned();
        }
        let Some((reply, body)) = ReplyTo::split(later) else {
            return format!("{earlier}\n{later}");
        };
        let previous = match ReplyTo::split(earlier) {
            Some((old, text)) if old.message == reply.message => text.to_owned(),
            Some((old, text)) => format!("> {}\n\n{text}", old.text),
            None => earlier.to_owned(),
        };
        reply.with_prompt(&format!("{previous}\n{body}"))
    }

    pub(in crate::ui) fn reply_prompt(&self, id: Id, text: &str) -> String {
        self.replies
            .get(&id)
            .map_or_else(|| text.to_owned(), |reply| reply.with_prompt(text))
    }

    // Draft storage includes the selected response. Keep that reference
    // outside the textarea, so changing/cancelling it leaves the caret alone.
    pub(in crate::ui) fn load_reply(&mut self, id: Id, draft: String) -> String {
        self.replies.remove(&id);
        let Some((reply, body)) = ReplyTo::split(&draft) else {
            return draft;
        };
        if reply.thread != self.queue.thread(id).unwrap_or(id) {
            return format!("> {}\n\n{body}", reply.text);
        }
        self.replies.insert(id, reply);
        body.to_owned()
    }

    pub(in crate::ui) fn set_reply(
        &mut self,
        thread: Id,
        target: Option<Id>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let origin = self.queue.thread(thread).unwrap_or(thread);
        let thread = self.queue_owner(origin);
        let Some((messages, _, input)) = self.reply_context(thread) else {
            return;
        };
        let input = input.clone();
        if let Some(target) = target {
            if self.questions.contains_key(&origin) {
                return;
            }
            let Some(message) = messages.iter().find(|m| m.id == target) else {
                return;
            };
            let summary = citation::reply_summary(&message.text);
            let text = excerpt(&summary, 300, false);
            if text.is_empty() {
                return;
            }
            self.replies.insert(
                thread,
                ReplyTo {
                    thread: origin,
                    message: target,
                    text,
                },
            );
        } else {
            self.replies.remove(&thread);
        }
        self.reply_details = None;
        // Adding Reply from a compact preview must not reactivate a stale
        // text selection. Dismissing the banner returns focus to the draft.
        let height = self
            .side_composer_bounds(thread)
            .unwrap_or_else(|| self.composer_bounds.get())
            .size
            .height;
        let resting =
            window.viewport_size().width < px(640.) && height > px(0.) && height < px(100.);
        if target.is_none() || !resting {
            input.update(cx, |s, cx| {
                if resting {
                    let end = s.value().len();
                    s.set_selected_range(end..end, cx);
                }
                s.focus(window, cx);
            });
        }
        let text = self.reply_prompt(thread, &input.read(cx).value());
        self.draft_generation += 1;
        self.drafts
            .insert(thread, LocalDraft { text, saving: None });
        self.save_draft_for(thread);
        cx.notify();
    }

    pub(super) fn jump_to_reply(&mut self, thread: Id, message: Id, cx: &mut Context<Self>) {
        let Some((messages, scroll, _)) = self.reply_context(thread) else {
            return;
        };
        let Some(index) = messages
            .iter()
            .filter(|m| !self.state.options.hide_activity || !matches!(m.role, api::Role::Activity))
            .position(|m| m.id == message)
        else {
            return;
        };
        scroll.scroll_to_item(index + usize::from(self.selected != Some(thread)));
        self.reply_details = None;
        self.reply_highlight = Some((
            message,
            cx.spawn(async move |weak, cx| {
                cx.background_executor().timer(REPLY_HIGHLIGHT).await;
                let _ = weak.update(cx, |this, cx| {
                    this.reply_highlight = None;
                    cx.notify();
                });
            }),
        ));
        cx.notify();
    }

    pub(super) fn reply_excerpt(&self, reply: &ReplyTo, cx: &Context<Self>) -> InlineAction {
        let thread = reply.thread;
        let message = reply.message;
        let button = div()
            .id(format!("reply-excerpt-{message}"))
            .rounded(px(4.))
            .whitespace_nowrap()
            .overflow_hidden()
            .min_w_0()
            .cursor_pointer()
            .text_color(self.dim())
            .hover(|s| s.text_color(self.fg()))
            .child(excerpt(&broadcast::label(reply.text.clone(), cx), 64, true))
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.jump_to_reply(thread, message, cx);
            }));
        InlineAction {
            button,
            ring: self.inset_focus_ring(1.),
        }
    }

    fn hover_reply_details(
        &mut self,
        message: Id,
        hover: bool,
        popup: bool,
        cx: &mut Context<Self>,
    ) {
        if hover {
            self.reply_details = Some((message, popup, None));
            cx.notify();
        } else if let Some((shown, inside_popup, hide)) = &mut self.reply_details
            && *shown == message
            && *inside_popup == popup
        {
            // Let the pointer cross from the information icon to the excerpt.
            *hide = Some(cx.spawn(async move |weak, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(160))
                    .await;
                let _ = weak.update(cx, |this, cx| {
                    this.reply_details = None;
                    cx.notify();
                });
            }));
        }
    }

    fn reply_hover(&self) -> Rgba {
        if self.state.options.light {
            self.message_hover()
        } else {
            self.scheme_color("over", rgb(0x171717))
        }
    }

    fn reply_info(
        &self,
        reply: &ReplyTo,
        size: f32,
        window: &Window,
        cx: &Context<Self>,
    ) -> InlineAction {
        let message = reply.message;
        let thread = reply.thread;
        let visible = self.reply_details.as_ref().is_some_and(|v| v.0 == message);
        let hover = |popup| {
            cx.listener(move |this, hovered: &bool, _, cx| {
                this.hover_reply_details(message, *hovered, popup, cx);
            })
        };
        let button = row()
            .id(format!("reply-info-{thread}"))
            .relative()
            .size(px(size))
            .flex_none()
            .rounded(px(8.))
            .justify_center()
            .cursor_pointer()
            .aria_label("Show details: Replying to")
            .aria_expanded(visible)
            .text_color(self.dim())
            .hover(|s| s.bg(self.reply_hover()).text_color(self.fg()))
            .child(icon("info").size(px(16.)).text_color(if visible {
                self.fg()
            } else {
                self.dim()
            }))
            .on_hover(hover(false))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.reply_details = (!visible).then_some((message, false, None));
                cx.stop_propagation();
                cx.notify();
            }))
            .when(visible, |trigger| {
                let popup = div()
                    .id(format!("reply-popup-{thread}"))
                    .occlude()
                    .cursor_pointer()
                    .max_w(px(480.).min(window.viewport_size().width - px(32.)))
                    .text_center()
                    .text_size(px(12.))
                    .line_height(px(16.))
                    .text_color(self.fg())
                    .px(px(8.))
                    .py(px(4.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(if self.state.options.light {
                        self.edge()
                    } else {
                        rgb(0x2c2c2c)
                    })
                    .bg(self.surface())
                    .when(self.state.options.light, |s| s.shadow_xs())
                    .child(excerpt(&broadcast::label(reply.text.clone(), cx), 64, true))
                    .on_hover(hover(true))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.area_focus.conversation.focus(window, cx);
                        this.jump_to_reply(thread, message, cx);
                    }));
                trigger.child(
                    deferred(
                        div().absolute().left(relative(0.5)).top(px(-4.)).child(
                            anchored()
                                .anchor(Anchor::BottomCenter)
                                .snap_to_window_with_margin(px(5.))
                                .child(popup),
                        ),
                    )
                    .priority(6),
                )
            });
        InlineAction {
            button,
            ring: self.inset_focus_ring(2.),
        }
    }

    pub(in crate::ui) fn reply_bar(
        &self,
        thread: Id,
        inset: f32,
        width: f32,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let reply = self.replies.get(&thread)?;
        let compact = window.viewport_size().width < px(640.);
        let size = if compact { 28. } else { 24. };
        let content = width - 44. - 8.; // drawer insets and horizontal padding
        let hidden = content < 400.;
        let system = cx.text_system();
        let family = self.preference(
            "interface-font",
            if cfg!(target_os = "macos") {
                ".SystemUIFont"
            } else {
                "Inter Variable"
            },
        );
        let face = system.resolve_font(&font(family.to_owned()));
        let measure = |value: &str| -> f32 {
            value
                .chars()
                .map(|c| {
                    system
                        .advance(face, px(12.), c)
                        .map_or(6., |s| unscale_px(s.width))
                })
                .sum()
        };
        // Both the dismiss action and a blank button's worth of space are
        // reserved on the right, even when only one action is shown.
        let room = content - 3. * size - 12. - measure("Replying to");
        let show_info = hidden || measure(&excerpt(&reply.text, 64, true)) > room;
        Some(
            row()
                .h(px(size + 10.))
                .flex_none()
                .min_w_0()
                .mx(px(inset + 22.))
                .px(px(3.))
                .border_1()
                .border_b_0()
                .rounded_t(px(16.))
                .map(|s| self.composer_card(s))
                .gap(px(4.))
                .text_size(px(12.))
                .line_height(px(16.))
                .child(
                    row()
                        .w(px(size))
                        .flex_none()
                        .justify_center()
                        .child(icon("reply").size(px(12.)).text_color(self.dim())),
                )
                .child(
                    div()
                        .flex_none()
                        .font_weight(weight())
                        .when(self.state.options.light, |s| {
                            s.text_color(self.scheme_color("fg", rgb(0x262626)))
                        })
                        .child("Replying to"),
                )
                .when(!hidden, |s| {
                    s.child(
                        row()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .child(self.reply_excerpt(reply, cx)),
                    )
                })
                .when(show_info, |s| {
                    s.child(self.reply_info(reply, size, window, cx))
                })
                .when(hidden, |s| s.child(spacer()))
                .child(
                    row()
                        .w(px(2. * size))
                        .justify_end()
                        .flex_none()
                        .child(InlineAction {
                            button: self
                                .button_base(
                                    format!("cancel-reply-{thread}"),
                                    Act::Reply(thread, None),
                                    cx,
                                )
                                .hover(|s| s.bg(self.reply_hover()))
                                .p_0()
                                .size(px(size))
                                .aria_label("Cancel reply")
                                .child(icon("x").size(px(12.)).text_color(self.dim())),
                            ring: self.inset_focus_ring(2.),
                        }),
                ),
        )
    }
}
