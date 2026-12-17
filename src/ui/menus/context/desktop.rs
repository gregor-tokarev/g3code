use super::*;

// A menu that fits in the client can be painted with the rest of the frame.
// X11 menus may also extend past a window edge. Keep ownership, keyboard
// navigation and actions on the main window in both cases.
#[derive(Clone, Copy, PartialEq)]
struct Surface {
    menu: Menu,
    bounds: Bounds<Pixels>,
    level: usize,
}

struct NativeMenu {
    workspace: WeakEntity<Workspace>,
    parent: AnyWindowHandle,
    surface: Surface,
}

impl Render for NativeMenu {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(owner) = self.workspace.upgrade() else {
            return div();
        };
        let workspace = owner.read(cx);
        let Some(panel) = workspace.desktop_menu.panel(self.surface) else {
            return div();
        };
        div().size_full().child(workspace.menu_panel(
            panel,
            self.workspace.clone(),
            self.parent,
            true,
        ))
    }
}

pub(super) struct Panel {
    pub(super) menu: Menu,
    pub(super) items: Vec<Item>,
    pub(super) level: usize,
    pub(super) local: Bounds<Pixels>,
    pub(super) light: bool,
    surface: Option<Surface>,
    handle: Option<WindowHandle<NativeMenu>>,
}

impl Panel {
    pub(super) fn detached(&self) -> bool {
        self.handle.is_some()
    }
}

#[derive(Default)]
pub(in crate::ui) struct DesktopMenu {
    pub(super) panels: Vec<Panel>,
    pub(in crate::ui) focused_hint: Option<Id>,
}

impl DesktopMenu {
    pub(in crate::ui) fn open(&self) -> bool {
        !self.panels.is_empty()
    }

    fn panel(&self, surface: Surface) -> Option<&Panel> {
        self.panels
            .get(surface.level)
            .filter(|p| p.surface == Some(surface))
    }
}

impl Workspace {
    pub(in crate::ui) fn update_desktop_menu(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.menu.is_none() {
            self.desktop_menu.focused_hint = self
                .area_focus
                .rows
                .focused_thread(window)
                .filter(|_| window.last_input_was_keyboard());
        }
        let mut previous = std::mem::take(&mut self.desktop_menu.panels);
        let origin = previous.first().and_then(|p| match p.menu {
            Menu::Thread(id) => Some(id),
            _ => None,
        });
        self.restore_thread_hover(origin, window, cx);
        if let Some(
            menu @ (Menu::Thread(_)
            | Menu::Title(_)
            | Menu::Header(_)
            | Menu::CopyThread(_)
            | Menu::AutoSettle(_)),
        ) = self.menu
        {
            let mut panels = self.desktop_panels(menu, window, cx);
            for p in &mut panels {
                if let Some(surface) = p.surface {
                    if let Some(old) = previous
                        .get_mut(p.level)
                        .filter(|old| old.surface == Some(surface))
                    {
                        p.handle = old.handle.take();
                    } else {
                        self.open_menu_surface(surface, window, cx);
                    }
                }
            }
            self.desktop_menu.panels = panels;
        }
        for handle in previous.into_iter().filter_map(|p| p.handle) {
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_, w, _| w.remove_window());
            });
        }
    }

    fn desktop_panels(&self, menu: Menu, window: &Window, cx: &App) -> Vec<Panel> {
        let mut panels = Vec::with_capacity(2);
        let light = if cfg!(target_os = "linux") {
            settings::system_light(window)
        } else {
            self.state.options.light
        };
        let client = Bounds::new(window.bounds().origin, window.viewport_size());
        let screen = if cfg!(target_os = "linux") {
            window.display(cx).map_or(client, |d| d.visible_bounds())
        } else {
            client
        };
        let mut origin = client.origin + self.menu_anchor;
        let mut current = menu;
        let mut previous_left = origin.x;
        for level in 0..2 {
            let items = self.items_for(current, cx);
            let width = match current {
                Menu::AutoSettle(_) => 168.,
                Menu::Snooze(_) | Menu::CopyThread(_) => {
                    self.thread_flyout_width(current, &items, cx)
                }
                _ => {
                    self.thread_flyout_width(current, &items, cx)
                        + if items.iter().any(|i| submenu(i).is_some()) {
                            32.
                        } else {
                            0.
                        }
                }
            };
            let offset = |count: usize| {
                // Include a separator attached to the destination row.
                // Each divider occupies one pixel plus eight on each side.
                let gaps = items
                    .iter()
                    .take(count + 1)
                    .skip(1)
                    .filter(|i| separator(&i.title))
                    .count();
                px(count as f32 * 32. + gaps as f32 * 17.)
            };
            let extent = size(px(width), px(8.) + offset(items.len())).min(&screen.size);
            if level == 1 && origin.x + extent.width > screen.right() {
                origin.x = previous_left - extent.width;
            }
            if level == 0
                && origin.y + extent.height > screen.bottom()
                && origin.y - extent.height >= screen.top()
            {
                origin.y -= extent.height;
            }
            origin.x = origin.x.clamp(screen.left(), screen.right() - extent.width);
            origin.y = origin
                .y
                .clamp(screen.top(), screen.bottom() - extent.height);
            let bounds = Bounds::new(origin, extent);
            let inside = bounds.left() >= client.left()
                && bounds.top() >= client.top()
                && bounds.right() <= client.right()
                && bounds.bottom() <= client.bottom();
            let surface = (!inside).then_some(Surface {
                menu: current,
                bounds,
                level,
            });
            // A failed/pending popup still exposes every command in a scrollable list.
            let mut local = Bounds::new(origin - client.origin, extent.min(&client.size));
            local.origin.x = local
                .origin
                .x
                .clamp(px(0.), client.size.width - local.size.width);
            local.origin.y = local
                .origin
                .y
                .clamp(px(0.), client.size.height - local.size.height);
            let child = self.flyout.filter(|(m, i)| {
                level == 0
                    && items.get(*i).is_some_and(|item| {
                        submenu(item) == Some(*m) && self.thread_option_enabled(item)
                    })
            });
            if let Some((_, i)) = child {
                previous_left = origin.x;
                origin.x += extent.width;
                origin.y += offset(i) + self.menu_scroll.offset().y;
            }
            panels.push(Panel {
                menu: current,
                items,
                level,
                local,
                light,
                surface,
                handle: None,
            });
            let Some((next, _)) = child else {
                break;
            };
            current = next;
        }
        panels
    }

    fn open_menu_surface(&self, surface: Surface, window: &Window, cx: &mut Context<Self>) {
        let mut frame = surface.bounds;
        // gpui-fast's X11 backend adds two device pixels to CreateWindow's x.
        frame.origin.x -= raw_px(2. / window.scale_factor());
        let workspace = cx.weak_entity();
        let parent = window.window_handle();
        let opening = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(frame)),
                kind: WindowKind::PopUp,
                titlebar: None,
                focus: false,
                is_resizable: false,
                is_minimizable: false,
                app_id: Some("dev.g3code.Desktop".into()),
                ..Default::default()
            },
            move |window, cx| {
                cx.new(|cx| {
                    if let Some(owner) = workspace.upgrade() {
                        cx.observe_in(&owner, window, |_, _, _, cx| cx.notify())
                            .detach();
                        cx.observe_release_in(&owner, window, |_, _, w, _| w.remove_window())
                            .detach();
                    }
                    NativeMenu {
                        workspace,
                        parent,
                        surface,
                    }
                })
            },
        );
        cx.spawn(async move |owner, cx| {
            let Ok(handle) = opening.await else {
                return;
            };
            // The user may have pressed Escape or entered a different submenu
            // while the compositor was preparing the first frame.
            let installed = owner
                .update(cx, |this, cx| {
                    let Some(p) = this
                        .desktop_menu
                        .panels
                        .get_mut(surface.level)
                        .filter(|p| p.surface == Some(surface) && p.handle.is_none())
                    else {
                        return false;
                    };
                    p.handle = Some(handle);
                    cx.notify();
                    true
                })
                .unwrap_or(false);
            if !installed {
                let _ = handle.update(cx, |_, w, _| w.remove_window());
            }
        })
        .detach();
    }
}
