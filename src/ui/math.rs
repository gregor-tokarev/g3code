//! Native TeX rendering for assistant messages and Markdown documents.
//! Only generated glyph outlines reach the SVG renderer. No TeX program,
//! browser, external font, or network resource is involved.
use super::*;
use kit::component::text::{
    InlineElement, InlineRenderContext, MarkdownExtensions, MarkdownNode, MarkdownParseContext,
    MarkdownPlugin, markdown_ast::Node,
};
use std::sync::{Arc, OnceLock};

#[derive(Clone, Copy)]
pub(super) struct Math {
    color: Option<u32>,
}

impl Workspace {
    pub(super) fn math(&self, allowed: bool) -> Math {
        Math {
            color: (allowed && self.pref_on("math-rendering", false))
                .then(|| u32::from(self.fg()) >> 8),
        }
    }
}

impl Math {
    pub(super) fn enabled(self) -> bool {
        self.color.is_some()
    }

    pub(super) fn extensions(self, base: MarkdownExtensions) -> MarkdownExtensions {
        let Some(color) = self.color else {
            return base;
        };
        base.plugin(Tex {
            block: false,
            color,
        })
        .plugin(Tex { block: true, color })
        .parser_revision(u64::from(color) + 2)
    }

    // GPUI parses display math only if the delimiters stand on their own
    // lines. Track extra bytes separately so tasks still edit the source file.
    pub(super) fn mapped_source(self, source: SharedString) -> (SharedString, Vec<usize>) {
        if source.len() > 512 * 1024
            || !(source.contains("$$")
                || self.enabled() && (source.contains(r"\(") || source.contains(r"\[")))
        {
            return (source, Vec::new());
        }
        let Ok(Ok(tree)) = std::panic::catch_unwind(|| {
            let mut opts = markdown::ParseOptions::gfm();
            opts.constructs.math_text = self.enabled();
            markdown::to_mdast(&source, &opts)
        }) else {
            return (source, Vec::new());
        };
        let mut nodes = vec![(&tree, false)];
        let mut edits = Vec::new();
        while let Some((node, in_table)) = nodes.pop() {
            if let Some(children) = node.children() {
                let in_table = in_table || matches!(node, Node::Table(_));
                nodes.extend(children.iter().map(|child| (child, in_table)));
                continue;
            }
            let Some(pos) = node.position() else { continue };
            let start = pos.start.offset;
            let end = pos.end.offset;
            let Some(prose) = source.get(start..end) else {
                continue;
            };
            match node {
                Node::InlineMath(_) if !in_table && prose.starts_with("$$") && prose.len() > 4 => {
                    edits.push((start, "\n$$\n"));
                    edits.push((end - 2, "\n$$\n"));
                }
                Node::Text(_) => {
                    let mut open = None;
                    let mut chars = prose.char_indices().peekable();
                    while let Some((index, ch)) = chars.next() {
                        // With math off (or while a streamed fence is open),
                        // leave dollar signs visible instead of a code block.
                        if ch == '$' && chars.next_if(|(_, c)| *c == '$').is_some() {
                            edits.push((start + index, r"\$\$"));
                            continue;
                        }
                        if ch != '\\' {
                            continue;
                        }
                        let Some((_, delimiter)) = chars.next() else {
                            break;
                        };
                        if !self.enabled() {
                            continue;
                        }
                        match delimiter {
                            '(' | '[' if open.is_none() => {
                                open = Some((index, if delimiter == '(' { ')' } else { ']' }));
                            }
                            ')' | ']' if open.is_some_and(|(_, end)| end == delimiter) => {
                                let (at, _) = open.take().unwrap();
                                let tex = &prose[at + 2..index];
                                let citation = delimiter == ']'
                                    && tex.chars().all(|c| c.is_ascii_digit() || ", ".contains(c));
                                if tex.trim().is_empty() || tex.contains('$') || citation {
                                    continue;
                                }
                                let marker = if delimiter == ']' && !in_table {
                                    "\n$$\n"
                                } else {
                                    "$$"
                                };
                                edits.push((start + at, marker));
                                edits.push((start + index, marker));
                            }
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
        if edits.is_empty() {
            return (source, Vec::new());
        }
        edits.sort_unstable();
        let mut output = String::with_capacity(source.len() + edits.len() * 2);
        let mut inserted = Vec::new();
        let mut cursor = 0;
        for (pos, marker) in edits {
            output.push_str(&source[cursor..pos]);
            inserted.extend(output.len()..output.len() + marker.len() - 2);
            output.push_str(marker);
            cursor = pos + 2;
        }
        output.push_str(&source[cursor..]);
        (output.into(), inserted)
    }
}

struct Tex {
    block: bool,
    color: u32,
}

struct Equation {
    tex: String,
    // The Markdown parser probes inline plugins twice. Typeset just the
    // retained node and reuse its geometry on layout and paint passes.
    drawn: OnceLock<Option<Drawing>>,
}

struct Drawing {
    image: Arc<Image>,
    width: f32,
    height: f32,
    baseline: f32,
}

impl Drawing {
    fn typeset(tex: &str, block: bool, color: u32) -> Option<Self> {
        let options = mathra::Options {
            display: block,
            strict: true,
            ..Default::default()
        };
        let output = std::panic::catch_unwind(|| mathra::convert(tex, &options))
            .ok()?
            .ok()?;
        let svg = output.svg;
        let em = |name: &str| -> Option<f32> {
            svg.split_once(name)?.1.split_once("em")?.0.parse().ok()
        };
        let width = em(" width=\"")?;
        let height = em(" height=\"")?;
        let baseline = height + em("vertical-align: ")?;
        if !(0.01..=90.).contains(&width)
            || !(0.01..=30.).contains(&height)
            || !(0.0..=height).contains(&baseline)
            || svg.len() > 1_000_000
        {
            return None;
        }
        let view = svg.split_once("viewBox=\"")?.1.split_once('"')?.0;
        let outlines = svg.split_once("<defs>")?.1.split_once("<text ")?.0;
        // Use a fixed raster budget independent of the TeX's requested size.
        let scale = 48.0_f32.min(2048. / width).min(768. / height);
        let graphic = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="{view}" width="{}" height="{}" color="#{color:06x}"><defs>{outlines}</svg>"##,
            (width * scale).ceil(),
            (height * scale).ceil(),
        );
        Some(Self {
            image: Arc::new(Image::from_bytes(ImageFormat::Svg, graphic.into_bytes())),
            width,
            height,
            baseline,
        })
    }

    fn element(&self, em: f32) -> impl IntoElement {
        img(self.image.clone())
            .flex_none()
            .w(px(self.width * em))
            .h(px(self.height * em))
            .object_fit(ObjectFit::Contain)
    }
}

impl Tex {
    fn drawing<'a>(&self, node: &'a MarkdownNode) -> Option<&'a Drawing> {
        let eq = node.data::<Equation>()?;
        eq.drawn
            .get_or_init(|| Drawing::typeset(&eq.tex, self.block, self.color))
            .as_ref()
    }
}

impl MarkdownPlugin for Tex {
    fn is_block(&self) -> bool {
        self.block
    }

    fn name(&self) -> &str {
        if self.block {
            "tex-block"
        } else {
            "tex-inline"
        }
    }

    fn parse(&self, node: &Node, cx: &MarkdownParseContext<'_>) -> Option<MarkdownNode> {
        let source = cx.node_source(node)?;
        let tex = match node {
            Node::Math(math) if self.block && source.trim_end().ends_with("$$") => &math.value,
            Node::Code(code)
                if self.block
                    && code.lang.as_deref() == Some("math")
                    && (source.trim_end().ends_with("```")
                        || source.trim_end().ends_with("~~~")) =>
            {
                &code.value
            }
            Node::InlineMath(math) if !self.block => {
                if !source.starts_with("$$") {
                    let inner = source.strip_prefix('$')?.strip_suffix('$')?;
                    let end = node.position()?.end.offset;
                    // Keep prose, currency pairs, and shell variables literal.
                    if inner.trim() != inner
                        || inner.contains(['\n', '\r', '`'])
                        || inner.contains("://")
                        || inner.starts_with(',')
                        || inner.ends_with(',')
                            && cx
                                .source()
                                .get(end..)?
                                .starts_with(|c: char| !c.is_whitespace() && !".,;:)]}".contains(c))
                        || cx
                            .source()
                            .get(end..)?
                            .starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
                    {
                        return None;
                    }
                }
                &math.value
            }
            _ => return None,
        };
        let tex = tex.trim();
        if tex.is_empty() || tex.len() > 2048 || tex.starts_with("<math") {
            return None;
        }
        let equation = Equation {
            tex: tex.to_owned(),
            drawn: OnceLock::new(),
        };
        Some(
            MarkdownNode::new(self.name().to_owned(), equation)
                .text(source.to_owned())
                .markdown(source.to_owned())
                .accessibility_label(tex.to_owned()),
        )
    }

    fn render_inline(
        &self,
        node: &MarkdownNode,
        context: &InlineRenderContext,
        _: &mut Window,
        _: &mut App,
    ) -> Option<InlineElement> {
        let drawing = self.drawing(node)?;
        let em = unscale_px(context.font_size()) * 1.21;
        Some(InlineElement::new(drawing.element(em)).with_baseline(px(drawing.baseline * em)))
    }

    fn render(&self, node: &MarkdownNode, window: &mut Window, _: &mut App) -> impl IntoElement {
        let view = row()
            .id((
                "display-equation",
                node.source_range().map_or(0, |span| span.start),
            ))
            .w_full()
            .overflow_x_scroll()
            .py(px(10.));
        match self.drawing(node) {
            Some(drawing) => view.child(row().min_w_full().flex_none().justify_center().child(
                drawing.element(
                    unscale_px(window.text_style().font_size.to_pixels(window.rem_size())) * 1.21,
                ),
            )),
            None => view.child(node.as_text().to_owned()),
        }
    }
}
