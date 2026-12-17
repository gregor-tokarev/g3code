use super::*;

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) enum Target {
    #[default]
    Close,
    Previous,
    Next,
    Frame,
    Image,
    Edit,
    Tool(ink::Tool),
    Color(usize),
    Undo,
    Done,
}

#[derive(Clone, Copy)]
struct Pan {
    start: Point<Pixels>,
    offset: Point<f32>,
    factor: Point<f32>,
}

pub(super) struct Viewer {
    pub focus: Target,
    pub keyboard: bool,
    window: Size<Pixels>,
    zoom: f32,
    offset: Point<f32>,
    drag: Option<Pan>,
    moved: bool,
}

impl Default for Viewer {
    fn default() -> Self {
        Self {
            zoom: 1.,
            offset: Point::default(),
            drag: None,
            moved: false,
            window: Size::default(),
            focus: Target::Close,
            keyboard: false,
        }
    }
}

impl Viewer {
    pub fn refit(&mut self, window: &Window) {
        if self.window != window.viewport_size() {
            self.window = window.viewport_size();
            self.zoom = 1.;
            self.offset = Point::default();
            self.drag = None;
        }
    }

    pub fn focused(&self, target: Target) -> bool {
        self.keyboard && self.focus == target
    }
}

pub(super) struct Layout {
    pub scale: f32,
    pub toolbar_offset: f32,
    pub frame: Point<f32>,
    image: Point<f32>,
    visible: Point<f32>,
}

impl Layout {
    fn limit(&self, p: Point<f32>) -> Point<f32> {
        point(
            p.x.round()
                .clamp(0., (self.image.x - self.visible.x).max(0.)),
            p.y.round()
                .clamp(0., (self.image.y - self.visible.y).max(0.)),
        )
    }
}

impl MediaPreview {
    pub(super) fn layout(&self, window: &Window) -> Layout {
        let size = window.viewport_size();
        let full_h = unscale_px(size.height);
        let (w, h) = (unscale_px(size.width), full_h - 52.);
        let editing = self.ink.is_some();
        let toolbar_need = if !editing {
            0.
        } else if w < 540. {
            122.
        } else if w < 768. {
            86.
        } else {
            48.
        };
        let (max_h, toolbar_offset) = if editing {
            let reserve = if w < 768. { 128. } else { 0. };
            let available = h - 160. - reserve;
            let base_offset = (100. - available).clamp(0., reserve);
            let base_max_h = (h * 0.86).min(available + base_offset);
            let tight_max_h = (full_h - toolbar_need - 32.).max(1.);
            let max_h = if base_max_h < 1. {
                tight_max_h
            } else {
                base_max_h.min(tight_max_h)
            }
            .max(1.);
            // Centering inside `pt(24 + offset)` puts the frame top at
            // `(full_h + 24 + offset - frame_h) / 2`; keep enough headroom for
            // the wrapped annotation toolbar while preserving bottom caption space.
            let min_offset = (2. * toolbar_need + max_h - full_h - 24.).max(0.);
            let max_offset = (full_h - max_h - 88.).max(0.);
            (max_h, base_offset.max(min_offset).min(max_offset))
        } else {
            let margin = 160_f32.min((h - 60.).max(40.));
            let available = (h - margin).max(h * 0.45);
            let max_h = (h * 0.86).min(available).max(1.);
            (max_h, 0.)
        };
        let max_w = (w * 0.92 - if w >= 640. { 96. } else { 0. }).max(1.);
        let scale = (max_w / self.width).min(max_h / self.height).min(1.);
        let zoom = if editing { 1. } else { self.viewer.zoom };
        let image = point(self.width * scale * zoom, self.height * scale * zoom);
        let frame = point(image.x.min(max_w), image.y.min(max_h));
        let mut visible = frame;
        // The first scrollbar can make the opposite dimension overflow too.
        for _ in 0..2 {
            if image.y > visible.y + 0.1 {
                visible.x = (frame.x - 6.).max(1.);
            }
            if image.x > visible.x + 0.1 {
                visible.y = (frame.y - 15.).max(1.);
            }
        }
        Layout {
            scale,
            toolbar_offset,
            frame,
            image,
            visible,
        }
    }

    fn pan(&mut self, window: &Window, delta: Point<f32>) {
        self.viewer.offset = self.layout(window).limit(self.viewer.offset + delta);
    }

    fn zoom_to(&mut self, window: &Window, zoom: f32, at: Option<Point<Pixels>>) {
        let zoom = zoom.clamp(1., 8.);
        let previous = self.viewer.zoom;
        if previous == zoom || self.ink.is_some() {
            return;
        }
        let before = self.layout(window);
        let anchor = at.map_or(before.visible * 0.5, |p| {
            let local = p - self.bounds.get().origin;
            point(unscale_px(local.x), unscale_px(local.y))
        });
        self.viewer.zoom = zoom;
        let after = self.layout(window);
        // Keep the source point under the pointer when the frame grows.
        let shift = (before.frame - after.frame) * 0.5;
        self.viewer.offset =
            after.limit((self.viewer.offset + anchor) * (zoom / previous) - anchor + shift);
    }

    pub(super) fn viewer_key(&mut self, key: &str, window: &Window) {
        let zoom = self.viewer.zoom;
        if zoom > 1. {
            let delta = match key {
                "left" => Some(point(-40., 0.)),
                "right" => Some(point(40., 0.)),
                "up" => Some(point(0., -40.)),
                "down" => Some(point(0., 40.)),
                _ => None,
            };
            if let Some(delta) = delta {
                self.pan(window, delta);
                return;
            }
        }
        if self.viewer.focus == Target::Image {
            let next = match key {
                "enter" | "space" if zoom == 1. => 2.,
                "enter" | "space" | "0" => 1.,
                "+" | "=" => zoom * 1.5,
                "-" => zoom / 1.5,
                _ => return,
            };
            self.zoom_to(window, next, None);
        }
    }
}

impl Workspace {
    pub(super) fn image_viewport(
        &self,
        media: &MediaPreview,
        layout: &Layout,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let viewer = &media.viewer;
        let mut area = div()
            .id("preview-viewport")
            .relative()
            .overflow_hidden()
            .w(px(layout.frame.x))
            .h(px(layout.frame.y))
            .rounded(px(8.))
            .bg(self.bg())
            .cursor(if viewer.drag.is_some() {
                CursorStyle::ClosedHand
            } else if viewer.zoom > 1. {
                CursorStyle::OpenHand
            } else {
                CursorStyle::PointingHand
            })
            .child(capture_bounds(&media.bounds))
            .child(
                div()
                    .relative()
                    .overflow_hidden()
                    .w(px(layout.visible.x))
                    .h(px(layout.visible.y))
                    .child(
                        img(media.path.clone())
                            .absolute()
                            .left(px(-viewer.offset.x))
                            .top(px(-viewer.offset.y))
                            .w(px(layout.image.x))
                            .h(px(layout.image.y))
                            .rounded(px(8.)),
                    ),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &MouseDownEvent, w, cx| {
                    if let Some(m) = &mut this.media {
                        let view = &mut m.viewer;
                        view.focus = Target::Image;
                        view.keyboard = false;
                        view.moved = false;
                        if view.zoom > 1. {
                            view.drag = Some(Pan {
                                start: e.position,
                                offset: view.offset,
                                factor: point(-1., -1.),
                            });
                        }
                        w.prevent_default();
                        this.focus.focus(w, cx);
                        cx.notify();
                    }
                }),
            )
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, w, cx| {
                if let Some(m) = &mut this.media
                    && let Some(drag) = m.viewer.drag
                {
                    if !e.dragging() {
                        m.viewer.drag = None;
                        cx.notify();
                        return;
                    }
                    let delta = e.position - drag.start;
                    let (x, y) = (unscale_px(delta.x), unscale_px(delta.y));
                    m.viewer.moved |= x.hypot(y) > 4.;
                    m.viewer.offset = m
                        .layout(w)
                        .limit(drag.offset + point(x * drag.factor.x, y * drag.factor.y));
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if let Some(m) = &mut this.media {
                        m.viewer.drag = None;
                        cx.notify();
                    }
                }),
            )
            .when(cfg!(target_os = "linux"), |s| {
                s.on_mouse_up(
                    MouseButton::Right,
                    cx.listener(|this, e: &MouseUpEvent, _, cx| {
                        if let Some(media) = &this.media {
                            this.edit_menu = Some(menus::EditMenu::image_viewer(
                                e.position,
                                media.path.clone(),
                            ));
                            cx.stop_propagation();
                            cx.notify();
                        }
                    }),
                )
            })
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if let Some(m) = &mut this.media {
                        m.viewer.drag = None;
                        cx.notify();
                    }
                }),
            )
            .on_click(cx.listener(|this, e: &ClickEvent, w, cx| {
                if let Some(m) = &mut this.media
                    && !m.viewer.moved
                    && e.click_count() == 1
                {
                    let next = if m.viewer.zoom > 1. { 1. } else { 2. };
                    m.zoom_to(w, next, e.mouse_position());
                    cx.notify();
                }
                cx.stop_propagation();
            }))
            .on_scroll(cx.listener(|this, e: &ScrollEvent, w, cx| {
                if let Some(m) = &mut this.media {
                    let delta = e.delta.pixel_delta(px(40.));
                    if e.modifiers.control {
                        m.zoom_to(
                            w,
                            m.viewer.zoom * (unscale_px(delta.y) * 0.01).exp(),
                            Some(e.position),
                        );
                    } else {
                        m.pan(w, point(-unscale_px(delta.x), -unscale_px(delta.y)));
                    }
                    cx.notify();
                }
                cx.stop_propagation();
            }))
            .on_pinch(cx.listener(|this, e: &PinchEvent, w, cx| {
                if let Some(m) = &mut this.media {
                    m.zoom_to(w, m.viewer.zoom * (1. + e.delta), Some(e.position));
                    cx.notify();
                }
                cx.stop_propagation();
            }));
        for (vertical, content, track, offset) in [
            (true, layout.image.y, layout.visible.y, viewer.offset.y),
            (false, layout.image.x, layout.visible.x, viewer.offset.x),
        ] {
            if content <= track + 0.1 {
                continue;
            }
            let factor = content / track;
            let thumb = div()
                .absolute()
                .rounded(px(2.))
                .bg(rgba(0x99999999))
                .when(vertical, |s| {
                    s.top(px(offset / factor))
                        .right_0()
                        .w(px(6.))
                        .h(px(track / factor))
                })
                .when(!vertical, |s| {
                    s.left(px(offset / factor))
                        .bottom_0()
                        .h(px(15.))
                        .w(px(track / factor))
                })
                .cursor(CursorStyle::Arrow)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                        if let Some(m) = &mut this.media {
                            m.viewer.drag = Some(Pan {
                                start: e.position,
                                offset: m.viewer.offset,
                                factor: if vertical {
                                    point(0., factor)
                                } else {
                                    point(factor, 0.)
                                },
                            });
                            m.viewer.moved = true;
                        }
                        cx.stop_propagation();
                    }),
                );
            area = area.child(thumb);
        }
        area.when(viewer.focused(Target::Image), |s| s.child(focus_ring(8.)))
    }
}
