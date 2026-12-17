use super::*;
use crate::ui::host_pressure::bytes;

fn capacity(reading: ResourceBytes) -> (Option<u8>, String) {
    let used = reading.total.saturating_sub(reading.available);
    let fill =
        (reading.total > 0).then(|| (100. * used as f64 / reading.total as f64).round() as u8);
    (fill, format!("{} / {}", bytes(used), bytes(reading.total)))
}

impl Workspace {
    pub(super) fn resource_rows(&self) -> Option<Div> {
        if self.disconnected || !self.detail_enabled("machineLoad") {
            return None;
        }
        let sample = self.resources.sample.as_ref()?;
        let cpu_pressure = sample.cpu_pressure.max(sample.io_pressure);
        let cpu_tip = if cpu_pressure != Pressure::Normal {
            "Work waits for a free CPU or for the disk, so agents run slowly.".to_owned()
        } else if sample.cpu_count == 1 {
            "1 CPU".to_owned()
        } else {
            format!("{} CPUs", sample.cpu_count)
        };
        let (memory, memory_text) = sample
            .memory
            .map(capacity)
            .unwrap_or_else(|| (None, "Unavailable".into()));
        let disk = sample.disk.map(capacity);
        let longest = disk
            .as_ref()
            .map_or(0, |(_, text)| text.len())
            .max(memory_text.len());
        let value_width = (longest as f32 * 6.15).ceil().clamp(80., 135.);
        let gauge = |id: &'static str,
                     label: &'static str,
                     fill: Option<u8>,
                     text: String,
                     pressure: Pressure,
                     tip: String| {
            let over = self.over();
            let ink = match pressure {
                Pressure::Normal => self.dim(),
                Pressure::Elevated => rgb(0xfd9e28),
                Pressure::Severe => rgb(0xff5353),
            };
            row()
                .id(id)
                .h(px(24.))
                .flex_none()
                .px(px(10.))
                .gap(px(12.))
                .rounded(px(8.))
                .text_size(px(12.))
                .text_color(self.dim())
                .hover(move |s| s.bg(over))
                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                .child(
                    div()
                        .w(px(47.))
                        .font_weight(FontWeight::NORMAL)
                        .child(label),
                )
                .child(match fill {
                    None => spacer(),
                    Some(n) => div()
                        .flex_1()
                        .min_w(px(24.))
                        .h(px(3.))
                        .rounded_full()
                        .bg(self
                            .dim()
                            .opacity(if self.state.options.light { 0.3 } else { 0.2 }))
                        .when(n > 0, |s| {
                            s.child(
                                div()
                                    .h_full()
                                    .min_w(px(6.))
                                    .w(relative(n.min(100) as f32 / 100.))
                                    .rounded_full()
                                    .bg(ink),
                            )
                        }),
                })
                .child(
                    div()
                        .text_right()
                        .w(px(value_width))
                        .whitespace_nowrap()
                        .text_color(if fill.is_some() && pressure == Pressure::Normal {
                            self.fg().opacity(0.8)
                        } else {
                            ink
                        })
                        .child(text),
                )
        };
        let memory_tip = match sample.memory {
            None => "Unavailable".into(),
            Some(_) if sample.memory_pressure != Pressure::Normal => {
                "Agents keep waiting while the system frees up memory.".into()
            }
            Some(m) => format!("{} available", bytes(m.available)),
        };
        let cpu = sample.cpu_percent;
        let mut rows = col()
            .flex_none()
            .w_full()
            .child(gauge(
                "load-cpu",
                "CPU",
                cpu,
                cpu.map_or_else(|| "Unavailable".into(), |n| format!("{n}%")),
                cpu_pressure,
                cpu_tip,
            ))
            .child(gauge(
                "load-memory",
                "Memory",
                memory,
                memory_text,
                sample.memory_pressure,
                memory_tip,
            ));
        if let (Some(reading), Some((fill, text))) = (sample.disk, disk) {
            let warning = match sample.disk_pressure {
                Pressure::Normal => "",
                Pressure::Elevated => "Running low on disk space · ",
                Pressure::Severe => "Almost out of disk space · ",
            };
            let tip = format!(
                "{warning}{} free of {}\n{}% used",
                bytes(reading.available),
                bytes(reading.total),
                fill.unwrap_or_default()
            );
            rows = rows.child(gauge(
                "load-disk",
                "Disk",
                fill,
                text,
                sample.disk_pressure,
                tip,
            ));
        }
        Some(rows)
    }
}
