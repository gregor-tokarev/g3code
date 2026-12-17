//! Horizontal sorting of individual right-panel tabs and Shift selections.
//! Freeze the geometry while dragging. Otherwise a neighbor moving out of the
//! way changes the hit test on the following frame and makes the strip jump.
use super::*;
use std::ops::RangeInclusive;

pub(in crate::ui::panels) struct TabDrag {
    tabs: Vec<TabKey>,
    bounds: Vec<Bounds<Pixels>>,
    start: Point<Pixels>,
    initial_offset: Pixels,
    source: usize,
    moving: RangeInclusive<usize>,
    over: usize,
    delta: Pixels,
    dragging: bool,
    cancelled: bool,
}

impl TabDrag {
    pub(super) fn displacement(&self, index: usize) -> Pixels {
        if !self.dragging || self.cancelled {
            return px(0.);
        }
        let first = *self.moving.start();
        let last = *self.moving.end();
        let stride = self.bounds[last].right() - self.bounds[first].left() + px(4.);
        if self.moving.contains(&index) {
            self.delta
        } else if index > last && index <= self.over {
            -stride
        } else if index < first && index >= self.over {
            stride
        } else {
            px(0.)
        }
    }
}

impl PanelState {
    pub(in crate::ui::panels) fn tab_keys(&self) -> Vec<TabKey> {
        self.visible_tabs()
            .into_iter()
            .map(|(panel, path)| (panel, path.map(ToOwned::to_owned)))
            .collect()
    }
}

impl Workspace {
    pub(super) fn begin_tab_drag(&mut self, index: usize, start: Point<Pixels>) {
        self.panel_state.escaped_tab = None;
        let state = &self.panel_state;
        let tabs = state.tab_keys();
        if tabs.len() < 2 || index >= tabs.len() {
            return;
        }
        let Some(bounds) = (0..tabs.len())
            .map(|i| state.tab_scroll.bounds_for_item(i))
            .collect::<Option<Vec<_>>>()
        else {
            return;
        };
        let moving = self
            .selected_tabs()
            .filter(|range| range.contains(&index))
            .unwrap_or(index..=index);
        self.panel_state.tab_drag = Some(TabDrag {
            tabs,
            bounds,
            start,
            initial_offset: state.tab_scroll.offset().x,
            source: index,
            moving,
            over: index,
            delta: px(0.),
            dragging: false,
            cancelled: false,
        });
    }

    pub(super) fn move_tab_drag(
        &mut self,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) -> bool {
        let state = &mut self.panel_state;
        let Some(drag) = &mut state.tab_drag else {
            return false;
        };
        if drag.cancelled || !drag.dragging && (position - drag.start).magnitude() < 6. {
            return true;
        }
        drag.dragging = true;
        if drag.moving.start() == drag.moving.end() {
            state.tab_selection = None;
        }
        self.hint = None;
        let scroll = &state.tab_scroll;
        let viewport = scroll.bounds();
        let mut offset = scroll.offset();
        let edge = px(18.);
        if position.x < viewport.left() + edge {
            offset.x = (offset.x + px(12.)).min(px(0.));
        } else if position.x > viewport.right() - edge {
            offset.x = (offset.x - px(12.)).max(-scroll.max_offset().x);
        }
        if offset != scroll.offset() {
            scroll.set_offset(offset);
        }
        let source = drag.bounds[drag.source];
        let min = viewport.left() - source.left() - drag.initial_offset;
        let max = (viewport.right() - source.right() - drag.initial_offset).max(min);
        drag.delta = (position.x - drag.start.x).clamp(min, max) + drag.initial_offset - offset.x;
        let center = source.center().x + drag.delta;
        drag.over = drag
            .bounds
            .iter()
            .enumerate()
            .min_by_key(|(_, bounds)| (center - bounds.center().x).abs())
            .map_or(drag.source, |(index, _)| index);
        cx.notify();
        true
    }

    pub(super) fn cancel_tab_drag(&mut self, cx: &mut Context<Self>) -> bool {
        let state = &mut self.panel_state;
        if state.popup.is_some() {
            return false;
        }
        let selected = state.tab_selection.take().is_some();
        if let Some(drag) = &mut state.tab_drag
            && drag.dragging
        {
            state.escaped_tab = Some(drag.tabs[drag.source].clone());
            // In T3 the tab strip consumes the first Escape to clear a
            // range. A drag can continue with just its original tab.
            if selected {
                drag.moving = drag.source..=drag.source;
            } else {
                drag.cancelled = true;
            }
        } else if !selected {
            return false;
        }
        cx.notify();
        true
    }

    pub(in crate::ui) fn release_tab_drag(
        &mut self,
        event: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.button != MouseButton::Left {
            return;
        }
        let Some(mut drag) = self.panel_state.tab_drag.take() else {
            return;
        };
        if !drag.dragging {
            return; // Dispatch the ordinary click, including Shift or a double-click.
        }
        cx.stop_propagation();
        cx.notify();
        let state = &mut self.panel_state;
        if drag.cancelled
            || drag.moving.contains(&drag.over)
            || self.panel.is_none()
            || state.tab_keys() != drag.tabs
            || state.owner.as_ref().map(|owner| owner.0) != self.selected
        {
            return;
        }
        let forward = *drag.moving.start() < drag.over;
        let moved: Vec<_> = drag.tabs.drain(drag.moving).collect();
        for (_, path) in &moved {
            if let Some(file) = path {
                state.files.keep_tab(file);
            }
        }
        let insert = if forward {
            drag.over + 1 - moved.len()
        } else {
            drag.over
        };
        drag.tabs.splice(insert..insert, moved);
        if let Some(escaped) = &state.escaped_tab
            && let Some(index) = drag.tabs.iter().position(|key| key == escaped)
            && let Some(focus) = state.tab_controls.get(index * 2 + 1)
        {
            focus.focus(window, cx);
        }
        let controls = &state.tab_controls[..state.tab_controls.len().saturating_sub(1)];
        state
            .focus_memory
            .retain(|_, focus| !controls.contains(&focus.handle));
        state.tab_order = drag.tabs;
        self.remember_panels();
    }
}
