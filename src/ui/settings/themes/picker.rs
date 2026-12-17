use super::*;
use crate::ui::settings::provider_form::accent::Hsv;
use std::cell::Cell;

pub(super) struct Picker {
    role: &'static str,
    label: &'static str,
    previous: Colors,
    hsv: Hsv,
    hex: Entity<InputState>,
    rgb: Entity<InputState>,
    at: Point<Pixels>,
}

fn triplet(color: u32) -> String {
    format!("{}, {}, {}", color >> 16, (color >> 8) & 255, color & 255)
}

impl Workspace {
    pub(super) fn open_theme_picker(
        &mut self,
        role: &'static str,
        label: &'static str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(d) = &mut self.preferences.themes.draft else {
            return;
        };
        let color = d.palettes[d.mode][role];
        let hex = cx.new(|cx| InputState::new(w, cx).default_value(format!("#{color:06x}")));
        let rgb_field = cx.new(|cx| InputState::new(w, cx).default_value(triplet(color)));
        for (field, is_hex) in [(&hex, true), (&rgb_field, false)] {
            cx.subscribe_in(field, w, move |s, field, e: &InputEvent, w, cx| {
                if !matches!(e, InputEvent::Change) {
                    return;
                }
                let Some(d) = &mut s.preferences.themes.draft else {
                    return;
                };
                let Some(p) = &mut d.picker else {
                    return;
                };
                if p.hex != *field && p.rgb != *field {
                    return;
                }
                let value = field.read(cx).value();
                let color = if is_hex {
                    parse_css(&value)
                } else {
                    parse_css(&format!("rgb({value})"))
                };
                let Some(value) = color else {
                    return;
                };
                if bytes(p.hsv.color()) != value {
                    p.hsv = Hsv::from_rgb(rgb(value));
                    if is_hex {
                        p.rgb.update(cx, |i, cx| i.set_value(triplet(value), w, cx));
                    } else {
                        p.hex
                            .update(cx, |i, cx| i.set_value(format!("#{value:06x}"), w, cx));
                    }
                    d.change(role, value);
                    d.sync(w, cx);
                    cx.notify();
                }
            })
            .detach();
        }
        d.selected = Some(role);
        d.picker = Some(Picker {
            role,
            label,
            previous: d.palettes[d.mode].clone(),
            hsv: Hsv::from_rgb(rgb(color)),
            hex,
            rgb: rgb_field,
            at: w.mouse_position(),
        });
        cx.notify();
    }
    pub(super) fn close_theme_picker(
        &mut self,
        undo: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(d) = &mut self.preferences.themes.draft
            && let Some(p) = d.picker.take()
        {
            if undo {
                d.palettes[d.mode] = p.previous;
                d.sync(w, cx);
            }
            self.focus.focus(w, cx);
            cx.notify();
        }
    }
    fn picker_update(
        &mut self,
        hue: bool,
        mouse: Point<Pixels>,
        bounds: Bounds<Pixels>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(d) = &mut self.preferences.themes.draft
            && let Some(p) = &mut d.picker
        {
            let x = ((mouse.x - bounds.left()) / bounds.size.width).clamp(0., 1.);
            let y = ((mouse.y - bounds.top()) / bounds.size.height).clamp(0., 1.);
            if hue {
                p.hsv.h = x;
            } else {
                p.hsv.s = x;
                p.hsv.v = 1. - y;
            }
            let value = bytes(p.hsv.color());
            p.hex.update(cx, |i, cx| i.set_value(p.hsv.hex(), w, cx));
            p.rgb.update(cx, |i, cx| i.set_value(triplet(value), w, cx));
            let role = p.role;
            d.change(role, value);
            d.sync(w, cx);
            cx.notify();
        }
    }
    pub(super) fn theme_picker_layers(
        &self,
        p: &Picker,
        w: &Window,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let vw = unscale_px(w.viewport_size().width);
        let vh = unscale_px(w.viewport_size().height);
        let x = (unscale_px(p.at.x) - 278.).clamp(8., (vw - 298.).max(8.));
        let y = unscale_px(p.at.y);
        let top = if y + 334. < vh { y + 22. } else { y - 334. };
        let picker = |hue: bool| {
            let bounds = Rc::new(Cell::new(Bounds::<Pixels>::default()));
            let saved = bounds.clone();
            let down = bounds.clone();
            div()
                .relative()
                .id(if hue { "theme-hue" } else { "theme-plane" })
                .tab_index(0)
                .focus_visible(|s| s.shadow(self.inset_focus_ring(1.)))
                .aria_label(if hue {
                    "Hue"
                } else {
                    "Saturation and brightness"
                })
                .w_full()
                .flex_none()
                .cursor(CursorStyle::Crosshair)
                .child(
                    canvas(move |b, _, _| saved.set(b), |_, _, _, _| {})
                        .absolute()
                        .inset_0(),
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |s, e: &MouseDownEvent, w, cx| {
                        s.picker_update(hue, e.position, down.get(), w, cx);
                        cx.stop_propagation();
                    }),
                )
                .on_mouse_move(cx.listener(move |s, e: &MouseMoveEvent, w, cx| {
                    if e.dragging() {
                        s.picker_update(hue, e.position, bounds.get(), w, cx);
                    }
                }))
        };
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
        let pure = |h| hsla(h, 1., 0.5, 1.);
        let h = p.hsv;
        let plane = picker(false)
            .h(px(128.))
            .rounded(px(8.))
            .overflow_hidden()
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
            .child(thumb(12., h.s, 1. - h.v).bg(h.color()));
        let hue = picker(true)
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
            .child(thumb(16., h.h, 0.5).bg(pure(h.h)));
        let field = |text: &'static str, width: f32, input: &Entity<InputState>| {
            col()
                .w(px(width))
                .gap(px(4.))
                .child(
                    small()
                        .text_color(self.dim())
                        .text_size(px(10.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(text),
                )
                .child(
                    row()
                        .h(px(34.))
                        .rounded(px(8.))
                        .border_1()
                        .border_color(self.edge())
                        .px(px(6.))
                        .bg(self.bg())
                        .child(
                            self.editable_input(input, cx)
                                .aria_label(text)
                                .appearance(false)
                                .bordered(false)
                                .font_family("Liberation Mono")
                                .text_size(px(12.))
                                .px_0()
                                .flex_1(),
                        ),
                )
        };
        let popup = col()
            .id("theme-picker")
            .absolute()
            .top(px(top.max(8.)))
            .left(px(x))
            .w(px(290.))
            .rounded(px(10.))
            .border_1()
            .border_color(self.edge())
            .shadow_lg()
            .bg(self.bg())
            .occlude()
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                row()
                    .px(px(16.))
                    .h(px(58.))
                    .border_b_1()
                    .border_color(self.edge())
                    .child(
                        col()
                            .child(small().font_weight(FontWeight::SEMIBOLD).child(p.label))
                            .child(small().text_color(self.dim()).child("Choose a color")),
                    )
                    .child(spacer())
                    .child(div().size(px(28.)).rounded_full().shadow_sm().bg(h.color())),
            )
            .child(
                col().p(px(12.)).gap(px(12.)).child(plane).child(hue).child(
                    row()
                        .gap(px(8.))
                        .child(field("HEX", 116., &p.hex))
                        .child(field("RGB", 140., &p.rgb)),
                ),
            );
        vec![
            div()
                .id("theme-picker-dismiss")
                .absolute()
                .inset_0()
                .occlude()
                .on_click(cx.listener(|s, _, w, cx| {
                    s.close_theme_picker(false, w, cx);
                    cx.stop_propagation();
                }))
                .into_any_element(),
            popup.into_any_element(),
        ]
    }
}
