use super::*;
use kit::base::text::{CaretAffinity, TextViewState};
use kit::component::text::{
    InlineElement, InlineRenderContext, MarkdownNode, MarkdownParseContext, MarkdownPlugin,
    markdown_ast::Node,
};
use std::path::{Component, Path};
use std::sync::Arc;

// GPUI treats each custom inline object as one selectable box. Put just
// the icon in that box so the label still wraps and copies as a real link.
const ICON: &str = "[]()\u{200b}";
const BREAK: char = '\u{200b}';
const OBJECT: &str = "\u{2063}\u{2060}";
const BARE: char = '\u{2062}';

// Custom objects require a nonempty text fallback. Discard the invisible
// fallback on copy, including the extra Markdown around a bare GFM URL.
pub(super) fn plain(text: &str) -> String {
    // GPUI copies the original source of paragraphs fully inside a range,
    // but reconstructs the selected part of the first and last paragraphs.
    let text = text.replace(ICON, "");
    let Some((head, rest)) = text.split_once(OBJECT) else {
        return text;
    };
    let mut output = head.to_owned();
    for part in rest.split(OBJECT) {
        let bare = part.starts_with(BARE);
        let part = part.strip_prefix(BARE).unwrap_or(part);
        let body = part.strip_prefix(BREAK).unwrap_or(part);
        if !bare {
            output.push_str(body);
            continue;
        }
        if let Some((label, dest)) = body.strip_prefix('[').and_then(|s| s.split_once("]("))
            && let Some(tail) = dest.strip_prefix(label).and_then(|s| s.strip_prefix(')'))
        {
            output.push_str(label);
            output.push_str(tail);
        } else {
            output.push_str(body);
        }
    }
    output
}

pub(super) fn color(theme: &Theme) -> Hsla {
    rgb(if theme.is_dark() { 0x50a2ff } else { 0x155dfc }).into()
}

#[derive(Clone)]
pub(super) struct Links {
    pub source: SharedString,
    // Positions in the displayed source, excluding any original empty
    // links. Only entries recorded here become clickable globes.
    icons: Arc<HashMap<usize, Target>>,
    inserted: Arc<[usize]>,
}

struct Target {
    url: SharedString,
    end: usize,
    bare: bool,
}

struct LocalFile {
    path: PathBuf,
    name: SharedString,
    caption: Option<SharedString>,
}

struct FileHint {
    bounds: Bounds<Pixels>,
    label: SharedString,
}

fn activates(event: &ClickEvent, window: &mut Window, cx: &mut App) -> bool {
    match event {
        ClickEvent::Keyboard(key) => matches!(key.button, gpui::KeyboardButton::Enter),
        ClickEvent::Mouse(click) if click.up.button == MouseButton::Left => {
            !kit::base::TextSelection::has_selection(window, cx)
        }
        _ => false,
    }
}

fn link_outline(bounds: Bounds<Pixels>, color: Hsla, window: &mut Window) {
    let mut bounds = bounds;
    let trim = (bounds.size.height * 0.14).round();
    bounds.origin.y += trim;
    bounds.size.height -= trim * 2.;
    window.paint_quad(
        gpui::outline(bounds, color, Default::default())
            .border_widths(px(2.))
            .corner_radii(px(3.)),
    );
}

fn link_button(id: ElementId, window: &mut Window, cx: &App) -> (Stateful<Div>, bool, bool) {
    let (focus, outlined) = local_focus(id.clone(), window, cx);
    let button = row().id(id).track_focus(&focus.tab_stop(true));
    let (button, show) = keyboard_hint(button, outlined, false, window);
    (button, outlined, show)
}

fn file_card(label: SharedString, window: &Window, cx: &App) -> Div {
    hint_card(label, cx)
        .max_w((window.viewport_size().width - px(10.)).min(px(480.)))
        .font_family(Theme::global(cx).mono_font_family.clone())
        .text_size(px(11.))
        .line_height(px(18.))
}

impl Render for FileHint {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        anchored()
            .anchor(Anchor::BottomCenter)
            .attach(self.bounds, Anchor::TopCenter)
            .snap_to_window_with_margin(px(5.))
            .child(file_card(self.label.clone(), window, cx))
    }
}

impl LocalFile {
    // A reply may name a file in the project. Leave other URI schemes,
    // absolute paths and parent directories to the regular link handler.
    fn parse(link: &markdown::mdast::Link) -> Option<Self> {
        let label = match link.children.as_slice() {
            [Node::Text(label)] => &label.value,
            [Node::InlineCode(label)] => &label.value,
            _ => return None,
        };
        let decoded = percent_encoding::percent_decode_str(&link.url)
            .decode_utf8()
            .ok()?;
        let relative = decoded.strip_prefix("./").unwrap_or(&decoded);
        if relative.contains([':', '?', '#', '\\'])
            || relative.chars().any(char::is_control)
            || relative.ends_with('/')
        {
            return None;
        }
        let path = Path::new(relative);
        if path.extension().is_none()
            || !path
                .components()
                .all(|part| matches!(part, Component::Normal(_)))
        {
            return None;
        }
        let name = path.file_name()?.to_str()?;
        let caption =
            (!label.is_empty() && label != name && label != relative && label != &link.url)
                .then(|| SharedString::from(label.clone()));
        Some(Self {
            name: name.to_owned().into(),
            path: path.to_owned(),
            caption,
        })
    }

    fn text(&self) -> SharedString {
        match &self.caption {
            Some(label) => format!("{label} {}", self.name).into(),
            None => self.name.clone(),
        }
    }

    fn render(
        &self,
        span: std::ops::Range<usize>,
        context: &InlineRenderContext,
        links: &Globes,
        window: &mut Window,
        cx: &App,
    ) -> InlineElement {
        let size = context.font_size();
        let dark = Theme::global(cx).is_dark();
        let workspace = links.workspace.clone();
        let tint: Hsla = rgb(if dark { 0x0d9ab4 } else { 0x007595 }).into();
        let selected = links
            .selection
            .as_ref()
            .is_some_and(|r| r.start < span.end && r.end > span.start);
        let id = ElementId::from(("chat-local-file", span.start));
        let (button, outlined, show) = link_button(id, window, cx);
        let ink = match (selected, dark) {
            (true, true) => rgb(0xffffff).into(),
            (true, false) => context.text_style().color,
            (false, _) => tint,
        };
        let button = button
            .group("chat-file-link")
            .aria_label(self.name.clone())
            .h(context.line_height())
            .max_w(px(288.))
            .cursor_pointer()
            .gap(px(2.))
            .text_color(ink)
            .child(
                row()
                    .h_full()
                    .when_some(links.surface, |s, bg| s.bg(bg))
                    .child(panels::file_icon(&self.path, unscale_px(size), dark)),
            )
            .when(outlined, |s| {
                s.child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, _, window, _| link_outline(bounds, tint, window),
                    )
                    .absolute()
                    .inset_0(),
                )
            })
            .child(div().min_w_0().truncate().child(self.name.clone()))
            // The filename remains underlined throughout selection. Its
            // icon and any tooltip sit outside the underline.
            .child(
                div()
                    .absolute()
                    .left(size + px(2.))
                    .right_0()
                    .bottom(px(2.))
                    .h(px(1.))
                    .bg(ink)
                    .when(!selected, |s| {
                        s.invisible().group_hover("chat-file-link", |s| s.visible())
                    }),
            );
        let hint = self.path.clone();
        let root = workspace.upgrade().and_then(|entity| {
            let owner = entity.read(cx);
            (!owner.client.remote)
                .then(|| owner.current().map(|thread| thread.cwd.clone()))
                .flatten()
        });
        let path = self.path.clone();
        let label = move || -> SharedString {
            let Some(root) = root.as_ref() else {
                return hint.display().to_string().into();
            };
            let file = root.join(&hint);
            if let Ok(local) = file.canonicalize()
                && local.starts_with(root)
                && let Ok(info) = local.metadata()
                && info.is_file()
            {
                format!(
                    "{} · {} KB",
                    file.display(),
                    info.len().div_ceil(1024).max(1)
                )
                .into()
            } else {
                file.display().to_string().into()
            }
        };
        let bounds = Default::default();
        let button = button
            .relative()
            .child(capture_bounds(&bounds))
            .when(show, |s| {
                s.child(
                    deferred(
                        div().absolute().left(relative(0.5)).top(px(0.)).child(
                            anchored()
                                .anchor(Anchor::BottomCenter)
                                .snap_to_window_with_margin(px(5.))
                                .child(file_card(label(), window, cx)),
                        ),
                    )
                    .priority(6),
                )
            })
            .tooltip(move |_, cx| {
                cx.new(|_| FileHint {
                    bounds: bounds.get(),
                    label: label(),
                })
                .into()
            })
            .on_click(move |event, window, cx| {
                if !activates(event, window, cx) {
                    return;
                }
                let _ = workspace.update(cx, |this, cx| {
                    if let Some(thread) = this.selected
                        && this.guard_document(thread, window, cx)
                    {
                        this.choose_file(path.clone(), false, cx);
                    }
                });
            });
        InlineElement::new(
            row()
                .h(context.line_height())
                .gap(px(4.))
                .when_some(self.caption.clone(), |s, label| s.child(label))
                .child(button),
        )
    }
}

impl Links {
    pub fn new(source: &SharedString, math: bool) -> Self {
        let original = || Self {
            source: source.clone(),
            icons: Default::default(),
            inserted: Default::default(),
        };
        if source.len() > 512 * 1024 || !source.contains("://") {
            return original();
        }
        let Ok(Ok(root)) = std::panic::catch_unwind(|| {
            let mut options = markdown::ParseOptions::gfm();
            options.constructs.math_text = math;
            options.constructs.math_flow = math;
            markdown::to_mdast(source, &options)
        }) else {
            return original();
        };
        let mut nodes = vec![&root];
        let mut icons = HashMap::new();
        let mut output = String::new();
        let mut inserted = Vec::new();
        let mut cursor = 0;
        while let Some(node) = nodes.pop() {
            let Node::Link(link) = node else {
                if let Some(children) = node.children() {
                    nodes.extend(children.iter().rev());
                }
                continue;
            };
            if !link.url.split_once("://").is_some_and(|(scheme, _)| {
                scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")
            }) || link.children.is_empty()
                || link
                    .children
                    .iter()
                    .any(|child| matches!(child, Node::Image(_) | Node::ImageReference(_)))
            {
                continue;
            }
            let Some(pos) = node.position() else { continue };
            let start = pos.start.offset;
            let end = pos.end.offset;
            let raw = &source[start..end];
            if raw.starts_with("www.") {
                continue;
            }
            output.push_str(&source[cursor..start]);
            let at = output.len();
            // An inline element normally sticks to the word after it.
            // The browser permits a break between the globe and label.
            output.push_str(ICON);
            inserted.extend(at..output.len());
            output.push_str(raw);
            icons.insert(
                at,
                Target {
                    url: link.url.clone().into(),
                    end: output.len(),
                    bare: !raw.starts_with(['[', '<']),
                },
            );
            cursor = end;
        }
        if icons.is_empty() {
            return original();
        }
        output.push_str(&source[cursor..]);
        Self {
            source: output.into(),
            icons: Arc::new(icons),
            inserted: inserted.into(),
        }
    }

    // Math formatting may have inserted its own delimiters first.
    pub fn offsets(&self, mut previous: Vec<usize>) -> Vec<usize> {
        if !self.inserted.is_empty() {
            let mut extra = 0;
            for offset in &mut previous {
                while self
                    .inserted
                    .get(extra)
                    .is_some_and(|i| *i <= *offset + extra)
                {
                    extra += 1;
                }
                *offset += extra;
            }
            previous.extend_from_slice(&self.inserted);
            previous.sort_unstable();
        }
        previous
    }

    // Let the selection use the body foreground. The native view styles
    // links by destination, so leave repeated unselected destinations active.
    pub fn selected(&self, selection: Option<&std::ops::Range<usize>>) -> HashSet<SharedString> {
        let mut selected = HashSet::new();
        if let Some(span) = selection {
            let overlaps = |start: usize, end: usize| start < span.end && end > span.start;
            for (&at, target) in self.icons.iter() {
                if overlaps(at, target.end) {
                    selected.insert(target.url.clone());
                }
            }
            for (&at, target) in self.icons.iter() {
                if !overlaps(at, target.end) {
                    selected.remove(&target.url);
                }
            }
        }
        selected
    }

    pub fn plugin(
        &self,
        workspace: WeakEntity<Workspace>,
        view: WeakEntity<TextViewState>,
        surface: Option<Hsla>,
        selection: Option<std::ops::Range<usize>>,
    ) -> Globes {
        Globes {
            workspace,
            icons: self.icons.clone(),
            view,
            surface,
            selection,
        }
    }
}

#[derive(Clone)]
pub(super) struct Globes {
    workspace: WeakEntity<Workspace>,
    icons: Arc<HashMap<usize, Target>>,
    view: WeakEntity<TextViewState>,
    surface: Option<Hsla>,
    selection: Option<std::ops::Range<usize>>,
}

impl Globes {
    pub fn decorate(self, body: Div) -> Div {
        if self.icons.is_empty() {
            return body;
        }
        body.child(
            canvas(
                move |_, window, cx| {
                    let Some(view) = self.view.upgrade() else {
                        return Vec::new();
                    };
                    let view = view.read(cx);
                    let mouse = window.mouse_position();
                    let Some(hit) = view.source_offset_for_point(mouse) else {
                        return Vec::new();
                    };
                    let Some((&start, target)) = self.icons.iter().find(|(start, target)| {
                        **start <= hit.offset() && hit.offset() <= target.end
                    }) else {
                        return Vec::new();
                    };
                    let rows = Self::rows(view, start, target.end);
                    if !rows.iter().any(|bounds| bounds.contains(&mouse)) {
                        return Vec::new();
                    }
                    rows
                },
                |_, rows, window, cx| {
                    let tint = color(Theme::global(cx));
                    for bounds in rows {
                        let mut x = bounds.left().round();
                        let y = bounds.bottom().round() - px(5.);
                        while x + px(1.) < bounds.right() {
                            window.paint_quad(
                                gpui::fill(Bounds::new(point(x, y), size(px(2.), px(2.))), tint)
                                    .corner_radii(px(1.)),
                            );
                            x += px(4.);
                        }
                    }
                },
            )
            .absolute()
            .inset_0(),
        )
    }

    // Read the line boundaries from the last painted text. A wrapped link
    // can leave its globe on one row and start the label on the next.
    fn rows(view: &TextViewState, start: usize, end: usize) -> Vec<Bounds<Pixels>> {
        let mut rows = Vec::new();
        let Some(first) = view.bounds_for_source_offset(start, CaretAffinity::Downstream) else {
            return rows;
        };
        let Some(last) = view.bounds_for_source_offset(end, CaretAffinity::Upstream) else {
            return rows;
        };
        let mut left = first;
        if first.top() != last.top() {
            let rendered = view.rendered_text();
            let Some(text) = rendered.source().get(start..end) else {
                return rows;
            };
            for (offset, _) in text.char_indices() {
                let Some(next) =
                    view.bounds_for_source_offset(start + offset, CaretAffinity::Downstream)
                else {
                    continue;
                };
                if next.top() > left.top()
                    && let Some(right) =
                        view.bounds_for_source_offset(start + offset, CaretAffinity::Upstream)
                {
                    rows.push(Bounds::from_corners(left.origin, right.bottom_right()));
                    left = next;
                }
            }
        }
        rows.push(Bounds::from_corners(left.origin, last.bottom_right()));
        rows
    }

    fn bounds(
        &self,
        url: &SharedString,
        position: Point<Pixels>,
        cx: &App,
    ) -> Option<Bounds<Pixels>> {
        let view = self.view.upgrade()?;
        let view = view.read(cx);
        let hit = view.source_offset_for_point(position)?.offset();
        let (&start, target) = self
            .icons
            .iter()
            .find(|(at, link)| &link.url == url && **at <= hit && link.end >= hit)?;
        Self::rows(view, start, target.end)
            .into_iter()
            .reduce(|a, b| a.union(&b))
    }

    pub fn hint(&self, url: &SharedString, window: &mut Window, cx: &mut App) -> AnyView {
        let at = window.mouse_position();
        let mut bounds = self
            .bounds(url, at, cx)
            .unwrap_or_else(|| Bounds::new(at - point(px(0.), px(8.)), size(px(1.), px(16.))));
        bounds.origin.y += px(3.);
        cx.new(|_| ActionHint {
            bounds,
            label: url.clone(),
        })
        .into()
    }
}

impl MarkdownPlugin for Globes {
    fn name(&self) -> &str {
        "chat-link-globe"
    }

    fn parse(&self, node: &Node, cx: &MarkdownParseContext<'_>) -> Option<MarkdownNode> {
        let Node::Link(link) = node else { return None };
        let raw = cx.node_source(node)?;
        if raw != ICON.trim_end_matches(BREAK) {
            let file = LocalFile::parse(link)?;
            let text = file.text();
            return Some(
                MarkdownNode::new(self.name().to_owned(), file)
                    .text(text)
                    .markdown(raw.to_owned()),
            );
        }
        let at = cx.offset() + node.position()?.start.offset;
        let target = self.icons.get(&at)?;
        let url = target.url.clone();
        let markdown = if target.bare {
            format!("{OBJECT}{BARE}").into()
        } else {
            SharedString::from(OBJECT)
        };
        Some(
            MarkdownNode::new(self.name().to_owned(), url.clone())
                .accessibility_label(url)
                .text(OBJECT)
                .markdown(markdown),
        )
    }

    fn render_inline(
        &self,
        node: &MarkdownNode,
        context: &InlineRenderContext,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<InlineElement> {
        if let Some(file) = node.data::<LocalFile>() {
            return Some(file.render(node.source_range()?, context, self, window, cx));
        }
        let url = node.data::<SharedString>()?.clone();
        let workspace = self.workspace.clone();
        let hint = self.clone();
        let destination = url.clone();
        let size = context.font_size();
        let start = node.source_range()?.start;
        let id = ElementId::from(("chat-link-globe", start));
        let (button, outlined, show) = link_button(id, window, cx);
        let button = button
            .aria_label(url.clone())
            .w(size + px(6.))
            .h(context.line_height())
            .justify_center()
            .cursor_pointer()
            .when_some(self.surface, |s, color| s.bg(color))
            .when(outlined, |s| {
                let view = self.view.clone();
                let Some(target) = self.icons.get(&start) else {
                    return s;
                };
                let end = target.end;
                let mut button = s.relative().child(
                    canvas(
                        move |_, _, cx| {
                            view.upgrade()
                                .map(|v| Self::rows(v.read(cx), start, end))
                                .unwrap_or_default()
                        },
                        |_, rows, window, _| {
                            for bounds in rows {
                                link_outline(bounds, rgb(0x163768).into(), window);
                            }
                        },
                    )
                    .absolute()
                    .inset_0(),
                );
                if show {
                    let view = self.view.clone();
                    let label = url.clone();
                    button = button.child(
                        deferred(cx.new(|_| FocusHint {
                            view,
                            start,
                            end,
                            label,
                        }))
                        .priority(6),
                    );
                }
                button
            })
            .tooltip(move |window, cx| hint.hint(&destination, window, cx))
            .child(
                icon("globe")
                    .size(size)
                    .text_color(color(Theme::global(cx))),
            );
        Some(InlineElement::new(button.on_click(
            move |event, window, cx| {
                if !activates(event, window, cx) {
                    return;
                }
                let _ = workspace.update(cx, |this, cx| this.open_content_url(&url, window, cx));
            },
        )))
    }
}

struct FocusHint {
    view: WeakEntity<TextViewState>,
    start: usize,
    end: usize,
    label: SharedString,
}

impl Render for FocusHint {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let bounds = self.view.upgrade().and_then(|view| {
            Globes::rows(view.read(cx), self.start, self.end)
                .into_iter()
                .reduce(|a, b| a.union(&b))
        });
        div().absolute().when_some(bounds, |s, bounds| {
            s.child(
                anchored()
                    .anchor(Anchor::BottomCenter)
                    .attach(bounds, Anchor::TopCenter)
                    .offset(point(px(0.), px(-1.)))
                    .snap_to_window_with_margin(px(5.))
                    .child(hint_card(self.label.clone(), cx)),
            )
        })
    }
}
