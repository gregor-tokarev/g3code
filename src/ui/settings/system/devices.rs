use super::*;
use crate::client::Endpoint;
use serde::{Deserialize, Serialize};
use std::{cell::OnceCell, fs, process::Stdio, time::Duration};

#[derive(Clone, Default, Serialize, Deserialize, PartialEq)]
struct Host {
    id: Id,
    name: String,
    target: String,
    identity: String,
    port: String,
}

impl Host {
    fn destination(&self) -> anyhow::Result<String> {
        let Endpoint::Ssh {
            host,
            username,
            port,
        } = Endpoint::ssh(&self.target, "", &self.port)?
        else {
            anyhow::bail!("Enter an SSH target.")
        };
        anyhow::ensure!(
            port.is_none() || !self.port.is_empty(),
            "Use the Port field to set the SSH port."
        );
        anyhow::ensure!(
            self.identity.is_empty()
                || ((self.identity.starts_with('/') || self.identity.starts_with("~/"))
                    && !self.identity.contains(['\n', '\r', '\0'])),
            "Use an absolute path or ~/ for the identity file."
        );
        Ok(if username.is_empty() {
            host
        } else {
            format!("{username}@{host}")
        })
    }

    fn options(&self) -> Vec<String> {
        let mut options = Vec::new();
        if !self.port.is_empty() {
            options.extend(["-p".to_string(), self.port.clone()]);
        }
        if !self.identity.is_empty() {
            options.extend(["-i".to_string(), self.identity.clone()]);
        }
        options
    }

    async fn check(&self) -> anyhow::Result<()> {
        let target = self.destination()?;
        let mut command = tokio::process::Command::new("ssh");
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .env_remove("G3_TOKEN")
            .env_remove("G3_READ_TOKEN")
            .args([
                "-T",
                "-oBatchMode=yes",
                "-oStrictHostKeyChecking=yes",
                "-oConnectTimeout=10",
                "-oClearAllForwardings=yes",
                "-oForwardAgent=no",
            ])
            .args(self.options())
            .arg("--")
            .arg(target)
            .arg("true")
            .kill_on_drop(true);
        let output = tokio::time::timeout(Duration::from_secs(14), command.output()).await??;
        anyhow::ensure!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
                .trim()
                .chars()
                .take(256)
                .collect::<String>()
        );
        Ok(())
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Sources {
    selected: Option<Id>,
    hosts: Vec<Host>,
}

const DEVICE_HUB_VERSION: &str = "0.12.0";
const AGENT_DEVICE_VERSION: &str = "0.21.12";

#[derive(Clone, Copy, PartialEq, Eq)]
enum ToolKind {
    Hub,
    Agent,
}

#[derive(Clone)]
struct ToolVersion {
    running: Option<String>,
    required: &'static str,
    installed: Vec<String>,
}

impl ToolVersion {
    fn display_version(&self) -> Option<&str> {
        if let Some(running) = self.running.as_deref() {
            return Some(running);
        }
        if self.installed.iter().any(|v| v == self.required) {
            return Some(self.required);
        }
        self.installed.last().map(String::as_str)
    }
}

#[derive(Clone)]
struct ToolVersions {
    hub: ToolVersion,
    agent: ToolVersion,
}

impl Default for ToolVersions {
    fn default() -> Self {
        Self {
            hub: ToolVersion {
                running: None,
                required: DEVICE_HUB_VERSION,
                installed: Vec::new(),
            },
            agent: ToolVersion {
                running: None,
                required: AGENT_DEVICE_VERSION,
                installed: Vec::new(),
            },
        }
    }
}

fn parse_semver_token(raw: &str) -> Option<String> {
    for token in raw.split(|c: char| c.is_whitespace() || c == '/' || c == ',') {
        let trimmed = token
            .trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '.' && c != '-')
            .trim_start_matches(['v', 'V']);
        let mut parts = trimmed.split('.');
        let major = parts.next().unwrap_or("");
        let minor = parts.next().unwrap_or("");
        if !major.is_empty()
            && !minor.is_empty()
            && major.bytes().all(|b| b.is_ascii_digit())
            && minor
                .split('-')
                .next()
                .is_some_and(|m| !m.is_empty() && m.bytes().all(|b| b.is_ascii_digit()))
        {
            return Some(trimmed.to_owned());
        }
    }
    None
}

fn version_sort_key(v: &str) -> Vec<(u64, String)> {
    v.split('.')
        .map(|part| match part.parse::<u64>() {
            Ok(n) => (n, String::new()),
            Err(_) => (u64::MAX, part.to_owned()),
        })
        .collect()
}

fn scan_installed_tool_dirs(state_dir: &std::path::Path, package: &str) -> Vec<String> {
    let mut versions = Vec::new();
    let tools_root = state_dir.join("device").join("tools");
    if let Ok(entries) = fs::read_dir(tools_root.join(package)) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() && path.join(".install-complete").is_file() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if !name.is_empty() {
                    versions.push(name);
                }
            }
        }
    }
    let prefix = format!("{package}@");
    if let Ok(entries) = fs::read_dir(&tools_root) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if let Some(ver) = name.strip_prefix(&prefix)
                && entry.path().is_dir()
                && !ver.is_empty()
            {
                versions.push(ver.to_owned());
            }
        }
    }
    versions
}

async fn probe_cli_version(program: &str) -> Option<String> {
    let mut cmd = tokio::process::Command::new(program);
    cmd.arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env_remove("G3_TOKEN")
        .env_remove("G3_READ_TOKEN")
        .kill_on_drop(true);
    let output = tokio::time::timeout(Duration::from_secs(3), cmd.output())
        .await
        .ok()?
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    parse_semver_token(&stdout).or_else(|| {
        let stderr = String::from_utf8_lossy(&output.stderr);
        parse_semver_token(&stderr)
    })
}

async fn probe_device_tools(state_dir: PathBuf) -> ToolVersions {
    let mut hub_versions = scan_installed_tool_dirs(&state_dir, "expo-device-hub");
    let mut agent_versions = scan_installed_tool_dirs(&state_dir, "agent-device");
    let (hub_cli, agent_cli) = tokio::join!(
        probe_cli_version("expo-device-hub"),
        probe_cli_version("agent-device"),
    );
    if let Some(v) = hub_cli {
        hub_versions.push(v);
    }
    if let Some(v) = agent_cli {
        agent_versions.push(v);
    }
    hub_versions.sort_by_cached_key(|v| version_sort_key(v));
    hub_versions.dedup();
    agent_versions.sort_by_cached_key(|v| version_sort_key(v));
    agent_versions.dedup();
    ToolVersions {
        hub: ToolVersion {
            running: None,
            required: DEVICE_HUB_VERSION,
            installed: hub_versions,
        },
        agent: ToolVersion {
            running: None,
            required: AGENT_DEVICE_VERSION,
            installed: agent_versions,
        },
    }
}

#[derive(Default)]
pub(in crate::ui::settings) struct DeviceSettings {
    sources: OnceCell<Result<Sources, String>>,
    adding: bool,
    form: Option<HostForm>,
    tool_popover: Option<ToolKind>,
    popover_dismissed: Option<(ToolKind, std::time::Instant)>,
    tools: Option<ToolVersions>,
    tools_checking: Option<Id>,
    tools_error: Option<String>,
}

struct HostForm {
    id: Id,
    name: Entity<InputState>,
    target: Entity<InputState>,
    identity: Entity<InputState>,
    port: Entity<InputState>,
    options: bool,
    status: Option<String>,
    pending: Option<Id>,
}

impl HostForm {
    fn host(&self, cx: &App) -> Host {
        let read = |input: &Entity<InputState>| input.read(cx).value().trim().to_owned();
        Host {
            id: self.id,
            name: read(&self.name),
            target: read(&self.target),
            identity: read(&self.identity),
            port: read(&self.port),
        }
    }
}

impl DeviceSettings {
    pub(in crate::ui::settings) fn close_menu(&mut self) -> bool {
        let adding = std::mem::take(&mut self.adding);
        let popover = self.tool_popover.take().is_some();
        adding || popover
    }

    pub(in crate::ui::settings) fn clear_form(&mut self) {
        self.form = None;
    }
}

impl Workspace {
    fn sources_path(&self) -> PathBuf {
        self.client
            .recovery_dir
            .with_file_name("device-sources.json")
    }

    fn device_sources(&self) -> Result<&Sources, &str> {
        self.preferences
            .devices
            .sources
            .get_or_init(|| match fs::read(self.sources_path()) {
                Ok(data) => serde_json::from_slice::<Sources>(&data).map_err(|e| e.to_string()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Sources::default()),
                Err(e) => Err(e.to_string()),
            })
            .as_ref()
            .map_err(String::as_str)
    }

    fn change_sources(&mut self, edit: impl FnOnce(&mut Sources)) -> anyhow::Result<()> {
        let mut sources = self
            .device_sources()
            .map_err(|s| anyhow::anyhow!(s.to_string()))?
            .clone();
        edit(&mut sources);
        let path = self.sources_path();
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let temporary = path.with_extension(format!("{}.tmp", Id::new_v4()));
        fs::write(&temporary, serde_json::to_vec_pretty(&sources)?)?;
        fs::rename(&temporary, &path)?;
        self.preferences.devices.sources = OnceCell::from(Ok(sources));
        Ok(())
    }

    fn active_source(&self) -> Option<&Host> {
        let sources = self.device_sources().ok()?;
        let id = sources.selected?;
        sources.hosts.iter().find(|host| host.id == id)
    }

    pub(in crate::ui) fn device_host(&self) -> Option<String> {
        self.active_source()?.destination().ok()
    }

    pub(in crate::ui) fn device_ssh_options(&self) -> Vec<String> {
        self.active_source()
            .filter(|h| h.destination().is_ok())
            .map(Host::options)
            .unwrap_or_default()
    }

    fn edit_source(&mut self, id: Option<Id>, win: &mut Window, cx: &mut Context<Self>) {
        self.preferences.devices.close_menu();
        let host = self
            .device_sources()
            .ok()
            .and_then(|s| s.hosts.iter().find(|h| Some(h.id) == id))
            .cloned()
            .unwrap_or_else(|| Host {
                id: Id::new_v4(),
                ..Default::default()
            });
        let mut field = |value: String, hint: &'static str| {
            let input = cx.new(|cx| {
                InputState::new(win, cx)
                    .default_value(value)
                    .placeholder(hint)
            });
            cx.subscribe(&input, |this, _, event: &InputEvent, cx| {
                if let Some(form) = &mut this.preferences.devices.form
                    && matches!(event, InputEvent::Change)
                {
                    form.status = None;
                    form.pending = None;
                    cx.notify();
                }
            })
            .detach();
            input
        };
        let options = !host.port.is_empty() || !host.identity.is_empty();
        let name = field(host.name, "Mac mini");
        self.preferences.devices.form = Some(HostForm {
            id: host.id,
            name: name.clone(),
            target: field(host.target, "user@host or SSH alias"),
            identity: field(host.identity, "SSH config default"),
            port: field(host.port, "Default"),
            options,
            status: None,
            pending: None,
        });
        self.preferences.dialog = Some(Dialog::DeviceHost);
        name.update(cx, |input, cx| input.focus(win, cx));
    }

    fn submit_source(&mut self, check: bool, cx: &mut Context<Self>) {
        let Some(form) = self.preferences.devices.form.as_mut() else {
            return;
        };
        let host = form.host(cx);
        if let Err(error) = host.destination() {
            form.status = Some(error.to_string());
            return;
        }
        if !check && host.name.is_empty() {
            form.status = Some("Enter a name for this host.".into());
            return;
        }
        if check {
            if form.pending.is_some() {
                return;
            }
            let request = Id::new_v4();
            form.pending = Some(request);
            form.status = None;
            let task = tokio::spawn(async move { host.check().await });
            cx.spawn(async move |this, cx| {
                let result = task.await.map_err(anyhow::Error::from).and_then(|res| res);
                let _ = this.update(cx, |this, cx| {
                    if let Some(current) = &mut this.preferences.devices.form
                        && current.pending == Some(request)
                    {
                        current.pending = None;
                        current.status = Some(match result {
                            Ok(()) => "Connection checks passed".into(),
                            Err(error) => error.to_string(),
                        });
                        cx.notify();
                    }
                });
            })
            .detach();
        } else {
            match self.change_sources(|sources| {
                if let Some(entry) = sources.hosts.iter_mut().find(|h| h.id == host.id) {
                    *entry = host;
                } else {
                    sources.hosts.push(host);
                }
            }) {
                Ok(()) => {
                    self.preferences.dialog = None;
                    self.preferences.devices.form = None;
                }
                Err(error) => {
                    if let Some(form) = self.preferences.devices.form.as_mut() {
                        form.status = Some(error.to_string());
                    }
                }
            }
        }
    }

    pub(in crate::ui::settings) fn device_host_dialog(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let Some(form) = self.preferences.devices.form.as_ref() else {
            return div().id("no-device-form");
        };
        let existing = self
            .device_sources()
            .is_ok_and(|sources| sources.hosts.iter().any(|h| h.id == form.id));
        let host = form.host(cx);
        let destination = host.destination();
        let has_name = !host.name.is_empty();
        let busy = form.pending.is_some();
        let can_test = destination.is_ok() && !busy;
        let can_save = has_name && destination.is_ok() && !busy;
        let has_ssh_input =
            !host.target.is_empty() || !host.identity.is_empty() || !host.port.is_empty();
        let validation_error = destination.as_ref().err().filter(|_| has_ssh_input);
        let field = |label: &'static str, field: &Entity<InputState>| {
            let focused = field.read(cx).focus_handle(cx).is_focused(window);
            col().min_w_0().child(label).child(
                row()
                    .h(px(32.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(if focused {
                        self.settings_accent()
                    } else {
                        self.edge()
                    })
                    .bg(if self.state.options.light {
                        self.surface()
                    } else {
                        self.scheme_color("surface", rgb(0x0a0a0a))
                    })
                    .child(
                        Input::new(field)
                            .appearance(false)
                            .bordered(false)
                            .w_full()
                            .text_size(px(14.))
                            .aria_label(label),
                    ),
            )
        };
        let close = |this: &mut Workspace, _: &mut Window, _: &mut Context<Workspace>| {
            this.preferences.dialog = None;
            this.preferences.devices.form = None;
        };
        let (status, is_error): (String, bool) = if busy {
            ("Checking environments…".into(), false)
        } else if let Some(error) = validation_error {
            (error.to_string(), true)
        } else if let Some(status) = form.status.as_deref() {
            (status.to_owned(), status != "Connection checks passed")
        } else {
            ("Check access before saving".into(), false)
        };
        let status_color = if is_error {
            rgb(if self.state.options.light {
                0xdc2626
            } else {
                0xff6467
            })
        } else {
            self.dim()
        };
        let body = col()
            .p(px(24.))
            .gap(px(16.))
            .child(
                col()
                    .gap(px(8.))
                    .child(
                        title(if existing {
                            "Edit device host"
                        } else {
                            "Add device host"
                        })
                        .text_size(px(20.))
                        .line_height(px(28.)),
                    )
                    .child(div().text_color(self.dim()).child(format!(
                        "Connect from {}. Hosts on the same machine are skipped.",
                        self.machine()
                    ))),
            )
            .child(field("Name", &form.name))
            .child(field("SSH target", &form.target))
            .child(
                self.settings_click("ssh-options", cx, |this, _, _| {
                    if let Some(form) = &mut this.preferences.devices.form {
                        form.options = !form.options;
                    }
                })
                .justify_start()
                .h(px(18.))
                .text_color(self.dim())
                .font_weight(FontWeight::NORMAL)
                .child(if form.options { "▾" } else { "▸" })
                .child("SSH options"),
            )
            .when(form.options, |s| {
                s.child(
                    col()
                        .gap(px(8.))
                        .child(
                            row()
                                .gap(px(12.))
                                .child(field("Identity file", &form.identity).flex_1())
                                .child(field("Port", &form.port).w(px(112.))),
                        )
                        .child(
                            small()
                                .text_color(self.dim())
                                .child("Optional. Resolved separately on each environment."),
                        ),
                )
            })
            .child(
                row()
                    .gap(px(8.))
                    .px(px(12.))
                    .py(px(10.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(self.settings_line())
                    .child(
                        small()
                            .min_w_0()
                            .flex_1()
                            .text_color(status_color)
                            .child(status),
                    )
                    .child(
                        self.settings_button("device-check", cx, move |this, _, cx| {
                            if !busy {
                                this.submit_source(true, cx);
                            }
                        })
                        .font_weight(FontWeight::NORMAL)
                        .when(!can_test, |s| s.opacity(0.65).cursor_default())
                        .child("Test connection"),
                    ),
            );
        let dialog = col()
            .id("device-host-form")
            .w(px(512.))
            .max_w_full()
            .relative()
            .rounded(px(16.))
            .border_1()
            .border_color(self.settings_line())
            .bg(self.bg())
            .overflow_hidden()
            .occlude()
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(body)
            .child(
                self.settings_click("device-host-x", cx, close)
                    .aria_label("Close")
                    .absolute()
                    .right(px(10.))
                    .top(px(10.))
                    .size(px(26.))
                    .child(icon("x")),
            )
            .child(
                row()
                    .gap(px(8.))
                    .justify_end()
                    .px(px(24.))
                    .py(px(16.))
                    .bg(if self.state.options.light {
                        self.surface()
                    } else {
                        self.scheme_color("surface", rgb(0x080808))
                    })
                    .border_t_1()
                    .border_color(self.settings_line())
                    .child(
                        self.settings_click("device-cancel", cx, close)
                            .h(px(32.))
                            .px(px(10.))
                            .child("Cancel"),
                    )
                    .child(
                        self.settings_click("device-save", cx, move |this, _, cx| {
                            if !busy {
                                this.submit_source(false, cx);
                            }
                        })
                        .h(px(32.))
                        .px(px(12.))
                        .bg(self.settings_accent())
                        .text_color(rgb(0xffffff))
                        .when(!can_save, |s| s.opacity(0.55).cursor_default())
                        .child("Save host"),
                    ),
            );
        col()
            .id("device-host-dialog")
            .absolute()
            .inset_0()
            .items_center()
            .justify_center()
            .occlude()
            .bg(self.dialog_tint(true, 0x000000b0))
            .on_click(cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                this.preferences.dialog = None;
                this.preferences.devices.form = None;
                cx.notify();
            }))
            .child(dialog)
    }

    fn add_device_source(&self, cx: &Context<Self>) -> Div {
        let open = self.preferences.devices.adding;
        let mut trigger = div().relative().child(
            self.settings_button("add-source", cx, move |this, _, _| {
                this.preferences.devices.tool_popover = None;
                this.preferences.devices.adding = !open;
            })
            .font_weight(FontWeight::NORMAL)
            .child(icon("plus").size(px(14.)))
            .child("Add source")
            .child(icon("chevron-down").size(px(12.))),
        );
        if open {
            let menu = col()
                .id("source-menu")
                .w(px(160.))
                .p(px(4.))
                .border_1()
                .border_color(self.edge())
                .rounded(px(8.))
                .shadow_lg()
                .bg(self.dropdown_glass(self.surface()))
                .occlude()
                .on_click(|_, _, cx| cx.stop_propagation())
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    this.preferences.devices.close_menu();
                    cx.notify();
                }))
                .child(
                    self.settings_click("device-over-ssh", cx, |this, win, cx| {
                        this.edit_source(None, win, cx)
                    })
                    .justify_start()
                    .px(px(8.))
                    .font_weight(FontWeight::NORMAL)
                    .child("Machine over SSH"),
                )
                .child(
                    row()
                        .h(px(28.))
                        .px(px(8.))
                        .opacity(0.5)
                        .id("expo-unavailable")
                        .aria_label("Expo Simulators unavailable")
                        .child("Expo Simulators"),
                );
            trigger = trigger.child(
                deferred(
                    div().absolute().right_0().top(px(32.)).child(
                        anchored()
                            .anchor(Anchor::TopRight)
                            .snap_to_window_with_margin(px(8.))
                            .child(menu),
                    ),
                )
                .priority(5),
            );
        }
        trigger
    }

    fn select_source(
        &self,
        id: Option<Id>,
        selected: Option<Id>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        self.settings_click(format!("device-select-{id:?}"), cx, move |this, _, _| {
            if let Err(error) = this.change_sources(|s| s.selected = id) {
                this.toast = Some(error.to_string());
            }
        })
        .px(px(8.))
        .child(if selected == id { "Selected" } else { "Use" })
    }

    fn check_device_tools(&mut self, cx: &mut Context<Self>) {
        if self.preferences.devices.tools_checking.is_some() {
            return;
        }
        let request = Id::new_v4();
        self.preferences.devices.tools_checking = Some(request);
        self.preferences.devices.tools_error = None;
        let state_dir = self
            .client
            .recovery_dir
            .parent()
            .map(std::path::Path::to_path_buf)
            .unwrap_or_else(|| self.client.recovery_dir.clone());
        let task = tokio::spawn(async move { probe_device_tools(state_dir).await });
        cx.spawn(async move |weak, cx| {
            let result = task.await;
            let _ = weak.update(cx, |this, cx| {
                if this.preferences.devices.tools_checking == Some(request) {
                    this.preferences.devices.tools_checking = None;
                    match result {
                        Ok(tools) => {
                            this.preferences.devices.tools = Some(tools);
                            this.preferences.devices.tools_error = None;
                        }
                        Err(error) => {
                            this.preferences.devices.tools_error = Some(error.to_string());
                        }
                    }
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn device_tool_popover(&self, kind: ToolKind, cx: &Context<Self>) -> Div {
        let defaults = ToolVersions::default();
        let tools = self.preferences.devices.tools.as_ref().unwrap_or(&defaults);
        let (id, title_text, prefix, tool) = match kind {
            ToolKind::Hub => ("device-tool-hub", "Device hub", "Hub", &tools.hub),
            ToolKind::Agent => (
                "device-tool-agent",
                "Agent device",
                "agent-device",
                &tools.agent,
            ),
        };
        let open = self.preferences.devices.tool_popover == Some(kind);
        let checking = self.preferences.devices.tools_checking.is_some();
        let version = tool.display_version();
        let trigger_label = match version {
            Some(v) => format!("{prefix}: v{v}"),
            None => format!("{prefix}: Not installed"),
        };
        let aria = match version {
            Some(v) => format!("{title_text}: version {v}. Show details"),
            None => format!("{title_text}: not installed. Show details"),
        };
        let height = px(if self.preferences.phone { 28. } else { 24. });
        let trigger = self
            .settings_click(id, cx, move |this, _, _| {
                let just_closed = this
                    .preferences
                    .devices
                    .popover_dismissed
                    .take()
                    .is_some_and(|(prev, at)| {
                        prev == kind && at.elapsed() < Duration::from_millis(250)
                    });
                this.preferences.devices.adding = false;
                this.preferences.devices.tool_popover = (!open && !just_closed).then_some(kind);
            })
            .tab_index(0)
            .h(height)
            .px(px(8.))
            .rounded(px(6.))
            .text_size(px(12.))
            .font_weight(FontWeight::NORMAL)
            .text_color(self.dim())
            .aria_label(aria)
            .child(trigger_label);
        let mut control = div().relative().flex_none().child(trigger);
        if open {
            let mono = if cfg!(target_os = "macos") {
                "Menlo"
            } else {
                "Liberation Mono"
            };
            let metric = |label: &'static str, value: String| {
                row()
                    .w_full()
                    .justify_between()
                    .gap(px(16.))
                    .text_size(px(12.))
                    .line_height(px(18.))
                    .child(div().flex_none().text_color(self.dim()).child(label))
                    .child(
                        div()
                            .min_w_0()
                            .text_right()
                            .font_family(mono)
                            .text_color(self.fg())
                            .child(value),
                    )
            };
            let running = tool
                .running
                .as_deref()
                .map_or_else(|| "Not running".to_owned(), |v| format!("v{v}"));
            let required = tool.required.to_owned();
            let installed = if tool.installed.is_empty() {
                "None".to_owned()
            } else {
                tool.installed.join(", ")
            };
            let error = self.preferences.devices.tools_error.clone();
            let popup = col()
                .id(format!("{id}-popover"))
                .w(px(288.))
                .p(px(16.))
                .gap(px(12.))
                .bg(self.dropdown_glass(self.surface()))
                .text_color(self.fg())
                .border_1()
                .border_color(self.edge())
                .rounded(px(10.))
                .shadow_lg()
                .occlude()
                .on_click(|_, _, cx| cx.stop_propagation())
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    if let Some(prev) = this.preferences.devices.tool_popover.take() {
                        this.preferences.devices.popover_dismissed =
                            Some((prev, std::time::Instant::now()));
                        cx.notify();
                    }
                }))
                .child(
                    div()
                        .text_size(px(14.))
                        .line_height(px(20.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title_text),
                )
                .child(
                    col()
                        .gap(px(4.))
                        .child(metric("Running", running))
                        .child(metric("Required", required))
                        .child(metric("Installed", installed)),
                )
                .child(
                    div()
                        .pt(px(10.))
                        .border_t_1()
                        .border_color(self.settings_line())
                        .text_size(px(12.))
                        .line_height(px(16.))
                        .text_color(self.dim())
                        .whitespace_normal()
                        .child("Tools update automatically on this host when needed."),
                )
                .when_some(error, |s, message| {
                    s.child(
                        div()
                            .text_size(px(12.))
                            .line_height(px(16.))
                            .whitespace_normal()
                            .text_color(rgb(if self.state.options.light {
                                0xdc2626
                            } else {
                                0xff6467
                            }))
                            .child(message),
                    )
                })
                .child(
                    row().gap(px(8.)).child(
                        self.settings_button(format!("{id}-check"), cx, move |this, _, cx| {
                            if !checking {
                                this.check_device_tools(cx);
                            }
                        })
                        .h(px(28.))
                        .px(px(10.))
                        .font_weight(FontWeight::NORMAL)
                        .when(checking, |s| s.opacity(0.65).cursor_default())
                        .child(if checking {
                            "Checking…"
                        } else {
                            "Check versions"
                        }),
                    ),
                );
            control = control.child(
                deferred(
                    div().absolute().right_0().top_0().child(
                        anchored()
                            .position_mode(AnchoredPositionMode::Local)
                            .attach(
                                Bounds::new(Point::default(), size(px(0.), height)),
                                Anchor::BottomRight,
                            )
                            .anchor(Anchor::TopRight)
                            .offset(point(px(0.), px(4.)))
                            .snap_to_window_with_margin(px(8.))
                            .child(popup),
                    ),
                )
                .priority(5),
            );
        }
        control
    }

    pub(in crate::ui::settings) fn devices_preferences(&self, cx: &Context<Self>) -> Vec<Div> {
        let mut local =
            row().p(px(16.)).py(px(12.)).child(
                col()
                    .flex_1()
                    .min_w_0()
                    .child(div().font_weight(weight()).child("Local simulators"))
                    .child(small().text_color(self.dim()).child(
                        "Simulators and emulators installed on this environment’s machine.",
                    )),
            );
        let mut details = Vec::new();
        match self.device_sources() {
            Ok(sources) => {
                if !sources.hosts.is_empty() {
                    local = local.child(self.select_source(None, sources.selected, cx));
                }
                for host in &sources.hosts {
                    let id = host.id;
                    let actions = row()
                        .gap(px(8.))
                        .child(self.select_source(Some(id), sources.selected, cx))
                        .child(
                            self.settings_button(
                                format!("edit-device-{id}"),
                                cx,
                                move |this, win, cx| this.edit_source(Some(id), win, cx),
                            )
                            .child("Edit"),
                        )
                        .child(
                            self.settings_click(
                                format!("remove-device-{id}"),
                                cx,
                                move |this, _, _| {
                                    if let Err(e) = this.change_sources(|s| {
                                        s.hosts.retain(|host| host.id != id);
                                        if s.selected == Some(id) {
                                            s.selected = None;
                                        }
                                    }) {
                                        this.toast = Some(e.to_string());
                                    }
                                },
                            )
                            .aria_label("Remove source")
                            .size(px(28.))
                            .child(icon("trash").size(px(14.))),
                        );
                    details.push(self.settings_row(
                        host.name.clone(),
                        format!("SSH · {}", host.target),
                        actions,
                    ));
                }
            }
            Err(error) => details.push(self.settings_row(
                "Cannot read device sources",
                error.to_string(),
                div(),
            )),
        }
        details.insert(0, self.settings_destination(local, "Local simulators"));
        let sources = col()
            .flex_none()
            .w_full()
            .gap(px(10.))
            .child(
                self.settings_heading("Device sources")
                    .child(spacer())
                    .child(self.add_device_source(cx)),
            )
            .child(self.group(details));
        let use_devices = self.pref_on("use-devices", false);
        let use_devices_switch = self
            .settings_click("use-devices", cx, move |this, win, cx| {
                this.apply_setting(
                    "use-devices",
                    if use_devices { "false" } else { "true" },
                    win,
                    cx,
                )
            })
            .aria_label("Use devices")
            .h(px(if self.preferences.phone { 22. } else { 18. }))
            .rounded_full()
            .child(self.toggle_track(use_devices));
        let use_devices_row = self.settings_row_with_reset(
            "Use devices",
            "Open simulators and emulators in the Device panel.",
            row()
                .gap(px(12.))
                .flex_none()
                .child(self.device_tool_popover(ToolKind::Hub, cx))
                .child(use_devices_switch),
            self.reset_general("use-devices", use_devices, "Use devices", cx),
        );
        let agent_devices_row = self.settings_row(
            "Agents can use devices",
            "New agent sessions can open and drive these devices.",
            row()
                .gap(px(12.))
                .flex_none()
                .child(self.device_tool_popover(ToolKind::Agent, cx))
                .child(
                    self.toggle_track(false)
                        .opacity(0.5)
                        .id("agent-devices-disabled")
                        .aria_label("Agent device controls unavailable"),
                ),
        );
        vec![
            self.scope_row(false, cx),
            self.section("Devices", vec![use_devices_row, agent_devices_row]),
            sources,
        ]
    }
}
