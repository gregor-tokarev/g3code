use super::*;
use kit::component::input::{InlineToken, InlineTokenContext};
use unicode_segmentation::UnicodeSegmentation;

const LINK_PREFIX: &str = "g3code://threads/";

pub(in crate::ui) fn url(id: Id) -> String {
    format!("{LINK_PREFIX}{id}")
}

pub(in crate::ui) fn link_id(url: &str) -> Option<Id> {
    let raw = url.strip_prefix(LINK_PREFIX)?;
    let id = Id::parse_str(raw).ok()?;
    (raw.len() == 36).then_some(id)
}

pub(super) fn title(label: &str) -> String {
    let clean = label.replace(
        |c: char| c.is_control() || matches!(c, '[' | ']' | '\\'),
        " ",
    );
    let clean = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut units = 0;
    let mut title = String::new();
    for part in clean.graphemes(true) {
        units += part.encode_utf16().count();
        if units > 200 {
            break;
        }
        title.push_str(part);
    }
    if title.is_empty() {
        "thread".into()
    } else {
        title.truncate(title.trim_end().len());
        title
    }
}

// Carry the local binding separately from the interoperable clipboard URL.
// Only offsets in text copied by this process can restore a binding.
static CLIPBOARD_OWNER: std::sync::LazyLock<Id> = std::sync::LazyLock::new(Id::new_v4);

pub(super) fn clipboard(text: &str) -> Option<ClipboardItem> {
    if !text.contains("#local)") {
        return None;
    }
    let mut plain = String::new();
    let mut links = Vec::new();
    let mut last = 0;
    for (range, link) in api::message_links(text) {
        let MessageLink::Thread(id, label) = link else {
            continue;
        };
        plain.push_str(&text[last..range.start]);
        links.push((plain.len(), id));
        plain.push_str(&format!("[{label}](g3-context://v1/thread/thread_{id})"));
        last = range.end;
    }
    if links.is_empty() {
        return None;
    }
    plain.push_str(&text[last..]);
    let metadata = serde_json::to_string(&(*CLIPBOARD_OWNER, links)).ok()?;
    Some(ClipboardItem::new_string_with_metadata(plain, metadata))
}

pub(super) fn pasted(item: &ClipboardItem, threads: &[Thread]) -> Option<String> {
    // Resolve an explicit desktop URL against the connected workspace only.
    // Use the local title, never a label supplied by the clipboard.
    if let Some(id) = item.text().as_deref().and_then(link_id) {
        let thread = threads.iter().find(|t| t.id == id && !t.unsent)?;
        return Some(format!(
            "[{}](g3-context://v1/thread/thread_{id}#local)",
            title(&thread.title)
        ));
    }
    let (owner, links): (Id, Vec<(usize, Id)>) = serde_json::from_str(item.metadata()?).ok()?;
    if owner != *CLIPBOARD_OWNER || links.is_empty() {
        return None;
    }
    let mut text = item.text()?;
    let offsets = api::message_links(&text)
        .into_iter()
        .filter_map(|(range, link)| {
            let MessageLink::UnboundThread(raw, _) = link else {
                return None;
            };
            let id = Id::parse_str(&raw).ok()?;
            links
                .binary_search(&(range.start, id))
                .is_ok()
                .then_some(range.end - 1)
        })
        .collect::<Vec<_>>();
    for at in offsets.into_iter().rev() {
        text.insert_str(at, "#local");
    }
    Some(text)
}

struct ThreadPreview {
    workspace: WeakEntity<Workspace>,
    id: Id,
    bounds: Bounds<Pixels>,
}

impl Render for ThreadPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let card = self
            .workspace
            .upgrade()
            .and_then(|view| {
                let view = view.read(cx);
                let thread = view.state.threads.iter().find(|t| t.id == self.id)?;
                let font = view.preference(
                    "interface-font",
                    if cfg!(target_os = "macos") {
                        ".SystemUIFont"
                    } else {
                        "Inter Variable"
                    },
                );
                Some(
                    view.thread_metadata(thread, false)
                        .font_family(font.to_owned()),
                )
            })
            .unwrap_or_else(|| chat::hint_card("This thread is no longer available.".into(), cx));
        anchored()
            .anchor(Anchor::BottomCenter)
            .attach(self.bounds, Anchor::TopCenter)
            .offset(point(px(0.), px(-5.)))
            .snap_to_window_with_margin(px(5.))
            .child(card)
    }
}

impl Workspace {
    pub(in crate::ui) fn accepts_thread_context(&self, point: Point<Pixels>) -> bool {
        self.thread_drop_owner(point).is_some()
    }

    pub(in crate::ui) fn thread_drop_surface(&self, surface: Div, owner: Id) -> Div {
        if self
            .thread_drag_point()
            .and_then(|at| self.thread_drop_owner(at))
            == Some(owner)
        {
            let light = self.state.options.light;
            let accent = self.scheme_color("accent", rgb(if light { 0x1b4ed8 } else { 0x346bf1 }));
            surface
                .bg(self.scheme_color("surface", rgb(if light { 0xf6f6f6 } else { 0x121212 })))
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(px(15.))
                        .border_1()
                        .border_color(accent.opacity(0.7)),
                )
        } else {
            surface
        }
    }

    pub(in crate::ui) fn drop_context_threads(
        &mut self,
        ids: Vec<Id>,
        point: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(owner) = self.thread_drop_owner(point) else {
            return;
        };
        let Some((_, _, input)) = self.reply_context(owner) else {
            return;
        };
        let input = input.clone();
        let state = input.read(cx);
        if !state.is_editable() || state.is_composing() || state.selections().len() != 1 {
            return;
        }
        let text = state.value();
        // Keep the existing selection and insert immediately before it.
        let start = state.selected_range().start;
        if !text.is_char_boundary(start)
            || state
                .tokens()
                .iter()
                .any(|span| span.range().start < start && start < span.range().end)
        {
            return;
        }
        let mut known = api::message_links(&text)
            .into_iter()
            .filter_map(|(_, link)| match link {
                MessageLink::Thread(id, _) => Some(id),
                _ => None,
            })
            .collect::<HashSet<_>>();
        let in_code = super::rich::inside_code(&text, start);
        let binding = if in_code { "" } else { "#local" };
        let mut markers = String::new();
        for id in ids {
            if !in_code && !known.insert(id) {
                continue;
            }
            let Some(thread) = self
                .state
                .threads
                .iter()
                .find(|t| t.id == id && !t.unsent && !t.side_chat)
            else {
                continue;
            };
            if markers.is_empty() && start > 0 {
                let prefix = &text[..start];
                let line = prefix
                    .rsplit('\n')
                    .next()
                    .unwrap_or("")
                    .trim_start_matches([' ', '\t', '>'])
                    .trim_end();
                if line.len() >= 3
                    && (line.trim_matches('`').is_empty() || line.trim_matches('~').is_empty())
                {
                    markers.push('\n');
                } else if !prefix.ends_with(char::is_whitespace) {
                    markers.push(' ');
                }
            }
            markers.push_str(&format!(
                "[{}](g3-context://v1/thread/thread_{id}{binding}) ",
                title(&thread.title)
            ));
        }
        if markers.is_empty() {
            return;
        }
        let end = start + usize::from(text[start..].starts_with(' '));
        // The rich editor splits this single undoable edit into individual badges.
        input.update(cx, |state, cx| {
            if markers.starts_with('\n') {
                // Inline tokens cannot span lines. A line break also makes
                // this a single undoable edit in the textarea.
                let offset = text[..start].encode_utf16().count();
                state.replace_text_in_range(
                    Some(offset..offset + (end - start)),
                    &markers,
                    window,
                    cx,
                );
            } else if state
                .replace_range_with_token(
                    start..end,
                    InlineToken::new("thread-group", markers),
                    window,
                    cx,
                )
                .is_err()
            {
                return;
            }
            state.focus(window, cx);
        });
    }

    pub(in crate::ui) fn open_thread_reference(
        &mut self,
        id: Id,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.state.threads.iter().any(|t| t.id == id) {
            self.act(Act::Open(id), window, cx);
        } else {
            self.toast = Some("This thread is no longer available.".into());
            cx.notify();
        }
    }

    pub(in crate::ui) fn thread_badge(&self, id: Id, label: SharedString) -> Div {
        let project = self
            .state
            .threads
            .iter()
            .find(|t| t.id == id)
            .and_then(|t| t.project);
        row()
            .min_w_0()
            .gap(px(3.))
            .text_color(rgb(if self.state.options.light {
                0x007979
            } else {
                0x009e97
            }))
            .child(self.project_badge_at(project, 14.))
            .child(div().min_w_0().truncate().child(label))
    }

    pub(in crate::ui) fn thread_chip(
        &self,
        id: Id,
        label: SharedString,
        element: impl Into<ElementId>,
        workspace: WeakEntity<Self>,
    ) -> Stateful<Div> {
        let bounds = Default::default();
        self.thread_badge(id, label)
            .id(element)
            .relative()
            .child(chat::capture_bounds(&bounds))
            .cursor_pointer()
            .hover(|s| s.underline())
            .tooltip(move |_, cx| {
                cx.new(|_| ThreadPreview {
                    workspace: workspace.clone(),
                    id,
                    bounds: bounds.get(),
                })
                .into()
            })
    }

    pub(in crate::ui) fn unbound_thread(label: SharedString, cx: &App) -> Div {
        let tint = Theme::global(cx).foreground;
        row()
            .min_w_0()
            .gap(px(3.))
            .text_color(tint)
            .child(icon("circle-dashed").size(px(14.)).text_color(tint))
            .child(div().min_w_0().truncate().child(label))
    }

    pub(in crate::ui) fn thread_token(
        token: &InlineTokenContext,
        workspace: &WeakEntity<Workspace>,
        cx: &App,
    ) -> Option<Div> {
        if token.token().id().starts_with("unbound-thread:") {
            let chip = Self::unbound_thread(token.token().label().clone(), cx)
                .id(("unavailable-thread", token.range().start))
                .h(px(17.))
                .max_w(token.available_width())
                .when(token.is_selected(), |s| s.underline().bg(rgba(0x003cce38)));
            return Some(
                row()
                    .h(token.line_height())
                    .max_w(token.available_width())
                    .child(chat::action_hint(
                        chip,
                        "This context is no longer available. Remove it or attach it again.",
                    )),
            );
        }
        let id = token.token().id().strip_prefix("thread:")?.parse().ok()?;
        let label = token.token().label().clone();
        let chip = workspace
            .upgrade()?
            .read(cx)
            .thread_chip(
                id,
                label,
                ("thread-ref", token.range().start),
                workspace.clone(),
            )
            .h(px(17.))
            .max_w(token.available_width())
            .when(token.is_selected(), |s| s.underline().bg(rgba(0x003cce38)));
        Some(
            row()
                .h(token.line_height())
                .max_w(token.available_width())
                .child(chip),
        )
    }
}
