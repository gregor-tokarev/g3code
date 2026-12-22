use super::*;
mod dialog;
pub(super) use dialog::DialogFocus;
mod fields;
use std::collections::BTreeMap;
#[path = "accent.rs"]
pub(super) mod accent;

#[derive(Default)]
pub(super) enum Registry {
    #[default]
    Empty,
    Loading,
    Loaded(Vec<RegistryEntry>),
    Failed,
}

#[derive(serde::Deserialize)]
pub(super) struct RegistryEntry {
    pub id: String,
    pub name: String,
    pub description: String,
    pub website: Option<String>,
    pub repository: Option<String>,
    #[serde(default)]
    authors: Vec<String>,
    #[serde(default)]
    distribution: serde_json::Value,
    #[serde(skip)]
    compatible: bool,
}

impl RegistryEntry {
    fn rank(&self, query: &str) -> Option<u8> {
        if !self.compatible {
            return None;
        }
        if query.is_empty() {
            return Some(0);
        }
        let id = self.id.to_lowercase();
        let name = self.name.to_lowercase();
        if id == query || name == query {
            return Some(0);
        }
        if id.starts_with(query) || name.starts_with(query) {
            return Some(1);
        }
        let identity = format!("{id} {name}");
        let mut terms = query.split_whitespace();
        if terms.clone().all(|term| {
            identity
                .split(|c: char| !c.is_ascii_alphanumeric())
                .any(|token| token.starts_with(term))
        }) {
            return Some(2);
        }
        if terms.clone().all(|t| identity.contains(t)) {
            return Some(3);
        }
        let authors = self.authors.join(" ").to_lowercase();
        if terms.clone().all(|t| authors.contains(t)) {
            return Some(4);
        }
        let text = format!("{identity} {authors} {}", self.description.to_lowercase());
        terms.all(|t| text.contains(t)).then_some(5)
    }
}

pub(super) fn matches<'a>(
    entries: &'a [RegistryEntry],
    query: &str,
) -> Vec<(usize, &'a RegistryEntry)> {
    let query = query.trim().to_lowercase();
    let mut results: Vec<_> = entries
        .iter()
        .enumerate()
        .filter_map(|(index, entry)| Some((entry.rank(&query)?, index, entry)))
        .collect();
    results.sort_by_key(|r| r.0);
    results
        .into_iter()
        .take(if query.is_empty() { 512 } else { 20 })
        .filter(|(_, _, e)| {
            !matches!(
                e.id.as_str(),
                "codex-acp"
                    | "claude-acp"
                    | "antigravity-acp"
                    | "cursor"
                    | "grok-build"
                    | "opencode"
                    | "opencode-v2"
                    | "pi-acp"
            )
        })
        .map(|(_, index, entry)| (index, entry))
        .collect()
}

/// Query only the public catalog. Never execute or import code from a registry entry.
fn fetch_registry() -> anyhow::Result<Vec<RegistryEntry>> {
    #[derive(serde::Deserialize)]
    struct Catalog {
        agents: Vec<RegistryEntry>,
    }
    let output = std::process::Command::new("curl")
        .args([
            "-q",
            "--fail",
            "--silent",
            "--max-time",
            "10",
            "--max-filesize",
            "4194304",
            "https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json",
        ])
        .stdin(std::process::Stdio::null())
        .env_remove("G3_TOKEN")
        .env_remove("G3_READ_TOKEN")
        .output()?;
    anyhow::ensure!(output.status.success(), "Could not reach the ACP registry");
    let mut entries = serde_json::from_slice::<Catalog>(&output.stdout)?.agents;
    // Keep all IDs for users entering their own executable override. Browsing
    // only lists distributions compatible with the current host.
    let available = |program: &str| {
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
            .any(|dir| dir.is_absolute() && dir.join(program).is_file())
    };
    let npm = available("npm");
    let uv = available("uv");
    let os = if cfg!(target_os = "macos") {
        "darwin"
    } else {
        std::env::consts::OS
    };
    let libc = if cfg!(target_env = "musl") {
        "-musl"
    } else {
        ""
    };
    let target = format!("{os}-{}{libc}", std::env::consts::ARCH);
    for entry in &mut entries {
        let dist = entry.distribution.take();
        entry.compatible = dist["binary"][&target].is_object()
            || if dist["npx"].is_object() {
                npm
            } else {
                dist["uvx"].is_object() && uv
            };
    }
    entries.sort_by_cached_key(|entry| (entry.name.to_lowercase(), entry.id.clone()));
    Ok(entries)
}

pub(super) struct Identity {
    pub id: String,
    label: String,
    accent: Option<String>,
    idle_compaction: Option<String>,
}

pub(super) struct ProviderForm {
    pub step: usize,
    pub provider: &'static str,
    pub more: bool,
    pub login: bool,
    pub auth: String,
    pub manual: bool,
    pub search: Entity<InputState>,
    pub executable: Entity<InputState>,
    pub registry_source: bool,
    pub registry_id: Entity<InputState>,
    pub registry_program: Entity<InputState>,
    pub auth_method: Entity<InputState>,
    pub arguments: Vec<Entity<InputState>>,
    pub variables: Vec<(Entity<InputState>, Entity<InputState>)>,
    pub runtime: Vec<(&'static str, Entity<InputState>)>,
    pub idle_compaction: String,
    identity_for: String,
    suggested_id: String,
    id_taken: Vec<String>,
    available_drivers: Vec<String>,
    attempted_identity: bool,
    pub id: Entity<InputState>,
    pub label: Entity<InputState>,
    pub accent: accent::Accent,
    pub error: Option<String>,
    pub scroll: ScrollHandle,
    pub results: ScrollHandle,
    pub root: FocusHandle,
    pub origin: Option<FocusHandle>,
    pub close: FocusHandle,
    pub first_step: FocusHandle,
    pub primary: FocusHandle,
    pub radio: [FocusHandle; 2],
    pub viewport: FocusHandle,
    pub result_viewport: FocusHandle,
    pub source: FocusHandle,
    pub last_focus: std::cell::Cell<Option<FocusHandle>>,
    controls: std::cell::RefCell<HashMap<SharedString, FocusHandle>>,
}

impl ProviderForm {
    pub fn manual_source(
        &mut self,
        registry: bool,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        self.manual = true;
        self.registry_source = registry;
        self.error = None;
        self.identity_for.clear();
        self.arguments.clear();
        self.variables.clear();
        for field in [
            &self.registry_id,
            &self.executable,
            &self.registry_program,
            &self.auth_method,
        ] {
            field.update(cx, |f, cx| f.set_value("", window, cx));
        }
    }

    fn activates_driver(&self, id: &str) -> bool {
        !self.manual
            && id.eq_ignore_ascii_case(self.provider)
            && self
                .available_drivers
                .iter()
                .any(|driver| driver == self.provider)
    }
    fn id_in_use(&self, id: &str) -> bool {
        !self.activates_driver(id)
            && self
                .id_taken
                .iter()
                .any(|name| name.eq_ignore_ascii_case(id))
    }
    fn suggested_id(&self, label: &str) -> String {
        let driver = if self.manual {
            "acpRegistry".to_string()
        } else if self.provider == "Claude" {
            "claudeAgent".to_string()
        } else {
            let clean = self
                .provider
                .split(|c: char| !c.is_ascii_alphanumeric())
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join("_")
                .to_ascii_lowercase();
            if clean
                .as_bytes()
                .first()
                .is_some_and(u8::is_ascii_alphabetic)
            {
                clean
            } else {
                format!("provider_{clean}")
            }
        };
        let suffix = label
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("_")
            .to_ascii_lowercase();
        let suffix = &suffix[..suffix.len().min(48)];
        let base = if self.manual && suffix.is_empty() {
            format!("{driver}_custom")
        } else if label == self.provider && !self.manual || suffix.is_empty() {
            driver
        } else {
            format!("{driver}_{suffix}")
        };
        let mut id = base.to_owned();
        let mut serial = 1;
        while self.id_in_use(&id) {
            serial += 1;
            let suffix = format!("_{serial}");
            id = format!("{}{suffix}", &base[..base.len().min(64 - suffix.len())]);
        }
        id
    }

    fn open_identity(&mut self, label: String, window: &mut Window, cx: &mut Context<Workspace>) {
        self.step = 1;
        self.attempted_identity = false;
        self.scroll.set_offset(Point::default());
        self.error = None;
        let source = if self.manual {
            format!("acp-{}-{label}", self.registry_source)
        } else {
            self.provider.into()
        };
        if self.identity_for == source {
            return;
        }
        self.identity_for = source;
        self.suggested_id = self.suggested_id(&label);
        self.label
            .update(cx, |f, cx| f.set_value(label, window, cx));
        self.id.update(cx, |f, cx| {
            f.set_value(self.suggested_id.clone(), window, cx)
        });
        self.accent.reset(None, window, cx);
        self.idle_compaction = provider_advanced::INSTANCE_IDLE_OPTIONS[0].into();
        self.runtime.clear();
        if !self.manual {
            let binary = match self.provider {
                "Kiro" => "kiro-cli",
                "OpenCode" => "opencode",
                "Antigravity" => "agy",
                "Claude" => "claude",
                "Codex" => "codex",
                "fx" => "fx",
                "Pi" => "pi",
                _ => "Executable",
            };
            let mut fields = vec![("binary", binary)];
            if self.provider == "Codex" {
                fields.extend([("home", "~/.codex"), ("shadow", "~/.codex-g3/personal")]);
            } else if self.provider == "Claude" {
                fields.extend([("home", "~/.claude"), ("compact", "e.g. 300000")]);
            } else if self.provider == "Pi" {
                fields.push(("home", "~/.pi/agent"));
            }
            fields.push((
                "args",
                if self.provider == "Claude" {
                    "e.g. --chrome"
                } else {
                    ""
                },
            ));
            for (key, placeholder) in fields {
                self.runtime.push((
                    key,
                    cx.new(|cx| InputState::new(window, cx).placeholder(placeholder)),
                ));
            }
        }
    }

    fn variables(&self, cx: &App) -> anyhow::Result<BTreeMap<String, String>> {
        let mut result = BTreeMap::new();
        if self.manual && !self.registry_source {
            for (name, value) in &self.variables {
                let key = name.read(cx).value().trim().to_owned();
                let value = value.read(cx).value().to_string();
                if key.is_empty() && value.is_empty() {
                    continue;
                }
                anyhow::ensure!(
                    api::valid_provider_variable(&key),
                    "Enter a valid variable name."
                );
                anyhow::ensure!(
                    result.insert(key, value).is_none(),
                    "Use each variable name only once."
                );
            }
        }
        Ok(result)
    }

    fn prepare(&self, cx: &App, registry: &Registry) -> anyhow::Result<String> {
        if !self.manual {
            return Ok(self.provider.into());
        }
        if self.registry_source {
            let id = self.registry_id.read(cx).value();
            anyhow::ensure!(!id.trim().is_empty(), "Enter a registry agent ID.");
            let Registry::Loaded(entries) = registry else {
                anyhow::bail!("Load the ACP Registry before choosing an agent.")
            };
            let entry = entries.iter().find(|e| e.id == id.trim()).ok_or_else(|| {
                anyhow::anyhow!("This agent ID is missing from the ACP Registry.")
            })?;
            return Ok(entry.name.clone());
        }
        anyhow::ensure!(
            !self.executable.read(cx).value().trim().is_empty(),
            "Executable is required."
        );
        self.variables(cx)?;
        Ok("Local ACP".into())
    }
    pub fn id_error(&self, cx: &App) -> Option<String> {
        let id = self.id.read(cx).value();
        if id.is_empty() {
            Some("Instance ID is required.".into())
        } else if id.len() > 64 {
            Some("Instance ID must be 64 characters or fewer.".into())
        } else if !id.as_bytes()[0].is_ascii_alphabetic()
            || !id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
        {
            Some(
                "Instance ID must start with a letter and use only letters, digits, '-', or '_'."
                    .into(),
            )
        } else if self.id_in_use(&id) {
            Some(format!("An instance named '{id}' already exists."))
        } else {
            None
        }
    }
    fn identity(&self, cx: &App) -> anyhow::Result<Identity> {
        let mut label = self.label.read(cx).value().trim().to_owned();
        if let Some(message) = self.id_error(cx) {
            anyhow::bail!(message);
        }
        let id = self.id.read(cx).value().trim().to_owned();
        anyhow::ensure!(
            label.chars().count() <= 80,
            "Choose a label of 80 characters or fewer."
        );
        if label.is_empty() {
            label = id.clone();
        }
        let accent = self.accent.color.clone();
        let idle_compaction =
            (!self.manual && self.provider == "Claude").then(|| self.idle_compaction.clone());
        Ok(Identity {
            id,
            label,
            accent,
            idle_compaction,
        })
    }
}

impl Workspace {
    pub(in crate::ui) fn show_provider_dialog(
        &mut self,
        more: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.preferences.adding_provider.is_some() && !self.disconnected {
            self.preferences.dialog = Some(Dialog::Provider);
            return;
        }
        let mut field = |placeholder: &'static str| {
            cx.new(|cx| InputState::new(window, cx).placeholder(placeholder))
        };
        let executable = field("e.g. dsh");
        let registry_id = field("devin");
        let registry_program = field("Registry default");
        let auth_method = field("auto");
        let id = field("codex_work");
        let label = field("e.g. Work");
        let search = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Search agents…")
                .validate(|s, _| s.chars().count() <= 120)
        });
        cx.subscribe(&search, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change)
                && let Some(form) = &this.preferences.wizard
            {
                form.results.set_offset(Point::default());
            }
            cx.notify();
        })
        .detach();
        cx.subscribe(&id, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change)
                && let Some(form) = &mut this.preferences.wizard
                && form.step == 1
                && form.attempted_identity
            {
                form.error = form.id_error(cx);
                cx.notify();
            }
        })
        .detach();
        cx.subscribe_in(&label, window, |this, field, event: &InputEvent, w, cx| {
            let Some(form) = &mut this.preferences.wizard else {
                return;
            };
            if matches!(event, InputEvent::Change)
                && form.step == 1
                && form.label == *field
                && form.id.read(cx).value().as_ref() == form.suggested_id
            {
                let id = form.suggested_id(field.read(cx).value().trim());
                form.id
                    .update(cx, |input, cx| input.set_value(id.clone(), w, cx));
                form.suggested_id = id;
                cx.notify();
            }
        })
        .detach();
        let origin = window.focused(cx);
        let first_step = cx.focus_handle().tab_stop(true);
        first_step.focus(window, cx);
        self.preferences.dialog = Some(Dialog::Provider);
        self.preferences.wizard = Some(ProviderForm {
            provider: "Codex",
            step: 0,
            more,
            login: false,
            auth: "ChatGPT account".into(),
            manual: false,
            search,
            executable,
            registry_id,
            registry_program,
            auth_method,
            registry_source: false,
            arguments: vec![],
            variables: vec![],
            runtime: vec![],
            idle_compaction: provider_advanced::INSTANCE_IDLE_OPTIONS[0].into(),
            identity_for: String::new(),
            suggested_id: String::new(),
            attempted_identity: false,
            available_drivers: self
                .state
                .providers
                .iter()
                .filter(|p| !self.provider_enabled(&p.name) && self.state.can_activate(p))
                .map(|p| p.name.clone())
                .collect(),
            id_taken: self
                .state
                .providers
                .iter()
                .flat_map(|p| {
                    if p.name == "Claude" {
                        vec![p.name.clone(), "claudeAgent".into()]
                    } else {
                        vec![p.name.clone()]
                    }
                })
                .collect(),
            id,
            label,
            accent: accent::Accent::new(window, cx),
            error: None,
            scroll: ScrollHandle::new(),
            results: ScrollHandle::new(),
            root: cx.focus_handle(),
            origin,
            close: cx.focus_handle().tab_stop(true),
            first_step,
            primary: cx.focus_handle().tab_stop(true),
            radio: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            viewport: cx.focus_handle().tab_stop(true),
            result_viewport: cx.focus_handle().tab_stop(true),
            source: cx.focus_handle().tab_stop(true),
            last_focus: Default::default(),
            controls: Default::default(),
        });
        if more {
            self.load_registry(cx);
        }
    }

    pub(super) fn load_registry(&mut self, cx: &mut Context<Self>) {
        if matches!(
            self.preferences.registry,
            Registry::Loaded(_) | Registry::Loading
        ) {
            return;
        }
        self.preferences.registry = Registry::Loading;
        let task = cx.background_spawn(async { fetch_registry() });
        cx.spawn(async move |weak, cx| {
            let result = task.await;
            let _ = weak.update(cx, |this, cx| {
                this.preferences.registry = match result {
                    Ok(entries) => Registry::Loaded(entries),
                    Err(_) => Registry::Failed,
                };
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn provider_advance(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.preferences.adding_provider.is_some() {
            return;
        }
        let Some(form) = self.preferences.wizard.as_mut() else {
            return;
        };
        form.error = None;
        if form.step == 0 {
            if !form.manual
                && !self
                    .state
                    .providers
                    .iter()
                    .any(|p| !p.custom && p.name == form.provider)
            {
                form.error = Some("No native driver is installed. Use a local ACP command.".into());
                return;
            }
            match form.prepare(cx, &self.preferences.registry) {
                Ok(label) => form.open_identity(label, window, cx),
                Err(e) => form.error = Some(e.to_string()),
            }
            return;
        }
        form.attempted_identity = true;
        let mut identity = match form.identity(cx) {
            Ok(value) => value,
            Err(e) => {
                form.error = Some(e.to_string());
                return;
            }
        };
        let activate_builtin = form.activates_driver(&identity.id);
        if activate_builtin {
            identity.id = form.provider.to_owned();
        }
        if form.id_in_use(&identity.id)
            || self.state.providers.iter().any(|p| {
                p.name.eq_ignore_ascii_case(&identity.id)
                    && !(activate_builtin && self.state.can_activate(p))
            })
        {
            form.error = Some("That ID is already in use. Choose a different one.".into());
            return;
        }
        if !form.manual && form.step == 1 {
            form.step = 2;
            form.scroll.set_offset(Point::default());
            return;
        }
        let mut runtime = BTreeMap::new();
        let (executable, arguments, driver, auth_method) = if form.manual {
            if form.registry_source {
                let method = form.auth_method.read(cx).value().trim().to_owned();
                let program = form.registry_program.read(cx).value().trim().to_owned();
                let program = if program.is_empty() {
                    form.registry_id.read(cx).value().trim().to_owned()
                } else {
                    program
                };
                (
                    program,
                    vec![],
                    None,
                    (!method.is_empty()).then_some(method),
                )
            } else {
                (
                    form.executable.read(cx).value().trim().to_owned(),
                    form.arguments
                        .iter()
                        .map(|field| field.read(cx).value().to_string())
                        .collect(),
                    None,
                    None,
                )
            }
        } else {
            let Some(base) = self
                .state
                .providers
                .iter()
                .find(|p| p.name == form.provider && !p.custom)
            else {
                form.error = Some("No native driver is installed. Use a local ACP command.".into());
                return;
            };
            for (key, state) in &form.runtime {
                let value = state.read(cx).value().trim().to_owned();
                if !value.is_empty() {
                    runtime.insert((*key).to_owned(), value);
                }
            }
            (
                runtime.get("binary").unwrap_or(&base.executable).clone(),
                vec![],
                Some(form.provider.to_owned()),
                None,
            )
        };
        let variables = match form.variables(cx) {
            Ok(v) => v,
            Err(e) => {
                form.error = Some(e.to_string());
                return;
            }
        };
        match self.client.send(Request::AddAgent {
            activate_builtin,
            name: identity.id.clone(),
            executable,
            arguments,
            driver,
            auth_method,
            variables,
            runtime,
        }) {
            Ok(serial) => self.preferences.adding_provider = Some((serial, identity)),
            Err(e) => form.error = Some(e.to_string()),
        }
    }

    pub(in crate::ui) fn settings_response(&mut self, serial: u64, event: &api::Event) -> bool {
        if self.preferences.hosting.receive(serial, event) {
            return true;
        }
        if self.quota_response(serial, event) {
            return true;
        }
        if let Some((_, identity)) = self
            .preferences
            .adding_provider
            .take_if(|(s, _)| *s == serial)
        {
            match event {
                api::Event::Ok => self.finish_provider(identity),
                api::Event::Error(message) => {
                    if let Some(form) = &mut self.preferences.wizard
                        && self.preferences.dialog == Some(Dialog::Provider)
                    {
                        form.error = Some(message.to_owned());
                        return true;
                    }
                    self.preferences.wizard = None;
                }
                _ => {}
            }
        }
        false
    }
    fn finish_provider(&mut self, identity: Identity) {
        let Identity {
            id,
            label,
            accent,
            idle_compaction,
        } = identity;
        let prefs = &mut self.state.options.preferences;
        if let Some(mode) = idle_compaction {
            provider_advanced::store_instance_idle(prefs, &id, &mode);
        }
        prefs.insert(format!("provider-label.{id}"), label);
        let key = format!("provider-color.{id}");
        if let Some(accent) = accent {
            prefs.insert(key, accent);
        } else {
            prefs.remove(&key);
        }
        if self.preferences.dialog == Some(Dialog::Provider) {
            self.preferences.dialog = None;
        }
        self.preferences.wizard = None;
        self.preferences.provider = Some(id.clone());
        self.configure_agent(&id, true);
    }
}
