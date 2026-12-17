use super::*;
mod mermaid;
use kit::component::highlighter::FontWeightContent;
use kit::component::input::TextDecoration;
use regex::Regex;
use std::{path::Path, sync::LazyLock};

/// Reuse the source view's field and diagram colors in single-line excerpts.
pub(in crate::ui) fn search_spans(path: &Path, text: &str) -> source::Spans {
    let mut spans = source::Spans::new();
    if files::table_supported(path) {
        files::source_fields(path, text, |range, scope| spans.push((range, scope)));
    } else if files::diagram_supported(path) {
        mermaid::colorize_excerpt(text, |range, scope| spans.push((range, scope)));
    } else {
        return source::spans(path, text);
    }
    spans
}

impl Document {
    pub(super) fn refresh_syntax(&self, cx: &mut App) {
        let marks = supplement(&self.path, &self.editor.read(cx).value(), cx);
        self.syntax.set(marks, cx);
    }
}

// Supplement the scopes that Syntect leaves plain or classifies as
// punctuation. The built-in highlighter still owns all other spans and
// handles large files in the background.
pub(super) fn supplement(path: &Path, text: &str, cx: &App) -> Vec<TextDecoration> {
    if text.len() > 64 * 1024 {
        return Vec::new();
    }
    let theme = &Theme::global(cx).highlight_theme.style;
    let mut marks = Vec::new();
    let mut add = |span, name| {
        let style = if name == "foreground" {
            Some(HighlightStyle {
                color: theme.editor_foreground,
                ..Default::default()
            })
        } else {
            theme.syntax.style(name)
        };
        if let Some(style) = style {
            marks.push(TextDecoration::new(span, style));
        }
    };
    match path.extension().and_then(|ext| ext.to_str()) {
        _ if files::diagram_supported(path) => mermaid::colorize(text, add),
        _ if files::table_supported(path) => files::source_fields(path, text, add),
        Some("css") => {
            // The reference colors property names as variables and literal
            // colors as strings. Leave selectors and comments to Syntect.
            static DECLARATION: LazyLock<Regex> = LazyLock::new(|| {
                Regex::new(r"(?m)(?s:/\*.*?\*/)|(?:^|[;{])[ \t]*([\w-]+)[ \t]*:[ \t]*(#[a-fA-F0-9]{3,8}\b)?[^;{}\n]*[ \t]*(?:$|[;}])").unwrap()
            });
            for cap in DECLARATION.captures_iter(text) {
                if let Some(name) = cap.get(1) {
                    add(name.range(), "property");
                }
                if let Some(color) = cap.get(2) {
                    add(color.range(), "string.special");
                }
            }
        }
        Some("rs") => {
            for (range, scope) in source::rust_macros(text) {
                add(range, scope);
            }
        }
        Some("toml") => {
            static KEY: LazyLock<Regex> = LazyLock::new(|| {
                Regex::new(r"(?m)^[ \t]*(?:\[{1,2}([\w.-]+)\]|([\w.-]+)[ \t]*(=))").unwrap()
            });
            for cap in KEY.captures_iter(text) {
                if let Some(name) = cap.get(1).or_else(|| cap.get(2)) {
                    add(name.range(), "property");
                }
                if let Some(op) = cap.get(3) {
                    add(op.range(), "operator");
                }
            }
        }
        Some("md" | "mdx" | "markdown" | "mdown" | "mkd") if text.len() <= 16 * 1024 => {
            use markdown::mdast::Node;
            let mut options = markdown::ParseOptions::gfm();
            options.constructs.frontmatter = true;
            let Ok(tree) = markdown::to_mdast(text, &options) else {
                return marks;
            };
            let mut nodes = vec![(&tree, false)];
            while let Some((node, in_list)) = nodes.pop() {
                let Some(pos) = node.position() else { continue };
                let span = pos.start.offset..pos.end.offset;
                let source = &text[span.clone()];
                match node {
                    Node::Strong(_) | Node::Emphasis(_) => {
                        let width = if matches!(node, Node::Strong(_)) {
                            2
                        } else {
                            1
                        };
                        add(span.start..span.start + width, "foreground");
                        add(span.end - width..span.end, "foreground");
                    }
                    Node::Heading(_) if source.starts_with('#') => {
                        // Added files can be displayed as an unchanged text
                        // buffer in a diff. Syntect may leave the heading body
                        // unstyled there. Keep link text and inline code intact.
                        let hashes = source.bytes().take_while(|&b| b == b'#').count();
                        add(span.start..span.start + hashes, "title");
                        for child in node.children().into_iter().flatten() {
                            if let Node::Text(text) = child
                                && let Some(pos) = &text.position
                            {
                                add(pos.start.offset..pos.end.offset, "title");
                            }
                        }
                    }
                    Node::Code(code) if code.lang.as_deref() == Some("math") => {
                        if let Some(first) = source.lines().next() {
                            add(span.start..span.start + first.len(), "comment");
                        }
                    }
                    Node::ListItem(item) if item.checked.is_some() => {
                        if let Some(pos) = item.children.first().and_then(|n| n.position()) {
                            add(span.start..pos.start.offset, "foreground");
                        }
                    }
                    Node::Link(link) => {
                        for child in &link.children {
                            if let Some(p) = child.position() {
                                add(p.start.offset..p.end.offset, "link_text");
                            }
                        }
                        continue;
                    }
                    Node::Yaml(_) => {
                        static YAML: LazyLock<Regex> = LazyLock::new(|| {
                            Regex::new(
                                r#"(?m)^[ \t]*([\w.-]+):[ \t]*("[^"\r\n]*"|'[^'\r\n]*'|[^\r\n]*)"#,
                            )
                            .unwrap()
                        });
                        for (offset, _) in source.match_indices("---") {
                            if (offset == 0 || source[..offset].ends_with('\n'))
                                && source[offset + 3..]
                                    .lines()
                                    .next()
                                    .is_none_or(|s| s.trim().is_empty())
                            {
                                add(span.start + offset..span.start + offset + 3, "keyword");
                            }
                        }
                        for cap in YAML.captures_iter(source) {
                            let key = cap.get(1).unwrap();
                            add(span.start + key.start()..span.start + key.end(), "property");
                            let value = cap.get(2).unwrap();
                            let scalar = value.as_str();
                            if scalar.is_empty()
                                || scalar.starts_with(['[', '{', '|', '>', '#', '&', '*', '!'])
                            {
                                continue;
                            }
                            let scalar = if scalar.starts_with(['"', '\'']) {
                                scalar
                            } else {
                                scalar
                                    .split_once(" #")
                                    .map_or(scalar, |(before, _)| before)
                                    .trim_end()
                            };
                            let scope = match scalar {
                                "true" | "false" => "boolean",
                                "null" | "~" => "constant",
                                _ if scalar.parse::<f64>().is_ok() => "number",
                                _ => "string",
                            };
                            let start = span.start + value.start();
                            add(start..start + scalar.len(), scope);
                        }
                    }
                    Node::Text(_) if in_list => add(span, "foreground"),
                    _ => {}
                }
                let in_list = in_list || matches!(node, Node::ListItem(_));
                if let Some(children) = node.children() {
                    nodes.extend(children.iter().map(|child| (child, in_list)));
                }
            }
        }
        _ => {}
    }
    marks
}

impl Workspace {
    pub(in crate::ui) fn code_font(&self) -> &str {
        let fallback = if cfg!(target_os = "macos") {
            "Menlo"
        } else {
            "Liberation Mono"
        };
        self.preference("code-font", fallback)
    }

    pub(in crate::ui) fn code_size(&self) -> f32 {
        self.preference("code-size", "13")
            .parse::<f32>()
            .ok()
            .filter(|size| size.is_finite())
            .unwrap_or(13.)
            .clamp(10., 18.)
    }

    pub(in crate::ui) fn code_line_height(&self) -> f32 {
        (self.code_size() * 1.5).round()
    }

    pub(super) fn toggle_code_wrap(&mut self) {
        let wrap = !self.pref_on("word-wrap", true);
        self.state
            .options
            .preferences
            .insert("word-wrap".into(), wrap.to_string());
        self.save_settings();
    }

    pub(in crate::ui) fn apply_syntax_theme(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let wrap = self.pref_on("word-wrap", true);
        if self.panel_state.files.wrap != Some(wrap) {
            self.panel_state.files.wrap = Some(wrap);
            for doc in self.docs.values() {
                doc.editor
                    .update(cx, |ed, cx| ed.set_soft_wrap(wrap, window, cx));
            }
        }
        // GPUI resolves syntax and diff measurements from the application
        // theme. Theme::change also replaces the highlighter on mode changes.
        let theme = Theme::global(cx);
        let light = theme.mode == ThemeMode::Light;
        let external = self.panel == Some(Panel::Document)
            && self.displayed_file_path().is_some_and(Path::is_absolute);
        let name = match (light, external) {
            (true, false) => "G3 Code Light",
            (false, false) => "G3 Code Dark",
            (true, true) => "G3 Code Light Preview",
            (false, true) => "G3 Code Dark Preview",
        };
        let size = px(self.code_size());
        let family = self.code_font();
        if theme.highlight_theme.name == name
            && theme.mono_font_size == size
            && theme.mono_font_family.as_str() == family
        {
            return;
        }
        let theme = Theme::global_mut(cx);
        #[cfg(target_os = "linux")]
        if !light {
            theme.selection = rgb(0x00349e).into();
        }
        theme.mono_font_family = family.to_owned().into();
        theme.mono_font_size = size;
        if theme.highlight_theme.name == name {
            return;
        }
        let highlight = std::sync::Arc::make_mut(&mut theme.highlight_theme);
        highlight.name = name.into();
        let style = &mut highlight.style;
        let color = |dark, day| Some(Hsla::from(rgb(if light { day } else { dark })));
        style.editor_background = color(0x101010, 0xfafafa);
        style.editor_gutter_background = style.editor_background;
        style.editor_active_line = color(0x1a232e, 0xe7f1ff);
        style.editor_foreground = color(0xfafafa, 0x171717);
        style.editor_line_number = color(0xa1a1a1, 0x666666);
        style.editor_active_line_number = color(0x69b1ff, 0x00609f);
        if external {
            style.editor_active_line = style.editor_background;
            style.editor_active_line_number = style.editor_line_number;
        }

        // Map the upstream readable syntax palettes to the scopes GPUI
        // receives from Syntect. The bundled base themes both define keyword.
        let s = &mut style.syntax;
        let Some(base) = s.keyword.or(s.string) else {
            return;
        };
        let ink = |dark, day| {
            let mut token = base;
            token.color = color(dark, day);
            token.font_weight = None;
            token.font_style = None;
            Some(token)
        };
        s.comment = ink(0x737373, 0x5c5c5c);
        s.comment_doc = s.comment;
        s.hint = s.comment;
        s.string = ink(0x5ecc71, 0x106a2b);
        s.text_literal = s.string;
        s.text_code_span = s.string;
        s.string_escape = ink(0x61d5c0, 0x0b685b);
        s.string_special = s.string_escape;
        s.string_regex = ink(0x64d1db, 0x0d6971);
        s.constant = ink(0xffd452, 0x735b02);
        s.string_special_symbol = s.constant;
        s.variant = s.constant;
        s.number = ink(0x68cdf2, 0x0b5267);
        s.boolean = s.number;
        s.keyword = ink(0xff678d, 0xb12251);
        s.preproc = s.keyword;
        s.punctuation_special = s.keyword;
        s.link_uri = s.keyword;
        s.operator = ink(0x08c0ef, 0x006781);
        s.function = ink(0x9d6afb, 0x693acf);
        s.type_ = ink(0xd568ea, 0x912ba7);
        s.constructor = s.type_;
        s.enum_ = s.type_;
        s.variable = ink(0xffa359, 0x8f4e17);
        s.property = s.variable;
        s.variable_special = ink(0xffab16, 0x7e540e);
        s.label = s.variable_special;
        s.link_text = ink(0x009fff, 0x00609f);
        s.primary = s.link_text;
        s.tag = ink(0xff855e, 0xa43d23);
        s.title = s.tag.map(|mut token| {
            token.font_weight = Some(FontWeightContent::Bold);
            token
        });
        s.attribute = ink(0x60d199, 0x0e6944);
        s.punctuation = ink(0x636363, 0x4b4b4b);
        s.punctuation_bracket = s.punctuation;
        s.punctuation_delimiter = s.punctuation;
        s.punctuation_list_marker = s.punctuation;
        for doc in self.docs.values() {
            doc.refresh_syntax(cx);
        }
        self.panel_state.diff.refresh_syntax(cx);
    }
}
