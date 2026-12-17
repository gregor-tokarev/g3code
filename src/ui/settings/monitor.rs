use super::*;
use crate::ui::host_pressure::bytes;
use kit::component::tooltip::Tooltip;

mod history;
mod tables;
pub(in crate::ui) use history::Monitor;
use history::{Key, Point as Reading, Usage};

fn key(p: &ProcessCounters) -> Key {
    (p.pid, p.start_ticks)
}
fn cpu(p: f64) -> String {
    format!("{p:.1}%")
}
fn seconds(us: u64) -> String {
    format!("{:.2}s", us as f64 / 1e6)
}
fn memory(n: Option<u64>) -> String {
    n.map(bytes).unwrap_or_else(|| "—".into())
}

impl Workspace {
    fn resource_label(&self, label: impl Into<String>) -> Div {
        div()
            .text_size(px(10.))
            .line_height(px(14.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(self.dim().opacity(0.83))
            .child(label.into().to_uppercase())
    }

    fn monitor_note(&self, text: impl Into<SharedString>) -> Div {
        small()
            .text_size(px(11.))
            .text_color(self.dim())
            .child(text.into())
    }

    fn monitor_heading(
        &self,
        symbol: &'static str,
        label: &'static str,
        controls: Option<Div>,
    ) -> Div {
        let heading = row()
            .min_h(px(28.))
            .flex_wrap()
            .px(self.settings_inset())
            .gap(px(6.))
            .child(
                row()
                    .min_h(px(24.))
                    .when(
                        label == "Resource monitor" && self.preferences.stacked,
                        |s| s.w_full(),
                    )
                    .gap(px(8.))
                    .child(icon(symbol))
                    .child(self.settings_title(label)),
            )
            .children(controls.map(|d| d.when(!self.preferences.stacked, |s| s.ml_auto())));
        col()
            .flex_none()
            .w_full()
            .gap(px(10.))
            .child(self.settings_destination(heading, label))
    }

    fn monitor_refresh(&self, id: &'static str, cx: &Context<Self>) -> Stateful<Div> {
        self.settings_click(id, cx, |this, w, _| this.refresh_resources(w))
            .tab_index(0)
            .focus_visible(|s| s.shadow(self.inset_focus_ring(0.)))
            .aria_label("Refresh resources")
            .size(px(22.))
            .tooltip(|w, cx| Tooltip::new("Refresh resources").build(w, cx))
            .child(icon("refresh-cw").size(px(12.)))
    }

    fn monitor_status(&self, sample: &ProcessSnapshot, native: bool) -> Div {
        let partial = sample.skipped > 0 || sample.limited;
        let color = match (partial, self.state.options.light) {
            (true, true) => rgb(0x975100),
            (true, false) => rgb(0xe4a230),
            (false, true) => rgb(0x047857),
            (false, false) => rgb(0x10d594),
        };
        let status = if partial { "PARTIAL" } else { "HEALTHY" };
        row()
            .h(px(24.))
            .px(px(10.))
            .gap(px(6.))
            .rounded_full()
            .bg(color.opacity(0.08))
            .border_1()
            .border_color(color.opacity(0.24))
            .text_size(px(10.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(color)
            .child(div().size(px(6.)).rounded_full().bg(color))
            .child(if native {
                format!("NATIVE {status}")
            } else {
                status.to_string()
            })
    }

    fn monitor_overview(
        &self,
        sample: &ProcessSnapshot,
        point: &Reading,
        host: &HostResources,
    ) -> Div {
        let compact = self.preferences.phone || self.preferences.row_width < 382.;
        let inset = if compact || self.preferences.stacked {
            16.
        } else {
            20.
        };
        let cadence = row()
            .gap(px(8.))
            .child(
                div()
                    .flex_none()
                    .size(px(6.))
                    .rounded_full()
                    .bg(rgb(0x00b982)),
            )
            .child(
                self.monitor_note("Sampling every 1 second")
                    .min_w_0()
                    .whitespace_normal()
                    .text_size(px(10.))
                    .line_height(px(14.)),
            );
        let header = col().flex_none().py(px(16.)).px(px(inset)).gap(px(4.)).when(!compact, |s| s.min_h(px(90.)))
            .child(self.resource_label("G3 system footprint"))
            .child((if compact {col()} else {row()}).gap(px(12.))
                .child(small().text_color(self.dim()).line_height(px(20.)).whitespace_normal().min_w_0().when(!compact, |s| s.flex_1()).child(
                    "Live native counters for the server, providers, terminals, desktop, and the monitor itself."))
                .child(cadence.when(!compact, |s| s.flex_none().w(px(if self.preferences.stacked {84.}else{126.})))));
        let peak = sample
            .rows
            .iter()
            .filter_map(|p| p.peak)
            .reduce(u64::saturating_add);
        let [current, read, write] = point.total.rates(point.ms);
        let monitor = &self.preferences.monitor;
        let totals = monitor.observed;
        let metrics = [
            (
                "cpu",
                "Current CPU",
                current,
                format!("{} observed CPU time", seconds(totals.cpu_us)),
            ),
            (
                "memory-stick",
                "Resident memory",
                memory(point.total.memory),
                peak.map_or_else(
                    || "Combined process memory".into(),
                    |n| format!("{} combined process peaks", bytes(n)),
                ),
            ),
            (
                "activity",
                "Process count",
                point.rows.len().to_string(),
                format!(
                    "{} {} · {} {}",
                    monitor.starts,
                    if monitor.starts == 1 {
                        "start"
                    } else {
                        "starts"
                    },
                    monitor.exits,
                    if monitor.exits == 1 { "exit" } else { "exits" }
                ),
            ),
            (
                "hard-drive",
                "Read throughput",
                read,
                format!("{} observed", memory(totals.read)),
            ),
            (
                "database",
                "Write throughput",
                write,
                format!("{} observed", memory(totals.written)),
            ),
            (
                "gauge",
                "Host CPU",
                host.cpu_percent
                    .map_or_else(|| "—".into(), |v| format!("{v}%")),
                format!("{} logical CPUs", host.cpu_count),
            ),
        ];
        let columns = if self.preferences.row_width < 300. {
            1
        } else if compact {
            2
        } else {
            3
        };
        let mut card = self.settings_card().overflow_hidden().child(header);
        for metrics in metrics.chunks(columns) {
            card = card.child(
                row()
                    .items_stretch()
                    .flex_none()
                    .border_t_1()
                    .border_color(self.settings_line())
                    .children(metrics.iter().enumerate().map(
                        |(i, (symbol, name, value, caption))| {
                            col()
                                .flex_1()
                                .min_w_0()
                                .h(px(108.))
                                .px(px(inset))
                                .justify_center()
                                .gap(px(8.))
                                .when(i > 0, |s| s.border_l_1().border_color(self.settings_line()))
                                .child(
                                    row()
                                        .gap(px(8.))
                                        .child(icon(symbol).size(px(14.)))
                                        .child(self.resource_label(*name).min_w_0().truncate()),
                                )
                                .child(
                                    div()
                                        .font_family(self.code_font().to_owned())
                                        .font_weight(FontWeight::BOLD)
                                        .text_size(px(
                                            if self.preferences.stacked && value.len() > 7 {
                                                19.
                                            } else {
                                                24.
                                            },
                                        ))
                                        .line_height(px(32.))
                                        .truncate()
                                        .child(value.clone()),
                                )
                                .child(
                                    self.monitor_note(caption.clone())
                                        .text_size(px(10.))
                                        .truncate(),
                                )
                        },
                    )),
            );
        }
        let values = |usage: Usage| {
            let [cpu, read, write] = usage.rates(point.ms);
            [
                ("CPU", cpu),
                ("Memory", memory(usage.memory)),
                ("Read", read),
                ("Write", write),
            ]
        };
        let root = if self.client.local.is_some() {
            "Desktop + server"
        } else {
            "Server"
        };
        let tight = !compact && self.preferences.row_width < 555.;
        let groups = [
            (
                root,
                "1 process".to_string(),
                0x00956d,
                values(point.rows[0].3),
            ),
            (
                "Children",
                if point.rows.len() == 2 {
                    "1 process".into()
                } else {
                    format!("{} processes", point.rows.len() - 1)
                },
                0x2466d0,
                values(point.children),
            ),
            (
                "Monitor overhead",
                "In process".into(),
                0xbb7500,
                [
                    (
                        if tight { "Time" } else { "Collection" },
                        format!("{:.2} ms", sample.elapsed_us as f64 / 1000.),
                    ),
                    ("Skipped", sample.skipped.to_string()),
                    (
                        if tight { "Files" } else { "File reads" },
                        sample.proc_reads.to_string(),
                    ),
                    ("Read", bytes(sample.proc_bytes)),
                ],
            ),
        ];
        card.child(
            (if compact {
                col()
            } else {
                row().items_stretch()
            })
            .flex_none()
            .border_t_1()
            .border_color(self.settings_line())
            .children(groups.into_iter().enumerate().map(
                |(i, (label, count, color, data))| {
                    let mut group = col()
                        .min_w_0()
                        .px(px(inset))
                        .pb(px(16.))
                        .gap(px(12.))
                        .when(!compact, |s| s.flex_1())
                        .when(i > 0 && !compact, |s| {
                            s.border_l_1().border_color(self.settings_line())
                        })
                        .child(div().w_full().h(px(2.)).bg(rgb(color)))
                        .child(
                            (if tight {
                                col().items_start()
                            } else {
                                row().justify_between()
                            })
                            .gap(px(if tight { 2. } else { 6. }))
                            .when(!compact, |s| s.min_h(px(if tight { 36. } else { 28. })))
                            .child(self.resource_label(label).min_w_0().whitespace_normal())
                            .child(
                                self.monitor_note(count)
                                    .min_w_0()
                                    .whitespace_normal()
                                    .px(px(4.))
                                    .rounded(px(4.))
                                    .bg(self.fg().opacity(0.025))
                                    .text_size(px(10.)),
                            ),
                        );
                    for line in data.chunks(2) {
                        group = group.child(row().gap(px(8.)).children(line.iter().map(
                            |(label, val)| {
                                col()
                                    .min_w_0()
                                    .flex_1()
                                    .child(self.resource_label(*label).truncate())
                                    .child(
                                        small()
                                            .font_family(self.code_font().to_owned())
                                            .when(tight, |s| s.text_size(px(10.)))
                                            .truncate()
                                            .child(val.clone()),
                                    )
                            },
                        )));
                    }
                    group
                },
            )),
        )
    }

    fn monitor_host(&self, host: &HostResources, sample: &ProcessSnapshot) -> Div {
        let compact = self.preferences.phone || self.preferences.row_width < 382.;
        let column = |icon_name, name| {
            col()
                .px(px(if self.preferences.stacked { 14. } else { 20. }))
                .py(px(16.))
                .min_w_0()
                .when(!compact, |s| s.flex_1())
                .child(
                    row()
                        .gap(px(10.))
                        .pb(px(12.))
                        .h(px(36.))
                        .child(icon(icon_name).size(px(14.)))
                        .child(self.resource_label(name)),
                )
        };
        let field = |label: &'static str, value: String| {
            row()
                .h(px(37.))
                .border_t_1()
                .border_color(self.settings_line())
                .justify_between()
                .child(self.monitor_note(label))
                .child(
                    small()
                        .font_family(self.code_font().to_owned())
                        .text_size(px(11.))
                        .child(value),
                )
        };
        let power = match sample.on_battery {
            Some(true) => "Battery",
            Some(false) => "External power",
            None => "Unknown",
        };
        let left = column("battery", "Host state")
            .child(field("Power source", power.into()))
            .child(field("Logical CPUs", host.cpu_count.to_string()))
            .child(field(
                "Available memory",
                memory(host.memory.map(|r| r.available)),
            ))
            .child(field(
                "Available disk",
                memory(host.disk.map(|r| r.available)),
            ))
            .child(field("CPU pressure", format!("{:?}", host.cpu_pressure)))
            .child(field(
                "Memory pressure",
                format!("{:?}", host.memory_pressure),
            ))
            .child(field("I/O pressure", format!("{:?}", host.io_pressure)));
        let right = column("gauge", "Collection health")
            .border_color(self.settings_line())
            .when(compact, |s| s.border_t_1())
            .when(!compact, |s| s.border_l_1())
            .child(
                row()
                    .border_t_1()
                    .border_color(self.settings_line())
                    .py(px(12.))
                    .justify_between()
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .whitespace_normal()
                            .gap(px(4.))
                            .child("Native process monitor")
                            .child(self.monitor_note(if sample.limited {
                                "Scan limit reached"
                            } else if sample.skipped > 0 {
                                "Some counters unavailable"
                            } else {
                                "No reported errors"
                            })),
                    )
                    .child(self.monitor_status(sample, false)),
            )
            .child(field(
                "Collection time",
                format!("{:.2} ms", sample.elapsed_us as f64 / 1000.),
            ))
            .child(field(
                "Process scan",
                format!("{} retained", sample.rows.len()),
            ))
            .child(field("Skipped probes", sample.skipped.to_string()))
            .child(field("Server PID", sample.rows[0].pid.to_string()))
            .child(field("Server OS", self.state.server_os.clone()))
            .child(field("Architecture", self.state.server_arch.clone()))
            .when(!compact, |s| {
                s.child(field("Polling interval", "1 second".into()))
            });
        self.settings_card()
            .when(!compact, |s| s.flex_row())
            .child(left)
            .child(right)
    }

    pub(super) fn resource_monitor(&self, cx: &Context<Self>) -> Vec<Div> {
        let sample = self.resources.sample.as_ref();
        let snapshot =
            sample.and_then(|s| s.processes.as_deref()).filter(|p| {
                !p.rows.is_empty()
                    && self.preferences.monitor.latest().is_some_and(|point| {
                        point.rows.len() == p.rows.len() && p.at_ms == point.at
                    })
            });
        let refresh = self.monitor_refresh("monitor-refresh", cx);
        let controls = row()
            .gap(px(6.))
            .children(snapshot.map(|s| self.monitor_status(s, true)))
            .when(snapshot.is_some(), |s| {
                s.child(self.monitor_note(self.preferences.monitor.checked("Updated")))
            })
            .child(refresh);
        let heading = self
            .monitor_heading("activity", "Resource monitor", Some(controls))
            .mt(px(8.));
        let (Some(host), Some(snapshot), Some(point)) =
            (sample, snapshot, self.preferences.monitor.latest())
        else {
            let msg =
                if self.disconnected {
                    "Reconnect to view resources on this environment."
                } else if self.state.client_scopes.as_ref().is_some_and(|s| {
                    !s.contains(&g3_server::transport::pairing::Scope::Diagnostics)
                }) {
                    "Diagnostics access is required to view resource usage."
                } else if sample.is_some() {
                    "This server does not provide process counters."
                } else {
                    "Waiting for resource data from this environment."
                };
            return vec![heading.child(self.settings_card().p(px(16.)).child(msg))];
        };
        vec![
            heading.child(self.monitor_overview(snapshot, point, host)),
            self.monitor_heading("gauge", "Host & collection", None)
                .child(self.monitor_host(host, snapshot)),
            self.monitor_timeline(cx),
            self.monitor_tree(snapshot, point, cx),
            self.monitor_io(snapshot),
            self.monitor_children(snapshot, point, cx),
            self.monitor_history(point, cx),
        ]
    }
}
