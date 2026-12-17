use super::*;
mod dialog;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    Add,
    Edit,
    Import,
    Remove,
}

struct Var {
    key: Entity<InputState>,
    value: Entity<InputState>,
    secret: bool,
    saved: Option<String>,
}
fn placeholder(http: bool) -> &'static str {
    if http { "Authorization" } else { "API_KEY" }
}
fn input(
    value: &str,
    hint: &'static str,
    masked: bool,
    w: &mut Window,
    cx: &mut Context<Workspace>,
) -> Entity<InputState> {
    let input = cx.new(|cx| {
        InputState::new(w, cx)
            .default_value(value.to_owned())
            .masked(masked)
            .placeholder(hint)
    });
    cx.subscribe(&input, |this, _, e: &InputEvent, cx| {
        if matches!(e, InputEvent::Change)
            && let Some(editor) = &mut this.preferences.gateway.editor
        {
            editor.error = None;
        }
        cx.notify();
    })
    .detach();
    input
}

impl Var {
    fn new(var: Variable, http: bool, w: &mut Window, cx: &mut Context<Workspace>) -> Self {
        Self {
            key: input(&var.name, placeholder(http), false, w, cx),
            value: input(
                &var.value,
                if var.saved.is_some() {
                    "Saved. Type to replace it."
                } else {
                    "Value"
                },
                var.secret,
                w,
                cx,
            ),
            secret: var.secret,
            saved: var.saved,
        }
    }
}

pub(super) struct Editor {
    mode: Mode,
    revision: u64,
    original: Entry,
    name: Entity<InputState>,
    command: Entity<InputState>,
    url: Entity<InputState>,
    args: Entity<TextareaState>,
    http: bool,
    manual: bool,
    variables: Vec<Var>,
    client: Entity<InputState>,
    secret: Entity<InputState>,
    issuer: Entity<InputState>,
    endpoint: Entity<InputState>,
    error: Option<Problem>,
    scroll: ScrollHandle,
}
impl Editor {
    fn draft(&self, cx: &App) -> Entry {
        let text = |input: &Entity<InputState>| input.read(cx).value().trim().to_owned();
        let registration = (self.http && self.manual).then(|| Registration {
            client_id: text(&self.client),
            client_secret: self.secret.read(cx).value().to_string(),
            issuer: text(&self.issuer),
            token_endpoint: text(&self.endpoint),
            saved: self.original.registration.as_ref().is_some_and(|o| o.saved),
        });
        let args = self.args.read(cx).value().to_string();
        let args = if self.http {
            vec![]
        } else if args == self.original.args.join("\n") {
            self.original.args.clone()
        } else {
            args.lines()
                .filter(|s| !s.trim().is_empty())
                .map(str::to_owned)
                .collect()
        };
        Entry {
            name: if self.mode == Mode::Edit {
                self.original.name.clone()
            } else {
                text(&self.name)
            },
            http: self.http,
            address: text(if self.http { &self.url } else { &self.command }),
            args,
            registration,
            variables: self
                .variables
                .iter()
                .map(|v| Variable {
                    name: text(&v.key),
                    value: v.value.read(cx).value().to_string(),
                    secret: v.secret,
                    saved: v.saved.clone(),
                })
                .collect(),
        }
    }
    fn show_error(&mut self, problem: Problem, w: &mut Window, cx: &mut Context<Workspace>) {
        self.error = Some(problem);
        let field = match problem.0 {
            Field::Name => Some(&self.name),
            Field::Command => Some(&self.command),
            Field::Url => Some(&self.url),
            Field::ClientId => Some(&self.client),
            Field::Issuer => Some(&self.issuer),
            Field::Token => Some(&self.endpoint),
            Field::Variable(i) => self.variables.get(i).map(|v| {
                if v.key.read(cx).value().is_empty() {
                    &v.key
                } else {
                    &v.value
                }
            }),
            Field::General => None,
        };
        if let Some(field) = field {
            field.update(cx, |f, cx| f.focus(w, cx));
        }
        if matches!(problem.0, Field::Name | Field::Command | Field::Url) {
            self.scroll.set_offset(Point::default());
        } else {
            self.scroll.scroll_to_bottom();
        }
    }
}

impl Workspace {
    pub(super) fn open_server(
        &mut self,
        mode: Mode,
        entry: Entry,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(server) = &self.client.local else {
            return;
        };
        if self.preferences.scope.is_some() {
            return;
        }
        let view = server.gateway_view();
        if !view.enabled {
            return;
        }
        let http = entry.http;
        let name = input(&entry.name, "", false, w, cx);
        let args = cx.new(|cx| TextareaState::new(w, cx).default_value(entry.args.join("\n")));
        let command = input(if http { "" } else { &entry.address }, "npx", false, w, cx);
        let url = input(
            if http { &entry.address } else { "" },
            "https://",
            false,
            w,
            cx,
        );
        if mode != Mode::Remove {
            let focus = if mode != Mode::Edit {
                &name
            } else if http {
                &url
            } else {
                &command
            };
            focus.update(cx, |f, cx| f.focus(w, cx));
        }
        let oauth = entry.registration.clone().unwrap_or_default();
        self.preferences.gateway.menu = None;
        self.preferences.gateway.editor = Some(Editor {
            mode,
            revision: view.revision,
            name,
            command,
            url,
            args,
            http,
            manual: entry.registration.is_some(),
            variables: entry
                .variables
                .iter()
                .cloned()
                .map(|v| Var::new(v, http, w, cx))
                .collect(),
            client: input(&oauth.client_id, "", false, w, cx),
            secret: input(
                "",
                if oauth.saved {
                    "Saved. Type to replace it."
                } else {
                    "Only if the client has one"
                },
                true,
                w,
                cx,
            ),
            issuer: input(&oauth.issuer, "https://", false, w, cx),
            endpoint: input(&oauth.token_endpoint, "https://", false, w, cx),
            original: entry,
            error: None,
            scroll: ScrollHandle::new(),
        });
        self.preferences.dialog = Some(Dialog::Gateway);
    }
    fn close_server(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.preferences.gateway.editor = None;
        self.preferences.dialog = None;
        self.focus.focus(w, cx);
        cx.notify();
    }
    fn submit_server(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.preferences.gateway.editor.as_mut() else {
            return;
        };
        let Some(server) = self.client.local.as_ref() else {
            return;
        };
        if self.preferences.scope.is_some() {
            return;
        }
        let remove = editor.mode == Mode::Remove;
        let mut name = editor.original.name.clone();
        let change = if remove {
            Change::Remove(name.clone())
        } else {
            let entry = editor.draft(cx);
            name = entry.name.clone();
            Change::Save(
                (editor.mode == Mode::Edit).then(|| name.clone()),
                Box::new(entry),
            )
        };
        if let Err(problem) = server.update_gateway(editor.revision, change) {
            editor.show_error(problem, w, cx);
            cx.notify();
            return;
        }
        self.close_server(w, cx);
        self.preferences.gateway.checks.remove(&name);
        if remove {
            self.toast = Some(format!("Removed {name}"));
        } else {
            self.check_gateway(name, cx);
        }
    }
    pub(in crate::ui::settings) fn gateway_key(
        &mut self,
        key: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if key == "escape" && self.preferences.gateway.menu.take().is_some() {
            cx.notify();
            return true;
        }
        if self.preferences.dialog != Some(Dialog::Gateway) {
            return false;
        }
        if key == "escape" {
            self.close_server(w, cx);
            return true;
        }
        if key == "enter"
            && self.preferences.gateway.editor.as_ref().is_some_and(|e| {
                e.mode != Mode::Remove && !e.args.read(cx).focus_handle(cx).is_focused(w)
            })
        {
            self.submit_server(w, cx);
            return true;
        }
        false
    }
}
