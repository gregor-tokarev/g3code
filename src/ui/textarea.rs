use super::*;
use std::{cell::Cell, rc::Rc};

/// Shared vertical resize affordance for multiline fields. Keep the
/// size with the form so it survives typing and scrolling, but not dismissal.
#[derive(Clone)]
pub(super) struct TextareaSize {
    initial: f32,
    height: Rc<Cell<f32>>,
    drag: Rc<Cell<Option<f32>>>,
}

impl TextareaSize {
    pub(super) fn new(initial: f32) -> Self {
        Self {
            initial,
            height: Rc::new(Cell::new(initial)),
            drag: Rc::new(Cell::new(None)),
        }
    }

    pub(super) fn height(&self) -> f32 {
        self.height.get()
    }

    pub(super) fn handle(&self, id: &'static str, cx: &Context<Workspace>) -> Stateful<Div> {
        let size = self.clone();
        let active = self.drag.clone();
        let release = active.clone();
        let height = self.height.clone();
        let resize = cx.listener(move |_, next: &f32, _, cx| {
            let next = next.round().clamp(32., 640.);
            if height.replace(next) != next {
                cx.notify();
            }
        });
        div()
            .id(id)
            .aria_label("Resize text field")
            .occlude()
            .absolute()
            .right_0()
            .bottom_0()
            .size(px(14.))
            .cursor_row_resize()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |_, event: &MouseDownEvent, _, cx| {
                    if event.click_count == 2 {
                        size.height.set(size.initial);
                        size.drag.set(None);
                    } else {
                        size.drag
                            .set(Some(unscale_px(event.position.y) - size.height()));
                    }
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, _| {
                        let corner = bounds.bottom_right();
                        let mut lines = PathBuilder::stroke(px(1.));
                        for length in [5., 9.] {
                            lines.move_to(corner - point(px(length), px(1.)));
                            lines.line_to(corner - point(px(1.), px(length)));
                        }
                        if let Ok(path) = lines.build() {
                            window.paint_path(path, rgba(0x969696c0));
                        }
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                            if phase == DispatchPhase::Capture
                                && let Some(start) = active.get()
                            {
                                if event.dragging() {
                                    resize(&(unscale_px(event.position.y) - start), window, cx);
                                } else {
                                    active.set(None);
                                }
                            }
                        });
                        window.on_mouse_event(move |event: &MouseUpEvent, phase, _, _| {
                            if phase == DispatchPhase::Capture && event.button == MouseButton::Left
                            {
                                release.set(None);
                            }
                        });
                    },
                )
                .absolute()
                .inset_0(),
            )
    }
}
