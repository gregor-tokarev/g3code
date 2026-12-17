use super::*;
use std::path::Path;

pub(in crate::ui::composer) fn inside_code(text: &str, at: usize) -> bool {
    api::markdown_code_ranges(text).into_iter().any(|range| {
        range.start < at
            && (at < range.end
                || (at == range.end
                    && Block::parse(text, range).is_some_and(|block| block.close.is_empty())))
    })
}

pub(super) struct Block {
    open: Range<usize>,
    body: Range<usize>,
    close: Range<usize>,
}

impl Block {
    pub(super) fn parse(text: &str, range: Range<usize>) -> Option<Self> {
        let source = text.get(range.clone())?;
        let (first, _) = source.split_once('\n')?;
        let (rest, last) = source.rsplit_once('\n')?;
        let marker @ (b'`' | b'~') = first.as_bytes().first().copied()? else {
            return None;
        };
        let width = first.bytes().take_while(|&b| b == marker).count();
        if width < 3 {
            return None;
        }
        let last = last.trim_start_matches([' ', '\t', '>']).trim_end();
        // A fence is still editable while the user is typing its body.
        let closed = last.len() >= width && last.bytes().all(|b| b == marker);
        let (end, close) = if closed {
            (
                range.start + rest.trim_end_matches('\r').len(),
                range.start + rest.len() + 1..range.end,
            )
        } else {
            (range.end, range.end..range.end)
        };
        let body = range.start + first.len() + 1..end;
        if body.start > body.end {
            return None;
        }
        Some(Self {
            open: range.start..range.start + first.trim_end_matches('\r').len(),
            body,
            close,
        })
    }

    pub(super) fn render(
        &self,
        content: &InputContent,
        code: &markdown::mdast::Code,
        selection: &Range<usize>,
        styles: &mut Vec<TextDecoration>,
        cx: &App,
    ) -> Option<InputContent> {
        let text = content.text();
        if (self.open.start <= selection.start && selection.end <= self.open.end)
            || (!self.close.is_empty()
                && self.close.start <= selection.start
                && selection.end < self.close.end)
        {
            return None;
        }
        let lang = code.lang.as_deref().unwrap_or("text");
        let open = InlineToken::new("md:fence", text[self.open.clone()].to_owned())
            .with_label(lang.to_owned());
        let mut next = content.clone().with_token(self.open.clone(), open).ok()?;
        if !self.close.is_empty() {
            let close = InlineToken::new("md:fence-end", text[self.close.clone()].to_owned());
            next = next.with_token(self.close.clone(), close).ok()?;
        }
        if !matches!(lang, "text" | "plaintext") {
            let syntax = &Theme::global(cx).highlight_theme.style.syntax;
            let start = self.body.start;
            for (span, name) in
                source::spans(Path::new(&chat::code_file(lang)), &text[self.body.clone()])
            {
                let range = start + span.start..start + span.end;
                if (selection.is_empty()
                    || selection.start >= range.end
                    || selection.end <= range.start)
                    && let Some(style) = syntax.style(name)
                {
                    styles.push(TextDecoration::new(range, style));
                }
            }
        }
        Some(next)
    }
}

// When a paste ends in a complete code block, subsequent typing continues
// at the end of its body. Leave trailing prose and incomplete fences alone.
pub(super) fn paste_caret(current: &str, selection: &Range<usize>, pasted: &str) -> Option<usize> {
    if (!pasted.ends_with("```") && !pasted.ends_with("~~~")) || !pasted.contains('\n') {
        return None;
    }
    let mut text = current.to_owned();
    text.replace_range(selection.clone(), pasted);
    let end = selection.start + pasted.len();
    let tree = markdown::to_mdast(&text, &markdown::ParseOptions::gfm()).ok()?;
    let node = tree.children()?.iter().find(|node| {
        matches!(node, Node::Code(_))
            && node
                .position()
                .is_some_and(|p| p.start.offset >= selection.start && p.end.offset == end)
    })?;
    Some(
        Block::parse(&text, node.position()?.start.offset..end)?
            .body
            .end,
    )
}

// A whole code-only draft copies as code. With surrounding prose the
// clipboard needs the fence delimiters to preserve the block structure.
pub(in crate::ui) fn solo(input: &TextareaState) -> Option<Range<usize>> {
    let token = input.tokens().first()?;
    if token.token().id().as_ref() != "md:fence" || token.range().start != 0 {
        return None;
    }
    let text = input.value();
    let end = input
        .tokens()
        .iter()
        .find(|s| s.token().id().as_ref() == "md:fence-end")
        .map_or(text.len(), |t| t.range().end);
    if end != text.len() {
        return None;
    }
    Some(Block::parse(&text, 0..end)?.body)
}

pub(super) fn header(token: &InlineTokenContext, cx: &App) -> Div {
    let lang = token.token().label().as_ref();
    let label = match lang {
        "" | "text" | "plaintext" => "Plain text".into(),
        "md" | "markdown" => "Markdown".into(),
        "rs" | "rust" => "Rust".into(),
        "py" | "python" => "Python".into(),
        "js" | "javascript" => "JavaScript".into(),
        "ts" | "typescript" => "TypeScript".into(),
        "json" | "html" | "css" | "sql" | "yaml" => lang.to_uppercase(),
        _ => {
            let mut letters = lang.chars();
            letters
                .next()
                .map(|c| c.to_uppercase().to_string())
                .unwrap_or_default()
                + letters.as_str()
        }
    };
    row()
        .h(token.line_height())
        .max_w(token.available_width())
        .gap(px(5.))
        .font_family("Inter Variable")
        .font_weight(FontWeight::MEDIUM)
        .cursor_text()
        .text_size(px(12.))
        .text_color(rgb(0x999999))
        .child(panels::file_icon(
            Path::new(&chat::code_file(lang)),
            12.,
            Theme::global(cx).is_dark(),
        ))
        .child(label)
}

pub(super) fn background(input: &Entity<TextareaState>) -> impl IntoElement {
    let weak = input.downgrade();
    canvas(
        |_, _, _| (),
        move |bounds, _, window, cx| {
            let Some(input) = weak.upgrade() else { return };
            let state = input.read(cx);
            let mut open = None;
            let color = if Theme::global(cx).is_dark() {
                rgb(0x161616)
            } else {
                rgb(0xf1f1f1)
            };
            let mut paint = |start: usize, end: usize, closed: bool| {
                let Some(block) = state.range_to_bounds(&(start..end)) else {
                    return;
                };
                let last_row = if closed {
                    state.line_height().unwrap_or_default()
                } else {
                    px(0.)
                };
                let inset = if start == 0 { px(10.) } else { px(2.) };
                let top = (block.top() - inset).max(bounds.top());
                let bottom = (block.bottom() - last_row + px(10.)).min(bounds.bottom());
                if top < bottom {
                    let rect = Bounds::from_corners(
                        point(bounds.left() + px(6.), top),
                        point(bounds.right() - px(15.), bottom),
                    );
                    window.paint_quad(fill(rect, color).corner_radii(px(8.)));
                }
            };
            for token in state.tokens() {
                match token.token().id().as_ref() {
                    "md:fence" => open = Some(token.range().start),
                    "md:fence-end" => {
                        if let Some(start) = open.take() {
                            paint(start, token.range().start, true);
                        }
                    }
                    _ => {}
                }
            }
            if let Some(start) = open {
                paint(start, state.value().len(), false);
            }
        },
    )
    .absolute()
    .inset_0()
}
