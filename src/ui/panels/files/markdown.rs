use super::*;
use crate::ui::chat::CodeExamples;
use kit::base::{TextView, TextViewStyle};
use kit::component::text::{
    MarkdownExtensions, MarkdownNode, MarkdownParseContext, MarkdownPlugin, markdown_ast,
};
use std::path::Component;

pub(in crate::ui::panels) fn supported(path: &Path) -> bool {
    path.extension()
        .and_then(|s| s.to_str())
        .is_some_and(|ext| {
            ["md", "markdown", "mdx", "mdown", "mkd"]
                .iter()
                .any(|x| ext.eq_ignore_ascii_case(x))
        })
}

// Resolve against the source file on the server. A local client may have
// completely different files at the same paths. The workspace reader also
// canonicalizes the result before opening it to check symlink containment.
fn relative_file(source: &Path, url: &str) -> Option<PathBuf> {
    let raw = url.split(['?', '#']).next()?;
    let decoded = percent_encoding::percent_decode_str(raw)
        .decode_utf8()
        .ok()?;
    if decoded.is_empty() || decoded.contains(['\0', ':', '\\']) {
        return None;
    }
    let mut path = source.parent()?.to_owned();
    for part in Path::new(decoded.as_ref()).components() {
        match part {
            Component::Normal(name) => path.push(name),
            Component::CurDir => {}
            Component::ParentDir if path.pop() => {}
            _ => return None,
        }
    }
    path.file_name()?;
    Some(path)
}

#[derive(Clone)]
struct FileLinks {
    view: WeakEntity<Workspace>,
    source: PathBuf,
    thread: Option<Id>,
}

impl FileLinks {
    fn open(&self, path: PathBuf, cx: &mut App) {
        let _ = self.view.update(cx, |this, cx| {
            if this.selected == self.thread
                && this
                    .selected
                    .and_then(|id| this.docs.get(&id))
                    .is_some_and(|d| d.path == self.source)
            {
                this.panel_state.files.follow_link = Some(path.clone());
                this.choose_file(path, false, cx);
            }
        });
    }
}

impl MarkdownPlugin for FileLinks {
    fn name(&self) -> &str {
        "project-file"
    }

    fn parse(
        &self,
        node: &markdown_ast::Node,
        cx: &MarkdownParseContext<'_>,
    ) -> Option<MarkdownNode> {
        let markdown_ast::Node::Link(link) = node else {
            return None;
        };
        let path = relative_file(&self.source, &link.url)?;
        let label = node.to_string();
        if label.chars().count() > 60 {
            return None;
        }
        let filename = path.file_name()?.to_string_lossy().into_owned();
        let display = if label.is_empty() || label == link.url {
            filename
        } else {
            label
        };
        Some(
            MarkdownNode::new(self.name().to_owned(), path)
                .text(display)
                .markdown(cx.node_source(node)?.to_owned()),
        )
    }

    fn render(&self, node: &MarkdownNode, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let path = node.data::<PathBuf>().expect("project-file node").clone();
        let hint = path.display().to_string();
        let links = self.clone();
        let dark = Theme::global(cx).is_dark();
        row()
            .id((
                "project-link",
                node.source_range().map_or(0, |span| span.start),
            ))
            .gap(px(3.))
            .cursor_pointer()
            .text_size(px(14.))
            .line_height(px(23.))
            .max_w_full()
            .child(file_icon(&path, 14., dark))
            .child(
                div()
                    .truncate()
                    .text_color(rgb(if dark { 0x00bbef } else { 0x0075ad }))
                    .hover(|s| s.underline())
                    .child(node.as_text().to_owned()),
            )
            .tooltip(move |window, cx| Tooltip::new(hint.clone()).build(window, cx))
            .on_click(move |_, _, cx| links.open(path.clone(), cx))
    }
}

// Preserve UTF-8 byte offsets so clicking a task maps to its original
// marker even if a YAML field contains multibyte characters.
fn without_frontmatter(text: SharedString) -> SharedString {
    let mut lines = text.split_inclusive(['\r', '\n']);
    let Some(first) = lines.next() else {
        return text;
    };
    if first.trim_start_matches('\u{feff}').trim_end() != "---" {
        return text;
    }
    let mut end = first.len();
    for line in lines {
        end += line.len();
        if matches!(line.trim_end(), "---" | "...") {
            let mut masked = String::with_capacity(text.len());
            masked.extend(text.as_bytes()[..end].iter().map(|&ch| match ch {
                b'\n' | b'\r' => ch as char,
                _ => ' ',
            }));
            masked.push_str(&text[end..]);
            return masked.into();
        }
    }
    text
}

pub(super) struct Preview {
    pub(super) path: PathBuf,
    math_enabled: bool,
    source: SharedString,
    formatted: SharedString,
    inserted_math: std::sync::Arc<[usize]>,
}

pub(super) fn preview(
    doc: &Document,
    content: SharedString,
    math: crate::ui::math::Math,
    wrap: bool,
    thread: Option<Id>,
    cache: &std::cell::RefCell<Option<Preview>>,
    cx: &Context<Workspace>,
) -> TextView {
    let links = FileLinks {
        view: cx.weak_entity(),
        source: doc.path.clone(),
        thread,
    };
    let read_only = doc.path.is_absolute();
    let editor = doc.editor.downgrade();
    let view = cx.weak_entity();
    let theme = Theme::global(cx);
    let heading = theme.foreground;
    let mut cache = cache.borrow_mut();
    if cache.as_ref().is_none_or(|entry| {
        entry.path != doc.path || entry.source != content || entry.math_enabled != math.enabled()
    }) {
        let (formatted, extra) = math.mapped_source(without_frontmatter(content.clone()));
        *cache = Some(Preview {
            path: doc.path.clone(),
            math_enabled: math.enabled(),
            source: content.clone(),
            formatted,
            inserted_math: extra.into(),
        });
    }
    let preview = cache.as_ref().expect("preview initialized");
    let first = preview
        .formatted
        .trim_start()
        .bytes()
        .take_while(|b| *b == b'#')
        .count();
    let math_offsets = preview.inserted_math.clone();
    TextView::markdown(
        SharedString::from(format!("preview-{}", doc.editor.entity_id())),
        preview.formatted.clone(),
    )
    .on_task_toggle(move |event, window, cx| {
        if read_only {
            return;
        }
        let marker = event.marker_range();
        let extra = math_offsets.partition_point(|offset| *offset < marker.start);
        let marker = marker.start - extra..marker.end - extra;
        if !matches!(content.get(marker.clone()), Some("[ ]" | "[x]" | "[X]")) {
            return;
        }
        let _ = view.update(cx, |this, cx| {
            let Some(doc) = thread
                .filter(|id| Some(*id) == this.selected)
                .and_then(|id| this.docs.get(&id))
            else {
                return;
            };
            if doc.editor.downgrade() != editor || doc.editor.read(cx).value() != content {
                return;
            }
            // A task on a clean preview saves immediately and quietly. Never
            // write other unsaved edits from the source editor as a side effect.
            let clean = !doc.dirty(cx);
            doc.editor.update(cx, |state, cx| {
                state.set_selected_range(marker, cx);
                state.replace(if event.checked() { "[x]" } else { "[ ]" }, window, cx);
                cx.notify();
            });
            if clean && let Some(id) = this.selected {
                this.write_document(id, true, cx);
            }
            cx.notify();
        });
    })
    .selectable(true)
    .style(
        TextViewStyle::default()
            .with_foreground(theme.foreground.opacity(0.88))
            .with_muted_foreground(theme.muted_foreground)
            .with_dark(theme.is_dark())
            .with_link(rgb(0x3165ef).into())
            .with_selection(theme.selection)
            .with_border(theme.border)
            .with_code_background(theme.muted)
            .with_list_style(
                StyleRefinement::default()
                    .min_w(px(20.))
                    .pr(px(4.))
                    .text_color(theme.foreground.opacity(0.88)),
            )
            .with_heading(move |level| {
                // The desktop collapses the previous paragraph margin
                // into a 20px gap. Keep the opening heading flush.
                let style = StyleRefinement::default();
                let style = if level as usize == first {
                    style
                } else {
                    style.pt(px(9.6))
                };
                style
                    .text_color(heading)
                    .line_height(relative(1.3))
                    .text_size(px(match level {
                        1 => 20.,
                        2 => 18.,
                        3 => 16.,
                        _ => 14.,
                    }))
                    .pb(px(10.4))
            }),
    )
    .inline_code_style(
        StyleRefinement::default()
            .bg(rgba(0x88888833))
            .px(px(5.))
            .py(px(2.))
            .rounded(px(3.))
            .text_size(px(12.)),
    )
    .markdown_extensions(
        math.extensions(
            MarkdownExtensions::default()
                .plugin(links.clone())
                .plugin(CodeExamples {
                    chat: None,
                    quote: None,
                    flash: false,
                    owner: doc.editor.entity_id().to_string(),
                    shell: None,
                    wrap,
                    math: math.enabled(),
                })
                .parser_revision(2),
        ),
    )
    .on_link_click(move |url, event, window, cx| {
        if matches!(event, ClickEvent::Mouse(click) if click.up.button == MouseButton::Right) {
            return;
        }
        if url.starts_with("https://") || url.starts_with("http://") || url.starts_with("mailto:") {
            let _ = links
                .view
                .update(cx, |this, cx| this.open_content_url(url, window, cx));
        } else if let Some(path) = relative_file(&links.source, url) {
            links.open(path, cx);
        }
    })
}
