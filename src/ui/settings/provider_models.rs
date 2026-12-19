use super::*;
use kit::component::tooltip::Tooltip;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use unicode_normalization::UnicodeNormalization;

mod custom;
use custom::{Definition, Draft, Popup};
use std::{cell::Cell, rc::Rc};

/// The picker and the editor both consume the environment's catalog. The
/// order persists across refreshes, including when a driver drops a model.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Library {
    hidden: BTreeSet<String>,
    order: Vec<String>,
    custom: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    custom_order: Vec<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    options: BTreeMap<String, Vec<Definition>>,
}

#[derive(Default)]
pub(super) struct ModelEditor {
    pub(super) scroll: ScrollHandle,
    form: Option<ModelForm>,
    adding: Option<NewModel>,
    held: HashMap<(String, String), bool>,
}

impl ModelEditor {
    pub(super) fn menu_open(&self) -> bool {
        self.form.as_ref().is_some_and(|f| f.popup.is_some())
    }

    pub(super) fn close_menu(&mut self) {
        if let Some(form) = &mut self.form {
            form.popup = None;
        }
    }
}

struct NewModel {
    provider: String,
    field: Entity<InputState>,
    reveal: Cell<bool>,
    error: Option<String>,
}

struct ModelForm {
    provider: String,
    editing: String,
    reveal: Rc<Cell<bool>>,
    field: Entity<InputState>,
    options: Vec<Draft>,
    popup: Option<Popup>,
    cursor: Option<usize>,
    scroll: ScrollHandle,
    error: Option<String>,
}

#[derive(Clone)]
struct ModelHint {
    bounds: Rc<Cell<Bounds<Pixels>>>,
    name: SharedString,
    slug: Option<SharedString>,
    code_font: SharedString,
}

impl ModelHint {
    fn card(&self, cx: &App) -> Div {
        chat::hint_card(self.name.clone(), cx).when_some(self.slug.clone(), |s, slug| {
            s.child(
                div()
                    .font_family(self.code_font.clone())
                    .text_size(px(11.))
                    .text_color(Theme::global(cx).muted_foreground)
                    .child(slug),
            )
        })
    }
}

impl Render for ModelHint {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        anchored()
            .anchor(Anchor::BottomLeft)
            .attach(self.bounds.get(), Anchor::TopLeft)
            .offset(point(px(0.), px(-4.)))
            .snap_to_window_with_margin(px(5.))
            .child(self.card(cx))
    }
}

pub(in crate::ui) struct Entry {
    pub slug: String,
    pub name: String,
    pub hidden: bool,
    pub favorite: bool,
    custom: bool,
    missing: bool,
    group: u8,
}

fn search_key(text: &str) -> String {
    text.nfc().collect::<String>().to_lowercase()
}

impl Entry {
    fn matches_query(&self, query: &str) -> bool {
        query.is_empty()
            || search_key(&self.slug).contains(query)
            || search_key(&self.name).contains(query)
    }
}

// Claude's built-in catalog can be edited before setup. Keep the picker and
// automatic defaults on the same availability checks as other drivers.
fn editor_models(p: &Provider) -> &[String] {
    if p.driver_name() == "Claude" {
        &p.models
    } else if p.driver_name() == "Codex"
        && !p.ready
        && p.health.checked_at != 0
        && !p.health.auth_unknown
    {
        // A signed-out Codex CLI can still return its local cache. T3
        // exposes only user-provided entries until the agent is available.
        &[]
    } else {
        reported_models(p)
    }
}

fn reported_models(p: &Provider) -> &[String] {
    if !p.installed || p.health.probe_exit.is_some() {
        &[]
    } else {
        &p.models
    }
}

impl Workspace {
    fn model_input_frame(&self, focused: bool) -> Div {
        row()
            .rounded(px(8.))
            .border_1()
            .border_color(if focused {
                self.settings_accent()
            } else {
                self.field_border()
            })
            .bg(if self.state.options.light {
                self.bg()
            } else {
                self.scheme_color("surface", rgb(0x0f0f0f))
            })
            .when(focused, |s| {
                s.shadow(vec![BoxShadow {
                    color: self.settings_accent().opacity(0.24).into(),
                    offset: Point::default(),
                    blur_radius: px(0.),
                    spread_radius: px(4.),
                    inset: true,
                }])
            })
    }

    pub(super) fn provider_layout_changed(&mut self) {
        self.preferences.models.close_menu();
        if self.preferences.picker.as_ref().is_some_and(|p| {
            matches!(
                p.key,
                "runtime-auth" | "idle-compaction" | "instance-compaction"
            )
        }) {
            self.preferences.picker = None;
        }
    }

    pub(in crate::ui) fn saved_custom_model(&self, s: &Selection) -> bool {
        self.library(&s.provider).custom.contains_key(&s.model)
    }

    fn model_row_focus(&self, action: &str, slug: &str, cx: &App) -> FocusHandle {
        self.preferences
            .discovery
            .control(&format!("model-{action}-{slug}").into(), cx)
    }

    fn add_custom_model_focus(&self, cx: &App) -> FocusHandle {
        self.preferences
            .discovery
            .control(&"add-custom-model".into(), cx)
    }

    fn model_row_control(
        &self,
        control: Stateful<Div>,
        action: &str,
        model: &Entry,
        tip: impl Into<SharedString>,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let handle = self.model_row_focus(action, &model.slug, cx);
        let keyboard = handle.is_focused(window) && window.last_input_was_keyboard();
        let button = control
            .when(action != "info", |s| s.rounded(px(4.)))
            .track_focus(&handle)
            .tab_index(0)
            .relative()
            .children(self.provider_focus_marker(&handle, window.viewport_size().width < px(1024.)))
            .focus_visible(|s| {
                s.shadow(self.inset_focus_ring(if action == "info" { 0. } else { 2. }))
            });
        if action == "info" {
            let hint = ModelHint {
                bounds: Default::default(),
                name: tip.into(),
                slug: (model.name != model.slug).then(|| model.slug.clone().into()),
                code_font: self.code_font().to_owned().into(),
            };
            let button = button.relative().child(chat::capture_bounds(&hint.bounds));
            if keyboard {
                return button.child(
                    deferred(
                        div().absolute().left_0().top(px(-4.)).child(
                            anchored()
                                .anchor(Anchor::BottomLeft)
                                .snap_to_window_with_margin(px(5.))
                                .child(hint.card(cx)),
                        ),
                    )
                    .priority(6),
                );
            }
            return button.tooltip(move |_, cx| cx.new(|_| hint.clone()).into());
        }
        self.usage_hint(
            button,
            format!("model-{action}-{}", model.slug),
            tip,
            keyboard,
            cx,
        )
    }

    // A single-column provider page continues below the inline editor. If
    // that was its last row the next control belongs to Usage providers.
    fn after_model_editor(&self, form: &ModelForm, w: &Window, cx: &App) -> Option<FocusHandle> {
        if self.preferences.runtime.split || w.viewport_size().width < px(1024.) {
            return None;
        }
        let p = self
            .state
            .providers
            .iter()
            .find(|p| p.name == form.provider)?;
        let rows = self.library_rows(p, true);
        let query = self
            .preferences
            .inputs
            .get("filter-models")
            .filter(|_| rows.len() > 8)
            .map(|input| search_key(input.read(cx).value().trim()))
            .unwrap_or_default();
        let index = rows.iter().position(|row| row.slug == form.editing)?;
        if let Some(row) = rows[index + 1..]
            .iter()
            .find(|row| row.matches_query(&query))
        {
            return Some(self.model_row_focus("info", &row.slug, cx));
        }
        if let Some(add) = &self.preferences.models.adding {
            return Some(add.field.read(cx).focus_handle(cx));
        }
        (self.state.client_scopes.is_none() && !self.disconnected)
            .then(|| self.preferences.discovery.control(&"Add hub".into(), cx))
    }

    fn close_custom_editor(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(form) = self.preferences.models.form.take() {
            // Collapsing the nested list leaves focus on its last visible name.
            if w.viewport_size().width < px(1024.)
                && let Some(p) = self
                    .state
                    .providers
                    .iter()
                    .find(|p| p.name == form.provider)
            {
                let rows = self.library_rows(p, true);
                let query = self
                    .preferences
                    .inputs
                    .get("filter-models")
                    .filter(|_| rows.len() > 8)
                    .map(|input| search_key(input.read(cx).value().trim()))
                    .unwrap_or_default();
                if let Some(row) = rows.iter().rfind(|row| row.matches_query(&query)) {
                    self.model_row_focus("info", &row.slug, cx).focus(w, cx);
                    return;
                }
            }
            self.model_row_focus("edit", &form.editing, cx).focus(w, cx);
        }
    }

    fn library(&self, name: &str) -> Library {
        serde_json::from_str(self.preference(&format!("models.{name}"), "{}")).unwrap_or_default()
    }
    fn write_library(&mut self, name: &str, library: &Library) {
        self.state.options.preferences.insert(
            format!("models.{name}"),
            serde_json::to_string(library).unwrap(),
        );
        self.save_settings();
    }

    pub(in crate::ui) fn catalog(&self, p: &Provider) -> Vec<Entry> {
        self.library_rows(p, false)
    }

    pub(in crate::ui) fn has_catalog_model(&self, p: &Provider, slug: &str) -> bool {
        if slug.is_empty() {
            return false;
        }
        if reported_models(p).iter().any(|m| m == slug) {
            return true;
        }
        let key = format!("models.{}", p.name);
        let Some(raw) = self.state.options.preferences.get(&key) else {
            return false;
        };
        if !raw.contains(slug) {
            return false;
        }
        serde_json::from_str::<Library>(raw)
            .ok()
            .is_some_and(|lib| lib.custom.contains_key(slug))
    }

    fn library_rows(&self, p: &Provider, editor: bool) -> Vec<Entry> {
        let lib = self.library(&p.name);
        let reported = if editor {
            editor_models(p)
        } else {
            reported_models(p)
        };
        let prefix = format!("favorite.{}.", p.name);
        let absent = self.state.options.preferences.iter().filter_map(|(k, v)| {
            let id = k.strip_prefix(&prefix)?;
            (editor
                && v == "true"
                && !lib.custom.contains_key(id)
                && !reported.iter().any(|m| m == id))
            .then_some(id)
        });
        let mut result = reported
            .iter()
            .map(String::as_str)
            .chain(
                lib.custom
                    .keys()
                    .filter(|id| !reported.contains(id))
                    .map(String::as_str),
            )
            .chain(absent)
            // Never synthesize a "default" picker row. A user can explicitly
            // save that alias, which delegates the choice to the provider.
            .filter(|m| !m.is_empty() && (*m != "default" || lib.custom.contains_key(*m)))
            .map(|id| {
                let slug = id.to_owned();
                let custom = !reported.contains(&slug) && lib.custom.contains_key(id);
                let missing = !custom && !reported.contains(&slug);
                let name = if custom {
                    lib.custom
                        .get(id)
                        .filter(|name| !name.is_empty())
                        .cloned()
                        .unwrap_or_else(|| slug.clone())
                } else {
                    self.catalog_label(p, id)
                };
                let hidden = !custom && lib.hidden.contains(id);
                let placed = if editor {
                    self.preferences
                        .models
                        .held
                        .get(&(p.name.clone(), slug.clone()))
                        .copied()
                        .unwrap_or(hidden)
                } else {
                    hidden
                };
                let favorite = self.favorite(&p.name, id);
                Entry {
                    slug,
                    name,
                    hidden,
                    favorite,
                    custom,
                    missing,
                    group: if favorite {
                        0
                    } else if placed {
                        2
                    } else {
                        1
                    },
                }
            })
            .collect::<Vec<_>>();
        let ranks: HashMap<_, _> = lib
            .order
            .iter()
            .enumerate()
            .map(|(i, id)| (id, i))
            .collect();
        let custom_ranks: HashMap<_, _> = lib
            .custom_order
            .iter()
            .enumerate()
            .map(|(i, id)| (id, i + 1))
            .collect();
        result.sort_by_key(|m| {
            let rank = ranks.get(&m.slug).copied().unwrap_or(usize::MAX);
            let custom_rank = if m.custom {
                custom_ranks.get(&m.slug).copied().unwrap_or(usize::MAX)
            } else {
                0
            };
            (m.group, rank, custom_rank)
        });
        result
    }

    fn move_model(&mut self, provider: &str, id: &str, direction: isize) {
        let Some(p) = self.state.providers.iter().find(|p| p.name == provider) else {
            return;
        };
        let mut rows = self.library_rows(p, true);
        let Some(index) = rows.iter().position(|row| row.slug == id) else {
            return;
        };
        let Some(dest) = index.checked_add_signed(direction) else {
            return;
        };
        if rows
            .get(dest)
            .is_none_or(|row| row.group != rows[index].group || row.hidden != rows[index].hidden)
        {
            return;
        }
        rows.swap(index, dest);
        let mut lib = self.library(provider);
        lib.order = rows.into_iter().map(|r| r.slug).collect();
        self.write_library(provider, &lib);
    }

    fn start_model(&mut self, provider: &str, w: &mut Window, cx: &mut Context<Self>) {
        let placeholder = match self.driver_for(provider) {
            "Codex" => "gpt-6.7-codex-ultra-preview",
            "Claude" => "claude-sonnet-5",
            "Cursor" => "claude-sonnet-4-6",
            "OpenCode" => "openai/gpt-5",
            "Pi" => "anthropic/claude-sonnet-5",
            _ => "model-slug",
        };
        let field = cx.new(|cx| InputState::new(w, cx).placeholder(placeholder));
        cx.subscribe_in(&field, w, |this, field, event: &InputEvent, w, cx| {
            let Some(add) = this
                .preferences
                .models
                .adding
                .as_mut()
                .filter(|add| &add.field == field)
            else {
                return;
            };
            match event {
                InputEvent::PressEnter { .. } => this.add_model(w, cx),
                InputEvent::Change => add.error = None,
                _ => return,
            }
            cx.notify();
        })
        .detach();
        field.update(cx, |state, cx| state.focus(w, cx));
        self.preferences.models.adding = Some(NewModel {
            provider: provider.into(),
            field,
            reveal: Cell::new(true),
            error: None,
        });
    }

    fn add_model(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = &self.preferences.models.adding else {
            return;
        };
        let provider = form.provider.clone();
        let Some(p) = self.state.providers.iter().find(|p| p.name == provider) else {
            return;
        };
        let id = form.field.read(cx).value().trim().to_string();
        let mut lib = self.library(&provider);
        let error = if id.is_empty() {
            Some("Enter a model slug.")
        } else if editor_models(p).contains(&id) {
            Some("That model is already built in.")
        } else if id.encode_utf16().count() > 256 {
            Some("Model slugs must be 256 characters or less.")
        } else if lib.custom.contains_key(&id) {
            Some("That custom model is already saved.")
        } else {
            None
        };
        if let Some(error) = error {
            let add = self.preferences.models.adding.as_mut().unwrap();
            add.error = Some(error.into());
            add.reveal.set(true);
            return;
        }
        // Keep insertion order separately from explicit reordering. Adding
        // a custom row while signed out must not freeze the built-in list.
        if lib.custom_order.is_empty() {
            lib.custom_order.extend(lib.custom.keys().cloned());
        }
        lib.custom_order.push(id.clone());
        if !lib.order.is_empty() {
            lib.order.push(id.clone());
        }
        lib.custom.insert(id.clone(), String::new());
        self.preferences.models.adding = None;
        self.preferences.inputs.remove("filter-models");
        if w.viewport_size().width < px(1024.) {
            self.preferences.models.scroll.scroll_to_bottom();
        }
        self.model_row_focus("info", &id, cx).focus(w, cx);
        self.write_library(&provider, &lib);
    }

    fn model_form(&mut self, provider: &str, id: &str, w: &mut Window, cx: &mut Context<Self>) {
        if self
            .preferences
            .models
            .form
            .as_ref()
            .is_some_and(|f| f.provider == provider && f.editing == id)
        {
            self.close_custom_editor(w, cx);
            return;
        }
        let mut library = self.library(provider);
        let value = library.custom.remove(id).unwrap_or_default();
        let options = library
            .options
            .remove(id)
            .unwrap_or_default()
            .into_iter()
            .map(|d| Draft::new(d, w, cx))
            .collect();
        let field = custom::field(value, id.to_owned(), w, cx);
        field.update(cx, |state, cx| state.focus(w, cx));
        self.preferences.models.form = Some(ModelForm {
            provider: provider.to_owned(),
            editing: id.to_owned(),
            reveal: Rc::new(Cell::new(true)),
            field,
            options,
            popup: None,
            cursor: None,
            scroll: ScrollHandle::new(),
            error: None,
        });
    }

    fn commit_model(
        &mut self,
        previous: Option<&FocusHandle>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(form) = &self.preferences.models.form else {
            return;
        };
        let provider = form.provider.clone();
        let id = form.editing.clone();
        let value = form.field.read(cx).value().trim().to_string();
        let mut lib = self.library(&provider);
        if !lib.custom.contains_key(&id) {
            return;
        }
        let definitions = match Draft::validate(&form.options, cx) {
            Ok(defs) => defs,
            Err(error) => {
                self.preferences.models.form.as_mut().unwrap().error = Some(error);
                return;
            }
        };
        if definitions.is_empty() {
            lib.options.remove(&id);
        } else {
            lib.options.insert(id.clone(), definitions);
        }
        // The focused field disappears when the editor collapses.
        let target = if w.viewport_size().width < px(1024.) {
            None
        } else if form.field.read(cx).focus_handle(cx).is_focused(w) {
            if let Some(after) = self.after_model_editor(form, w, cx) {
                Some(after)
            } else if form.options.is_empty() {
                self.add_variable_focus(cx)
            } else {
                self.launch_arguments_focus(cx)
                    .or_else(|| self.add_variable_focus(cx))
            }
        } else if let Some(previous) = previous {
            // Save collapses the editor. Resume at the preceding visible model's name.
            Some(previous.clone())
        } else if self.preferences.models.adding.is_none() {
            Some(self.add_custom_model_focus(cx))
        } else {
            None
        };
        lib.custom.insert(id.clone(), value);
        if let Some(target) = target {
            self.preferences.models.form = None;
            target.focus(w, cx);
        } else {
            self.close_custom_editor(w, cx);
        }
        self.write_library(&provider, &lib);
        if self.selection.provider == provider
            && self.selection.model == id
            && let Some(p) = self.state.providers.iter().find(|p| p.name == provider)
        {
            let choice = self.choose_model(p, &id, &self.selection);
            if choice != self.selection {
                self.apply_selection(None, choice);
            }
        }
    }

    pub(super) fn provider_models(
        &self,
        p: &Provider,
        filter: &Entity<InputState>,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let rows = self.library_rows(p, true);
        let query = if rows.len() > 8 {
            search_key(filter.read(cx).value().trim())
        } else {
            String::new()
        };
        let (mut favorites, mut hidden) = (0, 0);
        for r in &rows {
            favorites += usize::from(r.favorite);
            hidden += usize::from(r.hidden);
        }
        let plural = |n: usize| if n == 1 { "" } else { "s" };
        let mut count = format!("{} model{}", rows.len(), plural(rows.len()));
        if favorites > 0 {
            count += &format!(" · {favorites} favorite{}", plural(favorites));
        }
        if hidden > 0 {
            count += &format!(" · {hidden} hidden");
        }
        let all_hidden = rows.iter().all(|m| m.custom || m.hidden);
        let phone = self.preferences.phone;
        let field_height = px(if phone { 32. } else { 28. });
        let field_text = px(if phone { 16. } else { 14. });
        let action_text = px(if phone { 14. } else { 12. });
        let mut header = row()
            .flex_wrap()
            .justify_between()
            .mt(px(12.))
            .mb(px(8.))
            .gap(px(8.))
            .text_size(px(12.))
            .text_color(self.dim());
        if rows.len() > 8 {
            header = header.child(
                self.model_input_frame(filter.read(cx).focus_handle(cx).is_focused(window))
                    .relative()
                    .children(self.provider_focus_marker(&filter.read(cx).focus_handle(cx), false))
                    .w(px(224.))
                    .max_w_full()
                    .h(field_height)
                    .child(
                        self.editable_input(filter, cx)
                            .aria_label("Filter models")
                            .appearance(false)
                            .bordered(false)
                            .w_full()
                            .h(field_height - px(2.))
                            .text_size(field_text),
                    ),
            );
        }
        let name = p.name.clone();
        let mut summary = row().gap(px(8.)).min_w_0();
        if !editor_models(p).is_empty() {
            summary = summary.child(
                self.settings_click("bulk-models", cx, move |this, _, _| {
                    let mut lib = this.library(&name);
                    if let Some(p) = this.state.providers.iter().find(|p| p.name == name) {
                        for id in editor_models(p) {
                            if all_hidden {
                                lib.hidden.remove(id);
                            } else {
                                lib.hidden.insert(id.clone());
                            }
                        }
                    }
                    this.preferences.models.held.retain(|(n, _), _| n != &name);
                    this.write_library(&name, &lib);
                })
                .map(|s| self.provider_button(s, "bulk-models", cx))
                .px(px(8.))
                .h(px(if phone { 28. } else { 24. }))
                .text_size(action_text)
                .child(if all_hidden {
                    "Enable all"
                } else {
                    "Disable all"
                }),
            );
        }
        header = header.child(summary.child(div().child(count)));
        let form = self
            .preferences
            .models
            .form
            .as_ref()
            .filter(|f| f.provider == p.name);
        let adding = self
            .preferences
            .models
            .adding
            .as_ref()
            .filter(|f| f.provider == p.name);
        if adding.is_none() && p.driver_name() != "Antigravity" {
            let name = p.name.clone();
            header = header.child(
                self.settings_click("add-custom-model", cx, move |this, w, cx| {
                    this.start_model(&name, w, cx)
                })
                .map(|s| self.provider_button(s, "add-custom-model", cx))
                .ml_auto()
                .h(px(if phone { 28. } else { 24. }))
                .text_size(action_text)
                .gap(px(4.))
                .child(icon("plus").size(px(12.)))
                .child("Add custom model"),
            );
        }
        let mut section = col()
            .flex_none()
            .child(self.settings_title("Models").mt(px(30.)).mb(px(22.)))
            .child(small().text_color(self.dim()).child(
                "Model preferences and custom models are saved on the selected environment and shared across connected devices.",
            ))
            .child(header);
        let mut list = col().flex_none();
        let mut previous: Option<&Entry> = None;
        let lib = self.library(&p.name);
        for (i, m) in rows.iter().enumerate() {
            if !m.matches_query(&query) {
                continue;
            }
            if previous.map(|row| row.group) != Some(m.group) {
                let heading = match m.group {
                    0 => Some("Favorites"),
                    1 if favorites > 0 => Some("All"),
                    2 => Some("Hidden from picker"),
                    _ => None,
                };
                if let Some(heading) = heading {
                    list = list.child(
                        small()
                            .flex_none()
                            .pt(px(if previous.is_none() { 4. } else { 20. }))
                            .pb(px(6.))
                            .text_size(px(11.))
                            .text_color(self.dim())
                            .child(heading),
                    );
                }
            }
            let key = format!("favorite.{}.{}", p.name, m.slug);
            let star = if m.favorite {
                "Remove from favorites"
            } else {
                "Add to favorites"
            };
            let mut line = row()
                .flex_none()
                .h(px(28.))
                .rounded(px(6.))
                .hover(|r| r.bg(self.over().opacity(0.3)))
                .when(m.hidden, |r| r.opacity(0.5))
                .gap(px(8.))
                .text_size(px(12.))
                .child(
                    self.model_row_control(
                        self.settings_click(format!("model-star-{i}"), cx, move |this, _, _| {
                            if this.pref_on(&key, false) {
                                this.state.options.preferences.remove(&key);
                            } else {
                                this.state
                                    .options
                                    .preferences
                                    .insert(key.clone(), "true".into());
                            }
                            this.save_settings();
                        })
                        .size(px(20.))
                        .rounded(px(4.))
                        .aria_label(star)
                        .child(
                            icon(if m.favorite { "star-fill" } else { "star" })
                                .size(px(12.))
                                .text_color(if m.favorite {
                                    rgb(0xf3bd48)
                                } else {
                                    self.dim()
                                }),
                        ),
                        "star",
                        m,
                        star,
                        window,
                        cx,
                    ),
                );
            let mut capabilities = Vec::new();
            let custom_opts = if m.custom {
                lib.options.get(&m.slug).filter(|opts| !opts.is_empty())
            } else {
                None
            };
            if let Some(opts) = custom_opts {
                let fast = opts.iter().any(|d| {
                    d.id == "fastMode"
                        || (!d.toggle
                            && d.id == "serviceTier"
                            && d.choices
                                .iter()
                                .any(|c| c.id == "fast" || c.label == "Fast"))
                });
                if fast {
                    capabilities.push("Fast mode");
                }
                if opts.iter().any(|d| d.id == "thinking") {
                    capabilities.push("Thinking");
                }
                if opts.iter().any(|d| {
                    !d.toggle
                        && matches!(
                            d.id.as_str(),
                            "reasoningEffort" | "effort" | "reasoning" | "variant"
                        )
                }) {
                    capabilities.push("Reasoning");
                }
            } else {
                let source = self.model_option_source(p, &m.slug);
                let fast = p.controls.get(source).is_some_and(|c| c.fast)
                    || (!m.custom
                        && p.driver_name() == "Claude"
                        && p.selection_for(&m.slug, &Selection::default())
                            .supports_fast(p.driver_name()));
                if fast {
                    capabilities.push("Fast mode");
                }
                let has_efforts = !m.missing && !p.efforts_for(source).is_empty();
                let thinking = (p.driver_name() == "Pi" && has_efforts)
                    || (!m.custom
                        && !m.missing
                        && p.driver_name() == "Claude"
                        && m.slug.contains("haiku")
                        && !has_efforts);
                if thinking {
                    capabilities.push("Thinking");
                }
                if has_efforts && p.driver_name() != "Pi" {
                    capabilities.push("Reasoning");
                }
            }
            line = line
                .child(
                    row()
                        .flex_1()
                        .min_w_0()
                        .gap(px(8.))
                        .pl(px(4.))
                        .child(
                            self.model_row_control(
                                row()
                                    .id(("model-info", i))
                                    .min_w_0()
                                    .gap(px(8.))
                                    .text_color(self.fg().opacity(0.9))
                                    .child(
                                        div()
                                            .flex_none()
                                            .max_w_full()
                                            .truncate()
                                            .child(m.name.clone()),
                                    )
                                    .when(m.slug != m.name, |d| {
                                        d.child(
                                            div()
                                                .truncate()
                                                .font_family(self.code_font().to_owned())
                                                .text_size(px(11.))
                                                .text_color(self.dim().opacity(0.7))
                                                .child(m.slug.clone()),
                                        )
                                    }),
                                "info",
                                m,
                                m.name.clone(),
                                window,
                                cx,
                            ),
                        )
                        .when(m.custom, |d| {
                            d.child(
                                div()
                                    .flex_none()
                                    .text_size(px(11.))
                                    .text_color(self.dim().opacity(0.7))
                                    .child("custom"),
                            )
                        }),
                )
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(self.dim().opacity(0.7))
                        .when(!self.preferences.phone, |d| {
                            d.child(capabilities.join(" · "))
                        }),
                );
            let mut actions = row()
                .w(px(88.))
                .flex_none()
                .justify_end()
                .gap(px(2.))
                .text_color(self.dim());
            for (direction, arrow, label) in [
                (-1isize, "arrow-up", "Move up"),
                (1, "arrow-down", "Move down"),
            ] {
                if !query.is_empty() || m.hidden {
                    break;
                }
                if i.checked_add_signed(direction)
                    .and_then(|j| rows.get(j))
                    .is_some_and(|r| r.group == m.group && r.hidden == m.hidden)
                {
                    let name = p.name.clone();
                    let id = m.slug.clone();
                    actions = actions.child(
                        self.model_row_control(
                            self.settings_click(
                                format!("move-{direction}-{i}"),
                                cx,
                                move |this, _, _| this.move_model(&name, &id, direction),
                            )
                            .size(px(20.))
                            .aria_label(label)
                            .child(icon(arrow).size(px(12.))),
                            arrow,
                            m,
                            label,
                            window,
                            cx,
                        ),
                    );
                } else {
                    actions = actions.child(
                        row()
                            .size(px(20.))
                            .justify_center()
                            .opacity(0.64)
                            .child(icon(arrow).size(px(12.)).text_color(self.dim())),
                    );
                }
            }
            let name = p.name.clone();
            let id = m.slug.clone();
            if m.custom {
                let n = name.clone();
                let slug = id.clone();
                let neighbor = rows[..i]
                    .iter()
                    .rev()
                    .chain(&rows[i + 1..])
                    .find(|r| r.matches_query(&query))
                    .map(|r| self.model_row_focus("star", &r.slug, cx))
                    .unwrap_or_else(|| self.add_custom_model_focus(cx));
                actions = actions
                    .child(
                        self.model_row_control(
                            self.settings_click(
                                format!("edit-custom-{i}"),
                                cx,
                                move |this, w, cx| this.model_form(&n, &slug, w, cx),
                            )
                            .size(px(20.))
                            .aria_label(format!("Edit {}", m.slug))
                            .child(icon("pencil").size(px(12.))),
                            "edit",
                            m,
                            "Edit name and options",
                            window,
                            cx,
                        ),
                    )
                    .child(
                        self.model_row_control(
                            self.settings_click(
                                format!("delete-custom-{i}"),
                                cx,
                                move |this, w, cx| {
                                    let mut lib = this.library(&name);
                                    lib.custom.remove(&id);
                                    lib.custom_order.retain(|s| s != &id);
                                    lib.options.remove(&id);
                                    lib.order.retain(|s| s != &id);
                                    this.state
                                        .options
                                        .preferences
                                        .remove(&format!("favorite.{name}.{id}"));
                                    if this
                                        .preferences
                                        .models
                                        .form
                                        .as_ref()
                                        .is_some_and(|f| f.editing == id)
                                    {
                                        this.preferences.models.form = None;
                                    }
                                    this.write_library(&name, &lib);
                                    neighbor.focus(w, cx);
                                },
                            )
                            .size(px(20.))
                            .aria_label(format!("Remove {}", m.slug))
                            .child(icon("x").size(px(12.))),
                            "remove",
                            m,
                            "Remove custom model",
                            window,
                            cx,
                        ),
                    );
            }
            let showing = !m.hidden;
            let n = p.name.clone();
            let slug = m.slug.clone();
            let hint = if m.custom {
                "Custom models are always shown in the picker"
            } else if showing {
                "Shown in picker"
            } else {
                "Hidden from picker"
            };
            let toggle = self
                .toggle_track_size(showing, false)
                .when(!phone, |s| s.w(px(26.)).h(px(16.)).p(px(1.)));
            line = line.child(actions);
            if m.custom {
                line = line.child(
                    row()
                        .opacity(0.64)
                        .id(("always-shown", i))
                        .tooltip(move |w, cx| Tooltip::new(hint).build(w, cx))
                        .child(toggle),
                );
            } else {
                line = line.child(
                    self.settings_click(format!("visibility-{i}"), cx, move |this, _, _| {
                        let mut lib = this.library(&n);
                        this.preferences
                            .models
                            .held
                            .entry((n.clone(), slug.clone()))
                            .or_insert(!showing);
                        if showing {
                            lib.hidden.insert(slug.clone());
                        } else {
                            lib.hidden.remove(&slug);
                        }
                        this.write_library(&n, &lib);
                    })
                    .aria_label(hint)
                    .child(toggle)
                    .map(|button| {
                        self.model_row_control(button, "visibility", m, hint, window, cx)
                    }),
                );
            }
            list = list.child(line);
            if let Some(form) = form.filter(|form| form.editing == m.slug) {
                list = list.child(self.custom_editor(p, form, previous, window, cx));
            }
            previous = Some(m);
        }
        if previous.is_none() {
            list = list.child(small().py(px(8.)).text_color(self.dim()).child(
                if query.is_empty() {
                    "No models reported for this provider yet."
                } else {
                    "No models match."
                },
            ));
        }
        section = if window.viewport_size().width < px(1024.) {
            let scroll = &self.preferences.models.scroll;
            section.child(
                col()
                    .relative()
                    .flex_none()
                    .mx(px(-8.))
                    .child(
                        col()
                            .id("provider-models")
                            .max_h(px(256.))
                            .overflow_y_scroll()
                            .track_scroll(scroll)
                            .px(px(8.))
                            .when(scroll.max_offset().y > px(0.), |s| s.pr(px(14.)))
                            .child(providers::scroll_provider_pane(list, scroll)),
                    )
                    .child(navigation::settings_scrollbar(scroll)),
            )
        } else {
            section.child(list)
        };
        if let Some(form) = adding {
            let reveal_error = form.error.is_some() && form.reveal.get();
            section = section.child(
                row()
                    .when(self.preferences.phone, |r| r.flex_col().items_start())
                    .gap(px(8.))
                    .mt(px(12.))
                    .child(
                        self.model_input_frame(
                            form.field.read(cx).focus_handle(cx).is_focused(window),
                        )
                        .relative()
                        .when_else(
                            !reveal_error && form.reveal.replace(false),
                            |s| s.child(self.provider_scroll_marker(false, true)),
                            |s| {
                                s.children(self.provider_focus_marker(
                                    &form.field.read(cx).focus_handle(cx),
                                    false,
                                ))
                            },
                        )
                        .when(self.preferences.phone, |r| r.w_full().flex_none())
                        .when(!self.preferences.phone, |r| r.flex_1())
                        .h(field_height)
                        .child(
                            self.editable_input(&form.field, cx)
                                .appearance(false)
                                .bordered(false)
                                .w_full()
                                .h(field_height - px(2.))
                                .text_size(field_text),
                        ),
                    )
                    .child(
                        row()
                            .gap(px(8.))
                            .child(
                                self.settings_button("save-custom", cx, Self::add_model)
                                    .h(field_height)
                                    .text_size(field_text)
                                    .child("Add"),
                            )
                            .child(
                                self.settings_click("cancel-custom", cx, |this, w, cx| {
                                    this.preferences.models.adding = None;
                                    this.focus.focus(w, cx)
                                })
                                .px(px(10.))
                                .h(field_height)
                                .text_size(field_text)
                                .child("Cancel"),
                            ),
                    ),
            );
            if let Some(e) = &form.error {
                section = section.child(
                    small()
                        .relative()
                        .mt(px(8.))
                        .text_color(rgb(0xf87171))
                        .when(form.reveal.replace(false), |s| {
                            s.child(self.provider_scroll_marker(false, true))
                        })
                        .child(e.clone()),
                );
            }
        }
        section.pb(px(5.))
    }
}
