use super::*;
mod host;
mod setup;
use host::{Device, Host, Listing, Update};

#[derive(Default)]
pub(super) struct Devices {
    selected: Option<Device>,
    generation: Id,
    pub(super) screen: frame::Screen,
    channel: Option<tokio::sync::mpsc::Sender<(u32, u32)>>,
    source: Host,
    listing: Option<Listing>,
    error: Option<String>,
    busy: bool,
    setup: setup::Setup,
}

impl Workspace {
    fn local_device_source(&self) -> Host {
        Host {
            alias: self.device_host(),
            options: self.device_ssh_options(),
        }
    }
    fn load_devices(
        &mut self,
        selected: Option<Device>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.pref_on("use-devices", false) {
            return;
        }
        let source = self.local_device_source();
        let devices = &mut self.panel_state.devices;
        devices.source = source.clone();
        devices.generation = Id::new_v4();
        let generation = devices.generation;
        devices.selected = selected.clone();
        devices.error = None;
        devices.busy = true;
        devices.screen = Default::default();
        let (tx, rx) = tokio::sync::mpsc::channel(8);
        devices.channel = selected.as_ref().map(|_| tx);
        let (updates, output) = async_channel::bounded(2);
        tokio::spawn(async move {
            let result = if let Some(device) = selected {
                source.stream(device, rx, updates.clone()).await
            } else {
                match source.list().await {
                    Ok(list) => {
                        let _ = updates.send(Update::List(list)).await;
                        Ok(())
                    }
                    Err(e) => Err(e),
                }
            };
            if let Err(err) = result {
                let _ = updates.send(Update::Error(err.to_string())).await;
            }
        });
        cx.spawn_in(window, async move |weak, cx| {
            while let Ok(update) = output.recv().await {
                if !weak
                    .update_in(cx, |this, window, cx| {
                        if this.panel_state.devices.generation != generation {
                            return false;
                        }
                        if (this.panel != Some(Panel::Device)
                            && this.menu != Some(Menu::DeviceSetup))
                            || !this.pref_on("use-devices", false)
                            || this.local_device_source() != this.panel_state.devices.source
                        {
                            this.panel_state.devices = Default::default();
                            return false;
                        }
                        let devices = &mut this.panel_state.devices;
                        devices.busy = false;
                        match update {
                            Update::List(list) => devices.listing = Some(list),
                            Update::Frame(pixels) => devices.screen.present(pixels, window, cx),
                            Update::Error(msg) => devices.error = Some(msg),
                        }
                        cx.notify();
                        true
                    })
                    .unwrap_or(false)
                {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
    }
    fn device_button(&self, id: &'static str, label: &'static str, primary: bool) -> Stateful<Div> {
        let over = self.over();
        row()
            .id(id)
            .h(px(32.))
            .rounded(px(7.))
            .border_1()
            .border_color(self.edge())
            .px(px(12.))
            .justify_center()
            .cursor_pointer()
            .when(primary, |s| s.bg(rgb(0x356ff1)).text_color(rgb(0xffffff)))
            .hover(move |s| if primary { s.opacity(0.9) } else { s.bg(over) })
            .child(label)
    }
    fn device_status(&self, cx: &Context<Self>) -> Div {
        let state = &self.panel_state.devices;
        let mut block = col().gap(px(10.));
        if let Some(msg) = &state.error {
            block = block.child(div().text_color(rgb(0xe76565)).child(msg.clone()));
        }
        if let Some(list) = &state.listing {
            for (name, available, hint) in [
                ("iOS", list.ios, "Requires Xcode on macOS."),
                (
                    "Android",
                    list.android,
                    "Install Android SDK Platform-Tools and start an emulator.",
                ),
            ] {
                block = block.child(
                    col()
                        .gap(px(4.))
                        .child(
                            row()
                                .gap(px(6.))
                                .child(
                                    icon(if available { "check" } else { "circle-alert" })
                                        .size(px(14.)),
                                )
                                .child(name),
                        )
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(self.dim())
                                .child(if available { "Available" } else { hint }),
                        ),
                );
            }
        }
        if state.busy {
            return block.child(muted_label("Checking for devices…"));
        }
        let host = self.device_host();
        if let Some(alias) = &host {
            block = block.child(muted_label(format!("Machine over SSH · {alias}")));
        }
        block.child(
            self.device_button(
                "device-check",
                if host.is_some() {
                    "Connect and check"
                } else {
                    "Check again"
                },
                false,
            )
            .on_click(cx.listener(|this, _, w, cx| this.load_devices(None, w, cx))),
        )
    }
    pub(super) fn device_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let enabled = self.pref_on("use-devices", false);
        if !enabled || self.local_device_source() != self.panel_state.devices.source {
            self.panel_state.devices = Devices {
                source: self.local_device_source(),
                ..Default::default()
            };
        }
        if !enabled || !self.pref_on("device-setup", false) {
            return self.device_setup_inline(window, cx);
        }
        let state = &self.panel_state.devices;
        if state.listing.is_none()
            && !state.busy
            && state.error.is_none()
            && self.device_host().is_none()
        {
            self.load_devices(None, window, cx);
        }
        let state = &self.panel_state.devices;
        if let Some(device) = &state.selected {
            let mut page = col().flex_1().min_h_0().child(
                row()
                    .h(px(40.))
                    .gap(px(8.))
                    .px(px(8.))
                    .child(
                        self.device_button("device-return", "Devices", false)
                            .on_click(cx.listener(|this, _, _, cx| {
                                let state = &mut this.panel_state.devices;
                                state.channel = None;
                                state.generation = Id::nil();
                                state.selected = None;
                                state.error = None;
                                state.busy = false;
                                state.screen = Default::default();
                                cx.notify();
                            })),
                    )
                    .child(div().truncate().child(device.name.clone()))
                    .child(spacer())
                    .child(
                        self.device_button("device-image", "Capture", false)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.capture_panel(cx);
                            })),
                    ),
            );
            if let Some(error) = &state.error {
                page = page.child(muted_label(error.clone()));
            }
            if state.busy {
                page = page.child(muted_label("Starting device…"));
            }
            return page.child(
                state
                    .screen
                    .render()
                    .id("device-screen")
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, e: &MouseDownEvent, _, _| {
                            let state = &this.panel_state.devices;
                            if let Some(tx) = &state.channel
                                && let Some((x, y)) =
                                    state.screen.position(e.position, state.screen.size)
                            {
                                let _ = tx.try_send((x as u32, y as u32));
                            }
                        }),
                    ),
            );
        }
        let mut body = col()
            .id("device-list")
            .flex_1()
            .min_h_0()
            .p(px(20.))
            .overflow_y_scroll()
            .gap(px(16.))
            .child(
                row().child(title("Devices")).child(spacer()).child(
                    self.device_button("devices-settings", "Settings", false)
                        .on_click(
                            cx.listener(|this, _, w, cx| this.act(Act::Settings("Devices"), w, cx)),
                        ),
                ),
            );
        if let Some(list) = &state.listing {
            for apple in [true, false] {
                let mut heading = false;
                for (i, d) in list
                    .devices
                    .iter()
                    .enumerate()
                    .filter(|(_, d)| d.apple == apple)
                {
                    if !heading {
                        body = body.child(title(if apple {
                            "iOS Devices"
                        } else {
                            "Android Devices"
                        }));
                        heading = true;
                    }
                    let d = d.clone();
                    let over = self.over();
                    body = body.child(
                        row()
                            .id(("device", i))
                            .cursor_pointer()
                            .hover(move |s| s.bg(over))
                            .p(px(8.))
                            .gap(px(8.))
                            .child(icon("smartphone"))
                            .child(d.name.clone())
                            .child(spacer())
                            .child(muted_label(if d.booted { "Open" } else { "Start" }))
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.load_devices(Some(d.clone()), w, cx)
                            })),
                    );
                }
            }
        }
        col()
            .flex_1()
            .min_h_0()
            .child(body.child(self.device_status(cx)))
    }
}
