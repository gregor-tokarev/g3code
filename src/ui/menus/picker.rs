use super::*;
use kit::component::tooltip::Tooltip;

mod catalog;
pub(in crate::ui) use catalog::model_rank;
mod custom;
mod navigation;

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum PickerFocus {
    #[default]
    Models,
    SettingButton,
    ProviderRail(usize),
    Favorite(usize),
    RemovedFavorite,
    EmptyModels,
    Setup(usize),
    Effort(usize),
    Access,
    AccessChoice,
    OptionRow(usize),
    OptionChoice(usize, usize),
    Speed(Tier),
    Ultracode,
    Permissions,
    Mode(usize),
}

struct ProviderHint {
    bounds: Bounds<Pixels>,
    label: SharedString,
    compact_width: Option<Pixels>,
}

impl ProviderHint {
    fn popup(&self, viewport: Pixels, local: bool, cx: &App) -> Anchored {
        let mut popup = anchored();
        let mut target = self.bounds;
        if local {
            popup = popup.position_mode(AnchoredPositionMode::Local);
            target.origin = Point::default();
        }
        let gap = px(8.);
        let margin = px(5.);
        let room = self.bounds.left().max(viewport - self.bounds.right());
        // A long setup message may fit on neither side of the provider.
        let popup = if self
            .compact_width
            .is_some_and(|width| width + gap + margin > room)
        {
            popup
                .anchor(Anchor::TopCenter)
                .attach(target, Anchor::BottomCenter)
                .offset(point(px(0.), gap))
        } else {
            // Clear the compact title bar as far as possible while keeping
            // the top of the hint attached to the provider button.
            let shift = if self.compact_width.is_some() {
                let half = px(13.);
                (px(52.) + margin + half - self.bounds.center().y)
                    .clamp(px(0.), self.bounds.size.height / 2. + half)
            } else {
                px(0.)
            };
            popup
                .anchor(Anchor::RightCenter)
                .attach(target, Anchor::LeftCenter)
                .offset(point(-gap, shift))
        };
        popup.snap_to_window_with_margin(margin).child(
            chat::hint_card(self.label.clone(), cx)
                .whitespace_normal()
                .line_height(px(16.5))
                .shadow_sm(),
        )
    }
}

impl Render for ProviderHint {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.popup(window.viewport_size().width, false, cx)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tier {
    Standard,
    Fast,
    Ultrafast,
}

impl Tier {
    fn available(controls: &ModelControls) -> impl Iterator<Item = Self> {
        [Self::Standard, Self::Fast, Self::Ultrafast]
            .into_iter()
            .filter(move |tier| match tier {
                Self::Standard => controls.fast || controls.ultrafast,
                Self::Fast => controls.fast,
                Self::Ultrafast => controls.ultrafast,
            })
    }

    fn label(self) -> &'static str {
        match self {
            Self::Standard => "Standard",
            Self::Fast => "Fast",
            Self::Ultrafast => "Ultrafast",
        }
    }

    fn apply(self, selection: &Selection) -> Selection {
        Selection {
            fast: self == Self::Fast,
            ultrafast: self == Self::Ultrafast,
            ..selection.clone()
        }
    }

    fn selected(selection: &Selection) -> Self {
        if selection.ultrafast {
            Self::Ultrafast
        } else if selection.fast {
            Self::Fast
        } else {
            Self::Standard
        }
    }
}

#[derive(Clone, Copy)]
struct SettingsLayout {
    trigger: Bounds<Pixels>,
    viewport: Size<Pixels>,
    height: f32,
    catalog_height: f32,
    above: bool,
}

#[derive(Default)]
pub(in crate::ui) struct ModelPickerState {
    pub(in crate::ui) resting: bool,
    pub(in crate::ui) setting: Option<settings::ModelMenu>,
    pub(in crate::ui) side: Option<Id>,
    filter: String,
    expanded_legacy: HashSet<String>,
    focus: PickerFocus,
    keyboard: bool,
    pub(in crate::ui) outlined_trigger: bool,
    revisited_catalog: bool,
    hovered_row: Option<usize>,
    hovered_star: Option<usize>,
    pointer_left_row: bool,
    rail_hint_dismissed: bool,
    preview: Option<usize>,
    option_scroll: ScrollHandle,
    effort_scroll: ScrollHandle,
    rail_scroll: ScrollHandle,
    setup_scroll: ScrollHandle,
    popup_scroll: ScrollHandle,
    settings_layout: std::cell::Cell<Option<SettingsLayout>>,
}

impl ModelPickerState {
    pub(in crate::ui) fn is_side(&self) -> bool {
        self.side.is_some()
    }

    pub(in crate::ui) fn search_focused(&mut self) {
        self.focus = PickerFocus::Models;
        self.preview = None;
    }

    pub(in crate::ui) fn reveal_search_caret(&self) {
        // Leave the padding above the caret clipped when the popup has
        // scrolled. Typing shouldn't move a search field already in view.
        let mut offset = self.popup_scroll.offset();
        if offset.y < px(-13.) {
            offset.y = px(-13.);
            self.popup_scroll.set_offset(offset);
        }
    }
}

pub(in crate::ui) const MODES: [(Permission, &str, &str); 4] = [
    (
        Permission::Supervised,
        "lock",
        "Ask before commands and file changes.",
    ),
    (
        Permission::AcceptEdits,
        "pen-line",
        "Auto-approve edits, ask before other actions.",
    ),
    (
        Permission::Auto,
        "sparkles",
        "Supported providers approve routine actions; others still ask.",
    ),
    (
        Permission::FullAccess,
        "lock-open",
        "Allow commands and edits without prompts.",
    ),
];

fn picker_icon(provider: &str, rail: bool, color: Option<Rgba>) -> AnyElement {
    let size = px(if rail { 20. } else { 16. });
    if provider == "Antigravity" {
        return antigravity_icon().size(size).into_any_element();
    }
    provider_icon(provider)
        .size(size)
        .when_some(color.filter(|_| provider == "Codex"), |s, color| {
            s.text_color(color)
        })
        .into_any_element()
}

fn horizontal(bounds: Bounds<Pixels>, width: f32, viewport: f32) -> f32 {
    // The end-aligned popover leaves a five-pixel gutter at the screen edge.
    (unscale_px(bounds.right()) - width).clamp(5., (viewport - width - 5.).max(5.))
}
fn vertical(bounds: Bounds<Pixels>, height: f32, viewport: f32) -> f32 {
    let min_top = 44f32.min((viewport - height - 8.).max(8.));
    let above = unscale_px(bounds.top()) - height - 4.;
    let below = unscale_px(bounds.bottom()) + 4.;
    if above >= min_top {
        above
    } else if below + height <= viewport - 8. {
        below
    } else {
        min_top
    }
}

impl Workspace {
    // A wheel event may have changed the offset since GPUI hit-tested
    // the rows. Only activate the control under both ends of the click.
    fn picker_row_clicked(&self, index: usize, event: &ClickEvent) -> bool {
        let ClickEvent::Mouse(click) = event else {
            return true;
        };
        self.menu_scroll
            .bounds_for_item(index)
            .is_some_and(|mut row| {
                row.origin += self.menu_scroll.offset();
                row.contains(&click.down.position) && row.contains(&click.up.position)
            })
    }

    fn setup_providers<'a>(
        &self,
        providers: &[&'a Provider],
        searching: bool,
        empty: bool,
    ) -> Vec<&'a Provider> {
        if searching
            || self
                .model_picker
                .setting
                .as_ref()
                .is_some_and(|s| !s.allows_setup())
        {
            return Vec::new();
        }
        providers
            .iter()
            .copied()
            .filter(|p| {
                Self::setup_needed(p)
                    && (p.name == self.model_picker.filter
                        || (self.model_picker.filter == "*" && empty))
            })
            .collect()
    }

    fn open_picker_setup(&mut self, name: String, w: &mut Window, cx: &mut Context<Self>) {
        self.model_picker.setting = None;
        self.preferences.select_setup_provider(name);
        self.act(Act::Settings("Providers"), w, cx);
        cx.notify();
    }

    pub(in crate::ui) fn model_controls(&self, selection: &Selection) -> ModelControls {
        if self.unavailable_model(selection) {
            return ModelControls::default();
        }
        let options = self.custom_options(selection);
        if !options.is_empty() {
            let driver = self.driver_for(&selection.provider);
            let mut controls = ModelControls::default();
            for d in options.iter().filter(|d| d.speed(driver)) {
                controls.fast = d
                    .choices
                    .iter()
                    .any(|c| matches!(c.id.as_str(), "fast" | "priority"));
                controls.ultrafast = d.choices.iter().any(|c| c.id == "ultrafast");
            }
            return controls;
        }
        self.state
            .providers
            .iter()
            .find(|p| p.name == selection.provider)
            .and_then(|p| {
                let source = self.model_option_source(p, &selection.model);
                let mut controls = p.controls.get(source)?.clone();
                // Codex never offers an access program on a custom model.
                controls.standard_access &= source == selection.model;
                Some(controls)
            })
            .unwrap_or_else(|| ModelControls {
                fast: selection.supports_fast(self.driver_for(&selection.provider)),
                ..Default::default()
            })
    }

    pub(in crate::ui) fn picker_selection(&self) -> &Selection {
        if self.menu == Some(Menu::Models)
            && let Some(menu) = &self.model_picker.setting
        {
            return &menu.current;
        }
        self.model_picker
            .side
            .and_then(|id| self.side_selection(id))
            .unwrap_or_else(|| self.composer_selection())
    }

    fn draft_model_picker(&self) -> bool {
        self.menu == Some(Menu::Models)
            && self.model_picker.setting.is_none()
            && self.model_picker.side.is_none()
            && self
                .current()
                .is_some_and(|t| t.unsent && !t.side_chat && self.queue.editing(t.id).is_none())
    }

    pub(in crate::ui) fn permission_mode(permission: &Permission) -> (&'static str, &'static str) {
        MODES
            .iter()
            .find(|(p, _, _)| p == permission)
            .map_or((MODES[0].1, MODES[0].2), |(_, icon, description)| {
                (*icon, *description)
            })
    }

    pub(in crate::ui) fn permission_tooltip(&self, permission: &Permission) -> String {
        let (_, description) = Self::permission_mode(permission);
        let text = format!("Permissions: {}. {}", permission.label(), description);
        let key = self.binding("composer.permissions");
        if key.is_empty() {
            text
        } else {
            format!("{text} · {}", shortcuts::label(key))
        }
    }

    fn permission_index(&self) -> usize {
        MODES
            .iter()
            .position(|m| m.0 == self.picker_selection().permission)
            .unwrap_or(0)
    }

    fn picker_color(&self) -> Rgba {
        self.scheme_color(
            "surface",
            rgb(if self.state.options.light {
                0xffffff
            } else {
                0x121212
            }),
        )
    }

    fn picker_highlight(&self) -> Rgba {
        if self.state.options.light {
            self.over()
        } else {
            rgb(0x252525)
        }
    }

    fn picker_edge(&self) -> Rgba {
        if self.state.options.light {
            self.edge()
        } else {
            rgb(0x1e1e1e)
        }
    }

    fn picker_surface(&self, id: &'static str) -> Stateful<Div> {
        col()
            .id(id)
            .absolute()
            .font_weight(FontWeight::NORMAL)
            .rounded(px(8.))
            .shadow_xl()
            // Opaque fallback on platforms without a window capture surface.
            .bg({
                let color = self.dropdown_glass(self.picker_color());
                color.alpha(0.95 + 0.05 * color.a)
            })
            .border_1()
            .border_color(if self.state.options.light {
                self.edge()
            } else {
                rgb(0x252525)
            })
            .occlude()
            .on_click(|_, _, cx| cx.stop_propagation())
    }

    fn permission_choices(&self, cx: &Context<Self>) -> Div {
        let mut tabs = row()
            .w_full()
            .h(px(28.))
            .rounded(px(7.))
            .p(px(2.))
            .bg(self.over());
        let focused = if let PickerFocus::Mode(i) = self.model_picker.focus {
            i
        } else {
            self.permission_index()
        };
        let preview = self.model_picker.preview.unwrap_or(focused);
        for (index, (permission, icon_name, _)) in MODES.into_iter().enumerate() {
            let label = permission.label();
            let selected = self.picker_selection().permission == permission;
            tabs = tabs.child(
                row()
                    .id(("mode", index))
                    .h_full()
                    .flex_1()
                    .justify_center()
                    .cursor_pointer()
                    .aria_label(label)
                    .aria_selected(selected)
                    .aria_description(MODES[index].2)
                    .when(index == 0, |s| s.rounded_l(px(5.)))
                    .when(index == MODES.len() - 1, |s| s.rounded_r(px(5.)))
                    .when(selected, |r| r.bg(rgba(0x88888838)))
                    .when(!selected && preview == index, |s| {
                        s.bg(self.picker_highlight())
                    })
                    .when(self.model_picker.keyboard && focused == index, |s| {
                        s.border_2()
                            .border_color(self.scheme_color("accent", rgb(0x3265f5)))
                    })
                    .child(icon(icon_name).size(px(14.)).text_color(
                        if selected || preview == index {
                            self.fg()
                        } else {
                            self.dim()
                        },
                    ))
                    .on_hover(cx.listener(move |this, hover: &bool, _, cx| {
                        if *hover {
                            this.model_picker.preview = Some(index);
                        } else if this.model_picker.preview == Some(index) {
                            this.model_picker.preview = None;
                        }
                        cx.notify();
                    }))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.choose_permission(index, window, cx);
                    })),
            );
        }
        col()
            .px(px(12.))
            .py(px(9.))
            .w_full()
            .gap(px(6.))
            .child(
                small()
                    .text_color(self.dim())
                    .font_weight(weight())
                    .line_height(px(17.))
                    .child("Permissions"),
            )
            .child(tabs)
            .child(
                div()
                    .when(preview != self.permission_index(), |s| {
                        s.text_color(self.dim())
                    })
                    .child(MODES[preview].0.label()),
            )
            .child(
                small()
                    .mt(px(-4.))
                    .text_color(self.dim())
                    .child(MODES[preview].2),
            )
    }

    pub(super) fn non_modal_model_picker(&self, menu: Menu) -> bool {
        menu == Menu::Models
            && self
                .model_picker
                .setting
                .as_ref()
                .is_some_and(|s| !s.for_schedule())
    }

    pub(super) fn picker(
        &self,
        menu: Menu,
        items: Vec<Item>,
        w: f32,
        h: f32,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let mut surface = self.picker_surface("picker").on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, _| {
                this.model_picker.keyboard = false;
            }),
        );
        if menu == Menu::Permissions {
            let bounds = self
                .side_menu_bounds(menu)
                .unwrap_or_else(|| self.permissions_bounds.get());
            let top = vertical(bounds, 132., h);
            let left = horizontal(bounds, 298., w);
            return surface
                .w(px(298.))
                .h(px(132.))
                .top(px(top))
                .left(px(left))
                .children(self.backdrop.picker_region(
                    left,
                    top,
                    w,
                    h,
                    self.picker_tint(self.picker_color()),
                ))
                .child(self.permission_choices(cx));
        }
        let setting = self.model_picker.setting.as_ref();
        if setting.is_some_and(|s| self.preferences.model_button_clipped(s)) {
            // Resizing can push the trigger entirely past the scrollport.
            // Keep the query for a resize back, but let the first click on
            // another setting both dismiss this picker and reach its target.
            return div()
                .id("clipped-model-picker")
                .absolute()
                .size(px(0.))
                .on_mouse_down_out(cx.listener(|this, _: &MouseDownEvent, w, cx| {
                    this.model_picker.setting = None;
                    this.act(Act::Dismiss, w, cx);
                }));
        }
        let scheduled = setting.is_some_and(|s| s.for_schedule());
        let compact = w < 640.;
        let stacked = setting.is_none() && compact;
        let bounds = setting.map(|s| s.anchor.get()).unwrap_or_else(|| {
            self.side_menu_bounds(menu)
                .unwrap_or_else(|| self.model_bounds.get())
        });
        if self.non_modal_model_picker(menu) {
            surface =
                surface.on_mouse_down_out(cx.listener(move |this, e: &MouseDownEvent, w, cx| {
                    if bounds.contains(&e.position) {
                        // The trigger toggles the picker. Don't reopen on mouse up.
                        cx.stop_propagation();
                    }
                    this.model_picker.setting = None;
                    this.act(Act::Dismiss, w, cx);
                }));
        }
        let focus = self.model_picker.focus;
        let permissions_open = matches!(focus, PickerFocus::Mode(_));
        let searching = !self.query.read(cx).value().trim().is_empty();
        let choices = self.picker_efforts();
        let providers = self.picker_entries();
        let empty = items.is_empty();
        let show_rail = !searching && !providers.is_empty();
        let text = cx.text_system();
        let face = self.preference(
            "interface-font",
            if cfg!(target_os = "macos") {
                ".SystemUIFont"
            } else {
                "Inter Variable"
            },
        );
        let face = text.resolve_font(&font(face.to_owned()));
        let measure = |label: &str, size: f32| -> f32 {
            label
                .chars()
                .map(|ch| {
                    text.advance(face, px(size), ch)
                        .map_or(size * 0.5, |size| unscale_px(size.width))
                })
                .sum()
        };
        let needs_setup = self.setup_providers(&providers, searching, empty);
        let rail_width = if show_rail { 45. } else { 0. };
        let width = if stacked {
            // Search hides the provider rail and its setup notices. A short
            // notice only needs room for its text and the two 12px insets.
            let content = needs_setup.iter().fold(263f32, |width, provider| {
                width.max(24. + measure(&self.provider_setup_message(provider), 12.).ceil())
            });
            (2. + rail_width + content)
                .max(if permissions_open { 310. } else { 0. })
                .min(w - 10.)
        } else if setting.is_some() {
            362f32.min(w - 10.)
        } else {
            554f32.min(w - 16.)
        }
        .max(1.);
        let list_width = width
            - if stacked || setting.is_some() {
                2.
            } else {
                194.
            }
            - rail_width;
        let thread_picker = self.thread_model_picker();
        // Keep the trigger visible. A short list can use the space above
        // or below it, while a tall list can also fit beside it on desktop.
        let side = thread_picker
            .then(|| {
                let right = unscale_px(bounds.right()) + 5.;
                let left = unscale_px(bounds.left()) - width - 5.;
                (right + width <= w - 5.)
                    .then_some(right)
                    .or_else(|| (left >= 5.).then_some(left))
            })
            .flatten();
        // Setup notices share one scroll area. The web picker clamps each
        // message to three lines and gives its link a separate baseline.
        let mut notice_height = 17f32;
        for p in &needs_setup {
            let mut lines = 1;
            let mut line = 0.;
            for word in self.provider_setup_message(p).split_inclusive(' ') {
                let next = measure(word, 12.);
                if line + next > list_width - 24. {
                    lines += 1;
                    if lines == 3 {
                        break;
                    }
                    line = 0.;
                }
                line += next;
            }
            notice_height += 16. + 16.5 * (lines + 1) as f32;
        }
        // Keep the same side while changing providers. Scrolling, resizing
        // and wrapping the controls can all move the trigger to a new spot.
        let viewport = size(px(w), px(h));
        let previous_layout = self
            .model_picker
            .settings_layout
            .get()
            .filter(|old| old.trigger == bounds && old.viewport == viewport);
        if previous_layout.is_none() && self.model_picker.popup_scroll.offset().y != px(0.) {
            self.model_picker.popup_scroll.set_offset(Point::default());
        }
        let docked_top = 44f32.min((h - 16.).max(5.));
        let mut catalog_height = 0.;
        let height = if setting.is_some() {
            // Keep the popup at its unfiltered height during a search, even
            // when the rail and all setup guidance disappear.
            let available = unscale_px(bounds.top()).max(h - unscale_px(bounds.bottom())) - 8.;
            let rail = 51. + 40. * providers.len() as f32;
            // Fit the tallest provider tab, counting a collapsed legacy
            // group as one row. Favorites borrow rows across all providers.
            let mut favorites = 0usize;
            let mut tallest = 0usize;
            for provider in &providers {
                if Self::setup_needed(provider) {
                    continue;
                }
                let mut rows = 0;
                let mut legacy = false;
                for model in self.catalog(provider).into_iter().filter(|m| !m.hidden) {
                    if model.favorite {
                        favorites += 1;
                    } else if catalog::legacy_model(provider.driver_name(), &model.slug) {
                        legacy = true;
                        continue;
                    }
                    rows += 1;
                }
                tallest = tallest.max(rows + usize::from(legacy));
            }
            // Inactive tabs reserve the desktop row height. Only visible
            // results use the larger touch targets in compact windows.
            let minimum = (63. + 34. * tallest.max(favorites) as f32).max(rail);
            let content = if let Some(previous) = self
                .model_picker
                .settings_layout
                .get()
                .filter(|_| searching)
            {
                previous.catalog_height
            } else if scheduled {
                let row = if compact { 38. } else { 34. };
                (62. + row * items.len().max(1) as f32).max(rail)
            } else if !needs_setup.is_empty() {
                let rows = if empty {
                    0.
                } else {
                    19. + items.len() as f32 * if compact { 38. } else { 34. }
                };
                (44. + rows + notice_height.ceil().min(176.) + f32::from(empty)).max(minimum)
            } else {
                (63. + items.len() as f32 * if compact { 38. } else { 34. }).max(minimum)
            };
            // Without room beside the button, constrain the scroll area
            // to the taller of the two available vertical spaces.
            let limit = if side.is_some() {
                available.max(minimum)
            } else {
                available
            };
            catalog_height = content.min(348.);
            catalog_height.min(limit.max(1.))
        } else if stacked {
            // Narrow windows stack a 224px model list over 256px of options.
            (224.0_f32 + 256. + 45. + 2.).min(h - docked_top - 8.)
        } else {
            393f32.min(h - docked_top - 8.)
        }
        .min(h - 16.)
        .max(1.);
        // Beside the button, expansion grows the catalog below its
        // original anchor. Only a popup constrained above or below the
        // button needs a second viewport around the model list.
        let placement_height = height;
        let beside = side.filter(|_| {
            unscale_px(bounds.top()) < height + 8. && h - unscale_px(bounds.bottom()) < height + 8.
        });
        let height = if beside.is_some() {
            catalog_height.min(h - 10.)
        } else {
            height
        };
        let accent = if thread_picker {
            self.settings_accent()
        } else {
            self.scheme_color("accent", rgb(0x3265f5))
        };
        let divider = if thread_picker && self.state.options.light {
            self.picker_edge().opacity(0.7)
        } else {
            self.picker_edge()
        };
        let mut rail_list = col()
            .id("picker-rail")
            .w_full()
            .flex_1()
            .min_h_0()
            .items_center()
            .gap(px(4.))
            .py(px(4.))
            .overflow_y_scroll()
            .track_scroll(&self.model_picker.rail_scroll);
        for (i, name) in std::iter::once("*")
            .chain(providers.iter().map(|p| p.name.as_str()))
            .enumerate()
        {
            let key = name.to_owned();
            let disabled = setting.is_some_and(|s| !s.allows_setup())
                && i > 0
                && Self::setup_needed(providers[i - 1]);
            let mut tip = if name == "*" {
                "Favorites"
            } else if let Some(g) = self.state.generator(name) {
                &g.name
            } else {
                self.preference(&format!("provider-label.{name}"), name)
            }
            .to_string();
            if disabled
                || ((thread_picker || setting.is_none())
                    && i > 0
                    && Self::setup_needed(providers[i - 1]))
            {
                tip = format!(
                    "{tip}: Unavailable. {}",
                    self.provider_setup_message(providers[i - 1])
                );
            }
            let compact_width =
                (thread_picker && compact).then(|| px((18. + measure(&tip, 12.)).min(320.)));
            let picked = self.model_picker.filter == name;
            rail_list = rail_list.child(
                row()
                    .id(("models-for", i))
                    .relative()
                    .size(px(36.))
                    .flex_none()
                    .justify_center()
                    .rounded(px(6.))
                    .when(!disabled, |s| {
                        s.cursor_pointer().hover(|s| s.bg(self.picker_highlight()))
                    })
                    .aria_label(tip.clone())
                    .aria_selected(picked)
                    .when(focus == PickerFocus::ProviderRail(i), |s| {
                        s.bg(self.picker_highlight())
                    })
                    .child(if i == 0 {
                        icon("star-fill")
                            .text_color(self.fg())
                            .size(px(20.))
                            .into_any_element()
                    } else if let Some(g) = self.state.generator(name) {
                        self.text_generator_badge(g, true)
                    } else {
                        let icon = self.provider_badge(
                            name,
                            picker_icon(providers[i - 1].driver_name(), true, Some(self.fg())),
                        );
                        if disabled {
                            div().opacity(0.5).child(icon).into_any_element()
                        } else {
                            icon
                        }
                    })
                    .when(picked, |r| {
                        r.child(
                            div()
                                .absolute()
                                .right_0()
                                .w(px(3.))
                                .h(px(20.))
                                .rounded_full()
                                .bg(accent),
                        )
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.filter_models(key.clone(), window, cx);
                    }))
                    .when_else(
                        (thread_picker || setting.is_none())
                            && !self.model_picker.rail_hint_dismissed
                            && focus == PickerFocus::ProviderRail(i),
                        |button| {
                            let rail = &self.model_picker.rail_scroll;
                            let Some(mut bounds) = rail.bounds_for_item(i + usize::from(i > 0))
                            else {
                                return button;
                            };
                            bounds.origin += rail.offset();
                            let hint = ProviderHint {
                                bounds,
                                label: tip.clone().into(),
                                compact_width,
                            };
                            button.child(
                                deferred(div().absolute().left_0().top_0().child(hint.popup(
                                    px(w),
                                    true,
                                    cx,
                                )))
                                .priority(7),
                            )
                        },
                        |button| {
                            let tip = tip.clone();
                            let bounds = Default::default();
                            button
                                .child(chat::capture_bounds(&bounds))
                                .tooltip(move |_, cx| {
                                    cx.new(|_| ProviderHint {
                                        bounds: bounds.get(),
                                        label: tip.clone().into(),
                                        compact_width,
                                    })
                                    .into()
                                })
                        },
                    ),
            );
            if i == 0 {
                rail_list = rail_list.child(div().h(px(1.)).flex_none().w(px(36.)).bg(divider));
            }
        }
        let rail = col()
            .w(px(45.))
            .flex_none()
            .border_r_1()
            .border_color(divider)
            .bg(self.surface().opacity(0.3))
            .items_center()
            .child(rail_list)
            .when(setting.is_none(), |col| {
                let hover = self.picker_highlight();
                let fg = self.fg();
                let dim = self.dim();
                col.child(
                    row()
                        .id("picker-add-provider")
                        .aria_label("Add provider")
                        .size(px(36.))
                        .mb(px(4.))
                        .flex_none()
                        .justify_center()
                        .rounded(px(6.))
                        .cursor_pointer()
                        .text_color(dim)
                        .hover(move |s| s.bg(hover).text_color(fg))
                        .on_click(cx.listener(|this, _, window, cx| {
                            cx.stop_propagation();
                            this.act(Act::Settings("Providers"), window, cx);
                            this.show_provider_dialog(false, window, cx);
                        }))
                        .child(icon("plus").size(px(16.))),
                )
            });
        // Threads puts the bounded catalog (including search and provider
        // rail) inside a second scrollport if the trigger lacks headroom.
        let clipped = thread_picker && catalog_height > height;
        let list_height = if clipped {
            catalog_height - 2.
        } else if stacked {
            (height - 47.) * 224. / 480.
        } else if setting.is_some() {
            height - 2.
        } else {
            height - 47.
        };
        let row_height = if compact { 36. } else { 32. };
        let star_size = if compact { 28. } else { 24. };
        let overflow = items.len() as f32 * (row_height + 2.) + 18. > list_height - 42.;
        let short_disclosure = thread_picker
            && items
                .last()
                .is_some_and(|item| matches!(item.action, Act::ToggleLegacyModels));
        let mut list = col()
            .id("model-list")
            .size_full()
            .px(px(12.))
            .pt(px(11.))
            .pb(px(if short_disclosure { 6. } else { 10. }))
            .gap(px(2.))
            .overflow_y_scroll()
            // GPUI already handles this wheel. Convert X11's three-line
            // steps here, while retaining the text line height on each row.
            .when(cfg!(target_os = "linux"), |s| s.line_height(px(40.)))
            .on_scroll(cx.listener(|_, _, _, cx| cx.notify()))
            .track_scroll(&self.menu_scroll);
        let notice_limit = if thread_picker {
            (list_height - 42.).clamp(1., 176.)
        } else {
            176.
        };
        let mut notice = col()
            .id("picker-setup")
            .flex_none()
            .max_h(px(notice_limit))
            .overflow_y_scroll()
            .track_scroll(&self.model_picker.setup_scroll)
            .border_t_1()
            .border_color(divider)
            .px(px(12.))
            .pt(px(8.))
            .pb(px(8.));
        if !needs_setup.is_empty() {
            for (i, p) in needs_setup.iter().enumerate() {
                let name = p.name.clone();
                let mut message = self.provider_setup_message(p);
                // Chromium can break a quoted path at a hyphen. A slash
                // alone doesn't give it a place to wrap on the last line.
                if let Some((lead, path)) = message.split_once(" \"") {
                    let width = list_width - 24.;
                    let mut lines = 1;
                    let mut line = 0.;
                    for word in lead.split_inclusive(' ') {
                        let next = measure(word, 12.);
                        if line + next > width {
                            line = 0.;
                            lines += 1;
                        }
                        line += next;
                    }
                    if lines == 3 && line + measure(" \"", 12.) + measure(path, 12.) > width {
                        let mut end = 0;
                        for (index, _) in path.match_indices('-') {
                            if line
                                + measure(" \"", 12.)
                                + measure(&path[..=index], 12.)
                                + measure("…", 12.)
                                > width
                            {
                                break;
                            }
                            end = index + 1;
                        }
                        message = if end > 0 {
                            format!("{} \"{}…", lead, &path[..end])
                        } else {
                            format!("{}…", lead.trim_end())
                        };
                    }
                }
                let label = if needs_setup.len() == 1 {
                    "Open provider setup".to_owned()
                } else {
                    format!("Set up {name}")
                };
                notice = notice.child(
                    col()
                        .flex_none()
                        .py(px(6.))
                        .gap(px(6.))
                        .text_size(px(12.))
                        .line_height(px(16.5))
                        .child(
                            div()
                                .text_ellipsis()
                                .line_clamp(3)
                                .text_color(self.dim())
                                .child(message),
                        )
                        .child(
                            row().child(
                                div()
                                    .id(("open-model-provider", i))
                                    .font_weight(weight())
                                    .cursor_pointer()
                                    .when(focus == PickerFocus::Setup(i), |s| {
                                        s.shadow(self.inset_focus_ring(0.))
                                    })
                                    .hover(|s| s.underline())
                                    .child(label)
                                    .on_click(cx.listener(move |this, _, w, cx| {
                                        this.open_picker_setup(name.clone(), w, cx);
                                    })),
                            ),
                        ),
                );
            }
        } else if empty {
            list = list.child(
                div()
                    .line_height(px(18.))
                    .when((scheduled || stacked || thread_picker) && compact, |s| {
                        s.text_size(px(16.)).line_height(px(22.))
                    })
                    .text_center()
                    .text_color(self.dim())
                    .child(if !searching && self.model_picker.filter == "*" {
                        "No favorites yet"
                    } else {
                        "No models found"
                    }),
            );
        }
        let size = self
            .preference("interface-size", "16")
            .parse::<f32>()
            .unwrap_or(16.)
            .clamp(11., 24.)
            * if compact && !stacked && !thread_picker {
                1.
            } else {
                0.875
            };
        let disclosure = items
            .iter()
            .position(|item| matches!(item.action, Act::ToggleLegacyModels));
        let mut jumps = self.picker_jumps(&items).peekable();
        for (i, item) in items.into_iter().enumerate() {
            let jump = jumps
                .next_if(|(row, _)| *row == i)
                .map(|(_, binding)| binding)
                .filter(|key| !key.is_empty());
            let sel = if let Act::Choose(s) = &item.action {
                Some(s.clone())
            } else {
                None
            };
            let chosen = sel.as_ref().is_some_and(|s| {
                if self.draft_model_picker()
                    && let Some(models) = self.selected.and_then(|id| self.multiple_models.get(&id))
                {
                    models
                        .selections
                        .iter()
                        .any(|choice| multiple_models::same_model(choice, s))
                } else {
                    multiple_models::same_model(s, self.picker_selection())
                }
            });
            let unavailable = chosen && sel.as_ref().is_some_and(|s| self.unavailable_model(s));
            let inactive = unavailable && setting.is_some();
            let keyboard_in_options =
                self.model_picker.keyboard && matches!(focus, PickerFocus::Effort(_));
            let focused = (!keyboard_in_options && self.model_picker.hovered_row == Some(i))
                || (self.cursor == i
                    && focus == PickerFocus::Models
                    && !self.model_picker.pointer_left_row);
            let legacy = matches!(item.action, Act::ToggleLegacyModels);
            let expanded = self
                .model_picker
                .expanded_legacy
                .contains(&self.model_picker.filter);
            let name_width = measure(&item.title, size);
            let available = list_width
                - 24.
                - 16.
                - 24.
                - 28.
                - jump.map_or(0., |key| measure(&shortcuts::label(key), 12.) + 14.)
                - if unavailable { 72. } else { 0. }
                - if chosen { 22. } else { 0. };
            let mut line = row()
                .id((if legacy { "legacy-models" } else { "model" }, i))
                .group(format!("model-{i}"))
                .flex_none()
                .h(px(if legacy { row_height - 4. } else { row_height }))
                .w_full()
                .cursor_pointer()
                .when(inactive, |s| s.opacity(0.6).cursor_not_allowed())
                .px(px(8.))
                .font_weight(FontWeight::NORMAL)
                .line_height(px(size * 1.375))
                .rounded(px(4.))
                .gap(px(8.))
                .justify_start()
                .aria_label(sel.as_ref().map_or_else(
                    || item.title.clone(),
                    |s| format!("{}, {}", item.title, s.provider),
                ))
                .when(sel.is_some(), |s| s.aria_selected(chosen))
                .when(legacy, |s| s.aria_expanded(expanded))
                .when(sel.is_some() && name_width > available, |s| {
                    let full = item.title.clone();
                    s.tooltip(move |w, cx| Tooltip::new(full.clone()).build(w, cx))
                })
                .when(focused, |s| s.bg(self.picker_highlight()))
                // Wheel and arrow navigation can move a row underneath a
                // stationary pointer. Its hover is separate from keyboard focus.
                .when(!keyboard_in_options, |s| {
                    s.hover(|s| s.bg(self.picker_highlight()))
                })
                .hover_listener_mode(HoverListenerMode::InputModalityIndependent)
                .on_hover(cx.listener(move |this, inside: &bool, _, cx| {
                    if *inside {
                        this.model_picker.hovered_row = Some(i);
                    } else if this.model_picker.hovered_row == Some(i) {
                        this.model_picker.hovered_row = None;
                    }
                    if !*inside && this.cursor == i && !this.model_picker.keyboard {
                        this.model_picker.pointer_left_row = true;
                    }
                    cx.notify();
                }))
                .on_mouse_move(cx.listener(move |this, _, _, cx| {
                    if keyboard_in_options && this.model_picker.keyboard {
                        this.model_picker.keyboard = false;
                        cx.notify();
                    }
                    if (this.cursor != i
                        || this.model_picker.pointer_left_row
                        || this.model_picker.keyboard)
                        && this.model_picker.focus == PickerFocus::Models
                    {
                        this.cursor = i;
                        this.model_picker.keyboard = false;
                        this.model_picker.pointer_left_row = false;
                        cx.notify();
                    }
                }))
                .on_click(cx.listener(move |this, click, window, cx| {
                    cx.stop_propagation();
                    if !this.picker_row_clicked(i, click) {
                        if let Some(index) = disclosure
                            && this.picker_row_clicked(index, click)
                        {
                            this.cursor = index;
                            this.toggle_legacy_models(window, cx);
                        }
                        return;
                    }
                    this.cursor = i;
                    match &item.action {
                        Act::Choose(sel) if matches!(click,ClickEvent::Mouse(m) if m.down.modifiers.shift) => this.toggle_picker_model(sel.clone(),window,cx),
                        Act::Choose(sel) => this.apply_picker_choice(sel.clone(), None, window, cx),
                        action => this.activate(action.clone(), window, cx),
                    }
                }))
                .when(!legacy, |r| {
                    r.child(
                        if let Some(g) =
                            sel.as_ref().and_then(|s| self.state.generator(&s.provider))
                        {
                            self.text_generator_badge(g, false)
                        } else if let Some(s) = &sel {
                            self.provider_badge(
                                &s.provider,
                                picker_icon(
                                    providers
                                        .iter()
                                        .find(|p| p.name == s.provider)
                                        .map_or(s.provider.as_str(), |p| p.driver_name()),
                                    false,
                                    thread_picker.then(|| self.dim()),
                                ),
                            )
                        } else {
                            icon(item.icon).into_any_element()
                        },
                    )
                })
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .when(legacy && !focused, |s| {
                            s.text_color(self.dim())
                                .group_hover(format!("model-{i}"), |s| s.text_color(self.fg()))
                        })
                        .when(compact && !stacked, |s| s.text_size(px(size)))
                        .child(item.title),
                )
                .when(chosen, |s| {
                    s.child(
                        icon("check")
                            .size(px(14.))
                            .flex_none()
                            .text_color(self.dim()),
                    )
                })
                .when(unavailable, |s| s.child(self.unavailable_badge(compact)))
                .child(spacer().ml(px(-8.)));
            if inactive {
                // The unavailable entry is informational. Its star is disabled too.
                list = list.child(
                    line.child(
                        row()
                            .size(px(star_size))
                            .flex_none()
                            .justify_center()
                            .opacity(if focused { 0.5 } else { 0. })
                            .child(icon("star").size(px(if compact { 14. } else { 12. }))),
                    ),
                );
                continue;
            }
            if let Some(sel) = sel.filter(|s| !s.model.is_empty()) {
                let key = format!("favorite.{}.{}", sel.provider, sel.model);
                let favorite = self.pref_on(&key, false);
                let star_focus = focus == PickerFocus::Favorite(i);
                let trigger = format!("model-star-{i}");
                let star_hover = self.model_picker.hovered_star == Some(i);
                // Leave the top bar clear when the picker opens near the
                // window edge. The first row can change while scrolling.
                let above = self.menu_scroll.bounds_for_item(i).is_none_or(|b| {
                    let titlebar = if thread_picker && compact { 52. } else { 40. };
                    b.center().y + self.menu_scroll.offset().y - px(star_size / 2.)
                        >= px(titlebar + 27. + 4. + 5.)
                });
                let show_star = star_focus
                    || focused
                    || (favorite && (searching || self.model_picker.filter != "*"));
                let tip = if favorite {
                    "Remove from favorites"
                } else {
                    "Add to favorites"
                };
                line = line.child(
                    row()
                        .id(("favorite", i))
                        .size(px(star_size))
                        .flex_none()
                        .justify_center()
                        .cursor_pointer()
                        .aria_label(tip)
                        .when(star_focus, |s| s.shadow(self.inset_focus_ring(2.)))
                        .when(star_focus && self.model_picker.keyboard, |button| {
                            button.relative().child(
                                deferred(
                                    div()
                                        .absolute()
                                        .when(above, |s| s.top(px(-4.)))
                                        .when(!above, |s| s.bottom(px(-4.)))
                                        .left(relative(0.5))
                                        .child(
                                            anchored()
                                                .position_mode(AnchoredPositionMode::Local)
                                                .anchor(if above {
                                                    Anchor::BottomCenter
                                                } else {
                                                    Anchor::TopCenter
                                                })
                                                .snap_to_window_with_margin(px(5.))
                                                .child(chat::hint_card(tip.into(), cx)),
                                        ),
                                )
                                .priority(7),
                            )
                        })
                        .hover_listener_mode(HoverListenerMode::InputModalityIndependent)
                        // Keyboard focus can replace the tooltip. The button
                        // stays hovered until the pointer actually leaves.
                        .on_hover(cx.listener(move |this, inside: &bool, _, cx| {
                            if *inside {
                                this.model_picker.hovered_star = Some(i);
                            } else if this.model_picker.hovered_star == Some(i) {
                                this.model_picker.hovered_star = None;
                            }
                            cx.notify();
                        }))
                        .on_mouse_move(cx.listener(|this, _, _, cx| {
                            if matches!(this.model_picker.focus, PickerFocus::Favorite(_))
                                && this.model_picker.keyboard
                            {
                                this.model_picker.keyboard = false;
                                cx.notify();
                            }
                        }))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.hint = None;
                                cx.notify();
                            }),
                        )
                        .when(!show_star, |s| {
                            s.opacity(0.)
                                .group_hover(format!("model-{i}"), |s| s.opacity(1.))
                        })
                        .rounded(px(8.))
                        .when(star_hover, |s| s.bg(rgba(0x88888814)))
                        .hover(|s| s.bg(rgba(0x88888814)))
                        .child(
                            self.with_hint(
                                row()
                                    .id(("favorite-icon", i))
                                    .size_full()
                                    .justify_center()
                                    .child(
                                        icon(if favorite { "star-fill" } else { "star" })
                                            .size(px(if compact { 14. } else { 12. }))
                                            .text_color(if favorite {
                                                rgb(0xfe9a00)
                                            } else if thread_picker {
                                                self.dim()
                                            } else {
                                                self.dim().opacity(0.8)
                                            }),
                                    ),
                                trigger,
                                tip.into(),
                                above,
                                cx,
                            )
                            .hover_listener_mode(HoverListenerMode::InputModalityIndependent),
                        )
                        .on_click(cx.listener(move |this, click, window, cx| {
                            cx.stop_propagation();
                            if this.picker_row_clicked(i, click) {
                                this.toggle_picker_favorite(i, key.clone(), !favorite, window, cx);
                            }
                        })),
                );
                if let Some(key) = jump {
                    let chord = shortcuts::label(key);
                    line = line.aria_keyshortcuts(chord.clone()).child(
                        small()
                            .flex_none()
                            .ml(px(-2.))
                            .font_weight(weight())
                            .text_color(self.dim())
                            .bg(rgba(0x88888825))
                            .rounded(px(4.))
                            .px(px(4.))
                            .line_height(px(20.))
                            .child(chord),
                    );
                }
            }
            // The virtual list uses a full slot for the final disclosure.
            // The button itself is four pixels shorter than a model row.
            list = if short_disclosure && legacy {
                list.child(div().flex_none().h(px(row_height)).child(line))
            } else {
                list.child(line)
            };
        }
        let search = row()
            .id("model-search")
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, w, cx| {
                    this.focus_picker(PickerFocus::Models, w, cx);
                }),
            )
            .mx(px(12.))
            .h(px(42.))
            .pt(px(5.))
            .flex_none()
            .border_b_1()
            .border_color(if focus == PickerFocus::Models {
                accent
            } else {
                divider
            })
            .child(icon("search").text_color(self.dim().opacity(0.64)))
            .child(
                div().ml(px(-6.)).flex_1().child(
                    Input::new(&self.query)
                        .aria_label("Search models")
                        .when(compact && !scheduled && !thread_picker, |s| {
                            s.text_size(px(16.))
                        })
                        .appearance(false)
                        .bordered(false)
                        .w_full(),
                ),
            );
        let y = -unscale_px(self.menu_scroll.offset().y);
        let max_y = unscale_px(self.menu_scroll.max_offset().y);
        // End and Up expose the last button with different amounts of
        // padding. Neither position should fade the disclosure's text.
        let fade_threshold = if short_disclosure { 12. } else { 6. };
        let fade = |top: bool| {
            div()
                .absolute()
                .left_0()
                .right(px(12.))
                .h(px(28.))
                .when(top, |s| s.top_0())
                .when(!top, |s| s.bottom_0())
                .bg(linear_gradient(
                    if top { 0. } else { 180. },
                    linear_color_stop(self.picker_color().opacity(0.), 0.),
                    linear_color_stop(self.picker_color(), 1.),
                ))
        };
        let models = col().flex_1().min_w_0().child(search);
        let list_view = div()
            .flex_1()
            .min_h_0()
            .relative()
            .child(list)
            .when(overflow && y > 1., |s| s.child(fade(true)))
            .when(
                overflow && (max_y < 1. || y < max_y - fade_threshold),
                |s| s.child(fade(false)),
            )
            .when(overflow, |s| {
                s.child(
                    div()
                        .absolute()
                        .top(px(13.))
                        .right(px(5.))
                        .bottom(px(1.))
                        .w(px(6.))
                        .child(
                            settings::settings_scrollbar(&self.menu_scroll)
                                .viewport_from_layout()
                                .styles(|s| s.thumb(|s| s.min_length(px(60.)))),
                        ),
                )
            });
        let notices =
            div()
                .relative()
                .flex_none()
                .child(notice)
                .when(notice_height > notice_limit, |s| {
                    s.child(
                        div()
                            .absolute()
                            .top(px(1.))
                            .right_0()
                            .bottom_0()
                            .w(px(6.))
                            .child(
                                settings::settings_scrollbar(&self.model_picker.setup_scroll)
                                    .viewport_from_layout(),
                            ),
                    )
                });
        let models = models
            .when(!empty || needs_setup.is_empty(), |s| s.child(list_view))
            .when(!needs_setup.is_empty(), |s| s.child(notices));
        let catalog = row()
            .items_stretch()
            .when(stacked, |s| s.w_full().h(px(list_height)).flex_none())
            .when(clipped, |s| s.flex_none().w_full().h(px(list_height)))
            .when(!stacked && !clipped, |s| s.flex_1())
            .min_h_0()
            .when(show_rail, |s| s.child(rail))
            .child(models);
        let left = if let Some(left) = beside {
            left
        } else if setting.is_some() {
            // The settings picker opens at the start edge. Before shifting it
            // into view, try the other edge of the same button.
            let start = unscale_px(bounds.left()) - 1.;
            let end = unscale_px(bounds.right()) + 1. - width;
            let last = (w - width - 5.).max(5.);
            if start - last > (5. - end).max(0.) {
                end.clamp(5., last)
            } else {
                start.clamp(5., last)
            }
        } else if stacked
            && self.unavailable_model(self.picker_selection())
            && !self.model_picker.resting
        {
            5.
        } else if stacked && self.model_picker.resting {
            unscale_px(bounds.left()).clamp(5., (w - width - 5.).max(5.))
        } else {
            horizontal(bounds, width, w)
        };
        let access_right = left + width + 180. <= w;
        let body = if clipped {
            col()
                .flex_1()
                .min_h_0()
                .relative()
                .child(
                    col()
                        .id("settings-model-popup-scroll")
                        .size_full()
                        .overflow_y_scroll()
                        .track_scroll(&self.model_picker.popup_scroll)
                        .child(catalog),
                )
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .right_0()
                        .w(px(6.))
                        .child(
                            settings::settings_scrollbar(&self.model_picker.popup_scroll)
                                .viewport_from_layout(),
                        ),
                )
        } else if stacked {
            col().flex_1().min_h_0().child(catalog)
        } else {
            catalog
        }
        .when(setting.is_none(), |s| {
            s.child(self.effort_column(choices, stacked, access_right, cx))
        });
        let top = if beside.is_some() {
            // Use the edge that leaves more room alongside the trigger.
            let above = unscale_px(bounds.top()) > h - unscale_px(bounds.bottom());
            self.model_picker.settings_layout.set(Some(SettingsLayout {
                trigger: bounds,
                viewport,
                height,
                catalog_height,
                above,
            }));
            let aligned = if above {
                unscale_px(bounds.bottom()) - placement_height + 1.
            } else {
                unscale_px(bounds.top()) - 1.
            };
            aligned.clamp(5., h - placement_height - 5.)
        } else if setting.is_some() {
            let below = unscale_px(bounds.bottom()) + 5.;
            let above = unscale_px(bounds.top()) - height - 5.;
            // Avoid moving the provider rail across the trigger when the
            // user switches from a longer notice to a shorter one.
            let open_above = below + height > h - 3.
                || (above >= 3. && previous_layout.is_some_and(|old| old.above));
            self.model_picker.settings_layout.set(Some(SettingsLayout {
                trigger: bounds,
                viewport,
                height,
                catalog_height,
                above: open_above,
            }));
            if open_above { above.max(3.) } else { below }
        } else {
            // Shift the docked popup over the composer on a short window,
            // leaving room for the titlebar and window controls.
            (unscale_px(bounds.top()) - height - 4.)
                .clamp(docked_top, (h - height - 8.).max(docked_top))
        };
        surface = surface
            .w(px(width))
            .h(px(height))
            .top(px(top))
            .left(px(left))
            .children(self.backdrop.picker_region(
                left,
                top,
                w,
                h,
                self.picker_tint(self.picker_color()),
            ))
            .child(body)
            .when(setting.is_none(), |s| {
                s.child(self.picker_footer(permissions_open, cx))
            });
        if setting.is_none() && focus == PickerFocus::AccessChoice {
            surface = surface.child(
                div()
                    .id("access-backdrop")
                    .absolute()
                    .inset_0()
                    .occlude()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            cx.stop_propagation();
                            this.model_picker.keyboard = false;
                        }),
                    )
                    .on_click(cx.listener(|this, _, w, cx| {
                        cx.stop_propagation();
                        this.focus_picker(PickerFocus::Access, w, cx);
                    })),
            );
        }
        if permissions_open {
            surface = surface
                .child(
                    div()
                        .id("permission-backdrop")
                        .absolute()
                        .inset_0()
                        .occlude()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.model_picker.keyboard = false;
                            }),
                        )
                        .on_click(cx.listener(|this, _, w, cx| {
                            cx.stop_propagation();
                            this.focus_picker(PickerFocus::Permissions, w, cx);
                        })),
                )
                .child(
                    self.picker_surface("permissions-popup")
                        .right(px(12.))
                        .bottom(px(40.))
                        .w(px(298.))
                        .h(px(132.))
                        .child(self.permission_choices(cx)),
                );
        }
        surface
    }

    fn effort_column(
        &self,
        choices: Vec<String>,
        stacked: bool,
        access_right: bool,
        cx: &Context<Self>,
    ) -> Div {
        let current = self.picker_selection();
        let unavailable = self.unavailable_model(current);
        let options = if unavailable {
            Vec::new()
        } else {
            self.custom_options(current)
        };
        let driver = self.driver_for(&current.provider);
        let reasoning = options.iter().find(|d| d.reasoning(driver));
        let mut levels = col()
            .id("reasoning-options")
            .min_h_0()
            .flex_1()
            .pt(px(11.))
            .pb(px(6.))
            .gap(px(2.))
            .overflow_y_scroll()
            .track_scroll(&self.model_picker.effort_scroll);
        if !unavailable && choices.is_empty() && options.is_empty() {
            levels = levels.child(
                row()
                    .h(px(32.))
                    .px(px(8.))
                    .text_color(self.dim())
                    .child("No effort levels"),
            );
        }
        let default_effort = reasoning
            .and_then(|d| d.preferred().map(|v| v.id.clone()))
            .or_else(|| {
                self.state
                    .providers
                    .iter()
                    .find(|p| p.name == current.provider)
                    .map(|p| {
                        p.selection_for(
                            self.model_option_source(p, &current.model),
                            &Selection::default(),
                        )
                        .effort
                    })
            });
        let selected_effort = self.resolved_effort(current);
        for (i, effort) in choices.iter().map(String::as_str).enumerate() {
            let choice = Selection {
                effort: effort.into(),
                ..self.picker_selection().clone()
            };
            let focus = PickerFocus::Effort(i);
            let chosen = selected_effort == effort;
            let label = reasoning
                .and_then(|d| d.choices.get(i))
                .map_or_else(|| effort_display(effort), |c| c.label.clone());
            levels = levels.child(
                row()
                    .id(("choose-effort", i))
                    .flex_none()
                    .px(px(8.))
                    .h(px(32.))
                    .gap(px(6.))
                    .rounded(px(4.))
                    .cursor_pointer()
                    .aria_label(label.clone())
                    .aria_selected(chosen)
                    .when(
                        self.model_picker.keyboard && self.model_picker.focus == focus,
                        |s| s.bg(self.picker_highlight()),
                    )
                    .hover(|s| s.bg(self.picker_highlight()))
                    .child(div().min_w_0().truncate().child(label))
                    .when(default_effort.as_deref() == Some(effort), |r| {
                        r.child(
                            small()
                                .flex_none()
                                .text_color(self.dim().opacity(0.7))
                                .child("Default"),
                        )
                    })
                    .child(spacer())
                    .when(chosen, |r| {
                        r.child(icon("check").size(px(14.)).text_color(self.fg()))
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.apply_picker_choice(choice.clone(), Some(focus), window, cx);
                    })),
            );
        }
        if !options.is_empty() {
            levels = self.custom_picker_options(levels, cx);
        }
        if self.model_controls(self.picker_selection()).standard_access {
            let focus = self.model_picker.focus;
            let expanded = focus == PickerFocus::AccessChoice;
            let mut entry = row()
                .relative()
                .id("model-access")
                .h(px(40.))
                .px(px(8.))
                .flex_none()
                .rounded(px(4.))
                .aria_label("Cyber Access")
                .aria_expanded(expanded)
                .cursor_pointer()
                .when(
                    expanded || (self.model_picker.keyboard && focus == PickerFocus::Access),
                    |s| s.bg(self.picker_highlight()),
                )
                .hover(|s| s.bg(self.picker_highlight()))
                .child(
                    col()
                        .child(small().text_color(self.dim()).child("Cyber Access"))
                        .child(div().line_height(px(18.)).child("Standard")),
                )
                .child(spacer())
                .child(
                    icon(if access_right {
                        "chevron-right"
                    } else {
                        "chevron-left"
                    })
                    .size(px(14.))
                    .text_color(self.dim()),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.focus_picker(
                        if expanded {
                            PickerFocus::Access
                        } else {
                            PickerFocus::AccessChoice
                        },
                        window,
                        cx,
                    );
                }));
            if expanded {
                let choice = self
                    .picker_surface("access-choices")
                    .w(px(168.))
                    .p(px(4.))
                    .child(
                        row()
                            .id("standard-access")
                            .h(px(32.))
                            .px(px(8.))
                            .aria_label("Standard")
                            .aria_selected(true)
                            .bg(self.picker_highlight())
                            .rounded(px(4.))
                            .cursor_pointer()
                            .child("Standard")
                            .child(spacer())
                            .child(icon("check").size(px(14.)))
                            .on_click(cx.listener(|this, _, window, cx| {
                                cx.stop_propagation();
                                this.focus_picker(PickerFocus::Access, window, cx);
                            })),
                    );
                entry = entry.child(
                    deferred(
                        div()
                            .absolute()
                            .top_0()
                            .when(access_right, |s| s.left_full())
                            .when(!access_right, |s| s.right_full())
                            .child(
                                anchored()
                                    .anchor(if access_right {
                                        Anchor::TopLeft
                                    } else {
                                        Anchor::TopRight
                                    })
                                    .offset(point(px(if access_right { 12. } else { -4. }), px(0.)))
                                    .snap_to_window_with_margin(px(8.))
                                    .child(choice),
                            ),
                    )
                    .priority(5),
                );
            }
            levels = levels
                .child(
                    div()
                        .mx(px(4.))
                        .my(px(4.))
                        .flex_none()
                        .h(px(1.))
                        .bg(self.picker_edge()),
                )
                .child(entry);
        }
        col()
            .when(stacked, |s| s.w_full().flex_1().min_h_0().border_t_1())
            .when(!stacked, |s| s.w(px(192.)).flex_none().border_l_1())
            .px(px(8.))
            .border_color(self.picker_edge())
            .child(
                row()
                    .mx(px(4.))
                    .h(px(42.))
                    .pt(px(3.))
                    .flex_none()
                    .text_color(self.dim())
                    .border_b_1()
                    .border_color(self.picker_edge())
                    .child(reasoning.map(|d| d.label.clone()).unwrap_or_else(|| {
                        if choices.is_empty() {
                            "Effort".into()
                        } else {
                            "Reasoning".into()
                        }
                    }))
                    .child(spacer())
                    .child(
                        small()
                            .mt(px(-1.))
                            .max_w(px(86.))
                            .truncate()
                            .child(self.composer_model_label(current)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(levels)
                    .when(
                        !unavailable && self.model_picker.effort_scroll.max_offset().y > px(0.),
                        |s| {
                            s.child(
                                div()
                                    .absolute()
                                    .top(px(2.))
                                    .right(px(-7.))
                                    .bottom(px(2.))
                                    .w(px(6.))
                                    .child(
                                        settings::settings_scrollbar(
                                            &self.model_picker.effort_scroll,
                                        )
                                        .viewport_from_layout(),
                                    ),
                            )
                        },
                    ),
            )
    }

    fn picker_footer(&self, permissions_open: bool, cx: &Context<Self>) -> Div {
        let accent = self.scheme_color("accent", rgb(0x3265f5));
        let mut footer = row()
            .h(px(45.))
            .flex_none()
            .px(px(12.))
            .border_t_1()
            .border_color(self.picker_edge())
            .rounded_b(px(8.))
            .bg(self.over().opacity(0.35))
            .font_weight(FontWeight::NORMAL)
            .line_height(px(16.))
            .text_size(px(12.));
        let controls = self.model_controls(self.picker_selection());
        if controls.fast || controls.ultrafast {
            let mut speed = row()
                .p(px(2.))
                .rounded(px(8.))
                .bg(self.over())
                .id("model-speed")
                .aria_label("Speed");
            for tier in Tier::available(&controls) {
                let label = tier.label();
                let focus = PickerFocus::Speed(tier);
                let chosen = Tier::selected(self.picker_selection()) == tier;
                let first = tier == Tier::Standard;
                let last = tier
                    == if controls.ultrafast {
                        Tier::Ultrafast
                    } else {
                        Tier::Fast
                    };
                let color = if chosen { self.fg() } else { self.dim() };
                let focused = self.model_picker.keyboard && self.model_picker.focus == focus;
                speed = speed.child(
                    row()
                        .id(label)
                        .relative()
                        .group("model-speed")
                        .aria_label(label)
                        .aria_selected(chosen)
                        .cursor_pointer()
                        .gap(px(4.))
                        .px(px(8.))
                        .h(px(24.))
                        .text_color(color)
                        .when(first, |s| s.rounded_l(px(5.)))
                        .when(last, |s| s.rounded_r(px(5.)))
                        .when(chosen, |r| r.bg(rgba(0x88888838)))
                        .hover(|s| s.text_color(self.fg()))
                        .when(!first, |r| {
                            let ultra = tier == Tier::Ultrafast;
                            let data: &[u8] = if ultra {
                                br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="currentColor"><path d="m17 2-10 12h7l-1 8 10-12h-7l1-8Z" opacity=".4"/><path d="m11 2-10 12h7l-1 8 10-12h-7l1-8Z"/></svg>"#
                            } else {
                                br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="currentColor"><path d="M14 2L2 14h9l-2 8 13-13h-10z"/></svg>"#
                            };
                            let button = r.child(svg().h(px(12.)).w(px(if ultra {15.} else {12.})).text_color(color)
                                .group_hover("model-speed", |s| s.text_color(self.fg())).data(data));
                            let description = if ultra { "Even faster, more expensive" } else { controls.fast_description.as_deref().unwrap_or("2x speed, increased usage") };
                            self.with_hint(button, format!("picker-speed-{label}"), description.into(), true, cx)
                        })
                        .child(label)
                        .when(focused, |r| r.child(
                            div().absolute().inset_0().border_2().border_color(accent)
                                .when(first, |s| s.rounded_l(px(5.)))
                                .when(last, |s| s.rounded_r(px(5.))),
                        ))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.apply_picker_choice(tier.apply(this.picker_selection()), Some(focus), window, cx);
                        })),
                );
            }
            footer = footer.child(speed);
        }
        if self
            .picker_selection()
            .supports_ultracode(self.driver_for(&self.picker_selection().provider))
        {
            let active = self.picker_selection().ultracode;
            let focused =
                self.model_picker.keyboard && self.model_picker.focus == PickerFocus::Ultracode;
            let color = if active { self.fg() } else { self.dim() };
            footer = footer.gap(px(8.)).child(
                row().p(px(2.)).rounded(px(8.)).bg(self.over()).child(
                    row()
                        .id("ultracode")
                        .relative()
                        .h(px(24.))
                        .gap(px(4.))
                        .px(px(8.))
                        .rounded(px(5.))
                        .cursor_pointer()
                        .aria_label("Ultracode")
                        .aria_selected(active)
                        .text_color(color)
                        .when(active, |s| s.bg(rgba(0x88888838)))
                        .when(focused, |s| {
                            s.child(
                                div()
                                    .absolute()
                                    .inset_0()
                                    .rounded(px(5.))
                                    .border_2()
                                    .border_color(accent),
                            )
                        })
                        .hover(|s| s.text_color(self.fg()))
                        .child(icon("workflow").size(px(12.)).text_color(color))
                        .child("Ultracode")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.toggle_ultracode(window, cx);
                        })),
                ),
            );
        }
        let index = self.permission_index();
        let focused =
            self.model_picker.keyboard && self.model_picker.focus == PickerFocus::Permissions;
        let color = if permissions_open {
            self.fg()
        } else {
            self.dim()
        };
        let permission = &self.picker_selection().permission;
        let label = permission.label();
        let (glyph, description) = Self::permission_mode(permission);
        let tip = self.permission_tooltip(permission);
        let permissions_button = row()
            .id("model-permissions")
            .relative()
            .group("model-permissions")
            .aria_label(format!("Permissions: {label}"))
            .aria_description(description)
            .aria_expanded(permissions_open)
            .h(px(28.))
            .cursor_pointer()
            .gap(px(6.))
            .px(px(8.))
            .text_color(color)
            .rounded(px(6.))
            .when(permissions_open, |s| s.bg(self.picker_highlight()))
            .hover(|s| s.bg(self.picker_highlight()).text_color(self.fg()))
            .child(
                icon(glyph)
                    .size(px(14.))
                    .text_color(color)
                    .group_hover("model-permissions", |s| s.text_color(self.fg())),
            )
            .child(label)
            .child(
                icon("chevron-up")
                    .size(px(12.))
                    .text_color(color)
                    .group_hover("model-permissions", |s| s.text_color(self.fg())),
            )
            .when(focused, |r| {
                r.child(
                    div()
                        .absolute()
                        .inset_0()
                        .border_2()
                        .border_color(accent)
                        .rounded(px(6.)),
                )
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.hint = None;
                this.focus_picker(PickerFocus::Mode(index), window, cx);
            }));
        footer.child(spacer()).child(if permissions_open {
            permissions_button
        } else {
            self.with_hint(permissions_button, "model-permissions", tip, true, cx)
        })
    }
}
