//! Carry the navigation stack, never a draft or a filesystem path, across
//! the environment step in Add project. Escape returns to the original host.
use super::*;

pub(in crate::ui) struct ProjectReturn {
    host: EntityId,
    stack: Vec<(Menu, String)>,
    // Settings can already be displaying a different host from the chat.
    settings: Option<(bool, Option<EntityId>)>,
}

impl Workspace {
    pub(in crate::ui) fn route_project_action(
        &mut self,
        action: &mut Act,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Act::HostAdd(id) = *action {
            self.choose_project_host(id, window, cx);
            return true;
        }
        if matches!(action, Act::Menu(Menu::AddProject))
            && !matches!(
                self.menu,
                Some(Menu::ProjectHosts | Menu::Field(Field::Create))
            )
        {
            if self
                .other_hosts(cx)
                .iter()
                .any(|(_, owner)| owner.can_open_projects())
            {
                *action = Act::Menu(Menu::ProjectHosts);
            } else if !self.can_open_projects() {
                self.temporary_notice("Adding a project requires a connected machine with file read and thread operation permissions.".into(), cx);
                return true;
            }
        }
        if matches!(
            action,
            Act::Menu(Menu::ProjectHosts | Menu::Field(Field::Create))
        ) && self.menu != Some(Menu::AddProject)
        {
            // Keep the list stable as pins change. Reorder the next time it opens.
            self.project_sources.hosts.clear();
            self.project_sources.hosts = self
                .project_hosts(false, cx)
                .iter()
                .map(|h| h.host_id)
                .collect();
        }
        if matches!(action, Act::Menu(Menu::Field(Field::Create)))
            && self.menu == Some(Menu::Palette)
            && let Some(owner) = self
                .project_hosts(true, cx)
                .into_iter()
                .min_by_key(|h| (h.client.remote, h.desktop_host_name(cx).to_lowercase()))
            && owner.host_id != self.host_id
        {
            self.choose_project_host(owner.host_id, window, cx);
            return true;
        }
        if matches!(
            action,
            Act::Menu(Menu::Field(Field::Create | Field::Clone(_)))
        ) && !self.can_create_projects()
        {
            self.temporary_notice(
                "Creating or cloning a project requires file write and Git permissions.".into(),
                cx,
            );
            return true;
        }
        if self.project_return.is_some() {
            let back = matches!(action, Act::MenuBack) && self.back_menu.len() == 1;
            if (back || matches!(action, Act::Dismiss))
                && self.return_from_project_picker(back, window, cx)
            {
                return true;
            }
            if !matches!(
                action,
                Act::MenuBack | Act::Menu(_) | Act::TogglePublish | Act::Submit | Act::Browse(_)
            ) {
                self.project_return = None;
            }
        }
        false
    }

    pub(in crate::ui) fn project_hosts<'a>(&'a self, creating: bool, cx: &'a App) -> Vec<&'a Self> {
        let mut hosts = std::iter::once(self)
            .chain(self.other_hosts(cx).into_iter().map(|(_, other)| other))
            .filter(|owner| {
                if creating {
                    owner.can_create_projects()
                } else {
                    owner.can_open_projects()
                }
            })
            .collect::<Vec<_>>();
        hosts.sort_by_cached_key(|owner| {
            (
                self.project_sources
                    .hosts
                    .iter()
                    .position(|host| *host == owner.host_id)
                    .unwrap_or(usize::MAX),
                !owner.desktop_pinned(cx),
                owner.client.remote,
                owner.desktop_host_name(cx).to_lowercase(),
            )
        });
        hosts
    }

    pub(in crate::ui) fn project_host_detail(&self) -> String {
        if self.client.remote {
            self.state.environment_id.to_string()
        } else {
            "This device".into()
        }
    }

    pub(in crate::ui) fn toggle_project_host_pin(
        &mut self,
        host: EntityId,
        cx: &mut Context<Self>,
    ) {
        if host == self.host_id {
            self.toggle_machine_pin(cx);
        } else if let Some(view) = self.other_host(host, cx) {
            view.update(cx, |other, cx| other.toggle_machine_pin(cx));
        }
        cx.notify();
    }

    fn choose_project_host(&mut self, id: EntityId, window: &mut Window, cx: &mut Context<Self>) {
        let from_palette = self.menu == Some(Menu::Palette);
        let creating = from_palette || self.menu == Some(Menu::Field(Field::Create));
        if !(creating || self.menu == Some(Menu::ProjectHosts)) || self.project_submission_pending()
        {
            return;
        }
        if id == self.host_id && self.can_open_projects() {
            if creating {
                self.query.update(cx, |q, cx| q.focus(window, cx));
            } else {
                self.act(Act::Menu(Menu::AddProject), window, cx);
            }
            return;
        }
        let Some(view) = self.other_host(id, cx).filter(|v| {
            let o = v.read(cx);
            o.can_open_projects()
                && (!creating || o.can_create_projects())
                && o.pending.is_none()
                && o.settings.is_none()
                && !o.project_submission_pending()
        }) else {
            self.temporary_notice("That environment is no longer available.".into(), cx);
            return;
        };
        let mut query = self.query.read(cx).value().to_string();
        let from_sources = creating
            && !from_palette
            && matches!(self.back_menu.last(), Some((Menu::AddProject, _)));
        if from_sources {
            self.back_menu.pop();
        }
        if from_palette || !creating {
            self.back_menu.push((
                if from_palette {
                    Menu::Palette
                } else {
                    Menu::ProjectHosts
                },
                std::mem::take(&mut query),
            ));
        }
        let source = self.project_return.take().unwrap_or_else(|| ProjectReturn {
            host: self.host_id,
            stack: std::mem::take(&mut self.back_menu),
            settings: (self.settings == Some("Projects"))
                .then_some((self.preferences.this_machine, self.preferences.scope_origin)),
        });
        let order = std::mem::take(&mut self.project_sources.hosts);
        self.back_menu.clear();
        self.save_draft();
        self.remember_panels();
        if self.settings.is_some() {
            self.dismiss_settings(window, cx);
        }
        self.activate_other(&view, window, cx);
        window.defer(cx, move |window, cx| {
            view.update(cx, |other, cx| {
                if !other.is_foreground(cx) {
                    return;
                }
                let home = source.host == other.host_id;
                if let Some((specific, origin)) = source.settings
                    && other.can_edit_machine()
                {
                    other.act(Act::Settings("Projects"), window, cx);
                    other.preferences.this_machine = home && specific;
                    other.preferences.scope_origin = if home { origin } else { Some(source.host) };
                }
                // The top entry is a marker for crossing back to the original
                // window. Keep earlier commands and their filters on that host.
                other.back_menu = if home {
                    source.stack
                } else {
                    let marker = source.stack.last().cloned().into_iter().collect();
                    other.project_return = Some(source);
                    marker
                };
                if !other.can_open_projects() || creating && !other.can_create_projects() {
                    other.return_from_project_picker(true, window, cx);
                    return;
                }
                if from_sources {
                    other.back_menu.push((Menu::AddProject, String::new()));
                }
                other.project_sources.hosts = order;
                other.project_sources.source_filter.clear();
                if creating {
                    // Reopening the form resets the optional publish checkbox.
                    // The account and projects directory belong to the destination.
                    other.open_menu(Menu::Field(Field::Create), None, query, window, cx);
                    // InputState emits Change after the text has been restored.
                    // Keep Enter on the selected machine, never on Create.
                    cx.defer_in(window, move |ws, _, cx| {
                        if !from_palette
                            && ws.menu == Some(Menu::Field(Field::Create))
                            && let Some(index) = ws.items(cx).iter().position(
                                |item| matches!(item.action, Act::HostAdd(id) if id == ws.host_id),
                            )
                        {
                            ws.cursor = index;
                            ws.menu_navigated = true;
                            ws.menu_scroll.scroll_to_item(index.saturating_sub(1));
                            cx.notify();
                        }
                    });
                } else {
                    other.show_menu(Menu::AddProject, window, cx);
                }
                cx.notify();
            })
        });
    }

    fn return_from_project_picker(
        &mut self,
        back: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(source) = self.project_return.take() else {
            return false;
        };
        let Some(view) = self.other_host(source.host, cx) else {
            return false;
        };
        self.back_menu.clear();
        let order = std::mem::take(&mut self.project_sources.hosts);
        self.project_sources.source_filter.clear();
        if self.settings.is_some() {
            self.dismiss_settings(window, cx);
        }
        self.activate_other(&view, window, cx);
        window.defer(cx, move |window, cx| {
            view.update(cx, |original, cx| {
                if !original.is_foreground(cx) {
                    return;
                }
                if let Some((specific, origin)) = source.settings {
                    original.act(Act::Settings("Projects"), window, cx);
                    original.preferences.this_machine = specific;
                    original.preferences.scope_origin = origin;
                }
                if back {
                    original.back_menu = source.stack;
                    original.project_sources.hosts = order;
                    if let Some((menu, query)) = original.back_menu.pop() {
                        original.open_menu(menu, None, query, window, cx);
                    }
                }
                cx.notify();
            })
        });
        true
    }
}
