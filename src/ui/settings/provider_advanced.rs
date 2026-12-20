use super::*;
use kit::component::tooltip::Tooltip;
use std::collections::BTreeMap;

const INTERVAL: &str = "power.provider-interval";
const IDLE: &str = "idle-compaction";
const PER_PROVIDER: &str = "instance-compaction";
const IDLE_OPTIONS: &[&str] = &[
    "When you return",
    "Before the cache expires (beta)",
    "Never",
];
pub(super) const INSTANCE_IDLE_OPTIONS: &[&str] = &[
    "Use default",
    IDLE_OPTIONS[0],
    IDLE_OPTIONS[1],
    IDLE_OPTIONS[2],
];
pub(super) const INSTANCE_IDLE_DETAIL: &str = "When to compact an idle thread over 200,000 tokens: after you return, just before its prompt cache expires, or never. Overrides the default in Providers > Advanced.";

pub(super) fn store_instance_idle(prefs: &mut BTreeMap<String, String>, id: &str, value: &str) {
    let key = format!("idle-compaction.{id}");
    if value == INSTANCE_IDLE_OPTIONS[0] {
        prefs.remove(&key);
    } else {
        prefs.insert(key, value.to_owned());
    }
}

impl Workspace {
    fn default_provider_interval(&self) -> u64 {
        match self.preference("background-activity", "Balanced") {
            "Battery saver" => 900,
            "Performance" => 60,
            _ => 300,
        }
    }

    fn save_interval(&mut self, value: u64) {
        let value = value.min(86400);
        let default = self.default_provider_interval();
        if value == default {
            if self.state.options.preferences.remove(INTERVAL).is_some() {
                self.save_settings();
            }
        } else if self.power_seconds(0) != value
            || self
                .state
                .options
                .preferences
                .get(INTERVAL)
                .map(String::as_str)
                != Some(value.to_string().as_str())
        {
            self.state
                .options
                .preferences
                .insert(INTERVAL.into(), value.to_string());
            self.save_settings();
        }
    }

    fn step_interval(&mut self, more: bool, win: &mut Window, cx: &mut Context<Self>) {
        let Some(input) = self.preferences.inputs.get(INTERVAL).cloned() else {
            return;
        };
        let value = input
            .read(cx)
            .value()
            .parse::<u64>()
            .unwrap_or_else(|_| self.power_seconds(0));
        let next = if more {
            value.saturating_add(30).min(86400)
        } else {
            value.saturating_sub(30)
        };
        input.update(cx, |s, cx| {
            s.set_value(next.to_string(), win, cx);
            s.focus(win, cx)
        });
        self.save_interval(next);
        cx.notify();
    }

    pub(super) fn health_key(
        &mut self,
        key: &str,
        win: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(input) = self.preferences.inputs.get(INTERVAL).cloned() else {
            return false;
        };
        if !input.read(cx).focus_handle(cx).is_focused(win) {
            return false;
        }
        match key {
            "up" | "down" => self.step_interval(key == "up", win, cx),
            "escape" if input.read(cx).value().as_ref() != self.power_seconds(0).to_string() => {
                let seconds = self.power_seconds(0).to_string();
                input.update(cx, |s, cx| s.set_value(seconds, win, cx));
            }
            _ => return false,
        }
        true
    }

    pub(super) fn provider_advanced(&mut self, win: &mut Window, cx: &mut Context<Self>) -> Div {
        let phone = self.preferences.phone;
        let height = px(if phone { 32. } else { 28. });
        let seconds = self.power_seconds(0);
        let field = if let Some(input) = self.preferences.inputs.get(INTERVAL) {
            input.clone()
        } else {
            let input = cx.new(|cx| InputState::new(win, cx).default_value(seconds.to_string()));
            cx.subscribe_in(&input, win, |this, field, e: &InputEvent, win, cx| {
                if !matches!(e, InputEvent::Blur | InputEvent::PressEnter { .. })
                    || this.preferences.inputs.get(INTERVAL) != Some(field)
                {
                    return;
                }
                if let Ok(value) = field.read(cx).value().trim().parse::<u64>() {
                    this.save_interval(value);
                }
                let saved = this.power_seconds(0).to_string();
                field.update(cx, |s, cx| s.set_value(saved, win, cx));
                if matches!(e, InputEvent::PressEnter { .. }) {
                    this.focus.focus(win, cx);
                }
                cx.notify();
            })
            .detach();
            self.preferences.inputs.insert(INTERVAL, input.clone());
            input
        };
        let focused = field.read(cx).focus_handle(cx).is_focused(win);
        let expected = seconds.to_string();
        if !focused && field.read(cx).value().as_ref() != expected {
            field.update(cx, |s, cx| s.set_value(expected, win, cx));
        }
        let step = |more: bool| {
            self.settings_click(format!("health-step-{more}"), cx, move |this, w, cx| {
                this.step_interval(more, w, cx)
            })
            .aria_label(if more {
                "Increase provider health check interval"
            } else {
                "Decrease provider health check interval"
            })
            .size(height)
            .child(icon(if more { "plus" } else { "minus" }).size(px(14.)))
        };
        let interval = row()
            .flex_none()
            .gap(px(8.))
            .child(
                row()
                    .w(px(128.))
                    .h(height)
                    .rounded(px(8.))
                    .border_1()
                    .border_color(if focused {
                        self.settings_accent()
                    } else {
                        self.edge()
                    })
                    .bg(self.surface())
                    .child(step(false))
                    .child(
                        self.editable_input(&field, cx)
                            .flex_1()
                            .text_center()
                            .text_size(px(if phone { 16. } else { 14. }))
                            .h(height - px(2.))
                            .bordered(false)
                            .appearance(false)
                            .aria_label("Provider health check interval in seconds"),
                    )
                    .child(step(true)),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(self.dim())
                    .child("seconds"),
            );
        let default_seconds = self.default_provider_interval();
        let has_override =
            seconds != default_seconds || self.state.options.preferences.contains_key(INTERVAL);
        let policy_tip = chat::action_hint(
            row()
                .id("provider-health-tip")
                .justify_center()
                .size(px(16.))
                .child(icon("info").size(px(14.)).text_color(self.dim())),
            "This interval is configured here, then the shared Background activity policy decides whether provider probes may run when the timer fires. Custom intervals appear as Advanced in Maintenance settings.",
        );
        let info = row()
            .id("provider-health-info")
            .gap(px(5.))
            .child(policy_tip)
            .when(has_override, |s| {
                s.child(
                    self.settings_click("reset-provider-health", cx, |this, _, _| {
                        this.preferences.inputs.remove(INTERVAL);
                        this.state.options.preferences.remove(INTERVAL);
                        this.save_settings();
                    })
                    .aria_label("Reset provider health check interval to default")
                    .tooltip(|w, cx| Tooltip::new("Reset").build(w, cx))
                    .size(px(18.))
                    .child(icon("undo-2").size(px(12.))),
                )
            });
        let health = self.settings_row_with_reset(
            "Health check interval",
            "Refresh provider status, versions, and models in the background. Set to 0 to disable.",
            interval,
            Some(info),
        );
        let mode = self.preference(IDLE, IDLE_OPTIONS[0]);
        let reset = (mode != IDLE_OPTIONS[0]).then(|| {
            self.settings_click("reset-idle-compaction", cx, |this, _, _| {
                this.state.options.preferences.remove(IDLE);
                this.save_settings();
            })
            .aria_label("Reset compact idle threads to default")
            .tooltip(|w, cx| Tooltip::new("Reset").build(w, cx))
            .size(px(18.))
            .child(icon("undo-2").size(px(12.)))
        });
        let control = self.choice(IDLE, mode, IDLE_OPTIONS, 264., cx);
        let compact=self.thread_row((IDLE, "Compact idle threads"),"When to compact an idle Claude thread over 200,000 tokens: after you return, just before its prompt cache expires, or never. Each Claude provider can override this.",control,reset,win, cx);
        self.section("Advanced", vec![health, compact])
    }

    pub(super) fn instance_idle_mode(&self, p: &Provider, cx: &Context<Self>) -> Div {
        let options = INSTANCE_IDLE_OPTIONS;
        let current = self.preference(&format!("idle-compaction.{}", p.name), options[0]);
        let stacked = self.preferences.stacked;
        let width = if stacked {
            self.preferences.row_width
        } else {
            264.
        };
        // Only the global row under Advanced is a Settings search result.
        self.setting_layout()
            .child(
                self.settings_label("Compact idle threads", INSTANCE_IDLE_DETAIL)
                    .when(stacked, |s| s.flex_none().w_full()),
            )
            .child(self.choice(PER_PROVIDER, current, options, width, cx))
            .px_0()
            .border_t_1()
            .border_color(self.settings_line())
    }

    pub(super) fn set_instance_idle(&mut self, value: &str) {
        let Some(id) = self.preferences.provider.as_ref() else {
            return;
        };
        store_instance_idle(&mut self.state.options.preferences, id, value);
        self.save_settings();
    }
}
