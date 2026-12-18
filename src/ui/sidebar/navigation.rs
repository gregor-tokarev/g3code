use super::*;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Row {
    Thread(Id),
    Host(EntityId, Id),
    Shelf(&'static str),
    More,
}

impl Row {
    pub(super) fn thread(host: Option<EntityId>, id: Id) -> Self {
        host.map_or(Self::Thread(id), |host| Self::Host(host, id))
    }

    pub(super) fn local_id(self) -> Option<Id> {
        if let Self::Thread(id) = self {
            Some(id)
        } else {
            None
        }
    }

    pub(super) fn open(self) -> Option<Act> {
        match self {
            Self::Thread(id) => Some(Act::Open(id)),
            Self::Host(host, id) => Some(Act::HostThread(host, id)),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Control {
    Unpin,
    Discard,
    Snooze,
    Settle,
    Restore,
}

// Build keyboard order alongside the actual list. A collapsed shelf can
// still show the current thread, and dividers count only for scrolling.
#[derive(Default)]
pub(in crate::ui) struct SidebarRows {
    // Aggregate once per render, including when the child has no visible card.
    pub(super) subagents: HashMap<Row, (usize, Option<Id>)>,
    handles: HashMap<Row, FocusHandle>,
    controls: HashMap<(Id, Control), FocusHandle>,
    pub(super) order: Vec<(Row, usize)>,
    dividers: usize,
}

impl SidebarRows {
    pub(super) fn skip_divider(&mut self) {
        self.dividers += 1;
    }

    // Tab visits each rendered button. Up and Down only visit whole rows.
    pub(super) fn button(
        &mut self,
        id: Id,
        kind: Control,
        view: &Workspace,
        cx: &App,
    ) -> FocusHandle {
        self.controls
            .entry((id, kind))
            .or_insert_with(|| {
                view.area_focus
                    .rows
                    .control(id, kind)
                    .cloned()
                    .unwrap_or_else(|| cx.focus_handle().tab_stop(true))
            })
            .clone()
    }

    pub(super) fn control(&self, id: Id, kind: Control) -> Option<&FocusHandle> {
        self.controls.get(&(id, kind))
    }

    pub(super) fn has_control_focus(&self, id: Id, window: &Window) -> bool {
        [
            Control::Unpin,
            Control::Discard,
            Control::Snooze,
            Control::Settle,
            Control::Restore,
        ]
        .into_iter()
        .any(|kind| self.control(id, kind).is_some_and(|h| h.is_focused(window)))
    }

    pub(in crate::ui) fn focused_discard(&self, window: &Window) -> Option<Id> {
        self.controls.iter().find_map(|(&(id, kind), h)| {
            (kind == Control::Discard && h.is_focused(window)).then_some(id)
        })
    }

    pub(super) fn add(&mut self, row: Row, view: &Workspace, cx: &App) -> &FocusHandle {
        self.order.push((row, self.order.len() + self.dividers));
        self.handles.entry(row).or_insert_with(|| {
            let focus = &view.area_focus;
            if let Some((id, handle)) = &focus.settings_row
                && row == Row::Thread(*id)
            {
                return handle.clone();
            }
            focus
                .rows
                .handles
                .get(&row)
                .cloned()
                .unwrap_or_else(|| cx.focus_handle().tab_stop(true))
        })
    }

    fn focused(&self, window: &Window) -> Option<Row> {
        self.handles
            .iter()
            .find_map(|(row, h)| h.is_focused(window).then_some(*row))
    }

    pub(in crate::ui) fn focused_thread(&self, window: &Window) -> Option<Id> {
        if let Row::Thread(id) = self.focused(window)? {
            Some(id)
        } else {
            None
        }
    }

    pub(in crate::ui) fn focused_handle(&self, window: &Window) -> Option<&FocusHandle> {
        self.handles
            .values()
            .chain(self.controls.values())
            .find(|h| h.is_focused(window))
    }

    pub(in crate::ui) fn focus_fingerprint(&self, window: &Window) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        if let Some((row, _)) = self.handles.iter().find(|(_, handle)| handle.is_focused(window)) {
            1u8.hash(&mut h);
            row.hash(&mut h);
        } else if let Some((key, _)) = self
            .controls
            .iter()
            .find(|(_, handle)| handle.is_focused(window))
        {
            2u8.hash(&mut h);
            key.hash(&mut h);
        } else {
            0u8.hash(&mut h);
        }
        h.finish()
    }

    pub(super) fn row_top(&self, id: Id, scroll: &ScrollHandle) -> Option<Pixels> {
        let (_, child) = self.order.iter().find(|(row, _)| *row == Row::Thread(id))?;
        Some(scroll.bounds_for_item(*child)?.top() + scroll.offset().y)
    }

    pub(super) fn thread_at(&self, pointer: Point<Pixels>, scroll: &ScrollHandle) -> Option<Id> {
        if !scroll.bounds().contains(&pointer) {
            return None;
        }
        let point = pointer - scroll.offset();
        self.order.iter().find_map(|(row, index)| {
            let Row::Thread(id) = row else { return None };
            scroll
                .bounds_for_item(*index)?
                .contains(&point)
                .then_some(*id)
        })
    }
}

impl Workspace {
    pub(in crate::ui) fn focus_thread_title(
        &self,
        id: Id,
        header: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if header && self.selected == Some(id) {
            self.area_focus.navigation["title"].focus(window, cx);
        } else if let Some(row) = self.area_focus.rows.handles.get(&Row::Thread(id))
            && row.is_rendered(window)
        {
            row.focus(window, cx);
        } else {
            self.focus_composer(window, cx);
        }
    }

    pub(super) fn thread_has_focus(&self, id: Id, window: &Window) -> bool {
        let focus = &self.area_focus;
        focus
            .settings_row
            .as_ref()
            .is_some_and(|(t, h)| *t == id && h.is_focused(window))
            || focus
                .rows
                .handles
                .get(&Row::Thread(id))
                .is_some_and(|h| h.is_focused(window))
    }

    pub(super) fn thread_focus_visible(&self, id: Id, window: &Window) -> bool {
        (window.last_input_was_keyboard() || self.thread_selection.keyboard_row == Some(id))
            && self.thread_selection.pointer_focus != Some(id)
            && self.thread_has_focus(id, window)
    }

    pub(in crate::ui) fn sidebar_row_key(
        &mut self,
        k: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let key = k.key.as_str();
        if !(self.sidebar || self.sidebar_drawer)
            || k.modifiers.control
            || k.modifiers.platform
            || k.modifiers.alt
        {
            return false;
        }
        let rows = &self.area_focus.rows;
        if key == "tab" {
            // Tab takes over from a previous mouse click. Let GPUI move the
            // focus, including when Shift+Tab returns to the containing row.
            self.thread_selection.pointer_focus = None;
            self.thread_selection.keyboard_row =
                rows.focused_discard(window).filter(|_| k.modifiers.shift);
            if let Some(origin) = &mut self.custom_snooze.origin {
                origin.left_control = false;
                self.clear_clock_hint();
            }
            return false;
        }
        if (k.modifiers.shift && key != "f10")
            || !matches!(
                key,
                "home"
                    | "end"
                    | "up"
                    | "down"
                    | "left"
                    | "right"
                    | "enter"
                    | "space"
                    | "f2"
                    | "f10"
                    | "menu"
                    | "escape"
                    | "contextmenu"
            )
        {
            return false;
        }
        let Some(row) = rows.focused(window) else {
            return false;
        };
        let Some(index) = rows.order.iter().position(|(item, _)| *item == row) else {
            return false;
        };
        let scroll = &self.area_focus.row_scroll;
        if key == "escape" {
            let Row::Thread(id) = row else { return false };
            if self.renaming.is_some()
                || self.thread_selection.pointer_row == Some(id)
                || !self.thread_focus_visible(id, window)
            {
                return false;
            }
            self.thread_selection.keyboard_row = Some(id);
            self.thread_selection.pointer_row = Some(id);
            self.thread_hint.clear();
            self.hint = None;
            return true;
        }
        let pointer_row = self.thread_selection.pointer_row.take();
        self.thread_selection.pointer_focus = None;
        match (key, row) {
            ("up" | "down" | "home" | "end", _) => {
                let last = rows.order.len() - 1;
                let next = match key {
                    "up" => index.saturating_sub(1),
                    "down" => (index + 1).min(last),
                    "home" => 0,
                    _ => last,
                };
                let (target, child) = rows.order[next];
                self.thread_selection.keyboard_row = match target {
                    Row::Thread(id) => Some(id),
                    _ => None,
                };
                scroll.scroll_to_item(child);
                rows.handles[&target].focus(window, cx);
                self.thread_hint.clear();
                self.hint = None;
            }
            ("left" | "right" | "space" | "enter", Row::Shelf(name)) => {
                let expanded = self.pref_on(&format!("sidebar-expanded.{name}"), name == "Pinned");
                if matches!(key, "space" | "enter") || (key == "left") == expanded {
                    self.act(Act::Fold(name.into()), window, cx);
                }
            }
            ("enter" | "space", Row::Host(host, id)) => {
                self.act(Act::HostThread(host, id), window, cx)
            }
            ("enter" | "space", Row::More) => self.expand_settled(cx),
            ("f2", Row::Thread(id)) => self.act(Act::Rename(id, false), window, cx),
            ("menu" | "contextmenu" | "f10", Row::Thread(id))
                if key != "f10" || k.modifiers.shift =>
            {
                let Some(bounds) = scroll.bounds_for_item(rows.order[index].1) else {
                    return false;
                };
                let corner = bounds.bottom_left() + scroll.offset();
                if pointer_row == Some(id) {
                    self.desktop_menu.focused_hint = None;
                }
                self.thread_selection.keyboard_row = Some(id);
                self.act(Act::Menu(Menu::Thread(id)), window, cx);
                self.focus_thread_title(id, false, window, cx);
                self.menu_anchor = corner;
                self.focus_first_thread_option(id, cx);
            }
            _ => return false,
        }
        true
    }
}
