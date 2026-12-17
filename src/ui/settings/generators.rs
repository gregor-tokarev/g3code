use super::thread_defaults::ModelTarget;
use super::*;

const SERVICES: [GeneratorService; 4] = [
    GeneratorService::OpenAI,
    GeneratorService::OpenRouter,
    GeneratorService::Anthropic,
    GeneratorService::Custom,
];
pub(super) const TASKS: [(&str, &str); 2] = [
    (
        "thread.title-model",
        "Thread titles and other generated text",
    ),
    (
        "source.text-model",
        "Commit messages, pull requests, and branch names",
    ),
];

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Screen {
    Connect,
    Tasks,
    Remove,
    Models,
}
#[derive(Default)]
pub(super) struct Generators {
    editor: Option<Editor>,
    menu: Option<Id>,
    pending: Option<(u64, Pending)>,
}

struct Editor {
    id: Id,
    revision: Option<Id>,
    editing: bool,
    screen: Screen,
    service: GeneratorService,
    key: Entity<InputState>,
    name: Entity<InputState>,
    endpoint: Entity<InputState>,
    search: Entity<InputState>,
    scroll: ScrollHandle,
    focus: provider_form::DialogFocus,
    services: [FocusHandle; 4],
    error: Option<String>,
    tests: HashMap<usize, (String, Result<(), String>)>,
}

#[derive(Clone, Copy)]
enum Pending {
    Connect,
    Toggle,
    Remove,
    Refresh,
    Test(usize),
}

fn icon_for(service: GeneratorService) -> Svg {
    match service {
        GeneratorService::Custom => icon("server"),
        _ => provider_icon(service.label()),
    }
    .size(px(20.))
}

impl Editor {
    fn valid(&self, cx: &App) -> bool {
        if self.service == GeneratorService::Custom {
            url::Url::parse(self.endpoint.read(cx).value().trim()).is_ok_and(|u| {
                matches!(u.scheme(), "http" | "https")
                    && u.has_host()
                    && u.username().is_empty()
                    && u.password().is_none()
                    && u.query().is_none()
                    && u.fragment().is_none()
            })
        } else {
            self.revision.is_some() || !self.key.read(cx).value().trim().is_empty()
        }
    }
}

impl Workspace {
    pub(in crate::ui) fn text_generator_badge(&self, g: &TextGenerator, large: bool) -> AnyElement {
        let size = if large { 20. } else { 16. };
        let service = match g.service {
            GeneratorService::Custom => {
                let url = url::Url::parse(&g.endpoint).ok();
                match url.as_ref().and_then(|u| u.host_str()) {
                    Some("api.openai.com") => Some("OpenAI"),
                    Some(host) if host == "openrouter.ai" || host.ends_with(".openrouter.ai") => {
                        Some("OpenRouter")
                    }
                    Some(host)
                        if host.contains("ollama")
                            || url.as_ref().and_then(|u| u.port()) == Some(11434) =>
                    {
                        Some("Ollama")
                    }
                    _ => None,
                }
            }
            service => Some(service.label()),
        };
        if let Some(service) = service {
            return provider_icon(service)
                .size(px(size))
                .text_color(self.dim())
                .into_any_element();
        }
        let initials = g
            .name
            .split_whitespace()
            .filter_map(|w| w.chars().next())
            .take(if large { 2 } else { 1 })
            .collect::<String>()
            .to_uppercase();
        row()
            .relative()
            .size(px(size))
            .flex_none()
            .rounded(px(5.))
            .border_1()
            .border_color(self.edge())
            .bg(self.surface())
            .justify_center()
            .font_weight(weight())
            .text_size(px(if large { 9. } else { 10. }))
            .line_height(px(size - 2.))
            .child(initials)
            .when(large, |s| {
                s.child(
                    div()
                        .absolute()
                        .right(px(-4.))
                        .bottom(px(-4.))
                        .rounded_full()
                        .size(px(9.))
                        .bg(self.dim())
                        .border_1()
                        .border_color(self.bg()),
                )
            })
            .into_any_element()
    }

    fn open_generator(
        &mut self,
        id: Option<Id>,
        screen: Screen,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.client.remote || self.preferences.generators.pending.is_some() {
            return;
        }
        let existing = id.and_then(|id| self.state.generators.iter().find(|g| g.id == id));
        if existing.is_none() && id.is_some() {
            return;
        }
        let service = existing.map_or(GeneratorService::OpenAI, |g| g.service);
        let key = cx.new(|cx| {
            InputState::new(w, cx).masked(true).placeholder(
                if existing.is_some_and(|g| g.has_key) {
                    "Configured"
                } else {
                    "Not set"
                },
            )
        });
        let name = cx.new(|cx| {
            InputState::new(w, cx)
                .placeholder(service.label())
                .default_value(existing.map(|g| g.name.clone()).unwrap_or_default())
        });
        let endpoint = cx.new(|cx| {
            InputState::new(w, cx)
                .placeholder("http://localhost:11434/v1")
                .default_value(existing.map(|g| g.endpoint.clone()).unwrap_or_default())
        });
        let search = cx.new(|cx| InputState::new(w, cx).placeholder("Search models"));
        let revision = existing.map(|g| g.revision);
        let id = id.unwrap_or_else(Id::new_v4);
        for field in [&key, &name, &endpoint, &search] {
            cx.subscribe(field, move |this, e, ev: &InputEvent, cx| {
                if let Some(edit) = &mut this.preferences.generators.editor
                    && edit.id == id
                    && [&edit.name, &edit.endpoint, &edit.search, &edit.key]
                        .into_iter()
                        .any(|field| field == &e)
                {
                    if matches!(ev, InputEvent::Change) {
                        edit.error = None;
                    }
                    cx.notify();
                }
            })
            .detach();
        }
        let input = if screen == Screen::Models {
            &search
        } else {
            &key
        };
        if screen == Screen::Models && existing.is_some_and(|g| g.catalog.models.len() > 8)
            || screen == Screen::Connect && revision.is_none()
        {
            input.update(cx, |state, cx| state.focus(w, cx));
        } else {
            self.focus.focus(w, cx);
        }
        self.preferences.generators.menu = None;
        self.preferences.generators.editor = Some(Editor {
            id,
            revision,
            editing: revision.is_some(),
            screen,
            service,
            key,
            name,
            endpoint,
            search,
            scroll: ScrollHandle::default(),
            focus: provider_form::DialogFocus::new(cx),
            services: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            error: None,
            tests: Default::default(),
        });
        self.preferences.dialog = Some(Dialog::Generator);
        cx.notify();
    }

    fn close_generator(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.preferences.dialog = None;
        if self
            .preferences
            .generators
            .editor
            .take()
            .is_some_and(|e| !e.editing && e.screen == Screen::Connect)
        {
            self.preferences
                .discovery
                .control(&"new-generator".into(), cx)
                .focus(w, cx);
        } else {
            self.focus.focus(w, cx);
        }
        cx.notify();
    }

    fn generator_command(&mut self, req: GeneratorRequest, action: Pending) {
        if self.preferences.generators.pending.is_some() || self.client.remote {
            return;
        }
        match self.client.send(Request::Generator(req)) {
            Ok(serial) => self.preferences.generators.pending = Some((serial, action)),
            Err(e) => self.toast = Some(e.to_string()),
        }
    }

    fn submit_generator(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = &self.preferences.generators.editor else {
            return;
        };
        let saved = self.state.generators.iter().find(|g| g.id == form.id);
        match form.screen {
            Screen::Connect if form.valid(cx) => {
                let key = form.key.read(cx).value().trim().to_owned();
                let action = GeneratorAction::Connect {
                    service: form.service,
                    name: form.name.read(cx).value().trim().to_owned(),
                    endpoint: form.endpoint.read(cx).value().trim().to_owned(),
                    key: (!key.is_empty()).then_some(GeneratorKey(key)),
                };
                self.generator_command(
                    GeneratorRequest {
                        id: form.id,
                        revision: form.revision,
                        action,
                    },
                    Pending::Connect,
                );
                self.focus.focus(w, cx);
            }
            Screen::Remove if saved.is_some() => self.generator_command(
                GeneratorRequest {
                    id: form.id,
                    revision: form.revision,
                    action: GeneratorAction::Remove,
                },
                Pending::Remove,
            ),
            Screen::Models | Screen::Tasks => self.close_generator(w, cx),
            _ => (),
        }
        cx.notify();
    }

    pub(in crate::ui) fn generator_response(
        &mut self,
        serial: Option<u64>,
        event: &api::Event,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((pending, action)) = self.preferences.generators.pending else {
            return false;
        };
        if serial != Some(pending) && !matches!(event, api::Event::Disconnected(_)) {
            return false;
        }
        self.preferences.generators.pending = None;
        let error = match event {
            api::Event::Error(reason) | api::Event::Disconnected(reason) => Some(reason.clone()),
            _ => None,
        };
        if let Pending::Test(index) = action {
            let key = self.generator_task(index);
            if let Some(form) = &mut self.preferences.generators.editor {
                form.tests
                    .insert(index, (key.model, error.clone().map_or(Ok(()), Err)));
            }
        } else if let Some(reason) = error {
            if let Some(form) = &mut self.preferences.generators.editor {
                form.error = Some(reason);
            } else {
                self.toast = Some(reason);
            }
        } else if matches!(action, Pending::Remove) {
            if self.preferences.dialog == Some(Dialog::Generator) {
                self.close_generator(w, cx);
            }
        } else if let Some(form) = &mut self.preferences.generators.editor
            && let api::Event::Snapshot(state) = event
            && let Some(saved) = state.generators.iter().find(|g| g.id == form.id)
        {
            form.revision = Some(saved.revision);
            form.error = None;
            if matches!(action, Pending::Connect) {
                form.screen = Screen::Tasks;
                form.tests.clear();
                form.key.update(cx, |key, cx| {
                    key.set_value("", w, cx);
                    key.set_placeholder(
                        if saved.has_key {
                            "Configured"
                        } else {
                            "Not set"
                        },
                        w,
                        cx,
                    );
                });
                self.focus.focus(w, cx);
            }
        }
        cx.notify();
        matches!(event, api::Event::Error(_) | api::Event::Ok)
    }

    pub(super) fn generator_key(
        &mut self,
        key: &str,
        shift: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if key == "escape" && self.preferences.generators.menu.take().is_some() {
            cx.notify();
            return true;
        }
        if self.preferences.dialog != Some(Dialog::Generator) || self.menu.is_some() {
            return false;
        }
        if key == "escape" {
            if let Some(editor) = &self.preferences.generators.editor
                && editor.screen == Screen::Models
                && !editor.search.read(cx).value().is_empty()
            {
                editor
                    .search
                    .update(cx, |s, cx| s.set_value("", window, cx));
            } else {
                self.close_generator(window, cx);
            }
            return true;
        }
        let Some(form) = &self.preferences.generators.editor else {
            return false;
        };
        if key == "tab" {
            form.focus.advance(shift, window, cx);
            cx.notify();
            return true;
        }
        if form.focus.scroll_key(key, window) {
            cx.notify();
            return true;
        }
        // Enter on a button activates that button, even with a valid draft.
        if key == "enter"
            && form.screen == Screen::Connect
            && [&form.key, &form.name, &form.endpoint]
                .iter()
                .any(|field| field.read(cx).focus_handle(cx).is_focused(window))
        {
            self.submit_generator(window, cx);
            return true;
        }
        false
    }

    pub(super) fn text_generators(&self, cx: &Context<Self>) -> Div {
        let mut header = self.settings_heading("Text generators").child(spacer());
        let phone = self.preferences.phone;
        if !self.client.remote {
            header = header.child(
                self.settings_button("new-generator", cx, |this, w, cx| {
                    this.open_generator(None, Screen::Connect, w, cx)
                })
                .track_focus(
                    &self
                        .preferences
                        .discovery
                        .control(&"new-generator".into(), cx),
                )
                .h(px(if phone { 28. } else { 24. }))
                .px(px(7.))
                .text_size(px(if phone { 14. } else { 12. }))
                .child(icon("plus").size(px(12.)))
                .child("Add generator"),
            );
        }
        let mut rows = Vec::new();
        if self.state.generators.is_empty() {
            rows.push(self.settings_row("No text generators yet","Add a model API to write thread titles, commit messages, and other short text without starting a coding agent.",div()).gap_0());
        }
        for generator in &self.state.generators {
            let id = generator.id;
            let enabled = generator.enabled;
            let address = generator
                .endpoint
                .split_once("://")
                .map_or(generator.endpoint.as_str(), |(_, s)| s);
            let text = if enabled {
                address.to_owned()
            } else {
                format!("Off · {address}")
            };
            let mut item = row()
                .flex_none()
                .px(px(16.))
                .py(px(12.))
                .gap(px(10.))
                .min_h(px(70.))
                .child(
                    div()
                        .pb(px(20.))
                        .child(self.text_generator_badge(generator, true)),
                )
                .child(
                    col()
                        .flex_1()
                        .min_w_0()
                        .gap(px(4.))
                        .child(
                            div()
                                .font_weight(weight())
                                .truncate()
                                .child(generator.name.clone()),
                        )
                        .child(small().text_color(self.dim()).truncate().child(text)),
                );
            if !self.client.remote {
                let request = generator.request(GeneratorAction::Enable(!enabled));
                let mut more = div().relative().child(
                    self.settings_click(
                        format!("generator-options-{id}"),
                        cx,
                        move |this, _, _| {
                            let menu = &mut this.preferences.generators.menu;
                            *menu = (*menu != Some(id)).then_some(id);
                        },
                    )
                    .aria_label(format!("More actions for {}", generator.name))
                    .when(self.preferences.generators.menu == Some(id), |s| {
                        s.bg(self.over())
                    })
                    .size(px(28.))
                    .child(
                        icon("ellipsis-vertical")
                            .size(px(16.))
                            .text_color(self.dim()),
                    ),
                );
                if self.preferences.generators.menu == Some(id) {
                    let mut actions = col()
                        .id("generator-options")
                        .w(px(160.))
                        .p(px(4.))
                        .bg(self.surface())
                        .rounded(px(8.))
                        .border_1()
                        .border_color(self.edge())
                        .shadow_lg()
                        .occlude()
                        .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                            this.preferences.generators.menu = None;
                            cx.notify();
                        }));
                    for (label, screen) in [
                        ("Edit", Screen::Connect),
                        ("Show models", Screen::Models),
                        ("Remove", Screen::Remove),
                    ] {
                        let disabled = screen == Screen::Models && !enabled;
                        actions = actions.child(
                            self.settings_click(label, cx, move |this, w, cx| {
                                if !disabled {
                                    this.open_generator(Some(id), screen, w, cx)
                                }
                            })
                            .when(disabled, |s| s.opacity(0.5))
                            .when(screen == Screen::Remove, |s| s.text_color(rgb(0xff5656)))
                            .px(px(8.))
                            .justify_start()
                            .font_weight(FontWeight::NORMAL)
                            .child(label),
                        );
                    }
                    more = more.child(
                        deferred(
                            div().absolute().right_0().top(px(32.)).child(
                                anchored()
                                    .anchor(Anchor::TopRight)
                                    .snap_to_window_with_margin(px(8.))
                                    .child(actions),
                            ),
                        )
                        .priority(5),
                    );
                }
                item = item.child(more).child(
                    self.settings_click(format!("generator-toggle-{id}"), cx, move |this, _, _| {
                        this.generator_command(request.clone(), Pending::Toggle)
                    })
                    .aria_label(format!("Enable {}", generator.name))
                    .h(px(18.))
                    .child(self.toggle_track(enabled)),
                );
            }
            rows.push(item);
        }
        col()
            .w_full()
            .flex_none()
            .gap(px(10.))
            .child(header)
            .child(self.group(rows))
    }

    fn generator_task(&self, index: usize) -> Selection {
        self.writing_model(TASKS[index].0)
    }

    fn generator_tasks(&self, g: &TextGenerator, form: &Editor, cx: &Context<Self>) -> Div {
        let count = g.catalog.models.len();
        let mut content=col().gap(px(16.)).child(div().text_color(self.dim()).child(format!("{} is connected and lists {count} model{}. Switch any of these to it, or keep what they use now.",g.name,if count==1{""}else{"s"})));
        for (index, (key, label)) in TASKS.into_iter().enumerate() {
            let selection = self.generator_task(index);
            let generator = self.state.generator(&selection.provider);
            let mut title = col().flex_1().min_w_0().child(label);
            if let Some((model, result)) = form
                .tests
                .get(&index)
                .filter(|(model, _)| model == &selection.model)
            {
                title = title.child(
                    small()
                        .text_color(if result.is_ok() {
                            self.dim()
                        } else {
                            rgb(0xff5656)
                        })
                        .child(result.as_ref().map_or_else(
                            |err| err.clone(),
                            |_| format!("{model} answered. It works."),
                        )),
                );
            } else if index != 0 && !self.state.options.preferences.contains_key(key) {
                title = title.child(muted_label("Follows the text generation model"));
            }
            let button = self
                .writer_picker(ModelTarget::GeneratorTask(index), &selection, label, cx)
                .max_w(px(185.));
            let mut line = row().gap(px(8.)).child(title).child(button);
            if let Some(generator) =
                generator.filter(|g| g.enabled && g.catalog.models.contains(&selection.model))
            {
                let command = generator.request(GeneratorAction::Test(selection.model));
                line = line.child(
                    self.settings_button(
                        format!("test-generator-{index}"),
                        cx,
                        move |this, _, _| {
                            this.generator_command(command.clone(), Pending::Test(index))
                        },
                    )
                    .h(px(24.))
                    .px(px(7.))
                    .text_size(px(12.))
                    .child("Test"),
                );
            }
            content = content.child(line);
        }
        content
    }
}

impl Workspace {
    fn generator_service(
        &mut self,
        service: GeneratorService,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(form) = &mut self.preferences.generators.editor else {
            return;
        };
        if form.editing || self.preferences.generators.pending.is_some() {
            return;
        }
        let index = SERVICES.iter().position(|s| *s == service).unwrap();
        form.services[index].focus(w, cx);
        if service == form.service {
            return;
        }
        form.service = service;
        form.error = None;
        // Secrets entered for one service must never travel to another service.
        form.key.update(cx, |field, cx| {
            field.set_value("", w, cx);
            field.set_placeholder("Not set", w, cx);
        });
        form.endpoint.update(cx, |s, cx| s.set_value("", w, cx));
        form.name.update(cx, |s, cx| {
            s.set_placeholder(
                if service == GeneratorService::Custom {
                    "e.g. My local model"
                } else {
                    service.label()
                },
                w,
                cx,
            )
        });
        if service == GeneratorService::Custom {
            form.focus.request_reveal();
            form.endpoint.update(cx, |s, cx| s.focus(w, cx));
        }
    }

    fn generator_back(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(form) = &mut self.preferences.generators.editor
            && self.preferences.generators.pending.is_none()
        {
            form.screen = Screen::Connect;
            form.error = None;
            if form.editing {
                self.focus.focus(w, cx);
            } else {
                let field = if form.service == GeneratorService::Custom {
                    &form.endpoint
                } else {
                    &form.key
                };
                field.update(cx, |s, cx| s.focus(w, cx));
            }
        }
    }

    fn generator_fields(&self, form: &Editor, w: &Window, cx: &Context<Self>) -> Div {
        let phone = w.viewport_size().width < px(640.);
        let mut content = col().flex_none().gap(px(14.));
        let field = |label: &'static str, input: &Entity<InputState>| {
            col()
                .gap(px(6.))
                .flex_none()
                .child(
                    div()
                        .font_weight(weight())
                        .line_height(px(if phone { 20. } else { 18. }))
                        .text_size(px(if phone { 16. } else { 14. }))
                        .child(label),
                )
                .child(
                    form.focus.reveal(
                        self.provider_field(input, w, cx)
                            .w_full()
                            .h(px(if phone { 36. } else { 32. }))
                            .pt(px(2.)),
                        input.read(cx).focus_handle(cx),
                    ),
                )
        };
        if !form.editing {
            let mut choices = col().gap(px(8.)).w_full().flex_none();
            let columns = if phone { 2 } else { 4 };
            for (row_index, agents) in SERVICES.chunks(columns).enumerate() {
                let mut line = row().gap(px(8.)).w_full().flex_none();
                for (column, &service) in agents.iter().enumerate() {
                    let selected = service == form.service;
                    let focus = &form.services[row_index * columns + column];
                    line = line.child(
                        self.settings_control(service.label(), cx, move |this, w, cx| {
                            this.generator_service(service, w, cx)
                        })
                        .track_focus(focus)
                        .flex_1()
                        .min_w_0()
                        .flex_col()
                        .h(px(74.))
                        .gap(px(8.))
                        .font_weight(if selected {
                            weight()
                        } else {
                            FontWeight::NORMAL
                        })
                        .border_1()
                        .border_color(self.settings_line())
                        .text_color(self.dim())
                        .when(!selected, |s| {
                            let hover = self.over();
                            let fg = self.fg();
                            s.hover(move |s| s.bg(hover).text_color(fg))
                        })
                        .when(selected, |s| {
                            s.text_color(self.fg())
                                .border_2()
                                .border_color(self.settings_accent())
                                .bg(self.settings_accent().opacity(0.06))
                        })
                        .child(icon_for(service).text_color(if selected {
                            self.fg()
                        } else {
                            self.dim()
                        }))
                        .child(service.label()),
                    );
                }
                let focused = form.services[row_index * columns..(row_index + 1) * columns]
                    .iter()
                    .find(|f| f.is_focused(w))
                    .cloned();
                choices = choices.child(line.when_some(focused, |s, h| form.focus.reveal(s, h)));
            }
            content = content.child(
                col()
                    .flex_none()
                    .gap(px(6.))
                    .child(
                        div()
                            .font_weight(weight())
                            .line_height(px(18.))
                            .child("Service"),
                    )
                    .child(choices),
            );
        }
        let custom = form.service == GeneratorService::Custom;
        if custom {
            content = content.child(field("Base URL", &form.endpoint));
        }
        content
            .child(field(
                if form.editing || custom {
                    "API key (optional)"
                } else {
                    "API key"
                },
                &form.key,
            ))
            .child(field("Name (optional)", &form.name))
    }

    fn generator_models(
        &self,
        g: &TextGenerator,
        form: &Editor,
        w: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let mut content = col().gap(px(8.));
        let query = form.search.read(cx).value().trim().to_lowercase();
        if g.catalog.models.len() > 8 {
            content = content.child(
                self.provider_field(&form.search, w, cx)
                    .w_full()
                    .h(px(32.))
                    .pt(px(2.)),
            );
        }
        let mut models = col()
            .id("generator-models")
            .track_scroll(&form.scroll)
            .max_h(px(320.))
            .overflow_y_scroll()
            .border_1()
            .border_color(self.edge())
            .rounded(px(8.));
        let mut empty = true;
        for model in &g.catalog.models {
            let name = g.catalog.model_labels.get(model).unwrap_or(model);
            if !query.is_empty()
                && !(model.to_lowercase().contains(&query) || name.to_lowercase().contains(&query))
            {
                continue;
            }
            models = models.child(
                col()
                    .flex_none()
                    .py(px(8.))
                    .px(px(12.))
                    .child(div().truncate().child(name.clone()))
                    .when(model != name, |s| {
                        s.child(
                            small()
                                .font_family(if cfg!(target_os = "macos") {
                                    "Menlo"
                                } else {
                                    "DejaVu Sans Mono"
                                })
                                .line_height(px(16.))
                                .truncate()
                                .text_color(self.dim())
                                .child(model.clone()),
                        )
                    }),
            );
            empty = false;
        }
        if empty {
            models = models.child(
                div()
                    .text_color(self.dim())
                    .py(px(8.))
                    .px(px(12.))
                    .child("No models match."),
            );
        }
        content.child(
            col()
                .relative()
                .min_h_0()
                .child(models)
                .child(settings_scrollbar(&form.scroll)),
        )
    }

    pub(super) fn generator_dialog(&self, window: &Window, cx: &Context<Self>) -> Stateful<Div> {
        let Some(form) = &self.preferences.generators.editor else {
            return div().id("closed-generator");
        };
        let phone = window.viewport_size().width < px(640.);
        let button_height = px(if phone { 36. } else { 32. });
        let saved = self.state.generators.iter().find(|g| g.id == form.id);
        let removed = form.revision.is_some() && saved.is_none();
        let name = saved.map_or("", |g| &g.name);
        let pending = self.preferences.generators.pending.is_some();
        let models = form.screen == Screen::Models;
        let remove = form.screen == Screen::Remove;
        let tasks = form.screen == Screen::Tasks;
        let wizard = !models && !remove;
        let disabled = pending || removed || form.screen == Screen::Connect && !form.valid(cx);
        let (heading, description) = if models {
            let count = saved.map_or(0, |g| g.catalog.models.len());
            (
                format!("{name} models"),
                format!(
                    "{count} model{} available. Pick one in a text generation model picker.",
                    if count == 1 { "" } else { "s" }
                ),
            )
        } else if remove {
            (
                format!("Remove {name}?"),
                format!(
                    "This deletes the API key stored on {}. Anything set to use this generator falls back to the text generation model.",
                    self.machine()
                ),
            )
        } else {
            (if form.editing {format!("Edit {name}")}else{"Add a text generator".into()},"Writes thread titles, commit messages, and other short text without starting a coding agent. Your API key is stored on this environment.".into())
        };
        let mut header = col()
            .gap(px(8.))
            .pt(px(24.))
            .px(px(24.))
            .flex_none()
            .child(
                row()
                    .h(px(28.))
                    .justify_between()
                    .child(title(heading).text_size(px(20.)).truncate()),
            )
            .child(
                div()
                    .line_height(px(20.))
                    .text_color(self.dim())
                    .child(description),
            );
        if wizard {
            let mut steps = row()
                .h(px(46.))
                .flex_none()
                .rounded(px(12.))
                .p(px(5.))
                .gap(px(4.))
                .bg(self.surface());
            for (index, label) in ["Connect", "Use it"].into_iter().enumerate() {
                let active = index == usize::from(tasks);
                let done = index == 0 && tasks;
                steps = steps.child(
                    self.settings_control(
                        format!("generator-step-{index}"),
                        cx,
                        move |this, w, cx| {
                            if done {
                                this.generator_back(w, cx)
                            }
                        },
                    )
                    .flex_1()
                    .h_full()
                    .px(px(8.))
                    .gap(px(8.))
                    .justify_start()
                    .tab_stop(done || active)
                    .aria_label(label)
                    .when(phone, |s| s.justify_center())
                    .when(active, |s| {
                        s.border_1()
                            .border_color(self.edge())
                            .bg(if self.state.options.light {
                                self.over()
                            } else {
                                rgb(0x111111)
                            })
                    })
                    .when(!active, |s| s.text_color(self.dim()))
                    .child(
                        row()
                            .size(px(22.))
                            .rounded_full()
                            .justify_center()
                            .border_1()
                            .border_color(self.edge())
                            .bg(self.over())
                            .when(active, |s| {
                                s.text_color(self.settings_accent())
                                    .border_color(self.settings_accent().opacity(0.4))
                                    .bg(self.settings_accent().opacity(0.12))
                            })
                            .when(done, |s| {
                                s.bg(self.settings_accent())
                                    .child(icon("check").size(px(14.)).text_color(rgb(0xffffff)))
                            })
                            .when(!done, |s| s.child((index + 1).to_string())),
                    )
                    .when(!phone, |s| s.child(label)),
                );
            }
            header = header
                .pb(px(if phone { 14. } else { 10. }))
                .border_b_1()
                .border_color(self.settings_line())
                .child(steps);
        }
        let mut content = col()
            .id("generator-content")
            .min_h_0()
            .track_focus(&form.focus.viewport)
            .tab_index(0)
            .focus_visible(|s| s.shadow(self.inset_focus_ring(0.)))
            .track_scroll(&form.focus.scroll)
            .overflow_y_scroll()
            .px(px(24.))
            .gap(px(16.))
            .pt(px(if remove {
                12.
            } else if models {
                16.
            } else {
                20.
            }))
            .pb(px(if remove {
                12.
            } else if models {
                4.
            } else {
                20.
            }));
        if wizard && !self.state.options.light {
            content = content.bg(rgb(0x060606));
        }
        if form.screen == Screen::Connect {
            content = content.child(self.generator_fields(form, window, cx));
        } else if let Some(g) = saved {
            if models {
                content = content.child(self.generator_models(g, form, window, cx));
            }
            if tasks {
                content = content.child(self.generator_tasks(g, form, cx));
            }
        }
        if let Some(error) = if removed {
            Some("This text generator no longer exists.")
        } else {
            form.error.as_deref()
        } {
            content = content.child(div().text_color(rgb(0xff5656)).child(error.to_owned()));
        }
        let mut footer = row()
            .when(!phone, |s| s.h(px(64.)))
            .when(phone, |s| {
                s.flex_col_reverse()
                    .items_stretch()
                    .py(px(16.))
                    .text_size(px(16.))
            })
            .flex_none()
            .justify_end()
            .gap(px(8.))
            .px(px(24.))
            .when(!models, |s| {
                s.border_t_1().border_color(self.settings_line())
            })
            .when(remove, |s| s.bg(self.surface()));
        if tasks {
            footer = footer
                .child(
                    self.settings_click("generator-back", cx, Self::generator_back)
                        .px(px(10.))
                        .h(button_height)
                        .child("Back"),
                )
                .when(!phone, |s| s.child(spacer()));
        } else if models && let Some(g) = saved {
            let request = g.request(GeneratorAction::Refresh);
            footer = footer.child(
                self.settings_button("generator-refresh", cx, move |this, _, _| {
                    this.generator_command(request.clone(), Pending::Refresh)
                })
                .h(button_height)
                .px(px(12.))
                .child(icon("refresh-cw").size(px(15.)))
                .child("Refresh"),
            );
        } else {
            footer = footer.child(
                self.settings_button("generator-cancel", cx, Self::close_generator)
                    .h(button_height)
                    .px(px(11.))
                    .child("Cancel"),
            );
        }
        footer = footer.child(
            self.settings_control("generator-submit", cx, move |this, w, cx| {
                if !disabled {
                    this.submit_generator(w, cx)
                }
            })
            .h(button_height)
            .tab_stop(!disabled)
            .px(px(12.))
            .when(tasks, |s| {
                s.border_1().border_color(self.bg()).shadow(vec![BoxShadow {
                    inset: false,
                    color: self.settings_accent().opacity(0.8).into(),
                    blur_radius: px(0.),
                    spread_radius: px(1.),
                    offset: Point::default(),
                }])
            })
            .text_color(rgb(0xffffff))
            .bg(if remove {
                rgb(0xff4047)
            } else {
                self.settings_accent()
            })
            .when(disabled, |s| s.opacity(0.6).cursor_default())
            .when(!disabled, |s| s.hover(|s| s.opacity(0.9)))
            .child(if remove {
                "Remove"
            } else if tasks || models {
                "Done"
            } else if pending {
                "Connecting"
            } else if form.editing {
                "Save and continue"
            } else {
                "Connect"
            }),
        );
        col()
            .id("generator-dialog")
            .absolute()
            .inset_0()
            .when(!phone, |s| s.p(px(16.)))
            .when(phone, |s| s.pt(px(48.)))
            .occlude()
            .items_center()
            .justify_center()
            .when(phone, |s| s.justify_end())
            .bg(self.dialog_tint(true, 0x000000b0))
            .on_click(cx.listener(move |this, _, w, cx| {
                cx.stop_propagation();
                if !remove {
                    this.close_generator(w, cx);
                }
            }))
            .child(
                form.focus.group(
                    col()
                        .id("generator-modal")
                        .w(px(if wizard {
                            576.
                        } else if remove {
                            512.
                        } else {
                            448.
                        }))
                        .max_w_full()
                        .max_h_full()
                        .when(phone, |s| s.w_full().border_t_1())
                        .when(!phone, |s| s.rounded(px(16.)).border_1())
                        .overflow_hidden()
                        .border_color(self.edge())
                        .bg(self.bg())
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .child(header)
                        .child(
                            col()
                                .min_h_0()
                                .relative()
                                .overflow_hidden()
                                .child(content)
                                .child(
                                    settings_scrollbar(&form.focus.scroll)
                                        .mode(kit::component::scroll::ScrollbarMode::Scrolling),
                                )
                                .when(pending, |s| s.child(div().absolute().inset_0().occlude())),
                        )
                        .child(footer)
                        .when(!remove, |s| {
                            s.child(
                                self.settings_click("close-generator", cx, Self::close_generator)
                                    .aria_label("Close")
                                    .absolute()
                                    .top(px(10.))
                                    .right(px(10.))
                                    .size(px(28.))
                                    .child(icon("x").size(px(16.)).text_color(self.dim())),
                            )
                        }),
                ),
            )
    }
}
