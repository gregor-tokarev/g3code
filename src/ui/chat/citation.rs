use super::*;
use kit::{
    base::text::{CaretAffinity, TextViewState},
    component::Sizable as _,
    component::input::{InlineTokenClickEvent, InlineTokenContext},
};
use std::ops::Range;

#[derive(Default)]
pub(in crate::ui) struct Citations {
    selection: Option<SelectionBar>,
    transcript: Option<reply::Transcript>,
    editor: Option<Editor>,
    viewport: Option<Size<Pixels>>,
    pub(in crate::ui) flash: Option<(Id, Range<usize>, Task<()>)>,
}

impl Citations {
    pub(in crate::ui) fn fingerprint(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.selection.is_some().hash(&mut h);
        self.editor.is_some().hash(&mut h);
        self.flash
            .as_ref()
            .map(|(id, r, _)| (*id, r.start, r.end))
            .hash(&mut h);
        h.finish()
    }

    // Only a pencil edit anchors the popover to a visible draft token.
    // A new citation stays anchored to the source text in the reply.
    pub(in crate::ui) fn edited_token_span(&self, thread: Id) -> Option<Range<usize>> {
        self.editor
            .as_ref()
            .filter(|editor| editor.thread == thread && editor.insertion.is_none())
            .map(|editor| editor.span.clone())
    }

    // A nested code block has its own Markdown view. Use the local selection
    // while the comment editor is open, even if Find has decorated the reply.
    pub(super) fn pending_quote(&self, view: &Entity<TextViewState>) -> Option<Range<usize>> {
        let location = &self.editor.as_ref()?.insertion.as_ref()?.location;
        (location.view.entity_id() == view.entity_id()).then(|| location.span.clone())
    }

    pub(super) fn dismiss_selection(&mut self) {
        self.selection = None;
    }

    pub(super) fn select_transcript(&mut self, transcript: reply::Transcript) {
        self.selection = None;
        self.transcript = Some(transcript);
    }

    pub(super) fn selected_transcript(
        &self,
        view: &Entity<TextViewState>,
        cx: &App,
    ) -> Option<&reply::Transcript> {
        self.transcript
            .as_ref()
            .filter(|s| s.contains_selection(view, cx))
    }
}

struct Editor {
    thread: Id,
    span: Range<usize>,
    previous: String,
    quote: AssistantQuote,
    input: Entity<TextareaState>,
    save: FocusHandle,
    anchor: Bounds<Pixels>,
    insertion: Option<Insertion>,
}

struct Insertion {
    message: Id,
    source: Range<usize>,
    location: QuoteLocation,
    scroll_y: Pixels,
    before: &'static str,
    after: bool,
}

impl Editor {
    fn comment(text: &str, window: &mut Window, cx: &mut App) -> Entity<TextareaState> {
        let input =
            cx.new(|cx| TextareaState::new(window, cx).placeholder("Add an optional comment..."));
        input.update(cx, |s, cx| {
            s.set_value(text.to_owned(), window, cx);
            s.set_selected_range(text.len()..text.len(), cx);
            s.focus(window, cx);
        });
        input
    }
}

struct QuoteLocation {
    view: WeakEntity<TextViewState>,
    span: Range<usize>,
    base: usize,
}

impl QuoteLocation {
    // The original selection has already been cleared by the time a quote
    // is edited. Its Markdown offsets still follow reflow and scrolling.
    fn bounds(&self, cx: &App) -> Option<(Bounds<Pixels>, Bounds<Pixels>)> {
        let entity = self.view.upgrade()?;
        let view = entity.read(cx);
        let first = view.bounds_for_source_offset(self.span.start, CaretAffinity::Downstream)?;
        let last = view
            .bounds_for_source_offset(self.span.end, CaretAffinity::Upstream)
            .unwrap_or(first);
        let left = view
            .bounds_for_source_offset(0, CaretAffinity::Downstream)
            .map_or(first.left(), |p| p.left())
            - px(if self.base == 0 { 0. } else { 15. });
        let height = last.bottom() - first.top();
        let anchor = Bounds::new(point(left, first.top()), size(px(1.), height));
        let selection = Bounds::new(
            point(first.left().min(last.left()), first.top()),
            size((last.left() - first.left()).abs(), height),
        );
        Some((anchor, selection))
    }
}

struct SelectionBar {
    location: QuoteLocation,
    code_outline: Option<Entity<bool>>,
    thread: Id,
    message: Id,
    quote: AssistantQuote,
    source: Range<usize>,
    selection_rect: Bounds<Pixels>,
    anchor: Bounds<Pixels>,
    scroll_y: Pixels,
    focus: Option<usize>,
    viewport: Option<Size<Pixels>>,
}

#[derive(Clone)]
pub(in crate::ui) struct Source {
    pub weak: WeakEntity<Workspace>,
    pub thread: Id,
    pub message: Id,
    pub flash: Option<Range<usize>>,
    pub(super) code_outline: Option<Entity<bool>>,
}

impl Source {
    pub(super) fn observe(
        &self,
        view: &Entity<TextViewState>,
        base: usize,
        offsets: reply::Offsets,
        cx: &mut App,
    ) {
        let source = self.clone();
        let mut previous = None;
        cx.observe(view, move |entity, cx| {
            let view = entity.read(cx);
            if view.is_selecting() {
                return;
            }
            let selected = links::plain(&view.selected_text());
            let (range, selected) = match reply::complete_grapheme(view, &selected) {
                Some((range, text)) => (Some(range), text),
                None => (view.selected_source_range(), selected),
            };
            if previous
                .as_ref()
                .is_some_and(|(span, text)| *span == range && *text == selected)
            {
                return;
            }
            let trimmed = selected.trim();
            let capture = if trimmed.is_empty() {
                None
            } else {
                let rendered = view.rendered_text();
                let raw = rendered.source();
                let span = range.clone().or_else(|| {
                    let start = raw.find(trimmed)?;
                    Some(start..start + trimmed.len())
                });
                span.map(|span| (span, trimmed.to_owned()))
            };
            // GPUI clears a text selection on pointer-down outside the text.
            // Retain the captured passage until the toolbar's click or its
            // outside-pointer handler resolves that gesture.
            let Some((span, text)) = capture else {
                previous = None;
                return;
            };
            let location = QuoteLocation {
                view: entity.downgrade(),
                span,
                base,
            };
            let span = offsets.original(base + location.span.start)
                ..offsets.original(base + location.span.end);
            if source.show_selection(&entity, location, span, text, cx) {
                previous = Some((range, selected));
            }
        })
        .detach();
    }

    // Word selections use the window's rendered run, which can change
    // without a drag or a notification from the document selection.
    pub(super) fn word_actions(
        self,
        body: Div,
        view: &Entity<TextViewState>,
        inserted: std::sync::Arc<[usize]>,
    ) -> Div {
        let view = view.downgrade();
        body.capture_any_mouse_down(move |event, window, cx| {
            if event.button != MouseButton::Left || event.click_count != 2 {
                return;
            }
            let Some(entity) = view.upgrade() else { return };
            let Some(hit) = entity.read(cx).source_offset_for_point(event.position) else {
                return;
            };
            if hit.atom().is_some() {
                return;
            }
            let offset = hit.offset();
            let source = self.clone();
            let view = view.clone();
            let inserted = inserted.clone();
            window.defer(cx, move |window, cx| {
                use unicode_segmentation::UnicodeSegmentation;
                let selected = kit::base::TextSelection::selected_text(window, cx);
                let state = entity.read(cx);
                let rendered = state.rendered_text();
                let raw = rendered.source();
                let Some((start, word)) = [selected, state.selected_text()]
                    .iter()
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty() && !s.contains(char::is_whitespace))
                    .find_map(|word| {
                        raw.match_indices(word)
                            .find(|(i, _)| (*i..=*i + word.len()).contains(&offset))
                    })
                    .or_else(|| {
                        raw.unicode_word_indices()
                            .find(|(i, word)| (*i..*i + word.len()).contains(&offset))
                    })
                else {
                    return;
                };
                let (span, text) = reply::complete_grapheme(state, word)
                    .unwrap_or_else(|| (start..start + word.len(), word.to_owned()));
                let original = |pos| pos - inserted.partition_point(|&at| at < pos);
                let raw = original(span.start)..original(span.end);
                let location = QuoteLocation {
                    view,
                    span,
                    base: 0,
                };
                source.show_selection(&entity, location, raw, text, cx);
            });
        })
    }

    fn show_selection(
        &self,
        entity: &Entity<TextViewState>,
        location: QuoteLocation,
        span: Range<usize>,
        text: String,
        cx: &mut App,
    ) -> bool {
        let Some((anchor, rect)) = location.bounds(cx) else {
            return false;
        };
        let _ = self.weak.update(cx, |this, cx| {
            if span.start == 0 && this.citations.selected_transcript(entity, cx).is_some() {
                return;
            }
            let Some((messages, scroll, _)) = this.reply_context(self.thread) else {
                return;
            };
            let Some(message) = messages.iter().find(|m| m.id == self.message) else {
                return;
            };
            let quote = capture_quote(message, self.thread, span.start, text);
            this.citations.selection = Some(SelectionBar {
                location,
                code_outline: self.code_outline.clone(),
                thread: self.thread,
                message: self.message,
                quote,
                source: span,
                selection_rect: rect,
                anchor,
                scroll_y: scroll.offset().y,
                focus: None,
                viewport: None,
            });
            cx.notify();
        });
        true
    }
}

// T3 saves offsets against the visible, whitespace-normalized response.
// Retain a map to the Markdown bytes GPUI needs for selection and navigation.
#[derive(Default)]
struct Passage {
    text: String,
    source: Vec<usize>,
}

impl Passage {
    fn new(markdown: &str) -> Self {
        use markdown::mdast::Node;
        let mut passage = Self::default();
        let Ok(tree) = markdown::to_mdast(markdown, &markdown::ParseOptions::gfm()) else {
            passage.push(markdown, 0);
            return passage;
        };
        let mut nodes = vec![&tree];
        while let Some(node) = nodes.pop() {
            let Some(pos) = node.position() else { continue };
            let start = pos.start.offset;
            let raw = &markdown[start..pos.end.offset];
            if matches!(
                node,
                Node::Paragraph(_)
                    | Node::Heading(_)
                    | Node::Break(_)
                    | Node::TableCell(_)
                    | Node::Code(_)
                    | Node::Math(_)
            ) {
                passage.separator(start);
            }
            if let Some(children) = node.children() {
                nodes.extend(children.iter().rev());
                continue;
            }
            let value = match node {
                Node::Text(text) => text.value.as_str(),
                Node::InlineCode(code) => code.value.as_str(),
                Node::InlineMath(math) => math.value.as_str(),
                Node::Math(math) => math.value.as_str(),
                Node::Code(code) => {
                    if let Some(caption) = code::caption(code) {
                        passage.push(&caption, start);
                        passage.separator(start);
                    }
                    let value = code.value.as_str();
                    let body = raw.find('\n').map_or(0, |n| n + 1);
                    let offset = raw[body..]
                        .find(value)
                        .map(|n| n + body)
                        .or_else(|| raw.find(value))
                        .unwrap_or(0);
                    passage.push(value, start + offset);
                    // The code element includes the line break immediately
                    // before the closing fence, even on the last block.
                    if raw
                        .get(offset + value.len()..)
                        .is_some_and(|rest| rest.starts_with('\n'))
                    {
                        passage.separator(start + offset + value.len());
                    }
                    continue;
                }
                _ => continue,
            };
            passage.push(value, start + raw.find(value).unwrap_or(0));
        }
        passage
    }

    fn separator(&mut self, start: usize) {
        if !self.text.is_empty() && !self.text.ends_with(' ') {
            self.text.push(' ');
            self.source.push(start);
        }
    }

    fn push(&mut self, value: &str, start: usize) {
        for (i, c) in value.char_indices() {
            if c.is_whitespace() {
                self.separator(start + i);
            } else {
                self.text.push(c);
                self.source.extend(start + i..start + i + c.len_utf8());
            }
        }
    }

    fn target(&self, quote: &AssistantQuote) -> Option<Range<usize>> {
        let needle = quote.text.split_whitespace().collect::<Vec<_>>().join(" ");
        let mut unique = None;
        let mut contextual = None;
        let mut count = 0;
        for (start, _) in self.text.match_indices(&needle) {
            let end = start + needle.len();
            count += 1;
            let span = *self.source.get(start)?..self.source.get(end.checked_sub(1)?)? + 1;
            unique = Some(span.clone());
            if self.text[..start].ends_with(&quote.prefix)
                && self.text[end..].starts_with(&quote.suffix)
            {
                if contextual.is_some() {
                    return None;
                }
                contextual = Some(span);
            }
        }
        contextual.or(if count == 1 { unique } else { None })
    }
}

// Replies refer to the same visible words as a quote, including filenames
// shown above fenced code. Keep the existing limit on preview parsing.
pub(super) fn reply_summary(markdown: &str) -> String {
    let source: String = markdown.chars().take(1500).collect();
    let mut text = Passage::new(&source).text;
    text.truncate(text.trim_end().len());
    text
}

fn capture_quote(message: &Message, thread: Id, offset: usize, text: String) -> AssistantQuote {
    let shown = Passage::new(&message.text);
    let needle = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let index = shown
        .text
        .match_indices(&needle)
        .min_by_key(|(pos, _)| shown.source[*pos].abs_diff(offset))
        .map_or_else(
            || shown.text.floor_char_boundary(offset.min(shown.text.len())),
            |(pos, _)| pos,
        );
    let end = shown
        .text
        .ceil_char_boundary((index + needle.len()).min(shown.text.len()));
    let start = shown.text[..index].encode_utf16().count();
    let truncate = |s: &str| {
        let mut length = 0;
        s.chars()
            .take_while(|c| {
                length += c.len_utf16();
                length <= 32
            })
            .collect::<String>()
    };
    let prefix = truncate(&shown.text[..index].chars().rev().collect::<String>())
        .chars()
        .rev()
        .collect::<String>();
    AssistantQuote {
        source: format!("t3-citation://v1/local/{thread}/{}", message.id),
        prefix,
        suffix: truncate(&shown.text[end..]),
        start,
        end: start + needle.encode_utf16().count(),
        text,
        comment: String::new(),
    }
}

#[derive(Clone, Copy)]
enum SelectionAction {
    Cite,
    Side,
}

impl Workspace {
    pub(super) fn quote_highlight(&self, message: Id) -> Option<Range<usize>> {
        if let Some(inserted) = self
            .citations
            .editor
            .as_ref()
            .and_then(|e| e.insertion.as_ref())
            && inserted.message == message
        {
            return Some(inserted.source.clone());
        }
        self.citations
            .flash
            .as_ref()
            .filter(|f| f.0 == message)
            .map(|f| f.1.clone())
    }

    pub(in crate::ui) fn editing_quote(&self, thread: Id) -> bool {
        self.citations
            .editor
            .as_ref()
            .is_some_and(|editor| editor.thread == thread)
    }

    fn selection_actions(&self, menu: &SelectionBar) -> Vec<SelectionAction> {
        let mut actions = vec![SelectionAction::Cite];
        if self.selected == Some(menu.thread) && self.side_chat_unavailable().is_none() {
            actions.push(SelectionAction::Side);
        }
        actions
    }

    pub(in crate::ui) fn selection_toolbar(
        &mut self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        // Keep the native text selection, but dismiss its transient actions
        // if the user leaves the window or changes its geometry.
        let viewport = window.viewport_size();
        let menu = self.citations.selection.as_mut()?;
        if !window.is_window_active() || *menu.viewport.get_or_insert(viewport) != viewport {
            self.citations.dismiss_selection();
            return None;
        }
        let menu = self.citations.selection.as_ref()?;
        let (_, scroll, _) = self.reply_context(menu.thread)?;
        let viewport = scroll.bounds();
        let mut anchor = menu.anchor;
        anchor.origin.y += scroll.offset().y - menu.scroll_y;
        if let Some((original, _)) = menu.location.bounds(cx) {
            anchor = original;
        }
        if anchor.top() > viewport.bottom()
            || anchor.bottom() < viewport.top()
            || menu.location.view.upgrade().is_none()
        {
            return None;
        }
        let long = menu.quote.text.encode_utf16().count() > 8_000;
        let mut toolbar = row()
            .id("selection-toolbar")
            .keep_text_selection("selection-actions")
            .aria_label("Selection actions")
            .absolute()
            .occlude()
            .flex_wrap()
            .gap(px(2.))
            .p(px(4.))
            .rounded(px(8.))
            .bg(if self.state.options.light {
                self.bg()
            } else {
                self.scheme_color("popover", rgb(0x111111))
            })
            .border_1()
            .border_color(
                self.dim()
                    .opacity(if self.state.options.light { 0.20 } else { 0.13 }),
            )
            .shadow_lg()
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.citations.selection = None;
                cx.notify();
            }));
        let max = (viewport.size.width - px(16.)).max(px(0.));
        let compact = window.viewport_size().width < px(640.);
        let button_height = if compact { 32. } else { 28. };
        let mut height = px(button_height + 10.);
        let mut used = px(0.);
        let mut width = px(0.);
        for (index, action) in self.selection_actions(menu).into_iter().enumerate() {
            let (symbol, label, w) = match action {
                SelectionAction::Cite if long => (
                    "quote",
                    "Shorten selection",
                    if compact { 182. } else { 164. },
                ),
                SelectionAction::Cite => ("quote", "Cite", if compact { 70. } else { 64. }),
                SelectionAction::Side => (
                    "messages-square",
                    "Ask in side chat",
                    if compact { 161. } else { 143. },
                ),
            };
            let disabled = long;
            if used > px(0.) && used + px(w + 10.) > max {
                used = px(0.);
                width = max;
                height += px(button_height + 2.);
            }
            used += px(w + 2.);
            width = width.max(used + px(8.)).min(max);
            toolbar = toolbar.child(
                row()
                    .id(("quote-action", index))
                    .aria_label(if label == "Cite" {
                        "Cite selection in composer"
                    } else {
                        label
                    })
                    .h(px(button_height))
                    .w(px(w))
                    .gap(px(6.))
                    .justify_center()
                    .rounded(px(6.))
                    .text_size(px(if compact { 16. } else { 14. }))
                    .font_weight(weight())
                    .relative()
                    .when(menu.focus == Some(index), |s| {
                        s.child(
                            div()
                                .absolute()
                                .inset(px(2.))
                                .rounded(px(6.))
                                .border_2()
                                .border_color(rgb(0x346bf1)),
                        )
                    })
                    .when(disabled, |s| s.opacity(0.5))
                    .when(!disabled, |s| {
                        s.cursor_pointer()
                            .hover(|s| s.bg(self.over()))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.take_selection(action, window, cx)
                            }))
                    })
                    .child(
                        icon(symbol)
                            .size(px(if compact { 16. } else { 14. }))
                            .text_color(self.dim()),
                    )
                    .child(label),
            );
        }
        let x = anchor
            .left()
            .min(viewport.right() - px(8.) - width)
            .max(viewport.left() + px(8.));
        // GPUI reports full line boxes. The browser selection rect excludes
        // the extra leading on both sides of the text.
        let above = anchor.top() - height - px(if menu.location.base == 0 { 4. } else { 6. });
        let below = anchor.bottom() + px(4.);
        let top = viewport.top() + px(8.);
        let y = if above >= top {
            above
        } else if below + height < viewport.bottom() - px(8.) {
            below
        } else {
            top
        };
        let toolbar = toolbar.left(x).top(y).w(width);
        // A wrapped toolbar can reach the Find bar. Keep the selection
        // actions above it for both painting and pointer events.
        Some(if self.finding_thread() {
            deferred(toolbar).into_any_element()
        } else {
            toolbar.into_any_element()
        })
    }

    fn take_selection(
        &mut self,
        action: SelectionAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(menu) = self.citations.selection.as_ref() else {
            return;
        };
        if menu.quote.text.encode_utf16().count() > 8_000 {
            return;
        }
        let menu = self.citations.selection.take().unwrap();
        let view = menu.location.view.clone();
        let marker = menu.quote.marker();
        match action {
            SelectionAction::Cite => {
                let owner = self.queue_owner(menu.thread);
                let Some((_, _, input)) = self.reply_context(owner) else {
                    return;
                };
                if self.disconnected || self.questions.contains_key(&menu.thread) {
                    self.toast = Some(
                        "The composer is not ready. Resolve the pending input or connection first."
                            .into(),
                    );
                    self.citations.selection = Some(menu);
                    cx.notify();
                    return;
                }
                let text = input.read(cx).value();
                let cursor = input.read(cx).selected_range().start.min(text.len());
                let cursor = text.floor_char_boundary(cursor);
                let left = &text[..cursor];
                let line = left
                    .rsplit('\n')
                    .next()
                    .unwrap_or_default()
                    .trim_matches([' ', '\t', '>', '\r']);
                let fence = line.len() >= 3
                    && (line.bytes().all(|b| b == b'\x60') || line.bytes().all(|b| b == b'~'));
                let before = if fence {
                    "\n"
                } else if cursor == 0 || left.ends_with(char::is_whitespace) {
                    ""
                } else {
                    " "
                };
                let has_space = text[cursor..].starts_with(' ');
                let start = cursor + before.len();
                self.write_quote(
                    owner,
                    cursor..cursor + usize::from(has_space),
                    format!("{before}{marker} "),
                    window,
                    cx,
                );
                self.citations.editor = Some(Editor {
                    thread: owner,
                    span: start..start + marker.len(),
                    previous: marker,
                    quote: menu.quote,
                    input: Editor::comment("", window, cx),
                    save: cx.focus_handle().tab_stop(true),
                    anchor: menu.selection_rect,
                    insertion: Some(Insertion {
                        message: menu.message,
                        source: menu.source,
                        location: menu.location,
                        scroll_y: menu.scroll_y,
                        before,
                        after: !has_space,
                    }),
                });
            }
            SelectionAction::Side => {
                self.new_side_chat_with_quote(menu.thread, format!("{marker} "));
            }
        }
        let _ = view.update(cx, |view, cx| view.clear_selection(cx));
        cx.notify();
    }

    fn write_quote(
        &mut self,
        thread: Id,
        span: Range<usize>,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((_, _, input)) = self.reply_context(thread) else {
            return;
        };
        let input = input.clone();
        input.update(cx, |state, cx| {
            state.set_selected_range(span, cx);
            state.replace(text, window, cx);
            let _ = state.set_tokens(self.draft_content(state.value().to_string()), cx);
            state.focus(window, cx);
        });
        let text = self.reply_prompt(thread, &input.read(cx).value());
        self.draft_generation += 1;
        self.drafts
            .insert(thread, LocalDraft { text, saving: None });
        self.save_draft_for(thread);
        cx.notify();
    }

    pub(in crate::ui) fn quote_token(
        token: &InlineTokenContext,
        editing: Option<&Range<usize>>,
        cx: &App,
    ) -> Option<Div> {
        if !token.token().id().starts_with("citation:") {
            return None;
        }
        let color = rgb(if Theme::global(cx).is_dark() {
            0x51a2ff
        } else {
            0x1447e6
        });
        let editing = editing == Some(&token.range());
        let chip = row()
            .id(("citation", token.range().start))
            .relative()
            .gap(px(4.))
            .pr(px(3.))
            .mt(px(-2.))
            .h(px(17.))
            .max_w(token.available_width().min(px(360.)))
            .cursor_pointer()
            .text_color(color)
            .hover(|s| s.underline())
            .child(icon("quote").size(px(13.)).text_color(color))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .child(token.token().label().clone()),
            )
            .child(icon("pencil").size(px(13.)).text_color(color))
            .when(token.is_selected() && !editing, |s| {
                s.rounded(px(4.)).underline().bg(rgba(0x003cce38))
            })
            .when(editing, |s| {
                s.child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(px(4.))
                        .border_2()
                        .border_color(rgb(0x346bf1)),
                )
            });
        Some(
            row()
                .h(token.line_height())
                .max_w(token.available_width())
                .child(chip),
        )
    }

    pub(in crate::ui) fn open_quote_token(
        &mut self,
        thread: Id,
        token: &InlineTokenClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !token.token().id().starts_with("citation:") {
            return false;
        }
        let Some((_, quote)) = api::assistant_quotes(token.token().text()).next() else {
            return false;
        };
        let bounds = token.bounds();
        let edit = match token.click() {
            ClickEvent::Mouse(click) => click.up.position.x >= bounds.right() - px(17.),
            _ => true,
        };
        if edit {
            let input = Editor::comment(&quote.comment, window, cx);
            self.citations.editor = Some(Editor {
                thread,
                span: token.range(),
                previous: token.token().text().to_string(),
                quote,
                input,
                save: cx.focus_handle().tab_stop(true),
                anchor: bounds,
                insertion: None,
            });
        } else {
            // Clicking an inline token selects it in the textarea. Following
            // its source should leave subsequent typing at the draft's end.
            if let Some((_, _, input)) = self.reply_context(thread) {
                input.clone().update(cx, |state, cx| {
                    let end = state.value().len();
                    state.set_selected_range(end..end, cx);
                });
            }
            self.follow_quote(&quote, cx);
        }
        cx.notify();
        true
    }

    pub(super) fn quote_card(
        &self,
        quote: AssistantQuote,
        message: Id,
        offset: usize,
        cx: &Context<Self>,
    ) -> Div {
        let flat = quote.text.split_whitespace().collect::<Vec<_>>().join(" ");
        let mut preview = String::new();
        if !quote.prefix.is_empty() {
            preview.push('…');
            preview.push_str(&quote.prefix);
        }
        let start = preview.len();
        preview.push_str(&flat);
        let end = preview.len();
        if !quote.suffix.is_empty() {
            preview.push_str(&quote.suffix);
            preview.push('…');
        }
        let partial = start != 0 || end != preview.len();
        let label = StyledText::new(preview).when(partial, |s| {
            s.with_highlights([(
                start..end,
                HighlightStyle {
                    color: Some(self.fg().into()),
                    background_color: Some(self.fg().opacity(0.12).into()),
                    ..Default::default()
                },
            )])
        });
        let dark = !self.state.options.light;
        let comment = (!quote.comment.is_empty())
            .then(|| self.prompt_fragment(message, &quote.comment, offset));
        let card = div()
            .id(format!("quote-{message}-{offset}"))
            .aria_label(format!("Go to quoted response: {}", quote.label()))
            .cursor_pointer()
            .tab_stop(true)
            .w_full()
            .rounded(px(8.))
            .px(px(10.))
            .py(px(6.))
            .bg(rgba(if dark { 0x00000059 } else { 0x0000001a }))
            .hover(move |s| s.bg(rgba(if dark { 0x0000007f } else { 0x00000024 })))
            .text_color(self.dim())
            .text_size(px(14.))
            .line_height(px(20.))
            .child(
                div()
                    .line_clamp(2)
                    .max_h(px(40.))
                    .overflow_hidden()
                    .child(label),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.follow_quote(&quote, cx);
            }));
        col()
            .min_w_0()
            .w_full()
            .gap(px(6.))
            .child(card)
            .children(comment)
    }

    pub(super) fn follow_quote(&mut self, quote: &AssistantQuote, cx: &mut Context<Self>) {
        if let Some((origin, message)) = quote.target()
            && let Some((messages, scroll, _)) = self.reply_context(origin)
            && let Some(index) = messages
                .iter()
                .filter(|m| {
                    !self.state.options.hide_activity || !matches!(m.role, api::Role::Activity)
                })
                .position(|m| m.id == message)
            && let Some(m) = messages.iter().find(|m| m.id == message)
        {
            if let Some(span) = Passage::new(&m.text)
                .target(quote)
                .filter(|span| span.end <= m.text.len() && span.start < span.end)
            {
                scroll.scroll_to_item(index + usize::from(self.selected != Some(origin)));
                self.citations.flash = Some((
                    message,
                    span,
                    cx.spawn(async move |weak, cx| {
                        cx.background_executor()
                            .timer(std::time::Duration::from_millis(1800))
                            .await;
                        let _ = weak.update(cx, |this, cx| {
                            this.citations.flash = None;
                            cx.notify();
                        });
                    }),
                ));
            } else {
                self.jump_to_reply(origin, message, cx);
            }
        } else {
            self.toast = Some("This quote is from another conversation.".into());
        }
        cx.notify();
    }

    pub(in crate::ui) fn finish_quote(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.citations.editor.is_none() || self.close_quote_editor(true, window, cx)
    }

    fn close_quote_editor(
        &mut self,
        save: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(mut editor) = self.citations.editor.take() else {
            return false;
        };
        let Some((_, _, input)) = self.reply_context(editor.thread) else {
            return false;
        };
        let input = input.clone();
        let text = input.read(cx).value();
        let span = editor.span;
        if text.get(span.clone()) != Some(editor.previous.as_str()) {
            self.toast = Some("The draft changed while you were editing this quote.".into());
            cx.notify();
            return false;
        }
        // Consume a trailing spacer at the very end of the draft. Between
        // words, keep the caret beside the quote, before the next space.
        let mut caret = span.end + usize::from(&text[span.end..] == " ");
        if save {
            let comment = editor.input.read(cx).value().trim().to_owned();
            if comment.encode_utf16().count() > 8000 {
                editor.span = span;
                self.citations.editor = Some(editor);
                self.toast = Some("Shorten the comment to 8,000 characters.".into());
                cx.notify();
                return false;
            }
            if editor.quote.comment != comment {
                editor.quote.comment = comment;
                let marker = editor.quote.marker();
                caret = caret - span.len() + marker.len();
                self.write_quote(editor.thread, span, marker, window, cx);
            }
        } else if let Some(inserted) = editor.insertion {
            // Escape removes only the new token and the whitespace that
            // inserting it created. Preserve an existing space at the caret.
            let before = text[..span.start].ends_with(inserted.before);
            let after = text[span.end..].starts_with(' ');
            caret = span.start - if before { inserted.before.len() } else { 0 };
            self.write_quote(
                editor.thread,
                caret..span.end + usize::from(inserted.after && after),
                String::new(),
                window,
                cx,
            );
            if !inserted.after && after && inserted.before == " " && before {
                caret += 1;
            }
        }
        input.update(cx, |s, cx| s.set_selected_range(caret..caret, cx));
        if !self.focus_side(editor.thread, window, cx) {
            self.focus_composer(window, cx);
        }
        cx.notify();
        save
    }

    pub(in crate::ui) fn quote_editor(
        &mut self,
        window: &mut Window,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let viewport = window.viewport_size();
        // GPUI exposes the previous paint's bounds. Re-anchor once the
        // composer and response have actually reflowed in the new window.
        if (self.citations.editor.is_some() || self.citations.selection.is_some())
            && self.citations.viewport.replace(viewport) != Some(viewport)
        {
            let weak = cx.weak_entity();
            window.on_next_frame(move |_, cx| {
                let _ = weak.update(cx, |_, cx| cx.notify());
            });
        }
        let editor = self.citations.editor.as_ref()?;
        let compact = viewport.width < px(640.);
        let width = px(320.).min(viewport.width - px(32.));
        let mut anchor = editor.anchor;
        let (_, scroll, composer) = self.reply_context(editor.thread)?;
        if let Some(insertion) = &editor.insertion {
            if let Some((_, rect)) = insertion.location.bounds(cx) {
                anchor = rect;
            } else {
                anchor.origin.y += scroll.offset().y - insertion.scroll_y;
            }
        } else if let Some(rect) = composer.read(cx).range_to_bounds(&editor.span)
            && rect.size.width > px(0.)
        {
            anchor = rect;
        }
        let line = if compact { 24. } else { 20. };
        let rows = editor.input.read(cx).display_map().wrap_row_count();
        let editor_height = (rows as f32 * line + 4.).clamp(56., 164.);
        let overflow = (editor_height - 152.).max(0.) / 2.;
        let end = anchor.right();
        // Prefer end alignment to the pencil. Flip when the start side
        // has more room, then shift the popover inside the viewport.
        let start = if editor.insertion.is_some() {
            anchor.left()
        } else {
            end - px(16.)
        };
        let left = if end - width < px(5.) && (start + end) * 0.5 < viewport.width * 0.5 {
            start
        } else {
            end - width
        }
        .clamp(px(5.), viewport.width - width - px(5.));
        let action = |label: &'static str, save: bool| {
            row()
                .id(label)
                .aria_label(label)
                .cursor_pointer()
                .justify_center()
                .h(px(if compact { 28. } else { 24. }))
                .px(px(if save { 8. } else { 7. }))
                .rounded(px(8.))
                .text_size(px(if compact { 14. } else { 12. }))
                .font_weight(weight())
                .when(save, |s| {
                    s.track_focus(&editor.save)
                        .bg(self.scheme_color("accent", rgb(0x346bf1)))
                        .text_color(rgb(0xffffff))
                        .when(editor.save.is_focused(window), |s| {
                            s.relative().child(
                                div()
                                    .absolute()
                                    .inset(px(1.))
                                    .rounded(px(7.))
                                    .border_1()
                                    .border_color(self.bg()),
                            )
                        })
                })
                .when(!save, |s| {
                    s.bg(if self.state.options.light {
                        self.surface()
                    } else {
                        self.over()
                    })
                    .border_1()
                    .border_color(self.dim().opacity(0.25))
                })
                .hover(|s| s.opacity(0.85))
                .child(label)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.close_quote_editor(save, window, cx);
                }))
        };
        Some(
            col()
                .id("quote-editor")
                .absolute()
                .occlude()
                .left(left)
                .w(width)
                .p(px(8.))
                .gap(px(8.))
                .map(|s| {
                    let below =
                        editor.insertion.is_some() && anchor.bottom() + px(130.) <= viewport.height;
                    if below || anchor.top() < px(125.) {
                        let gap = if anchor.size.height < px(20.) { 1. } else { 0. };
                        s.top((anchor.bottom() + px(gap)).max(px(5.)))
                    } else {
                        s.bottom((viewport.height - anchor.top() + px(1.)).max(px(5.)))
                    }
                })
                .rounded(px(8.))
                .bg(self.scheme_color(
                    "popover",
                    if self.state.options.light {
                        rgb(0xffffff)
                    } else {
                        rgb(0x101010)
                    },
                ))
                .border_1()
                .border_color(self.dim().opacity(0.25))
                .shadow_lg()
                .on_mouse_down_out(cx.listener(|this, _, window, cx| {
                    if this.edit_menu.is_none() {
                        this.close_quote_editor(true, window, cx);
                    }
                }))
                .child(
                    col()
                        .min_h(px(64.))
                        .max_h(px(160.))
                        .overflow_hidden()
                        .py(px(4.))
                        .w_full()
                        .child(
                            Self::chat_textarea(&editor.input, false, cx)
                                .aria_label("Comment on selected text")
                                .with_size(kit::component::Size::Small)
                                .h(px(editor_height))
                                .my(px(-overflow))
                                .w_full()
                                .appearance(false)
                                .bordered(false)
                                .line_height(px(line))
                                .text_size(px(if compact { 16. } else { 14. })),
                        ),
                )
                .child(
                    row()
                        .justify_end()
                        .pr(px(4.))
                        .gap(px(8.))
                        .child(action("Cancel", false))
                        .child(action("Save", true)),
                ),
        )
    }

    pub(in crate::ui) fn chat_edit_menu(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<menus::EditMenu> {
        let (input, attachments) = if let Some(editor) = &self.citations.editor {
            (&editor.input, false)
        } else if let Some(Panel::Side(id)) = self.panel
            && let Some((_, _, input)) = self.reply_context(id)
            && input.read(cx).focus_handle(cx).is_focused(window)
        {
            (input, true)
        } else {
            (self.queue_input(), true)
        };
        input
            .read(cx)
            .focus_handle(cx)
            .is_focused(window)
            .then(|| Self::textarea_menu(input, attachments, window.mouse_position(), window, cx))
    }

    pub(in crate::ui) fn citation_key(
        &mut self,
        key: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some(editor) = &self.citations.editor {
            if key.key == "tab"
                && !key.modifiers.control
                && !key.modifiers.platform
                && !key.modifiers.alt
            {
                let on_save = editor.save.is_focused(window);
                if on_save && key.modifiers.shift {
                    editor.input.read(cx).focus_handle(cx).focus(window, cx);
                } else if on_save {
                    let main = self
                        .current()
                        .is_some_and(|t| self.queue_owner(t.id) == editor.thread);
                    if self.finish_quote(window, cx) && main {
                        let attach = &self.area_focus.navigation["paperclip"];
                        if attach.is_rendered(window) {
                            attach.focus(window, cx);
                        }
                    }
                } else if !key.modifiers.shift {
                    editor.save.focus(window, cx);
                } else {
                    return false;
                }
                cx.notify();
                return true;
            }
            if self.bound_command(&shortcuts::chord(key), window, cx) == Some("composer.stash")
                && self
                    .current()
                    .is_some_and(|t| t.section != Section::Archived)
            {
                if self.finish_quote(window, cx) {
                    self.stash_drawer.held = Some(key.clone());
                    self.stash(window, cx);
                }
                return true;
            }
            if key.key == "escape"
                || key.key == "enter" && !key.modifiers.shift && !key.modifiers.alt
            {
                let thread = editor.thread;
                if self.close_quote_editor(key.key == "enter", window, cx)
                    && (key.modifiers.control || key.modifiers.platform)
                {
                    if let Some(id) = self.queue.thread(thread) {
                        self.save_queue_edit(id, false, window, cx);
                    } else if self.selected == Some(thread) {
                        self.act(Act::Send(false), window, cx);
                    } else if self.panel == Some(Panel::Side(thread)) {
                        self.send_side(window, cx);
                    }
                }
                return true;
            }
            return false;
        }
        let Some(menu) = &self.citations.selection else {
            return false;
        };
        if menu.location.view.upgrade().is_none() || self.reply_context(menu.thread).is_none() {
            self.citations.selection = None;
            return false;
        }
        let actions = self.selection_actions(menu);
        let focus = menu.focus;
        match key.key.as_str() {
            "escape" => {
                // Escape from a toolbar button returns to the composer. In
                // the message itself it only dismisses the floating actions.
                let menu = self.citations.selection.take().unwrap();
                if focus.is_some() {
                    let _ = menu
                        .location
                        .view
                        .update(cx, |view, cx| view.clear_selection(cx));
                    let owner = self.queue_owner(menu.thread);
                    if let Some((_, _, input)) = self.reply_context(owner) {
                        input.update(cx, |state, cx| state.focus(window, cx));
                    }
                } else if let Some(outline) = menu.code_outline {
                    // The workspace consumes Escape before the focused code
                    // block sees it. Show its keyboard outline immediately.
                    outline.update(cx, |show, _| *show = true);
                }
            }
            "tab" if !key.modifiers.control && !key.modifiers.alt && !key.modifiers.platform => {
                let back = key.modifiers.shift;
                // Shift+Tab straight from the selection goes to the preceding
                // control in the transcript. Tab enters the floating toolbar.
                if back && focus.is_none() {
                    self.citations.selection = None;
                    window.focus_prev(cx);
                } else {
                    let long = menu.quote.text.encode_utf16().count() > 8_000;
                    let mut enabled = 0..if long { 0 } else { actions.len() };
                    let next = if back {
                        enabled.rfind(|i| focus.is_some_and(|f| *i < f))
                    } else {
                        enabled.find(|i| focus.is_none_or(|f| *i > f))
                    };
                    if let Some(index) = next {
                        self.citations.selection.as_mut().unwrap().focus = Some(index);
                    } else {
                        // In the desktop tab order, selection actions sit
                        // immediately after the sidebar toggle.
                        self.citations.selection = None;
                        let nav = &self.area_focus.navigation;
                        let sidebar = &nav["panel-left-close"];
                        if sidebar.is_rendered(window) {
                            sidebar.focus(window, cx);
                            if !back {
                                window.focus_next(cx);
                            }
                        } else if !back && nav["square-menu"].is_rendered(window) {
                            // The compact header puts thread details before
                            // the project and title in keyboard order.
                            nav["square-menu"].focus(window, cx);
                        } else if nav["panel-left"].is_rendered(window) {
                            nav["panel-left"].focus(window, cx);
                        } else if !back {
                            window.focus_next(cx);
                        } else {
                            window.focus_prev(cx);
                        }
                    }
                }
            }
            "enter" | "space" if focus.is_some() => {
                if let Some(action) = focus.and_then(|i| actions.get(i)) {
                    self.take_selection(*action, window, cx);
                }
            }
            _ if self.bound_command(&shortcuts::chord(key), window, cx)
                == Some("chat.citeSelection") =>
            {
                self.take_selection(SelectionAction::Cite, window, cx)
            }
            _ => return false,
        }
        cx.notify();
        true
    }
}
