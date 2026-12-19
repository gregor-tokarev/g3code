use super::*;
use g3_server::transport::pairing::Scope;
use serde_json::{Value, json};
mod definitions;
mod inbox;
mod transcript;
use WorkflowRequest as Command;

const GUIDE: &str = "https://github.com/pingdotgg/t3code/blob/main/docs/user/workflows.md";

enum Confirm {
    Discard(bool),
    Delete,
    Cancel(Id, String),
    Leave(Act),
    Quit,
}

struct Draft {
    file: String,
    input: Entity<EditorState>,
    baseline: Option<String>,
    stale: Option<String>,
    revision: String,
    saved: bool,
}
impl Draft {
    fn dirty(&self, cx: &App) -> bool {
        self.input.read(cx).value().as_ref() != self.baseline.as_deref().unwrap_or("")
    }
}

pub(super) struct Page {
    restore_sidebar: bool,
    _clock: Task<()>,
    data: WorkflowPage,
    pending: HashMap<u64, Command>,
    error: Option<String>,
    definitions: bool,
    draft: Option<Draft>,
    creating: bool,
    name: Entity<InputState>,
    confirm: Option<Confirm>,
    all: bool,
    filter: Entity<InputState>,
    reason: Entity<TextareaState>,
    active_question: Option<(Id, String)>,
    reasons: HashMap<(Id, String), String>,
    selected: Option<Id>,
    step: Option<(Id, String)>,
    transcript: Option<transcript::Transcript>,
    kind: Option<String>,
    workflow: Option<String>,
    mobile_open: bool,
    newest: bool,
    menu: Option<bool>,
    picked: Option<usize>,
    expanded: bool,
    focus_row: bool,
    answered: HashSet<(Id, String)>,
    closed_elsewhere: Option<(Id, WorkflowStep)>,
    read_only: bool,
    can_answer: bool,
}

impl Page {
    pub(super) fn confirming(&self) -> bool {
        self.confirm.is_some()
    }
    pub(super) fn dirty(&self, cx: &App) -> bool {
        self.draft.as_ref().is_some_and(|d| d.dirty(cx))
    }
    fn saving(&self) -> bool {
        self.pending
            .values()
            .any(|c| matches!(c, Command::Save { .. } | Command::Delete { .. }))
    }
    fn set_error(&mut self, error: String) {
        self.error = Some(error);
    }
}

impl Workspace {
    pub(super) fn guard_workflows(&mut self, act: &Act, cx: &mut Context<Self>) -> bool {
        if let Some(page) = &mut self.workflows
            && page.dirty(cx)
            && matches!(
                act,
                Act::Open(_)
                    | Act::New(_)
                    | Act::Home
                    | Act::Inbox(_)
                    | Act::Back
                    | Act::Forward
                    | Act::InboxBack
            )
        {
            self.menu = None;
            page.confirm = Some(Confirm::Leave(act.clone()));
            cx.notify();
            return true;
        }
        false
    }

    pub(super) fn workflow_quit(&mut self, cx: &mut Context<Self>) -> bool {
        if let Some(page) = &mut self.workflows
            && page.dirty(cx)
        {
            page.confirm = Some(Confirm::Quit);
            cx.notify();
            return true;
        }
        false
    }

    pub(super) fn leave_workflows(&mut self) {
        if self.workflows.take().is_some_and(|p| p.restore_sidebar) {
            self.sidebar = true;
        }
    }

    pub(super) fn open_workflows(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.inbox = None;
        self.settings = None;
        self.save_draft();
        if self.workflows.is_none() {
            let name = cx.new(|cx| InputState::new(w, cx).placeholder("release.ts"));
            let filter = cx.new(|cx| InputState::new(w, cx).placeholder("Filter"));
            let reason = cx.new(|cx| {
                TextareaState::new(w, cx)
                    .submit_on_enter(false)
                    .placeholder("Reason (r). Goes with whichever answer you pick.")
            });
            let allowed = |scope| {
                self.state
                    .client_scopes
                    .as_ref()
                    .is_none_or(|s| s.contains(&scope))
            };
            cx.subscribe_in(&filter, w, |this, _, e: &InputEvent, w, cx| {
                if !matches!(e, InputEvent::Change) {
                    return;
                }
                if this.in_workflow_transcript() {
                    this.close_workflow_transcript(w, cx);
                    if let Some(page) = &this.workflows {
                        page.filter.update(cx, |field, cx| field.focus(w, cx));
                    }
                }
                if let Some(page) = &mut this.workflows {
                    page.picked = None;
                    page.expanded = false;
                    page.sync_question(w, cx);
                }
                cx.notify();
            })
            .detach();
            cx.observe(&name, |_, _, cx| cx.notify()).detach();
            cx.observe(&reason, |_, _, cx| cx.notify()).detach();
            let clock = cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor()
                        .timer(std::time::Duration::from_secs(1))
                        .await;
                    if this
                        .update(cx, |this, cx| {
                            if let Some(p) = &this.workflows
                                && !p.definitions
                                && !p.data.runs.is_empty()
                            {
                                cx.notify();
                            }
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            });
            self.workflows = Some(Page {
                restore_sidebar: self.sidebar,
                _clock: clock,
                data: Default::default(),
                pending: Default::default(),
                error: None,
                definitions: false,
                draft: None,
                creating: false,
                name,
                confirm: None,
                all: true,
                filter,
                reason,
                active_question: None,
                reasons: Default::default(),
                selected: None,
                step: None,
                transcript: None,
                kind: None,
                workflow: None,
                mobile_open: false,
                newest: false,
                menu: None,
                picked: None,
                expanded: false,
                focus_row: false,
                answered: Default::default(),
                closed_elsewhere: None,
                read_only: !allowed(Scope::TerminalUse),
                can_answer: allowed(Scope::Operate),
            });
        }
        self.sidebar = false;
        self.workflow_send(Command::List);
        self.focus.focus(w, cx);
        cx.notify();
    }

    pub(super) fn workflow_send(&mut self, command: Command) {
        let Some(page) = &mut self.workflows else {
            return;
        };
        if !matches!(command, Command::List) {
            page.error = None;
        }
        match self.client.send(Request::Workflow(command.clone())) {
            Ok(serial) => {
                page.pending.insert(serial, command);
            }
            Err(e) => page.set_error(e.to_string()),
        }
    }

    pub(super) fn workflow_reply(
        &mut self,
        serial: u64,
        event: &api::Event,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(page) = &mut self.workflows else {
            return false;
        };
        let Some(command) = page.pending.remove(&serial) else {
            return false;
        };
        match event {
            api::Event::Error(error) => page.set_error(error.clone()),
            api::Event::Workflows(data) => {
                if !page.all
                    && let Some((id, name)) = &page.active_question
                    && !matches!(&command, Command::Signal {run, wait, ..} if run == id && wait == name)
                    && data.runs.iter().any(|r| r.id == *id && r.asks().is_none())
                    && let Some(q) = page
                        .data
                        .runs
                        .iter()
                        .find(|r| r.id == *id)
                        .and_then(WorkflowRun::asks)
                {
                    // Keep the question the user was reading until they choose
                    // another row. A late keystroke must never answer the next one.
                    page.closed_elsewhere = Some((*id, q.clone()));
                    page.selected = Some(*id);
                    if page.reason.read(cx).focus_handle(cx).is_focused(w) {
                        self.focus.focus(w, cx);
                    }
                }
                page.data = (**data).clone();
                if let Command::Delete { ref file, .. } = command
                    && page.draft.as_ref().is_some_and(|draft| draft.file == *file)
                {
                    page.draft = None;
                    page.definitions = true;
                }
                if let Command::Signal { run, ref wait, .. } = command {
                    let key = (run, wait.clone());
                    page.answered.insert(key.clone());
                    if page
                        .closed_elsewhere
                        .as_ref()
                        .is_some_and(|(id, q)| *id == run && q.name == *wait)
                    {
                        page.closed_elsewhere = None;
                    }
                    page.reasons.remove(&key);
                    if page.active_question.as_ref() == Some(&key) {
                        page.focus_row = page.all;
                        page.picked = None;
                        page.expanded = false;
                        page.reason
                            .update(cx, |input, cx| input.set_value("", w, cx));
                        self.focus.focus(w, cx);
                        if !page.all {
                            page.selected = page
                                .visible(cx)
                                .into_iter()
                                .find(|r| r.asks().is_some())
                                .map(|r| r.id);
                        }
                    }
                }
                page.sync_question(w, cx);
                if let Some(d) = &page.draft
                    && let Some(file) = page.data.files.iter().find(|f| f.file == d.file)
                    && !file.revision.is_empty()
                    && file.revision != d.revision
                    && !page.saving()
                    && !page.pending.values().any(|c| matches!(c, Command::Read(_)))
                {
                    let file = d.file.clone();
                    self.workflow_send(Command::Read(file));
                }
            }
            api::Event::WorkflowFile { file, source } => {
                let rev = page
                    .data
                    .files
                    .iter()
                    .find(|f| f.file == *file)
                    .map(|f| f.revision.clone())
                    .unwrap_or_default();
                if let Some(d) = &mut page.draft {
                    if d.file != *file {
                        return true;
                    }
                    d.revision = rev;
                    if matches!(command, Command::Save { .. }) {
                        d.baseline = Some(source.clone());
                        d.saved = true;
                        d.stale = None;
                    } else if d.baseline.as_ref() == Some(source) {
                        d.stale = None;
                    } else if d.dirty(cx) {
                        d.stale = Some(source.clone());
                    } else {
                        self.workflow_edit(file.clone(), Some(source.clone()), w, cx);
                    }
                } else if page.definitions && matches!(command, Command::Read(_)) {
                    self.workflow_edit(file.clone(), Some(source.clone()), w, cx);
                }
            }
            _ => {}
        }
        cx.notify();
        true
    }

    fn workflow_route(&mut self, definitions: bool, w: &mut Window, cx: &mut Context<Self>) {
        self.close_workflow_transcript(w, cx);
        let Some(page) = &mut self.workflows else {
            return;
        };
        if page.dirty(cx) {
            page.confirm = Some(Confirm::Discard(definitions));
            return;
        }
        page.draft = None;
        page.creating = false;
        page.definitions = definitions;
        page.menu = None;
        page.error = None;
        self.focus.focus(w, cx);
    }

    fn workflow_confirm(&mut self, accept: bool, w: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(w, cx);
        let Some(page) = &mut self.workflows else {
            return;
        };
        let dialog = page.confirm.take();
        if !accept {
            return;
        }
        match dialog {
            Some(Confirm::Cancel(id, _)) => {
                self.workflow_send(Command::Cancel(id, "Cancelled".into()))
            }
            Some(Confirm::Discard(definitions)) => {
                page.draft = None;
                self.workflow_route(definitions, w, cx);
            }
            Some(Confirm::Delete) => {
                if let Some(d) = &page.draft
                    && let Some(old) = &d.baseline
                {
                    let command = Command::Delete {
                        file: d.file.clone(),
                        previous: old.clone(),
                    };
                    self.workflow_send(command);
                }
            }
            Some(Confirm::Leave(action)) => {
                self.leave_workflows();
                self.act(action, w, cx);
            }
            Some(Confirm::Quit) => {
                self.leave_workflows();
                self.act(Act::Quit, w, cx);
            }
            None => {}
        }
    }

    pub(super) fn workflow_key(
        &mut self,
        key: &str,
        primary: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.in_workflow_transcript() && (key == "escape" || primary && key == "[") {
            self.close_workflow_transcript(w, cx);
            return true;
        }
        let Some(page) = &mut self.workflows else {
            return false;
        };
        if page.confirm.is_some() {
            if matches!(key, "enter" | "escape") {
                self.workflow_confirm(key == "enter", w, cx);
            }
            return true;
        }
        match (primary, key) {
            (true, "s") if page.draft.is_some() => self.workflow_save(cx),
            (true, "b") => self.act(Act::Sidebar, w, cx),
            (true, "k") => self.act(Act::Menu(Menu::Palette), w, cx),
            (true, ",") => self.act(Act::Settings("General"), w, cx),
            (true, "r") => self.workflow_send(Command::List),
            (_, "escape" | "[") if (key == "escape" || primary) && page.creating => {
                page.creating = false;
                self.focus.focus(w, cx);
            }
            (_, "escape" | "[") if (key == "escape" || primary) && page.definitions => {
                let back = page.draft.is_some();
                self.workflow_route(back, w, cx);
            }
            (true, "[") => self.act(Act::InboxBack, w, cx),
            (false, "enter") if page.creating => self.workflow_create(w, cx),
            _ if page.definitions => return false,
            _ => return self.workflow_inbox_key(key, primary, w, cx),
        }
        true
    }

    fn workflow_button_base(
        &self,
        id: impl Into<SharedString>,
        cx: &Context<Self>,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Stateful<Div> {
        row()
            .id(id.into())
            .h(px(28.))
            .flex_none()
            .rounded(px(8.))
            .gap(px(5.))
            .px(px(8.))
            .items_center()
            .justify_center()
            .cursor_pointer()
            .font_weight(weight())
            .whitespace_nowrap()
            .on_click(cx.listener(move |this, _, w, cx| {
                action(this, w, cx);
                cx.notify();
                cx.stop_propagation();
            }))
    }
    fn workflow_button(
        &self,
        id: impl Into<SharedString>,
        cx: &Context<Self>,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Stateful<Div> {
        self.workflow_button_base(id, cx, action)
            .hover(|d| d.bg(self.over()))
    }
    fn workflow_border(&self) -> Rgba {
        if self.state.options.light {
            rgb(0xe1e1e1)
        } else {
            rgb(0x303030)
        }
    }

    pub(super) fn workflow_view(
        &self,
        page: &Page,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut header = row()
            .flex_none()
            .h(scale::titlebar_height())
            .border_b_1()
            .border_color(self.edge())
            .pl(
                if self.sidebar_space(w) == 0. && cfg!(target_os = "macos") {
                    scale::macos_inset(84.)
                } else {
                    px(10.)
                },
            )
            .when(self.sidebar_space(w) == 0., |d| {
                d.child(
                    self.button("wf-sidebar", Act::Sidebar, cx)
                        .w(px(28.))
                        .px_0()
                        .child(icon("panel-left"))
                        .mr(px(4.)),
                )
            })
            .child(
                self.workflow_button_base("wf-home", cx, |this, w, cx| {
                    this.workflow_route(false, w, cx)
                })
                .text_color(if page.definitions {
                    self.dim()
                } else {
                    self.fg()
                })
                .hover(|d| d.bg(self.bg()))
                .child("Workflows"),
            );
        if page.definitions {
            header = self.definitions_header(header, page, cx);
        } else {
            let mut tabs = row()
                .bg(self.surface())
                .flex_none()
                .rounded(px(8.))
                .p(px(3.))
                .gap(px(2.));
            for (all, label) in [(false, "Needs you"), (true, "All runs")] {
                tabs = tabs.child(
                    self.workflow_button(label, cx, move |this, w, cx| {
                        this.close_workflow_transcript(w, cx);
                        if let Some(p) = &mut this.workflows {
                            p.all = all;
                            p.expanded = false;
                            p.menu = None;
                            p.picked = None;
                            p.focus_row = false;
                            p.sync_question(w, cx);
                            this.focus.focus(w, cx);
                        }
                    })
                    .h(px(24.))
                    .px(px(6.))
                    .rounded(px(6.))
                    .text_color(if page.all == all {
                        self.fg()
                    } else {
                        self.dim()
                    })
                    .when(page.all == all, |s| s.bg(self.over()))
                    .child(label),
                );
            }
            header = header.child(drag_region(cx)).child(tabs).child(
                self.workflow_button("wf-defs", cx, |this, w, cx| {
                    this.workflow_route(true, w, cx)
                })
                .ml(px(12.))
                .bg(self.surface())
                .border_1()
                .border_color(self.workflow_border())
                .child(icon("file-code-corner"))
                .child("Definitions"),
            );
        }
        let mut body = col().size_full().child(header.child(self.controls(cx)));
        if let Some(error) = page.error.as_ref().or(page.data.problem.as_ref()) {
            body = body.child(
                small()
                    .text_color(rgb(0xef5b5b))
                    .p(px(12.))
                    .child(error.clone()),
            );
        }
        if !self.state.options.workflows_enabled() {
            body = body.child(self.workflow_empty(
                "Workflows are off",
                "Turn them on under Settings → Labs.",
                None,
            ));
        } else if page.definitions {
            body = body.child(self.workflow_definitions(page, w, cx));
        } else if page.data.files.is_empty() && page.data.runs.is_empty() {
            body=body.child(self.workflow_empty("No workflow runs yet","A workflow ties agents, code, schedules and questions to you into one run that survives restarts. Write one",Some(cx)));
        } else {
            body = body.child(self.workflow_inbox(page, w, cx));
        }
        body
    }

    fn workflow_empty(
        &self,
        heading: &'static str,
        text: &'static str,
        links: Option<&Context<Self>>,
    ) -> Div {
        col()
            .flex_1()
            .min_h_0()
            .p(px(24.))
            .items_center()
            .justify_center()
            .child(
                row()
                    .relative()
                    .size(px(36.))
                    .rounded(px(9.))
                    .bg(self.surface())
                    .border_1()
                    .border_color(self.workflow_border())
                    .justify_center()
                    .child(icon("workflow").text_color(self.fg())),
            )
            .child(
                title(heading)
                    .text_size(px(20.))
                    .line_height(px(28.))
                    .mt(px(24.)),
            )
            .child(
                div()
                    .max_w(px(376.))
                    .text_center()
                    .mt(px(4.))
                    .line_height(px(20.))
                    .text_color(self.dim())
                    .child(text),
            )
            .when_some(links, |d, cx| {
                d.child(
                    row()
                        .text_color(self.dim())
                        .line_height(px(20.))
                        .child("under ")
                        .child(
                            self.workflow_button("definitions-link", cx, |this, w, cx| {
                                this.workflow_route(true, w, cx)
                            })
                            .font_weight(FontWeight::NORMAL)
                            .px_0()
                            .h(px(20.))
                            .underline()
                            .child("Definitions"),
                        )
                        .child(", or ask an agent to. ")
                        .child(
                            self.workflow_button("workflow-guide", cx, |_, _, cx| {
                                cx.open_url(GUIDE)
                            })
                            .font_weight(FontWeight::NORMAL)
                            .px_0()
                            .h(px(20.))
                            .underline()
                            .child("Read the guide"),
                        ),
                )
            })
    }

    pub(super) fn workflow_dialog(&self, cx: &Context<Self>) -> Option<Div> {
        let page = self.workflows.as_ref()?;
        let (heading, description) = match page.confirm.as_ref()? {
            Confirm::Discard(_) | Confirm::Leave(_) | Confirm::Quit => (
                "Leave without saving?".to_owned(),
                "Your changes to this file are lost.",
            ),
            Confirm::Delete => (
                format!("Delete {}?", page.draft.as_ref()?.file),
                "The workflows it defines can no longer be started.",
            ),
            Confirm::Cancel(_, name) => (
                format!("Cancel {name}?"),
                "Its agents stop and the run cannot be resumed.",
            ),
        };
        Some(
            div()
                .absolute()
                .inset_0()
                .flex()
                .justify_center()
                .items_center()
                .child(
                    div()
                        .id("wf-confirm-bg")
                        .bg(rgb(0).opacity(0.55))
                        .absolute()
                        .inset_0()
                        .occlude()
                        .on_click(cx.listener(|this, _, w, cx| {
                            this.workflow_confirm(false, w, cx);
                            cx.notify();
                        })),
                )
                .child(
                    col()
                        .id("wf-confirm")
                        .occlude()
                        .w(px(512.))
                        .max_w_full()
                        .rounded(px(16.))
                        .overflow_hidden()
                        .bg(self.bg())
                        .border_1()
                        .border_color(self.edge())
                        .child(
                            col()
                                .p(px(24.))
                                .gap(px(8.))
                                .child(title(heading).text_size(px(20.)).line_height(px(28.)))
                                .child(div().text_color(self.dim()).child(description)),
                        )
                        .child(
                            row()
                                .border_t_1()
                                .border_color(self.edge())
                                .bg(self.surface())
                                .py(px(16.))
                                .px(px(24.))
                                .gap(px(8.))
                                .justify_end()
                                .child(
                                    self.workflow_button("wf-no", cx, |this, w, cx| {
                                        this.workflow_confirm(false, w, cx)
                                    })
                                    .h(px(32.))
                                    .border_1()
                                    .border_color(self.workflow_border())
                                    .child("Cancel"),
                                )
                                .child(
                                    self.workflow_button("wf-yes", cx, |this, w, cx| {
                                        this.workflow_confirm(true, w, cx)
                                    })
                                    .h(px(32.))
                                    .px(px(12.))
                                    .text_color(rgb(0xffffff))
                                    .bg(rgb(0xfd3c49))
                                    .child("Confirm"),
                                ),
                        ),
                ),
        )
    }
}
