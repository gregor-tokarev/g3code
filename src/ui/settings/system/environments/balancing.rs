//! Device-local machine preferences for new drafts in shared repositories.
use super::*;

const PREFERENCES: [&str; 4] = ["Prefer", "Normal", "Less often", "Manual only"];
const WEIGHTS: [u8; 4] = [100, 50, 25, 0];

fn preference(weight: u8) -> &'static str {
    PREFERENCES[WEIGHTS.iter().position(|w| *w == weight).unwrap_or(1)]
}

impl Workspace {
    pub(in crate::ui) fn balance_polling(&self, cx: &App) -> bool {
        self.device_sidebar.load_balancing()
            && self.writable_host()
            && !self.other_hosts(cx).is_empty()
    }

    fn update_balancing(
        &mut self,
        enabled: bool,
        weight: Option<(String, u8)>,
        cx: &mut Context<Self>,
    ) {
        if let Err(error) = self.device_sidebar.save_balancing(enabled, weight) {
            self.toast = Some(format!(
                "Could not save load balancing preferences. {error}"
            ));
            return;
        }
        cx.notify();
    }

    pub(in crate::ui::settings) fn set_load_weight(&mut self, value: &str, cx: &mut Context<Self>) {
        let Some(ChoiceTarget::Environment(key)) = self.preferences.choice_target.take() else {
            return;
        };
        let Some(index) = PREFERENCES.iter().position(|p| *p == value) else {
            return;
        };
        if self.device_sidebar.load_balancing()
            && self
                .machines(cx)
                .iter()
                .any(|m| Endpoint::state_key(m.endpoint.as_ref()) == key)
        {
            self.update_balancing(true, Some((key, WEIGHTS[index])), cx);
        }
    }

    pub(super) fn load_setting_stops(&self, stops: &mut Vec<FocusHandle>, cx: &App) {
        let machines = self.machines(cx);
        if machines.len() < 2 {
            return;
        }
        let discovery = &self.preferences.discovery;
        stops.push(discovery.control(&"load-balancing".into(), cx));
        stops.push(discovery.control(&"load-enabled".into(), cx));
        if self.preferences.expanded.contains("load-balancing")
            && self.device_sidebar.load_balancing()
        {
            for m in machines {
                let key = Endpoint::state_key(m.endpoint.as_ref());
                stops.push(discovery.control(&format!("load-weight-{key}").into(), cx));
            }
        }
    }

    pub(super) fn load_settings(&self, machines: &[Machine], cx: &Context<Self>) -> Div {
        let open = self.preferences.expanded.contains("load-balancing");
        let enabled = self.device_sidebar.load_balancing();
        let header = self
            .preferences
            .discovery
            .control(&"load-balancing".into(), cx);
        let switch = self
            .preferences
            .discovery
            .control(&"load-enabled".into(), cx);
        let mut rows = Vec::new();
        let mut summary = Vec::new();
        for machine in machines {
            let key = Endpoint::state_key(machine.endpoint.as_ref());
            let machine_weight = self.device_sidebar.load_weight(&key);
            let current = preference(machine_weight);
            if enabled && machine_weight != 50 {
                summary.push(format!("{} {}", machine.name, current.to_lowercase()));
            }
            if !open {
                continue;
            }
            let trigger = if enabled {
                let handle = self
                    .preferences
                    .discovery
                    .control(&format!("load-weight-{key}").into(), cx);
                let select = self.choice_for(
                    ("load-weight", Some(ChoiceTarget::Environment(key))),
                    current,
                    &PREFERENCES,
                    144.,
                    cx,
                );
                self.reveal_environment_control(select, &handle)
            } else {
                row()
                    .w(px(144.))
                    .h(px(28.))
                    .flex_none()
                    .px(px(9.))
                    .justify_between()
                    .border_1()
                    .border_color(self.edge())
                    .rounded(px(8.))
                    .opacity(0.5)
                    .child(self.tr(current))
                    .child(icon("chevron-down").size(px(12.)))
            };
            rows.push(
                row()
                    .w_full()
                    .gap(px(12.))
                    .px(self.settings_inset())
                    .py(px(10.))
                    .child(icon(machine.glyph).size(px(14.)).text_color(self.dim()))
                    .child(
                        col()
                            .min_w_0()
                            .flex_1()
                            .child(
                                div()
                                    .truncate()
                                    .font_weight(weight())
                                    .child(broadcast::label(machine.name.clone(), cx)),
                            )
                            .child(
                                small()
                                    .text_color(self.dim())
                                    .truncate()
                                    .child(broadcast::label(machine.label(), cx)),
                            ),
                    )
                    .child(trigger),
            );
        }
        let summary = if enabled {
            summary.join(" · ")
        } else {
            "Off".to_owned()
        };
        let title = self
            .settings_control("load-balancing", cx, |this, window, cx| {
                this.preferences
                    .discovery
                    .control(&"load-balancing".into(), cx)
                    .focus(window, cx);
                if !this.preferences.expanded.remove("load-balancing") {
                    this.preferences.expanded.insert("load-balancing");
                }
            })
            .map(|s| self.environment_control_focus(s, &header, 2.))
            .aria_label("Load balancing")
            .aria_expanded(open)
            .flex_1()
            .min_w_0()
            .h(px(44.))
            .justify_start()
            .px(self.settings_inset())
            .child(
                icon(if open {
                    "chevron-down"
                } else {
                    "chevron-right"
                })
                .size(px(13.))
                .text_color(self.dim()),
            )
            .child(self.tr("Load balancing"))
            .child(
                small()
                    .min_w_0()
                    .truncate()
                    .text_color(self.dim())
                    .font_weight(FontWeight::NORMAL)
                    .child(broadcast::label(summary, cx)),
            );
        let toggle = self
            .settings_control("load-enabled", cx, |this, window, cx| {
                this.preferences
                    .discovery
                    .control(&"load-enabled".into(), cx)
                    .focus(window, cx);
                this.update_balancing(!this.device_sidebar.load_balancing(), None, cx);
            })
            .map(|s| self.environment_control_focus(s, &switch, 0.))
            .aria_label("Automatically balance load")
            .rounded_full()
            .h(px(if self.preferences.phone { 22. } else { 18. }))
            .child(self.toggle_track(enabled));
        let mut parts = vec![
            row()
                .w_full()
                .pr(self.settings_inset())
                .child(title)
                .child(toggle),
        ];
        if open {
            parts.push(small().text_color(self.dim()).px(self.settings_inset()).py(px(10.))
                .child(self.tr("New threads in shared projects start on the machine with the most free CPU and memory, weighted by each machine's preference.")));
            parts.extend(rows);
        }
        self.settings_destination(self.group(parts), "Load balancing")
    }
}
