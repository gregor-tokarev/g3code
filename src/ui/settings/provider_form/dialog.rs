use super::*;

/// Keep the tab order inside the dialog, including its footer and close button.
pub(in crate::ui::settings) struct DialogFocus {
    root: FocusHandle,
    end: FocusHandle,
    pub viewport: FocusHandle,
    reveal_focus: std::rc::Rc<std::cell::Cell<bool>>,
    pub scroll: ScrollHandle,
}

impl DialogFocus {
    pub fn new(cx: &App) -> Self {
        Self {
            root: cx.focus_handle(),
            end: cx.focus_handle(),
            viewport: cx.focus_handle().tab_stop(true),
            reveal_focus: std::rc::Rc::new(std::cell::Cell::new(true)),
            scroll: ScrollHandle::new(),
        }
    }

    pub fn group(&self, panel: Stateful<Div>) -> Stateful<Div> {
        panel
            .track_focus(&self.root)
            .tab_group()
            .tab_stop(false)
            .child(
                div()
                    .id("provider-dialog-end")
                    .track_focus(&self.end)
                    .tab_index(0)
                    .tab_stop(false)
                    .size_0(),
            )
    }

    pub fn advance(&self, reverse: bool, window: &mut Window, cx: &mut App) {
        let advance = |window: &mut Window, cx: &mut App| {
            if reverse {
                window.focus_prev(cx);
            } else {
                window.focus_next(cx);
            }
        };
        if self.root.contains_focused(window, cx) {
            advance(window, cx);
            if self.viewport.is_focused(window) && self.scroll.max_offset().y == px(0.) {
                advance(window, cx);
            }
        }
        if !self.root.contains_focused(window, cx) {
            let edge = if reverse { &self.end } else { &self.root };
            edge.focus(window, cx);
            advance(window, cx);
        }
        self.request_reveal();
    }

    pub fn request_reveal(&self) {
        self.reveal_focus.set(true);
    }

    pub fn scroll_key(&self, key: &str, w: &Window) -> bool {
        if !self.viewport.is_focused(w) {
            return false;
        }
        let page = self.scroll.bounds().size.height * 0.875;
        let offset = self.scroll.offset().y;
        let y = match key {
            "up" => offset + px(40.),
            "down" => offset - px(40.),
            "pageup" => offset + page,
            "pagedown" => offset - page,
            "home" => px(0.),
            "end" => -self.scroll.max_offset().y,
            _ => return false,
        };
        self.scroll
            .set_offset(point(px(0.), y.clamp(-self.scroll.max_offset().y, px(0.))));
        true
    }

    // A tall form scrolls independently between its header and footer.
    pub fn reveal(&self, field: Div, handle: FocusHandle) -> Div {
        let scroll = self.scroll.clone();
        let reveal = self.reveal_focus.clone();
        field.on_children_prepainted(move |items, window, _| {
            if !handle.is_focused(window) || !reveal.replace(false) {
                return;
            }
            let Some(item) = items.first() else { return };
            let view = scroll.bounds();
            let top = item.top() - px(4.);
            let bottom = item.bottom() + px(4.);
            if top >= view.top() && bottom <= view.bottom() {
                return;
            }
            let dy = if bottom <= view.top() || top >= view.bottom() {
                view.center().y - item.center().y
            } else {
                (view.top() - top).max(px(0.)) + (view.bottom() - bottom).min(px(0.))
            };
            let old = scroll.offset();
            let y = (old.y + dy).clamp(-scroll.max_offset().y, px(0.));
            if old.y != y {
                scroll.set_offset(point(old.x, y));
                window.on_next_frame(|w, _| w.refresh());
            }
        })
    }
}
