use super::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

pub(super) mod collections;
mod colors;
mod community;
mod editor;
mod files;
mod guided;
mod hints;
mod registry;
mod vsix;
use guided::derived;
mod import;
mod picker;
mod swatches;
use colors::*;
use editor::Draft;
use import::Import;

pub(super) const LIBRARY: &str = "theme-library";
type Colors = BTreeMap<String, u32>;
type Marker = (&'static str, Bounds<Pixels>);

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Saved {
    pub(super) id: String,
    pub(super) name: String,
    palettes: [Option<Colors>; 2],
    managed: bool,
    css: String,
    syntax: Option<Value>,
    #[serde(default)]
    pub(super) collection: Option<(String, String)>,
    #[serde(skip)]
    pub(super) orbs: [std::cell::OnceCell<std::sync::Arc<Image>>; 2],
}

impl Saved {
    fn in_collection(&self, key: &str) -> bool {
        self.collection.as_ref().is_some_and(|(id, _)| id == key)
    }
    pub(super) fn colors(&self, light: bool) -> Option<&Colors> {
        self.palettes[usize::from(!light)].as_ref()
    }
    pub(super) fn single(&self) -> Option<bool> {
        match self.palettes {
            [Some(_), None] => Some(true),
            [None, Some(_)] => Some(false),
            _ => None,
        }
    }
    fn export(&self) -> String {
        let light = self.palettes[0].is_some();
        let mode = if light { "light" } else { "dark" };
        let hexes = |colors: &Colors| -> BTreeMap<_, _> {
            colors
                .iter()
                .map(|(k, v)| (k.clone(), format!("#{v:06x}")))
                .collect()
        };
        let mut root = json!({"version":1,"id":self.id,"name":self.name,"appearance":mode,
                    "colors":self.colors(light).map(hexes)});
        if light && let Some(colors) = self.colors(false) {
            root["variants"] = json!({"dark":hexes(colors)});
        }
        if self.managed {
            root["managed"] = true.into();
        }
        if !self.css.trim().is_empty() {
            root["css"] = self.css.clone().into();
        }
        if let Some(syntax) = &self.syntax {
            root["syntax"] = syntax.clone();
        }
        serde_json::to_string_pretty(&root).unwrap_or_default()
    }
}

#[derive(Default)]
pub(super) struct ThemeState {
    markers: Rc<RefCell<Vec<Marker>>>,
    cache: RefCell<(String, Rc<Vec<Saved>>)>,
    draft: Option<Draft>,
    import: Option<Import>,
    remove: Option<String>,
    removing: HashSet<String>,
    pub(super) variant: HashMap<String, String>,
    notice: Option<(String, String, std::time::Instant)>,
    trigger: Option<FocusHandle>,
    pub(super) grid_focus: Option<FocusHandle>,
    pub(super) grid_focus_hint: bool,
    hint: Option<(SharedString, std::time::Instant)>,
}

impl ThemeState {
    pub(super) fn leave_settings(&mut self) {
        self.markers.borrow_mut().clear();
        self.hint = None;
        self.grid_focus = None;
        self.grid_focus_hint = false;
        self.import = None;
        self.remove = None;
        self.notice = None;
        self.trigger = None;
    }
    pub(super) fn modal(&self) -> bool {
        self.import.is_some() || self.remove.is_some()
    }
    pub(in crate::ui) fn draft_fingerprint(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        if let Some(draft) = &self.draft {
            true.hash(&mut h);
            draft.mode.hash(&mut h);
            draft.inspecting.hash(&mut h);
            draft.selected.hash(&mut h);
            for (k, v) in &draft.palettes[draft.mode] {
                k.hash(&mut h);
                v.hash(&mut h);
            }
        } else {
            false.hash(&mut h);
        }
        h.finish()
    }
}

impl Workspace {
    pub(super) fn saved_themes(&self) -> Rc<Vec<Saved>> {
        let raw = self.preference(LIBRARY, "");
        let mut cache = self.preferences.themes.cache.borrow_mut();
        if cache.0 != raw {
            *cache = (
                raw.to_owned(),
                Rc::new(serde_json::from_str(raw).unwrap_or_default()),
            );
        }
        cache.1.clone()
    }

    fn theme_role(role: &str) -> &str {
        match role {
            "bg" => "canvas",
            "fg" => "text",
            "edge" => "border",
            "dim" => "mutedForeground",
            "over" => "accentSurface",
            "sidebar-selected" => "sidebarRowSelected",
            "outline-fill" => "sidebarControlSurface",
            role => role,
        }
    }
    // Keep scheme thumbnails on the saved palettes during a live preview.
    pub(super) fn preview_color(&self, role: &str) -> Option<Rgba> {
        let d = self.preferences.themes.draft.as_ref()?;
        d.palettes[d.mode]
            .get(Self::theme_role(role))
            .copied()
            .map(rgb)
    }

    pub(super) fn preview_light(&self) -> bool {
        self.preferences
            .themes
            .draft
            .as_ref()
            .map_or(self.state.options.light, |d| d.mode == 0)
    }

    // Code and terminal samples use roles beyond the shell's reduced palette.
    // The default desktop takes its black canvas from the shell.
    pub(super) fn font_preview_color(&self, role: &str, fallback: Rgba) -> Rgba {
        let light = self.preview_light();
        let name = self.theme_for_mode(light);
        let built_in = THEMES
            .iter()
            .position(|theme| *theme == name)
            .filter(|&index| index != 0)
            .and_then(|index| {
                let (_, colors) = swatches::COLORS.iter().find(|(key, _)| *key == role)?;
                Some(rgb(colors[2 * index + usize::from(!light)]))
            });
        self.scheme_color(role, built_in.unwrap_or(fallback))
    }

    pub(super) fn theme_color(&self, light: bool, role: &str) -> Option<Rgba> {
        let role = Self::theme_role(role);
        let id = self.theme_for_mode(light).strip_prefix("user:")?;
        let saved = self.saved_themes();
        let theme = saved.iter().find(|t| t.id == id)?;
        theme.colors(light)?.get(role).copied().map(rgb)
    }

    fn write_theme_library(&mut self, items: &[Saved]) {
        let prefs = &mut self.state.options.preferences;
        if items.is_empty() {
            prefs.remove(LIBRARY);
        } else if let Ok(raw) = serde_json::to_string(items) {
            prefs.insert(LIBRARY.into(), raw);
        }
    }
    fn save_theme(&mut self, theme: Saved, activate: bool, retire: Option<&str>) {
        let mut items = self.saved_themes();
        let all = Rc::make_mut(&mut items);
        if let Some(old) = retire {
            all.retain(|t| t.id != old);
            let old = format!("user:{old}");
            for key in ["theme-name", "theme-dark", "theme-light"] {
                if let Some(v) = self.state.options.preferences.get_mut(key)
                    && v == &old
                {
                    *v = format!("user:{}", theme.id);
                }
            }
        }
        if let Some(prev) = all.iter_mut().find(|t| t.id == theme.id) {
            *prev = theme.clone();
        } else {
            all.push(theme.clone());
        }
        self.write_theme_library(all);
        if activate {
            self.use_saved(&theme);
        } else {
            self.save_device_theme();
        }
    }

    pub(super) fn use_saved(&mut self, theme: &Saved) {
        let id = format!("user:{}", theme.id);
        if let Some(light) = theme.single() {
            self.apply_theme_mode(&id, light);
        } else {
            self.apply_theme(&id);
        }
    }

    fn theme_restore_focus(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(f) = self.preferences.themes.trigger.take() {
            f.focus(w, cx);
        } else {
            self.focus.focus(w, cx);
        }
        cx.notify();
    }

    pub(in crate::ui) fn theme_editor_open(&self) -> bool {
        self.preferences.themes.draft.is_some()
    }

    pub(in crate::ui) fn dismiss_theme_layer(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let state = &mut self.preferences.themes;
        if state.remove.take().is_none() && state.import.take().is_none() {
            state.draft = None;
            Theme::change(
                if self.state.options.light {
                    ThemeMode::Light
                } else {
                    ThemeMode::Dark
                },
                Some(w),
                cx,
            );
        }
        self.theme_restore_focus(w, cx);
    }

    fn remove_saved(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let ids = std::mem::take(&mut self.preferences.themes.removing);
        let mut list = self.saved_themes();
        Rc::make_mut(&mut list).retain(|t| !ids.contains(&t.id));
        self.write_theme_library(&list);
        for key in ["theme-light", "theme-dark", "theme-name"] {
            if let Some(selected) = self.state.options.preferences.get_mut(key)
                && selected
                    .strip_prefix("user:")
                    .is_some_and(|id| ids.contains(id))
            {
                *selected = "G3 Code".into();
            }
        }
        self.save_device_theme();
        self.dismiss_theme_layer(w, cx);
    }

    pub(in crate::ui) fn theme_key(
        &mut self,
        stroke: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let key = stroke.key.as_str();
        if !self.preferences.themes.modal() && self.preferences.themes.draft.is_none() {
            return false;
        }
        if self.preferences.themes.draft.is_some()
            && self.preferences.themes.import.is_none()
            && self.preferences.themes.remove.is_none()
            && self.bound_command(&shortcuts::chord(stroke), window, cx) == Some("theme.editor")
        {
            self.dismiss_theme_layer(window, cx);
            return true;
        }
        let s = &mut self.preferences.themes;
        if let Some(form) = &s.import
            && form.key(key, window, cx)
        {
            return true;
        }
        if key == "escape" {
            if let Some(form) = &mut s.import {
                if form.community.cancel() {
                    cx.notify();
                    return true;
                }
                if form.search.read(cx).focus_handle(cx).is_focused(window)
                    && !form.search.read(cx).value().is_empty()
                {
                    form.search.update(cx, |i, cx| i.set_value("", window, cx));
                    self.community_search(false, cx);
                    cx.notify();
                    return true;
                }
            }
            if let Some(d) = s.draft.as_mut()
                && s.import.is_none()
                && s.remove.is_none()
            {
                if d.inspecting {
                    d.inspecting = false;
                    d.selected = None;
                    cx.notify();
                    return true;
                }
                if d.picker.is_some() {
                    self.close_theme_picker(true, window, cx);
                    return true;
                }
                if d.filter.read(cx).focus_handle(cx).is_focused(window)
                    && !d.filter.read(cx).value().is_empty()
                {
                    d.filter.update(cx, |i, cx| i.set_value("", window, cx));
                    cx.notify();
                    return true;
                }
                if d.from_inspector && self.settings.is_some() {
                    d.from_inspector = false;
                    self.dismiss_settings(window, cx);
                    cx.notify();
                    return true;
                }
            }
            self.dismiss_theme_layer(window, cx);
            return true;
        }
        false
    }

    pub(super) fn theme_layers(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut layers = vec![];
        if self.preferences.themes.draft.is_some() {
            layers.extend(self.editor_layers(window, cx));
        }
        if let Some(id) = self.preferences.themes.remove.clone()
            && let Some(item) = self.saved_themes().iter().find(|t| t.id == id)
        {
            if let Some((collection, _)) = &item.collection {
                let library = self.saved_themes();
                let items = library
                    .iter()
                    .filter(|t| t.in_collection(collection))
                    .collect::<Vec<_>>();
                if items.len() > 1 {
                    layers.push(self.collection_removal(item, &items, window, cx));
                    return layers;
                }
            }
            let cancel = self
                .settings_button("theme-remove-cancel", cx, Self::dismiss_theme_layer)
                .tab_index(0)
                .h(px(32.))
                .px(px(12.))
                .child("Cancel");
            let remove = self
                .settings_control("theme-remove-confirm", cx, move |s, w, cx| {
                    s.remove_saved(w, cx)
                })
                .tab_index(0)
                .h(px(32.))
                .px(px(12.))
                .bg(rgb(0xb0124e))
                .text_color(rgb(0xffffff))
                .hover(|s| s.bg(rgb(0xc71d5c)))
                .child("Remove theme");
            let panel =
                col()
                    .w(px(
                        (unscale_px(window.viewport_size().width) - 32.).clamp(240., 512.)
                    ))
                    .rounded(px(16.))
                    .overflow_hidden()
                    .border_1()
                    .border_color(self.edge())
                    .bg(self.bg())
                    .shadow_lg()
                    .child(
                        col()
                            .p(px(24.))
                            .gap(px(8.))
                            .child(
                                div()
                                    .text_size(px(20.))
                                    .line_height(px(28.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(format!("Remove “{}”?", item.name)),
                            )
                            .child(div().text_color(self.dim()).child(
                                "You can bring it back anytime by importing its JSON file.",
                            )),
                    )
                    .child(
                        row()
                            .p(px(16.))
                            .pr(px(24.))
                            .gap(px(8.))
                            .justify_end()
                            .bg(self.surface())
                            .child(cancel)
                            .child(remove),
                    );
            layers.push(self.theme_modal(panel, cx));
        } else if self.preferences.themes.import.is_some() {
            layers.push(self.theme_import_dialog(window, cx));
            if let Some(form) = &self.preferences.themes.import {
                layers.extend(self.community_update(form, cx));
            }
        }
        if let Some((title, detail, start)) = &self.preferences.themes.notice
            && start.elapsed().as_secs() < 5
        {
            layers.push(
                col()
                    .id("theme-notice")
                    .absolute()
                    .top(px(84.))
                    .right(px(32.))
                    .w(px(
                        (unscale_px(window.viewport_size().width) - 64.).clamp(220., 360.)
                    ))
                    .p(px(12.))
                    .gap(px(3.))
                    .border_1()
                    .border_color(self.edge())
                    .rounded(px(10.))
                    .shadow_md()
                    .bg(self.surface())
                    .occlude()
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(
                        row()
                            .gap(px(8.))
                            .child(icon("circle-check").size(px(16.)).text_color(rgb(0x10b981)))
                            .child(div().font_weight(weight()).child(title.clone()))
                            .child(spacer())
                            .child(
                                self.settings_click("dismiss-theme-notice", cx, |s, _, _| {
                                    s.preferences.themes.notice = None
                                })
                                .size(px(16.))
                                .child(icon("x").size(px(12.))),
                            ),
                    )
                    .child(div().text_color(self.dim()).child(detail.clone()))
                    .into_any_element(),
            );
        }
        layers
    }

    fn theme_modal(&self, panel: Div, cx: &Context<Self>) -> AnyElement {
        row()
            .id("theme-modal")
            .absolute()
            .inset_0()
            .justify_center()
            .bg(rgba(0x00000085))
            .occlude()
            .on_click(cx.listener(|s, _, w, cx| {
                cx.stop_propagation();
                s.dismiss_theme_layer(w, cx);
            }))
            .child(
                panel
                    .id("theme-dialog")
                    .when_some(self.preferences.themes.import.as_ref(), |s, form| {
                        form.focus.group(s)
                    })
                    .occlude()
                    .on_click(|_, _, cx| cx.stop_propagation()),
            )
            .into_any_element()
    }

    fn theme_input(&self, field: &Entity<InputState>, w: &Window, cx: &Context<Self>) -> Div {
        let focus = field.read(cx).focus_handle(cx).is_focused(w);
        row()
            .h(px(28.))
            .flex_1()
            .min_w_0()
            .rounded(px(8.))
            .border_1()
            .border_color(if focus {
                self.settings_accent()
            } else {
                self.edge()
            })
            .bg(self.surface())
            .px(px(8.))
            .child(
                self.editable_input(field, cx)
                    .appearance(false)
                    .bordered(false)
                    .flex_1()
                    .px_0()
                    .text_size(px(14.)),
            )
    }
}

impl Workspace {
    pub(super) fn theme_marker(&self, role: &'static str) -> Option<AnyElement> {
        self.preferences.themes.draft.as_ref()?;
        let markers = self.preferences.themes.markers.clone();
        Some(
            canvas(
                move |b, _, _| {
                    let mut v = markers.borrow_mut();
                    if role == "screen" {
                        v.clear();
                        v.push(("canvas", b));
                    } else {
                        v.push((role, b));
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0()
            .into_any_element(),
        )
    }
    pub(in crate::ui) fn floating_theme_editor(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let notice = self
            .preferences
            .themes
            .notice
            .as_ref()
            .is_some_and(|(_, _, start)| start.elapsed().as_secs() < 5);
        if self.preferences.themes.draft.is_none() && !notice {
            return vec![];
        }
        let mut layers: Vec<_> = self.theme_marker("screen").into_iter().collect();
        layers.extend(self.theme_layers(w, cx));
        layers
    }

    pub(super) fn confirm_remove_theme(
        &mut self,
        id: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.hint = None;
        self.preferences.themes.trigger = w.focused(cx);
        self.preferences.themes.notice = None;
        self.preferences.themes.removing.clear();
        let themes = self.saved_themes();
        if !themes
            .iter()
            .find(|t| t.id == id)
            .and_then(|t| t.collection.as_ref())
            .is_some_and(|(key, _)| themes.iter().filter(|t| t.in_collection(key)).count() > 1)
        {
            self.preferences.themes.removing.insert(id.into());
        }
        self.preferences.themes.remove = Some(id.into());
        self.focus.focus(w, cx);
    }
}
