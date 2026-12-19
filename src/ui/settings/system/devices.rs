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

#[derive(Default)]
pub(in crate::ui::settings) struct DeviceSettings {
    sources: OnceCell<Result<Sources, String>>,
    adding: bool,
    form: Option<HostForm>,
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
        std::mem::take(&mut self.adding)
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
        vec![self.scope_row(false,cx),
            self.section("Devices",vec![
                self.general_switch("use-devices","Use devices","Open simulators and emulators in the Device panel. Hub: Not installed",false,cx),
                self.settings_row("Agents can use devices","New agent sessions can open and drive these devices. agent-device: Not installed",self.toggle_track(false).opacity(0.5).id("agent-devices-disabled").aria_label("Agent device controls unavailable")),
            ]),
            sources]
    }
}
