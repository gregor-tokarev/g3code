use super::*;
use std::{cell::Cell, rc::Rc};

/// Keep the hue while the selected color is gray or black.
#[derive(Clone, Copy)]
pub(in crate::ui::settings) struct Hsv {
    pub(in crate::ui::settings) h: f32,
    pub(in crate::ui::settings) s: f32,
    pub(in crate::ui::settings) v: f32,
}

impl Hsv {
    pub(in crate::ui::settings) fn from_rgb(c: Rgba) -> Self {
        let v = c.r.max(c.g).max(c.b);
        let min = c.r.min(c.g).min(c.b);
        Self {
            h: Hsla::from(c).h,
            s: if v == 0. { 0. } else { 1. - min / v },
            v,
        }
    }
    pub(in crate::ui::settings) fn color(self) -> Rgba {
        let l = self.v * (1. - self.s / 2.);
        let d = l.min(1. - l);
        hsla(self.h, if d <= 0. { 0. } else { (self.v - l) / d }, l, 1.).into()
    }
    pub(in crate::ui::settings) fn hex(self) -> String {
        let c = self.color();
        let byte = |f: f32| (f * 255.).round() as u8;
        format!("#{:02x}{:02x}{:02x}", byte(c.r), byte(c.g), byte(c.b))
    }
}

pub(in crate::ui::settings) struct Accent {
    pub(in crate::ui::settings) open: bool,
    pub(super) color: Option<String>,
    hsv: Hsv,
    input: Entity<InputState>,
    axes: [FocusHandle; 3],
    action: FocusHandle,
    keyboard_axis: Option<usize>,
    dragging: Rc<Cell<Option<PickerPart>>>,
}

#[derive(Clone, Copy, PartialEq)]
enum PickerPart {
    Plane,
    Hue,
}

impl Accent {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx));
        cx.subscribe(&input, |this, e, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change)
                && let Some(a) = this.active_provider_accent()
                && a.open
                && a.input == e
            {
                let draft = e.read(cx).value();
                if draft.len() == 7
                    && draft.starts_with('#')
                    && draft[1..].bytes().all(|c| c.is_ascii_hexdigit())
                    && let Some(color) = appearance::parse_color(&draft)
                    && a.hsv.hex() != draft.as_ref()
                {
                    a.hsv = Hsv::from_rgb(color);
                    a.color = Some(a.hsv.hex());
                    cx.notify();
                }
            }
        })
        .detach();
        Self {
            open: false,
            color: None,
            hsv: Hsv::from_rgb(rgb(0x2563eb)),
            input,
            action: cx.focus_handle().tab_stop(true),
            axes: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            keyboard_axis: None,
            dragging: Default::default(),
        }
    }
    pub(super) fn reset(
        &mut self,
        color: Option<Rgba>,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        self.open = false;
        self.dragging.set(None);
        self.keyboard_axis = None;
        self.hsv = Hsv::from_rgb(color.unwrap_or(rgb(0x2563eb)));
        self.color = color.map(|_| self.hsv.hex());
        self.sync(window, cx);
    }
    fn apply(&mut self, window: &mut Window, cx: &mut Context<Workspace>) {
        if self.color.is_some() {
            self.reset(None, window, cx);
        } else {
            self.color = Some(self.hsv.hex());
            self.open = false;
        }
    }
    fn sync(&self, window: &mut Window, cx: &mut Context<Workspace>) {
        self.input
            .update(cx, |i, cx| i.set_value(self.hsv.hex(), window, cx));
    }

    pub(in crate::ui::settings) fn key(
        &mut self,
        key: &str,
        shift: bool,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> bool {
        let axis = self.axes.iter().position(|h| h.is_focused(window));
        let action = self.action.is_focused(window);
        if action && matches!(key, "enter" | "space") {
            self.apply(window, cx);
            return true;
        }
        if key == "tab" {
            let current = axis.unwrap_or(if action { 4 } else { 3 });
            let next = (current + if shift { 4 } else { 1 }) % 5;
            self.keyboard_axis = (next < 3).then_some(next);
            if next == 3 {
                self.input.update(cx, |input, cx| {
                    input.focus(window, cx);
                    input.select_all(window, cx);
                });
            } else if next == 4 {
                self.action.focus(window, cx);
                self.sync(window, cx);
            } else {
                self.axes[next].focus(window, cx);
                self.sync(window, cx);
            }
            return true;
        }
        let Some(axis) = axis else { return false };
        let value = match axis {
            0 => &mut self.hsv.s,
            1 => &mut self.hsv.v,
            _ => &mut self.hsv.h,
        };
        *value = match key {
            "home" => 0.,
            "end" => 1.,
            "up" | "right" | "down" | "left" => {
                let direction = if matches!(key, "up" | "right") {
                    1.
                } else {
                    -1.
                };
                if axis == 2 {
                    (*value + direction * if shift { 10. } else { 1. } / 360.).rem_euclid(1.)
                } else {
                    (*value + direction * if shift { 0.1 } else { 0.02 }).clamp(0., 1.)
                }
            }
            _ => return false,
        };
        self.keyboard_axis = Some(axis);
        self.color = Some(self.hsv.hex());
        self.sync(window, cx);
        true
    }
}

impl Workspace {
    fn active_provider_accent(&mut self) -> Option<&mut Accent> {
        if self.preferences.dialog == Some(Dialog::Provider) {
            self.preferences.wizard.as_mut().map(|w| &mut w.accent)
        } else {
            self.preferences.provider_color.as_mut().map(|(_, a)| a)
        }
    }

    pub(in crate::ui) fn provider_color(&self, id: &str) -> Option<Rgba> {
        if let Some((provider, accent)) = &self.preferences.provider_color
            && provider == id
        {
            return accent.color.as_deref().and_then(appearance::parse_color);
        }
        appearance::parse_color(self.preference(&format!("provider-color.{id}"), ""))
    }

    pub(in crate::ui::settings) fn color_control(
        &self,
        id: &str,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        if let Some((provider, accent)) = &self.preferences.provider_color
            && provider == id
        {
            return self.provider_accent(accent, window, cx);
        }
        let color = self.provider_color(id);
        let provider = id.to_owned();
        let trigger = self
            .preferences
            .discovery
            .control(&"provider-identity".into(), cx);
        div().flex_none().child(
            self.settings_click("provider-identity", cx, move |this, w, cx| {
                let mut a = Accent::new(w, cx);
                a.reset(color, w, cx);
                a.open = true;
                a.keyboard_axis = w.last_input_was_keyboard().then_some(0);
                a.axes[0].focus(w, cx);
                this.preferences.provider_color = Some((provider.clone(), a));
            })
            .track_focus(&trigger)
            .focus_visible(|s| s.shadow(self.inset_focus_ring(1.)))
            .size(px(28.))
            .aria_label("Edit provider color")
            .when_some(color, |s, color| s.bg(color))
            .when(color.is_none(), |s| s.child(icon("plus").size(px(14.)))),
        )
    }

    fn finish_inline_color(&mut self) {
        if let Some((id, accent)) = self.preferences.provider_color.take() {
            let key = format!("provider-color.{id}");
            if self.state.options.preferences.get(&key) == accent.color.as_ref() {
                return;
            }
            if let Some(hex) = accent.color {
                self.state.options.preferences.insert(key, hex);
            } else {
                self.state.options.preferences.remove(&key);
                // Clearing an override still leaves a customized built-in provider.
                if matches!(id.as_str(), "Codex" | "Claude") {
                    self.state
                        .options
                        .preferences
                        .insert(format!("provider-modified.{id}"), "true".into());
                }
            }
            self.save_settings();
        }
    }

    pub(in crate::ui::settings) fn inline_color_key(
        &mut self,
        key: &str,
        shift: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some((_, a)) = &mut self.preferences.provider_color {
            if key == "tab" && !shift && a.action.is_focused(window) {
                self.finish_inline_color();
                self.focus_provider_name(window, cx);
                return true;
            }
            let handled = key == "escape" || a.key(key, shift, window, cx);
            if key == "escape" || !a.open {
                self.finish_inline_color();
                self.preferences
                    .discovery
                    .control(&"provider-identity".into(), cx)
                    .focus(window, cx);
            }
            return handled;
        }
        false
    }

    fn pick_accent(
        &mut self,
        part: PickerPart,
        pos: Point<Pixels>,
        bounds: Bounds<Pixels>,
        win: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(a) = self.active_provider_accent() else {
            return;
        };
        let hue = part == PickerPart::Hue;
        let show_focus =
            a.keyboard_axis.is_some() || a.input.read(cx).focus_handle(cx).is_focused(win);
        a.keyboard_axis = (hue && show_focus).then_some(2);
        a.axes[if hue { 2 } else { 0 }].focus(win, cx);
        let x = ((pos.x - bounds.origin.x.round()) / bounds.size.width.round()).clamp(0., 1.);
        if hue {
            a.hsv.h = x;
        } else {
            a.hsv.s = x;
            a.hsv.v =
                1. - ((pos.y - bounds.origin.y.round()) / bounds.size.height.round()).clamp(0., 1.);
        }
        a.color = Some(a.hsv.hex());
        a.sync(win, cx);
        cx.notify();
    }

    pub(in crate::ui::settings) fn provider_accent(
        &self,
        a: &Accent,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let color = a.color.as_deref().and_then(appearance::parse_color);
        let button = self
            .settings_control("provider-accent", cx, |this, w, cx| {
                if let Some(a) = this.active_provider_accent() {
                    a.open = !a.open;
                    a.dragging.set(None);
                    a.keyboard_axis = w.last_input_was_keyboard().then_some(0);
                    if a.open {
                        a.axes[0].focus(w, cx);
                    }
                    a.sync(w, cx);
                    if !a.open {
                        this.finish_inline_color();
                    }
                }
            })
            .size(px(28.))
            .bg(color.unwrap_or(self.surface()))
            .when(color.is_none(), |s| s.child(icon("plus")));
        let trigger = div().relative().flex_none().size(px(28.)).child(button);
        if !a.open {
            return trigger;
        }
        let picker = |part: PickerPart| {
            let hue = part == PickerPart::Hue;
            let bounds = Rc::new(Cell::new(Bounds::<Pixels>::default()));
            let saved = bounds.clone();
            let dragging = a.dragging.clone();
            let down = dragging.clone();
            let start = bounds.clone();
            let drag = cx.listener(move |this, pos: &Point<Pixels>, w, cx| {
                this.pick_accent(part, *pos, bounds.get(), w, cx);
            });
            div()
                .relative()
                .id(if hue { "accent-hue" } else { "accent-plane" })
                .aria_label(if hue {
                    "Accent color hue"
                } else {
                    "Accent color saturation"
                })
                .track_focus(&a.axes[if hue { 2 } else { 0 }])
                .w_full()
                .flex_none()
                .cursor(CursorStyle::Crosshair)
                .child(
                    canvas(
                        move |b, _, _| saved.set(b),
                        move |_, _, w, _| {
                            // Keep a drag on its original control across the popup's
                            // edges, including when the pointer crosses the other axis.
                            let active = dragging.clone();
                            w.on_mouse_event(move |e: &MouseMoveEvent, phase, w, cx| {
                                if phase == DispatchPhase::Capture && active.get() == Some(part) {
                                    if e.pressed_button == Some(MouseButton::Left) {
                                        drag(&e.position, w, cx);
                                    } else {
                                        active.set(None);
                                    }
                                }
                            });
                            w.on_mouse_event(move |e: &MouseUpEvent, phase, _, _| {
                                if phase == DispatchPhase::Capture && e.button == MouseButton::Left
                                {
                                    dragging.set(None);
                                }
                            });
                        },
                    )
                    .absolute()
                    .inset_0(),
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, e: &MouseDownEvent, w, cx| {
                        down.set(Some(part));
                        this.pick_accent(part, e.position, start.get(), w, cx);
                        cx.stop_propagation();
                    }),
                )
        };
        let h = a.hsv;
        let thumb = |size: f32, x: f32, y: f32| {
            div()
                .absolute()
                .left(relative(x))
                .top(relative(y))
                .ml(px(-size * x))
                .mt(px(-size * y))
                .size(px(size))
                .rounded_full()
                .border_2()
                .border_color(rgb(0xffffff))
                .shadow_sm()
        };
        let pure = |v| hsla(v, 1., 0.5, 1.);
        let plane = picker(PickerPart::Plane)
            .h(px(144.))
            .child(
                div()
                    .id("accent-brightness")
                    .aria_label("Accent color brightness")
                    .track_focus(&a.axes[1])
                    .absolute()
                    .size_0(),
            )
            .bg(pure(h.h))
            .child(div().absolute().inset_0().bg(linear_gradient(
                90.,
                linear_color_stop(rgb(0xffffff), 0.),
                linear_color_stop(rgba(0xffffff00), 1.),
            )))
            .child(div().absolute().inset_0().bg(linear_gradient(
                180.,
                linear_color_stop(transparent_black(), 0.),
                linear_color_stop(rgb(0), 1.),
            )))
            .child(thumb(12., h.s, 1. - h.v).bg(h.color()))
            .when_some(
                a.keyboard_axis
                    .filter(|&i| i < 2 && a.axes[i].is_focused(window)),
                |s, axis| {
                    let text = match axis {
                        0 => format!("Saturation {:.0}%", h.s * 100.),
                        1 => format!("Brightness {:.0}%", h.v * 100.),
                        _ => format!("Hue {:.0}°", h.h * 360.),
                    };
                    s.child(div().absolute().inset_0().shadow(self.inset_focus_ring(2.)))
                        .child(
                            small()
                                .absolute()
                                .left(px(8.))
                                .bottom(px(8.))
                                .rounded(px(4.))
                                .bg(self.surface())
                                .px(px(6.))
                                .py(px(2.))
                                .child(text),
                        )
                },
            );
        let slider = picker(PickerPart::Hue)
            .h(px(24.))
            .child(
                row()
                    .absolute()
                    .top(px(7.))
                    .h(px(10.))
                    .w_full()
                    .rounded_full()
                    .overflow_hidden()
                    .children((0..6).map(|n| {
                        div().flex_1().h_full().bg(linear_gradient(
                            90.,
                            linear_color_stop(pure(n as f32 / 6.), 0.),
                            linear_color_stop(pure((n + 1) as f32 / 6.), 1.),
                        ))
                    })),
            )
            .child(thumb(16., h.h, 0.5).bg(pure(h.h)))
            .when(
                a.keyboard_axis == Some(2) && a.axes[2].is_focused(window),
                |s| s.rounded_full().shadow(self.inset_focus_ring(2.)),
            );
        let clear = color.is_some();
        let action = self
            .settings_click("apply-provider-accent", cx, move |this, w, cx| {
                if let Some(a) = this.active_provider_accent() {
                    a.apply(w, cx);
                    this.finish_inline_color();
                }
            })
            .track_focus(&a.action)
            .focus_visible(|s| s.shadow(self.inset_focus_ring(if clear { 2. } else { 1. })))
            .rounded(px(6.))
            .w_full()
            .when(clear, |s| {
                s.justify_start()
                    .px(px(10.))
                    .text_color(self.dim())
                    .child(icon("x").size(px(14.)))
                    .child("Clear color")
            })
            .when(!clear, |s| {
                s.bg(self.settings_accent())
                    .text_color(rgb(0xffffff))
                    .child("Add color")
            });
        let (add, clear_button) = if clear {
            (None, Some(action))
        } else {
            (Some(action), None)
        };
        let popup = col()
            .id("provider-color-picker")
            .w(px(226.))
            .bg(self.scheme_color(
                "surfaceOverlay",
                if self.state.options.light {
                    self.surface()
                } else {
                    rgb(0x101010)
                },
            ))
            .border_1()
            .border_color(self.scheme_color(
                "edge",
                if self.state.options.light {
                    self.edge()
                } else {
                    rgb(0x272727)
                },
            ))
            .rounded(px(8.))
            .overflow_hidden()
            .shadow_lg()
            .occlude()
            .on_click(|_, _, cx| cx.stop_propagation())
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                if let Some(a) = this.active_provider_accent() {
                    a.open = false;
                    this.finish_inline_color();
                    cx.notify();
                }
            }))
            .child(plane)
            .child(
                col()
                    .p(px(12.))
                    .gap(px(12.))
                    .child(slider)
                    .child(
                        row()
                            .h(px(30.))
                            .w_full()
                            .border_1()
                            .rounded(px(6.))
                            .bg(self.over().opacity(0.7))
                            .border_color(self.edge_contrast(if self.state.options.light {
                                rgb(0xd4d4d8)
                            } else {
                                rgb(0x363636)
                            }))
                            .when(a.input.read(cx).focus_handle(cx).is_focused(window), |s| {
                                s.border_color(self.settings_accent())
                                    .shadow(vec![BoxShadow {
                                        inset: true,
                                        color: self.settings_accent().opacity(0.24).into(),
                                        offset: Point::default(),
                                        blur_radius: px(0.),
                                        spread_radius: px(3.),
                                    }])
                            })
                            .child(
                                self.editable_input(&a.input, cx)
                                    .aria_label("Custom hex accent color")
                                    .font_family(self.code_font().to_owned())
                                    .text_size(px(12.))
                                    .appearance(false)
                                    .bordered(false)
                                    .h(px(28.))
                                    .w_full(),
                            ),
                    )
                    .children(add),
            )
            .when_some(clear_button, |s, action| {
                s.child(
                    div()
                        .p(px(4.))
                        .border_t_1()
                        .border_color(self.edge())
                        .child(action),
                )
            });
        trigger.child(
            deferred(
                div().absolute().left_0().top_0().child(
                    anchored()
                        .anchor(Anchor::TopLeft)
                        .position_mode(AnchoredPositionMode::Local)
                        .attach(
                            Bounds::new(point(px(0.), px(0.)), size(px(28.), px(28.))),
                            Anchor::BottomLeft,
                        )
                        .offset(point(px(0.), px(6.)))
                        .snap_to_window_with_margin(px(9.))
                        .child(popup),
                ),
            )
            .priority(5),
        )
    }
}
