use super::super::navigation::TypedPrefix;
use super::*;
use std::{cell::Cell, rc::Rc, time::Duration};

const ARROW_HEIGHT: f32 = 24.;

#[derive(Clone, Copy, PartialEq)]
struct Control {
    face: Face,
    size: bool,
}

impl Control {
    fn key(self) -> &'static str {
        let (family, size, _, _) = self.face.fields();
        if self.size { size } else { family }
    }

    fn handle(self, state: &FontState, cx: &App) -> FocusHandle {
        let triggers = state
            .triggers
            .get_or_init(|| std::array::from_fn(|_| cx.focus_handle().tab_stop(true)));
        triggers[2 * self.face as usize + usize::from(self.size)].clone()
    }

    fn value(self, ws: &Workspace) -> String {
        let (_, _, _, default_size) = self.face.fields();
        let fallback = if self.size { default_size } else { "" };
        ws.state
            .options
            .preferences
            .get(self.key())
            .map_or(fallback, String::as_str)
            .to_owned()
    }

    fn label(self, ws: &Workspace, value: &str) -> String {
        if self.size {
            format!("{value} px")
        } else if !value.is_empty() {
            value.to_owned()
        } else if self.face == Face::Prompt {
            ws.preference("interface-font", SANS).to_owned()
        } else {
            self.face.fields().2.to_owned()
        }
    }
}

pub(super) struct FontMenu {
    control: Control,
    default_label: String,
    search: Option<Entity<InputState>>,
    options: Vec<String>,
    visible: Vec<usize>,
    index: Option<usize>,
    typing: Option<TypedPrefix>,
    item_height: f32,
    scroll: ScrollHandle,
    arrow: Option<(bool, Task<()>)>,
    above: bool,
    align_left: bool,
    max_height: f32,
}

impl FontState {
    pub(in crate::ui::settings) fn size_menu_open(&self) -> bool {
        self.menu.as_ref().is_some_and(|menu| menu.control.size)
    }

    pub(in crate::ui::settings) fn dismiss_size_menu(&mut self) {
        if self.size_menu_open() {
            self.menu = None;
        }
    }
}

impl FontMenu {
    fn filter(&mut self, text: &str) {
        let query = text.trim().to_lowercase();
        let default_lower = self.default_label.to_lowercase();
        self.visible = self
            .options
            .iter()
            .enumerate()
            .filter_map(|(i, name)| {
                let matched = if name.is_empty() {
                    query.is_empty()
                        || default_lower.contains(&query)
                        || "default".contains(&query)
                } else {
                    name.to_lowercase().contains(&query)
                };
                matched.then_some(i)
            })
            .collect();
        self.index = Some(0);
        self.scroll.set_offset(Point::default());
    }

    fn highlight(&mut self, index: usize) {
        self.arrow = None;
        self.index = Some(index);
        if !self.control.size {
            self.scroll.scroll_to_item(index);
            return;
        }
        // Keep the selected row clear of both overlaid scroll arrows.
        let height = self.max_height - 2.;
        let max = (8. + self.visible.len() as f32 * self.item_height - height).max(0.);
        let top = 4. + self.item_height * index as f32;
        let bottom = top + self.item_height;
        let start = top - ARROW_HEIGHT;
        let end = bottom + ARROW_HEIGHT - height;
        let offset = -unscale_px(self.scroll.offset().y);
        self.scroll
            .set_offset(point(px(0.), px(-offset.clamp(end, start).clamp(0., max))));
    }

    fn scroll_arrow(&mut self, up: bool, inside: bool, cx: &mut Context<Workspace>) {
        if !inside {
            if self.arrow.as_ref().is_some_and(|(side, _)| *side == up) {
                self.arrow = None;
            }
            return;
        }
        self.index = None;
        let scroll = self.scroll.clone();
        let task = cx.spawn(async move |ws, cx| {
            loop {
                let offset = scroll.offset();
                let step = px(if up { 12. } else { -12. });
                let y = (offset.y + step).clamp(-scroll.max_offset().y, px(0.));
                if y == offset.y {
                    break;
                }
                scroll.set_offset(point(offset.x, y));
                if ws.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(20))
                    .await;
            }
        });
        self.arrow = Some((up, task));
    }
}

fn hidden_sizes(scroll: &ScrollHandle) -> [bool; 2] {
    let top = -scroll.offset().y;
    [top > px(0.), top < scroll.max_offset().y]
}

impl Workspace {
    fn open_font_menu(
        &mut self,
        control: Control,
        bounds: Bounds<Pixels>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let trigger = control.handle(&self.preferences.fonts, cx);
        trigger.focus(w, cx);
        self.preferences.row_select = Default::default();
        if self
            .preferences
            .fonts
            .menu
            .take()
            .is_some_and(|menu| menu.control == control)
        {
            return;
        }
        let mut options = Vec::new();
        let search = if control.size {
            options.extend(control.face.sizes().iter().map(|s| (*s).to_owned()));
            None
        } else {
            // An empty option follows the default, even when the current default
            // also appears as an explicitly selectable installed family.
            options.push(String::new());
            installed_faces(&mut options, false, cx);
            let field = cx.new(|cx| InputState::new(w, cx).placeholder("Search fonts…"));
            cx.subscribe(&field, |this, field, event: &InputEvent, cx| {
                if let Some(menu) = &mut this.preferences.fonts.menu
                    && menu.search.as_ref() == Some(&field)
                    && matches!(event, InputEvent::Change)
                {
                    menu.filter(&field.read(cx).value());
                    cx.notify();
                }
            })
            .detach();
            field.update(cx, |s, cx| s.focus(w, cx));
            Some(field)
        };
        let item_height = if self.preferences.phone { 32. } else { 28. };
        let desired = if control.size {
            10. + item_height * options.len() as f32
        } else {
            333.
        };
        let margin = if control.size { 7. } else { 10. };
        let top = unscale_px(bounds.top()) - margin;
        let bottom = unscale_px(w.viewport_size().height - bounds.bottom()) - margin;
        let above = bottom < desired && top > bottom;
        let max_height = (if above { top } else { bottom }).max(88.);
        let default_label = control.label(self, "");
        let selected = control.value(self);
        let index = options.iter().position(|s| s == &selected).unwrap_or(0);
        let mut menu = FontMenu {
            control,
            default_label,
            search,
            visible: (0..options.len()).collect(),
            options,
            index: None,
            typing: None,
            item_height,
            scroll: ScrollHandle::new(),
            arrow: None,
            above,
            align_left: !control.size && bounds.right() < px(294.),
            max_height,
        };
        menu.highlight(index);
        self.preferences.fonts.menu = Some(menu);
    }

    fn pick_font(&mut self, index: usize, w: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.preferences.fonts.menu.take() else {
            return;
        };
        let control = menu.control;
        control.handle(&self.preferences.fonts, cx).focus(w, cx);
        let Some(value) = menu.visible.get(index).map(|&i| &menu.options[i]) else {
            return;
        };
        self.apply_font_choice(control, value, w, cx);
    }

    fn apply_font_choice(
        &mut self,
        control: Control,
        value: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !control.size
            && matches!(control.face, Face::Code | Face::Terminal)
            && !value.is_empty()
            && !is_monospace(value, cx)
        {
            self.preferences.fonts.warn(value, cx);
            return;
        }
        self.preferences.fonts.keep_interface_top = control.face == Face::Interface;
        if value.is_empty() || (control.size && value == control.face.fields().3) {
            self.state.options.preferences.remove(control.key());
            self.save_settings();
        } else {
            self.apply_setting(control.key(), value, w, cx);
        }
    }

    pub(in crate::ui::settings) fn font_control_key(
        &mut self,
        stroke: &Keystroke,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let key = stroke.key.as_str();
        let shift = stroke.modifiers.shift;
        let Some(menu) = &mut self.preferences.fonts.menu else {
            return false;
        };
        if menu
            .search
            .as_ref()
            .is_some_and(|field| field.read(cx).is_composing())
        {
            return false;
        }
        let control = menu.control;
        let n = menu.visible.len();
        let index = menu.index;
        if control.size && TypedPrefix::accepts(stroke, menu.typing.as_ref()) {
            let start = index.map_or(0, |i| i + 1);
            if let Some(i) = TypedPrefix::find(&mut menu.typing, stroke, &menu.options, start) {
                menu.highlight(i);
            }
            return true;
        }
        menu.typing = None;
        match key {
            "tab" if !control.size => {
                if !shift
                    && menu
                        .search
                        .as_ref()
                        .is_some_and(|s| s.read(cx).value().is_empty())
                {
                    return true;
                }
                self.preferences.fonts.menu = None;
                Control {
                    size: !shift,
                    ..control
                }
                .handle(&self.preferences.fonts, cx)
                .focus(w, cx);
            }
            "escape" | "tab" => {
                self.preferences.fonts.menu = None;
                control.handle(&self.preferences.fonts, cx).focus(w, cx);
                if key == "tab" && !shift {
                    if (control.face == Face::Prompt
                        || (control.face == Face::Interface && !self.separate_fonts()))
                        && let Some(field) = &self.preferences.font_preview
                    {
                        field.update(cx, |s, cx| s.focus(w, cx));
                    } else {
                        w.focus_next(cx);
                    }
                }
            }
            "enter" | "space" if control.size || key == "enter" => {
                // Taking the menu also restores focus when the filter found no matches.
                if let Some(index) = index {
                    self.pick_font(index, w, cx);
                }
            }
            // Font sizes stop at both ends. The searchable family list cycles.
            "up" if control.size => menu.highlight(index.map_or(n - 1, |i| i.saturating_sub(1))),
            "down" if control.size => menu.highlight(index.map_or(0, |i| (i + 1).min(n - 1))),
            "up" if n > 0 => menu.highlight((index.unwrap_or(0) + n - 1) % n),
            "down" if n > 0 => menu.highlight(index.map_or(0, |i| (i + 1) % n)),
            "home" if control.size => menu.highlight(0),
            "end" if control.size => menu.highlight(n - 1),
            _ => return false,
        }
        true
    }

    pub(super) fn font_trigger(
        &self,
        face: Face,
        title: &'static str,
        size: bool,
        cx: &Context<Self>,
    ) -> Div {
        let control = Control { face, size };
        let phone = self.preferences.phone;
        let room = self.preferences.row_width;
        let width = if !phone {
            if size { 160. } else { 176. }
        } else if size {
            144f32.min(room)
        } else if room >= 296. {
            room - 152.
        } else {
            room
        };
        let height = if phone { 32. } else { 28. };
        let state = &self.preferences.fonts;
        let handle = control.handle(state, cx);
        let open = state.menu.as_ref().filter(|m| m.control == control);
        let current = control.value(self);
        let metrics = Rc::new(Cell::new(Bounds::default()));
        let bounds = metrics.clone();
        let keyboard = metrics.clone();
        let trigger = self
            .settings_button(format!("font-{}", control.key()), cx, move |this, w, cx| {
                this.open_font_menu(control, bounds.get(), w, cx);
            })
            .track_focus(&handle)
            .tab_index(0)
            .when(!self.preview_light(), |s| {
                let outline = self.font_preview_color("input", rgb(0x2a2a2a));
                s.bg(self.scheme_color("outline-fill", rgb(0x0f0f0f)))
                    .border_color(self.edge_contrast(outline.blend(self.fg().opacity(0.06))))
            })
            .when(open.is_none(), |s| {
                s.on_key_down(cx.listener(move |this, e: &KeyDownEvent, w, cx| {
                    if matches!(e.keystroke.key.as_str(), "up" | "down") {
                        this.open_font_menu(control, keyboard.get(), w, cx);
                        cx.notify();
                        cx.stop_propagation();
                    }
                }))
                .when(size, |s| {
                    s.capture_key_down(cx.listener(move |this, e: &KeyDownEvent, w, cx| {
                        let sizes = face.sizes();
                        let value = control.value(this);
                        let current = sizes.iter().position(|&s| s == value).unwrap_or_default();
                        let labels: Vec<_> = sizes.iter().map(|s| format!("{s} px")).collect();
                        if let Some(i) = this.preferences.row_select.typeahead(
                            control.key(),
                            &e.keystroke,
                            &labels,
                            current,
                        ) {
                            if i != current {
                                this.apply_font_choice(control, sizes[i], w, cx);
                            }
                            w.prevent_default();
                            cx.stop_propagation();
                            cx.notify();
                        }
                    }))
                })
                .when(
                    self.preferences.nav_focus.as_ref() == Some(&handle),
                    |s| {
                        s.border_color(self.settings_accent())
                            .shadow(self.settings_field_ring())
                    },
                )
            })
            .aria_label(format!("{title} {}", if size { "size" } else { "family" }))
            .w(px(width))
            .h(px(height))
            .pr(px(6.))
            .font_weight(FontWeight::NORMAL)
            .text_size(px(if phone { 16. } else { 14. }))
            .child(chat::capture_bounds(&metrics))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .child(control.label(self, &current)),
            )
            .child(icon("chevron-down").size(px(12.)).text_color(self.dim()));
        let mut wrapper = div().relative().flex_none().child(trigger).when(
            self.preferences.reveal_row_control
                && self.preferences.row_focus.as_ref() == Some(&handle),
            |s| self.reveal_settings_control(s, false),
        );
        if let Some(menu) = open {
            let (top, bottom) = if menu.align_left {
                (Anchor::TopLeft, Anchor::BottomLeft)
            } else {
                (Anchor::TopRight, Anchor::BottomRight)
            };
            let (corner, anchor) = if menu.above {
                (top, bottom)
            } else {
                (bottom, top)
            };
            let popup = anchored()
                .position_mode(AnchoredPositionMode::Local)
                .anchor(anchor)
                .attach(
                    Bounds::new(Point::default(), gpui::size(px(width), px(height))),
                    corner,
                )
                .offset(point(px(0.), px(if menu.above { -4. } else { 4. })))
                .snap_to_window_with_margin(px(if size { 3. } else { 6. }))
                .child(self.font_popup(menu, &current, width, metrics, cx));
            wrapper =
                wrapper.child(deferred(div().absolute().top_0().left_0().child(popup)).priority(5));
        }
        wrapper
    }

    fn size_arrow(&self, up: bool, surface: Rgba, cx: &Context<Self>) -> Stateful<Div> {
        let edge = px(ARROW_HEIGHT);
        row()
            .id(if up { "size-up" } else { "size-down" })
            .absolute()
            .w_full()
            .h(edge)
            .map(|s| if up { s.top_0() } else { s.bottom_0() })
            .justify_center()
            .block_mouse_except_scroll()
            .cursor_default()
            .bg(surface)
            .child(
                div()
                    .absolute()
                    .w_full()
                    .h(edge)
                    .map(|s| if up { s.top(edge) } else { s.bottom(edge) })
                    .bg(linear_gradient(
                        if up { 180. } else { 0. },
                        linear_color_stop(surface, 0.),
                        linear_color_stop(surface.opacity(0.), 1.),
                    )),
            )
            .child(
                icon(if up { "chevron-up" } else { "chevron-down" })
                    .size(px(if self.preferences.phone { 18. } else { 16. }))
                    .text_color(self.fg()),
            )
            .on_hover(cx.listener(move |this, inside: &bool, w, cx| {
                if (!inside || !w.last_input_was_keyboard())
                    && let Some(menu) = &mut this.preferences.fonts.menu
                    && menu.control.size
                {
                    menu.scroll_arrow(up, *inside, cx);
                }
            }))
    }

    fn font_popup(
        &self,
        menu: &FontMenu,
        current: &str,
        width: f32,
        trigger: Rc<Cell<Bounds<Pixels>>>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let control = menu.control;
        let phone = self.preferences.phone;
        let item = menu.item_height;
        let header = if control.size { 0. } else { 43. };
        let height =
            (menu.max_height - header - 2.).min(if control.size { f32::MAX } else { 288. });
        let surface = self.font_preview_color("surfaceOverlay", self.surface());
        let mut body = col()
            .id("font-popup")
            .w(px(if control.size { width } else { width.max(288.) }))
            .bg(self.settings_menu_glass(surface))
            .border_1()
            .border_color(self.edge_contrast(rgb(if self.state.options.light {
                0xe4e4e7
            } else {
                0x292929
            })))
            .shadow_lg()
            .rounded(px(8.))
            .occlude()
            .overflow_hidden()
            // The family search lets outside clicks reach the page. The size
            // select uses the same dismissal layer as other settings selects.
            .when(!control.size, |s| {
                s.on_mouse_down_out(cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                    if this.edit_menu.is_none() && !trigger.get().contains(&e.position) {
                        this.preferences.fonts.menu = None;
                        cx.notify();
                    }
                }))
            });
        if let Some(field) = &menu.search {
            body = body.child(
                row()
                    .h(px(header))
                    .mx(px(12.))
                    .gap(px(-8.))
                    .flex_none()
                    .border_b_1()
                    .border_color(self.settings_accent().opacity(0.62))
                    .child(icon("search").size(px(14.)).text_color(self.dim()))
                    .child(
                        self.editable_input(field, cx)
                            .appearance(false)
                            .bordered(false)
                            .aria_label("Search fonts")
                            .flex_1(),
                    ),
            );
        }
        if menu.visible.is_empty() {
            return body.child(
                row()
                    .h(px(item + 16.))
                    .justify_center()
                    .text_color(self.dim())
                    .text_size(px(if phone { 16. } else { 14. }))
                    .child("No fonts found."),
            );
        }
        let mut list = col()
            .id("font-options")
            .overflow_y_scroll()
            .track_scroll(&menu.scroll)
            .max_h(px(height))
            .py(px(4.))
            .pl(px(4.))
            .pr(px(
                if !control.size && item * menu.visible.len() as f32 + 8. > height {
                    10.
                } else {
                    4.
                },
            ));
        for (i, &visible) in menu.visible.iter().enumerate() {
            let value = &menu.options[visible];
            let label = control.label(self, value);
            let active = value == current;
            let highlighted = menu.index == Some(i);
            let option = self
                .settings_control(format!("font-option-{visible}"), cx, move |this, w, cx| {
                    this.pick_font(i, w, cx)
                })
                .on_mouse_move(cx.listener(move |this, _: &MouseMoveEvent, _, cx| {
                    if let Some(menu) = &mut this.preferences.fonts.menu
                        && menu.index != Some(i)
                    {
                        menu.index = Some(i);
                        cx.notify();
                    }
                }))
                .when(control.size, |s| {
                    s.on_hover(cx.listener(move |this, inside: &bool, w, cx| {
                        if !inside
                            && !w.last_input_was_keyboard()
                            && let Some(menu) = &mut this.preferences.fonts.menu
                            && menu.index == Some(i)
                        {
                            menu.index = None;
                            cx.notify();
                        }
                    }))
                })
                .px(px(8.))
                .rounded(px(4.))
                .h(px(item))
                .justify_start()
                .font_weight(FontWeight::NORMAL)
                .text_size(px(if phone { 16. } else { 14. }))
                .when(active || highlighted, |s| s.bg(self.over()))
                .when(
                    (control.size && active) || (!control.size && highlighted),
                    |s| s.bg(self.fg().opacity(0.09)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .when(!control.size, |s| s.font_family(label.clone()))
                        .child(label),
                )
                .when(value.is_empty(), |s| {
                    s.child(
                        small()
                            .text_size(px(10.))
                            .text_color(self.dim().opacity(0.6))
                            .child("default"),
                    )
                })
                .when(!control.size && active, |s| {
                    s.child(icon("check").size(px(14.)).text_color(self.dim()))
                });
            list = list.child(option);
        }
        let viewport = div().relative().child(list);
        if !control.size {
            return body.child(viewport.child(settings_scrollbar(&menu.scroll)));
        }
        let layout = menu.scroll.clone();
        let [up, down] = hidden_sizes(&layout);
        body.child(
            viewport
                .when(up, |s| s.child(self.size_arrow(true, surface, cx)))
                .when(down, |s| s.child(self.size_arrow(false, surface, cx)))
                .on_children_prepainted(move |_, w, _| {
                    if [up, down] != hidden_sizes(&layout) {
                        w.on_next_frame(|w, _| w.refresh());
                    }
                }),
        )
    }
}
