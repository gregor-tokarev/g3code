//! The window owns its colors. Each connection still needs its original
//! settings when sending a full Options update to an older server.
use super::*;
use std::{cell::RefCell, collections::BTreeMap, path::Path, rc::Rc};

pub(super) fn is_theme_key(key: &str) -> bool {
    matches!(
        key,
        "scheme"
            | "theme-name"
            | "theme-light"
            | "theme-dark"
            | themes::LIBRARY
            | "appearance-contrast"
            | "glass-opacity"
            | scale::KEY
    ) || key.starts_with("custom.")
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
struct Colors {
    light: bool,
    preferences: BTreeMap<String, String>,
}

impl Colors {
    fn read(options: &Options) -> Self {
        Self {
            light: options.light,
            preferences: options
                .preferences
                .iter()
                .filter(|(k, _)| is_theme_key(k))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
        }
    }
    fn apply(&self, options: &mut Options) {
        options.light = self.light;
        options.preferences.retain(|k, _| !is_theme_key(k));
        options.preferences.extend(
            self.preferences
                .iter()
                .filter(|(k, _)| is_theme_key(k))
                .map(|(k, v)| (k.clone(), v.clone())),
        );
    }
}

#[derive(Clone)]
pub(in crate::ui) struct DeviceTheme {
    path: PathBuf,
    current: Rc<RefCell<Option<Colors>>>,
}
impl Global for DeviceTheme {}

impl DeviceTheme {
    pub(in crate::ui) fn load(dir: &Path) -> Self {
        let path = dir.join("appearance.json");
        let colors: Option<Colors> = std::fs::read(&path)
            .ok()
            .and_then(|s| serde_json::from_slice(&s).ok());
        if let Some(raw) = colors.as_ref().and_then(|c| c.preferences.get(scale::KEY)) {
            scale::set(scale::parse_percent(raw));
        }
        Self {
            path,
            current: Rc::new(RefCell::new(colors)),
        }
    }
    fn save(&self, options: &Options) -> anyhow::Result<()> {
        let colors = Colors::read(options);
        let mut current = self.current.borrow_mut();
        *current = Some(colors);
        let dir = self.path.parent().unwrap();
        let file = tempfile::NamedTempFile::new_in(dir)?;
        serde_json::to_writer(file.as_file(), &*current)?;
        file.persist(&self.path)?;
        Ok(())
    }
    pub(in crate::ui) fn apply(&self, options: &mut Options, window: &Window) {
        if let Some(colors) = self.current.borrow().as_ref() {
            colors.apply(options);
        } else {
            // The remote may finish connecting before the local profile.
            Colors::default().apply(options);
            options.preferences.insert("scheme".into(), "System".into());
        }
        if options
            .preferences
            .get("scheme")
            .is_some_and(|v| v == "System")
        {
            options.light = system_light(window);
        }
        let percent = options
            .preferences
            .get(scale::KEY)
            .map_or(scale::DEFAULT_PERCENT, |v| scale::parse_percent(v));
        scale::set(percent);
    }
}

#[derive(Default)]
pub(in crate::ui) struct HostTheme(Colors);

impl Workspace {
    pub(in crate::ui) fn device_colors(&mut self, state: &mut api::Snapshot, window: &Window) {
        self.host_theme = HostTheme(Colors::read(&state.options));
        // Only seed from the local host. A remote can neither install a
        // palette on this machine nor replace a subsequent user choice.
        if !self.client.remote
            && !self.client.chooser
            && self.device_theme.current.borrow().is_none()
        {
            if !state.options.onboarded
                && !state.options.light
                && state.projects.is_empty()
                && state.threads.is_empty()
            {
                state
                    .options
                    .preferences
                    .entry("scheme".into())
                    .or_insert_with(|| "System".into());
            }
            if self.device_theme.path.exists() {
                self.toast = Some(
                    "Could not read saved appearance. Choose a theme to save it again.".into(),
                );
            } else if let Err(e) = self.device_theme.save(&state.options) {
                self.toast = Some(format!("Could not save appearance. {e}"));
            }
        }
        self.device_theme.apply(&mut state.options, window);
    }

    pub(in crate::ui) fn save_device_theme(&mut self) {
        if let Err(e) = self.device_theme.save(&self.state.options) {
            self.toast = Some(format!("Could not save appearance. {e}"));
        }
    }
    pub(in crate::ui) fn server_settings(&self) -> Options {
        let mut options = self.binding_file.for_server(&self.state.options);
        self.host_theme.0.apply(&mut options);
        self.host_sidebar.apply(&mut options);
        options
    }
}
