use super::*;

const RULES: [&str; 4] = [
    "Use global default",
    "Group by repository",
    "Group by repository path",
    "Keep separate",
];

impl Workspace {
    fn default_grouping(&self) -> &'static str {
        if self.pref_on("project-grouping", true) {
            RULES[1]
        } else {
            RULES[3]
        }
    }

    pub(in crate::ui) fn project_group_key<'a>(
        &self,
        project: &'a Project,
    ) -> Option<(&'a str, &'a str)> {
        let repo = project.repository.as_ref()?;
        let rule = self.preference(
            &format!("project.grouping.{}", project.id),
            self.default_grouping(),
        );
        if rule == RULES[3] {
            return None;
        }
        let path = if rule == RULES[2] {
            repo.relative_path.as_str()
        } else {
            ""
        };
        Some((&repo.key, path))
    }

    pub(in crate::ui) fn project_group_id(&self, id: Id) -> Id {
        let Some(key) = self
            .state
            .projects
            .iter()
            .find(|p| p.id == id)
            .and_then(|p| self.project_group_key(p))
        else {
            return id;
        };
        self.state
            .projects
            .iter()
            .filter(|p| self.project_group_key(p) == Some(key))
            .min_by_key(|p| {
                p.repository
                    .as_ref()
                    .is_some_and(|r| !r.relative_path.is_empty())
            })
            .map_or(id, |p| p.id)
    }

    pub(in crate::ui) fn project_members(&self, id: Id) -> Vec<Id> {
        let Some(key) = self
            .state
            .projects
            .iter()
            .find(|p| p.id == id)
            .and_then(|p| self.project_group_key(p))
        else {
            return vec![id];
        };
        self.state
            .projects
            .iter()
            .filter(|p| self.project_group_key(p) == Some(key))
            .map(|p| p.id)
            .collect()
    }

    pub(super) fn settings_checkout_ids(&self, id: Id) -> Vec<Id> {
        if self.preferences.checkout_only {
            vec![id]
        } else {
            self.project_members(id)
        }
    }

    pub(super) fn checkout_name(&self, id: Id) -> String {
        self.state
            .projects
            .iter()
            .find(|p| p.id == id)
            .and_then(|p| p.path.file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.project_name(Some(id)))
    }

    pub(super) fn open_checkout_menu(&mut self) {
        let Some(selected) = self.preferences.scope else {
            return;
        };
        let mut ids = vec![None];
        let mut options = vec!["All checkouts".to_owned()];
        let mut details = HashMap::new();
        let mut index = 0;
        for id in self.project_members(selected) {
            if let Some(p) = self.settings_project(id) {
                if selected == id && self.preferences.checkout_only {
                    index = ids.len();
                }
                ids.push(Some(id));
                options.push(self.checkout_name(id));
                details.insert(id, p.path.display().to_string());
            }
        }
        self.preferences.project_menu.details = details;
        self.preferences.project_menu.search = None;
        self.preferences.scope_ids = ids;
        self.preferences.picker = Some(Picker {
            key: "checkout",
            options,
            index,
            typing: None,
        });
    }

    pub(super) fn select_checkout(&mut self) {
        let Some(picker) = self.preferences.picker.take() else {
            return;
        };
        let Some(&next) = self.preferences.scope_ids.get(picker.index) else {
            return;
        };
        let Some(previous) = self.preferences.scope else {
            return;
        };
        if next.is_some_and(|id| !self.project_members(previous).contains(&id)) {
            return;
        }
        self.select_scope(Some(
            next.unwrap_or_else(|| self.project_group_id(previous)),
        ));
        self.preferences.checkout_only = next.is_some();
        if next.is_some() {
            self.preferences.this_machine = true;
        }
    }

    pub(in crate::ui) fn group_label(&self, id: Id) -> &str {
        self.group_label_on(id, std::iter::once(self))
    }

    pub(in crate::ui) fn group_label_on<'a>(
        &'a self,
        id: Id,
        owners: impl Iterator<Item = &'a Workspace>,
    ) -> &'a str {
        let primary = self.project_group_id(id);
        let Some(first) = self.state.projects.iter().find(|p| p.id == primary) else {
            return self.scratch_project_name();
        };
        if let Some(key) = self.project_group_key(first)
            && let Some(repo) = &first.repository
        {
            let mut different = false;
            let mut custom = None;
            let mut conflict = false;
            let mut count = 0;
            for p in owners.flat_map(|owner| {
                owner
                    .state
                    .projects
                    .iter()
                    .filter(move |p| owner.project_group_key(p) == Some(key))
            }) {
                count += 1;
                different |= p.name != first.name;
                if p.path
                    .file_name()
                    .is_some_and(|part| part != p.name.as_str())
                    && (!key.1.is_empty()
                        || p.repository
                            .as_ref()
                            .is_some_and(|r| r.relative_path.is_empty()))
                {
                    conflict |= custom.is_some_and(|s| s != p.name.as_str());
                    custom = Some(p.name.as_str());
                }
            }
            if !conflict && let Some(name) = custom {
                return name;
            }
            // When multiple checkouts share the repository's default folder
            // name, include its owner to disambiguate similarly named repos.
            if count > 1
                && (different || repo.label.rsplit('/').next() == Some(first.name.as_str()))
            {
                return &repo.label;
            }
        }
        &first.name
    }

    pub(super) fn set_grouping(&mut self, selection: &str) {
        let Some(ChoiceTarget::Checkout(id)) = self.preferences.choice_target.take() else {
            return;
        };
        if !RULES.contains(&selection) || self.settings_project(id).is_none() {
            return;
        }
        let prior_group = self
            .preferences
            .scope
            .map(|scope| self.project_group_id(scope));
        let checkout = self.preferences.checkout_only;
        let prior_count = self.project_members(id).len();
        let key = format!("project.grouping.{id}");
        if selection == RULES[0] {
            self.state.options.preferences.remove(&key);
        } else {
            self.state
                .options
                .preferences
                .insert(key, selection.to_owned());
        }
        if let Some(selected) = self.preferences.scope {
            let next = self.project_group_id(selected);
            if prior_group != Some(next)
                || (checkout && prior_count != self.project_members(selected).len())
            {
                // A checkout can leave and rejoin its group. Keep its explicit
                // selection even while the singleton scope hides the picker.
                self.select_scope(Some(if checkout { selected } else { next }));
                self.preferences.checkout_only = checkout;
            }
        }
        self.normalize_project_filters();
        self.save_sidebar_preferences();
    }

    pub(super) fn checkout_section(&self, id: Id, cx: &Context<Self>) -> Div {
        let mut rows = vec![small().px(self.settings_inset()).py(px(10.)).line_height(px(16.))
            .text_color(self.dim())
            .child("Grouping rule decides how each checkout joins project groups in the sidebar. Changing it can move a checkout to a different project.")];
        let checkouts = self.settings_checkout_ids(id);
        for &member in &checkouts {
            let Some(project) = self.settings_project(member) else {
                continue;
            };
            let default = format!("Default ({})", self.default_grouping());
            let current = self.preference(&format!("project.grouping.{member}"), &default);
            let width = if self.preferences.stacked {
                self.preferences.row_width - if checkouts.len() > 1 { 86. } else { 0. }
            } else {
                288.
            };
            let controls = row()
                .gap(px(8.))
                .child(self.choice_for(
                    ("checkout-rule", Some(ChoiceTarget::Checkout(member))),
                    current,
                    &RULES,
                    width,
                    cx,
                ))
                .when(checkouts.len() > 1, |row| {
                    row.child(self.remove_checkout_button(member, cx))
                });
            rows.push(self.settings_row(
                self.machine().to_string(),
                project.path.display().to_string(),
                controls,
            ));
        }
        self.section("Checkouts", rows).mt(px(-8.))
    }
}
