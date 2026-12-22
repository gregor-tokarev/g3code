use super::navigation::TypedPrefix;
use super::*;
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    path::Path,
    rc::Rc,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(in crate::ui) enum ModelTarget {
    Default(Option<Id>),
    Fallback,
    Title(Option<Id>),
    GeneratorTask(usize),
    Writer(&'static str),
    Scheduled,
}

pub(in crate::ui) struct ModelMenu {
    pub target: ModelTarget,
    pub current: Selection,
    pub anchor: Rc<Cell<Bounds<Pixels>>>,
}

impl ModelMenu {
    pub(in crate::ui) fn for_titles(&self) -> bool {
        matches!(
            self.target,
            ModelTarget::Title(_) | ModelTarget::GeneratorTask(_) | ModelTarget::Writer(_)
        )
    }
    pub(in crate::ui) fn includes_generators(&self) -> bool {
        self.for_titles() && self.target != ModelTarget::Writer("source.guide-model")
    }
    pub(in crate::ui) fn for_schedule(&self) -> bool {
        self.target == ModelTarget::Scheduled
    }
    pub(in crate::ui) fn allows_setup(&self) -> bool {
        !matches!(self.target, ModelTarget::Scheduled | ModelTarget::Fallback)
    }
    pub(in crate::ui) fn align_left(&self) -> bool {
        matches!(
            self.target,
            ModelTarget::Scheduled | ModelTarget::GeneratorTask(_)
        )
    }
}

const ROOT: &str = "project-root";
const MODEL: &str = "thread.model";
const FALLBACK: &str = "thread.fallback";
const PERMISSIONS: &str = "permissions";
const WORKSPACE: &str = "workspace";

fn scoped(key: &str, project: Option<Id>) -> String {
    project.map_or_else(|| key.to_owned(), |id| format!("{key}.{id}"))
}

// Shared by every connection in the desktop, including hosts opened later.
// Never seed this from a server snapshot: a host's permissions are local to it.
#[derive(Clone)]
pub(in crate::ui) struct ThreadDefaults {
    path: PathBuf,
    values: Rc<RefCell<BTreeMap<String, String>>>,
}

impl Global for ThreadDefaults {}

impl ThreadDefaults {
    pub(in crate::ui) fn load(root: &Path) -> Self {
        let path = root.join("thread-defaults.json");
        let values = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        Self {
            path,
            values: Rc::new(RefCell::new(values)),
        }
    }

    fn set(&self, key: String, value: Option<String>) -> anyhow::Result<()> {
        let mut next = self.values.borrow().clone();
        if let Some(value) = value {
            next.insert(key, value);
        } else {
            next.remove(&key);
        }
        let file = tempfile::NamedTempFile::new_in(self.path.parent().unwrap())?;
        serde_json::to_writer(file.as_file(), &next)?;
        file.persist(&self.path)?;
        *self.values.borrow_mut() = next;
        Ok(())
    }
}

impl ModelTarget {
    fn key(self, scope: Option<Id>) -> String {
        match self {
            Self::Default(project) => scoped(MODEL, project),
            Self::Fallback => FALLBACK.into(),
            Self::Title(project) => scoped("thread.title-model", project),
            Self::Writer(key) => scoped(key, scope),
            Self::GeneratorTask(index) => super::generators::TASKS[index].0.to_owned(),
            Self::Scheduled => unreachable!("Scheduled tasks keep their own draft"),
        }
    }
}

struct TraitChoice {
    section: SharedString,
    label: String,
    detail: SharedString,
    default: bool,
    selected: bool,
    value: Selection,
}

impl TraitChoice {
    fn height(&self, compact: bool) -> Pixels {
        let text = if compact { 32. } else { 28. };
        px(text + if self.detail.is_empty() { 0. } else { 16. })
    }
}

pub(super) struct TraitsMenu {
    target: ModelTarget,
    choices: Vec<TraitChoice>,
    bounds: Rc<Cell<Bounds<Pixels>>>,
    viewport: Rc<Cell<Size<Pixels>>>,
    index: Option<usize>,
    typing: Option<TypedPrefix>,
    scroll: ScrollHandle,
}

impl TraitsMenu {
    pub(super) fn reopen(&mut self) {
        self.typing = None;
        self.index = (!self.choices.is_empty()).then_some(0);
        self.scroll.set_offset(Point::default());
    }

    fn height(&self, compact: bool) -> Pixels {
        if self.choices.is_empty() {
            return px(58.);
        }
        let mut height = 10.;
        let mut section = "";
        for choice in &self.choices {
            if choice.section.as_ref() != section {
                height += if section.is_empty() { 26. } else { 35. };
                section = &choice.section;
            }
            height += unscale_px(choice.height(compact));
        }
        px(height)
    }

    fn reveal(&self) {
        let Some(index) = self.index else { return };
        // Each section has a heading, with a separator before subsequent headings.
        let boundaries = self
            .choices
            .windows(2)
            .take(index)
            .filter(|pair| pair[0].section != pair[1].section)
            .count();
        self.scroll.scroll_to_item(index + 1 + 2 * boundaries);
    }
}

fn speed(model: &Selection) -> &'static str {
    if model.ultrafast {
        "Ultrafast"
    } else if model.fast {
        "Fast"
    } else {
        "Standard"
    }
}

impl Workspace {
    fn shared_thread_key(&self, key: &str, project: Option<Id>) -> String {
        if let Some(id) = project
            && let Some(group) = self
                .state
                .projects
                .iter()
                .find(|p| p.id == id)
                .and_then(|p| self.project_group_key(p))
        {
            return format!("{key}.{}", serde_json::to_string(&group).unwrap());
        }
        scoped(key, project)
    }

    fn shared_thread_value(&self, key: &str, project: Option<Id>) -> Option<String> {
        self.thread_defaults
            .values
            .borrow()
            .get(&self.shared_thread_key(key, project))
            .cloned()
    }

    fn thread_value(&self, key: &str, project: Option<Id>) -> Option<String> {
        self.state
            .options
            .preferences
            .get(&scoped(key, project))
            .cloned()
            .or_else(|| self.shared_thread_value(key, project))
    }

    fn set_shared_thread_value(&mut self, key: &str, project: Option<Id>, value: Option<String>) {
        let shared = self.shared_thread_key(key, project);
        if let Err(e) = self.thread_defaults.set(shared, value) {
            self.toast = Some(format!("Could not save thread defaults. {e}"));
        }
    }

    fn editing_shared(&self, key: &str) -> bool {
        matches!(key, MODEL | PERMISSIONS) && !self.preferences.this_machine
    }

    fn edited_thread_value(&self, key: &str, project: Option<Id>) -> Option<String> {
        if self.editing_shared(key) {
            self.shared_thread_value(key, project)
        } else {
            self.state
                .options
                .preferences
                .get(&scoped(key, project))
                .cloned()
        }
    }

    fn override_note(&self, key: &str) -> Option<String> {
        (self.editing_shared(key)
            && self
                .state
                .options
                .preferences
                .contains_key(&self.thread_setting_key(key)))
        .then(|| {
            format!(
                "{} has its own setting. Select that environment to change or reset it.",
                self.machine()
            )
        })
    }

    pub(super) fn before_thread_default_change(&mut self) {
        if self.preferences.previous_thread_default.is_none()
            && let Some(t) = self.current().filter(|t| t.unsent)
        {
            self.preferences.previous_thread_default =
                Some((t.id, self.selection_for_new_thread(t.project)));
        }
    }

    pub(super) fn set_shared_permission(&mut self, value: Option<String>) {
        self.set_shared_thread_value(PERMISSIONS, self.preferences.scope, value);
        if self.selected.is_none() {
            self.selection = self.selection_for_new_thread(None);
        }
    }

    fn stored_model(&self, target: ModelTarget) -> Option<Selection> {
        let value = match target {
            ModelTarget::Default(project) => self.thread_value(MODEL, project)?,
            _ => self
                .preference(&target.key(self.preferences.scope), "")
                .to_owned(),
        };
        self.parse_model(&value)
    }

    fn parse_model(&self, value: &str) -> Option<Selection> {
        let mut s: Selection = serde_json::from_str(value).ok()?;
        s.resolve_model(&self.state.providers);
        if let std::borrow::Cow::Owned(effort) = self.resolved_effort(&s) {
            s.effort = effort;
        }
        Some(s)
    }

    fn automatic_model(&self) -> Selection {
        let mut automatic = self.state.options.selection.clone();
        automatic.resolve_model(&self.state.providers);
        let providers = self.picker_providers();
        let enabled = |s: &Selection| providers.iter().any(|p| p.name == s.provider);
        if !enabled(&automatic)
            && let Some(p) = providers.first()
        {
            automatic = p.selection_for("", &automatic);
        }
        automatic
    }

    fn default_model(&self, project: Option<Id>) -> Selection {
        let providers = self.picker_providers();
        let enabled = |s: &Selection| providers.iter().any(|p| p.name == s.provider);
        let mut result = project
            .and_then(|id| self.stored_model(ModelTarget::Default(Some(id))))
            .filter(enabled)
            .or_else(|| {
                self.stored_model(ModelTarget::Default(None))
                    .filter(enabled)
            })
            .unwrap_or_else(|| self.automatic_model());
        // A model preference must never be allowed to grant tools or change mode.
        result.permission = self.thread_permission(project);
        result.plan = self.state.options.selection.plan;
        result
    }

    pub(in crate::ui) fn default_permissions(
        &self,
        thread: &api::Thread,
        selection: &Selection,
    ) -> bool {
        self.thread_permission(Some(thread.project.unwrap_or_else(Id::nil))) == selection.permission
    }

    fn thread_permission(&self, project: Option<Id>) -> Permission {
        let base = &self.state.options.selection.permission;
        let permission = self
            .thread_value(PERMISSIONS, project)
            .or_else(|| project.and_then(|_| self.thread_value(PERMISSIONS, None)));
        Self::parse_permission(permission.as_deref().unwrap_or(base.label()))
    }

    fn parse_permission(value: &str) -> Permission {
        match value {
            "Full access" => Permission::FullAccess,
            "Auto" => Permission::Auto,
            "Auto-accept edits" => Permission::AcceptEdits,
            _ => Permission::Supervised,
        }
    }

    pub(in crate::ui) fn new_workspace(&self, project: Option<Id>) -> &str {
        self.state
            .options
            .project_setting(project, WORKSPACE)
            .or_else(|| self.project_file_setting(project, WORKSPACE))
            .unwrap_or("Current checkout")
    }

    fn project_file_setting(&self, project: Option<Id>, key: &str) -> Option<&'static str> {
        let id = project?;
        let defaults = self
            .state
            .projects
            .iter()
            .find(|p| p.id == id)?
            .file_defaults;
        match key {
            WORKSPACE => Some(if defaults.worktree? {
                "New worktree"
            } else {
                "Current checkout"
            }),
            "worktree-submodules" => match defaults.submodules? {
                api::Submodules::Recursive => Some("Recursive"),
                api::Submodules::TopLevel => Some("Top level only"),
                api::Submodules::Skip => Some("Skip"),
                api::Submodules::Inherit => None,
            },
            _ => None,
        }
    }

    // Scheduled runs are independent of the last model selected on this
    // device. They follow the project, environment and live provider catalog.
    pub(super) fn scheduled_model(&self, project: Option<Id>) -> Selection {
        let providers = self.picker_providers();
        let mut configured = [
            ModelTarget::Default(Some(project.unwrap_or_else(Id::nil))),
            ModelTarget::Default(None),
        ]
        .into_iter()
        .filter_map(|target| self.stored_model(target));
        let selected = configured.find(|s| {
            providers
                .iter()
                .any(|p| p.name == s.provider && Self::current_model(p, &s.model))
        });
        let available = || {
            providers.iter().find_map(|p| {
                let catalog = self.catalog(p);
                let mut visible = catalog
                    .iter()
                    .filter(|m| !m.hidden && Self::current_model(p, &m.slug));
                let model = visible
                    .clone()
                    .find(|m| Some(m.slug.as_str()) == p.preferred_model())
                    .or_else(|| visible.next())?;
                Some(p.selection_for(&model.slug, &Selection::default()))
            })
        };
        let mut result = selected
            .or_else(available)
            .unwrap_or_else(|| self.default_model(Some(project.unwrap_or_else(Id::nil))));
        result.permission = Permission::Supervised;
        result
    }

    // An explicit choice survives a missing binary. Do not let the preceding
    // conversation replace it, or offer it to automatic/scheduled runs.
    fn configured_draft_model(&self, project: Option<Id>) -> Option<Selection> {
        let scope = Some(project.unwrap_or_else(Id::nil));
        let providers = self.picker_providers();
        [ModelTarget::Default(scope), ModelTarget::Default(None)]
            .into_iter()
            .filter_map(|target| self.stored_model(target))
            .find(|s| {
                providers.iter().any(|p| p.name == s.provider)
                    || (!matches!(s.model.as_str(), "" | "default")
                        && self.provider_enabled(&s.provider)
                        && self
                            .state
                            .providers
                            .iter()
                            .any(|p| p.name == s.provider && !p.installed && Self::setup_needed(p)))
            })
    }

    pub(in crate::ui) fn has_configured_model(&self, project: Option<Id>) -> bool {
        self.configured_draft_model(project).is_some()
    }

    pub(in crate::ui) fn draft_model_seed(&self, project: Option<Id>) -> Option<Selection> {
        self.configured_draft_model(project)
            .or_else(|| self.conversation_model().cloned())
            .or_else(|| self.last_available_model())
            .or_else(|| {
                // Import and cold launch have no open conversation to inherit
                // from. Retain the project's last model for its setup prompt
                // only when there is no usable alternative on this machine.
                if !self.picker_providers().is_empty() {
                    return None;
                }
                self.state
                    .threads
                    .iter()
                    .filter(|t| {
                        t.project == project
                            && !t.unsent
                            && !t.side_chat
                            && t.delegation.is_none()
                            && t.section != Section::Archived
                            && !matches!(t.selection.model.as_str(), "" | "default")
                            && self.state.providers.iter().any(|p| {
                                p.name == t.selection.provider
                                    && self.can_offer_setup(p)
                                    && Self::setup_needed(p)
                            })
                    })
                    .max_by_key(|t| (t.latest_user_at.unwrap_or(t.updated), t.created_at_ms, t.id))
                    .map(|t| t.selection.clone())
            })
    }

    pub(in crate::ui) fn selection_for_new_thread(&self, project: Option<Id>) -> Selection {
        let mut primary = self.default_model(Some(project.unwrap_or_default()));
        if let Some(recent) = self.draft_model_seed(project) {
            primary = Selection {
                permission: primary.permission,
                plan: primary.plan,
                ..recent
            };
        }
        let exhausted = |name: &str| {
            self.state
                .exhausted_until
                .get(name)
                .is_some_and(|&until| until > api::now())
        };
        if exhausted(&primary.provider)
            && let Some(mut fallback) = self.stored_model(ModelTarget::Fallback)
            && !exhausted(&fallback.provider)
            && self
                .picker_providers()
                .iter()
                .any(|p| p.name == fallback.provider)
        {
            fallback.permission = primary.permission;
            fallback.plan = primary.plan;
            return fallback;
        }
        primary
    }

    pub(in crate::ui) fn save_thread_model(
        &mut self,
        target: ModelTarget,
        value: Option<Selection>,
    ) {
        if target == ModelTarget::Scheduled {
            if let Some(value) = value {
                self.save_schedule_model(value);
            }
            return;
        }
        let value = if let Some(mut value) = value {
            if matches!(
                target,
                ModelTarget::Title(_) | ModelTarget::GeneratorTask(_) | ModelTarget::Writer(_)
            ) && !matches!(value.provider.as_str(), "Codex" | "Claude")
                && !self
                    .state
                    .generator(&value.provider)
                    .is_some_and(|g| g.enabled && g.catalog.models.contains(&value.model))
            {
                self.toast = Some("Choose an enabled model for text generation.".into());
                return;
            }
            value.resolve_model(&self.state.providers);
            value.permission = Permission::Supervised;
            value.plan = false;
            Some(serde_json::to_string(&value).unwrap())
        } else {
            None
        };
        if matches!(target, ModelTarget::Default(_)) {
            self.before_thread_default_change();
        }
        if let ModelTarget::Default(project) = target
            && !self.preferences.this_machine
        {
            self.set_shared_thread_value(MODEL, project, value);
        } else {
            let key = target.key(self.preferences.scope);
            if let Some(value) = value {
                self.state.options.preferences.insert(key, value);
            } else {
                self.state.options.preferences.remove(&key);
            }
            self.save_settings();
        }
        if self.selected.is_none() {
            self.selection = self.selection_for_new_thread(None);
        } else if let ModelTarget::Default(scope) = target
            && self
                .current()
                .is_some_and(|t| scope.is_none() || scope == Some(t.project.unwrap_or_default()))
        {
            self.refresh_draft_model(true);
        }
    }

    // A project default already present on creation seeds the draft. Only
    // automatic drafts without a seed follow later changes to the default.
    pub(in crate::ui) fn refresh_draft_model(&mut self, reset: bool) {
        if self.has_multiple_models() {
            return;
        }
        let Some(thread) = self.current().filter(|t| {
            t.unsent && !t.side_chat && !t.running && self.model_history.follows_default(t.id)
        }) else {
            return;
        };
        let project = thread.project;
        if !reset
            && ![
                ModelTarget::Default(Some(project.unwrap_or_default())),
                ModelTarget::Default(None),
            ]
            .into_iter()
            .any(|target| self.stored_model(target).is_some())
        {
            return;
        }
        self.selection = Selection {
            permission: self.selection.permission.clone(),
            plan: self.selection.plan,
            ..self.selection_for_new_thread(project)
        };
    }

    fn trait_choices(&self, s: &Selection) -> Vec<TraitChoice> {
        let mut choices = Vec::new();
        let driver = self.driver_for(&s.provider);
        for opt in self.custom_options(s) {
            let tier = opt.speed(driver);
            let mut append = |id: &str, label: &str, selected: bool, default: bool| {
                let mut value = s.clone();
                opt.set(&mut value, driver, id);
                choices.push(TraitChoice {
                    section: opt.label.clone().into(),
                    label: label.to_owned(),
                    detail: match (tier, id) {
                        (true, "priority" | "fast") => "2x speed, increased usage",
                        (true, "ultrafast") => "Even faster, more expensive",
                        _ => "",
                    }
                    .into(),
                    default,
                    selected,
                    value,
                });
            };
            if opt.toggle {
                let on = s.model_options.get(&opt.id).is_some_and(|s| s == "true");
                append("true", "On", on, false);
                append("false", "Off", !on, false);
            } else {
                let current = opt.selected(s, driver);
                for c in &opt.choices {
                    append(
                        &c.id,
                        &c.label,
                        current.is_some_and(|v| v.id == c.id),
                        c.default,
                    );
                }
            }
        }
        if !choices.is_empty() {
            return choices;
        }
        if let Some(p) = self.state.providers.iter().find(|p| p.name == s.provider) {
            let source = self.model_option_source(p, &s.model);
            let default = p.selection_for(source, &Selection::default());
            for level in p.efforts_for(source) {
                choices.push(TraitChoice {
                    section: "Reasoning".into(),
                    label: effort_display(level),
                    detail: "".into(),
                    default: default.effort == level,
                    selected: s.effort == level,
                    value: Selection {
                        effort: level.into(),
                        ..s.clone()
                    },
                });
            }
        }
        let controls = self.model_controls(s);
        if controls.fast || controls.ultrafast {
            if driver == "Claude" && !controls.ultrafast {
                let fast_detail = controls.fast_description.as_deref().unwrap_or("");
                for enabled in [true, false] {
                    choices.push(TraitChoice {
                        section: "Fast Mode".into(),
                        label: if enabled { "On" } else { "Off" }.into(),
                        detail: if enabled { fast_detail } else { "" }.to_owned().into(),
                        default: false,
                        selected: s.fast == enabled,
                        value: Selection {
                            fast: enabled,
                            ultrafast: false,
                            ..s.clone()
                        },
                    });
                }
            } else {
                for (label, detail) in [
                    ("Standard", ""),
                    (
                        "Fast",
                        controls
                            .fast_description
                            .as_deref()
                            .unwrap_or("2x speed, increased usage"),
                    ),
                    ("Ultrafast", "Even faster, more expensive"),
                ] {
                    if (label == "Ultrafast" && !controls.ultrafast)
                        || (label == "Fast" && !controls.fast)
                    {
                        continue;
                    }
                    choices.push(TraitChoice {
                        section: "Service Tier".into(),
                        label: label.to_owned(),
                        detail: detail.to_owned().into(),
                        default: label
                            == if controls.fast_default {
                                "Fast"
                            } else {
                                "Standard"
                            },
                        selected: speed(s) == label,
                        value: Selection {
                            fast: label == "Fast",
                            ultrafast: label == "Ultrafast",
                            ..s.clone()
                        },
                    });
                }
            }
        }
        if controls.standard_access {
            choices.push(TraitChoice {
                section: "Cyber Access".into(),
                label: "Standard".into(),
                detail: "".into(),
                default: true,
                selected: true,
                value: s.clone(),
            });
        }
        if s.supports_ultracode(self.driver_for(&s.provider)) {
            for enabled in [true, false] {
                choices.push(TraitChoice {
                    section: "Ultracode".into(),
                    label: if enabled { "On" } else { "Off" }.into(),
                    detail: "".into(),
                    default: false,
                    selected: s.ultracode == enabled,
                    value: Selection {
                        ultracode: enabled,
                        ..s.clone()
                    },
                });
            }
        }
        choices
    }

    fn set_trait(&mut self, idx: usize) {
        if let Some(menu) = self.preferences.thread_traits.take()
            && let Some(choice) = menu.choices.get(idx)
        {
            self.save_thread_model(menu.target, Some(choice.value.clone()));
        }
    }

    pub(super) fn traits_key(&mut self, stroke: &Keystroke) -> bool {
        let key = stroke.key.as_str();
        let Some(m) = self.preferences.thread_traits.as_mut() else {
            return false;
        };
        let n = m.choices.len();
        let idx = m.index;
        if n == 0 {
            if key == "escape" {
                self.preferences.trait_return = self.preferences.thread_traits.take();
            }
            return matches!(key, "escape" | "enter" | "space" | "up" | "down");
        }
        if TypedPrefix::accepts(stroke, m.typing.as_ref()) {
            let labels: Vec<_> = m.choices.iter().map(|c| c.label.to_lowercase()).collect();
            if let Some(hit) =
                TypedPrefix::find(&mut m.typing, stroke, &labels, idx.map_or(0, |i| i + 1))
            {
                m.index = Some(hit);
                if m.index != idx {
                    m.reveal();
                }
            }
            return true;
        }
        match key {
            "escape" => self.preferences.trait_return = self.preferences.thread_traits.take(),
            "up" | "down" | "home" | "end" => {
                m.typing = None;
                m.index = Some(match key {
                    "home" => 0,
                    "end" => n - 1,
                    "up" => (idx.unwrap_or(0) + n - 1) % n,
                    _ => idx.map_or(0, |i| (i + 1) % n),
                });
                if m.index != idx {
                    m.reveal();
                }
            }
            "enter" | "space" => {
                let Some(idx) = idx else { return true };
                let selection = m.choices[idx].value.clone();
                let target = m.target;
                let scroll = m.scroll.clone();
                let bounds = m.bounds.clone();
                let viewport = m.viewport.clone();
                self.set_trait(idx);
                let choices = self.trait_choices(&selection);
                self.preferences.trait_return = (!choices.is_empty()).then(|| TraitsMenu {
                    target,
                    index: Some(idx.min(choices.len() - 1)),
                    typing: None,
                    choices,
                    bounds,
                    viewport,
                    scroll,
                });
            }
            _ => return false,
        }
        true
    }

    pub(super) fn has_scheduled_traits(&self, selection: &Selection) -> bool {
        self.picker_providers()
            .iter()
            .any(|p| p.name == selection.provider)
            && if self.unavailable_model(selection) {
                !selection.effort.is_empty()
            } else {
                !self.trait_choices(selection).is_empty()
            }
    }

    pub(super) fn traits_button(
        &self,
        target: ModelTarget,
        s: &Selection,
        cx: &Context<Self>,
    ) -> Div {
        self.traits_control(target, s, false, cx)
    }

    fn traits_control(
        &self,
        target: ModelTarget,
        s: &Selection,
        focused: bool,
        cx: &Context<Self>,
    ) -> Div {
        let custom = matches!(target, ModelTarget::Title(_)) && self.saved_custom_model(s);
        let unavailable = !custom && self.unavailable_model(s);
        let controls = self.model_controls(s);
        let driver = self.driver_for(&s.provider);
        let opts = self.trait_choices(s);
        let only_standard_access = opts.len() == 1
            && controls.standard_access
            && opts[0].section.as_ref() == "Cyber Access";
        if (unavailable && s.effort.is_empty())
            || (!unavailable && (opts.is_empty() || only_standard_access))
        {
            return div().hidden();
        }
        let fast_active = (controls.fast && s.fast) || (controls.ultrafast && s.ultrafast);
        let mut labels = Vec::new();
        if !s.effort.is_empty() {
            labels.push(effort_display(&s.effort));
        }
        if fast_active {
            labels.push(speed(s).to_owned());
        } else if (controls.fast || controls.ultrafast) && labels.is_empty() {
            labels.push(if driver == "Claude" {
                "Fast Off".to_owned()
            } else {
                speed(s).to_owned()
            });
        }
        if s.supports_ultracode(driver) && s.ultracode {
            labels.push("Ultracode".into());
        }
        if labels.is_empty() {
            labels.push("Options".into());
        }
        let custom_options = self.custom_options(s);
        if !custom_options.is_empty() {
            // Copied service tiers separate from reasoning with a dot just like
            // built-in tiers. Keep any additional custom options separate.
            let reasoning = custom_options
                .iter()
                .any(|opt| opt.reasoning(driver) && opt.selected(s, driver).is_some());
            let tier = custom_options
                .iter()
                .find(|opt| opt.speed(driver))
                .and_then(|opt| opt.selected(s, driver));
            labels.clear();
            for opt in &custom_options {
                if opt.toggle {
                    let on = s.model_options.get(&opt.id).is_some_and(|v| v == "true");
                    labels.push(if on { "On" } else { "Off" }.into());
                } else if !(reasoning && opt.speed(driver))
                    && let Some(choice) = opt.selected(s, driver)
                {
                    let mut text = choice.label.clone();
                    if opt.reasoning(driver)
                        && let Some(tier) = tier.filter(|c| c.id != "default")
                    {
                        text.push_str(" · ");
                        text.push_str(&tier.label);
                    }
                    labels.push(text);
                }
            }
            if labels.is_empty() {
                labels.push("Options".into());
            }
        }
        let active = self
            .preferences
            .thread_traits
            .as_ref()
            .filter(|m| m.target == target);
        let open = active.is_some();
        let returned = self
            .preferences
            .trait_return
            .as_ref()
            .filter(|m| m.target == target);
        let bounds = active
            .or(returned)
            .map(|m| m.bounds.clone())
            .unwrap_or_default();
        let saved = bounds.clone();
        let viewport = active
            .or(returned)
            .map(|m| m.viewport.clone())
            .unwrap_or_default();
        let width = viewport.clone();
        let measured = viewport.clone();
        let description = if unavailable {
            s.effort.clone()
        } else {
            labels.join(" · ")
        };
        let show_hint = !open
            && (focused || returned.is_some())
            && (self.preferences.dialog.is_some()
                || !self.preferences.trigger_clipped(bounds.get()))
            && !self
                .hint
                .as_ref()
                .is_some_and(|h| h.trigger.starts_with("thread-model-"));
        let selection = s.clone();
        let mut wrap = div().relative().flex_none().child(
            self.flat_settings_button(format!("traits-{target:?}"), cx, move |this, window, _| {
                this.preferences.trait_return = None;
                this.preferences.model_return = None;
                this.preferences.picker = None;
                this.preferences.thread_traits = (!open).then(|| {
                    let choices = if unavailable {
                        Vec::new()
                    } else {
                        this.trait_choices(&selection)
                    };
                    // A pointer opening has no keyboard cursor yet. Opening
                    // from the keyboard puts it on the first choice.
                    let index =
                        (window.last_input_was_keyboard() && !choices.is_empty()).then_some(0);
                    let menu = TraitsMenu {
                        target,
                        choices,
                        bounds: saved.clone(),
                        viewport: width.clone(),
                        index,
                        typing: None,
                        scroll: ScrollHandle::new(),
                    };
                    if !unavailable {
                        menu.reveal();
                    }
                    menu
                });
            })
            .when(target != ModelTarget::Scheduled, |s| {
                self.model_tab_stop(s, (target, true), open, returned.is_some(), cx)
            })
            .when(target == ModelTarget::Scheduled, |s| {
                s.when_some(self.scheduled_traits_button(), |s, focus| {
                    s.track_focus(focus)
                        .focus_visible(|s| s.border_color(self.settings_accent()))
                })
            })
            .when(self.preferences.phone, |s| s.text_size(px(16.)))
            .relative()
            .child(chat::picker_anchor(&bounds, open))
            .child(
                canvas(
                    move |_, window, _| {
                        let next = window.viewport_size();
                        if measured.replace(next) != next && open {
                            window.request_animation_frame();
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .aria_label(description.clone())
            .when(!open && !show_hint, |button| {
                self.with_hint(
                    button,
                    format!("thread-traits-{target:?}"),
                    description.clone(),
                    true,
                    cx,
                )
            })
            .when(returned.is_some(), |s| {
                self.keyboard_model_focus(s)
                    .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                        this.preferences.trait_return = None;
                        cx.notify();
                    }))
            })
            .px(px(8.))
            .font_weight(FontWeight::NORMAL)
            .child(
                icon(if fast_active { "zap" } else { "gauge" })
                    .size(px(15.))
                    .text_color(if fast_active {
                        if driver == "Claude" {
                            rgb(0xd97757)
                        } else {
                            self.fg()
                        }
                    } else {
                        self.dim()
                    }),
            )
            .child(description.clone()),
        );
        if show_hint {
            wrap = wrap.child(
                deferred(
                    div().absolute().bottom(px(32.)).left(relative(0.5)).child(
                        anchored()
                            .anchor(Anchor::BottomCenter)
                            .snap_to_window_with_margin(px(5.))
                            .child(
                                small()
                                    .flex_none()
                                    .whitespace_nowrap()
                                    .line_height(px(16.))
                                    .px(px(8.))
                                    .py(px(4.))
                                    .rounded(px(6.))
                                    .bg(self.surface())
                                    .border_1()
                                    .border_color(self.edge())
                                    .shadow_md()
                                    .child(description),
                            ),
                    ),
                )
                .priority(5),
            );
        }
        if let Some(menu) = active {
            let compact = self.preferences.phone;
            let screen = viewport.get();
            let button = bounds.get().inset(px(-1.));
            if self.preferences.dialog.is_none()
                && matches!(
                    target,
                    ModelTarget::Default(_) | ModelTarget::Fallback | ModelTarget::Title(_)
                )
                && self.preferences.trigger_clipped(bounds.get())
            {
                return wrap;
            }
            let below = screen.height - button.bottom();
            // Prefer below in a tie. The reference measures the inner list
            // against the viewport before adding its one-pixel frame.
            let natural_height = menu.height(compact);
            let above = below < natural_height + px(7.) && button.top() > below + px(1.);
            let available = if above { button.top() } else { below };
            let limit = (available - px(7.)).max(px(44.));
            let scrolls = natural_height > limit;
            // Only widen the 160px menu when the description, border, padding
            // and any scrollbar cannot fit together.
            let measure = self.settings_text_measure(cx);
            let detail = menu
                .choices
                .iter()
                .map(|c| {
                    let label_w = measure(&c.label, 14.) + if c.default { 48. } else { 0. };
                    measure(&c.detail, 12.).max(label_w)
                })
                .fold(0., f32::max);
            let chrome = if scrolls { 54. } else { 48. };
            let menu_width = px((detail.ceil() + chrome).max(160.)).min(screen.width - px(10.));
            // Keep the leading edge when a small shift is enough to fit.
            let align_end = button.left() + menu_width > screen.width;
            let (anchor, corner) = match (align_end, above) {
                (true, true) => (Anchor::BottomRight, Anchor::TopRight),
                (false, true) => (Anchor::BottomLeft, Anchor::TopLeft),
                (true, false) => (Anchor::TopRight, Anchor::BottomRight),
                (false, false) => (Anchor::TopLeft, Anchor::BottomLeft),
            };
            let backing = self.backdrop.menu_background();
            let blurred = backing.is_some();
            let popup = |pop: Stateful<Div>| {
                deferred(
                    div().absolute().left_0().top_0().child(
                        anchored()
                            .position_mode(AnchoredPositionMode::Local)
                            .anchor(anchor)
                            .attach(Bounds::new(Point::default(), button.size), corner)
                            .offset(point(px(0.), px(if above { -4. } else { 4. })))
                            .snap_to_window_with_margin(px(5.))
                            .child(
                                div()
                                    .relative()
                                    .children(backing)
                                    .child(pop)
                                    .when(scrolls, |s| s.child(settings_scrollbar(&menu.scroll))),
                            ),
                    ),
                )
                .priority(5)
            };
            let mut pop = col()
                .id("traits-popup")
                .flex_none()
                .w(menu_width)
                .max_h(limit)
                .overflow_y_scroll()
                .track_scroll(&menu.scroll)
                .p(px(4.))
                .when(scrolls, |s| s.pr(px(10.)))
                .bg(if blurred {
                    self.picker_tint(self.scheme_color(
                        "surface",
                        rgb(if self.state.options.light {
                            0xffffff
                        } else {
                            0x121212
                        }),
                    ))
                } else {
                    self.settings_menu_glass(self.surface())
                })
                .border_1()
                .rounded(px(8.))
                .border_color(if self.state.options.light {
                    self.edge()
                } else {
                    self.edge_contrast(rgb(0x272727))
                })
                .text_color(self.fg())
                .shadow_lg()
                .occlude()
                .when(self.preferences.dialog.is_some(), |s| {
                    s.on_mouse_down_out(cx.listener(|this, _, _, cx| {
                        this.preferences.thread_traits = None;
                        cx.notify();
                    }))
                });
            let mut section = SharedString::default();
            if unavailable {
                // A saved effort stays readable when the catalog is offline.
                // Replacing it with a built-in choice would change user data.
                pop = pop
                    .px(px(12.))
                    .py(px(10.))
                    .gap(px(4.))
                    .when(!self.state.options.light, |s| {
                        s.border_color(self.edge_contrast(rgb(0x2a2a2a)))
                    })
                    .text_color(self.dim())
                    .child(
                        small()
                            .line_height(px(16.))
                            .font_weight(weight())
                            .child("Reasoning effort"),
                    )
                    .child(
                        small()
                            .line_height(px(16.))
                            .text_color(self.dim().opacity(0.8))
                            .child(s.effort.clone()),
                    );
                return wrap.child(popup(pop));
            }
            for (i, choice) in menu.choices.iter().enumerate() {
                if choice.section != section {
                    if i != 0 {
                        pop = pop.child(
                            div()
                                .flex_none()
                                .h(px(1.))
                                .my(px(4.))
                                .mx(px(8.))
                                .bg(self.fg().opacity(0.08)),
                        );
                    }
                    section = choice.section.clone();
                    pop = pop.child(
                        row()
                            .h(px(26.))
                            .flex_none()
                            .px(px(8.))
                            .text_size(px(12.))
                            .text_color(self.dim())
                            .font_weight(weight())
                            .child(section.clone()),
                    );
                }
                let label =
                    row()
                        .gap(px(4.))
                        .child(choice.label.clone())
                        .when(choice.default, |s| {
                            s.child(
                                div()
                                    .text_size(px(if compact { 12. } else { 10. }))
                                    .line_height(px(if compact { 18. } else { 14. }))
                                    .font_weight(weight())
                                    .rounded(px(3.))
                                    .px(px(3.))
                                    .border_1()
                                    .border_color(self.fg().opacity(if self.state.options.light {
                                        0.18
                                    } else {
                                        0.12
                                    }))
                                    .bg(if self.state.options.light {
                                        self.outline_fill()
                                    } else {
                                        self.fg().opacity(0.08)
                                    })
                                    .child("Default"),
                            )
                        });
                let focused = menu.index == Some(i);
                pop = pop.child(
                    self.settings_control(format!("trait-{i}"), cx, move |this, _, _| {
                        this.set_trait(i)
                    })
                    .on_hover(cx.listener(move |this, over: &bool, window, cx| {
                        if let Some(m) = this.preferences.thread_traits.as_mut()
                            && m.target == target
                            && !window.last_input_was_keyboard()
                            && (*over || m.index == Some(i))
                        {
                            m.index = over.then_some(i);
                            m.typing = None;
                            cx.notify();
                        }
                    }))
                    .font_weight(FontWeight::NORMAL)
                    .justify_start()
                    .gap(px(8.))
                    .h(choice.height(compact))
                    .when(compact, |s| s.text_size(px(16.)))
                    .rounded(px(4.))
                    .px(px(8.))
                    .when(focused, |s| {
                        let base = self.scheme_color(
                            "over",
                            rgb(if self.state.options.light {
                                0xe4e4e7
                            } else {
                                0x2c2c2c
                            }),
                        );
                        s.bg(base.blend(self.fg().opacity(if self.state.options.light {
                            0.08
                        } else {
                            0.14
                        })))
                    })
                    .when(!focused && choice.selected, |s| {
                        s.bg(self
                            .fg()
                            .opacity(if self.state.options.light { 0.05 } else { 0.07 }))
                    })
                    .child(col().flex_1().min_w_0().child(label).when(
                        !choice.detail.is_empty(),
                        |s| {
                            s.child(
                                small()
                                    .text_color(if self.state.options.light {
                                        self.dim().opacity(0.8)
                                    } else {
                                        self.scheme_color("dim", rgb(0x848484))
                                    })
                                    .child(choice.detail.clone()),
                            )
                        },
                    ))
                    .when(choice.selected, |s| {
                        s.child(
                            icon("check")
                                .size(px(14.))
                                .flex_none()
                                .text_color(self.fg()),
                        )
                    }),
                );
            }
            wrap = wrap.child(popup(pop));
        }
        wrap
    }
}

impl Workspace {
    fn reveal_thread_button(&self, button: Stateful<Div>, focus: &FocusHandle) -> Stateful<Div> {
        if self.settings == Some("Threads")
            && self.preferences.reveal_row_control
            && self.preferences.row_focus.as_ref() == Some(focus)
        {
            // Measure the trigger itself. The picker and tooltip extend beyond it.
            let bounds = div().absolute().inset_0().child(div().size_full());
            button
                .relative()
                .child(self.reveal_settings_control(bounds, false))
        } else {
            button
        }
    }

    fn model_tab_stop(
        &self,
        button: Stateful<Div>,
        key: (ModelTarget, bool),
        open: bool,
        returned: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let mut controls = self.preferences.model_controls.borrow_mut();
        let focus = controls
            .entry(key)
            .or_insert_with(|| cx.focus_handle().tab_stop(true));
        // Dismissing a menu after resizing leaves the page where it is.
        // The next Tab or Shift+Tab reveals the newly focused control.
        button
            .when(!open && !returned, |s| self.reveal_thread_button(s, focus))
            .when(!open && !key.1, |s| {
                // Remember keyboard focus before a click moves it to search.
                let outlined = returned || self.preferences.row_focus.as_ref() == Some(focus);
                s.on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, _| {
                        this.model_picker.outlined_trigger = outlined;
                    }),
                )
            })
            .track_focus(focus)
            .tab_index(0)
            .when(!open, |button| {
                button.focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
            })
    }

    pub(in crate::ui) fn tab_from_model(
        &mut self,
        back: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if matches!(self.settings, Some("Threads" | "Projects" | "Worktrees"))
            && self.preferences.default_source.take().is_some()
        {
            cx.notify();
        }
        if matches!(self.settings, Some("Threads" | "Projects"))
            && self.preferences.thread_traits.is_some()
        {
            self.preferences.trait_return = self.preferences.thread_traits.take();
        }
        let key = self
            .preferences
            .model_return
            .as_ref()
            .map(|m| (m.target, false))
            .or_else(|| {
                self.preferences
                    .trait_return
                    .as_ref()
                    .map(|m| (m.target, true))
            });
        let Some(focus) =
            key.and_then(|k| self.preferences.model_controls.borrow().get(&k).cloned())
        else {
            return false;
        };
        self.preferences.model_return = None;
        self.preferences.trait_return = None;
        focus.focus(window, cx);
        if back {
            window.focus_prev(cx)
        } else {
            window.focus_next(cx)
        }
        cx.notify();
        true
    }

    fn keyboard_model_focus(&self, trigger: Stateful<Div>) -> Stateful<Div> {
        trigger.shadow(self.inset_focus_ring(2.))
    }

    // Compare both explicit and resolved defaults. Two automatic choices
    // can refer to different models, even with identical client settings.
    fn mixed_default_models(&self, target: ModelTarget, cx: &App) -> Option<bool> {
        let ModelTarget::Default(project) = target else {
            return None;
        };
        if self.preferences.this_machine {
            return None;
        }
        let peers = self.other_hosts(cx);
        if peers.is_empty() {
            return None;
        }
        let key = project.map(|id| self.scope_key(id));
        let mut automatic = true;
        let mut mixed = false;
        let mut first = None;
        for owner in std::iter::once(self).chain(peers.into_iter().map(|(_, w)| w)) {
            let scope = if let Some(key) = key {
                let Some(id) = owner.project_for_scope(key) else {
                    continue;
                };
                Some(id)
            } else {
                None
            };
            let normalize = |mut selection: Selection| {
                selection.permission = Permission::Supervised;
                selection.plan = false;
                selection
            };
            let stored = owner
                .stored_model(ModelTarget::Default(scope))
                .or_else(|| scope.and_then(|_| owner.stored_model(ModelTarget::Default(None))))
                .map(normalize);
            automatic &= stored.is_none();
            let effective = (!owner.picker_providers().is_empty())
                .then(|| normalize(owner.default_model(scope)));
            let pair = (stored, effective);
            if let Some(prev) = &first {
                mixed |= prev != &pair;
            } else {
                first = Some(pair);
            }
        }
        mixed.then_some(automatic)
    }

    fn model_row(
        &self,
        target: ModelTarget,
        current: Selection,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let model = |target| match target {
            ModelTarget::Default(project) if self.editing_shared(MODEL) => self
                .shared_thread_value(MODEL, project)
                .and_then(|v| self.parse_model(&v)),
            _ => self.stored_model(target),
        };
        let stored = model(target);
        let mixed = self.mixed_default_models(target, cx);
        let explicit = match target {
            ModelTarget::Default(project) => self.edited_thread_value(MODEL, project).is_some(),
            _ => stored.is_some(),
        };
        let parent = match target {
            ModelTarget::Title(Some(_)) => model(ModelTarget::Title(None)),
            ModelTarget::Default(Some(_)) => model(ModelTarget::Default(None)),
            _ => None,
        };
        let inherited = !explicit && (stored.is_some() || parent.is_some());
        // Keep the actual saved choice in the scoped selector even when
        // the provider is unavailable for new jobs on this machine.
        let current = stored.or(parent).unwrap_or(current);
        let generator = self.state.generator(&current.provider);
        let title = matches!(target, ModelTarget::Title(_));
        let custom = title && self.saved_custom_model(&current);
        let unavailable = !custom && self.unavailable_model(&current);
        let usable = self.picker_providers();
        let disabled = (explicit || inherited)
            && !generator.is_some_and(|g| g.enabled)
            && !usable.iter().any(|p| p.name == current.provider)
            && !(title && self.provider_enabled(&current.provider) && (unavailable || custom));
        let (label, description) = match target {
            ModelTarget::Title(_) => (
                "Text generation model",
                "For thread titles and other generated text. Source control has its own setting. Text generators from Providers also appear here.",
            ),
            ModelTarget::Fallback => (
                "Fallback model",
                "Used for new threads when the default model's provider is out of usage.",
            ),
            ModelTarget::Default(Some(_)) => ("Model", "Model for new threads in this project."),
            _ if explicit => (
                "Model",
                "Default model for new threads. Projects can override it.",
            ),
            _ => (
                "Model",
                "Default model for new threads, selected automatically. Projects can override it.",
            ),
        };
        let returned = self
            .preferences
            .model_return
            .as_ref()
            .filter(|m| m.target == target);
        let open = self
            .model_picker
            .setting
            .as_ref()
            .filter(|m| m.target == target);
        let anchor = returned
            .or(open)
            .map(|m| m.anchor.clone())
            .unwrap_or_else(|| Rc::new(Cell::new(Bounds::default())));
        let bounds = anchor.clone();
        let selection = if target == ModelTarget::Fallback && !explicit {
            Selection {
                provider: String::new(),
                model: String::new(),
                ..Selection::default()
            }
        } else {
            current.clone()
        };
        let button =
            self.flat_settings_button(format!("model-{target:?}"), cx, move |this, w, cx| {
                this.preferences.model_return = None;
                this.preferences.trait_return = None;
                this.preferences.thread_traits = None;
                this.preferences.picker = None;
                this.preferences.open_model = Some(ModelMenu {
                    target,
                    current: selection.clone(),
                    anchor: anchor.clone(),
                });
                this.show_menu(Menu::Models, w, cx);
            });
        let mut button = self
            .model_tab_stop(
                button,
                (target, false),
                open.is_some(),
                returned.is_some(),
                cx,
            )
            .when(returned.is_some(), |s| {
                self.keyboard_model_focus(s)
                    .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                        this.preferences.model_return = None;
                        cx.notify();
                    }))
            })
            .relative()
            .px(px(8.))
            .aria_label(label)
            .when(self.preferences.phone, |s| s.text_size(px(16.)))
            .font_weight(FontWeight::NORMAL)
            .child(chat::picker_anchor(&bounds, open.is_some()));
        let mut control = row().gap(px(6.)).flex_wrap().justify_end();
        // Only the name, not the adjacent provider badge, owns the tooltip.
        let trigger_text = |text: String, hint: String| {
            let id = format!("thread-model-{target:?}");
            div()
                .id(id.clone())
                .child(text)
                .when(open.is_none(), |span| {
                    self.with_hint(span, id, hint, true, cx)
                })
        };
        if let Some(automatic) = mixed {
            let text = if automatic {
                "Automatic (mixed)"
            } else {
                "Mixed"
            };
            control = control
                .child(button.child(trigger_text(text.into(), "Select a shared model".into())));
        } else if usable.is_empty()
            && !explicit
            && !inherited
            && !(title
                && (self.title_setting_default().is_some()
                    || self.state.generators.iter().any(|g| g.enabled)))
        {
            control = control.child(div().text_color(self.dim()).child(if title {
                "No text generation providers available."
            } else {
                "No providers available"
            }));
        } else if title && !explicit && !inherited && self.title_setting_default().is_none() {
            control = control
                .child(button.child(trigger_text("Choose model".into(), "Choose model".into())));
        } else if target == ModelTarget::Fallback && !explicit {
            control = control.child(button.child(trigger_text("None".into(), "None".into())));
        } else {
            button = if let Some(g) = generator {
                button.child(self.text_generator_badge(g, false))
            } else if current.provider == "Antigravity" {
                button.child(antigravity_icon())
            } else {
                button.child(
                    provider_icon(&current.provider)
                        .when(current.provider == "Codex", |s| s.text_color(self.dim())),
                )
            };
            let text = if custom {
                self.model_title(&current)
            } else {
                self.composer_model_label(&current)
            };
            let full_label = if unavailable {
                format!("{text} (Unavailable)")
            } else if custom || current.model.is_empty() {
                text.clone()
            } else {
                self.state
                    .providers
                    .iter()
                    .find(|p| p.name == current.provider)
                    .map_or_else(|| text.clone(), |p| self.catalog_label(p, &current.model))
            };
            control = control
                .child(
                    button
                        .child(trigger_text(text, full_label))
                        .when(unavailable, |s| {
                            s.child(self.unavailable_badge(self.preferences.phone))
                        }),
                )
                .when(!disabled && generator.is_none(), |s| {
                    let focused = window.last_input_was_keyboard()
                        && self
                            .preferences
                            .model_controls
                            .borrow()
                            .get(&(target, true))
                            .is_some_and(|f| f.is_focused(window));
                    s.child(self.traits_control(target, &current, focused, cx))
                });
        }
        let reset = explicit.then(|| {
            self.settings_click(format!("reset-{target:?}"), cx, move |this, _, _| {
                this.save_thread_model(target, None);
            })
            .size(px(18.))
            .aria_label(format!("Reset {label} to default"))
            .child(icon("undo-2").size(px(12.)).text_color(self.dim()))
        });
        let note = (disabled && target != ModelTarget::Fallback).then(|| {
            let name = generator.map_or(&current.provider, |g| &g.name);
            if generator.is_none()
                && !self
                    .state
                    .providers
                    .iter()
                    .any(|p| p.name == current.provider)
            {
                "This provider is not available on this environment.".to_owned()
            } else if matches!(target, ModelTarget::Default(_))
                && unavailable && self.provider_enabled(&current.provider)
            {
                format!("This model is unavailable on {}. Select that environment to choose its model separately.", self.machine())
            } else if generator.is_none() && self.provider_enabled(&current.provider) {
                format!("{name} is unavailable.")
            } else {
                format!("{name} is turned off.")
            }
        });
        let note = if let Some(automatic) = mixed {
            Some(format!(
                "{} differ. Select one environment or choose a shared model to edit effort.",
                if automatic {
                    "Automatic defaults"
                } else {
                    "Defaults"
                }
            ))
        } else if matches!(target, ModelTarget::Default(_)) {
            self.override_note(MODEL).or(note)
        } else {
            note
        };
        self.defaults_row((label, description), control, reset, note, window, cx)
    }

    // A configured but absent CLI still has a text-generation setup entry.
    // This display fallback must never be used to launch a generation job.
    fn title_setting_default(&self) -> Option<Selection> {
        self.state.default_title_model().or_else(|| {
            let provider = self.state.providers.iter().find(|p| {
                p.name == "Codex" && !p.custom && !p.installed && self.provider_enabled(&p.name)
            })?;
            // An offline provider can have locally defined models and traits.
            // Keep the low effort used for generated titles when it is offered.
            if let Some(model) = self
                .catalog(provider)
                .into_iter()
                .find(|model| !model.hidden)
            {
                let mut choice = self.choose_model(provider, &model.slug, &Selection::default());
                if self.custom_options(&choice).iter().any(|opt| {
                    opt.reasoning(provider.driver_name())
                        && opt.choices.iter().any(|c| c.id == "low")
                }) {
                    choice.effort = "low".into();
                }
                return Some(choice);
            }
            let mut choice = provider.selection_for("gpt-6-luna", &Selection::default());
            choice.effort = "low".to_owned();
            Some(choice)
        })
    }

    pub(super) fn title_model_row(&self, window: &Window, cx: &Context<Self>) -> Div {
        let selection = self
            .stored_model(ModelTarget::Title(None))
            .or_else(|| self.title_setting_default())
            .unwrap_or_else(|| self.default_model(None));
        self.model_row(
            ModelTarget::Title(self.preferences.scope),
            selection,
            window,
            cx,
        )
    }

    pub(super) fn title_area(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let key = "title-instructions";
        let current = self.thread_preference(key, "").to_string();
        let field = if let Some(input) = &self.preferences.title_instructions {
            input.clone()
        } else {
            let field = cx.new(|cx| TextareaState::new(window, cx).default_value(current.clone()));
            cx.subscribe_in(&field, window, move |this, field, e: &InputEvent, w, cx| {
                if this.preferences.title_instructions.as_ref() != Some(field) {
                    return;
                }
                if matches!(e, InputEvent::Blur) {
                    let value = field.read(cx).value();
                    if this.thread_preference(key, "") != value.trim() {
                        this.apply_setting(key, value.trim(), w, cx);
                    }
                }
                cx.notify();
            })
            .detach();
            self.preferences.title_instructions = Some(field.clone());
            field
        };
        let focused = field.read(cx).focus_handle(cx).is_focused(window);
        let label = "Thread title instructions";
        let heading = self.label_with_reset(
            label.into(),
            "Appended to the prompt for new and regenerated thread titles.",
            self.source_markers(key, label, self.thread_reset(key, cx), Some(window), cx),
        );
        let height = self
            .preferences
            .title_height
            .unwrap_or(if self.preferences.phone { 108. } else { 92. });
        let font = if self.preferences.phone { 16. } else { 14. };
        let area = div()
            .relative()
            .flex_none()
            .h(px(height))
            .max_w(px(672.))
            .mb(px(6.))
            .p(px(4.))
            .rounded(px(8.))
            .border_1()
            .border_color(if focused {
                self.settings_accent()
            } else if self.state.options.light {
                self.edge()
            } else {
                rgb(0x2a2a2a)
            })
            .bg(self.surface())
            .when(field.read(cx).value().is_empty(), |s| {
                s.child(
                    div()
                        .absolute()
                        .left(px(11.))
                        .right(px(11.))
                        .top(px(6.))
                        .bottom_0()
                        .overflow_hidden()
                        .text_size(px(font))
                        .line_height(px(if self.preferences.phone { 24. } else { 20. }))
                        .text_color(self.dim().opacity(0.8))
                        .child("Keep titles to a few words. Lead with the main subject."),
                )
            })
            .child(
                Textarea::new(&field)
                    .aria_label("Thread title instructions")
                    .appearance(false)
                    .bordered(false)
                    .w_full()
                    .h_full()
                    .text_size(px(font)),
            )
            .child(
                row()
                    .id("resize-title-instructions")
                    .aria_label("Resize thread title instructions")
                    .absolute()
                    .bottom_0()
                    .right_0()
                    .size(px(15.))
                    .occlude()
                    .cursor_row_resize()
                    .justify_center()
                    .children(
                        [3, 6]
                            .into_iter()
                            .flat_map(|end| (0..=end).map(move |i| (i, end - i)))
                            .map(|(x, y)| {
                                div()
                                    .absolute()
                                    .right(px(2. + x as f32))
                                    .bottom(px(2. + y as f32))
                                    .size(px(1.))
                                    .bg(self.dim())
                            }),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                            if event.click_count == 2 {
                                this.preferences.title_height = None;
                                this.preferences.title_resize = None;
                            } else {
                                this.preferences.title_resize = Some((event.position.y, height));
                            }
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    ),
            );
        col()
            .group(key)
            .gap(px(12.))
            .px(self.settings_inset())
            .py(px(12.))
            .child(heading)
            .child(area)
    }

    pub(super) fn new_projects_section(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let scoped = self.preferences.scope.is_some();
        let text = self.preference(ROOT, "").to_owned();
        let field = if let Some(input) = self.preferences.inputs.get(ROOT) {
            input.clone()
        } else {
            let field = cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(text.clone())
                    .placeholder("~/")
            });
            cx.subscribe_in(&field, window, |this, field, e: &InputEvent, w, cx| {
                if this.preferences.inputs.get(ROOT) != Some(field)
                    || !matches!(e, InputEvent::Blur | InputEvent::PressEnter { .. })
                {
                    return;
                }
                let value = field.read(cx).value();
                let next = value.trim();
                if next != value.as_ref() {
                    field.update(cx, |s, cx| s.set_value(next.to_owned(), w, cx));
                }
                if this.preference(ROOT, "") != next {
                    this.apply_setting(ROOT, next, w, cx);
                }
                if matches!(e, InputEvent::PressEnter { .. }) {
                    this.focus.focus(w, cx);
                }
                cx.notify();
            })
            .detach();
            self.preferences.inputs.insert(ROOT, field.clone());
            field
        };
        let focused = field.read(cx).focus_handle(cx).is_focused(window);
        let input = row()
            .h(px(if self.preferences.phone { 32. } else { 28. }))
            .w_full()
            .rounded(px(8.))
            .bg(self.surface())
            .border_1()
            .border_color(if focused {
                self.settings_accent()
            } else if self.state.options.light {
                self.edge()
            } else {
                rgb(0x2a2a2a)
            })
            .child(if scoped {
                // The environment explanation is the only tab stop in this control.
                div()
                    .w_full()
                    .truncate()
                    .px(px(9.))
                    .text_size(px(if self.preferences.phone { 16. } else { 14. }))
                    .when(text.is_empty(), |s| s.text_color(self.dim()))
                    .child(if text.is_empty() {
                        "~/".into()
                    } else {
                        text.clone()
                    })
                    .into_any_element()
            } else {
                self.editable_input(&field, cx)
                    .aria_label("Add project starts in")
                    .appearance(false)
                    .bordered(false)
                    .w_full()
                    .h(px(if self.preferences.phone { 30. } else { 26. }))
                    .text_size(px(if self.preferences.phone { 16. } else { 14. }))
                    .into_any_element()
            });
        let input = div()
            .w(px(288.))
            .when(!self.preferences.stacked, |s| s.max_w(relative(0.5)))
            .when(self.preferences.phone, |s| s.w_full())
            .child(if scoped {
                self.environment_control(ROOT, input, window, cx)
                    .w_full()
                    .into_any_element()
            } else {
                input.into_any_element()
            });
        let reset = (!scoped && !text.is_empty()).then(|| {
            self.settings_click("reset-project-root", cx, |this, w, cx| {
                this.preferences.inputs.remove(ROOT);
                this.apply_setting(ROOT, "", w, cx);
            })
            .size(px(18.))
            .child(icon("undo-2").size(px(12.)))
        });
        let on = self.pref_on("clone-into-host", false);
        let clone_reset = (!scoped && on).then(|| {
            self.settings_click("reset-clone", cx, |this, w, cx| {
                this.apply_setting("clone-into-host", "false", w, cx);
            })
            .size(px(18.))
            .child(icon("undo-2").size(px(12.)))
        });
        let content = vec![
            self.thread_row(
                (ROOT, "Add project starts in"),
                r#"Leave empty to use "~/" when the Add Project browser opens."#,
                input,
                reset,
                window,
                cx,
            ),
            self.thread_row(
                ("clone-into-host", "Clone into host folders"),
                "Clones go to github.com/owner/repo under the folder above, like ghq.",
                if scoped {
                    self.environment_control("clone-into-host", self.toggle_track(on), window, cx)
                        .into_any_element()
                } else {
                    self.thread_switch("clone-into-host", "Clone into host folders", on, window, cx)
                        .into_any_element()
                },
                clone_reset,
                window,
                cx,
            ),
        ];
        self.section("New projects", content)
    }

    pub(super) fn reset_project_input(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some(field) = self.preferences.inputs.get(ROOT)
            && field.read(cx).focus_handle(cx).is_focused(window)
        {
            let value = self.preference(ROOT, "").to_owned();
            field.update(cx, |s, cx| s.set_value(value, window, cx));
            self.focus.focus(window, cx);
            return true;
        }
        false
    }

    pub(super) fn thread_setting_key(&self, key: &str) -> String {
        scoped(key, self.preferences.scope)
    }

    pub(super) fn thread_preference<'a>(&'a self, key: &str, fallback: &'a str) -> &'a str {
        self.state
            .options
            .project_setting(self.preferences.scope, key)
            .or_else(|| self.project_file_setting(self.preferences.scope, key))
            .unwrap_or(fallback)
    }

    pub(super) fn thread_reset(
        &self,
        key: &'static str,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let saved = self.thread_setting_key(key);
        self.edited_thread_value(key, self.preferences.scope)
            .is_some()
            .then(|| {
                self.settings_click(format!("reset-{key}"), cx, move |this, _, _| {
                    if key == PERMISSIONS {
                        this.before_thread_default_change();
                    }
                    if key == PERMISSIONS && !this.preferences.this_machine {
                        this.set_shared_permission(None);
                        return;
                    }
                    if key == "title-instructions" {
                        this.preferences.title_instructions = None;
                    }
                    if this.preferences.scope.is_none()
                        && let Some((_, v)) = SETTLE_DEFAULTS.iter().find(|(k, _)| *k == key)
                    {
                        this.state
                            .options
                            .preferences
                            .insert(saved.clone(), (*v).into());
                    } else {
                        this.state.options.preferences.remove(&saved);
                    }
                    if key == PERMISSIONS && this.preferences.scope.is_none() {
                        this.state.options.selection.permission = Permission::Supervised;
                    }
                    this.save_settings();
                })
                .size(px(18.))
                .aria_label(format!("Reset {key} to default"))
                .child(icon("undo-2").size(px(12.)).text_color(self.dim()))
            })
    }

    pub(super) fn new_threads_section(&self, window: &Window, cx: &Context<Self>) -> Div {
        let project = self.preferences.scope;
        let current = if self.preferences.this_machine {
            self.default_model(project)
        } else {
            let permission = self
                .shared_thread_value(PERMISSIONS, project)
                .or_else(|| project.and_then(|_| self.shared_thread_value(PERMISSIONS, None)));
            Selection {
                permission: Self::parse_permission(permission.as_deref().unwrap_or_default()),
                ..self.automatic_model()
            }
        };
        let mut rows =
            vec![self.model_row(ModelTarget::Default(project), current.clone(), window, cx)];
        if project.is_none() {
            rows.push(
                self.model_row(
                    ModelTarget::Fallback,
                    self.stored_model(ModelTarget::Fallback)
                        .unwrap_or_else(|| current.clone()),
                    window,
                    cx,
                ),
            );
        }
        if self.settings != Some("Projects") {
            rows.push(self.defaults_row(
                (
                    "Permissions",
                    if project.is_none() {
                        "Default permissions for new threads. Projects can override them."
                    } else {
                        "Permissions for new threads in this project."
                    },
                ),
                self.choice(
                    PERMISSIONS,
                    current.permission.label(),
                    &["Supervised", "Auto-accept edits", "Auto", "Full access"],
                    160.,
                    cx,
                ),
                self.thread_reset(PERMISSIONS, cx),
                self.override_note(PERMISSIONS),
                window,
                cx,
            ));
        }
        rows.push(self.defaults_row(
            (
                "Workspace",
                if project.is_none() {
                    "Where new threads start. Projects and their g3.json can override it."
                } else {
                    "Where new threads in this project start."
                },
            ),
            self.choice(
                WORKSPACE,
                self.new_workspace(project),
                &["Current checkout", "New worktree"],
                160.,
                cx,
            ),
            self.thread_reset(WORKSPACE, cx),
            None,
            window,
            cx,
        ));
        self.section("New threads", rows)
    }
}

impl Workspace {
    fn layer_value(&self, key: &str, project: Option<Id>) -> Option<String> {
        let prefs = &self.state.options.preferences;
        if key == "project-scripts" {
            let count = self
                .settings_actions(&Self::project_action_source(project))
                .len();
            return (count > 0)
                .then(|| format!("{count} {}", if count == 1 { "item" } else { "items" }));
        }
        if matches!(key, "auto-settle" | "settle-days") {
            if !["auto-settle", "settle-days"]
                .iter()
                .any(|k| prefs.contains_key(&scoped(k, project)))
            {
                return None;
            }
            if self.state.options.project_setting(project, "auto-settle") != Some("true") {
                return Some("Off".into());
            }
            let days = self
                .state
                .options
                .project_setting(project, "settle-days")
                .unwrap_or("14");
            return Some(format!(
                "{days} {}",
                if days == "1" { "day" } else { "days" }
            ));
        }
        let value = self.edited_thread_value(key, project)?;
        let v = &value;
        if key == "snooze-options" {
            let count = serde_json::from_str::<Vec<serde_json::Value>>(v)
                .ok()?
                .len();
            return Some(format!(
                "{count} {}",
                if count == 1 { "item" } else { "items" }
            ));
        }
        if matches!(key, MODEL | FALLBACK | "thread.title-model") {
            return serde_json::from_str::<Selection>(v).ok().map(|s| s.model);
        }
        Some(match v.as_str() {
            "true" => "On".into(),
            "false" => "Off".into(),
            "" => "Empty".into(),
            _ => v.clone(),
        })
    }

    pub(super) fn source_markers(
        &self,
        key: &'static str,
        label: &'static str,
        reset: Option<Stateful<Div>>,
        window: Option<&Window>,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let id: SharedString = format!("source-{key}").into();
        let focus = window.map(|_| self.preferences.discovery.control(&id, cx));
        let keyboard = window
            .zip(focus.as_ref())
            .is_some_and(|(w, f)| w.last_input_was_keyboard() && f.is_focused(w));
        let project = self.preferences.scope.filter(|_| {
            !matches!(
                key,
                ROOT | "resume-usage" | "snooze-usage" | "clone-into-host" | "idle-compaction"
            )
        });
        let overridden = project.is_some() && self.layer_value(key, project).is_some();
        let title_default = (key == "thread.title-model")
            .then(|| self.title_setting_default())
            .flatten();
        let base = match key {
            "project-scripts" => "0 items",
            "snooze-options" => "5 items",
            PERMISSIONS => Permission::default().label(),
            WORKSPACE => "Current checkout",
            "worktree-submodules" => "Recursive",
            "worktree-from-remote" => "On",
            "worktree-prefix" => "g3",
            "branch-naming" => "Static prefix",
            "cleanup-mode" => "Inherit",
            "idle-compaction" => "When you return",
            "settle-days" | "auto-settle" => "7 days",
            "settle-merged" => "On",
            ROOT | "worktree-directory" | "title-instructions" => "Empty",
            "response-streaming" => "Show finished paragraphs",
            "thread.title-model" => title_default
                .as_ref()
                .map_or("Automatic", |s| s.model.as_str()),
            MODEL => "Automatic",
            FALLBACK => "Not set",
            _ => "Off",
        };
        let has_override = |id| {
            if matches!(key, "project-scripts" | MODEL | PERMISSIONS) {
                return self.layer_value(key, Some(id)).is_some();
            }
            let prefs = &self.state.options.preferences;
            prefs.contains_key(&scoped(key, Some(id)))
                || (matches!(key, "auto-settle" | "settle-days")
                    && ["auto-settle", "settle-days"]
                        .iter()
                        .any(|k| prefs.contains_key(&scoped(k, Some(id)))))
        };
        let overrides: Vec<_> = if self.preferences.scope.is_none() {
            std::iter::once(Id::nil())
                .chain(self.state.projects.iter().map(|p| p.id))
                .filter(|id| has_override(*id))
                .collect()
        } else {
            Vec::new()
        };
        let visible = keyboard
            || project.is_some()
            || !overrides.is_empty()
            || self.preferences.default_source == Some(key);
        let mut markers = row().id(format!("markers-{key}")).gap(px(6.));
        if let Some(window) =
            window.filter(|_| matches!(self.settings, Some("Threads" | "Worktrees" | "Projects")))
        {
            let id: SharedString = format!("thread-reset-{key}").into();
            let handle = self
                .preferences
                .discovery
                .control(&id, cx)
                .tab_stop(reset.is_some());
            if let Some(reset) = reset {
                let hint = if project.is_some() {
                    "Reset to inherited value"
                } else {
                    "Reset to default"
                };
                let keyboard = window.last_input_was_keyboard() && handle.is_focused(window);
                let target = handle.clone();
                let reset = self
                    .reveal_thread_button(reset, &handle)
                    .track_focus(&handle)
                    .tab_index(0)
                    .size(px(20.))
                    .rounded(px(3.))
                    .focus_visible(|s| {
                        s.shadow(self.inset_focus_ring(if key == snooze::KEY { 2. } else { 1. }))
                    })
                    .aria_label(format!("{label}. {hint}"))
                    .on_mouse_down(MouseButton::Left, move |_, w, cx| target.focus(w, cx));
                markers = markers.child(self.usage_hint(reset, id.to_string(), hint, keyboard, cx));
            } else {
                // Reset disappears after activation. Keep its position in the
                // tab order so the next Tab reaches the source button.
                markers = markers.track_focus(&handle);
            }
        } else {
            markers = markers.children(reset);
        }
        let open = self.preferences.default_source == Some(key);
        let file_backed = matches!(key, WORKSPACE | "worktree-submodules");
        let environment = self
            .layer_value(key, None)
            // Item counts alone cannot distinguish an edited list from the default.
            .filter(|v| {
                file_backed || matches!(key, MODEL | PERMISSIONS | snooze::KEY) || v != base
            });
        let shared = |project| {
            if !self.preferences.this_machine || !matches!(key, MODEL | PERMISSIONS) {
                return None;
            }
            let value = self.shared_thread_value(key, project)?;
            if key == MODEL {
                return self.parse_model(&value).map(|s| s.model);
            }
            Some(value)
        };
        let shared_project = project.and_then(|id| shared(Some(id)));
        let shared_default = shared(None);
        let from_file = self
            .project_file_setting(project, key)
            .filter(|_| !overridden && environment.is_none());
        let legacy_config = file_backed
            && project.is_some_and(|id| {
                self.state
                    .projects
                    .iter()
                    .any(|p| p.id == id && p.file_defaults.legacy_config)
            });
        let config = if legacy_config { "t3.json" } else { "g3.json" };
        let mut summary: String = if overridden {
            "Overridden for this project".into()
        } else if shared_project.is_some() || (environment.is_none() && shared_default.is_some()) {
            "Inherited from All environments".into()
        } else if self.editing_shared(key) && environment.is_some() {
            "Set for all environments".into()
        } else if from_file.is_some() {
            self.tr("Inherited from the repository's g3.json")
                .replace("g3.json", config)
        } else if project.is_some() {
            format!("Inherited from {}", self.machine())
        } else if environment.is_some() {
            "Set on the environment".into()
        } else {
            "Built-in default".into()
        };
        match overrides.len() {
            0 => {}
            1 => summary.push_str(" · 1 project override"),
            n => summary.push_str(&format!(" · {n} project overrides")),
        }
        let target = focus.clone();
        let mut trigger = div()
            .relative()
            .when(
                keyboard && self.settings == Some("Threads") && self.preferences.reveal_row_control,
                |s| self.reveal_settings_control(s, false),
            )
            .when(
                keyboard && matches!(self.settings, Some("Projects" | "Worktrees")),
                |trigger| {
                    let scroll = self.preferences.scroll.clone();
                    trigger.on_children_prepainted(move |bounds, w, _| {
                        let Some(button) = bounds.first() else { return };
                        let viewport = scroll.bounds();
                        if button.top() < viewport.top() || button.bottom() > viewport.bottom() {
                            let offset = scroll.offset();
                            let y = (offset.y + viewport.center().y - button.center().y)
                                .clamp(-scroll.max_offset().y, px(0.));
                            if y != offset.y {
                                scroll.set_offset(point(offset.x, y));
                                w.on_next_frame(|w, _| w.refresh());
                            }
                        }
                    })
                },
            )
            .child(
                self.settings_click(id, cx, move |this, w, cx| {
                    if let Some(focus) = &target {
                        focus.focus(w, cx);
                    }
                    this.preferences.default_source = (!open).then_some(key);
                })
                .when_some(focus, |s, focus| {
                    s.track_focus(&focus).tab_index(0).when(!open, |s| {
                        s.focus_visible(|s| s.shadow(self.inset_focus_ring(0.)))
                    })
                })
                .aria_label(format!(
                    "{label}. {summary}. Show where this value comes from"
                ))
                .when(!open, |s| {
                    let hint_id = format!("source-hint-{key}");
                    self.usage_hint(s, hint_id, summary, keyboard, cx)
                })
                .when(!open && self.settings == Some("Worktrees"), |s| {
                    s.on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                        let key = event.keystroke.key.as_str();
                        if matches!(key, "up" | "down")
                            && event.keystroke.modifiers == gpui::Modifiers::default()
                        {
                            Self::dialog_scroll_key(&this.preferences.scroll, key, false);
                            cx.stop_propagation();
                            cx.notify();
                        }
                    }))
                })
                .size(px(16.))
                .rounded(px(2.))
                .when(open, |s| s.bg(self.fg().opacity(0.04)))
                .child(icon("layers").size(px(12.)).text_color(if overridden {
                    self.settings_accent()
                } else {
                    self.dim()
                })),
            );
        if open {
            let mut card = col()
                .px(px(12.))
                .py(px(10.))
                .w(px(320.))
                .rounded(px(10.))
                .border_1()
                .shadow_lg()
                .bg(self.scheme_color(
                    "surface",
                    rgb(if self.state.options.light {
                        0xffffff
                    } else {
                        0x101010
                    }),
                ))
                .border_color(self.scheme_color(
                    "edge",
                    rgb(if self.state.options.light {
                        0xe4e4e7
                    } else {
                        0x252525
                    }),
                ))
                .occlude()
                .font_weight(FontWeight::NORMAL)
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    this.preferences.default_source = None;
                    cx.notify();
                }))
                .child(
                    row()
                        .gap(px(6.))
                        .h(px(16.))
                        .mb(px(6.))
                        .text_size(px(12.))
                        .text_color(self.dim())
                        .font_weight(weight())
                        .child(icon(self.machine_glyph()).size(px(14.)))
                        .child(self.machine().to_owned()),
                );
            let mut layers = Vec::with_capacity(3);
            if project.is_some() {
                layers.push(("Project", self.layer_value(key, project)));
                if shared_project.is_some() {
                    layers.push(("Shared project", shared_project));
                }
            }
            layers.push((
                if self.editing_shared(key) {
                    "All environments"
                } else {
                    "Environment"
                },
                environment,
            ));
            if shared_default.is_some() {
                layers.push(("All environments", shared_default));
            }
            if file_backed && project.is_some() {
                layers.push((config, from_file.map(str::to_owned)));
            }
            layers.push(("Default", Some(base.to_string())));
            let mut found = false;
            for (label, value) in layers {
                let effective = !found && value.is_some();
                let inherits = value.is_none();
                found |= effective;
                card = card.child(
                    row()
                        .h(px(28.))
                        .gap(px(6.))
                        .px(px(8.))
                        .rounded(px(6.))
                        .when(effective, |r| r.bg(self.fg().opacity(0.06)))
                        .when(!effective, |r| r.text_color(self.dim()))
                        .child(
                            div()
                                .when(effective, |s| s.font_weight(weight()))
                                .child(label),
                        )
                        .child(spacer())
                        .child(
                            div()
                                .max_w(px(128.))
                                .truncate()
                                .when(inherits, |s| s.opacity(0.6))
                                .child(value.unwrap_or_else(|| "Inherits".into())),
                        )
                        .child(
                            icon("check")
                                .size(px(14.))
                                .text_color(self.settings_accent())
                                .when(!effective, |s| s.invisible()),
                        ),
                );
            }
            if !overrides.is_empty() {
                let ids = overrides.clone();
                let list_len_one = ids.len() == 1;
                let mut list = col()
                    .id(format!("overridden-{key}"))
                    .max_h(px(196.))
                    .overflow_y_scroll();
                for id in overrides {
                    let label = self
                        .state
                        .projects
                        .iter()
                        .find(|p| p.id == id)
                        .map_or_else(|| self.scratch_project_name(), |p| p.name.as_str());
                    let value = self.layer_value(key, Some(id)).unwrap_or_default();
                    list = list.child(
                        self.settings_click(format!("scope-{key}-{id}"), cx, move |this, _, _| {
                            this.select_scope(Some(id));
                        })
                        .px(px(8.))
                        .flex_none()
                        .font_weight(FontWeight::NORMAL)
                        .child(div().min_w_0().truncate().child(label.to_string()))
                        .child(spacer())
                        .child(div().truncate().text_color(self.dim()).child(value)),
                    );
                }
                card = card
                    .child(div().h(px(1.)).my(px(6.)).mx(px(4.)).bg(self.edge()))
                    .child(
                        row()
                            .px(px(8.))
                            .h(px(22.))
                            .text_size(px(12.))
                            .text_color(self.dim())
                            .child("Overridden by")
                            .child(spacer())
                            // Actions are managed through their dedicated editor.
                            .when(key != "project-scripts", |r| {
                                r.child(
                                    self.settings_click(
                                        format!("reset-overrides-{key}"),
                                        cx,
                                        move |this, _, _| {
                                            if matches!(key, MODEL | PERMISSIONS) {
                                                this.before_thread_default_change();
                                            }
                                            for id in &ids {
                                                if this.editing_shared(key) {
                                                    this.set_shared_thread_value(
                                                        key,
                                                        Some(*id),
                                                        None,
                                                    );
                                                    continue;
                                                }
                                                for name in
                                                    if matches!(key, "settle-days" | "auto-settle")
                                                    {
                                                        &["settle-days", "auto-settle"][..]
                                                    } else {
                                                        std::slice::from_ref(&key)
                                                    }
                                                {
                                                    this.state
                                                        .options
                                                        .preferences
                                                        .remove(&scoped(name, Some(*id)));
                                                }
                                            }
                                            this.preferences.default_source = None;
                                            if !this.editing_shared(key) {
                                                this.save_settings();
                                            }
                                        },
                                    )
                                    .text_color(self.fg())
                                    .child(if list_len_one {
                                        "Reset it"
                                    } else {
                                        "Reset all"
                                    }),
                                )
                            }),
                    )
                    .child(list);
            }
            trigger = trigger.child(
                deferred(
                    div().absolute().top_0().left_0().child(
                        anchored()
                            .anchor(Anchor::TopLeft)
                            .position_mode(AnchoredPositionMode::Local)
                            .attach(
                                Bounds::new(Point::default(), size(px(16.), px(16.))),
                                Anchor::BottomRight,
                            )
                            // Offset by the trigger width so the near edges line up.
                            // GPUI mirrors this offset when the other side has more room.
                            .offset(point(px(-16.), px(-2.)))
                            .snap_to_window_with_margin(px(5.))
                            .child(div().py(px(8.)).child(card)),
                    ),
                )
                .priority(5),
            );
        }
        markers = markers.child(trigger.when(!visible, |r| {
            r.opacity(0.).group_hover(key, |s| s.opacity(1.))
        }));
        Some(markers)
    }

    fn thread_reset_focused(&self, key: &str, window: &Window, cx: &App) -> bool {
        window.last_input_was_keyboard()
            && matches!(self.settings, Some("Threads" | "Worktrees" | "Projects"))
            && self
                .preferences
                .discovery
                .control(&format!("thread-reset-{key}").into(), cx)
                .is_focused(window)
    }

    pub(super) fn thread_row(
        &self,
        (key, label): (&'static str, &'static str),
        detail: &'static str,
        control: impl IntoElement,
        reset: Option<Stateful<Div>>,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let restored = reset.is_none() && self.thread_reset_focused(key, window, cx);
        let row = self
            .settings_row_with_reset(
                label,
                detail,
                control,
                self.source_markers(key, label, reset, Some(window), cx),
            )
            .group(key)
            .when(restored, |s| s.shadow(self.inset_focus_ring(1.)));
        self.focus_settings_row(row, key, cx)
    }

    fn defaults_row(
        &self,
        text: (&'static str, &str),
        control: Div,
        reset: Option<Stateful<Div>>,
        note: Option<String>,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let (label, description) = text;
        let key = match label {
            "Permissions" => PERMISSIONS,
            "Workspace" => WORKSPACE,
            "Fallback model" => FALLBACK,
            "Text generation model" => "thread.title-model",
            _ => MODEL,
        };
        let restored = reset.is_none() && self.thread_reset_focused(key, window, cx);
        let title = row()
            .gap(px(6.))
            .font_weight(weight())
            .child(label)
            .children(self.source_markers(key, label, reset, Some(window), cx));
        let content = col()
            .flex_1()
            .min_w_0()
            .gap(px(4.))
            .child(title)
            .child(
                small()
                    .line_height(px(18.))
                    .text_color(self.dim())
                    .child(description.to_owned()),
            )
            .when_some(note, |s, n| {
                s.child(small().line_height(px(18.)).text_color(self.dim()).child(n))
            });
        let row = self.focus_settings_row(
            self.setting_layout()
                .group(key)
                .when(restored, |s| s.shadow(self.inset_focus_ring(1.)))
                .child(content.when(self.preferences.stacked, |s| s.flex_none().w_full()))
                .child(control),
            key,
            cx,
        );
        self.settings_destination(row, label)
    }
}

impl Workspace {
    fn environment_control(
        &self,
        key: &'static str,
        control: Div,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let id: SharedString = format!("inert-{key}").into();
        let focus = self.preferences.discovery.control(&id, cx);
        let reason = "Environment-wide setting. Select an environment to change it.";
        self.usage_hint(
            row()
                .id(id.clone())
                .track_focus(&focus)
                .tab_index(0)
                .aria_label(reason)
                .rounded(px(6.))
                .focus_visible(|s| s.shadow(self.inset_focus_ring(0.)))
                .child(control.opacity(0.5)),
            id.to_string(),
            reason,
            window.last_input_was_keyboard() && focus.is_focused(window),
            cx,
        )
    }

    pub(super) fn thread_switch(
        &self,
        key: &'static str,
        label: &'static str,
        on: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let focus = self.preferences.discovery.control(&key.into(), cx);
        let keyboard = window.last_input_was_keyboard() && focus.is_focused(window);
        self.settings_click(key, cx, move |this, w, cx| {
            this.apply_setting(key, if on { "false" } else { "true" }, w, cx)
        })
        .aria_label(label)
        .track_focus(&focus)
        .tab_index(0)
        .h(px(if self.preferences.phone { 22. } else { 18. }))
        .rounded_full()
        .child(
            self.toggle_track(on)
                .when(keyboard, |s| s.shadow(self.inset_focus_ring(1.))),
        )
    }

    pub(super) fn usage_limit_option(
        &self,
        key: &'static str,
        label: &'static str,
        detail: &'static str,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let on = self.pref_on(key, false);
        let button = if self.preferences.scope.is_some() {
            self.environment_control(key, self.toggle_track(on), window, cx)
        } else {
            self.thread_switch(key, label, on, window, cx)
        };
        self.thread_row((key, label), detail, button, None, window, cx)
    }
}
