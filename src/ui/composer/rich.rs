use super::*;
use kit::component::input::{
    InlineToken, InlineTokenClickEvent, InlineTokenContext, InputContent, TextDecoration,
};
use markdown::mdast::Node;
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

mod fence;
pub(super) use fence::inside_code;
pub(in crate::ui) use fence::solo;

// Formatting is a view of the source bytes. Keep the original contents for
// clipboard, undo, storage and submission, including inline side-chat links.
fn plain(input: &TextareaState) -> InputContent {
    let text = input.value();
    let mut content = InputContent::new(text);
    for span in input
        .tokens()
        .iter()
        .filter(|s| !s.token().id().starts_with("md:") && !reference::padded(s.token()))
    {
        content = content
            .with_token(span.range(), span.token().clone())
            .expect("existing input token");
    }
    content
}

fn formatted(
    base: InputContent,
    selection: Range<usize>,
    drag_anchor: Option<usize>,
    cx: &App,
) -> (InputContent, Vec<TextDecoration>) {
    let text = base.text().clone();
    let Ok(tree) = markdown::to_mdast(&text, &markdown::ParseOptions::gfm()) else {
        return (base, Vec::new());
    };
    let mut content = base.clone();
    let mut styles = Vec::new();
    let mut spans = content.tokens().len();
    let mut nodes = vec![(&tree, false)];
    while let Some((node, reveal_parent)) = nodes.pop() {
        if spans >= 128 {
            break;
        }
        if let Node::ListItem(item) = node {
            nodes.extend(item.children.iter().map(|n| (n, false)));
            let Some(pos) = node.position() else { continue };
            let start = pos.start.offset;
            let first = text[start..pos.end.offset]
                .split_whitespace()
                .next()
                .unwrap_or_default();
            let kind = if matches!(first, "*" | "-" | "+") {
                "md:bullet"
            } else if first
                .strip_suffix(['.', ')'])
                .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
            {
                "md:ordinal"
            } else {
                continue;
            };
            let end = start + first.len();
            if selection.is_empty() && (start..=end).contains(&selection.start) {
                continue;
            }
            // The space after the marker remains an editable character.
            // Its label is the source punctuation, even for a painted bullet.
            let token = InlineToken::new(kind, first.to_owned());
            let Ok(next) = content.with_token(start..end, token) else {
                return (base, Vec::new());
            };
            content = next;
            spans += 1;
            continue;
        }
        let Some(pos) = node.position() else { continue };
        let range = pos.start.offset..pos.end.offset;
        let source = &text[range.clone()];
        let mut style = HighlightStyle::default();
        let width = match node {
            Node::Code(code) => {
                if let Some(block) = fence::Block::parse(&text, range)
                    && let Some(next) = block.render(&content, code, &selection, &mut styles, cx)
                {
                    content = next;
                    spans += 2;
                }
                continue;
            }
            Node::Strong(_) => {
                style.font_weight = Some(FontWeight::BOLD);
                2
            }
            Node::Emphasis(_) => {
                style.font_style = Some(FontStyle::Italic);
                1
            }
            Node::InlineCode(_) => {
                style.background_color = Some(rgba(0x88888825).into());
                source.bytes().take_while(|&b| b == b'`').count()
            }
            Node::Delete(_) if source.starts_with("~~") && source.ends_with("~~") => {
                style.strikethrough = Some(StrikethroughStyle {
                    thickness: px(1.),
                    color: None,
                });
                2
            }
            Node::Link(_) | Node::Image(_) => continue,
            _ => {
                if let Some(children) = node.children() {
                    nodes.extend(children.iter().map(|n| (n, false)));
                }
                continue;
            }
        };
        if source.len() <= 2 * width || source.chars().any(char::is_control) {
            continue;
        }
        spans += 1;
        let label = range.start + width..range.end - width;
        // On a drag into a styled word, inserting the opening punctuation
        // would move the word under the pointer. Keep that word folded.
        let reveal = reveal_parent
            || match drag_anchor {
                Some(at) => range.start <= at && at <= range.end,
                None if selection.is_empty() => {
                    range.start <= selection.start && selection.start <= range.end
                }
                None => selection.start < range.end && range.start < selection.end,
            };
        // Text decorations cannot set a font family. Keep the compact code
        // pill until the user puts the caret inside it.
        if !reveal
            && matches!(node, Node::InlineCode(_))
            && text[label.clone()].chars().count() <= 30
        {
            let token =
                InlineToken::new("md:code", source.to_owned()).with_label(text[label].to_owned());
            let Ok(next) = content.with_token(range, token) else {
                return (base, Vec::new());
            };
            content = next;
            continue;
        }
        // Keep the label as editable text. The textarea can then hit-test each
        // glyph, wrap long phrases and combine styles for nested emphasis.
        styles.push(TextDecoration::new(label.clone(), style));
        if let Some(children) = node.children() {
            nodes.extend(children.iter().map(|n| (n, reveal)));
        }
        for (kind, marker) in [
            ("md:open", range.start..label.start),
            ("md:close", label.end..range.end),
        ] {
            if reveal {
                styles.push(TextDecoration::new(
                    marker,
                    HighlightStyle {
                        fade_out: Some(0.55),
                        ..Default::default()
                    },
                ));
            } else {
                let token = InlineToken::new(kind, text[marker.clone()].to_owned());
                let Ok(next) = content.with_token(marker, token) else {
                    return (base, Vec::new());
                };
                content = next;
            }
        }
    }
    (content, styles)
}

pub(in crate::ui) fn observe(
    input: &Entity<TextareaState>,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    // Changing the preference must also update a draft that is already open.
    // Side chat inputs are replaced on navigation, so tie this subscription to the input.
    let field = input.entity_id();
    cx.default_global::<RichEnabled>().0.insert(field);
    let ws_init = cx.weak_entity();
    cx.defer(move |cx| {
        if let Some(ws_entity) = ws_init.upgrade() {
            let rich_pref = ws_entity.read(cx).pref_on("rich-text", true);
            let set = &mut cx.default_global::<RichEnabled>().0;
            if rich_pref {
                set.insert(field);
            } else {
                set.remove(&field);
            }
        }
    });
    let weak = input.downgrade();
    let mut enabled = true;
    let subscription = cx.observe_self(move |this, cx| {
        let next = this.pref_on("rich-text", true);
        if next != enabled {
            enabled = next;
            let set = &mut cx.default_global::<RichEnabled>().0;
            if next {
                set.insert(field);
            } else {
                set.remove(&field);
            }
            if let Some(input) = weak.upgrade() {
                input.update(cx, |_, cx| cx.notify());
            }
        }
    });
    input.update(cx, |_, cx| {
        cx.on_release(move |_, cx| {
            cx.default_global::<RedoSelections>().0.remove(&field);
            cx.default_global::<RichEnabled>().0.remove(&field);
            drop(subscription);
        })
        .detach();
    });
    let mut last = None;
    let mut references = reference::References::default();
    let ws = cx.weak_entity();
    window
        .observe(input, cx, move |input, window, cx| {
            let Some(ws_entity) = ws.upgrade() else {
                return;
            };
            let (
                owner,
                text,
                selection,
                rich,
                rich_pref,
                close_stash,
                needs_suggest,
                has_links,
                needs_format,
            ) = {
                let state = input.read(cx);
                let text = state.value();
                let selection = state.selected_range();
                let this = ws_entity.read(cx);
                let owner = this.selected.and_then(|id| {
                    if this.composer == input {
                        Some(id)
                    } else if this.queue_input() == &input {
                        Some(this.queue_owner(id))
                    } else if let Some(Panel::Side(id)) = this.panel
                        && this
                            .reply_context(id)
                            .is_some_and(|(_, _, editor)| editor == &input)
                    {
                        Some(id)
                    } else {
                        None
                    }
                });
                let rich_pref = this.pref_on("rich-text", true);
                let rich = rich_pref
                    && text.len() <= 16384
                    && (text.contains(['*', '_', '~', '`'])
                        || text.contains("- ")
                        || text.contains("+ ")
                        || text.contains(". ")
                        || text.contains(") "));
                if last.as_ref().is_some_and(|(id, t, s, r)| {
                    id == &owner && t == &text && s == &selection && r == &rich
                }) {
                    return;
                }
                let text_changed = last
                    .as_ref()
                    .is_some_and(|(id, t, _, _)| id == &owner && t != &text);
                let close_stash = text_changed
                    && owner.is_some_and(|id| {
                        this.stash_drawer
                            .open
                            .is_some_and(|open| open == id || this.queue_owner(open) == id)
                    });
                let needs_suggest = owner.filter(|&id| {
                    (this.completing(id) || this.completion_dismissed.is_some_and(|t| t.0 == id))
                        && last
                            .as_ref()
                            .is_some_and(|(_, t, s, _)| t == &text && s != &selection)
                });
                let has_links = text.contains("model:")
                    || text.contains("](/")
                    || text.contains("-context://v1/image/")
                    || text.contains("-context://v1/thread/")
                    || text.contains("-context://v1/environment/")
                    || text.contains("-citation://v1/")
                    || text.contains("[[terminal:");
                let needs_format = has_links
                    || rich
                    || state.decorations().iter().any(|d| !broadcast::is_mask(d))
                    || references.active()
                    || text.contains("](")
                    || (!this.skills_for(owner).is_empty() && trigger::has_symbol(&text))
                    || state
                        .tokens()
                        .iter()
                        .any(|t| t.token().id().starts_with("md:"));
                (
                    owner,
                    text,
                    selection,
                    rich,
                    rich_pref,
                    close_stash,
                    needs_suggest,
                    has_links,
                    needs_format,
                )
            };
            {
                let set = &mut cx.default_global::<RichEnabled>().0;
                if rich_pref {
                    set.insert(input.entity_id());
                } else {
                    set.remove(&input.entity_id());
                }
            }
            if close_stash {
                ws_entity.update(cx, |this, cx| {
                    if this.stash_drawer.open.take().is_some() {
                        cx.notify();
                    }
                });
            }
            if let Some(id) = needs_suggest {
                ws_entity.update(cx, |this, cx| {
                    this.suggest_for(id, false, cx);
                    cx.notify();
                });
            }
            let previous = last.replace((owner, text.clone(), selection.clone(), rich));
            if previous
                .as_ref()
                .is_some_and(|(old, _, _, _)| old != &owner)
            {
                cx.default_global::<RedoSelections>()
                    .0
                    .remove(&input.entity_id());
            }
            if !needs_format {
                return;
            }
            let (content, styles) = ws_entity.update(cx, |this, cx| {
                let state = input.read(cx);
                // Undo, redo and pasted clipboard text can restore serialized links
                // without their inline rendering. Rebuild them from the current text.
                let base = if has_links {
                    this.draft_content_for(
                        owner,
                        text.to_string(),
                        previous
                            .as_ref()
                            .filter(|(id, _, _, _)| id == &owner)
                            .map(|(_, old, _, _)| (state, old.as_ref())),
                    )
                } else {
                    plain(state)
                };
                let base = match owner {
                    Some(owner) => references.update(this, owner, state, base, cx),
                    None => base,
                };
                let skills = this.formatted_skills(owner);
                let base = skill::tokens(base, &skills, false);
                if rich {
                    let anchor =
                        (!selection.is_empty() && !window.last_input_was_keyboard()).then(|| {
                            if state.is_selection_reversed() {
                                selection.end
                            } else {
                                selection.start
                            }
                        });
                    formatted(base, selection, anchor, cx)
                } else {
                    (base, Vec::new())
                }
            });
            // GPUI declines annotation changes while the input method is composing.
            input.update(cx, |s, cx| {
                if s.set_tokens(content, cx).is_ok() {
                    s.set_decorations(styles, cx);
                }
            });
        })
        .detach();
}

// The upstream rich editor serializes emphasis with asterisks. Only rewrite
// complete, parsed emphasis delimiters on the clipboard. Literal underscores
// in paths, code, link destinations and the editable draft must survive.
fn copy_emphasis(text: &str, range: &Range<usize>) -> Option<String> {
    let fragment = text.get(range.clone())?;
    if !fragment.contains('_') || text.len() > 16384 {
        return None;
    }
    let tree = markdown::to_mdast(text, &markdown::ParseOptions::gfm()).ok()?;
    let mut nodes = vec![&tree];
    let mut result = None;
    while let Some(node) = nodes.pop() {
        let width = match node {
            Node::Emphasis(_) => 1,
            Node::Strong(_) => 2,
            Node::Image(_) | Node::Link(_) => continue,
            _ => 0,
        };
        if let Some(children) = node.children() {
            nodes.extend(children);
        }
        if width == 0 {
            continue;
        }
        let Some(pos) = node.position() else { continue };
        let (start, end) = (pos.start.offset, pos.end.offset);
        if start >= range.start && end <= range.end && text.as_bytes()[start] == b'_' {
            let bytes = result.get_or_insert_with(|| fragment.as_bytes().to_vec());
            for offset in [start, end - width] {
                let from = offset - range.start;
                bytes[from..from + width].fill(b'*');
            }
        }
    }
    result.and_then(|bytes| String::from_utf8(bytes).ok())
}

// A mouse selection may include just one of the hidden markers surrounding
// a word. Balance the clipboard fragment without touching the draft. Visible
// punctuation and multi-cursor copies stay with the textarea.
fn copy_fragment(input: &TextareaState) -> Option<String> {
    let mut range = input.selected_range();
    if range.start == 0
        && range.end == input.value().len()
        && let Some(body) = solo(input)
    {
        return Some(input.value()[body].to_owned());
    }
    let mut prefix = Vec::new();
    let mut suffix = Vec::new();
    for span in input.tokens() {
        let marker = span.range();
        if marker.start < range.start || marker.end > range.end {
            continue;
        }
        let token = span.token();
        match token.id().as_ref() {
            "md:open" if marker.end == range.end => range.end = marker.start,
            "md:close" if marker.start == range.start => range.start = marker.end,
            "md:open" => suffix.push(token.text().as_ref()),
            "md:close" if suffix.pop().is_none() => prefix.push(token.text().as_ref()),
            _ => {}
        }
    }
    let text = input.value();
    let emphasis = if input.decorations().iter().all(broadcast::is_mask) {
        None
    } else {
        copy_emphasis(&text, &range)
    };
    if prefix.is_empty() && suffix.is_empty() && range == input.selected_range() {
        return emphasis;
    }
    Some(
        prefix
            .into_iter()
            .rev()
            .chain([emphasis.as_deref().unwrap_or(text.get(range)?)])
            .chain(suffix.into_iter().rev())
            .collect(),
    )
}

// Let the textarea resolve soft wrapping and movement first. If Home lands
// on a rendered list marker, the first editable position is after its space.
fn list_home<A>(field: &Entity<TextareaState>) -> impl Fn(&A, &mut Window, &mut App) + use<A> {
    let field = field.downgrade();
    move |_, window, cx| {
        let Some(input) = field.upgrade() else { return };
        let state = input.read(cx);
        if !state.focus_handle(cx).is_focused(window) || state.selections().len() != 1 {
            return;
        }
        let markers: Vec<_> = state
            .tokens()
            .iter()
            .filter(|span| matches!(span.token().id().as_ref(), "md:bullet" | "md:ordinal"))
            .map(|span| span.range())
            .collect();
        if markers.is_empty() {
            return;
        }
        cx.defer(move |cx| {
            input.update(cx, |state, cx| {
                let caret = state.selected_range();
                if caret.is_empty()
                    && let Some(marker) = markers.iter().find(|m| m.start == caret.start)
                    && state.value().as_bytes().get(marker.end) == Some(&b' ')
                {
                    let start = marker.end + 1;
                    state.set_selected_range(start..start, cx);
                }
            })
        });
    }
}

// Extending a selection into folded text should reach the first visible
// grapheme or word. Otherwise the textarea stops after the invisible token.
fn extend_selection(state: &TextareaState, left: bool, word: bool) -> Option<Range<usize>> {
    let mut range = state.selected_range();
    if range.is_empty() || state.is_selection_reversed() != left || state.selections().len() != 1 {
        return None;
    }
    let text = state.value();
    let head = if left {
        &mut range.start
    } else {
        &mut range.end
    };
    let at = if !word {
        *head
    } else if left {
        text[..*head].trim_end_matches(' ').len()
    } else {
        text.len() - text[*head..].trim_start_matches(' ').len()
    };
    let adjacent = |r: Range<usize>| if left { r.end } else { r.start };
    let far = |r: Range<usize>| if left { r.start } else { r.end };
    let hidden = |at, kind: &str| {
        state
            .tokens()
            .iter()
            .find(|span| adjacent(span.range()) == at && span.token().id().as_ref() == kind)
            .map(|span| far(span.range()))
    };
    let (open, close) = if left {
        ("md:close", "md:open")
    } else {
        ("md:open", "md:close")
    };
    if let Some(mut inside) = hidden(at, open) {
        while let Some(next) = hidden(inside, open) {
            inside = next;
        }
        let rest = if left {
            &text[..inside]
        } else {
            &text[inside..]
        };
        let part = if word {
            let mut words = rest.split_word_bounds();
            if left {
                words.next_back()?
            } else {
                words.next()?
            }
        } else {
            let mut chars = rest.graphemes(true);
            if left {
                chars.next_back()?
            } else {
                chars.next()?
            }
        };
        *head = if left {
            inside - part.len()
        } else {
            inside + part.len()
        };
        if word {
            while let Some(next) = hidden(*head, close) {
                *head = next;
            }
        }
    } else if word {
        // Word selection treats a revealed ** or ~~ as one punctuation run.
        let marker = state.decorations().iter().find(|d| {
            !broadcast::is_mask(d) && d.style.fade_out.is_some() && adjacent(d.range.clone()) == at
        })?;
        *head = far(marker.range.clone());
    } else {
        return None;
    }
    Some(range)
}

fn extend<A>(
    input: &Entity<TextareaState>,
    left: bool,
    word: bool,
) -> impl Fn(&A, &mut Window, &mut App) + use<A> {
    let input = input.downgrade();
    move |_, window, cx| {
        let Some(input) = input.upgrade() else { return };
        let state = input.read(cx);
        if state.focus_handle(cx).is_focused(window)
            && let Some(range) = extend_selection(state, left, word)
        {
            input.update(cx, |state, cx| {
                state.set_selected_range_with_direction(range, left, cx)
            });
            cx.stop_propagation();
        }
    }
}

fn copy<A>(
    input: &Entity<TextareaState>,
    environment: Id,
    cut: bool,
) -> impl Fn(&A, &mut Window, &mut App) + use<A> {
    let input = input.downgrade();
    move |_, window, cx| {
        let Some(input) = input.upgrade() else { return };
        let state = input.read(cx);
        let range = state.selected_range();
        if !state.focus_handle(cx).is_focused(window)
            || range.is_empty()
            || state.selections().len() != 1
            || !state.context_menu_capabilities().is_copyable()
            || (cut && (!state.is_editable() || state.is_composing()))
        {
            return;
        }
        let text = state.value();
        let fragment = copy_fragment(state);
        let selected = state
            .tokens()
            .iter()
            .filter(|token| range.start <= token.range().start && token.range().end <= range.end)
            .filter_map(|token| super::thread::token_reference(token.token().id()))
            .collect();
        if let Some(item) = super::thread::clipboard(
            fragment.as_deref().unwrap_or(&text[range]),
            environment,
            &selected,
            cx,
        )
        .or_else(|| fragment.map(ClipboardItem::new_string))
        {
            cx.write_to_clipboard(item);
            if cut {
                input.update(cx, |state, cx| state.replace("", window, cx));
            }
            cx.stop_propagation();
        }
    }
}

pub(super) fn paste(
    input: &Entity<TextareaState>,
    item: &ClipboardItem,
    bound: Option<String>,
    rich: bool,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let state = input.read(cx);
    if !state.focus_handle(cx).is_focused(window)
        || !state.is_editable()
        || state.is_composing()
        || state.selections().len() != 1
    {
        return false;
    }
    let current = state.value();
    let selection = state.selected_range();
    let restore = bound.is_some() && !inside_code(&current, selection.start);
    let Some(text) = bound.filter(|_| restore).or_else(|| item.text()) else {
        return false;
    };
    let cleaned = if restore {
        std::borrow::Cow::Borrowed(text.as_str())
    } else {
        super::thread::unbound(&text)
    };
    let sanitized = matches!(&cleaned, std::borrow::Cow::Owned(_));
    let text = match cleaned {
        std::borrow::Cow::Owned(value) => value,
        std::borrow::Cow::Borrowed(_) => text,
    };
    let caret = if rich && current.len() - selection.len() + text.len() <= 16384 {
        fence::paste_caret(&current, &selection, &text)
    } else {
        None
    };
    if caret.is_none() && !restore && !sanitized {
        return false;
    }
    input.update(cx, |state, cx| {
        state.replace(text, window, cx);
        if let Some(at) = caret {
            state.set_selected_range(at..at, cx);
        }
    });
    true
}

struct SavedSelection {
    before: SharedString,
    after: SharedString,
    selection: Range<usize>,
    reversed: bool,
}

#[derive(Default)]
struct RedoSelections(HashMap<EntityId, SavedSelection>);
impl Global for RedoSelections {}

#[derive(Default)]
struct RichEnabled(HashSet<EntityId>);
impl Global for RichEnabled {}

fn marker_matches_pair(marker: &str, left_run: usize, right_run: usize) -> bool {
    match marker {
        "*" => (left_run == 1 || left_run >= 3) && (right_run == 1 || right_run >= 3),
        "**" => left_run >= 2 && right_run >= 2,
        _ => left_run >= marker.len() && right_run >= marker.len(),
    }
}

pub(in crate::ui) fn toggle_inline_format(
    input: &Entity<TextareaState>,
    marker: &str,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    if !cx
        .try_global::<RichEnabled>()
        .is_some_and(|set| set.0.contains(&input.entity_id()))
    {
        return false;
    }
    let state = input.read(cx);
    if !state.focus_handle(cx).is_focused(window)
        || !state.is_editable()
        || state.is_composing()
        || state.selections().len() != 1
    {
        return false;
    }
    let text = state.value();
    let range = state.selected_range();
    let reversed = state.is_selection_reversed();
    if inside_code(&text, range.start) {
        return false;
    }
    let m = marker.len();
    let marker_byte = marker.as_bytes()[0];
    let outer_left = text[..range.start]
        .bytes()
        .rev()
        .take_while(|&b| b == marker_byte)
        .count();
    let outer_right = text[range.end..]
        .bytes()
        .take_while(|&b| b == marker_byte)
        .count();
    let selected = &text[range.clone()];

    if text[..range.start].ends_with(marker)
        && text[range.end..].starts_with(marker)
        && marker_matches_pair(marker, outer_left, outer_right)
    {
        let replace_range = (range.start - m)..(range.end + m);
        let replacement = selected.to_owned();
        let next_sel = (range.start - m)..(range.end - m);
        input.update(cx, |s, cx| {
            s.set_selected_range(replace_range, cx);
            s.replace(replacement, window, cx);
            s.set_selected_range_with_direction(next_sel, reversed, cx);
        });
        return true;
    }

    if selected.len() > 2 * m && selected.starts_with(marker) && selected.ends_with(marker) {
        let inner_left = selected.bytes().take_while(|&b| b == marker_byte).count();
        let inner_right = selected
            .bytes()
            .rev()
            .take_while(|&b| b == marker_byte)
            .count();
        if marker_matches_pair(marker, inner_left, inner_right) {
            let replacement = selected[m..selected.len() - m].to_owned();
            let next_sel = range.start..(range.end - 2 * m);
            input.update(cx, |s, cx| {
                s.replace(replacement, window, cx);
                s.set_selected_range_with_direction(next_sel, reversed, cx);
            });
            return true;
        }
    }

    let replacement = format!("{marker}{selected}{marker}");
    let next_sel = (range.start + m)..(range.end + m);
    input.update(cx, |s, cx| {
        s.replace(replacement, window, cx);
        s.set_selected_range_with_direction(next_sel, reversed, cx);
    });
    true
}

pub(in crate::ui) fn formatting_shortcut(
    input: &Entity<TextareaState>,
    key: &Keystroke,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let mods = &key.modifiers;
    let primary = if cfg!(target_os = "macos") {
        mods.platform && !mods.control
    } else {
        mods.control && !mods.platform
    };
    if !primary || mods.alt {
        return false;
    }
    let marker = match (key.key.as_str(), mods.shift) {
        ("b", false) => "**",
        ("i", false) => "*",
        ("e", false) => "`",
        ("s", true) => "~~",
        _ => return false,
    };
    toggle_inline_format(input, marker, window, cx)
}

struct ListMarker {
    marker_end: usize,
    next_prefix: String,
}

fn parse_list_marker(line: &str) -> Option<ListMarker> {
    let indent_len = line
        .bytes()
        .take_while(|&b| b == b' ' || b == b'\t')
        .count();
    let indent = &line[..indent_len];
    let rest = &line[indent_len..];

    // Ordered list: `1. `, `12) `, etc.
    let digits_len = rest.bytes().take_while(u8::is_ascii_digit).count();
    if digits_len > 0
        && let Some(&delim @ (b'.' | b')')) = rest.as_bytes().get(digits_len)
    {
        let after = &rest[digits_len + 1..];
        let space_len = after
            .bytes()
            .take_while(|&b| b == b' ' || b == b'\t')
            .count();
        if space_len > 0 || after.trim().is_empty() {
            let number_text = &rest[..digits_len];
            let next_number = number_text
                .parse::<u64>()
                .ok()
                .and_then(|n| n.checked_add(1))
                .map_or_else(
                    || number_text.to_owned(),
                    |n| format!("{n:0width$}", width = digits_len),
                );
            return Some(ListMarker {
                marker_end: indent_len + digits_len + 1 + space_len,
                next_prefix: format!("{indent}{next_number}{} ", delim as char),
            });
        }
    }

    // GFM task list item: `- [ ] `, `- [x] `, `- [X] ` (also `*` / `+`).
    let bytes = rest.as_bytes();
    if bytes.len() >= 5
        && matches!(bytes[0], b'-' | b'*' | b'+')
        && matches!(bytes[1], b' ' | b'\t')
        && bytes[2] == b'['
        && matches!(bytes[3], b' ' | b'x' | b'X')
        && bytes[4] == b']'
    {
        let after = &rest[5..];
        let space_len = after
            .bytes()
            .take_while(|&b| b == b' ' || b == b'\t')
            .count();
        if space_len > 0 || after.trim().is_empty() {
            return Some(ListMarker {
                marker_end: indent_len + 5 + space_len,
                next_prefix: format!("{indent}{} [ ] ", bytes[0] as char),
            });
        }
    }

    // Unordered bullet list: `- `, `* `, `+ `.
    if let Some(&bullet @ (b'-' | b'*' | b'+')) = bytes.first() {
        let after = &rest[1..];
        let space_len = after
            .bytes()
            .take_while(|&b| b == b' ' || b == b'\t')
            .count();
        if space_len > 0 || after.trim().is_empty() {
            return Some(ListMarker {
                marker_end: indent_len + 1 + space_len,
                next_prefix: format!("{indent}{} ", bullet as char),
            });
        }
    }

    None
}

fn inside_inline_token(state: &TextareaState, offset: usize) -> bool {
    state.tokens().iter().any(|span| {
        let id = span.token().id().as_ref();
        (!id.starts_with("md:") || id == "md:code")
            && span.range().start < offset
            && offset < span.range().end
    })
}

fn selection_touches_protected_token(state: &TextareaState, range: &Range<usize>) -> bool {
    state.tokens().iter().any(|span| {
        let id = span.token().id().as_ref();
        let protected = !id.starts_with("md:") || matches!(id, "md:fence" | "md:fence-end");
        let r = span.range();
        protected && r.start < range.end && range.start < r.end
    })
}

fn line_bounds(text: &str, cursor: usize) -> (usize, usize) {
    let start = text[..cursor].rfind('\n').map_or(0, |i| i + 1);
    let end = text[cursor..].find('\n').map_or(text.len(), |i| cursor + i);
    (start, end)
}

fn list_enter(
    field: &Entity<TextareaState>,
) -> impl Fn(&kit::base::input::Enter, &mut Window, &mut App) + use<> {
    let field = field.downgrade();
    move |action, window, cx| {
        if action.secondary {
            return;
        }
        let Some(input) = field.upgrade() else { return };
        let (line_start, remove_end, replacement, next_caret) = {
            let state = input.read(cx);
            if !state.focus_handle(cx).is_focused(window)
                || !state.is_editable()
                || state.is_composing()
                || state.selections().len() != 1
            {
                return;
            }
            let range = state.selected_range();
            if !range.is_empty() {
                return;
            }
            let cursor = range.start;
            let text = state.value();
            if inside_code(&text, cursor) || inside_inline_token(state, cursor) {
                return;
            }
            let (line_start, line_end) = line_bounds(&text, cursor);
            let Some(parsed) = parse_list_marker(&text[line_start..line_end]) else {
                return;
            };
            let marker_end = line_start + parsed.marker_end;
            if cursor < marker_end {
                return;
            }
            if text[marker_end..line_end].trim().is_empty() {
                (
                    line_start,
                    Some(cursor.max(marker_end)),
                    String::new(),
                    line_start,
                )
            } else {
                let replacement = format!("\n{}", parsed.next_prefix);
                let next_caret = cursor + replacement.len();
                (cursor, None, replacement, next_caret)
            }
        };
        input.update(cx, |s, cx| {
            if let Some(end) = remove_end {
                s.set_selected_range(line_start..end, cx);
            }
            s.replace(replacement, window, cx);
            s.set_selected_range(next_caret..next_caret, cx);
        });
        cx.stop_propagation();
    }
}

pub(in crate::ui) fn list_indent(
    input: &Entity<TextareaState>,
    outdent: bool,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let edit = {
        let state = input.read(cx);
        if !state.focus_handle(cx).is_focused(window)
            || !state.is_editable()
            || state.is_composing()
            || state.selections().len() != 1
        {
            return false;
        }
        let range = state.selected_range();
        if !range.is_empty() {
            return false;
        }
        let cursor = range.start;
        let text = state.value();
        if inside_code(&text, cursor) || inside_inline_token(state, cursor) {
            return false;
        }
        let (line_start, line_end) = line_bounds(&text, cursor);
        let line = &text[line_start..line_end];
        if parse_list_marker(line).is_none() {
            return false;
        }
        if outdent {
            let remove_len = if line.starts_with("  ") {
                2
            } else if line.starts_with('\t') || line.starts_with(' ') {
                1
            } else {
                0
            };
            if remove_len == 0 {
                None
            } else {
                let next_cursor = line_start + cursor.saturating_sub(line_start + remove_len);
                Some((line_start..line_start + remove_len, "", next_cursor))
            }
        } else {
            Some((line_start..line_start, "  ", cursor + 2))
        }
    };
    if let Some((replace_range, replacement, next_cursor)) = edit {
        input.update(cx, |s, cx| {
            s.set_selected_range(replace_range, cx);
            s.replace(replacement, window, cx);
            s.set_selected_range(next_cursor..next_cursor, cx);
        });
    }
    true
}

fn list_tab<A>(
    field: &Entity<TextareaState>,
    outdent: bool,
) -> impl Fn(&A, &mut Window, &mut App) + use<A> {
    let field = field.downgrade();
    move |_, window, cx| {
        if let Some(input) = field.upgrade()
            && list_indent(&input, outdent, window, cx)
        {
            cx.stop_propagation();
        }
    }
}

fn surround_closer(ch: &str) -> Option<&'static str> {
    match ch {
        "(" => Some(")"),
        "[" => Some("]"),
        "{" => Some("}"),
        "'" => Some("'"),
        "\"" => Some("\""),
        "\u{201c}" => Some("\u{201d}"),
        "`" => Some("`"),
        "<" => Some(">"),
        "«" => Some("»"),
        "*" => Some("*"),
        "_" => Some("_"),
        "~" => Some("~"),
        _ => None,
    }
}

fn surround_selection(
    input: &Entity<TextareaState>,
    key: &Keystroke,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let mods = &key.modifiers;
    if mods.control || mods.platform || mods.function || (!cfg!(target_os = "macos") && mods.alt) {
        return false;
    }
    let Some(open) = key.key_char.as_deref() else {
        return false;
    };
    let Some(close) = surround_closer(open) else {
        return false;
    };
    let (replacement, next_sel, reversed) = {
        let state = input.read(cx);
        if !state.focus_handle(cx).is_focused(window)
            || !state.is_editable()
            || state.is_composing()
            || state.selections().len() != 1
        {
            return false;
        }
        let range = state.selected_range();
        if range.is_empty() || selection_touches_protected_token(state, &range) {
            return false;
        }
        let text = state.value();
        let Some(selected) = text.get(range.clone()) else {
            return false;
        };
        let replacement = format!("{open}{selected}{close}");
        let next_sel = (range.start + open.len())..(range.end + open.len());
        (replacement, next_sel, state.is_selection_reversed())
    };
    input.update(cx, |s, cx| {
        s.replace(replacement, window, cx);
        s.set_selected_range_with_direction(next_sel, reversed, cx);
    });
    true
}

// GPUI records the caret at transaction end, before the editor moves it
// into a pasted code block or the user selects a newly dropped link.
fn history<A>(
    input: &Entity<TextareaState>,
    undo: bool,
) -> impl Fn(&A, &mut Window, &mut App) + use<A> {
    let input = input.downgrade();
    move |_, window, cx| {
        let Some(input) = input.upgrade() else { return };
        let state = input.read(cx);
        if !state.focus_handle(cx).is_focused(window)
            || !state.is_editable()
            || state.selections().len() != 1
        {
            return;
        }
        let id = input.entity_id();
        let before = state.value();
        let selection = state.selected_range();
        let reversed = state.is_selection_reversed();
        let rich_edit = state.tokens().iter().any(|span| {
            let id = span.token().id().as_ref();
            id == "md:fence"
                || id.starts_with("terminal:")
                || id.starts_with("thread:")
                || id.starts_with("machine:")
                || id.starts_with("unbound-thread:")
        });
        cx.defer(move |cx| {
            let after = input.read(cx).value();
            if before == after {
                return;
            }
            let saved = &mut cx.default_global::<RedoSelections>().0;
            if undo && rich_edit {
                saved.insert(
                    id,
                    SavedSelection {
                        before,
                        after,
                        selection,
                        reversed,
                    },
                );
            } else if !undo
                && let Some(item) = saved.get(&id)
                && item.before == after
                && item.after == before
            {
                let item = saved.remove(&id).unwrap();
                input.update(cx, |state, cx| {
                    state.set_selected_range_with_direction(item.selection, item.reversed, cx)
                });
            }
        });
    }
}

pub(in crate::ui) fn editor(field: &Entity<TextareaState>, environment: Id) -> Div {
    editor_actions(field, environment).child(fence_background(field))
}

pub(in crate::ui) fn fence_background(field: &Entity<TextareaState>) -> impl IntoElement {
    fence::background(field)
}

pub(in crate::ui) fn editor_actions(field: &Entity<TextareaState>, environment: Id) -> Div {
    use kit::base::{
        actions::{SelectLeft, SelectRight},
        input::{
            IndentInline, MoveHome, MoveToStart, OutdentInline, SelectToNextWordEnd,
            SelectToPreviousWordStart,
        },
    };
    let format_field = field.downgrade();
    div()
        .capture_key_down(move |event: &KeyDownEvent, window, cx| {
            if let Some(input) = format_field.upgrade()
                && (formatting_shortcut(&input, &event.keystroke, window, cx)
                    || surround_selection(&input, &event.keystroke, window, cx))
            {
                cx.stop_propagation();
                window.prevent_default();
            }
        })
        .capture_action(list_enter(field))
        .capture_action(list_tab::<IndentInline>(field, false))
        .capture_action(list_tab::<OutdentInline>(field, true))
        .capture_action(list_home::<MoveHome>(field))
        .capture_action(list_home::<MoveToStart>(field))
        .capture_action(extend::<SelectLeft>(field, true, false))
        .capture_action(extend::<SelectRight>(field, false, false))
        .capture_action(extend::<SelectToPreviousWordStart>(field, true, true))
        .capture_action(extend::<SelectToNextWordEnd>(field, false, true))
        .capture_action(copy::<kit::base::input::Copy>(field, environment, false))
        .capture_action(copy::<kit::base::input::Cut>(field, environment, true))
        .capture_action(history::<kit::base::input::Undo>(field, true))
        .capture_action(history::<kit::base::input::Redo>(field, false))
}

pub(in crate::ui) fn span(
    token: &InlineTokenContext,
    input: WeakEntity<TextareaState>,
    cx: &App,
) -> Div {
    let kind = token.token().id().as_ref();
    if matches!(kind, "md:open" | "md:close" | "md:fence-end") {
        return div().h(token.line_height()).w(px(0.)).cursor_text();
    }
    if kind == "md:fence" {
        return fence::header(token, cx);
    }
    let code = (kind == "md:code").then(|| StyledText::new(token.token().label().clone()));
    let layout = code.as_ref().map(|text| text.layout().clone());
    let span = token.clone();
    row()
        .h(token.line_height())
        .max_w(token.available_width())
        .cursor_text()
        // The default press first moves the caret against the token. Our
        // observer unfolds it there, before GPUI would dispatch the click.
        .on_mouse_down(MouseButton::Left, move |event, window, cx| {
            if !event.modifiers.modified()
                && let Some(input) = input.upgrade()
            {
                window.prevent_default();
                let caret = layout.as_ref().and_then(|layout| {
                    let label = span.token().label();
                    label
                        .grapheme_indices(true)
                        .map(|(i, _)| i)
                        .chain(std::iter::once(label.len()))
                        .filter_map(|i| Some((i, layout.position_for_index(i)?)))
                        .min_by_key(|(_, pos)| (pos.x - event.position.x).abs())
                        .map(|(i, _)| i)
                });
                select_label(&input, span.range(), span.token(), caret, window, cx);
            }
        })
        .when(token.is_selected(), |s| s.bg(rgba(0x3265f54a)))
        .when_some(code, |s, label| {
            let height = token.line_height();
            s.child(
                div()
                    .rounded(px(4.))
                    .px(px(3.))
                    .bg(rgba(0x88888825))
                    .text_size(height * 0.56)
                    .line_height(height * 0.75)
                    .font_family(if cfg!(target_os = "linux") {
                        "Liberation Mono"
                    } else {
                        "monospace"
                    })
                    .child(label),
            )
        })
        .when(kind == "md:ordinal", |s| {
            s.min_w(token.line_height()).justify_end()
        })
        .when(kind == "md:bullet", |s| {
            s.w(token.line_height() * 0.72)
                .pl(token.line_height() * 0.18)
                .child("•")
        })
        .when(!matches!(kind, "md:bullet" | "md:code"), |s| {
            s.child(token.token().label().clone())
        })
}

pub(in crate::ui) fn edit(
    input: &Entity<TextareaState>,
    event: &InlineTokenClickEvent,
    window: &mut Window,
    cx: &mut App,
) {
    if !matches!(event.token().id().as_ref(), "md:open" | "md:close") {
        select_label(input, event.range(), event.token(), None, window, cx);
    }
}

fn select_label(
    input: &Entity<TextareaState>,
    range: Range<usize>,
    token: &InlineToken,
    caret: Option<usize>,
    window: &mut Window,
    cx: &mut App,
) {
    let label = token.label().as_ref();
    let Some(index) = token.text().find(label) else {
        return;
    };
    let start = range.start + index;
    input.update(cx, |s, cx| {
        if s.value().get(range) == Some(token.text().as_ref()) && s.set_tokens(plain(s), cx).is_ok()
        {
            let selection = match caret {
                Some(i) => {
                    let at = start + i;
                    at..at
                }
                None => start..start + label.len(),
            };
            s.set_selected_range(selection, cx);
            s.focus(window, cx);
        }
    });
}
