//! A thread opened through an outgoing link is text-only. The local
//! conversation keeps its composer, selection and attachment state.
use super::*;
use kit::base::{SelectableText, TextView};
use std::time::Duration;

type Target = (Id, Id);

// Neither a linked transcript nor a staged document grants access to the
// current project, local files or remote image servers.
pub(in crate::ui) fn read_only_markdown(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
) -> TextView {
    TextView::markdown(id, text)
        .markdown_raw_html(false)
        .link(|_, _| None)
        .image_source(|_| {
            ImageSource::from(|_: &mut Window, _: &mut App| {
                Some(Err(ImageCacheError::Asset(
                    "Images disabled in preview".into(),
                )))
            })
        })
        .selectable(true)
}

#[derive(Default)]
pub(super) struct Readers {
    tabs: HashMap<Target, Reader>,
    promoted: Option<Target>,
    forward: Option<Target>,
    // A late error from a closed tab belongs here, never in the main chat.
    requests: HashMap<u64, Target>,
}

impl Readers {
    pub(super) fn clear(&mut self) {
        self.tabs.clear();
        self.promoted = None;
        self.forward = None;
    }
    pub(super) fn close(&mut self, key: Target) {
        self.tabs.remove(&key);
        self.promoted.take_if(|t| *t == key);
    }
}

#[derive(Default)]
struct Reader {
    page: Option<ThreadPage>,
    cursors: Vec<i64>,
    error: Option<String>,
    waiting: Option<u64>,
    refresh: Option<Task<()>>,
    scroll: ScrollHandle,
}

#[derive(Copy, Clone)]
enum Page {
    Refresh,
    Older,
    Newer,
    Latest,
}

impl Workspace {
    pub(in crate::ui) fn open_reader(
        &mut self,
        environment: Id,
        thread: Id,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.current().is_none()
            || self.reference_machine(environment).is_none()
            || self.disconnected
        {
            return false;
        }
        let panel = Panel::LinkedThread(environment, thread);
        if self.panel != Some(panel) {
            self.open_panel(panel);
        }
        self.panel_state.readers.forward = None;
        let mods = window.modifiers();
        if (self.preference("side-chat-view", "Side panel") == "Main view")
            != (mods.control || mods.platform)
        {
            self.promote_reader((environment, thread));
        }
        self.read_page((environment, thread), Page::Latest);
        cx.notify();
        true
    }

    fn promote_reader(&mut self, key: Target) {
        if self.panel != Some(Panel::LinkedThread(key.0, key.1)) {
            return;
        }
        self.panel_state.readers.promoted = Some(key);
        if !self.panel_maximized() {
            self.toggle_panel_maximized();
        }
    }

    pub(in crate::ui) fn reader_history(&self, back: bool) -> bool {
        if self.settings.is_some()
            || self.inbox.is_some()
            || self.workflows.is_some()
            || self.panel_state.owner.as_ref().map(|(id, _)| *id) != self.selected
        {
            return false;
        }
        let readers = &self.panel_state.readers;
        if back {
            self.panel_maximized()
                && readers.promoted.is_some_and(|(machine, id)| {
                    self.panel == Some(Panel::LinkedThread(machine, id))
                })
        } else {
            readers
                .forward
                .is_some_and(|(machine, _)| self.reference_machine(machine).is_some())
        }
    }

    pub(in crate::ui) fn navigate_reader(
        &mut self,
        back: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.reader_history(back) {
            return false;
        }
        if back {
            let Some(key) = self.panel_state.readers.promoted.take() else {
                return false;
            };
            self.panel_state.maximized = false;
            self.close_tab(Panel::LinkedThread(key.0, key.1), w, cx);
            self.panel_state.readers.forward = Some(key);
            self.focus_composer(w, cx);
        } else {
            let Some(key) = self.panel_state.readers.forward.take() else {
                return false;
            };
            if !self.open_reader(key.0, key.1, w, cx) {
                return false;
            }
            self.promote_reader(key);
        }
        cx.notify();
        true
    }

    pub(in crate::ui) fn reconcile_readers(&mut self) {
        let enabled = self.links_on();
        let readers = &mut self.panel_state.readers;
        let linked = |(id, _): &Target| enabled && self.state.links.iter().any(|l| l.id == *id);
        readers.tabs.retain(|key, _| linked(key));
        readers.forward = readers.forward.filter(linked);
        if readers.promoted.is_some_and(|key| !linked(&key)) {
            readers.promoted = None;
            self.panel_state.maximized = false;
        }
    }

    fn read_page(&mut self, key: Target, action: Page) {
        let (environment, thread) = key;
        if self.panel != Some(Panel::LinkedThread(environment, thread))
            || self.reference_machine(environment).is_none()
            || self.disconnected
        {
            return;
        }
        let readers = &mut self.panel_state.readers;
        let reader = readers.tabs.entry(key).or_default();
        if reader.waiting.is_some() {
            return;
        }
        match action {
            Page::Older => {
                let Some(before) = reader.page.as_ref().and_then(|p| p.before_position) else {
                    return;
                };
                reader.cursors.push(before);
            }
            Page::Newer => {
                reader.cursors.pop();
            }
            Page::Latest => reader.cursors.clear(),
            Page::Refresh => {}
        }
        reader.refresh = None;
        reader.error = None;
        if !matches!(action, Page::Refresh) {
            reader.page = None;
            reader.scroll = ScrollHandle::new();
        }
        let read = ThreadRead {
            thread_id: thread,
            environment_id: Some(environment),
            limit: None,
            before_position: reader.cursors.last().copied(),
        };
        match self
            .client
            .send(Request::Link(LinkRequest::ReadThread(read)))
        {
            Ok(serial) => {
                readers.requests.insert(serial, key);
                reader.waiting = Some(serial);
            }
            Err(error) => reader.error = Some(error.to_string()),
        }
    }

    pub(in crate::ui) fn receive_reader(
        &mut self,
        serial: Option<u64>,
        event: &mut api::Event,
    ) -> bool {
        if matches!(event, api::Event::Disconnected(_)) {
            self.panel_state.readers = Readers::default();
            return false;
        }
        let readers = &mut self.panel_state.readers;
        let Some((serial, key)) =
            serial.and_then(|s| readers.requests.remove(&s).map(|key| (s, key)))
        else {
            return false;
        };
        let Some(tab) = readers
            .tabs
            .get_mut(&key)
            .filter(|tab| tab.waiting == Some(serial))
        else {
            return true;
        };
        tab.waiting = None;
        match event {
            api::Event::ThreadPage(page) if (page.environment_id, page.thread_id) == key => {
                if tab.page.is_none() || tab.scroll.max_offset().y + tab.scroll.offset().y < px(36.)
                {
                    tab.scroll.scroll_to_bottom();
                }
                tab.page = Some(ThreadPage {
                    title: std::mem::take(&mut page.title),
                    items: std::mem::take(&mut page.items),
                    ..*page
                });
                return true;
            }
            api::Event::Error(reason) => tab.error = Some(reason.clone()),
            _ => tab.error = Some("Could not read the linked thread.".into()),
        }
        tab.page = None;
        true
    }

    pub(super) fn reader_title(&self, key: Target, cx: &App) -> String {
        self.panel_state
            .readers
            .tabs
            .get(&key)
            .and_then(|reader| reader.page.as_ref())
            .map(|p| broadcast::label(composer::thread::title(&p.title), cx))
            .unwrap_or_else(|| "Linked thread".into())
    }

    fn reader_button(
        &self,
        key: Target,
        label: &'static str,
        action: Page,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        row()
            .id(label)
            .tab_index(0)
            .aria_label(label)
            .cursor_pointer()
            .hover(|s| s.bg(self.over()))
            .focus_visible(|s| s.shadow(self.inset_focus_ring(1.)))
            .px(px(8.))
            .h(px(26.))
            .rounded(px(7.))
            .text_size(px(12.))
            .child(label)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.read_page(key, action);
                cx.notify();
            }))
    }

    fn reader_tool(
        &self,
        id: impl Into<ElementId>,
        name: &'static str,
        label: &'static str,
    ) -> Stateful<Div> {
        chat::action_hint(
            row()
                .id(id)
                .size(px(23.))
                .rounded(px(6.))
                .justify_center()
                .cursor_pointer()
                .aria_label(label)
                .tab_index(0)
                .text_color(self.dim())
                .focus_visible(|s| s.shadow(self.inset_focus_ring(1.)))
                .hover(|s| s.bg(self.over()).text_color(self.fg()))
                .child(icon(name).size(px(13.))),
            label,
        )
    }

    fn reader_message(&self, item: &ThreadItem, cx: &Context<Self>) -> Div {
        let user = matches!(item.role, api::Role::User);
        let role = if user {
            "You"
        } else if matches!(item.role, api::Role::Plan) {
            "Plan"
        } else {
            "Assistant"
        };
        let id = item.position as usize;
        let text = broadcast::label(item.text.clone(), cx);
        let copy = item.text.clone();
        let mut actions = row().gap(px(2.)).flex_none().child(
            self.reader_tool(("linked-copy", id), "copy", "Copy message")
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()));
                    this.temporary_notice("Copied message".into(), cx);
                })),
        );
        if user
            && !item.truncated
            && let Some(prompt) = prompt_links::shareable(&item.text)
        {
            let url = chat::prompt_url(prompt, None, None);
            actions = actions.child(
                self.reader_tool(("linked-prompt", id), "link", "Copy prompt link")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(url.clone()));
                        this.temporary_notice("Copied prompt link".into(), cx);
                    })),
            );
        }
        // Render formatting without interpreting remote URLs, file paths,
        // embedded data or HTML in the context of the source checkout.
        let contents = if user {
            SelectableText::new(("linked-message", id), text).into_any_element()
        } else {
            read_only_markdown(("linked-response", id), text).into_any_element()
        };
        col()
            .w_full()
            .min_w_0()
            .gap(px(6.))
            .flex_none()
            .when(user, |r| r.items_end())
            .child(
                row()
                    .gap(px(6.))
                    .child(
                        small()
                            .text_color(self.dim())
                            .child(format!("{role} · {}", self.relative_time(item.timestamp))),
                    )
                    .child(actions),
            )
            .child(
                div()
                    .min_w_0()
                    .max_w_full()
                    .whitespace_normal()
                    .cursor_text()
                    .text_size(px(14.))
                    .line_height(px(22.))
                    .when(user, |s| {
                        s.bg(self.over()).rounded(px(15.)).px(px(12.)).py(px(8.))
                    })
                    .child(contents),
            )
            .when(item.truncated, |s| {
                s.child(small().text_color(self.dim()).child("Message shortened"))
            })
    }

    // Only a visible, current page follows new messages. Each refresh waits
    // for the previous reply, and is cancelled when the tab is dropped.
    fn follow_reader(&mut self, key: Target, cx: &mut Context<Self>) {
        let Some(reader) = self.panel_state.readers.tabs.get_mut(&key) else {
            return;
        };
        if reader.waiting.is_some()
            || reader.error.is_some()
            || reader.refresh.is_some()
            || !reader.cursors.is_empty()
        {
            return;
        }
        let seconds = if reader.page.as_ref().is_some_and(|p| p.working) {
            2
        } else {
            6
        };
        let owner = self.selected;
        reader.refresh = Some(cx.spawn(async move |weak, cx| {
            cx.background_executor()
                .timer(Duration::from_secs(seconds))
                .await;
            let _ = weak.update(cx, |this, cx| {
                let Some(reader) = this.panel_state.readers.tabs.get_mut(&key) else {
                    return;
                };
                reader.refresh = None;
                if this.selected == owner
                    && this.is_foreground(cx)
                    && this.settings.is_none()
                    && this.panel == Some(Panel::LinkedThread(key.0, key.1))
                {
                    this.read_page(key, Page::Refresh);
                    cx.notify();
                }
            });
        }));
    }

    pub(super) fn reader_panel(&mut self, key: Target, width: f32, cx: &mut Context<Self>) -> Div {
        let Some(link) = self.reference_machine(key.0).filter(|_| !self.disconnected) else {
            return col()
                .flex_1()
                .items_center()
                .justify_center()
                .gap(px(10.))
                .child("This machine link is unavailable.")
                .child(
                    self.border_button("linked-settings", Act::Settings("Environments"), cx)
                        .child("Open Environments"),
                );
        };
        let name = broadcast::label(link.name.clone(), cx);
        if !self.panel_state.readers.tabs.contains_key(&key) {
            self.read_page(key, Page::Latest);
        }
        self.follow_reader(key, cx);
        let reader = &self.panel_state.readers.tabs[&key];
        let mut body = col()
            .id(format!("linked-history-{}-{}", key.0, key.1))
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .track_scroll(&reader.scroll)
            .p(px(18.))
            .gap(px(18.));
        if let Some(error) = &reader.error {
            body = body
                .items_center()
                .justify_center()
                .child(div().child(broadcast::label(error.clone(), cx)))
                .child(self.reader_button(key, "Try again", Page::Refresh, cx));
        } else if let Some(page) = &reader.page {
            if page.before_position.is_some() {
                body = body.child(row().justify_center().flex_none().child(self.reader_button(
                    key,
                    "Older messages",
                    Page::Older,
                    cx,
                )));
            }
            if page.items.is_empty() {
                body = body.child(
                    small()
                        .text_color(self.dim())
                        .child("No saved messages yet."),
                );
            }
            for item in &page.items {
                body = body.child(self.reader_message(item, cx));
            }
            if !reader.cursors.is_empty() {
                body = body.child(
                    row()
                        .justify_center()
                        .gap(px(6.))
                        .flex_none()
                        .child(self.reader_button(key, "Newer messages", Page::Newer, cx))
                        .child(self.reader_button(key, "Latest", Page::Latest, cx)),
                );
            }
        } else {
            body = body
                .items_center()
                .justify_center()
                .child(small().text_color(self.dim()).child("Reading thread…"));
        }
        let direct = self
            .other_hosts(cx)
            .into_iter()
            .find(|(_, host)| {
                host.state.environment_id == key.0
                    && host.state.threads.iter().any(|t| {
                        t.id == key.1 && !t.unsent && !t.side_chat && t.section != Section::Archived
                    })
            })
            .map(|(id, _)| id);
        let title = self.reader_title(key, cx);
        let working = if reader.page.as_ref().is_some_and(|p| p.working) {
            " · Working"
        } else {
            ""
        };
        let via = broadcast::label(self.desktop_host_name(cx), cx);
        let connect = if let Some(host) = direct {
            self.border_button("linked-direct", Act::HostThread(host, key.1), cx)
                .child("Open thread")
        } else {
            let label = "Connect to interact";
            row()
                .id("linked-connect")
                .tab_index(0)
                .aria_label(label)
                .cursor_pointer()
                .px(px(9.))
                .h(px(28.))
                .rounded(px(8.))
                .border_1()
                .border_color(self.edge())
                .text_size(px(12.))
                .hover(|s| s.bg(self.over()))
                .focus_visible(|s| s.shadow(self.inset_focus_ring(1.)))
                .child(label)
                .on_click(cx.listener(move |this, _, w, cx| {
                    let Some(link) = this.reference_machine(key.0) else {
                        return;
                    };
                    let endpoint = crate::client::Endpoint::Direct(link.address.clone());
                    this.act(Act::Settings("Environments"), w, cx);
                    if this.settings.is_some() {
                        this.add_environment(Some(&endpoint), w, cx);
                    }
                }))
        };
        col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .child(
                row()
                    .flex_none()
                    .px(px(14.))
                    .gap(px(8.))
                    .h(px(36.))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_weight(weight())
                            .child(title),
                    )
                    .child(spacer())
                    .child(
                        small()
                            .min_w_0()
                            .truncate()
                            .text_color(self.dim())
                            .child(format!("on {name}")),
                    )
                    .when(!self.panel_maximized(), |r| {
                        r.child(
                            self.reader_tool("linked-main", "arrow-up-right", "Open in main view")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.promote_reader(key);
                                    cx.notify();
                                })),
                        )
                    })
                    .child(
                        self.reader_tool("linked-close", "x", "Close")
                            .on_click(cx.listener(move |this, _, w, cx| {
                                if this.panel_state.readers.promoted == Some(key) {
                                    this.panel_state.maximized = false;
                                }
                                this.close_tab(Panel::LinkedThread(key.0, key.1), w, cx);
                            })),
                    ),
            )
            .child(body)
            .child(
                row()
                    .flex_none()
                    .m(px(12.))
                    .gap(px(8.))
                    .p(px(11.))
                    .rounded(px(14.))
                    .border_1()
                    .border_color(self.edge())
                    .bg(self.surface())
                    .when(width < 360., |s| s.flex_col().items_start())
                    .child(
                        col()
                            .min_w_0()
                            .gap(px(3.))
                            .when(width >= 360., |s| s.flex_1())
                            .child(
                                row()
                                    .gap(px(5.))
                                    .child(icon("eye").size(px(14.)))
                                    .child("Read-only"),
                            )
                            .child(
                                small()
                                    .truncate()
                                    .text_color(self.dim())
                                    .child(format!("On {name} via {via}{working}")),
                            ),
                    )
                    .child(connect),
            )
    }
}
