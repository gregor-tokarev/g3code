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
        // A descriptive caption is already the complete link. Let Markdown
        // handle its wrapping, selection and click target like any other link.
        if !label.is_empty() && label != name && label != relative && label != &link.url {
            return None;
        }
        Some(Self {
            name: name.to_owned().into(),
            path: path.to_owned(),
        })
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
        InlineElement::new(button)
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
        let label = prompt_links::thread_address(url)
            .and_then(|address| {
                let view = self.workspace.upgrade()?;
                let ws = view.read(cx);
                let machine = ws.reference_machine(address.environment?)?;
                Some(broadcast::label(format!("Read the thread on {}", machine.name), cx).into())
            })
            .unwrap_or_else(|| url.clone());
        cx.new(|_| ActionHint { bounds, label }).into()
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
            let text = file.name.clone();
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
                icon(if prompt_links::thread_address(&url).is_some() {
                    "messages-square"
                } else {
                    "globe"
                })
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

struct FileLink {
    path: PathBuf,
    line: Option<usize>,
}

enum ResolvedLink {
    Workspace(PathBuf),
    External(PathBuf),
}

fn parse_pos(s: &str) -> Option<usize> {
    (!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
        .then(|| s.parse::<usize>().ok())
        .flatten()
        .filter(|&n| n > 0)
}

fn parse_fragment_line(fragment: &str) -> Option<usize> {
    let parse_lc = |part: &str, require_l: bool| -> Option<usize> {
        let rest = match part.strip_prefix(['L', 'l']) {
            Some(r) => r,
            None if !require_l => part,
            None => return None,
        };
        let (line_str, col_str) = match rest.split_once(['C', 'c']) {
            Some((l, c)) => (l, Some(c)),
            None => (rest, None),
        };
        let line = parse_pos(line_str)?;
        if let Some(c) = col_str {
            parse_pos(c)?;
        }
        Some(line)
    };
    match fragment.split_once('-') {
        Some((start, end)) => {
            let line = parse_lc(start, true)?;
            parse_lc(end, false)?;
            Some(line)
        }
        None => parse_lc(fragment, true),
    }
}

fn split_line_col(raw: &str) -> (&str, Option<usize>) {
    let Some((left, last)) = raw.rsplit_once(':') else {
        return (raw, None);
    };
    let Some(first_num) = parse_pos(last) else {
        return (raw, None);
    };
    if left.is_empty() {
        return (raw, None);
    }
    if let Some((base, mid)) = left.rsplit_once(':')
        && let Some(line_num) = parse_pos(mid)
        && !base.is_empty()
    {
        return (base, Some(line_num));
    }
    (left, Some(first_num))
}

fn infer_home(cwd: Option<&Path>, remote: bool) -> Option<PathBuf> {
    if !remote && let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(home));
    }
    let cwd = cwd?.to_str()?;
    for prefix in ["/home/", "/Users/"] {
        if let Some(rest) = cwd.strip_prefix(prefix)
            && let Some(user) = rest.split('/').next().filter(|u| !u.is_empty())
        {
            return Some(PathBuf::from(format!("{prefix}{user}")));
        }
    }
    None
}

fn normalize_path(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(out.components().next_back(), Some(Component::Normal(_))) {
                    out.pop();
                } else if !path.is_absolute() {
                    out.push(component);
                }
            }
            other => out.push(other),
        }
    }
    out
}

fn is_unsupported_uri_scheme(raw: &str) -> bool {
    let Some((scheme, _)) = raw.split_once(':') else {
        return false;
    };
    matches!(
        scheme.to_ascii_lowercase().as_str(),
        "about"
            | "blob"
            | "chrome"
            | "data"
            | "devtools"
            | "facetime"
            | "fax"
            | "filesystem"
            | "ftp"
            | "ftps"
            | "javascript"
            | "mailto"
            | "sms"
            | "ssh"
            | "tel"
            | "urn"
            | "view-source"
            | "vscode"
            | "ws"
            | "wss"
    )
}

fn parse_file_link(url: &str, cwd: Option<&Path>, remote: bool) -> Option<FileLink> {
    let raw = url.trim();
    if raw.is_empty() || raw.chars().any(char::is_control) {
        return None;
    }
    if raw
        .get(..7)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("file://"))
    {
        let parsed = url::Url::parse(raw).ok()?;
        if parsed.scheme() != "file"
            || parsed
                .host_str()
                .is_some_and(|host| !host.eq_ignore_ascii_case("localhost"))
        {
            return None;
        }
        let mut line = parsed.fragment().and_then(parse_fragment_line);
        let mut path = parsed.to_file_path().ok()?;
        if line.is_none()
            && let Some(text) = path.to_str()
        {
            let (base, l) = split_line_col(text);
            if l.is_some() && Path::new(base).file_name().is_some() {
                path = PathBuf::from(base);
                line = l;
            }
        }
        let path = normalize_path(&path);
        path.file_name()?;
        return Some(FileLink { path, line });
    }
    if raw.contains("://")
        || raw.starts_with("//")
        || raw.starts_with("\\\\")
        || raw.starts_with(['#', '?'])
    {
        return None;
    }
    let (before_frag, fragment) = match raw.split_once('#') {
        Some((head, frag)) => (head, Some(frag)),
        None => (raw, None),
    };
    if before_frag.is_empty() {
        return None;
    }
    let mut line = fragment.and_then(parse_fragment_line);
    let decoded = percent_encoding::percent_decode_str(before_frag)
        .decode_utf8()
        .ok()?;
    if decoded.is_empty()
        || decoded.chars().any(char::is_control)
        || decoded.starts_with("//")
        || decoded.starts_with("\\\\")
    {
        return None;
    }
    let (path_str, l) = if line.is_none() {
        split_line_col(&decoded)
    } else {
        (decoded.as_ref(), None)
    };
    if l.is_some() {
        line = l;
    }
    let expanded = if let Some(rest) = path_str.strip_prefix("~/") {
        infer_home(cwd, remote)?.join(rest)
    } else if path_str.starts_with('/') || path_str.starts_with("./") || path_str.starts_with("../")
    {
        PathBuf::from(path_str)
    } else {
        if is_unsupported_uri_scheme(&decoded) || path_str.contains(':') {
            return None;
        }
        PathBuf::from(path_str)
    };
    let path = normalize_path(&expanded);
    path.file_name()?;
    Some(FileLink { path, line })
}

fn resolve_workspace_link(
    path: PathBuf,
    cwd: Option<&Path>,
    projects: &[Project],
    remote: bool,
) -> Option<ResolvedLink> {
    let abs = if path.is_absolute() {
        path
    } else if path
        .components()
        .all(|part| matches!(part, Component::Normal(_)))
    {
        return Some(ResolvedLink::Workspace(path));
    } else {
        normalize_path(&cwd?.join(&path))
    };
    if let Some(cwd) = cwd {
        if let Ok(rel) = abs.strip_prefix(cwd)
            && !rel.as_os_str().is_empty()
        {
            return Some(ResolvedLink::Workspace(rel.to_path_buf()));
        }
        if !remote
            && let (Ok(canon_file), Ok(canon_cwd)) = (abs.canonicalize(), cwd.canonicalize())
            && let Ok(rel) = canon_file.strip_prefix(&canon_cwd)
            && !rel.as_os_str().is_empty()
        {
            return Some(ResolvedLink::Workspace(rel.to_path_buf()));
        }
    }
    if projects
        .iter()
        .any(|p| abs.starts_with(&p.path) && abs != p.path)
    {
        return Some(ResolvedLink::Workspace(abs));
    }
    if !remote
        && let Ok(canon_file) = abs.canonicalize()
        && let Some(resolved) = projects
            .iter()
            .filter_map(|p| {
                let canon_proj = p.path.canonicalize().ok()?;
                let rel = canon_file.strip_prefix(&canon_proj).ok()?;
                (!rel.as_os_str().is_empty())
                    .then(|| (p.path.components().count(), p.path.join(rel)))
            })
            .max_by_key(|(depth, _)| *depth)
            .map(|(_, path)| path)
    {
        return Some(ResolvedLink::Workspace(resolved));
    }
    Some(ResolvedLink::External(abs))
}

fn is_launchable_extension(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "app"
            | "command"
            | "tool"
            | "action"
            | "workflow"
            | "scpt"
            | "scptd"
            | "applescript"
            | "osa"
            | "osax"
            | "pkg"
            | "mpkg"
            | "dmg"
            | "terminal"
            | "inetloc"
            | "webloc"
            | "prefpane"
            | "bundle"
            | "service"
            | "plugin"
            | "sh"
            | "bash"
            | "zsh"
            | "csh"
            | "tcsh"
            | "ksh"
            | "fish"
            | "bat"
            | "cmd"
            | "exe"
            | "msi"
            | "msp"
            | "com"
            | "scr"
            | "ps1"
            | "psm1"
            | "vbs"
            | "vbe"
            | "jse"
            | "wsf"
            | "wsh"
            | "jar"
            | "jnlp"
            | "run"
            | "appimage"
            | "desktop"
            | "lnk"
            | "url"
    )
}

fn is_macos_alias(path: &Path) -> bool {
    #[cfg(target_os = "macos")]
    {
        use std::io::Read as _;
        use std::os::unix::ffi::OsStrExt as _;
        if let Ok(c_path) = std::ffi::CString::new(path.as_os_str().as_bytes()) {
            let mut info = [0u8; 32];
            let len = unsafe {
                libc::getxattr(
                    c_path.as_ptr(),
                    c"com.apple.FinderInfo".as_ptr(),
                    info.as_mut_ptr().cast(),
                    info.len(),
                    0,
                    0,
                )
            };
            if len >= 10 && (info[8] & 0x80) != 0 {
                return true;
            }
        }
        if let Ok(mut file) = std::fs::File::open(path) {
            let mut magic = [0u8; 16];
            if file.read_exact(&mut magic).is_ok() && &magic == b"book\0\0\0\0mark\0\0\0\0" {
                return true;
            }
        }
        false
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = path;
        false
    }
}

fn is_executable_metadata(meta: &std::fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.is_file() && (meta.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        false
    }
}

impl Workspace {
    pub(in crate::ui) fn open_file_link(
        &mut self,
        url: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let cwd = self.current().map(|t| t.cwd.clone());
        let Some(target) = parse_file_link(url, cwd.as_deref(), self.client.remote) else {
            return;
        };
        let Some(resolved) = resolve_workspace_link(
            target.path,
            cwd.as_deref(),
            &self.state.projects,
            self.client.remote,
        ) else {
            return;
        };
        match resolved {
            ResolvedLink::Workspace(path) => {
                let Some(thread) = self.selected else {
                    return;
                };
                if !self.client.remote
                    && let Some(full) = if path.is_absolute() {
                        Some(path.clone())
                    } else {
                        cwd.as_deref().map(|root| root.join(&path))
                    }
                    && full.is_dir()
                {
                    if !path.is_absolute() || self.state.projects.iter().any(|p| p.path == path) {
                        self.browse_reference_folder(path);
                        cx.notify();
                    } else {
                        self.open_external_local_file(full, cx);
                    }
                    return;
                }
                if !self.guard_document(thread, window, cx) {
                    return;
                }
                if self.files.is_empty() {
                    self.workspace(WorkspaceAction::Files(String::new()));
                }
                if let Some(line) = target.line {
                    self.act(Act::Jump(path, line), window, cx);
                } else {
                    self.choose_file(path, false, cx);
                }
                cx.notify();
            }
            ResolvedLink::External(path) => {
                if self.client.remote {
                    self.toast =
                        Some("Cannot open files outside the project on a remote workspace.".into());
                    cx.notify();
                    return;
                }
                self.open_external_local_file(path, cx);
            }
        }
    }

    fn open_external_local_file(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        enum Outcome {
            Opened,
            Reveal(PathBuf),
            Error(String),
        }
        cx.spawn(async move |weak, cx| {
            let outcome = cx
                .background_executor()
                .spawn(async move {
                    let meta = match std::fs::metadata(&path) {
                        Ok(meta) => meta,
                        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                            return Outcome::Error(format!("File not found: {}", path.display()));
                        }
                        Err(err) => {
                            return Outcome::Error(format!(
                                "Cannot open {}: {err}",
                                path.display()
                            ));
                        }
                    };
                    if !meta.is_file() && !meta.is_dir() {
                        return Outcome::Error(format!("Cannot open {}", path.display()));
                    }
                    let canonical = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
                    if is_launchable_extension(&path)
                        || is_launchable_extension(&canonical)
                        || is_executable_metadata(&meta)
                        || (meta.is_file() && is_macos_alias(&canonical))
                    {
                        return Outcome::Reveal(canonical);
                    }
                    match open::that_detached(&canonical) {
                        Ok(()) => Outcome::Opened,
                        Err(err) => {
                            Outcome::Error(format!("Cannot open {}: {err}", path.display()))
                        }
                    }
                })
                .await;
            let _ = weak.update(cx, |this, cx| match outcome {
                Outcome::Opened => {}
                Outcome::Reveal(target) => {
                    cx.reveal_path(&target);
                    this.toast = Some(format!(
                        "Revealed in {} instead of launching.",
                        if cfg!(target_os = "macos") {
                            "Finder"
                        } else if cfg!(target_os = "windows") {
                            "File Explorer"
                        } else {
                            "Files"
                        }
                    ));
                    cx.notify();
                }
                Outcome::Error(message) => {
                    this.toast = Some(message);
                    cx.notify();
                }
            });
        })
        .detach();
    }
}
