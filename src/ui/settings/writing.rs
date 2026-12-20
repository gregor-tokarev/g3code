//! Models for short-form tasks. Changes use the environment's text model
//! unless the user explicitly enables a dedicated writer.
use super::thread_defaults::ModelTarget;
use super::*;
use std::{cell::Cell, rc::Rc};

const WRITE: &str = "source.text-model";
const GUIDE: &str = "source.guide-model";
const INSTRUCTIONS: &str = "source.instructions";
const STYLE: &str = "source.style";
const REVIEW: &str = "source.guide-instructions";
const MODES: [&str; 3] = [
    "Repository conventions",
    "Conventional Commits",
    "Custom instructions",
];

impl Workspace {
    fn writing_model_for(&self, scope: Option<Id>, key: &str) -> Selection {
        let selected = |name: &str| {
            self.state
                .options
                .project_setting(scope, name)
                .and_then(|s| serde_json::from_str::<Selection>(s).ok())
        };
        selected(key)
            .or_else(|| (key == GUIDE).then(|| selected(WRITE)).flatten())
            .or_else(|| selected("thread.title-model"))
            .filter(|s| key != GUIDE || self.state.generator(&s.provider).is_none())
            .or_else(|| self.state.default_title_model())
            .unwrap_or_else(|| Selection {
                model: "gpt-6-luna".into(),
                provider: "Codex".into(),
                ..Selection::default()
            })
    }

    pub(in crate::ui) fn writing_model(&self, key: &str) -> Selection {
        self.writing_model_for(self.current().and_then(|t| t.project), key)
    }

    pub(in crate::ui) fn text_writer(&self, key: &str) -> anyhow::Result<g3_server::TextWriter> {
        let selection = self.writing_model(key);
        let revision = self
            .state
            .generator(&selection.provider)
            .map(|g| g.revision);
        self.client
            .local
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Choose a local workspace to generate text."))?
            .text_writer(selection, revision)
    }

    pub(super) fn writer_picker(
        &self,
        target: ModelTarget,
        selection: &Selection,
        label: &'static str,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let current = selection.clone();
        let generator = self.state.generator(&selection.provider);
        let missing = self.selection_missing(selection);
        let returned = self
            .preferences
            .model_return
            .as_ref()
            .filter(|menu| menu.target == target);
        let anchor = returned
            .map(|menu| menu.anchor.clone())
            .unwrap_or_else(|| Rc::new(Cell::new(Bounds::default())));
        let bounds = anchor.clone();
        self.settings_button(format!("writer-{target:?}"), cx, move |this, w, cx| {
            this.preferences.model_return = None;
            this.preferences.thread_traits = None;
            this.preferences.trait_return = None;
            this.preferences.picker = None;
            this.preferences.open_model = Some(ModelMenu {
                target,
                current: current.clone(),
                anchor: anchor.clone(),
            });
            this.show_menu(Menu::Models, w, cx);
        })
        .when(returned.is_some(), |s| {
            s.border_color(self.settings_accent())
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    this.preferences.model_return = None;
                    cx.notify();
                }))
        })
        .aria_label(label)
        .max_w(px(216.))
        .px(px(8.))
        .font_weight(FontWeight::NORMAL)
        .relative()
        .child(chat::capture_bounds(&bounds))
        .child(generator.map_or_else(
            || provider_icon(&selection.provider).into_any_element(),
            |g| self.text_generator_badge(g, false),
        ))
        .child(div().min_w_0().truncate().child(if missing {
            selection.model.clone()
        } else {
            self.model_title(selection)
        }))
        .when(missing, |s| {
            s.child(
                small()
                    .text_size(px(11.))
                    .rounded(px(4.))
                    .px(px(4.))
                    .bg(self.over())
                    .child("Unavailable"),
            )
        })
    }

    fn selection_missing(&self, s: &Selection) -> bool {
        if let Some(g) = self.state.generator(&s.provider) {
            return !g.enabled || !g.catalog.models.contains(&s.model);
        }
        !self.state.providers.iter().any(|p| {
            p.name == s.provider
                && p.installed
                && self.provider_enabled(&p.name)
                && p.models.contains(&s.model)
        })
    }

    pub(super) fn writer_row(&self, key: &'static str, cx: &Context<Self>) -> Div {
        let (label, detail) = match key {
            GUIDE => (
                "Review guide model",
                "Must be a coding agent: it reads the pull request over many steps. Off uses the writer model, or Codex or Claude if that model is a text generator.",
            ),
            _ => (
                "Source control writer model",
                "Model for commit messages, pull request text, and branch or bookmark names. When disabled, use the text generation model configured for this environment.",
            ),
        };
        let scope = self.preferences.scope;
        let dedicated = self
            .state
            .options
            .project_setting(scope, key)
            .is_some_and(|v| !v.is_empty());
        let selection = self.writing_model_for(scope, key);
        let target = ModelTarget::Writer(key);
        let mut choices = row()
            .gap(px(8.))
            .flex_wrap()
            .justify_end()
            .max_w(relative(0.55));
        if dedicated {
            choices = choices.child(self.writer_picker(target, &selection, label, cx));
            if !self.selection_missing(&selection)
                && self.state.generator(&selection.provider).is_none()
            {
                choices = choices.child(self.traits_button(target, &selection, cx));
            }
        }
        let toggle = self
            .settings_control(format!("separate-{key}"), cx, move |this, _, _| {
                if !dedicated && this.selection_missing(&selection) {
                    this.toast = Some(format!(
                        "Writer model not saved. This model is unavailable on {}.",
                        this.machine()
                    ));
                    return;
                }
                if dedicated
                    && this.preferences.scope.is_some()
                    && this
                        .state
                        .options
                        .preferences
                        .get(key)
                        .is_some_and(|v| !v.is_empty())
                {
                    let scoped_key = this.thread_setting_key(key);
                    this.state
                        .options
                        .preferences
                        .insert(scoped_key, String::new());
                    this.save_settings();
                } else {
                    this.save_thread_model(target, (!dedicated).then(|| selection.clone()));
                }
            })
            .aria_label(format!("Use a separate {}", label.to_lowercase()))
            .h(px(18.))
            .child(self.toggle_track(dedicated));
        self.settings_row(label, detail, choices.child(toggle))
    }

    pub(super) fn writing_area(
        &mut self,
        key: &'static str,
        placeholder: &'static str,
        label: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let scope = self.preferences.scope;
        let field = if let Some(input) = self.preferences.writing_areas.get(key) {
            input.clone()
        } else {
            let value = self.thread_preference(key, "").to_owned();
            let field = cx.new(|cx| TextareaState::new(window, cx).default_value(value));
            cx.subscribe_in(
                &field,
                window,
                move |this, field, event: &InputEvent, _, cx| {
                    if this.preferences.writing_areas.get(key) != Some(field) {
                        return;
                    }
                    if matches!(event, InputEvent::Blur) {
                        let value = field.read(cx).value();
                        let trimmed = value.trim();
                        let current = this
                            .state
                            .options
                            .project_setting(scope, key)
                            .unwrap_or("");
                        if current != trimmed {
                            let saved_key =
                                scope.map_or_else(|| key.to_owned(), |id| format!("{key}.{id}"));
                            if scope.is_none() && trimmed.is_empty() {
                                this.state.options.preferences.remove(&saved_key);
                            } else {
                                this.state
                                    .options
                                    .preferences
                                    .insert(saved_key, trimmed.to_owned());
                            }
                            this.save_settings();
                        }
                    }
                    cx.notify();
                },
            )
            .detach();
            self.preferences.writing_areas.insert(key, field.clone());
            field
        };
        let focused = field.read(cx).focus_handle(cx).is_focused(window);
        let empty = field.read(cx).value().is_empty();
        div()
            .relative()
            .flex_none()
            .mx(px(16.))
            .mb(px(14.))
            .p(px(4.))
            .max_w(px(672.))
            .h(px(92.))
            .overflow_hidden()
            .rounded(px(8.))
            .border_1()
            .border_color(if focused {
                self.settings_accent()
            } else {
                self.edge()
            })
            .bg(self.surface())
            .when(empty, |s| {
                s.child(
                    div()
                        .absolute()
                        .left(px(11.))
                        .right(px(11.))
                        .top(px(6.))
                        .bottom_0()
                        .overflow_hidden()
                        .whitespace_normal()
                        .text_size(px(14.))
                        .line_height(px(20.))
                        .text_color(self.dim().opacity(0.8))
                        .child(placeholder),
                )
            })
            .child(
                Textarea::new(&field)
                    .aria_label(label)
                    .appearance(false)
                    .bordered(false)
                    .w_full()
                    .h_full()
                    .text_size(px(14.)),
            )
    }

    fn writer_reset(&self, key: &'static str, cx: &Context<Self>) -> Option<Stateful<Div>> {
        let scoped = self.preferences.scope.is_some();
        let prefs = &self.state.options.preferences;
        let saved = self.thread_setting_key(key);
        let instructions_saved = self.thread_setting_key(INSTRUCTIONS);
        let (label, changed) = match key {
            STYLE => (
                "commit and pull request writing",
                if scoped {
                    prefs.contains_key(&saved) || prefs.contains_key(&instructions_saved)
                } else {
                    self.thread_preference(STYLE, MODES[0]) != MODES[0]
                        || !self.thread_preference(INSTRUCTIONS, "").is_empty()
                },
            ),
            REVIEW => (
                "review guide instructions",
                if scoped {
                    prefs.contains_key(&saved)
                } else {
                    !self.thread_preference(REVIEW, "").is_empty()
                },
            ),
            _ => (
                "pull request templates",
                if scoped {
                    prefs.contains_key(&saved)
                } else {
                    self.thread_preference("source.templates", "true") != "true"
                },
            ),
        };
        changed.then(|| {
            self.settings_click(format!("reset-{key}"), cx, move |this, _, _| {
                if key == STYLE {
                    this.preferences.writing_areas.remove(INSTRUCTIONS);
                    this.state.options.preferences.remove(&instructions_saved);
                }
                this.preferences.writing_areas.remove(key);
                this.state.options.preferences.remove(&saved);
                this.save_settings();
            })
            .aria_label(format!("Reset {label} to default"))
            .size(px(18.))
            .child(icon("undo-2").size(px(12.)).text_color(self.dim()))
        })
    }

    pub(super) fn source_writing(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        if self.preferences.hosting.writing_scope != Some(self.preferences.scope) {
            self.preferences.writing_areas.clear();
            self.preferences.hosting.open_menu = None;
            self.preferences.hosting.writing_scope = Some(self.preferences.scope);
        }
        let mode = self.thread_preference(STYLE, MODES[0]);
        let desc = match mode {
            "Conventional Commits" => {
                "Conventional Commit prefixes, with short pull request titles and descriptions."
            }
            "Custom instructions" => {
                "Your instructions shape commit messages and pull request titles and descriptions."
            }
            _ => {
                "Commit messages and pull request titles and descriptions match each project's history."
            }
        };
        let mut first = col().flex_none().child(self.settings_row_with_reset(
            "Commit and pull request writing",
            desc,
            self.scoped_source_choice(
                STYLE,
                mode,
                &MODES,
                MODES[0],
                224.,
                "Commit and pull request writing",
                cx,
            ),
            self.writer_reset(STYLE, cx),
        ));
        if mode == MODES[2] {
            first=first.child(self.writing_area(INSTRUCTIONS,"Keep commit subjects under 60 characters. Keep pull request descriptions short and plain.","Custom commit and pull request instructions",window,cx));
        }
        let guides = self.pref_on("source.guides", false);
        let mut rows=vec![first,self.toggle("source.guides","Review guides (beta)","Add a Guide tab to pull requests. An agent explains the changes and points out decisions that need review.",guides,cx)];
        if guides {
            rows.push(self.writer_row(GUIDE, cx));
            let label = "Review guide instructions";
            rows.push(col().flex_none().child(self.settings_row_with_reset(label,"Your preferences for review guides: what to show first, dwell on, or skip. The guide’s format and coverage stay the same.",div(),self.writer_reset(REVIEW,cx))).child(self.writing_area(REVIEW,"Show service interfaces before implementations. Skip test files unless they change behavior. Keep summaries to two sentences.",label,window,cx)));
        }
        rows.push(self.advanced("source-advanced", "Advanced", cx));
        if self.preferences.expanded.contains("source-advanced") {
            let on = self.thread_preference("source.templates", "true") == "true";
            let scoped = self.preferences.scope.is_some();
            let templates_key = self.thread_setting_key("source.templates");
            rows.push(
                self.settings_row_with_reset(
                    "Follow pull request templates",
                    "Use the repository’s pull request template when it has one.",
                    self.settings_control("source.templates", cx, move |this, _, _| {
                        if !scoped && !on {
                            this.state.options.preferences.remove(&templates_key);
                        } else {
                            this.state.options.preferences.insert(
                                templates_key.clone(),
                                if on { "false" } else { "true" }.into(),
                            );
                        }
                        this.save_settings();
                    })
                    .h(px(18.))
                    .child(self.toggle_track(on)),
                    self.writer_reset("source.templates", cx),
                ),
            );
            rows.push(self.writer_row(WRITE, cx));
        }
        self.section("Commits & pull requests", rows)
    }
}
