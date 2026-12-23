use super::*;
mod desktop;
pub(in crate::ui) use desktop::DesktopMenu;

fn separator(menu: Menu, index: usize, items: &[Item]) -> bool {
    if index == 0 {
        return false;
    }
    let item = &items[index];
    match menu {
        Menu::Group(GroupMenu::Heading) => {
            index == 1 || matches!(item.action, Act::Menu(Menu::Group(GroupMenu::Edit)))
        }
        Menu::CopyThread(_) => index == 1,
        Menu::SelectionGroups | Menu::ThreadGroups(_) => {
            matches!(item.action, Act::Group(GroupAction::Choose(_)))
        }
        Menu::Snooze(_) | Menu::Group(GroupMenu::Snooze) => item.title == "Custom…",
        Menu::Thread(_) | Menu::HostThread(..)
            if matches!(
                item.title.as_str(),
                "Pop out into window" | "Return to main window"
            ) =>
        {
            true
        }
        Menu::Thread(_) | Menu::HostThread(..)
            if item.title == "Copy link"
                && matches!(
                    items[index - 1].title.as_str(),
                    "Pop out into window"
                        | "Return to main window"
                        | "Continue on another machine…"
                ) =>
        {
            false
        }
        Menu::Thread(_) | Menu::HostThread(..) | Menu::Title(_) | Menu::Header(_) => {
            matches!(
                item.title.as_str(),
                "Rename…"
                    | "Rename thread"
                    | "Copy"
                    | "Copy link"
                    | "Archive"
                    | "Archive thread"
                    | "Discard draft"
            ) || item.title.starts_with("Delete (")
                || item.title.starts_with("Regenerate titles (")
        }
        _ => false,
    }
}

// Thread context menus use the desktop face. The card's clock instead opens
// an in-app picker, which inherits the configured interface typography.
pub(super) const MENU_FACE: &str = if cfg!(target_os = "linux") {
    "Noto Sans"
} else if cfg!(target_os = "macos") {
    ".SystemUIFont"
} else {
    "Segoe UI"
};

fn submenu(item: &Item) -> Option<Menu> {
    match item.action {
        Act::Menu(
            menu @ (Menu::Snooze(_)
            | Menu::CopyThread(_)
            | Menu::AutoSettle(_)
            | Menu::Organize(_)
            | Menu::ThreadGroups(_)
            | Menu::SelectionGroups
            | Menu::Group(GroupMenu::Snooze | GroupMenu::NewThread)),
        ) => Some(menu),
        _ => None,
    }
}

fn detail(item: &Item) -> &str {
    if submenu(item).is_some() {
        ""
    } else {
        &item.hint
    }
}

fn compact(menu: Menu) -> bool {
    !cfg!(target_os = "linux") || matches!(menu, Menu::Group(_) | Menu::Folder(_))
}

fn show_icon(menu: Menu, item: &Item) -> bool {
    matches!(
        menu,
        Menu::Group(GroupMenu::Heading) | Menu::Folder(_) | Menu::Title(_) | Menu::Header(_)
    ) && !item.icon.is_empty()
}

// Linux desktop menus use a square-ended tick and a smaller, heavier arrow
// than the icons in the in-app pickers.
fn menu_mark(check: bool) -> Svg {
    if !cfg!(target_os = "linux") {
        return icon(if check { "check" } else { "chevron-right" });
    }
    let path: &[u8] = if check {
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path d="M2.6 8.5 6 11.9 13.5 4.4" stroke="currentColor" stroke-width="2" fill="none"/></svg>"#
    } else {
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 14 14"><path d="M4.5 3.5 8 7 4.5 10.5" stroke="currentColor" stroke-width="1.6" fill="none"/></svg>"#
    };
    svg().data(path).flex_none()
}

impl Workspace {
    pub(super) fn available_thread_groups(&self, t: &Thread, cx: &App) -> Vec<api::ThreadGroup> {
        self.listed_groups(cx)
            .into_iter()
            .filter(|group| t.group.as_ref().is_none_or(|g| g.id != group.id))
            .collect()
    }

    pub(super) fn thread_group_items(
        &self,
        t: &Thread,
        header: bool,
        cx: &App,
        mut add: impl FnMut(&'static str, &str, &str, Act),
    ) {
        let id = t.id;
        if self.groups_enabled() && t.can_group() {
            let grouped = t.group.is_some();
            if header && !self.available_thread_groups(t, cx).is_empty() {
                add(
                    "list-tree",
                    if grouped {
                        "Move to group"
                    } else {
                        "Add to group"
                    },
                    "›",
                    Act::Menu(Menu::ThreadGroups(id)),
                );
            } else {
                add(
                    "list-tree",
                    if grouped {
                        "Move to group…"
                    } else {
                        "Add to group…"
                    },
                    "",
                    GroupAction::Choose(vec![(None, id)]).into(),
                );
            }
            if grouped {
                add(
                    "ungroup",
                    "Remove from group",
                    "",
                    GroupAction::Remove(vec![(None, id)]).into(),
                );
            }
        }
    }

    pub(super) fn thread_project_items(
        &self,
        t: &Thread,
        mut add: impl FnMut(&'static str, &str, &str, Act),
    ) {
        if t.conversation_locked() {
            return;
        }
        let id = t.id;
        if self.selected == Some(id) && self.status.missing {
            if let Some(label) = self.replacement_folder_label(t) {
                add("folder", label, "", Act::RecoverFolder(id));
            }
            if self.can_leave_missing(t) {
                add(
                    "folder",
                    "Continue without project",
                    "",
                    Act::LeaveMissing(id),
                );
            }
            add(
                "refresh-cw",
                "Check again",
                "",
                Act::Work(WorkspaceAction::Status),
            );
        }
        add("folder", "Move to project…", "", Act::Menu(Menu::Move(id)));
        if self.state.can_promote_thread(t) {
            add(
                "folder",
                "Turn into project",
                "",
                Act::Menu(Menu::Field(Field::Promote(None, id))),
            );
        }
    }

    fn thread_option_enabled(&self, item: &Item) -> bool {
        if self.menu.is_some_and(|m| {
            matches!(m, Menu::HostThread(..)) || self.thread_selection.is_bulk_menu(m)
        }) {
            return !matches!(item.action, Act::Unavailable);
        }
        self.thread_action_enabled(&item.action)
    }

    pub(super) fn thread_action_enabled(&self, action: &Act) -> bool {
        let id = match *action {
            Act::Unavailable => return false,
            Act::Menu(
                Menu::Snooze(id)
                | Menu::PaletteThread(id, ThreadSubmenu::Snooze)
                | Menu::Field(Field::Wake(id)),
            )
            | Act::Request(Request::Edit(id, Edit::Organize(Section::Snoozed, _))) => {
                return !self.questions.get(&id).is_some_and(chat::inline_approval);
            }
            Act::Menu(
                Menu::Move(id)
                | Menu::Transfer(id)
                | Menu::Field(Field::Promote(_, id))
                | Menu::ConfirmOrganize(id, Section::Archived),
            )
            | Act::Request(Request::Edit(id, Edit::Organize(Section::Archived, _))) => id,
            _ => return true,
        };
        self.state
            .threads
            .iter()
            .any(|t| t.id == id && !t.has_live_provider())
    }

    pub(in crate::ui) fn focus_first_thread_option(&mut self, menu: Menu, cx: &App) {
        self.cursor = self
            .items_for(menu, cx)
            .iter()
            .position(|item| self.thread_option_enabled(item))
            .unwrap_or(usize::MAX);
        self.menu_navigated = true;
    }

    pub(super) fn thread_menu_key(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(
            menu @ (Menu::Thread(_)
            | Menu::HostThread(..)
            | Menu::Folder(_)
            | Menu::Group(GroupMenu::Heading)
            | Menu::Title(_)
            | Menu::Header(_)
            | Menu::Snooze(_)
            | Menu::AutoSettle(_)
            | Menu::CopyThread(_)),
        ) = self.menu
        else {
            return false;
        };
        let current = self.flyout.map_or(menu, |(m, _)| m);
        let items = self.items_for(current, cx);
        match key {
            // The OS menu owns Tab while it is open. Do not move focus to
            // controls in the window underneath it.
            "tab" if !matches!(menu, Menu::Snooze(_)) => return true,
            "space" if cfg!(target_os = "linux") && !matches!(menu, Menu::Snooze(_)) => {
                return true;
            }
            "left" | "escape" if self.flyout.is_some() => {
                if let Some((_, parent)) = self.flyout.take() {
                    // Closing a submenu under the pointer clears selection in
                    // Linux. Keyboard navigation elsewhere returns to its owner.
                    let left_child = cfg!(target_os = "linux")
                        && self.desktop_menu.panels.get(1).is_some_and(|p| {
                            !p.detached() && p.local.contains(&window.mouse_position())
                        });
                    self.cursor = if left_child { usize::MAX } else { parent };
                }
            }
            // With no selection, Right highlights the first enabled item.
            // A subsequent Right may then enter that item's submenu.
            "right" if self.cursor == usize::MAX && !matches!(menu, Menu::Snooze(_)) => {
                self.cursor = items
                    .iter()
                    .position(|item| self.thread_option_enabled(item))
                    .unwrap_or(usize::MAX);
            }
            "up" | "down" | "home" | "end" => {
                let count = items.len();
                let reverse = matches!(key, "up" | "end");
                if matches!(key, "home" | "end") {
                    self.cursor = usize::MAX;
                }
                for _ in 0..count {
                    self.cursor = if self.cursor >= count {
                        if reverse { count - 1 } else { 0 }
                    } else if reverse {
                        (self.cursor + count - 1) % count
                    } else {
                        (self.cursor + 1) % count
                    };
                    if self.thread_option_enabled(&items[self.cursor]) {
                        break;
                    }
                }
            }
            "enter" | "right" | "space" => {
                if let Some(item) = items
                    .get(self.cursor)
                    .filter(|item| self.thread_option_enabled(item))
                {
                    if let Some(child) = submenu(item) {
                        self.flyout = Some((child, self.cursor));
                        self.cursor = 0;
                    } else if key != "right" {
                        self.activate_item(&item.title, item.action.clone(), window, cx);
                        return true;
                    }
                }
            }
            // Linux desktop menus activate an unambiguous initial. When
            // several commands share it, repeated presses cycle the rows.
            letter
                if cfg!(target_os = "linux")
                    && !matches!(menu, Menu::Snooze(_))
                    && letter.len() == 1
                    && letter.as_bytes()[0].is_ascii_alphabetic()
                    && !window.modifiers().modified() =>
            {
                let matches =
                    items
                        .iter()
                        .enumerate()
                        .filter_map(|(index, item)| {
                            (item.title.as_bytes().first().is_some_and(|first| {
                                first.eq_ignore_ascii_case(&letter.as_bytes()[0])
                            }) && self.thread_option_enabled(item))
                            .then_some(index)
                        })
                        .collect::<Vec<_>>();
                match matches.as_slice() {
                    [] => return true,
                    [index] => {
                        if let Some(child) = submenu(&items[*index]) {
                            self.flyout = Some((child, *index));
                            self.cursor = usize::MAX;
                        } else {
                            self.activate_item(
                                &items[*index].title,
                                items[*index].action.clone(),
                                window,
                                cx,
                            );
                            return true;
                        }
                    }
                    _ => {
                        self.cursor = matches
                            .iter()
                            .copied()
                            .find(|i| *i > self.cursor)
                            .unwrap_or(matches[0])
                    }
                }
            }
            _ => return false,
        }
        if self.flyout.is_none() && self.cursor < items.len() && menu == current {
            let dividers = items
                .iter()
                .take(self.cursor + 1)
                .skip(1)
                .enumerate()
                .filter(|(i, _)| separator(menu, i + 1, &items))
                .count();
            self.menu_scroll.scroll_to_item(self.cursor + dividers);
        }
        self.menu_navigated = true;
        cx.notify();
        true
    }

    fn thread_flyout_width(&self, menu: Menu, items: &[Item], cx: &App) -> f32 {
        let text = cx.text_system();
        let face = text.resolve_font(&font(MENU_FACE));
        let size = self
            .preference("interface-size", "16")
            .parse::<f32>()
            .unwrap_or(16.)
            .clamp(11., 24.)
            * 0.875;
        items
            .iter()
            .map(|item| {
                // Native Linux menus measure each glyph on the pixel grid.
                let width: f32 = item
                    .title
                    .chars()
                    .chain(detail(item).chars())
                    .map(|ch| {
                        text.advance(face, px(size), ch)
                            .map_or(7., |a| unscale_px(a.width).round())
                    })
                    .sum();
                let icons = if show_icon(menu, item) { 23. } else { 0. };
                width
                    + if compact(menu) { 30. } else { 40. }
                    + icons
                    + if submenu(item).is_some() {
                        26.
                    } else if detail(item).is_empty() {
                        0.
                    } else {
                        24.
                    }
            })
            .fold(if compact(menu) { 160. } else { 0. }, f32::max)
    }

    pub(super) fn sidebar_action_menu(
        &self,
        entries: Vec<Item>,
        width: f32,
        height: f32,
        cx: &Context<Self>,
    ) -> Div {
        let text = cx.text_system();
        let face = text.resolve_font(&font(
            self.preference(
                "interface-font",
                if cfg!(target_os = "macos") {
                    ".SystemUIFont"
                } else {
                    "Inter Variable"
                },
            )
            .to_owned(),
        ));
        let size = self
            .preference("interface-size", "16")
            .parse::<f32>()
            .unwrap_or(16.)
            .clamp(11., 24.)
            * 0.875;
        // Leave room for both columns, their gap and the popup padding.
        let menu_width = entries
            .iter()
            .map(|item| {
                let labels = item
                    .title
                    .chars()
                    .chain(item.hint.chars())
                    .map(|ch| {
                        text.advance(face, px(size), ch)
                            .map_or(size, |a| unscale_px(a.width))
                    })
                    .sum::<f32>();
                labels.ceil() + 46.
            })
            .fold(210., f32::max)
            .min((width - 8.).max(0.));
        let menu_height = 10. + 28. * entries.len() as f32 + 9.;
        let x = unscale_px(self.menu_anchor.x).clamp(4., (width - menu_width - 4.).max(4.));
        let mut y = unscale_px(self.menu_anchor.y);
        if y + menu_height + 4. > height {
            y -= menu_height + 28.;
        }
        let light = self.state.options.light;
        let highlight = self.scheme_color("over", rgb(if light { 0xf4f4f5 } else { 0x181818 }));
        let mut popup = col()
            .id("sidebar-action-menu")
            .absolute()
            .left(px(x))
            .top(px(y.max(4.)))
            .w(px(menu_width))
            .max_h(px((height - 8.).max(0.)))
            .rounded(px(8.))
            .border_1()
            .border_color(if light {
                self.edge()
            } else {
                self.scheme_color("edge", rgb(0x252525))
            })
            .bg(self.surface())
            .p(px(4.))
            .shadow(vec![BoxShadow {
                color: rgba(if light { 0x0000008c } else { 0x000000cc }).into(),
                offset: point(px(0.), px(if light { 16. } else { 18. })),
                blur_radius: px(if light { 20. } else { 22. }),
                spread_radius: px(-18.),
                inset: false,
            }])
            .occlude()
            .overflow_y_scroll()
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .on_click(|_, _, cx| cx.stop_propagation());
        for (i, item) in entries.into_iter().enumerate() {
            if item.title == "Custom…" {
                popup = popup.child(
                    div()
                        .h(px(1.))
                        .mx(px(8.))
                        .my(px(4.))
                        .flex_none()
                        .bg(self.edge()),
                );
            }
            popup = popup.child(
                self.button_base(format!("snooze-option-{i}"), item.action, cx)
                    .hover(move |r| r.bg(highlight))
                    .font_weight(FontWeight::NORMAL)
                    .rounded(px(4.))
                    .justify_start()
                    .when(self.menu_navigated && self.cursor == i, |r| r.bg(highlight))
                    .on_mouse_move(cx.listener(move |this, _, _, cx| {
                        if this.cursor != i || this.menu_navigated {
                            this.cursor = i;
                            this.menu_navigated = false;
                            cx.notify();
                        }
                    }))
                    .child(div().min_w_0().truncate().child(item.title))
                    .child(spacer())
                    .child(div().flex_none().text_color(self.dim()).child(item.hint)),
            );
        }
        div().size_full().child(popup)
    }

    fn clear_thread_option(&mut self, cx: &mut Context<Self>) {
        if self.cursor != usize::MAX || self.menu_navigated {
            self.cursor = usize::MAX;
            self.menu_navigated = false;
            cx.notify();
        }
    }

    pub(super) fn thread_menu(
        &self,
        menu: Menu,
        items: Vec<Item>,
        width: f32,
        height: f32,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        if matches!(menu, Menu::Snooze(_)) {
            return self.sidebar_action_menu(items, width, height, cx);
        }
        // A pointer outside the options clears the current selection. Keep
        // the flyout itself open so an arrow starts at its first or last row.
        let mut layer = div()
            .size_full()
            .on_mouse_move(cx.listener(|this, _, _, cx| this.clear_thread_option(cx)));
        for panel in &self.desktop_menu.panels {
            if !panel.detached() {
                layer = layer.child(self.menu_panel(
                    panel,
                    cx.weak_entity(),
                    window.window_handle(),
                    false,
                ));
            }
        }
        layer
    }

    fn menu_panel(
        &self,
        panel: &desktop::Panel,
        owner: WeakEntity<Workspace>,
        parent: AnyWindowHandle,
        popup: bool,
    ) -> Stateful<Div> {
        let light = panel.light;
        let current = panel.menu;
        let compact = compact(current);
        let level = panel.level;
        let size = self
            .preference("interface-size", "16")
            .parse::<f32>()
            .unwrap_or(16.)
            .clamp(11., 24.);
        let foreground = rgb(if light { 0x3d3d3d } else { 0xffffff });
        let destructive_fg = rgb(if light { 0xe7000b } else { 0xf87171 });
        let divider = rgb(if light { 0xe1e1e1 } else { 0x464646 });
        let bg = if light { rgb(0xfafafa) } else { rgb(0x1d1d1d) };
        let hovered = if light { rgb(0xdddddd) } else { rgb(0x3d3d3d) };
        let (bg, hovered, divider) = if compact {
            (self.surface(), self.over(), self.edge())
        } else {
            (bg, hovered, divider)
        };
        let gap_owner = owner.clone();
        let mut block = col()
            .id(("thread-context", level))
            .absolute()
            .when(popup, |r| r.inset_0())
            .when(!popup, |r| {
                r.left(panel.local.left())
                    .top(panel.local.top())
                    .w(panel.local.size.width)
                    .max_h(panel.local.size.height)
            })
            .text_size(px(size * 0.875))
            .line_height(px(20.))
            .font_family(MENU_FACE)
            .font_weight(FontWeight::NORMAL)
            .text_color(foreground)
            .bg(bg)
            .py(px(4.))
            .when(compact, |r| {
                r.px(px(4.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(divider)
                    .shadow_lg()
            })
            .overflow_y_scroll()
            .when(level == 0, |r| r.track_scroll(&self.menu_scroll))
            .occlude()
            .on_mouse_move(move |_, _, cx| {
                let _ = gap_owner.update(cx, Self::clear_thread_option);
            })
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .on_click(|_, _, cx| cx.stop_propagation());
        for (index, item) in panel.items.iter().enumerate() {
            if separator(current, index, &panel.items) {
                block = block.child(
                    div()
                        .my(px(if compact { 4. } else { 8. }))
                        .when(compact, |r| r.mx(px(8.)))
                        .h(px(1.))
                        .flex_none()
                        .bg(divider),
                );
            }
            let enabled = self.thread_option_enabled(item);
            let action = match &item.action {
                Act::OnHost(_, action) => action.as_ref(),
                other => other,
            };
            let destructive = matches!(
                action,
                Act::Menu(Menu::ConfirmDelete(_))
                    | Act::Request(Request::Edit(_, Edit::Delete))
                    | Act::DiscardDraft(_)
                    | Act::Menu(Menu::ConfirmSelection(
                        sidebar::selection::Operation::Delete
                    ))
                    | Act::ApplySelection(sidebar::selection::Operation::Delete)
            );
            let has_submenu = submenu(item).is_some();
            let submenu = submenu(item).filter(|_| enabled).map(|m| (m, index));
            let label = item.title.clone();
            let open = level == 0 && submenu.is_some() && self.flyout == submenu;
            let focused = self.menu_navigated
                && self.cursor == index
                && (level == 1 || self.flyout.is_none());
            let action = item.action.clone();
            let item_title = item.title.clone();
            let hover_owner = owner.clone();
            let click_owner = owner.clone();
            block = block.child(
                row()
                    .id(("thread-option", level * 100 + index))
                    .h(px(if compact { 28. } else { 32. }))
                    .w_full()
                    .flex_none()
                    .pl(px(20.))
                    .pr(px(
                        if matches!(current, Menu::Snooze(_) | Menu::CopyThread(_)) {
                            12.
                        } else {
                            20.
                        },
                    ))
                    .gap(px(if matches!(current, Menu::AutoSettle(_)) {
                        12.
                    } else {
                        6.
                    }))
                    .when(compact, |r| r.px(px(8.)).rounded(px(4.)))
                    .when(destructive, |r| r.text_color(destructive_fg))
                    .when(!enabled, |r| r.opacity(0.5).cursor_default())
                    .when(enabled && !self.menu_navigated, |r| {
                        r.hover(move |s| s.bg(hovered))
                    })
                    .when(open || focused, |r| r.bg(hovered))
                    .on_mouse_move(move |_, _, cx| {
                        cx.stop_propagation();
                        let _ = hover_owner.update(cx, |this, cx| {
                            let flyout = if level == 0 { submenu } else { this.flyout };
                            let cursor = if submenu.is_some() { usize::MAX } else { index };
                            if this.flyout != flyout || this.cursor != cursor || this.menu_navigated
                            {
                                this.flyout = flyout;
                                this.cursor = cursor;
                                this.menu_navigated = false;
                                cx.notify();
                            }
                        });
                    })
                    .on_click(move |_, w, cx| {
                        cx.stop_propagation();
                        let activate = |w: &mut Window, cx: &mut App| {
                            let _ = click_owner.update(cx, |this, cx| {
                                if this
                                    .desktop_menu
                                    .panels
                                    .get(level)
                                    .is_none_or(|p| p.menu != current)
                                {
                                    return;
                                }
                                if let Some(pair) = submenu {
                                    this.flyout = Some(pair);
                                    this.cursor = usize::MAX;
                                    cx.notify();
                                } else if enabled {
                                    this.activate_item(&item_title, action.clone(), w, cx);
                                }
                            });
                        };
                        if popup {
                            let _ = parent.update(cx, |_, w, cx| activate(w, cx));
                        } else {
                            activate(w, cx);
                        }
                    })
                    .when(matches!(current, Menu::AutoSettle(_)), |r| {
                        r.child(
                            menu_mark(true)
                                .size(px(16.))
                                .text_color(foreground.opacity(0.72))
                                .opacity(if item.icon == "check" { 1. } else { 0. }),
                        )
                    })
                    .when(show_icon(current, item), |r| {
                        r.child(icon(item.icon).size(px(15.)).text_color(if destructive {
                            destructive_fg
                        } else {
                            self.dim()
                        }))
                    })
                    .child(div().min_w_0().truncate().child(label))
                    .when(!detail(item).is_empty(), |r| {
                        r.child(spacer()).child(
                            div()
                                .flex_none()
                                .text_color(foreground.opacity(0.6))
                                .text_size(px(size * 0.765))
                                .child(detail(item).to_owned()),
                        )
                    })
                    .when(has_submenu, |r| {
                        r.child(spacer()).child(
                            menu_mark(false)
                                .size(px(14.))
                                .text_color(foreground.opacity(0.72)),
                        )
                    }),
            );
        }
        block
    }
}
