use super::*;
use std::time::Instant;

impl Workspace {
    pub(in crate::ui::settings) fn close_snooze_clock(&mut self, save: bool) {
        if let Some((index, clock)) = self.preferences.snooze_clock.take()
            && save
        {
            self.set_snooze_time(index, clock.time());
        }
    }

    fn set_snooze_time(&mut self, index: usize, time: NaiveTime) {
        let mut presets = self.snooze_presets();
        if let Some(p) = presets.get_mut(index)
            && p.day != 0
            && p.time != time
        {
            p.time = time;
            self.store_snooze(presets);
        }
    }

    // Chromium gives hour, minute and period independent stops. Typing a
    // complete number advances to the next part without leaving the editor.
    fn edit_snooze_time(
        &mut self,
        index: usize,
        part: usize,
        focus: &FocusHandle,
        key: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(preset) = self.snooze_presets().get(index).copied() else {
            return false;
        };
        let twenty_four = self.uses_24_hour_clock();
        let max_part = if twenty_four { 1 } else { 2 };
        let time = preset.time;
        let previous = self.preferences.snooze_digit.take();
        let mut advance = false;
        let next = match key {
            "left" | "right" => {
                if key == "left" && part > 0 {
                    w.focus_prev(cx);
                }
                if key == "right" && part < max_part {
                    w.focus_next(cx);
                }
                return true;
            }
            "up" | "down" => {
                let delta = if key == "up" { 1 } else { -1 };
                match part {
                    0 => time + Duration::hours(delta),
                    1 => time
                        .with_minute((time.minute() as i64 + delta).rem_euclid(60) as u32)
                        .unwrap(),
                    _ => time + Duration::hours(12),
                }
            }
            "a" | "p" if !twenty_four && part == 2 => time
                .with_hour(time.hour() % 12 + if key == "p" { 12 } else { 0 })
                .unwrap(),
            _ if part < 2 && key.len() == 1 && key.as_bytes()[0].is_ascii_digit() => {
                let digit = u32::from(key.as_bytes()[0] - b'0');
                let first =
                    previous.filter(|(h, _, at)| h == focus && at.elapsed().as_millis() < 1000);
                let number = first.as_ref().map_or(digit, |(_, n, _)| n * 10 + digit);
                let max = if part == 0 {
                    if twenty_four { 23 } else { 12 }
                } else {
                    59
                };
                let number = if number > max { digit } else { number };
                advance = first.is_some() || number > max / 10;
                if part == 0 && !twenty_four && number == 0 {
                    self.preferences.snooze_digit = Some((focus.clone(), 0, Instant::now()));
                    return true;
                }
                let next = if part == 0 {
                    if twenty_four {
                        time.with_hour(number)
                    } else {
                        time.with_hour(time.hour() / 12 * 12 + number % 12)
                    }
                } else {
                    time.with_minute(number)
                };
                next.unwrap_or(time)
            }
            _ => return false,
        };
        self.set_snooze_time(index, next);
        if advance {
            w.focus_next(cx);
        } else if let Ok(digit) = key.parse::<u32>() {
            self.preferences.snooze_digit = Some((focus.clone(), digit, Instant::now()));
        }
        true
    }

    pub(super) fn snooze_time(
        &self,
        index: usize,
        time: NaiveTime,
        w: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let twenty_four = self.uses_24_hour_clock();
        let mut parts =
            row()
                .pl(px(9.))
                .text_size(px(if self.preferences.phone { 16. } else { 14. }));
        let mut active = false;
        let mut segments = vec![
            (
                "hour",
                time.format(if twenty_four { "%H" } else { "%I" })
                    .to_string(),
            ),
            ("minute", time.format("%M").to_string()),
        ];
        if !twenty_four {
            segments.push(("period", time.format("%p").to_string()));
        }
        for (i, (name, text)) in segments.into_iter().enumerate() {
            let id: SharedString = format!("snooze-{name}-{index}").into();
            let focus = self.preferences.discovery.control(&id, cx);
            let selected = focus.is_focused(w);
            active |= selected;
            if i == 1 {
                parts = parts.child(":");
            }
            if i == 2 {
                parts = parts.child(" ");
            }
            parts = parts.child(
                div()
                    .id(id)
                    .tab_index(0)
                    .track_focus(&focus)
                    .aria_label(format!("Snooze {} {name}", index + 1))
                    .line_height(px(20.))
                    .when(selected, |s| s.bg(rgb(0x3264d6)).text_color(rgb(0xffffff)))
                    .child(text)
                    .on_key_down(cx.listener(move |this, e: &KeyDownEvent, w, cx| {
                        let mods = e.keystroke.modifiers;
                        if !mods.control
                            && !mods.platform
                            && !mods.alt
                            && this.edit_snooze_time(index, i, &focus, &e.keystroke.key, w, cx)
                        {
                            w.prevent_default();
                            cx.stop_propagation();
                            cx.notify();
                        }
                    })),
            );
        }
        let id: SharedString = format!("time-{index}").into();
        let button = self.preferences.discovery.control(&id, cx);
        let focused = button.is_focused(w);
        let clock = self
            .preferences
            .snooze_clock
            .as_ref()
            .filter(|(i, _)| *i == index);
        let trigger = button.clone();
        let value = self
            .snooze_field(active, active || focused)
            .relative()
            .child(parts)
            .child(spacer())
            .child(
                row()
                    .id(id)
                    .track_focus(&button)
                    .tab_index(0)
                    .aria_label(format!("Show time picker for snooze {}", index + 1))
                    .w(px(20.))
                    .h(px(20.))
                    .justify_center()
                    .mr(px(10.))
                    .when(clock.is_none(), |s| {
                        s.focus_visible(|s| {
                            s.border_2().border_color(rgb(if self.state.options.light {
                                0xff9900
                            } else {
                                0xffffff
                            }))
                        })
                    })
                    .child(icon("clock").size(px(14.)).text_color(self.fg()))
                    .on_click(cx.listener(move |this, _, w, cx| {
                        trigger.focus(w, cx);
                        this.preferences.snooze_clock = Some((
                            index,
                            scheduled::Clock::for_time(time, this.uses_24_hour_clock()),
                        ));
                        cx.stop_propagation();
                        cx.notify();
                    })),
            );
        if let Some((_, clock)) = clock {
            value.child(self.time_picker(clock, false, twenty_four, w, cx))
        } else {
            value
        }
    }
}
