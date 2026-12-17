use super::*;

impl Workspace {
    fn monitor_number(&self, text: impl Into<SharedString>) -> Div {
        small()
            .font_family(self.code_font().to_owned())
            .text_right()
            .child(text.into())
    }

    fn monitor_table<const N: usize>(
        &self,
        id: &'static str,
        labels: [(&'static str, f32); N],
        rows: Vec<[Div; N]>,
    ) -> Stateful<Div> {
        let width = labels.iter().map(|(_, w)| w).sum::<f32>() + 24.;
        let line = |cells: [Div; N], header| {
            row()
                .w(px(width))
                .min_w_full()
                .flex_none()
                .h(px(if header { 32. } else { 36. }))
                .px(px(12.))
                .border_t_1()
                .border_color(self.settings_line())
                .when(header, |s| s.bg(self.fg().opacity(0.035)))
                .children(
                    cells
                        .into_iter()
                        .enumerate()
                        .map(|(i, cell)| cell.w(px(labels[i].1)).flex_none().px(px(8.)).truncate()),
                )
        };
        col()
            .id(id)
            .overflow_x_scroll()
            .restrict_scroll_to_axis()
            .w_full()
            .min_w_0()
            .flex_none()
            .child(line(
                std::array::from_fn(|i| {
                    self.resource_label(labels[i].0)
                        .when(i >= 2 || i == 1 && id == "resource-averages", |s| {
                            s.text_right()
                        })
                }),
                true,
            ))
            .children(rows.into_iter().map(|row| line(row, false)))
    }

    fn category(&self, root: bool) -> Div {
        self.monitor_note(if !root {
            "Child"
        } else if self.client.local.is_some() {
            "Desktop + server"
        } else {
            "Server"
        })
    }

    fn monitor_ranges(&self, history: bool, cx: &Context<Self>) -> Div {
        let minutes = self.preferences.monitor.minutes(history);
        let buttons = row()
            .p(px(2.))
            .rounded(px(8.))
            .bg(self.fg().opacity(0.04))
            .children(
                [(5, "5m"), (15, "15m"), (30, "30m"), (60, "1h")].map(|(duration, name)| {
                    self.settings_click(
                        format!("monitor-range-{history}-{duration}"),
                        cx,
                        move |this, _, _| {
                            this.preferences.monitor.select(history, duration);
                        },
                    )
                    .tab_index(0)
                    .focus_visible(|s| s.shadow(self.inset_focus_ring(0.)))
                    .aria_label(format!("Last {duration} minutes"))
                    .h(px(24.))
                    .w(px(46.))
                    .rounded(px(6.))
                    .text_color(self.dim())
                    .when(duration == minutes, |s| {
                        s.text_color(self.fg()).bg(self.fg().opacity(0.085))
                    })
                    .child(name)
                }),
            );
        row()
            .gap(px(6.))
            .child(buttons)
            .when(history && self.preferences.row_width > 320., |s| {
                s.child(self.monitor_note(self.preferences.monitor.checked("Checked")))
            })
            .child(self.monitor_refresh(
                if history {
                    "history-refresh"
                } else {
                    "timeline-refresh"
                },
                cx,
            ))
    }

    pub(super) fn monitor_timeline(&self, cx: &Context<Self>) -> Div {
        let minutes = self.preferences.monitor.minutes(false);
        let timeline = self.preferences.monitor.timeline(false);
        let controls = self.monitor_ranges(false, cx);
        let colors = [self.fg().opacity(0.72), rgb(0x296dd2), rgb(0xd98e00)];
        let legend = row().gap(px(14.)).children(
            ["CPU average", "I/O reads", "I/O writes"]
                .into_iter()
                .zip(colors)
                .map(|(label, color)| {
                    row()
                        .gap(px(6.))
                        .child(div().w(px(12.)).h(px(6.)).rounded_full().bg(color))
                        .child(self.monitor_note(label).text_size(px(10.)))
                }),
        );
        let mut peaks = [0.0_f64; 3];
        let series = timeline
            .buckets
            .iter()
            .map(|b| {
                let values = [
                    b.total.cpu_us,
                    b.total.read.unwrap_or_default(),
                    b.total.written.unwrap_or_default(),
                ]
                .map(|n| n as f64 / b.ms.max(1) as f64);
                for i in 0..3 {
                    peaks[i] = peaks[i].max(values[i]);
                }
                values
            })
            .collect::<Vec<_>>();
        let plot = row()
            .flex_none()
            .h(px(128.))
            .border_1()
            .border_color(self.settings_line())
            .rounded(px(8.))
            .p(px(8.))
            .children(series.iter().enumerate().map(|(i, values)| {
                let bucket = &timeline.buckets[i];
                let [cpu, r, w] = bucket.total.rates(bucket.ms);
                let age = (timeline.buckets.len() - 1 - i) * minutes as usize * 60
                    / timeline.buckets.len();
                let tip = format!(
                    "{}m {}s ago · CPU {cpu} · Read {r} · Write {w}",
                    age / 60,
                    age % 60
                );
                row()
                    .id(("monitor-bucket", i))
                    .h_full()
                    .flex_1()
                    .min_w_0()
                    .items_end()
                    .justify_center()
                    .gap(px(1.))
                    .when(bucket.ms > 0, |s| {
                        s.tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
                    })
                    .children(values.iter().enumerate().map(|(i, &v)| {
                        let h = if v == 0. {
                            0.
                        } else {
                            (106. * v / peaks[i]).max(1.)
                        };
                        div()
                            .flex_1()
                            .max_w(px(5.))
                            .h(px(h as f32))
                            .rounded_t(px(2.))
                            .bg(colors[i])
                    }))
            }));
        let rows = timeline
            .rows
            .iter()
            .map(|((pid, _), p)| {
                [
                    small().font_weight(weight()).child(p.name.clone()),
                    self.category(p.root),
                    self.monitor_number(seconds(p.total.cpu_us)),
                    self.monitor_number(cpu(p.peak_cpu)),
                    self.monitor_number(memory(p.total.memory)),
                    self.monitor_number(memory(p.total.read)),
                    self.monitor_number(memory(p.total.written)),
                    self.monitor_number(p.samples.to_string()),
                    self.monitor_number(pid.to_string()),
                ]
            })
            .collect();
        let table = self.monitor_table(
            "resource-history",
            [
                ("Process", 236.),
                ("Category", 124.),
                ("CPU time", 96.),
                ("Peak CPU", 104.),
                ("Peak mem", 110.),
                ("Read", 108.),
                ("Write", 108.),
                ("Samples", 84.),
                ("PID", 80.),
            ],
            rows,
        );
        self.monitor_heading("hard-drive", "Resource timeline", Some(controls))
            .child(
                self.settings_card()
                    .overflow_hidden()
                    .child(
                        col()
                            .py(px(16.))
                            .px(px(20.))
                            .gap(px(10.))
                            .child(legend)
                            .child(plot),
                    )
                    .child(table),
            )
    }

    pub(super) fn monitor_tree(
        &self,
        snapshot: &ProcessSnapshot,
        point: &Reading,
        cx: &Context<Self>,
    ) -> Div {
        let mut rows = Vec::new();
        let mut stack = vec![(0usize, 0usize)];
        let mut seen = HashSet::new();
        while let Some((index, depth)) = stack.pop() {
            let proc = &snapshot.rows[index];
            let key = key(proc);
            if !seen.insert(proc.pid) {
                continue;
            }
            let root = proc.parent.is_none();
            let children = snapshot
                .rows
                .iter()
                .enumerate()
                .filter(|(_, p)| p.parent == Some(proc.pid));
            let nested = children.clone().next().is_some();
            let closed = self.preferences.monitor.closed.contains(&key);
            if !closed {
                stack.extend(children.rev().map(|(index, _)| (index, depth + 1)));
            }
            let toggle = self
                .settings_click(
                    format!("monitor-pid-{}", proc.pid),
                    cx,
                    move |this, _, _| {
                        let hidden = &mut this.preferences.monitor.closed;
                        if !hidden.remove(&key) {
                            hidden.insert(key);
                        }
                    },
                )
                .aria_label(format!(
                    "{} {}",
                    if closed { "Expand" } else { "Collapse" },
                    proc.name
                ))
                .tab_index(0)
                .focus_visible(|s| s.shadow(self.inset_focus_ring(0.)))
                .size(px(18.))
                .child(
                    icon(if closed {
                        "chevron-right"
                    } else {
                        "chevron-down"
                    })
                    .size(px(12.)),
                );
            let name = row()
                .gap(px(8.))
                .child(div().w(px(10. * depth.min(8) as f32)).flex_none())
                .child(
                    div()
                        .size(px(18.))
                        .flex_none()
                        .when(nested, |s| s.child(toggle)),
                )
                .child(
                    div()
                        .flex_none()
                        .size(px(6.))
                        .rounded_full()
                        .bg(rgb(if root { 0x9e5afa } else { 0x08bc8a })),
                )
                .child(
                    small()
                        .truncate()
                        .font_weight(weight())
                        .child(proc.name.clone()),
                );
            let [cpu, r, w] = point.rows[index].3.rates(point.ms);
            rows.push([
                name,
                self.category(root),
                self.monitor_number(cpu),
                self.monitor_number(seconds(proc.cpu_us)),
                self.monitor_number(memory(proc.resident)),
                self.monitor_number(r),
                self.monitor_number(w),
                self.monitor_number(proc.pid.to_string()),
            ]);
        }
        self.monitor_heading(
            "cpu",
            "Live process tree",
            Some(self.monitor_note("Identity by PID + start time")),
        )
        .child(
            self.settings_card()
                .overflow_hidden()
                .child(self.monitor_table(
                    "resource-tree",
                    [
                        ("Process", 256.),
                        ("Category", 138.),
                        ("CPU", 78.),
                        ("CPU time", 106.),
                        ("Memory", 112.),
                        ("Read", 112.),
                        ("Write", 112.),
                        ("PID", 84.),
                    ],
                    rows,
                )),
        )
    }

    pub(super) fn monitor_io(&self, sample: &ProcessSnapshot) -> Div {
        let card = self.settings_card().overflow_hidden();
        let card = if sample.proc_reads > 0 {
            card.child(self.monitor_note("These are the process files read during the last sample. Logical reads can come from memory and do not imply physical disk activity.").px(px(20.)).py(px(12.)))
                .child(self.monitor_table("monitor-io",[
                    ("Component",170.),("Operation",138.),("Logical read",126.),("Count",88.),("Time",104.)
                ], vec![[
                    small().child("Resource monitor"), self.monitor_note("Read procfs"),
                    self.monitor_number(bytes(sample.proc_bytes)), self.monitor_number(sample.proc_reads.to_string()),
                    self.monitor_number(format!("{:.2} ms",sample.proc_read_us as f64 / 1000.))
                ]]))
        } else {
            card.child(
                self.monitor_note("No application I/O counters reported.")
                    .p(px(16.)),
            )
        };
        self.monitor_heading(
            "database",
            "Instrumented application I/O",
            Some(self.monitor_note("Logical bytes by operation")),
        )
        .child(card)
    }

    fn monitor_stats(&self, values: [(&'static str, String); 4]) -> Div {
        let mut card = self.settings_card().overflow_hidden();
        for group in values.chunks(if self.preferences.stacked { 2 } else { 4 }) {
            card = card.child(row().items_stretch().children(group.iter().enumerate().map(
                |(i, (label, value))| {
                    col()
                        .flex_1()
                        .py(px(12.))
                        .px(px(16.))
                        .gap(px(6.))
                        .when(i > 0, |s| s.border_l_1().border_color(self.settings_line()))
                        .child(self.resource_label(*label))
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .font_family(self.code_font().to_owned())
                                .text_size(px(18.))
                                .child(value.clone()),
                        )
                },
            )));
        }
        card
    }

    pub(super) fn monitor_children(
        &self,
        sample: &ProcessSnapshot,
        point: &Reading,
        cx: &Context<Self>,
    ) -> Div {
        let controls = row()
            .gap(px(6.))
            .child(self.monitor_note(self.preferences.monitor.checked("Checked")))
            .child(self.monitor_refresh("children-refresh", cx));
        let values = [
            ("Child processes", (point.rows.len() - 1).to_string()),
            ("CPU", point.children.rates(point.ms)[0].clone()),
            ("Memory", memory(point.children.memory)),
            ("Server PID", sample.rows[0].pid.to_string()),
        ];
        let mut card = self.monitor_stats(values);
        if point.rows.len() == 1 {
            card = card.child(
                self.monitor_note("No child processes observed.")
                    .h(px(68.))
                    .px(px(16.))
                    .py(px(24.))
                    .border_t_1()
                    .border_color(self.settings_line()),
            );
        } else {
            let rows = point
                .rows
                .iter()
                .skip(1)
                .map(|((pid, _), name, _, u)| {
                    [
                        small().child(name.clone()),
                        self.monitor_note(pid.to_string()),
                        self.monitor_number(u.rates(point.ms)[0].clone()),
                        self.monitor_number(memory(u.memory)),
                        self.monitor_number(memory(u.read)),
                        self.monitor_number(memory(u.written)),
                    ]
                })
                .collect();
            card = card.child(self.monitor_table(
                "resource-children",
                [
                    ("Name", 168.),
                    ("PID", 84.),
                    ("CPU", 86.),
                    ("Memory", 110.),
                    ("Read", 110.),
                    ("Write", 110.),
                ],
                rows,
            ));
        }
        self.monitor_heading("activity", "Live Processes", Some(controls))
            .child(card)
    }

    pub(super) fn monitor_history(&self, point: &Reading, cx: &Context<Self>) -> Div {
        let data = self.preferences.monitor.timeline(true);
        let stats = self.monitor_stats([
            ("CPU time", seconds(data.total.cpu_us)),
            ("Samples", data.samples.to_string()),
            (
                "Interval",
                if point.ms == 0 {
                    "—".into()
                } else {
                    format!("{:.1} s", point.ms as f64 / 1000.)
                },
            ),
            ("Processes", data.rows.len().to_string()),
        ]);
        let max = data
            .buckets
            .iter()
            .fold(1.0_f64, |max, b| max.max(b.peak_cpu));
        let graph = row()
            .items_end()
            .p(px(8.))
            .gap(px(4.))
            .h(px(112.))
            .bg(self.fg().opacity(0.015))
            .children(data.buckets.iter().enumerate().map(|(i, b)| {
                let average = b.total.cpu_us as f64 / (10. * b.ms.max(1) as f64);
                let text = format!("Avg {}, peak {}", cpu(average), cpu(b.peak_cpu));
                let bar = |value: f64, opacity| {
                    div()
                        .absolute()
                        .bottom_0()
                        .w_full()
                        .rounded_t(px(3.))
                        .h(px((96. * value / max).clamp(2., 96.) as f32))
                        .bg(self.fg().opacity(opacity))
                };
                div()
                    .id(("resource-average", i))
                    .relative()
                    .flex_1()
                    .h_full()
                    .when(b.ms > 0, |s| {
                        s.tooltip(move |w, cx| Tooltip::new(text.clone()).build(w, cx))
                            .child(bar(b.peak_cpu, 0.15))
                            .child(bar(average, 0.60))
                    })
            }));
        let rows = data
            .rows
            .iter()
            .map(|(k, p)| {
                let current = point
                    .rows
                    .iter()
                    .find(|row| row.0 == *k)
                    .map_or_else(|| "—".into(), |r| r.3.rates(point.ms)[0].clone());
                [
                    small()
                        .pl(px(if p.root { 0. } else { 12. }))
                        .font_weight(weight())
                        .child(p.name.clone()),
                    self.monitor_number(seconds(p.total.cpu_us)),
                    self.monitor_number(current),
                    self.monitor_number(p.total.rates(p.ms)[0].clone()),
                    self.monitor_number(cpu(p.peak_cpu)),
                    self.monitor_number(memory(p.total.memory)),
                    self.monitor_number(p.samples.to_string()),
                    self.monitor_number(k.0.to_string()),
                ]
            })
            .collect();
        let table = self.monitor_table(
            "resource-averages",
            [
                ("Process", 222.),
                ("CPU time", 96.),
                ("Current", 98.),
                ("Average", 98.),
                ("Peak", 98.),
                ("Max mem", 100.),
                ("Samples", 102.),
                ("PID", 96.),
            ],
            rows,
        );
        self.monitor_heading(
            "chart-line",
            "Resource History",
            Some(self.monitor_ranges(true, cx)),
        )
        .child(
            stats
                .child(
                    div()
                        .border_t_1()
                        .border_color(self.settings_line())
                        .px(px(20.))
                        .py(px(12.))
                        .child(graph),
                )
                .child(table),
        )
    }
}
