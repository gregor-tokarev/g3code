use super::*;
mod editor;

#[derive(Clone, Default, Deserialize, Serialize)]
pub(in crate::ui) struct Choice {
    pub id: String,
    pub label: String,
    pub default: bool,
}

#[derive(Clone, Default, Deserialize, Serialize)]
pub(in crate::ui) struct Definition {
    pub id: String,
    pub label: String,
    pub toggle: bool,
    pub choices: Vec<Choice>,
}

impl Definition {
    fn toggle(id: &str, label: &str) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            toggle: true,
            ..Default::default()
        }
    }
    fn choices(id: &str, label: &str, levels: &[&str], preferred: &str) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            toggle: false,
            choices: levels
                .iter()
                .map(|&id| Choice {
                    id: id.into(),
                    default: id == preferred,
                    label: match id {
                        "default" | "standard" => "Standard".into(),
                        "priority" => "Fast".into(),
                        "xhigh" => "Extra High".into(),
                        "ultrafast" => "Ultrafast".into(),
                        _ => effort_display(id),
                    },
                })
                .collect(),
        }
    }
    pub fn reasoning(&self, driver: &str) -> bool {
        !self.toggle
            && matches!(
                (driver, self.id.as_str()),
                ("Codex", "reasoningEffort")
                    | ("Claude", "effort")
                    | ("OpenCode", "variant")
                    | ("Cursor", "reasoning")
                    | ("Pi", "thinking")
            )
    }
    pub fn speed(&self, driver: &str) -> bool {
        driver == "Codex"
            && self.id == "serviceTier"
            && !self.toggle
            && self.choices.iter().any(|c| c.id == "default")
            && self
                .choices
                .iter()
                .any(|c| matches!(c.id.as_str(), "priority" | "fast" | "ultrafast"))
            && self
                .choices
                .iter()
                .all(|c| matches!(c.id.as_str(), "default" | "priority" | "fast" | "ultrafast"))
    }
    pub fn preferred(&self) -> Option<&Choice> {
        self.choices.iter().find(|v| v.default)
    }
    pub fn selected<'a>(&'a self, selection: &Selection, driver: &str) -> Option<&'a Choice> {
        self.choices
            .iter()
            .find(|choice| {
                if self.reasoning(driver) {
                    return choice.id == selection.effort;
                }
                if self.speed(driver) {
                    return match choice.id.as_str() {
                        "fast" | "priority" => selection.fast,
                        "ultrafast" => selection.ultrafast,
                        "default" => !selection.fast && !selection.ultrafast,
                        _ => false,
                    };
                }
                selection.model_options.get(&self.id) == Some(&choice.id)
            })
            .or_else(|| self.preferred())
    }
    pub fn set(&self, selection: &mut Selection, driver: &str, value: &str) {
        if self.reasoning(driver) {
            selection.effort = value.into();
        } else if self.speed(driver) {
            selection.fast = matches!(value, "fast" | "priority");
            selection.ultrafast = value == "ultrafast";
        } else {
            if self.id == "fastMode" && self.toggle && driver == "Claude" {
                selection.fast = value == "true";
            }
            selection
                .model_options
                .insert(self.id.clone(), value.to_owned());
        }
    }
}

fn presets(driver: &str) -> Vec<Definition> {
    let levels = ["low", "medium", "high", "xhigh"];
    let choice = Definition::choices;
    match driver {
        "Codex" => vec![
            choice("reasoningEffort", "Reasoning", &levels, "medium"),
            choice("serviceTier", "Speed", &["default", "fast"], "default"),
        ],
        "Claude" | "Cursor" => vec![
            if driver == "Claude" {
                choice(
                    "effort",
                    "Reasoning",
                    &["low", "medium", "high", "xhigh", "max"],
                    "high",
                )
            } else {
                choice("reasoning", "Reasoning", &levels, "medium")
            },
            Definition::toggle("fastMode", "Fast Mode"),
            Definition::toggle("thinking", "Thinking"),
        ],
        "OpenCode" => vec![
            choice("variant", "Reasoning", &levels, "medium"),
            choice("agent", "Agent", &["build", "plan"], "build"),
        ],
        "Pi" => vec![choice(
            "thinking",
            "Thinking",
            &["off", "minimal", "low", "medium", "high", "xhigh", "max"],
            "medium",
        )],
        _ => Vec::new(),
    }
}

fn built_in(p: &Provider, model: &str) -> Vec<Definition> {
    let selected = p.selection_for(model, &Selection::default());
    let mut result = Vec::new();
    let levels = p.efforts_for(model);
    if !levels.is_empty()
        && let Some(preset) = presets(p.driver_name())
            .into_iter()
            .find(|v| v.reasoning(p.driver_name()))
    {
        result.push(Definition::choices(
            &preset.id,
            &preset.label,
            &levels,
            &selected.effort,
        ));
    }
    let controls = p.controls.get(model);
    match p.driver_name() {
        "Codex" => {
            if controls.is_none_or(|c| c.fast) {
                let mut values = vec!["default", "priority"];
                if controls.is_some_and(|c| c.ultrafast) {
                    values.push("ultrafast");
                }
                result.push(Definition::choices(
                    "serviceTier",
                    "Service Tier",
                    &values,
                    "default",
                ));
            }
            if controls.is_some_and(|c| c.standard_access) {
                result.push(Definition::choices(
                    "cyberAccessProgram",
                    "Cyber Access",
                    &["standard"],
                    "standard",
                ));
            }
        }
        "Claude" => {
            if selected.supports_fast("Claude") {
                result.push(Definition::toggle("fastMode", "Fast Mode"));
            }
            result.push(Definition::toggle("thinking", "Thinking"));
        }
        _ => {}
    }
    result
}

impl Workspace {
    // Codex supplies the first reported model's descriptors for aliases
    // without explicit options. Keep the alias itself as the model ID.
    pub(in crate::ui) fn model_option_source<'a>(
        &self,
        provider: &'a Provider,
        model: &'a str,
    ) -> &'a str {
        if provider.driver_name() != "Codex" || provider.models.iter().any(|id| id == model) {
            return model;
        }
        let library = self.library(&provider.name);
        if !library.custom.contains_key(model)
            || library
                .options
                .get(model)
                .is_some_and(|opts| !opts.is_empty())
        {
            return model;
        }
        editor_models(provider)
            .iter()
            .find(|id| provider.efforts.contains_key(*id) || provider.controls.contains_key(*id))
            .map_or(model, String::as_str)
    }

    pub(in crate::ui) fn custom_name(&self, selection: &Selection) -> Option<String> {
        self.library(&selection.provider)
            .custom
            .remove(&selection.model)
            .filter(|s| !s.is_empty())
    }
    pub(in crate::ui) fn custom_options(&self, selection: &Selection) -> Vec<Definition> {
        if self
            .state
            .providers
            .iter()
            .find(|p| p.name == selection.provider)
            .is_some_and(|p| p.models.contains(&selection.model))
        {
            return Vec::new();
        }
        self.library(&selection.provider)
            .options
            .remove(&selection.model)
            .unwrap_or_default()
    }
    // Older drafts and defaults may have been saved before the provider
    // returned a catalog. Resolve the inherited value when it becomes known.
    pub(in crate::ui) fn resolved_effort<'a>(&self, s: &'a Selection) -> std::borrow::Cow<'a, str> {
        if (s.effort.is_empty() || s.effort == "default")
            && let Some(p) = self.state.providers.iter().find(|p| p.name == s.provider)
        {
            let source = self.model_option_source(p, &s.model);
            if source != s.model {
                return p.selection_for(source, &Selection::default()).effort.into();
            }
        }
        s.effort.as_str().into()
    }

    pub(in crate::ui) fn effort_label(&self, selection: &Selection) -> String {
        let driver = self.driver_for(&selection.provider);
        self.custom_options(selection)
            .iter()
            .find(|opt| opt.reasoning(driver))
            .and_then(|opt| opt.selected(selection, driver))
            .map(|c| c.label.clone())
            .unwrap_or_else(|| effort_display(&self.resolved_effort(selection)))
    }
    pub(in crate::ui) fn choose_model(
        &self,
        p: &Provider,
        model: &str,
        previous: &Selection,
    ) -> Selection {
        let mut selected = p.selection_for(model, previous);
        let options = self.custom_options(&selected);
        if options.is_empty() {
            let source = self.model_option_source(p, &selected.model);
            if source != selected.model
                && !p.efforts_for(source).contains(&selected.effort.as_str())
            {
                selected.effort = p.selection_for(source, &Selection::default()).effort;
            }
            // A deliberate model change starts with that model's advertised
            // tier. Never transfer a Fast selection to a different model.
            if (previous.provider != p.name || previous.model != model)
                && p.driver_name() == "Codex"
                && let Some(controls) = p.controls.get(source)
            {
                selected.fast = controls.fast_default;
                selected.ultrafast = false;
            }
            if !p.models.contains(&selected.model) {
                if source == selected.model {
                    selected.effort.clear();
                }
                selected.model_options.clear();
                selected.fast &= p.driver_name() == "Codex";
            }
            return selected;
        }
        let same = previous.provider == p.name && previous.model == model;
        selected.model_options.clear();
        selected.ultrafast = false;
        selected.fast = false;
        selected.effort.clear();
        let driver = p.driver_name();
        for opt in options {
            if opt.toggle {
                let value = if same
                    && previous
                        .model_options
                        .get(&opt.id)
                        .is_some_and(|v| v == "true")
                {
                    "true"
                } else {
                    "false"
                };
                opt.set(&mut selected, driver, value);
            } else if let Some(choice) = if same {
                opt.selected(previous, driver)
            } else {
                opt.preferred()
            } {
                opt.set(&mut selected, driver, &choice.id);
            }
        }
        selected
    }
}

struct ChoiceDraft {
    value: Entity<InputState>,
    label: Entity<InputState>,
    default: bool,
}
pub(super) struct Draft {
    id: Entity<InputState>,
    label: Entity<InputState>,
    toggle: bool,
    choices: Vec<ChoiceDraft>,
}
#[derive(PartialEq, Eq, Clone, Copy, Debug)]
pub(super) enum Popup {
    Copy,
    Id(usize),
    Kind(usize),
}

pub(super) fn field(
    value: String,
    placeholder: impl Into<SharedString>,
    w: &mut Window,
    cx: &mut Context<Workspace>,
) -> Entity<InputState> {
    let field = cx.new(|cx| {
        InputState::new(w, cx)
            .default_value(value)
            .placeholder(placeholder)
    });
    cx.subscribe_in(&field, w, |this, field, event: &InputEvent, w, cx| {
        let Some(form) = this.preferences.models.form.as_mut() else {
            return;
        };
        match event {
            InputEvent::Focus if w.last_input_was_keyboard() && !form.reveal.get() => {
                field.update(cx, |input, cx| input.select_all(w, cx));
            }
            InputEvent::PressEnter { .. } => this.commit_model(None, w, cx),
            InputEvent::Change => {
                form.error = None;
                form.popup = None;
            }
            _ => return,
        }
        cx.notify();
    })
    .detach();
    field
}
fn value(field: &Entity<InputState>, cx: &App) -> String {
    field.read(cx).value().trim().to_owned()
}

impl ChoiceDraft {
    fn new(data: Choice, w: &mut Window, cx: &mut Context<Workspace>) -> Self {
        Self {
            value: field(data.id, "value", w, cx),
            label: field(data.label, "Label", w, cx),
            default: data.default,
        }
    }
}
impl Draft {
    pub(super) fn new(data: Definition, w: &mut Window, cx: &mut Context<Workspace>) -> Self {
        Self {
            id: field(data.id, "optionId", w, cx),
            label: field(data.label, "Label", w, cx),
            toggle: data.toggle,
            choices: data
                .choices
                .into_iter()
                .map(|c| ChoiceDraft::new(c, w, cx))
                .collect(),
        }
    }
    pub(super) fn validate(drafts: &[Self], cx: &App) -> Result<Vec<Definition>, String> {
        let mut seen = BTreeSet::new();
        drafts
            .iter()
            .enumerate()
            .map(|(i, draft)| {
                let n = i + 1;
                let id = value(&draft.id, cx);
                if id.is_empty() {
                    return Err(format!("Option {n} needs an id."));
                }
                if !seen.insert(id.clone()) {
                    return Err(format!("Option {n}: id \"{id}\" is used twice."));
                }
                let label = value(&draft.label, cx);
                if label.is_empty() {
                    return Err(format!("Option {n} needs a label."));
                }
                let mut choices = Vec::new();
                if !draft.toggle {
                    if draft.choices.is_empty() {
                        return Err(format!("Option {n} needs at least one choice."));
                    }
                    let mut ids = BTreeSet::new();
                    for c in &draft.choices {
                        let id = value(&c.value, cx);
                        if id.is_empty() {
                            return Err(format!("Option {n} has a choice without a value."));
                        }
                        if !ids.insert(id.clone()) {
                            return Err(format!("Option {n}: choice \"{id}\" is used twice."));
                        }
                        let label = value(&c.label, cx);
                        choices.push(Choice {
                            label: if label.is_empty() { id.clone() } else { label },
                            id,
                            default: c.default,
                        });
                    }
                }
                Ok(Definition {
                    id,
                    label,
                    toggle: draft.toggle,
                    choices,
                })
            })
            .collect()
    }
}
