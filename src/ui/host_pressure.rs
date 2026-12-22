//! One sample feeds both the thread's load gauges and the workspace warning.
use super::*;
use chrono::{Local, TimeZone};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    time::{Duration, Instant},
};

pub(super) fn bytes(n: u64) -> String {
    if n < 1024 {
        return format!("{n} B");
    }
    let mut value = n as f64;
    for unit in ["KB", "MB", "GB", "TB"] {
        value /= 1024.;
        // Choose precision before picking the unit, so 1023.6 KB becomes 1.00 MB.
        if (value * 100.).round() < 1000. {
            return format!("{value:.2} {unit}");
        }
        if (value * 10.).round() < 1000. {
            return format!("{value:.1} {unit}");
        }
        if value.round() < 1024. || unit == "TB" {
            return format!("{value:.0} {unit}");
        }
    }
    unreachable!()
}

#[derive(Clone, Copy, Serialize, Deserialize)]
enum Hide {
    Episode(i64),
    Until(i64),
}

// The notice uses a coarse figure. Keep the exact reading for the gauges.
fn rounded_free(n: u64) -> String {
    let step = 1u64 << n.checked_ilog2().unwrap_or(0).saturating_sub(3).max(20);
    bytes(n.div_ceil(step).saturating_mul(step))
}

pub(super) struct ResourceState {
    requested: Option<Instant>,
    received: Option<Instant>,
    pending: Option<u64>,
    pub sample: Option<HostResources>,
    hidden: [Option<Hide>; 4],
    open: bool,
    trigger: FocusHandle,
    bounds: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
    close: FocusHandle,
    actions: [FocusHandle; 3],
}

impl ResourceState {
    pub(in crate::ui) fn popup_open(&self) -> bool {
        self.open
    }

    pub fn load(client: &Client, cx: &App) -> Self {
        let hidden = fs::read(client.local_state_path("pressure"))
            .ok()
            .and_then(|data| serde_json::from_slice(&data).ok())
            .unwrap_or_default();
        Self {
            hidden,
            requested: None,
            received: None,
            pending: None,
            sample: None,
            open: false,
            trigger: cx.focus_handle().tab_stop(true),
            bounds: Default::default(),
            close: cx.focus_handle().tab_stop(true),
            actions: std::array::from_fn(|_| cx.focus_handle()),
        }
    }

    /// Receipt time is local. Clocks on other machines can be skewed.
    pub(in crate::ui) fn free_capacity(&self) -> Option<f64> {
        if self.received?.elapsed() > Duration::from_secs(15) {
            return None;
        }
        let sample = self.sample.as_ref()?;
        let cpu = sample.cpu_percent?;
        let memory = sample.memory.as_ref()?;
        if cpu >= 95
            || sample.cpu_count == 0
            || memory.total == 0
            || memory.available > memory.total
        {
            return None;
        }
        let free = memory.available as f64 / memory.total as f64;
        (free > 0.05).then(|| sample.cpu_count as f64 * (1.0 - f64::from(cpu) / 100.0) * free)
    }

    pub(in crate::ui) fn shown(&self) -> Vec<usize> {
        let Some(sample) = self.sample.as_ref() else {
            return vec![];
        };
        let since = sample.severe_since.unwrap_or_default();
        let time = now();
        sample
            .pressure_levels()
            .into_iter()
            .enumerate()
            .filter_map(|(i, level)| {
                let hidden = match self.hidden[i] {
                    Some(Hide::Until(t)) => time < t,
                    Some(Hide::Episode(t)) => since[i] == Some(t),
                    None => false,
                };
                (level == Pressure::Severe && !hidden).then_some(i)
            })
            .collect()
    }

    fn first(&self) -> usize {
        usize::from(
            self.sample
                .as_ref()
                .is_none_or(|s| s.severe_since.is_none()),
        )
    }
}

impl Workspace {
    pub(super) fn poll_resources(&mut self, window: &Window) {
        self.poll_host_load(window, false);
    }

    pub(super) fn poll_host_load(&mut self, window: &Window, balancing: bool) {
        use g3_server::transport::pairing::Scope;
        if self.disconnected
            || self
                .state
                .client_scopes
                .as_ref()
                .is_some_and(|s| !s.contains(&Scope::Diagnostics))
        {
            self.preferences.monitor = Default::default();
            self.resources.sample = None;
            self.resources.received = None;
            self.resources.requested = None;
            self.resources.pending = None;
            return;
        }
        if !self.loaded || self.client.chooser || !window.is_visible() {
            return;
        }
        let active = window.is_window_active();
        let details_load = self.details_open()
            && self.settings.is_none()
            && !self.panel_maximized()
            && self.detail_enabled("machineLoad");
        let state = &mut self.resources;
        let interval = if self.settings == Some("Diagnostics") {
            if state.pending.is_none() {
                Duration::from_millis(950)
            } else {
                Duration::from_secs(5)
            }
        } else if balancing || (details_load && active) {
            Duration::from_secs(10)
        } else if active {
            Duration::from_secs(30)
        } else {
            Duration::from_secs(60)
        };
        if state
            .requested
            .is_some_and(|when| when.elapsed() < interval)
        {
            return;
        }
        state.requested = Some(Instant::now());
        state.pending = self.client.send(Request::HostResources).ok();
    }

    pub(super) fn refresh_resources(&mut self, w: &Window) {
        if self.resources.pending.is_none() {
            self.resources.requested = None;
            self.poll_resources(w);
        }
    }

    pub(super) fn receive_resources_changed(
        &mut self,
        serial: Option<u64>,
        sample: Option<HostResources>,
    ) -> bool {
        if !(serial.is_some() && self.resources.pending == serial) {
            return false;
        }
        self.resources.pending = None;
        let prev_shown = self.resources.shown();
        let prev_cleanup = self
            .resources
            .sample
            .as_ref()
            .and_then(|s| s.cleanup)
            .map(|c| (c.finished, c.removed, c.incomplete));
        let had_processes = self
            .resources
            .sample
            .as_ref()
            .is_some_and(|s| s.processes.is_some());
        if let Some(snapshot) = sample.as_ref().and_then(|s| s.processes.as_deref()) {
            self.preferences.monitor.record(snapshot);
        }
        let next_cleanup = sample
            .as_ref()
            .and_then(|s| s.cleanup)
            .map(|c| (c.finished, c.removed, c.incomplete));
        let has_processes = sample.as_ref().is_some_and(|s| s.processes.is_some());
        self.resources.received = sample.as_ref().map(|_| Instant::now());
        self.resources.sample = sample;
        let shown_changed = self.resources.shown() != prev_shown;
        let maintenance_changed = self.settings == Some("Maintenance")
            && (prev_cleanup != next_cleanup || had_processes != has_processes);
        shown_changed
            || maintenance_changed
            || self.resources.open
            || self.settings == Some("Diagnostics")
            || (self.details_open()
                && self.settings.is_none()
                && !self.panel_maximized()
                && self.detail_enabled("machineLoad"))
    }

    pub(super) fn sync_pressure(&mut self, w: &Window) {
        if self.resources.open
            && (self.disconnected
                || self.menu.is_some()
                || self.settings.is_some()
                || self.welcome
                || self.resources.shown().is_empty()
                || (!self.sidebar_drawer && self.sidebar_space(w) == 0.))
        {
            self.resources.open = false;
        }
    }

    fn pressure_title(&self, kind: usize) -> String {
        let name = self.machine();
        match kind {
            0 => format!("{name} is low on memory"),
            1 => format!("{name} is almost out of disk space"),
            _ => format!("{name} is overloaded"),
        }
    }

    fn hide_pressure(
        &mut self,
        choice: usize,
        shown: &[usize],
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(sample) = self.resources.sample.as_ref() else {
            return;
        };
        let hour = now() + 3600;
        let until = if choice == 2 {
            Local::now()
                .date_naive()
                .succ_opt()
                .and_then(|day| day.and_hms_opt(9, 0, 0))
                .and_then(|t| Local.from_local_datetime(&t).earliest())
                .map_or(hour, |t| t.timestamp())
        } else {
            hour
        };
        for &i in shown {
            let start = sample.severe_since.and_then(|times| times[i]);
            self.resources.hidden[i] = Some(match start {
                Some(t) if choice == 0 => Hide::Episode(t),
                _ => Hide::Until(until),
            });
        }
        let path = self.client.local_state_path("pressure");
        let tmp = path.with_extension(Id::new_v4().to_string());
        if let Ok(data) = serde_json::to_vec(&self.resources.hidden)
            && fs::write(&tmp, data)
                .and_then(|_| fs::rename(&tmp, path))
                .is_err()
        {
            let _ = fs::remove_file(tmp);
            self.toast = Some("Could not save notice preferences on this device.".into());
        }
        self.resources.open = false;
        self.hint = None;
        self.focus.focus(w, cx);
        cx.notify();
    }

    fn toggle_pressure(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.resources.open = !self.resources.open;
        self.hint = None;
        if self.resources.open {
            self.resources.actions[self.resources.first()].focus(w, cx);
        } else {
            self.resources.trigger.focus(w, cx);
        }
        cx.notify();
    }

    pub(super) fn pressure_key(
        &mut self,
        k: &Keystroke,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.disconnected
            || self.menu.is_some()
            || self.settings.is_some()
            || self.resources.sample.is_none()
        {
            return false;
        }
        let key = k.key.as_str();
        let select = matches!(key, "enter" | "space");
        let state = &self.resources;
        if state.open {
            let first = state.first();
            let index = state
                .actions
                .iter()
                .position(|f| f.is_focused(w))
                .unwrap_or(first);
            if select {
                self.hide_pressure(index, &state.shown(), w, cx);
            } else if key == "escape" {
                self.toggle_pressure(w, cx);
            } else if key == "tab" {
                let count = 3 - first;
                let step = if k.modifiers.shift { count - 1 } else { 1 };
                let index = index.max(first);
                state.actions[first + (index - first + step) % count].focus(w, cx);
                cx.notify();
            } else {
                return false;
            }
        } else if select && state.trigger.is_focused(w) && !state.shown().is_empty() {
            self.toggle_pressure(w, cx);
        } else if select && state.close.is_focused(w) && !state.shown().is_empty() {
            self.hide_pressure(0, &state.shown(), w, cx);
        } else {
            return false;
        }
        true
    }

    pub(super) fn pressure_keyboard_hint(&self, w: &Window) -> Option<&'static str> {
        (w.last_input_was_keyboard() && self.resources.trigger.is_focused(w))
            .then_some("host-pressure")
    }

    pub(super) fn pressure_notice(&self, cx: &Context<Self>) -> Option<Div> {
        if self.disconnected {
            return None;
        }
        let shown = self.resources.shown();
        let title = self.pressure_title(*shown.first()?);
        let ink = rgb(if self.state.options.light {
            0x974400
        } else {
            0xffbf00
        });
        let amber = rgb(if self.state.options.light {
            0xde7900
        } else {
            0xff9900
        });
        let trigger = row()
            .id("pressure-warning")
            .track_focus(&self.resources.trigger)
            .aria_label(title.clone())
            .w_full()
            .h(px(28.))
            .gap(px(4.))
            .px(px(6.))
            .rounded(px(6.))
            .border_1()
            .border_color(amber.opacity(0.3))
            .bg(amber.opacity(0.16))
            .hover(|s| s.bg(amber.opacity(0.22)))
            .focus_visible(|s| s.shadow(self.inset_focus_ring(0.)))
            .text_color(ink)
            .cursor_pointer()
            .font_weight(weight())
            .child(icon("triangle-alert").size(px(16.)).text_color(ink))
            .child(div().min_w_0().truncate().mr(px(20.)).child(title.clone()))
            .on_click(cx.listener(|this, _, w, cx| this.toggle_pressure(w, cx)));
        let trigger = if self.resources.open {
            trigger
        } else {
            self.with_hint(trigger, "host-pressure", title, true, cx)
        };
        Some(
            row()
                .relative()
                .flex_none()
                .group("pressure")
                .mx(px(18.))
                .mt(px(8.))
                .mb(px(-4.))
                .child(chat::capture_bounds(&self.resources.bounds))
                .child(trigger)
                .child(
                    row()
                        .absolute()
                        .id("dismiss-pressure")
                        .right(px(4.))
                        .size(px(16.))
                        .justify_center()
                        .occlude()
                        .track_focus(&self.resources.close)
                        .aria_label("Dismiss notice")
                        .opacity(0.)
                        .group_hover("pressure", |s| s.opacity(1.))
                        .when(
                            self.resources.open
                                || self.area_focus.keyboard_hint == Some("host-pressure"),
                            |s| s.opacity(1.),
                        )
                        .focus_visible(|s| s.opacity(1.).shadow(self.inset_focus_ring(0.)))
                        .cursor_pointer()
                        .rounded_full()
                        .hover(|s| s.opacity(1.).bg(amber.opacity(0.22)))
                        .child(icon("x").size(px(12.)).text_color(ink))
                        .on_click(
                            cx.listener(move |this, _, w, cx| this.hide_pressure(0, &shown, w, cx)),
                        ),
                ),
        )
    }

    pub(super) fn pressure_popup(&self, w: &Window, cx: &Context<Self>) -> Option<Stateful<Div>> {
        if !self.resources.open {
            return None;
        }
        let sample = self.resources.sample.as_ref()?;
        let shown = self.resources.shown();
        let mut body = col()
            .id("pressure-popup")
            .absolute()
            .occlude()
            .left(px(18.))
            .bottom(px(76.))
            .w(px(360.))
            .max_w(w.viewport_size().width - px(24.))
            .max_h(w.viewport_size().height - px(86.))
            .overflow_y_scroll()
            .px(px(12.))
            .pt(px(7.))
            .pb(px(8.))
            .bg(self.surface())
            .border_1()
            .border_color(self.fg().opacity(0.11))
            .rounded(px(8.))
            .shadow_lg()
            .on_mouse_down_out(cx.listener(|this, e: &MouseDownEvent, _, cx| {
                if !this.resources.bounds.get().contains(&e.position) {
                    this.resources.open = false;
                    cx.notify();
                }
            }));
        for (index, &kind) in shown.iter().enumerate() {
            let detail = match kind {
                0 => "Agents keep waiting while the system frees up memory, so they may stop responding. Stopping the largest agent helps the rest.".into(),
                1 => sample.disk.map_or_else(||"Agents fail once the disk is full. Remove worktrees you no longer need.".into(),
                    |disk|format!("{} left where G3 Code keeps its data and worktrees. Agents fail once it is full. Remove worktrees you no longer need.", rounded_free(disk.available))),
                2 => "Work waits for a free CPU most of the time, so agents and builds run slowly.".into(),
                _ => "Work waits on disk reads and writes most of the time, so agents run slowly.".into(),
            };
            body = body.child(
                col()
                    .flex_none()
                    .when(index > 0, |s| s.mt(px(12.)))
                    .when(kind != 3 || !shown.contains(&2), |s| {
                        s.child(
                            title(self.pressure_title(kind))
                                .text_size(px(14.))
                                .line_height(px(16.)),
                        )
                    })
                    .child(
                        small()
                            .mt(px(4.))
                            .text_size(px(11.))
                            .max_w(px(256.))
                            .line_height(px(16.))
                            .text_color(self.dim())
                            .child(detail),
                    ),
            );
        }
        let mut footer = row()
            .flex_none()
            .flex_wrap()
            .gap_x(px(11.))
            .gap_y(px(4.))
            .mt(px(12.))
            .border_t_1()
            .border_color(self.edge())
            .pt(px(8.))
            .text_size(px(12.))
            .line_height(px(16.))
            .child(div().text_color(self.dim()).child("Dismiss notice"));
        for (i, label) in ["Until it clears", "For 1 hour", "Until tomorrow"]
            .into_iter()
            .enumerate()
            .skip(self.resources.first())
        {
            let shown = shown.clone();
            footer = footer.child(
                div()
                    .id(("hide-pressure", i))
                    .flex_none()
                    .cursor_pointer()
                    .aria_label(label)
                    .track_focus(&self.resources.actions[i])
                    .hover(|s| s.underline())
                    .focus_visible(|s| s.shadow(self.inset_focus_ring(0.)))
                    .font_weight(weight())
                    .child(label)
                    .on_click(
                        cx.listener(move |this, _, w, cx| this.hide_pressure(i, &shown, w, cx)),
                    ),
            );
        }
        Some(body.child(footer))
    }
}
