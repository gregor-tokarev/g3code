//! Settings are edited by the workspace that owns the project. A device
//! can see more than one copy of a repository, or two unrelated checkouts
//! with identical names and paths. Never route an edit by its display name.
use super::*;
use menus::ScopeProject;

pub(in crate::ui::settings) struct MachineChoice {
    pub host: Option<EntityId>,
    pub project: Option<Id>,
    pub label: String,
    pub detail: String,
    pub glyph: &'static str,
    pub pinned: bool,
    pub can_pin: bool,
    pub enabled: bool,
}

impl Workspace {
    pub(in crate::ui::settings) fn scope_owner<'a>(
        &'a self,
        host: Option<EntityId>,
        cx: &'a App,
    ) -> Option<&'a Workspace> {
        match host {
            None => Some(self),
            Some(id) if id == self.host_id => Some(self),
            Some(id) => self
                .other_hosts(cx)
                .into_iter()
                .find(|(i, _)| *i == id)
                .map(|(_, ws)| ws),
        }
    }

    pub(in crate::ui::settings) fn project_scope_key(&self) -> Option<Id> {
        self.preferences
            .scope
            .map(|id| self.scope_key(self.project_group_id(id)))
    }

    pub(in crate::ui::settings) fn project_for_scope(&self, key: Id) -> Option<Id> {
        if key.is_nil() {
            return self.has_scratch_project().then_some(Id::nil());
        }
        self.state
            .projects
            .iter()
            .find(|p| self.scope_key(p.id) == key)
            .map(|p| self.project_group_id(p.id))
    }

    pub(in crate::ui::settings) fn settings_projects<'a>(
        &'a self,
        cx: &'a App,
    ) -> Vec<(ScopeProject, &'a Workspace, &'a str)> {
        let owners = std::iter::once((None, self))
            .chain(
                self.other_hosts(cx)
                    .into_iter()
                    .map(|(id, ws)| (Some(id), ws)),
            )
            .collect::<Vec<_>>();
        let mut included = HashSet::new();
        let mut rows = Vec::new();
        for &(host, owner) in &owners {
            if host.is_some() && (self.preferences.this_machine || self.machine_only_page()) {
                continue;
            }
            let ids = owner
                .state
                .projects
                .iter()
                .filter(|p| owner.project_group_id(p.id) == p.id)
                .map(|p| p.id)
                .chain(owner.has_scratch_project().then_some(Id::nil()));
            for id in ids {
                let key = owner.scope_key(id);
                if included.insert(key) {
                    // A machine filter limits the rows, not a shared repository's name.
                    let label = owner.group_label_on(id, owners.iter().map(|(_, ws)| *ws));
                    rows.push((ScopeProject { host, id, key }, owner, label));
                }
            }
        }
        rows.sort_by_cached_key(|(_, _, name)| fold(name));
        rows
    }

    pub(in crate::ui::settings) fn machine_only_page(&self) -> bool {
        matches!(self.settings, Some("Providers" | "Tools" | "Diagnostics"))
    }

    pub(in crate::ui::settings) fn open_machine_scope(&mut self, cx: &mut Context<Self>) {
        let group = self.project_scope_key();
        let mut choices = Vec::new();
        for owner in std::iter::once(&*self).chain(self.other_hosts(cx).into_iter().map(|(_, o)| o))
        {
            let project = if let Some(key) = group {
                let Some(id) = owner.project_for_scope(key) else {
                    continue;
                };
                Some(id)
            } else {
                None
            };
            let current = owner.host_id == self.host_id;
            let enabled = current || owner.can_edit_machine();
            let detail = if !enabled {
                "Read only".to_string()
            } else {
                owner
                    .client
                    .endpoint
                    .as_ref()
                    .map(|e| e.label())
                    .unwrap_or_else(|| "This device".into())
            };
            choices.push(MachineChoice {
                host: Some(owner.host_id),
                project,
                label: owner.desktop_host_name(cx),
                detail,
                glyph: owner.machine_glyph(),
                pinned: owner.desktop_pinned(cx),
                can_pin: owner.can_pin_machine(cx),
                enabled,
            });
        }
        choices.sort_by_cached_key(|c| (!c.pinned, fold(&c.label)));
        if !self.machine_only_page() {
            choices.insert(
                0,
                MachineChoice {
                    host: None,
                    project: self.preferences.scope,
                    label: "All environments".into(),
                    detail: String::new(),
                    glyph: "layers",
                    pinned: false,
                    can_pin: false,
                    enabled: true,
                },
            );
        }
        let index = choices
            .iter()
            .position(|c| self.machine_selected(c))
            .unwrap_or(0);
        let options = choices.iter().map(|c| c.label.clone()).collect();
        self.preferences.project_menu.machines = choices;
        self.preferences.picker = Some(Picker {
            key: "machine",
            options,
            index,
            typing: None,
        });
    }

    pub(in crate::ui::settings) fn machine_selected(&self, choice: &MachineChoice) -> bool {
        let current =
            (self.preferences.this_machine || self.machine_only_page()).then_some(self.host_id);
        current == choice.host
    }

    pub(in crate::ui::settings) fn toggle_scope_pin(
        &mut self,
        index: usize,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(choice) = self
            .preferences
            .project_menu
            .machines
            .get(index)
            .filter(|c| c.can_pin)
        else {
            return false;
        };
        let Some(id) = choice.host else { return false };
        if id == self.host_id {
            self.toggle_machine_pin(cx);
        } else if let Some(view) = self.other_host(id, cx) {
            view.update(cx, |other, cx| other.toggle_machine_pin(cx));
        } else {
            return false;
        }
        let pinned = self
            .scope_owner(Some(id), cx)
            .is_some_and(|o| o.desktop_pinned(cx));
        self.preferences.project_menu.machines[index].pinned = pinned;
        cx.notify();
        true
    }

    pub(in crate::ui::settings) fn choose_machine_scope(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(picker) = self.preferences.picker.take() else {
            return;
        };
        let Some(choice) = self.preferences.project_menu.machines.get(picker.index) else {
            return;
        };
        if !choice.enabled || self.machine_selected(choice) {
            self.focus.focus(window, cx);
            return;
        }
        let host = choice.host;
        let project = choice.project;
        let group = self.project_scope_key();
        self.change_settings_scope(
            host.unwrap_or(self.host_id),
            project,
            group,
            host.is_some(),
            window,
            cx,
        );
    }

    pub(in crate::ui::settings) fn choose_project_scope(
        &mut self,
        target: Option<ScopeProject>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.preferences.picker = None;
        self.restore_scope_focus(window, cx);
        let host = target.and_then(|p| p.host).unwrap_or(self.host_id);
        self.change_settings_scope(
            host,
            target.map(|p| p.id),
            target.map(|p| p.key),
            self.preferences.this_machine,
            window,
            cx,
        );
    }

    fn change_settings_scope(
        &mut self,
        host: EntityId,
        project: Option<Id>,
        group: Option<Id>,
        specific: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(page) = self.settings else { return };
        if host != self.host_id
            && let Some(owner) = self.scope_owner(Some(host), cx)
            && !owner.can_edit_machine()
        {
            self.temporary_notice(
                format!(
                    "This connection cannot edit settings on {}.",
                    owner.desktop_host_name(cx)
                ),
                cx,
            );
            return;
        }
        let Some(target) = self.scope_owner(Some(host), cx).filter(|other| {
            (host == self.host_id || other.can_edit_machine() && other.pending.is_none())
                && project.is_none_or(|id| {
                    other.settings_project(id).is_some() && Some(other.scope_key(id)) == group
                })
        }) else {
            self.temporary_notice(
                "This project or machine is no longer available for editing.".into(),
                cx,
            );
            return;
        };
        if target.host_id == self.host_id {
            if self.preferences.this_machine != specific || self.preferences.scope != project {
                self.flush_scoped_inputs(window, cx);
            }
            self.preferences.this_machine = specific;
            self.select_scope(project);
            self.focus.focus(window, cx);
            return;
        }
        let Some(view) = self.other_host(host, cx) else {
            return;
        };
        let origin = self.preferences.scope_origin.unwrap_or(self.host_id);
        self.save_draft();
        self.remember_panels();
        self.dismiss_settings(window, cx);
        self.activate_other(&view, window, cx);
        // Release the outgoing workspace before the new page reads the list
        // of open connections, which includes the outgoing workspace.
        window.defer(cx, move |window, cx| {
            view.update(cx, |other, cx| {
                if !other.is_foreground(cx) || !other.connected_host() || !other.can_edit_machine()
                {
                    return;
                }
                other.act(Act::Settings(page), window, cx);
                other.preferences.scope_origin = (other.host_id != origin).then_some(origin);
                other.preferences.this_machine = specific;
                other.select_scope(project);
                other.scroll_section_tab(page, window);
                cx.notify();
            });
        });
    }

    pub(in crate::ui::settings) fn close_scoped_settings(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let origin = self.preferences.scope_origin.take();
        self.dismiss_settings(window, cx);
        if let Some(view) = origin.and_then(|id| self.other_host(id, cx)) {
            self.activate_other(&view, window, cx);
        }
    }
}
