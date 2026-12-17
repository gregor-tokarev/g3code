use super::*;
use kit::base::text::{CaretAffinity, RangeHighlight, TextView, TextViewState};
use regex::RegexBuilder;
use std::ops::Range;

struct MarkedMessage {
    source: String,
    view: Entity<TextViewState>,
    marks: Vec<(Range<usize>, bool)>,
}

pub(super) struct FindMessage {
    id: Id,
    source: String,
    marks: Vec<(Range<usize>, bool)>,
    active_source: Option<usize>,
    timeline: ScrollHandle,
    owner: WeakEntity<Workspace>,
    font: f32,
    foreground: Rgba,
    background: Rgba,
    folded: bool,
    pub(super) inserted: Vec<usize>,
    pub(super) code: Vec<(Range<usize>, bool)>,
}

// The quote background replaces the gold mark behind the letters. Painting
// a translucent layer over the entire word would also tint the text blue.
pub(super) fn mark_colors(active: bool, quoted: bool) -> (Rgba, Rgba) {
    let ink = rgb(if quoted { 0x201709 } else { 0x101010 });
    let background = rgb(match (active, quoted) {
        (true, true) => 0x998983,
        (true, false) => 0xeea52b,
        (false, true) => 0xa2a8b8,
        (false, false) => 0xffde8b,
    });
    (ink, background)
}

pub(super) fn selected_mark_color() -> Rgba {
    rgb(0x2f54a5)
}

// GPUI colors the entire line box. A browser's inline <mark> leaves the
// leading above and below the font clear. Restore just that leading using
// the painted carets, so proportional fonts and horizontal scrolling work.
pub(super) fn mark_overlay(
    view: &Entity<TextViewState>,
    spans: Vec<(Range<usize>, bool)>,
    background: Rgba,
    font: Pixels,
    quote: Option<Range<usize>>,
    prose_selection: Option<Rgba>,
) -> impl IntoElement {
    let view = view.clone();
    canvas(
        |_, _, _| (),
        move |_, _, window, cx| {
            let selection = view.read(cx).selected_source_range();
            for (span, active) in &spans {
                let view = view.read(cx);
                let Some(start) =
                    view.bounds_for_source_offset(span.start, CaretAffinity::Downstream)
                else {
                    continue;
                };
                let Some(end) = view.bounds_for_source_offset(span.end, CaretAffinity::Upstream)
                else {
                    continue;
                };
                // A wrapped or bidirectional range need not form a rectangle.
                if start.top() != end.top() || start.left() >= end.left() {
                    continue;
                }
                let height = start.size.height.round();
                let ink = (font * 1.1875).round();
                let leading = height - ink;
                if leading <= px(0.) || leading > font * 0.5 {
                    continue;
                }
                let top = ((leading / 2.).floor() - px(1.)).max(px(0.));
                let x = start.left().round();
                let width = end.left().round() - x;
                let y = start.top().round();
                let selected = selection
                    .as_ref()
                    .filter(|s| s.start < span.end && s.end > span.start);
                let quoted = quote
                    .as_ref()
                    .is_some_and(|q| q.start <= span.start && q.end >= span.end);
                // Repaint only complete plain runs with the same measured
                // width. Code blocks paint their own selected glyphs.
                if let Some(color) = prose_selection
                    && (selected.is_some_and(|s| s.start <= span.start && s.end >= span.end)
                        || selected.is_none() && quoted)
                    && let Some(word) = view.rendered_text().source().get(span.clone())
                    && !word.contains(['\n', '<', '>'])
                {
                    let (foreground, fill_color) = if selected.is_some() {
                        (rgb(0xffffff), color)
                    } else {
                        mark_colors(*active, true)
                    };
                    let mut style = window.text_style();
                    style.color = foreground.into();
                    let run = style.to_run(word.len());
                    let line =
                        window
                            .text_system()
                            .shape_line(word.to_owned().into(), font, &[run], None);
                    if (line.width - width).abs() <= px(1.) {
                        window.paint_quad(fill(
                            Bounds::new(point(x, y), size(width, height)),
                            fill_color,
                        ));
                        let _ = line.paint(
                            start.origin,
                            start.size.height,
                            TextAlign::Left,
                            None,
                            window,
                            cx,
                        );
                    }
                }
                if selected.is_some() {
                    continue;
                }
                for (offset, h) in [(px(0.), top), (top + ink, leading - top)] {
                    if h > px(0.) {
                        window.paint_quad(fill(
                            Bounds::new(point(x, y + offset), size(width, h)),
                            background,
                        ));
                    }
                }
            }
        },
    )
    .absolute()
    .inset_0()
}

pub(super) fn reveal_match(scroll: &ScrollHandle, line: Bounds<Pixels>, window: &mut Window) {
    let viewport = scroll.bounds();
    let room = ((viewport.size.height - line.size.height) / 2.).max(px(0.));
    // The line bounds include leading above and below the glyphs. Allow for
    // the composer inset when positioning a match against its upper edge.
    let top = viewport.top() + room.min(px(94.));
    let bottom = viewport.bottom() - room.min(px(101.));
    let delta = if line.top() < top {
        top - line.top()
    } else if line.bottom() > bottom {
        bottom - line.bottom()
    } else {
        return;
    };
    let mut offset = scroll.offset();
    offset.y += delta;
    scroll.set_offset(offset);
    window.refresh();
}

impl FindMessage {
    pub(super) fn render(
        self,
        examples: Option<chat::CodeExamples>,
        quote: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut App,
    ) -> (Entity<TextViewState>, Div) {
        let state = window.use_keyed_state(format!("find-markdown-{}", self.id), cx, |_, cx| {
            MarkedMessage {
                view: cx.new(|cx| TextViewState::markdown(&self.source, cx).hit_testable(true)),
                source: self.source.clone(),
                marks: Vec::new(),
            }
        });
        let view = state.read(cx).view.clone();
        if state.read(cx).source != self.source {
            state.update(cx, |state, cx| {
                state.source = self.source;
                state.marks.clear();
                state.view.update(cx, |view, cx| {
                    view.clear_range_highlights(cx);
                    view.set_text(&state.source, cx);
                });
            });
        }
        // Large Markdown documents parse asynchronously. Apply marks only
        // after GPUI has the matching rendered text for these source ranges.
        let current = state.read(cx);
        let text = view.read(cx).rendered_text();
        if current.marks != self.marks && text.source() == current.source {
            let mut target = None;
            let marks = self
                .marks
                .iter()
                .filter_map(|(source, active)| {
                    let range = text.range_for_source(source.clone())?;
                    if *active {
                        target = Some(range.clone());
                    }
                    Some(RangeHighlight::new(
                        range,
                        rgba(if *active { 0xffa500a8 } else { 0xffde846b }),
                    ))
                })
                .collect::<Vec<_>>();
            view.update(cx, |view, cx| {
                let _ = view.set_range_highlights(marks, cx);
            });
            // A match can be visible in the viewport but sit behind Find or
            // touch the composer. Check its painted line once layout settles.
            if let Some((span, _)) = self.marks.iter().find(|(_, active)| *active) {
                let view = view.downgrade();
                let start = span.start;
                let scroll = self.timeline.clone();
                let owner = self.owner.clone();
                let message = self.id;
                let marked = state.downgrade();
                window.on_next_frame(move |window, cx| {
                    let Some(workspace) = owner.upgrade() else {
                        return;
                    };
                    let current = workspace.read(cx);
                    if !current.finding_thread()
                        || !current
                            .find
                            .hits
                            .get(current.find.index)
                            .is_some_and(|(id, span)| {
                                *id == message && Some(span.start) == self.active_source
                            })
                    {
                        return;
                    }
                    let Some(entity) = view.upgrade() else { return };
                    let view = entity.read(cx);
                    let line = view.bounds_for_source_offset(start, CaretAffinity::Downstream);
                    if self.folded
                        && line
                            .zip(view.bounds_for_source_offset(0, CaretAffinity::Downstream))
                            .is_none_or(|(hit, first)| hit.bottom() > first.top() + px(176.))
                    {
                        workspace.update(cx, |this, cx| {
                            if this.expanded_prompts.insert(message) {
                                // Check the active line again in the expanded layout.
                                let _ = marked.update(cx, |state, _| state.marks.clear());
                                cx.notify();
                            }
                        });
                    } else if let Some(line) = line {
                        reveal_match(&scroll, line, window);
                    } else if let Some(target) = target {
                        // A block without a source caret can still ask the
                        // view to locate its line. Never scroll it both ways.
                        entity.update(cx, |view, cx| {
                            let _ = view.reveal_range(target, cx);
                        });
                    }
                });
            }
            state.update(cx, |state, _| state.marks = self.marks);
        }
        let scroll = self.timeline;
        let weak = self.owner;
        let text = TextView::new(&view)
            .selectable(true)
            .when_some(examples, |view, examples| {
                let gap = rems(self.font * 0.75 / f32::from(window.rem_size()));
                let theme = Theme::global(cx);
                let body = window.text_style().color;
                view.style(kit::base::TextViewStyle::default()
                    .with_dark(theme.is_dark())
                    .with_foreground(body)
                    .with_muted_foreground(body)
                    .with_selection(theme.selection)
                    .with_paragraph_gap(gap))
                    .markdown_extensions(kit::component::text::MarkdownExtensions::default().plugin(examples))
            })
            .list_style(StyleRefinement::default().text_color(self.foreground))
            .inline_code_style(
                StyleRefinement::default()
                    .bg(rgba(0x88888833))
                    .px(px(5.))
                    .py(px(2.))
                    .rounded(px(3.))
                    .text_size(px(self.font * 0.85)),
            )
            .on_link_click(move |url, event, window, cx| {
                if !matches!(event, ClickEvent::Mouse(click) if click.up.button == MouseButton::Right) {
                    let _ = weak.update(cx, |this, cx| this.open_content_url(url, window, cx));
                }
            })
            .on_reveal(move |line, window, _| reveal_match(&scroll, line, window));
        let mut body = div().relative().min_w_0().child(text);
        let marked = state.read(cx);
        if !marked.marks.is_empty() && marked.marks.len() <= 256 {
            body = body.child(mark_overlay(
                &view,
                marked.marks.clone(),
                self.background,
                px(self.font),
                quote,
                Some(selected_mark_color()),
            ));
        }
        (view, body)
    }
}

#[derive(Default)]
pub(super) struct ThreadFind {
    pub(super) target: Option<Id>,
    resume: Option<(Id, SharedString, usize)>,
    buttons: std::cell::OnceCell<[FocusHandle; 3]>,
    keyboard_focus: bool,
    hits: Vec<(Id, Range<usize>)>,
    index: usize,
    bodies: HashMap<Id, SearchBody>,
}

// Search the text a reader sees. Preserve the source positions needed to
// paint a hit spanning adjacent inline nodes, e.g. "the **first** reply".
struct SearchBody {
    source: String,
    shown: String,
    runs: Vec<(Range<usize>, usize)>,
    plain: Vec<Range<usize>>,
    code: Vec<Range<usize>>,
}

impl SearchBody {
    fn new(source: &str) -> Self {
        use markdown::mdast::Node;
        let mut body = Self {
            source: source.to_owned(),
            shown: String::new(),
            runs: Vec::new(),
            plain: Vec::new(),
            code: Vec::new(),
        };
        let Ok(tree) = markdown::to_mdast(source, &markdown::ParseOptions::gfm()) else {
            body.push(source, 0);
            return body;
        };
        let mut stack = vec![&tree];
        while let Some(node) = stack.pop() {
            if matches!(
                node,
                Node::Paragraph(_)
                    | Node::Heading(_)
                    | Node::TableCell(_)
                    | Node::Code(_)
                    | Node::Break(_)
            ) {
                body.shown.push('\n');
            }
            if let Some(children) = node.children() {
                stack.extend(children.iter().rev());
                continue;
            }
            let value = match node {
                Node::Text(t) => &t.value,
                Node::InlineCode(t) => &t.value,
                Node::Code(t) => &t.value,
                _ => continue,
            };
            let Some(pos) = node.position() else { continue };
            let Some(raw) = source.get(pos.start.offset..pos.end.offset) else {
                continue;
            };
            let offset = pos.start.offset;
            if matches!(node, Node::Code(_)) {
                body.code.push(offset..pos.end.offset);
            }
            if let Some(at) = raw.rfind(value.as_str()) {
                if matches!(node, Node::Text(_)) && raw == value {
                    body.plain.push(offset..offset + value.len());
                }
                body.push(value, offset + at);
            } else {
                // Escapes, indentation and entities need separate source
                // spans on either side of each substitution.
                let mut at = 0;
                for ch in value.chars() {
                    let end = raw.floor_char_boundary((at + 128).min(raw.len()));
                    if let Some(i) = raw[at..end].find(ch) {
                        at += i;
                        body.push(&raw[at..at + ch.len_utf8()], offset + at);
                        at += ch.len_utf8();
                    } else {
                        body.shown.push(ch);
                    }
                }
            }
        }
        body
    }

    fn push(&mut self, text: &str, source: usize) {
        if text.is_empty() {
            return;
        }
        let start = self.shown.len();
        self.shown.push_str(text);
        if let Some((run, pos)) = self.runs.last_mut()
            && run.end == start
            && *pos + run.len() == source
        {
            run.end = self.shown.len();
        } else {
            self.runs.push((start..self.shown.len(), source));
        }
    }

    fn source_offset(&self, byte: usize) -> Option<usize> {
        let (run, pos) = self
            .runs
            .get(self.runs.partition_point(|(r, _)| r.end <= byte))?;
        run.contains(&byte).then(|| pos + (byte - run.start))
    }
}

// GPUI range highlights keep the original foreground, which is often white.
// Inline marks also supply a contrasting text color. Decorate a display copy
// only, and only within plain Markdown leaves so links, code and punctuation
// retain their original meaning. Source offsets for scrolling follow the copy.
fn mark_text(
    source: &str,
    marks: &mut [(Range<usize>, bool)],
    body: Option<&SearchBody>,
    inserted: &mut Vec<usize>,
) -> String {
    if marks.len() > 256
        || source.len() > 65536
        || source.contains(['<', '>', '&', '\\'])
        || body.is_some_and(|body| body.source != source)
    {
        return source.to_owned();
    }
    let plain = 0..source.len();
    let runs = body.map_or(std::slice::from_ref(&plain), |b| b.plain.as_slice());
    let mut rendered = String::with_capacity(source.len() + marks.len() * 32);
    let mut pos = 0;
    for (span, active) in marks {
        let original = span.clone();
        rendered.push_str(&source[pos..original.start]);
        pos = original.start;
        span.start = rendered.len();
        let first = runs.partition_point(|r| r.end <= original.start);
        for run in runs[first..].iter().take_while(|r| r.start < original.end) {
            let start = original.start.max(run.start);
            let end = original.end.min(run.end);
            let chunk = &source[start..end];
            if chunk.is_empty() || chunk.contains(['\n', '\r']) {
                continue;
            }
            rendered.push_str(&source[pos..start]);
            let tag = rendered.len();
            rendered.push_str(if *active {
                "<mark color=\"#eea52b\">"
            } else {
                "<mark color=\"#ffde8b\">"
            });
            inserted.extend(tag..rendered.len());
            if start == original.start {
                span.start = rendered.len();
            }
            rendered.push_str(chunk);
            inserted.extend(rendered.len()..rendered.len() + "</mark>".len());
            rendered.push_str("</mark>");
            pos = end;
        }
        rendered.push_str(&source[pos..original.end]);
        pos = original.end;
        span.end = rendered.len();
        if rendered.ends_with("</mark>") {
            span.end -= "</mark>".len();
        }
    }
    rendered.push_str(&source[pos..]);
    rendered
}

fn searchable(m: &Message) -> std::borrow::Cow<'_, str> {
    if matches!(m.role, api::Role::User)
        && (m.text.contains("[[review:") || m.text.starts_with("[[reply:"))
    {
        api::readable_reviews(&m.text).into()
    } else {
        m.text.as_str().into()
    }
}

// References have separate controls in the user bubble. Their serialized
// Markdown, source previews and image names are not part of thread search.
fn linked_prompt(m: &Message) -> Option<&str> {
    if !matches!(m.role, api::Role::User)
        || !(m.text.contains("t3-citation://v1/") || m.text.contains("t3-context://v1/image/"))
    {
        return None;
    }
    let text = ReplyTo::split(&m.text).map_or(m.text.as_str(), |(_, body)| body);
    (!api::message_links(text).is_empty()).then_some(text)
}

impl Workspace {
    pub(super) fn finding_thread(&self) -> bool {
        self.menu == Some(Menu::FindHere) && self.panel != Some(Panel::Diff)
    }

    pub(super) fn suspended_find(&self, cx: &App) -> ThreadFind {
        // A child of the palette can replace the query several times.
        // Keep the original search through the entire stack of menus.
        let resume = if self.finding_thread() {
            self.selected
                .map(|id| (id, self.query.read(cx).value(), self.find.index))
        } else {
            self.find.resume.clone()
        };
        ThreadFind {
            resume,
            ..Default::default()
        }
    }

    pub(super) fn resume_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((id, query, index)) = self.find.resume.take() else {
            return;
        };
        if Some(id) != self.selected || self.panel == Some(Panel::Diff) {
            return;
        }
        self.show_menu(Menu::FindHere, window, cx);
        self.query
            .update(cx, |field, cx| field.set_value(query.clone(), window, cx));
        self.find.index = index;
        self.focus_composer(window, cx);
        // Find and the palette share an input. Restore the active hit
        // after changing the input has reset the search.
        cx.defer_in(window, move |this, _, cx| {
            if this.finding_thread()
                && this.selected == Some(id)
                && this.query.read(cx).value() == query
            {
                this.find.index = index;
                this.find_in_thread(&query, false);
                cx.notify();
            }
        });
    }

    pub(super) fn find_control_key(
        &mut self,
        key: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(buttons) = self.find.buttons.get() else {
            return false;
        };
        let active = buttons.iter().position(|b| b.is_focused(window));
        // Modified shortcuts leave a pointer-focused button unoutlined.
        // Ordinary keyboard use or tabbing onto a button reveals its ring.
        if (active.is_some() || key.key == "tab") && !self.find.keyboard_focus {
            self.find.keyboard_focus = true;
            cx.notify();
        }
        if key.key == "tab"
            && (active.is_some() || self.query.read(cx).focus_handle(cx).is_focused(window))
        {
            let first = if self.find.hits.is_empty() { 2 } else { 0 };
            if key.modifiers.shift {
                if active == Some(first) {
                    self.query.update(cx, |q, cx| {
                        q.focus(window, cx);
                        q.select_all(window, cx);
                    });
                } else {
                    window.focus_prev(cx);
                }
            } else if active.is_none() {
                buttons[first].focus(window, cx);
            } else {
                window.focus_next(cx);
            }
            return true;
        }
        if let Some(i) = active
            && matches!(key.key.as_str(), "space" | "enter")
        {
            match i {
                0 => self.select_hit(-1),
                1 => self.select_hit(1),
                _ => self.act(Act::Dismiss, window, cx),
            }
            return true;
        }
        false
    }
    pub(super) fn find_in_thread(&mut self, query: &str, reset: bool) {
        let query = query.trim();
        let mut hits = Vec::new();
        let mut first_in_view = None;
        let top = self.timeline.top_item();
        let pattern = regex::escape(query)
            .replace(['\'', '‘', '’'], "['‘’]")
            .replace(['"', '“', '”'], "[\"“”]");
        if !query.is_empty()
            && let Ok(re) = RegexBuilder::new(&pattern).case_insensitive(true).build()
        {
            for (row, m) in self
                .messages
                .iter()
                .filter(|m| {
                    !self.state.options.hide_activity || !matches!(m.role, api::Role::Activity)
                })
                .enumerate()
            {
                // Thread search covers messages and plans. A diagnostic or
                // command row can have raw output the conversation never shows.
                if m.html.is_some()
                    || m.resumed_from.is_some()
                    || !matches!(
                        m.role,
                        api::Role::User | api::Role::Assistant | api::Role::Plan
                    )
                {
                    continue;
                }
                if row >= top
                    && first_in_view.is_none()
                    && (!m.agent_origin || self.expanded_prompts.contains(&m.id))
                {
                    first_in_view = Some(hits.len());
                }
                if let Some(text) = linked_prompt(m) {
                    let mut start = 0;
                    let mut collect = |text: &str, offset: usize| {
                        hits.extend(
                            re.find_iter(text)
                                .map(|hit| (m.id, offset + hit.start()..offset + hit.end())),
                        );
                    };
                    for (span, link) in api::message_links(text) {
                        collect(&text[start..span.start], start);
                        if let MessageLink::Quote(quote) = link {
                            // The comment always fits within its serialized
                            // link, so it can use the same base as that chip.
                            collect(&quote.comment.replace('\n', " "), span.start);
                        }
                        start = span.end;
                    }
                    collect(&text[start..], start);
                    continue;
                }
                let source = searchable(m);
                if !source.contains(['*', '_', '~', '`', '[', '<', '\n', '\\', '&', '#', '>', '-'])
                    && !source.as_bytes().first().is_some_and(u8::is_ascii_digit)
                {
                    hits.extend(re.find_iter(&source).map(|found| (m.id, found.range())));
                    continue;
                }
                let body = self
                    .find
                    .bodies
                    .entry(m.id)
                    .or_insert_with(|| SearchBody::new(&source));
                if body.source != source {
                    *body = SearchBody::new(&source);
                }
                hits.extend(re.find_iter(&body.shown).filter_map(|found| {
                    let start = body.source_offset(found.start())?;
                    let end = body.source_offset(found.end() - 1)? + 1;
                    Some((m.id, start..end))
                }));
            }
        }
        self.find.index = if !hits.is_empty()
            && let Some(target) = self.find.target.take()
            && let Some(index) = hits.iter().position(|(id, _)| *id == target)
        {
            index
        } else if reset {
            first_in_view.filter(|i| *i < hits.len()).unwrap_or(0)
        } else {
            self.find.index.min(hits.len().saturating_sub(1))
        };
        self.find.hits = hits;
        self.select_hit(0);
    }
    pub(super) fn select_hit(&mut self, delta: isize) {
        let len = self.find.hits.len();
        if len == 0 {
            self.highlight = None;
            return;
        }
        self.find.index = (self.find.index as isize + delta).rem_euclid(len as isize) as usize;
        let (id, _) = self.find.hits[self.find.index];
        if let Some(index) = self
            .messages
            .iter()
            .filter(|m| !self.state.options.hide_activity || !matches!(m.role, api::Role::Activity))
            .position(|m| m.id == id)
        {
            // A side chat opened in the main view starts with its parent link.
            let index = index + usize::from(self.current().is_some_and(|t| t.side_chat));
            let entered = self.highlight != Some(id);
            self.highlight = Some(id);
            if self
                .messages
                .iter()
                .any(|m| m.id == id && matches!(m.role, api::Role::User) && m.agent_origin)
            {
                self.expanded_prompts.insert(id);
            }
            if entered && (index < self.timeline.top_item() || index > self.timeline.bottom_item())
            {
                if self.tall_prompts.contains(&id) {
                    chat::jump_to_turn(&self.timeline, index);
                } else {
                    self.timeline.scroll_to_item(index);
                }
            }
        }
    }
    pub(super) fn prompt_fragment(&self, id: Id, text: &str, offset: usize) -> StyledText {
        let label = StyledText::new(text.to_owned());
        if !self.finding_thread() {
            return label;
        }
        label.with_highlights(self.find.hits.iter().enumerate().filter_map(
            |(i, (message, span))| {
                if *message != id || span.start < offset || span.end > offset + text.len() {
                    return None;
                }
                let range = span.start - offset..span.end - offset;
                text.get(range.clone())?;
                Some((
                    range,
                    HighlightStyle {
                        color: Some(rgb(0x101010).into()),
                        background_color: Some(
                            rgb(if i == self.find.index {
                                0xeea52b
                            } else {
                                0xffde8b
                            })
                            .into(),
                        ),
                        ..Default::default()
                    },
                ))
            },
        ))
    }

    pub(super) fn highlighted_text(
        &self,
        m: &Message,
        font: f32,
        cx: &Context<Self>,
    ) -> Option<FindMessage> {
        if !self.finding_thread() || linked_prompt(m).is_some() {
            return None;
        }
        let text = searchable(m);
        let mut marks = self
            .find
            .hits
            .iter()
            .enumerate()
            .filter(|(_, (id, _))| *id == m.id)
            .filter_map(|(i, (_, span))| {
                text.get(span.clone())?;
                Some((span.clone(), i == self.find.index))
            })
            .collect::<Vec<_>>();
        let active_source = marks
            .iter()
            .find(|(_, active)| *active)
            .map(|(span, _)| span.start);
        if marks.is_empty() {
            return None;
        }
        let body = self
            .find
            .bodies
            .get(&m.id)
            .filter(|body| body.source == text);
        // Find decorates a display copy of the prose. A fenced example is a
        // separate selectable text view with its own syntax, controls and
        // scrolling, so give it just the matches in its original source.
        let mut inserted = Vec::new();
        let source = mark_text(&text, &mut marks, body, &mut inserted);
        let mut code = Vec::new();
        if let Some(body) = body.filter(|body| !body.code.is_empty()) {
            marks.retain(|(range, active)| {
                let at = range.start - inserted.partition_point(|&i| i < range.start);
                let index = body.code.partition_point(|block| block.end <= at);
                if body
                    .code
                    .get(index)
                    .is_some_and(|block| block.contains(&at))
                {
                    code.push((range.clone(), *active));
                    false
                } else {
                    true
                }
            });
        }
        Some(FindMessage {
            id: m.id,
            source,
            active_source,
            marks,
            code,
            inserted,
            timeline: self.timeline.clone(),
            owner: cx.weak_entity(),
            font,
            foreground: self.fg(),
            background: if matches!(m.role, api::Role::User) {
                self.prompt_color()
            } else {
                self.bg()
            },
            folded: self.tall_prompts.contains(&m.id) && !self.expanded_prompts.contains(&m.id),
        })
    }
    pub(super) fn find_bar(&self, window: &Window, cx: &Context<Self>) -> Stateful<Div> {
        let right = 12.
            + if self.panel.is_some() && !self.panel_sheet(window) {
                self.panel_width(window)
            } else {
                0.
            };
        let count = self.find.hits.len();
        let mut strip = row()
            .id("find-in-thread")
            .absolute()
            .top(px(64.))
            .right(px(right))
            .h(px(36.))
            .w(px(280.))
            .px(px(4.))
            .rounded_full()
            .occlude()
            .bg(self.surface())
            .border_1()
            .border_color(if self.state.options.light {
                self.edge()
            } else {
                rgb(0x323232)
            })
            .shadow_md()
            .child(
                div().min_w_0().flex_1().ml(px(1.)).child(
                    Input::new(&self.query)
                        .appearance(false)
                        .bordered(false)
                        .aria_label("Find in thread")
                        .w_full(),
                ),
            )
            .when(!self.query.read(cx).value().trim().is_empty(), |s| {
                s.child(
                    small()
                        .min_w(px(40.))
                        .mr(px(1.))
                        .text_center()
                        .text_color(if count == 0 {
                            rgb(0xff4949)
                        } else {
                            self.dim()
                        })
                        .child(format!("{}/{}", (self.find.index + 1).min(count), count)),
                )
            });
        let buttons = self
            .find
            .buttons
            .get_or_init(|| std::array::from_fn(|_| cx.focus_handle().tab_stop(true)));
        let button_size = if window.viewport_size().width < px(640.) {
            30.
        } else {
            26.
        };
        for ((glyph, delta, tip), focus) in [
            ("chevron-up", -1, "Previous match"),
            ("chevron-down", 1, "Next match"),
            ("x", 0, "Close find"),
        ]
        .into_iter()
        .zip(buttons)
        {
            let disabled = delta != 0 && count == 0;
            let focus = focus.clone();
            let keep_ring = self.find.keyboard_focus && focus.is_focused(window);
            strip = strip.child(
                row()
                    .id(glyph)
                    .size(px(button_size))
                    .flex_none()
                    .justify_center()
                    .rounded_full()
                    .when(!disabled, |s| {
                        s.track_focus(&focus)
                            .when(self.find.keyboard_focus, |s| {
                                s.focus(|s| s.shadow(self.inset_focus_ring(3.)))
                            })
                            .cursor_pointer()
                            .hover(|s| s.bg(self.over()))
                    })
                    .when(disabled, |s| s.opacity(0.56))
                    .child(icon(glyph).text_color(self.dim()))
                    .aria_label(tip)
                    .tooltip(move |w, cx| kit::component::tooltip::Tooltip::new(tip).build(w, cx))
                    .on_click(cx.listener(move |this, _, w, cx| {
                        cx.stop_propagation();
                        if delta == 0 {
                            this.act(Act::Dismiss, w, cx);
                        } else if !disabled {
                            this.select_hit(delta);
                            this.find.keyboard_focus = keep_ring;
                            focus.focus(w, cx);
                            cx.notify();
                        }
                    })),
            );
        }
        strip
    }
}
