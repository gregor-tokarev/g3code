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

pub(in crate::ui) fn title(label: &str) -> String {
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

pub(super) fn marker(reference: ThreadReference, label: &str, in_code: bool) -> String {
    let binding = if in_code {
        String::new()
    } else {
        reference.binding()
    };
    format!(
        "[{}](g3-context://v1/thread/thread_{}{binding})",
        title(label),
        reference.thread
    )
}

pub(super) fn token_id(reference: ThreadReference) -> String {
    match reference.environment {
        None => format!("thread:{}", reference.thread),
        Some(host) => format!("thread:{host}/{}", reference.thread),
    }
}

pub(super) fn token_reference(token: &str) -> Option<ThreadReference> {
    let raw = token.strip_prefix("thread:")?;
    let (environment, thread) = match raw.split_once('/') {
        Some((host, id)) => (Some(host.parse().ok()?), id),
        None => (None, raw),
    };
    Some(ThreadReference {
        environment,
        thread: thread.parse().ok()?,
    })
}

// The pasteboard only gets an opaque ticket and interoperable text. Keep
// the actual machine bindings in the app and tie them to the exact copy.
struct ClipboardBindings {
    ticket: String,
    digest: [u8; 32],
    links: Vec<(usize, ThreadReference)>,
}
impl Global for ClipboardBindings {}

fn digest(text: &str) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    Sha256::digest(text.as_bytes()).into()
}

// Process raw markers even when fenced, escaped, or missing their closing
// delimiter. A later edit can expose text that wasn't a Markdown link yet.
pub(in crate::ui) fn unbound(text: &str) -> std::borrow::Cow<'_, str> {
    static BINDING: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"([gt]3-context://v1/thread/thread_[a-zA-Z0-9_.-]{1,192})(?:#local|#linked-[a-fA-F0-9-]{36})").unwrap()
    });
    if !text.contains("#local") && !text.contains("#linked-") {
        return text.into();
    }
    BINDING.replace_all(text, "$1")
}

pub(super) fn clipboard(
    text: &str,
    environment: Id,
    selected: &HashSet<ThreadReference>,
    cx: &mut App,
) -> Option<ClipboardItem> {
    if !text.contains("#local") && !text.contains("#linked-") {
        return None;
    }
    let mut plain = String::new();
    let mut links = Vec::new();
    let mut last = 0;
    for (range, link) in api::message_links(text) {
        let MessageLink::Thread(mut reference, label) = link else {
            continue;
        };
        plain.push_str(&unbound(&text[last..range.start]));
        if selected.contains(&reference) && links.len() < 100 {
            reference.environment.get_or_insert(environment);
            links.push((plain.len(), reference));
        }
        plain.push_str(&marker(reference, &label, true));
        last = range.end;
    }
    plain.push_str(&unbound(&text[last..]));
    if links.is_empty() {
        return (plain != text).then(|| ClipboardItem::new_string(plain));
    }
    let ticket = Id::new_v4().to_string();
    cx.set_global(ClipboardBindings {
        ticket: ticket.clone(),
        digest: digest(&plain),
        links,
    });
    Some(ClipboardItem::new_string_with_metadata(plain, ticket))
}

pub(super) fn pasted(item: &ClipboardItem, view: &Workspace, cx: &App) -> Option<String> {
    let mut text = item.text()?;
    if let Some(address) = prompt_links::thread_address(&text) {
        let (reference, thread) = view.resolve_reference(address, cx)?;
        return Some(marker(reference, &thread.title, false));
    }
    let bindings = cx.try_global::<ClipboardBindings>()?;
    if item.metadata() != Some(&bindings.ticket) || digest(&text) != bindings.digest {
        return None;
    }
    for (range, link) in api::message_links(&text).into_iter().rev() {
        let MessageLink::UnboundThread(raw, _) = link else {
            continue;
        };
        let Ok(index) = bindings
            .links
            .binary_search_by_key(&range.start, |(start, _)| *start)
        else {
            continue;
        };
        let address = bindings.links[index].1;
        if Id::parse_str(&raw).ok() == Some(address.thread)
            && let Some((reference, thread)) = view.resolve_reference(address, cx)
        {
            text.replace_range(range, &marker(reference, &thread.title, false));
        }
    }
    Some(text)
}

struct ThreadPreview {
    workspace: WeakEntity<Workspace>,
    reference: ThreadReference,
    bounds: Bounds<Pixels>,
}

impl Render for ThreadPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let card = self
            .workspace
            .upgrade()
            .and_then(|view| {
                let parent = view.read(cx);
                let Some(view) = parent.reference_host(self.reference, cx) else {
                    let link = parent.reference_machine(self.reference.environment?)?;
                    return Some(chat::hint_card(
                        broadcast::label(format!("Read the thread on {}", link.name), cx).into(),
                        cx,
                    ));
                };
                let thread = view
                    .state
                    .threads
                    .iter()
                    .find(|t| t.id == self.reference.thread)?;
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
    pub(in crate::ui) fn readable_threads(&self, owner: Id, cx: &App) -> Vec<ThreadReference> {
        let Some((_, _, input)) = self.reply_context(owner) else {
            return Vec::new();
        };
        let mut seen = HashSet::new();
        input
            .read(cx)
            .tokens()
            .iter()
            .filter_map(|span| {
                let reference = token_reference(span.token().id())?;
                let host = self.reference_host(reference, cx)?;
                let thread = host.state.threads.iter().find(|t| {
                    t.id == reference.thread
                        && !t.unsent
                        && !t.side_chat
                        && t.section != Section::Archived
                })?;
                (title(&thread.title) == span.token().label().as_ref() && seen.insert(reference))
                    .then_some(reference)
            })
            .take(100)
            .collect()
    }
    pub(in crate::ui) fn reference_machine(&self, id: Id) -> Option<&EnvironmentLink> {
        self.links_on()
            .then(|| self.state.links.iter().find(|link| link.id == id))
            .flatten()
    }

    pub(super) fn reference_hosts<'a>(
        &'a self,
        cx: &'a App,
    ) -> impl Iterator<Item = &'a Workspace> {
        std::iter::once(self).chain(
            self.other_hosts(cx)
                .into_iter()
                .map(|(_, owner)| owner)
                .filter(|other| self.reference_machine(other.state.environment_id).is_some()),
        )
    }

    pub(in crate::ui) fn reference_host<'a>(
        &'a self,
        reference: ThreadReference,
        cx: &'a App,
    ) -> Option<&'a Workspace> {
        match reference.environment {
            None => Some(self),
            Some(id) => self
                .reference_hosts(cx)
                .find(|owner| owner.state.environment_id == id),
        }
    }

    fn resolve_reference<'a>(
        &'a self,
        address: ThreadReference,
        cx: &'a App,
    ) -> Option<(ThreadReference, &'a Thread)> {
        let mut candidates = self.reference_hosts(cx).filter_map(|owner| {
            let environment = owner.state.environment_id;
            if address.environment.is_some_and(|e| e != environment) {
                return None;
            }
            let thread = owner.state.threads.iter().find(|thread| {
                thread.id == address.thread
                    && !thread.unsent
                    && !thread.side_chat
                    && thread.section != Section::Archived
            })?;
            Some((
                ThreadReference {
                    environment: (owner.host_id != self.host_id).then_some(environment),
                    thread: thread.id,
                },
                thread,
            ))
        });
        let candidate = candidates.next()?;
        // Old URLs only contain the thread UUID. Never choose between two
        // copies of the same profile on different machines.
        candidates.next().is_none().then_some(candidate)
    }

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
        ids: Vec<sidebar::selection::ThreadKey>,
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
        // An outgoing machine link can resolve a reference on demand. Only
        // unlinked desktop connections need a copy of the saved transcript.
        let mut remote = Vec::new();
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
        let mut markers = String::new();
        let hosts = self.other_hosts(cx);
        for (host, id) in ids {
            let (owner, environment) = if let Some(host) = host {
                let Some((_, owner)) = hosts.iter().find(|(key, _)| *key == host) else {
                    continue;
                };
                let env = owner.state.environment_id;
                if self.reference_machine(env).is_none() {
                    remote.push((host, id));
                    continue;
                }
                (*owner, Some(env))
            } else {
                (&*self, None)
            };
            let reference = ThreadReference {
                thread: id,
                environment,
            };
            if !in_code && !known.insert(reference) {
                continue;
            }
            let Some(thread) = owner.state.threads.iter().find(|t| {
                t.id == id && !t.unsent && !t.side_chat && t.section != Section::Archived
            }) else {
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
            markers.push_str(&marker(reference, &thread.title, in_code));
            markers.push(' ');
        }
        if !remote.is_empty() {
            self.import_transcripts(owner, input.entity_id(), remote, cx);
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
        reference: ThreadReference,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = reference.thread;
        if let Some(owner) = self.reference_host(reference, cx)
            && owner
                .state
                .threads
                .iter()
                .any(|t| t.id == id && !t.unsent && t.section != Section::Archived)
        {
            let action = if owner.host_id == self.host_id {
                Act::Open(id)
            } else {
                Act::HostThread(owner.host_id, id)
            };
            self.act(action, window, cx);
        } else if !reference
            .environment
            .is_some_and(|env| self.open_reader(env, id, window, cx))
        {
            self.toast = Some("This thread is no longer available.".into());
            cx.notify();
        }
    }

    pub(in crate::ui) fn thread_badge(
        &self,
        reference: ThreadReference,
        label: SharedString,
        cx: &App,
    ) -> Div {
        let owner = self.reference_host(reference, cx);
        if owner.is_none()
            && reference
                .environment
                .and_then(|env| self.reference_machine(env))
                .is_none()
        {
            return Self::unbound_thread(label, cx);
        }
        let project = owner.and_then(|owner| {
            owner
                .state
                .threads
                .iter()
                .find(|t| t.id == reference.thread)
                .and_then(|t| t.project)
        });
        row()
            .min_w_0()
            .gap(px(3.))
            .text_color(rgb(if self.state.options.light {
                0x007979
            } else {
                0x009e97
            }))
            .when_some(owner, |r, o| r.child(o.project_badge_at(project, 14.)))
            .when(owner.is_none(), |r| {
                r.child(icon("messages-square").size(px(14.)))
            })
            .child(div().min_w_0().truncate().child(label))
    }

    pub(in crate::ui) fn thread_chip(
        &self,
        reference: ThreadReference,
        label: SharedString,
        element: impl Into<ElementId>,
        workspace: WeakEntity<Self>,
        cx: &App,
    ) -> Stateful<Div> {
        let bounds = Default::default();
        self.thread_badge(reference, label, cx)
            .id(element)
            .relative()
            .child(chat::capture_bounds(&bounds))
            .cursor_pointer()
            .hover(|s| s.underline())
            .tooltip(move |_, cx| {
                cx.new(|_| ThreadPreview {
                    workspace: workspace.clone(),
                    reference,
                    bounds: bounds.get(),
                })
                .into()
            })
    }

    pub(in crate::ui) fn machine_badge(&self, id: Id, label: SharedString, cx: &App) -> Div {
        let Some(machine) = self.reference_machine(id) else {
            return Self::unbound_thread(label, cx);
        };
        row()
            .min_w_0()
            .gap(px(3.))
            .text_color(rgb(if self.state.options.light {
                0x217442
            } else {
                0x58bd72
            }))
            .child(icon("monitor").size(px(14.)))
            .child(div().min_w_0().truncate().child(machine.name.clone()))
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
        if let Some(machine) = token.token().id().strip_prefix("machine:") {
            let badge = workspace.upgrade()?.read(cx).machine_badge(
                machine.parse().ok()?,
                token.token().label().clone(),
                cx,
            );
            return Some(
                badge
                    .h(token.line_height())
                    .max_w(token.available_width())
                    .when(token.is_selected(), |s| s.underline().bg(rgba(0x003cce38))),
            );
        }
        let id = token_reference(token.token().id())?;
        let label = token.token().label().clone();
        let chip = workspace
            .upgrade()?
            .read(cx)
            .thread_chip(
                id,
                label,
                ("thread-ref", token.range().start),
                workspace.clone(),
                cx,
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
