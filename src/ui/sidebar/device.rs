//! Device preferences follow the window between environments. Save the
//! original display settings separately so full updates to older servers
//! never overwrite their own choices with the foreground device's layout.
use super::*;
use std::collections::BTreeMap;
use std::{cell::RefCell, rc::Rc};

#[derive(Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct DeviceState {
    preferences: Option<SidebarOptions>,
    overrides: BTreeMap<String, BTreeMap<String, String>>,
    collapsed_projects: HashSet<Id>,
    local_folders_migrated: bool,
    toggles: Vec<(Section, Id)>,
    project_order: Vec<Id>,
    hidden_environments: HashSet<String>,
    project_filter: Option<Vec<Id>>,
    load_balancing: bool,
    load_weights: BTreeMap<String, u8>,
    #[serde(skip)]
    dir: PathBuf,
    #[serde(skip)]
    revision: u64,
}

pub(in crate::ui) fn is_display_key(key: &str) -> bool {
    matches!(
        key,
        "group"
            | "boring-sidebar-multiline"
            | "group-color-background"
            | "thread-popout-windows"
            | "broadcast-mode"
            | "notifications"
            | "notifications-only-when-needed"
            | "toasts"
            | "project-grouping"
            | "project-order"
            | "working"
            | "navigation"
            | layout::PREF
    ) || key.starts_with("sidebar-expanded.")
        || key.starts_with("nav.")
}

#[derive(Default, serde::Serialize, serde::Deserialize, Clone)]
#[serde(default)]
pub(in crate::ui) struct SidebarOptions {
    group_by_project: bool,
    hide_working: bool,
    sort_projects_by_name: bool,
    hide_navigation: bool,
    // None marks a device that still needs its first local import. An
    // untrusted server cannot turn on system alerts for this device.
    system_notifications: Option<bool>,
    in_app_notifications: bool,
    values: BTreeMap<String, String>,
}

impl SidebarOptions {
    fn read(o: &Options) -> Self {
        Self {
            group_by_project: o.group_by_project,
            hide_working: o.hide_working,
            sort_projects_by_name: o.sort_projects_by_name,
            hide_navigation: o.hide_navigation,
            system_notifications: Some(o.system_notifications),
            in_app_notifications: o.in_app_notifications,
            values: o
                .preferences
                .iter()
                .filter(|(k, _)| is_display_key(k) || k.starts_with("project.grouping."))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
        }
    }
    pub(in crate::ui) fn apply(&self, o: &mut Options) {
        o.group_by_project = self.group_by_project;
        o.hide_working = self.hide_working;
        o.sort_projects_by_name = self.sort_projects_by_name;
        o.hide_navigation = self.hide_navigation;
        o.system_notifications = self.system_notifications.unwrap_or(false);
        o.in_app_notifications = self.in_app_notifications;
        o.preferences
            .retain(|k, _| !is_display_key(k) && !k.starts_with("project.grouping."));
        o.preferences.extend(
            self.values
                .iter()
                .filter(|(k, _)| is_display_key(k) || k.starts_with("project.grouping."))
                .map(|(k, v)| (k.clone(), v.clone())),
        );
    }
}

#[derive(Clone)]
pub(in crate::ui) struct DeviceSidebar(Rc<RefCell<DeviceState>>);
impl Global for DeviceSidebar {}

impl DeviceSidebar {
    pub(in crate::ui) fn apply(&self, key: &str, options: &mut Options) {
        let state = self.0.borrow();
        state
            .preferences
            .as_ref()
            .unwrap_or(&SidebarOptions::default())
            .apply(options);
        if let Some(rules) = state.overrides.get(key) {
            options.preferences.extend(
                rules
                    .iter()
                    .filter(|(k, _)| k.starts_with("project.grouping."))
                    .map(|(k, v)| (k.clone(), v.clone())),
            );
        }
    }

    fn store(&self, key: &str, mut preferences: SidebarOptions) -> anyhow::Result<()> {
        {
            let mut state = self.0.borrow_mut();
            let rules = preferences
                .values
                .extract_if(.., |k, _| k.starts_with("project.grouping."))
                .collect::<BTreeMap<_, _>>();
            if rules.is_empty() {
                state.overrides.remove(key);
            } else {
                state.overrides.insert(key.to_owned(), rules);
            }
            state.preferences = Some(preferences);
            state.revision += 1;
        }
        self.save()
    }

    pub(super) fn project_expanded(&self, key: Id) -> bool {
        !self.0.borrow().collapsed_projects.contains(&key)
    }

    pub(super) fn toggle_project(&self, key: Id) -> anyhow::Result<()> {
        {
            let mut state = self.0.borrow_mut();
            if !state.collapsed_projects.remove(&key) {
                state.collapsed_projects.insert(key);
            }
            state.revision += 1;
        }
        self.save()
    }

    pub(in crate::ui) fn load(dir: &std::path::Path) -> Self {
        let mut state: DeviceState = std::fs::read(dir.join("sidebar.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        state.dir = dir.to_owned();
        Self(Rc::new(RefCell::new(state)))
    }

    fn save(&self) -> anyhow::Result<()> {
        let state = self.0.borrow();
        std::fs::create_dir_all(&state.dir)?;
        let file = tempfile::NamedTempFile::new_in(&state.dir)?;
        serde_json::to_writer(file.as_file(), &*state)?;
        file.persist(state.dir.join("sidebar.json"))?;
        Ok(())
    }

    pub(in crate::ui) fn revision(&self) -> u64 {
        self.0.borrow().revision
    }

    pub(in crate::ui) fn enabled(&self, key: &str) -> bool {
        self.0
            .borrow()
            .preferences
            .as_ref()
            .and_then(|s| s.values.get(key))
            .is_some_and(|v| v == "true")
    }

    pub(in crate::ui) fn load_balancing(&self) -> bool {
        self.0.borrow().load_balancing
    }

    pub(in crate::ui) fn load_weight(&self, key: &str) -> u8 {
        self.0
            .borrow()
            .load_weights
            .get(key)
            .copied()
            .filter(|w| matches!(w, 0 | 25 | 100))
            .unwrap_or(50)
    }

    // A failed write must never silently enable routing or discard a
    // manual-only restriction for the remainder of the session.
    pub(in crate::ui) fn save_balancing(
        &self,
        enabled: bool,
        weight: Option<(String, u8)>,
    ) -> anyhow::Result<()> {
        let (old_enabled, old_weights) = {
            let mut state = self.0.borrow_mut();
            let old = (state.load_balancing, state.load_weights.clone());
            state.load_balancing = enabled;
            if let Some((key, weight)) = weight {
                if weight == 50 {
                    state.load_weights.remove(&key);
                } else {
                    state.load_weights.insert(key, weight);
                }
            }
            old
        };
        if let Err(error) = self.save() {
            let mut state = self.0.borrow_mut();
            state.load_balancing = old_enabled;
            state.load_weights = old_weights;
            return Err(error);
        }
        Ok(())
    }

    pub(in crate::ui) fn visible(&self, key: &str) -> bool {
        !self.0.borrow().hidden_environments.contains(key)
    }

    pub(in crate::ui) fn filter(&self) -> Option<Vec<Id>> {
        self.0.borrow().project_filter.clone()
    }

    pub(in crate::ui) fn save_filter(&self, filter: &[Id]) -> anyhow::Result<()> {
        {
            let mut state = self.0.borrow_mut();
            state.project_filter = Some(filter.to_vec());
            state.revision += 1;
        }
        self.save()
    }

    pub(in crate::ui) fn set_visible(&self, keys: &[String], visible: bool) {
        let mut state = self.0.borrow_mut();
        if visible {
            for key in keys {
                state.hidden_environments.remove(key);
            }
        } else {
            state.hidden_environments.extend(keys.iter().cloned());
        }
    }

    pub(in crate::ui) fn manual_ranks(&self) -> HashMap<Id, usize> {
        self.0
            .borrow()
            .project_order
            .iter()
            .copied()
            .enumerate()
            .map(|(i, id)| (id, i))
            .collect()
    }

    pub(super) fn move_folder(&self, displayed: &[Id], from: Id, to: Id) -> anyhow::Result<()> {
        // Retain the slots of hidden projects and disconnected machines.
        let mut order = self.0.borrow().project_order.clone();
        let mut seen: HashSet<_> = order.iter().copied().collect();
        order.extend(displayed.iter().copied().filter(|id| seen.insert(*id)));
        let visible: HashSet<_> = displayed.iter().copied().collect();
        let (Some(i), Some(j)) = (
            displayed.iter().position(|id| *id == from),
            displayed.iter().position(|id| *id == to),
        ) else {
            return Ok(());
        };
        let mut moved = displayed.to_vec();
        moved.remove(i);
        moved.insert(j, from);
        for (slot, id) in order
            .iter_mut()
            .filter(|id| visible.contains(id))
            .zip(moved)
        {
            *slot = id;
        }
        {
            let mut state = self.0.borrow_mut();
            state.project_order = order;
            state.revision += 1;
        }
        self.save()
    }

    fn key(section: Section, id: Id) -> (Section, Id) {
        (
            if section == Section::Pinned {
                Section::Active
            } else {
                section
            },
            id,
        )
    }

    pub(super) fn collapsed(&self, section: Section, id: Id) -> bool {
        let parked = matches!(section, Section::Snoozed | Section::Settled);
        parked != self.0.borrow().toggles.contains(&Self::key(section, id))
    }

    pub(super) fn toggle(&self, section: Section, id: Id) -> anyhow::Result<()> {
        let key = Self::key(section, id);
        {
            let mut state = self.0.borrow_mut();
            state.revision += 1;
            if let Some(index) = state.toggles.iter().position(|entry| *entry == key) {
                state.toggles.remove(index);
            } else {
                state.toggles.push(key);
                if state.toggles.len() > 200 {
                    state.toggles.remove(0);
                }
            }
        }
        self.save()
    }
}

impl Workspace {
    // Legacy profiles store folder expansion on the local server and key
    // manual order by checkout. Import once, after grouping rules are loaded.
    pub(in crate::ui) fn migrate_local_folders(&mut self) {
        if self.client.remote
            || self.client.chooser
            || self.device_sidebar.0.borrow().local_folders_migrated
        {
            return;
        }
        {
            let mut state = self.device_sidebar.0.borrow_mut();
            let mut seen = HashSet::new();
            for id in &mut state.project_order {
                *id = self.scope_key(*id);
            }
            state.project_order.retain(|id| seen.insert(*id));
            for (k, v) in &self.state.options.preferences {
                if v == "false"
                    && let Some(id) = k
                        .strip_prefix("sidebar-project-expanded.")
                        .and_then(|s| s.parse::<Id>().ok())
                {
                    state.collapsed_projects.insert(self.scope_key(id));
                }
            }
            state.local_folders_migrated = true;
        }
        if let Err(e) = self.device_sidebar.save() {
            self.toast = Some(format!("Could not migrate sidebar folders. {e}"));
        }
    }

    pub(in crate::ui) fn receive_sidebar_preferences(&mut self, options: &mut Options) {
        self.host_sidebar = SidebarOptions::read(options);
        if !self.client.remote && !self.client.chooser {
            let prior = self.device_sidebar.0.borrow().preferences.clone();
            let result = match prior {
                None => self
                    .device_sidebar
                    .store(&self.environment_key, self.host_sidebar.clone()),
                Some(mut saved) if saved.system_notifications.is_none() => {
                    saved.system_notifications = self.host_sidebar.system_notifications;
                    saved.in_app_notifications = self.host_sidebar.in_app_notifications;
                    for key in ["notifications", "toasts", "notifications-only-when-needed"] {
                        if let Some(value) = self.host_sidebar.values.get(key) {
                            saved.values.insert(key.into(), value.clone());
                        }
                    }
                    // Leave per-environment grouping overrides intact on upgrade.
                    self.device_sidebar.0.borrow_mut().preferences = Some(saved);
                    self.device_sidebar.save()
                }
                Some(_) => Ok(()),
            };
            if let Err(error) = result {
                self.toast = Some(format!("Could not save device preferences. {error}"));
            }
        }
        self.device_sidebar.apply(&self.environment_key, options);
    }

    pub(in crate::ui) fn save_sidebar_preferences(&mut self) {
        if let Err(error) = self.device_sidebar.store(
            &self.environment_key,
            SidebarOptions::read(&self.state.options),
        ) {
            self.toast = Some(format!("Could not save sidebar preferences. {error}"));
        }
    }
}
