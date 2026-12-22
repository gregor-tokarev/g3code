use super::*;
use crate::ui::chat::CodeExamples;
use kit::base::{TextView, TextViewStyle};
use kit::component::text::{
    MarkdownExtensions, MarkdownNode, MarkdownParseContext, MarkdownPlugin, markdown_ast,
};
use std::{path::Component, rc::Rc, sync::Arc};

pub(in crate::ui) fn supported(path: &Path) -> bool {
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

enum InlineDiagramStatus {
    Loading,
    Ready(Arc<diagram::Drawing>),
    Error,
}

struct InlineDiagramState {
    source: SharedString,
    theme_sig: Option<(bool, u32, u32, u32, u32)>,
    width: u32,
    job_id: Id,
    status: InlineDiagramStatus,
    bg: Option<Rgba>,
    show_source: bool,
    copied: Option<std::time::Instant>,
    bounds: Rc<std::cell::Cell<Bounds<Pixels>>>,
    task: Option<Task<()>>,
}

impl Default for InlineDiagramState {
    fn default() -> Self {
        Self {
            source: SharedString::default(),
            theme_sig: None,
            width: 0,
            job_id: Id::nil(),
            status: InlineDiagramStatus::Loading,
            bg: None,
            show_source: false,
            copied: None,
            bounds: Rc::new(std::cell::Cell::new(Bounds::default())),
            task: None,
        }
    }
}

#[derive(Clone)]
struct MermaidBlocks {
    view: WeakEntity<Workspace>,
    owner: String,
    wrap: bool,
}

impl MarkdownPlugin for MermaidBlocks {
    fn is_block(&self) -> bool {
        true
    }

    fn name(&self) -> &str {
        "markdown-mermaid"
    }

    fn parse(
        &self,
        node: &markdown_ast::Node,
        cx: &MarkdownParseContext<'_>,
    ) -> Option<MarkdownNode> {
        let markdown_ast::Node::Code(code) = node else {
            return None;
        };
        let is_mermaid = code.lang.as_deref().is_some_and(|lang| {
            lang.eq_ignore_ascii_case("mermaid") || lang.eq_ignore_ascii_case("mmd")
        });
        if !is_mermaid || code.value.trim().is_empty() || diagram::is_unsafe(&code.value) {
            return None;
        }
        let source = cx.node_source(node)?;
        Some(
            MarkdownNode::new(self.name().to_owned(), ())
                .text(code.value.clone())
                .markdown(source.to_owned()),
        )
    }

    fn render(&self, node: &MarkdownNode, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let start = node.source_range().map_or(0, |span| span.start);
        let id = format!("md-mermaid-{}-{start}", self.owner);
        let state = window.use_keyed_state(id.clone(), cx, |_, _| InlineDiagramState::default());
        let theme = Theme::global(cx);
        let dark = theme.is_dark();
        let theme_sig = diagram::theme_signature(theme);
        let fallback_palette = diagram::palette_from_theme(theme);
        let source = SharedString::from(node.as_text().to_owned());
        let measured = unscale_px(state.read(cx).bounds.get().size.width);
        let available = if measured > 64. {
            (measured - 24.).round().clamp(160., 848.) as u32
        } else {
            760
        };
        let (changed, resized) = {
            let current = state.read(cx);
            let changed = current.source != source || current.theme_sig != Some(theme_sig);
            let resized = !changed
                && measured > 64.
                && !matches!(
                    current.status,
                    InlineDiagramStatus::Loading | InlineDiagramStatus::Error
                )
                && current.width.abs_diff(available) >= 96;
            (changed, resized)
        };
        if changed || resized {
            let job_id = Id::new_v4();
            let workspace = self.view.clone();
            let render_source = source.clone();
            let debounce = !changed;
            state.update(cx, |s, cx| {
                s.source = source.clone();
                s.theme_sig = Some(theme_sig);
                s.width = available;
                s.job_id = job_id;
                if changed {
                    s.status = InlineDiagramStatus::Loading;
                }
                s.task = Some(cx.spawn(async move |weak, cx| {
                    if debounce {
                        cx.background_executor()
                            .timer(std::time::Duration::from_millis(110))
                            .await;
                    }
                    let (renderer, palette, dark, bg) = workspace
                        .update(cx, |this, _| {
                            (
                                this.panel_state.files.diagram_renderer.clone(),
                                this.diagram_palette(),
                                !this.state.options.light,
                                Some(this.bg()),
                            )
                        })
                        .unwrap_or_else(|_| {
                            (diagram::fallback_renderer(), fallback_palette, dark, None)
                        });
                    let generation = diagram::next_render_generation();
                    let result = diagram::render_drawing(
                        renderer.clone(),
                        render_source,
                        dark,
                        palette,
                        available,
                    )
                    .await;
                    let _ = weak.update(cx, |s, cx| {
                        if s.job_id != job_id {
                            return;
                        }
                        s.bg = bg;
                        s.status = match result {
                            Ok(drawing) => InlineDiagramStatus::Ready(Arc::new(drawing)),
                            Err(_) => InlineDiagramStatus::Error,
                        };
                        cx.notify();
                    });
                    let _ = workspace.update(cx, |_, cx| cx.notify());
                    cx.background_executor()
                        .timer(std::time::Duration::from_secs(6))
                        .await;
                    if diagram::is_latest_render(generation) {
                        renderer.lock().await.close().await;
                    }
                }));
            });
        }
        let (drawing, is_error, bg, show_source, copied, bounds) = {
            let current = state.read(cx);
            let drawing = match &current.status {
                InlineDiagramStatus::Ready(image) => Some(image.clone()),
                _ => None,
            };
            let is_error = matches!(current.status, InlineDiagramStatus::Error);
            (
                drawing,
                is_error,
                current.bg,
                current.show_source,
                current.copied.is_some(),
                current.bounds.clone(),
            )
        };
        let theme = Theme::global(cx);
        if is_error {
            return div()
                .w_full()
                .min_w_0()
                .child(
                    TextView::markdown(
                        SharedString::from(format!("{id}-fallback")),
                        SharedString::from(node.as_markdown().to_owned()),
                    )
                    .selectable(true)
                    .style(
                        TextViewStyle::default()
                            .with_foreground(theme.foreground.opacity(0.88))
                            .with_muted_foreground(theme.muted_foreground)
                            .with_dark(dark)
                            .with_selection(theme.selection)
                            .with_border(theme.border)
                            .with_code_background(theme.muted),
                    )
                    .markdown_extensions(
                        MarkdownExtensions::default()
                            .plugin(CodeExamples {
                                chat: None,
                                quote: None,
                                flash: false,
                                owner: format!("{id}-code"),
                                shell: None,
                                wrap: self.wrap,
                                math: false,
                            })
                            .parser_revision(2),
                    ),
                )
                .into_any_element();
        }
        let header_bg = rgb(if dark { 0x090909 } else { 0xfafafa });
        let btn_hover = rgb(if dark { 0x161616 } else { 0xf0f0f2 });
        let border_color = rgb(if dark { 0x232323 } else { 0xebebed });
        let label_color = rgb(if dark { 0xb7b7b7 } else { 0x5b5b5d });
        let muted = theme.muted_foreground;
        let card_bg = bg.map(Hsla::from).unwrap_or(theme.background);
        let mono_family = theme.mono_font_family.clone();
        let mono_size = theme.mono_font_size;
        let fg = theme.foreground;

        let toggle_state = state.clone();
        let workspace_toggle = self.view.clone();
        let copy_state = state.clone();
        let workspace_copy = self.view.clone();
        let copy_source = source.clone();

        let mut header = row()
            .h(px(30.))
            .pl(px(12.))
            .pr(px(6.))
            .gap(px(2.))
            .items_center()
            .bg(header_bg)
            .border_b_1()
            .border_color(border_color)
            .child(
                div()
                    .font_family(mono_family.clone())
                    .text_size(px(11.))
                    .text_color(label_color)
                    .child("mermaid"),
            )
            .child(spacer());

        if drawing.is_some() {
            let toggle_tip = if show_source {
                "Show rendered diagram"
            } else {
                "Show Mermaid source"
            };
            header = header.child(
                row()
                    .id(SharedString::from(format!("{id}-toggle")))
                    .size(px(24.))
                    .justify_center()
                    .rounded(px(6.))
                    .cursor_pointer()
                    .hover(move |s| s.bg(btn_hover))
                    .tooltip(move |window, cx| Tooltip::new(toggle_tip).build(window, cx))
                    .child(
                        icon(if show_source { "eye" } else { "code-xml" })
                            .size(px(13.))
                            .text_color(muted),
                    )
                    .on_mouse_down(MouseButton::Left, |_, window, cx| {
                        window.prevent_default();
                        cx.stop_propagation();
                    })
                    .on_click(move |_, _, cx| {
                        toggle_state.update(cx, |s, cx| {
                            s.show_source = !s.show_source;
                            cx.notify();
                        });
                        let _ = workspace_toggle.update(cx, |_, cx| cx.notify());
                    }),
            );
        }

        if let Some(image) = drawing.as_ref().filter(|_| !show_source) {
            let expand_path = image.path.clone();
            let workspace_expand = self.view.clone();
            header = header.child(
                row()
                    .id(SharedString::from(format!("{id}-expand")))
                    .size(px(24.))
                    .justify_center()
                    .rounded(px(6.))
                    .cursor_pointer()
                    .hover(move |s| s.bg(btn_hover))
                    .tooltip(|window, cx| Tooltip::new("Expand diagram").build(window, cx))
                    .child(icon("maximize-2").size(px(13.)).text_color(muted))
                    .on_mouse_down(MouseButton::Left, |_, window, cx| {
                        window.prevent_default();
                        cx.stop_propagation();
                    })
                    .on_click(move |_, window, cx| {
                        let _ = workspace_expand.update(cx, |this, cx| {
                            this.open_image(expand_path.clone(), None, window, cx);
                            if let Some(media) = &mut this.media {
                                media.set_diagram();
                            }
                            cx.notify();
                        });
                    }),
            );
        }

        let copy_tip = if copied { "Copied" } else { "Copy code" };
        header = header.child(
            row()
                .id(SharedString::from(format!("{id}-copy")))
                .size(px(24.))
                .justify_center()
                .rounded(px(6.))
                .cursor_pointer()
                .hover(move |s| s.bg(btn_hover))
                .tooltip(move |window, cx| Tooltip::new(copy_tip).build(window, cx))
                .child(
                    icon(if copied { "check" } else { "copy" })
                        .size(px(13.))
                        .text_color(muted),
                )
                .on_mouse_down(MouseButton::Left, |_, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                })
                .on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(copy_source.to_string()));
                    let now = std::time::Instant::now();
                    let workspace_done = workspace_copy.clone();
                    copy_state.update(cx, |s, cx| {
                        s.copied = Some(now);
                        cx.notify();
                        cx.spawn(async move |weak, cx| {
                            cx.background_executor()
                                .timer(std::time::Duration::from_millis(1200))
                                .await;
                            let _ = weak.update(cx, |s, cx| {
                                if s.copied == Some(now) {
                                    s.copied = None;
                                    cx.notify();
                                }
                            });
                            let _ = workspace_done.update(cx, |_, cx| cx.notify());
                        })
                        .detach();
                    });
                    let _ = workspace_copy.update(cx, |_, cx| cx.notify());
                }),
        );

        let body: AnyElement = if show_source {
            div()
                .id(SharedString::from(format!("{id}-source")))
                .w_full()
                .overflow_x_scroll()
                .bg(header_bg)
                .px(px(14.))
                .py(px(12.))
                .font_family(mono_family)
                .text_size(mono_size)
                .line_height(mono_size * 1.375)
                .text_color(fg)
                .child(source)
                .into_any_element()
        } else if let Some(image) = drawing {
            let scale = (available as f32 / image.width).clamp(0.001, 1.);
            let image_path = image.path.clone();
            let workspace_click = self.view.clone();
            row()
                .id(SharedString::from(format!("{id}-image")))
                .w_full()
                .justify_center()
                .p(px(12.))
                .cursor_pointer()
                .child(
                    img(image.path.clone())
                        .w(px(image.width * scale))
                        .h(px(image.height * scale)),
                )
                .on_click(move |_, window, cx| {
                    let _ = workspace_click.update(cx, |this, cx| {
                        this.open_image(image_path.clone(), None, window, cx);
                        if let Some(media) = &mut this.media {
                            media.set_diagram();
                        }
                        cx.notify();
                    });
                })
                .into_any_element()
        } else {
            row()
                .w_full()
                .h(px(72.))
                .justify_center()
                .items_center()
                .text_size(px(12.))
                .text_color(muted)
                .child("Rendering diagram…")
                .into_any_element()
        };

        col()
            .id(SharedString::from(id))
            .relative()
            .my(px(4.))
            .w_full()
            .min_w_0()
            .overflow_hidden()
            .rounded(px(8.))
            .border_1()
            .border_color(border_color)
            .bg(card_bg)
            .child(crate::ui::chat::capture_bounds(&bounds))
            .child(header)
            .child(body)
            .into_any_element()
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
            if !this.can_edit_document(doc)
                || doc.editor.downgrade() != editor
                || doc.editor.read(cx).value() != content
            {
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
                .plugin(MermaidBlocks {
                    view: cx.weak_entity(),
                    owner: doc.editor.entity_id().to_string(),
                    wrap,
                })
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
