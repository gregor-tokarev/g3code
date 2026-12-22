use super::*;
mod time;
use chrono::{DateTime, Datelike, Duration, Local, NaiveTime, TimeZone, Timelike};
use serde::{Deserialize, Serialize};

pub(super) const KEY: &str = "snooze-options";
const LIMIT: usize = 8;
const MAX_MINUTES: u32 = 30 * 24 * 60;
const WHEN: [&str; 10] = [
    "In",
    "Today",
    "Tomorrow",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];
const DAY_KEYS: [&str; LIMIT] = [
    "snooze-day0",
    "snooze-day1",
    "snooze-day2",
    "snooze-day3",
    "snooze-day4",
    "snooze-day5",
    "snooze-day6",
    "snooze-day7",
];
const UNIT_KEYS: [&str; LIMIT] = [
    "snooze-unit0",
    "snooze-unit1",
    "snooze-unit2",
    "snooze-unit3",
    "snooze-unit4",
    "snooze-unit5",
    "snooze-unit6",
    "snooze-unit7",
];
const INPUT_KEYS: [&str; LIMIT] = [
    "snooze-edit0",
    "snooze-edit1",
    "snooze-edit2",
    "snooze-edit3",
    "snooze-edit4",
    "snooze-edit5",
    "snooze-edit6",
    "snooze-edit7",
];

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
struct Preset {
    day: usize,
    minutes: u32,
    time: NaiveTime,
    // A selected display unit is local to this visit to Settings.
    #[serde(skip)]
    factor: Option<u32>,
}

pub(super) struct Rows {
    source: String,
    presets: Vec<Preset>,
}

impl SettingsState {
    pub(super) fn clear_snooze_editor(&mut self) {
        self.snooze_rows = None;
        self.snooze_digit = None;
        self.snooze_clock = None;
        self.focus_snooze = None;
        for key in INPUT_KEYS {
            self.inputs.remove(key);
        }
    }
}

fn candidates() -> [Preset; LIMIT] {
    let preset = |day, minutes, h| Preset {
        day,
        minutes,
        time: NaiveTime::from_hms_opt(h, 0, 0).unwrap(),
        factor: None,
    };
    [
        preset(0, 60, 9),
        preset(0, 180, 9),
        preset(1, 60, 18),
        preset(2, 60, 9),
        preset(3, 60, 9),
        preset(0, 30, 9),
        preset(8, 60, 9),
        preset(0, 1440, 9),
    ]
}

fn unit(minutes: u32) -> (u32, usize) {
    if minutes.is_multiple_of(1440) {
        (1440, 2)
    } else if minutes.is_multiple_of(60) {
        (60, 1)
    } else {
        (1, 0)
    }
}

fn units(amount: u32) -> [&'static str; 3] {
    if amount == 1 {
        ["minute", "hour", "day"]
    } else {
        ["minutes", "hours", "days"]
    }
}

struct Wake {
    time: i64,
    label: String,
    when: String,
}

impl Preset {
    fn editor_unit(self) -> (u32, usize) {
        match self.factor {
            Some(1) => (1, 0),
            Some(60) if self.minutes.is_multiple_of(60) => (60, 1),
            _ => unit(self.minutes),
        }
    }

    fn same(&self, other: &Self) -> bool {
        self.day == other.day
            && if self.day == 0 {
                self.minutes == other.minutes
            } else {
                self.time == other.time
            }
    }

    fn text(self) -> String {
        (self.minutes / self.editor_unit().0).to_string()
    }

    fn wake(self, now: DateTime<Local>, twenty_four: bool) -> Option<Wake> {
        let (wake, label, day_named) = if self.day == 0 {
            let (factor, index) = unit(self.minutes);
            let amount = self.minutes / factor;
            (
                now + Duration::minutes(self.minutes.into()),
                format!("In {amount} {}", units(amount)[index]),
                false,
            )
        } else {
            let gap = match self.day {
                1 => 0,
                2 => 1,
                day => {
                    let today = now.weekday().num_days_from_monday() as usize;
                    let target = day - 3;
                    (target + 6 - today) % 7 + 1
                }
            };
            let at = (now.date_naive() + Duration::days(gap as i64)).and_time(self.time);
            let occurrence = Local.from_local_datetime(&at);
            let wake = occurrence
                .earliest()
                .filter(|t| *t > now)
                .or_else(|| occurrence.latest())?;
            if wake <= now {
                return None;
            }
            let label = match gap {
                0 => match self.time.hour() {
                    0..=11 => "This morning",
                    12..=16 => "This afternoon",
                    _ => "This evening",
                }
                .to_string(),
                1 => "Tomorrow".into(),
                _ if self.day == 3 => "Next week".into(),
                7 => format!("Next {}", WHEN[self.day]),
                _ => WHEN[self.day].to_string(),
            };
            (wake, label, gap <= 1 || self.day != 3)
        };
        let when = wake
            .format(if twenty_four { "%H:%M" } else { "%-I:%M %p" })
            .to_string();
        let days = (wake.date_naive() - now.date_naive()).num_days();
        let when = if day_named || days == 0 {
            when
        } else {
            let format = if days < 7 {
                "%a"
            } else if wake.year() == now.year() {
                "%b %-d"
            } else {
                "%b %-d, %Y"
            };
            format!("{} {when}", wake.format(format))
        };
        Some(Wake {
            time: wake.timestamp(),
            label,
            when,
        })
    }
}

fn wakes(presets: &[Preset], now: DateTime<Local>, twenty_four: bool) -> Vec<Wake> {
    let mut result = presets
        .iter()
        .filter_map(|p| p.wake(now, twenty_four))
        .collect::<Vec<_>>();
    result.sort_by_key(|w| w.time / 60);
    result.dedup_by_key(|w| w.time / 60);
    result
}

impl Workspace {
    fn snooze_presets(&self) -> Vec<Preset> {
        let source = self.preference(KEY, "");
        if let Some(editor) = &self.preferences.snooze_rows
            && editor.source == source
        {
            return editor.presets.clone();
        }
        let mut presets = serde_json::from_str::<Vec<Preset>>(source)
            .ok()
            .filter(|ps| {
                ps.len() <= LIMIT
                    && ps
                        .iter()
                        .all(|p| p.day < WHEN.len() && (1..=MAX_MINUTES).contains(&p.minutes))
            })
            .unwrap_or_else(|| candidates()[..5].to_vec());
        let now = Local::now();
        let twenty_four = self.uses_24_hour_clock();
        presets.sort_by_key(|p| p.wake(now, twenty_four).map_or(i64::MAX, |w| w.time / 60));
        presets
    }

    pub(in crate::ui) fn snooze_options(&self) -> Vec<(String, String, Option<i64>)> {
        let mut entries = wakes(
            &self.snooze_presets(),
            Local::now(),
            self.uses_24_hour_clock(),
        )
        .into_iter()
        .map(|w| (w.label, w.when, Some(w.time)))
        .collect::<Vec<_>>();
        entries.push(("Indefinitely".into(), String::new(), None));
        entries
    }

    pub(super) fn snooze_changed(&self) -> bool {
        let presets = self.snooze_presets();
        let defaults = &candidates()[..5];
        presets.len() != defaults.len()
            || defaults.iter().any(|d| !presets.iter().any(|p| d.same(p)))
    }

    fn store_snooze(&mut self, presets: Vec<Preset>) {
        self.preferences.clear_snooze_editor();
        self.save_snooze(presets);
    }

    // Keep the active number field and its cursor when stepping with arrow keys.
    fn save_snooze(&mut self, presets: Vec<Preset>) {
        // Reset writes the default list on this environment. Its source is
        // still explicit, even though the row no longer needs a reset button.
        self.state
            .options
            .preferences
            .insert(KEY.into(), serde_json::to_string(&presets).unwrap());
        self.preferences.snooze_rows = Some(Rows {
            source: self.preference(KEY, "").to_owned(),
            presets,
        });
        self.save_settings();
    }

    fn settle_snooze_rows(&mut self) {
        let mut presets = self.snooze_presets();
        let now = Local::now();
        let twenty_four = self.uses_24_hour_clock();
        presets.sort_by_key(|p| p.wake(now, twenty_four).map_or(i64::MAX, |w| w.time / 60));
        if self
            .preferences
            .snooze_rows
            .as_ref()
            .is_some_and(|rows| rows.presets == presets)
        {
            return;
        }
        self.preferences.clear_snooze_editor();
        self.preferences.snooze_rows = Some(Rows {
            source: self.preference(KEY, "").to_owned(),
            presets,
        });
    }

    pub(super) fn snooze_choice(&mut self, key: &str, value: &str) {
        let mut choices = self.snooze_presets();
        if let Some(index) = DAY_KEYS.iter().position(|k| *k == key)
            && let Some(p) = choices.get_mut(index)
            && let Some(day) = WHEN.iter().position(|when| *when == value)
        {
            p.day = day;
        } else if let Some(index) = UNIT_KEYS.iter().position(|k| *k == key)
            && let Some(p) = choices.get_mut(index)
        {
            let amount = p.minutes / p.editor_unit().0;
            let factor = match value.trim_end_matches('s') {
                "day" => 1440,
                "hour" => 60,
                _ => 1,
            };
            p.minutes = (amount * factor).min(MAX_MINUTES);
            p.factor = Some(factor);
        }
        self.store_snooze(choices);
    }

    fn step_snooze(&mut self, index: usize, delta: i32) {
        let mut choices = self.snooze_presets();
        if let Some(p) = choices.get_mut(index).filter(|p| p.day == 0) {
            let factor = p.editor_unit().0;
            p.factor = Some(factor);
            p.minutes = p
                .minutes
                .saturating_add_signed(delta * factor as i32)
                .clamp(factor, MAX_MINUTES);
            self.store_snooze(choices);
            self.preferences.focus_snooze = Some(index);
        }
    }

    pub(super) fn snooze_key(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let twenty_four = self.uses_24_hour_clock();
        if let Some((_, clock)) = &mut self.preferences.snooze_clock {
            match key {
                "escape" if clock.revert_time(twenty_four) => {}
                "escape" => self.close_snooze_clock(false),
                "enter" | "space" => self.close_snooze_clock(true),
                _ => clock.time_key(key, window.modifiers().shift, twenty_four),
            }
            return true;
        }
        if key == "tab" {
            self.preferences.snooze_digit = None;
            let row = self
                .preferences
                .discovery
                .control(&format!("row-{KEY}").into(), cx);
            if row.contains_focused(window, cx) {
                cx.defer_in(window, move |this, w, cx| {
                    if this.settings == Some("Threads") && !row.contains_focused(w, cx) {
                        this.settle_snooze_rows();
                        cx.notify();
                    }
                });
            }
        }
        // Escape closes Settings. The ordinary blur handler saves a valid edit.
        if !matches!(key, "up" | "down") {
            return false;
        }
        for (i, id) in INPUT_KEYS.iter().enumerate() {
            if let Some(input) = self.preferences.inputs.get(id).cloned()
                && input.read(cx).focus_handle(cx).is_focused(window)
            {
                let mut presets = self.snooze_presets();
                if let Some(p) = presets.get_mut(i) {
                    let delta = if key == "up" { 1 } else { -1 };
                    let factor = p.editor_unit().0;
                    let amount = input.read(cx).value().parse::<i32>().unwrap_or(1);
                    let next = amount
                        .saturating_add(delta)
                        .clamp(1, (MAX_MINUTES / factor) as i32)
                        as u32;
                    input.update(cx, |s, cx| s.set_value(next.to_string(), window, cx));
                    if next * factor != p.minutes {
                        p.factor = Some(factor);
                        p.minutes = next * factor;
                        self.save_snooze(presets);
                    }
                }
                return true;
            }
        }
        false
    }

    fn snooze_value(
        &mut self,
        index: usize,
        preset: Preset,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        if preset.day != 0 {
            return self.snooze_time(index, preset.time, window, cx);
        }
        let key = INPUT_KEYS[index];
        let field = if let Some(input) = self.preferences.inputs.get(key) {
            input.clone()
        } else {
            let input = cx.new(|cx| InputState::new(window, cx).default_value(preset.text()));
            cx.subscribe_in(&input, window, move |this, field, e: &InputEvent, w, cx| {
                if !matches!(e, InputEvent::Blur | InputEvent::PressEnter { .. })
                    || this.preferences.inputs.get(key) != Some(field)
                {
                    return;
                }
                let mut presets = this.snooze_presets();
                let Some(p) = presets.get_mut(index) else {
                    return;
                };
                let val = field.read(cx).value();
                let old = p.minutes;
                if let Ok(n) = val.trim().parse::<u32>() {
                    let factor = p.editor_unit().0;
                    let next = n.clamp(1, MAX_MINUTES / factor) * factor;
                    if next != p.minutes {
                        p.minutes = next;
                        p.factor = Some(factor);
                    }
                }
                let text = p.text();
                if val.as_ref() != text {
                    field.update(cx, |s, cx| s.set_value(text, w, cx));
                }
                if p.minutes != old {
                    this.save_snooze(presets);
                }
                if matches!(e, InputEvent::PressEnter { .. }) {
                    this.focus.focus(w, cx);
                }
                cx.notify();
            })
            .detach();
            self.preferences.inputs.insert(key, input.clone());
            input
        };
        if self.preferences.focus_snooze == Some(index) {
            self.preferences.focus_snooze = None;
            field.update(cx, |input, cx| {
                input.focus(window, cx);
                let end = input.value().len();
                input.set_selected_range(end..end, cx);
            });
        }
        let active = field.read(cx).focus_handle(cx).is_focused(window);
        if active && self.preferences.reveal_row_control {
            field.update(cx, |input, cx| input.select_all(window, cx));
        }
        let step = |delta: i32, glyph: &'static str| {
            self.settings_click(format!("snooze-{index}-{glyph}"), cx, move |this, _, _| {
                this.step_snooze(index, delta)
            })
            .w(px(if self.preferences.phone { 36. } else { 32. }))
            .h(px(if self.preferences.phone { 30. } else { 26. }))
            .child(
                icon(glyph)
                    .size(px(if self.preferences.phone { 17. } else { 14. }))
                    .text_color(self.fg()),
            )
        };
        self.snooze_field(active, active)
            .child(step(-1, "minus"))
            .child(
                Input::new(&field)
                    .appearance(false)
                    .bordered(false)
                    .flex_1()
                    .min_w_0()
                    .text_center()
                    .text_size(px(if self.preferences.phone { 16. } else { 14. }))
                    .h(px(if self.preferences.phone { 30. } else { 26. }))
                    .aria_label(format!("Snooze {} amount", index + 1)),
            )
            .child(step(1, "plus"))
    }

    fn snooze_field(&self, active: bool, focused: bool) -> Div {
        row()
            .when(focused && self.preferences.reveal_row_control, |s| {
                self.reveal_settings_control(s, false)
            })
            .flex_none()
            .h(px(if self.preferences.phone { 32. } else { 28. }))
            .w(px(128.))
            .rounded(px(8.))
            .border_1()
            .bg(if self.state.options.light {
                self.bg()
            } else {
                self.surface()
            })
            .shadow(if active {
                self.settings_field_ring()
            } else {
                self.settings_shadow()
            })
            .border_color(if active {
                self.settings_accent()
            } else if self.state.options.light {
                self.scheme_color("edge", rgb(0xd4d4d8))
            } else {
                rgb(0x2b2b2b)
            })
    }

    pub(super) fn snooze_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        if self
            .preferences
            .snooze_rows
            .as_ref()
            .is_none_or(|rows| rows.source != self.preference(KEY, ""))
        {
            self.settle_snooze_rows();
        }
        let mut presets = self.snooze_presets();
        if let Some((i, clock)) = &self.preferences.snooze_clock
            && let Some(p) = presets.get_mut(*i)
        {
            p.time = clock.time();
        }
        let now = Local::now();
        let twenty_four = self.uses_24_hour_clock();
        let edited = self.snooze_changed();
        let reset = edited.then(|| {
            self.settings_click("reset-snooze", cx, |this, window, cx| {
                this.store_snooze(candidates()[..5].to_vec());
                this.settle_snooze_rows();
                this.preferences
                    .discovery
                    .control(&format!("row-{KEY}").into(), cx)
                    .focus(window, cx);
            })
            .aria_label("Reset snooze options to default")
            .size(px(16.))
            .child(icon("undo-2").text_color(self.dim()).size(px(12.)))
        });
        let title = row()
            .gap(px(6.))
            .font_weight(weight())
            .child("Snooze options")
            .children(self.source_markers(KEY, "Snooze options", reset, Some(window), cx));
        let mut content = col()
            .group(KEY)
            .px(self.settings_inset())
            .pt(px(13.))
            .pb(px(12.))
            .gap(px(6.))
            .child(title)
            .child(small().line_height(px(18.)).text_color(self.dim()).mt(px(-2.)).pb(px(6.)).child("Choices in every snooze menu, listed soonest first. Weekdays mean the next one after today."));
        let mut seen = HashSet::new();
        for (index, &p) in presets.iter().enumerate() {
            let mut line = row().w_full().gap(px(8.)).flex_wrap().child(self.choice(
                DAY_KEYS[index],
                WHEN[p.day],
                &WHEN,
                144.,
                cx,
            ));
            let value = self.snooze_value(index, p, window, cx);
            line = if p.day == 0 {
                line.child(value)
            } else {
                line.child(
                    row()
                        .flex_none()
                        .gap(px(8.))
                        .child(small().text_color(self.dim()).child("at"))
                        .child(value),
                )
            };
            if p.day == 0 {
                let (factor, idx) = p.editor_unit();
                let values = units(p.minutes / factor);
                line = line.child(self.choice(UNIT_KEYS[index], values[idx], &values, 144., cx));
            }
            let preview = match p.wake(now, twenty_four) {
                None => row().child("Passed for today"),
                Some(_) if presets[..index].iter().any(|v| v.same(&p)) => {
                    row().child("Duplicate of an option above")
                }
                Some(wake) if !seen.insert(wake.time / 60) => {
                    row().child("Same time as an option above")
                }
                Some(wake) => row()
                    .gap(px(8.))
                    .child(div().text_color(self.fg()).child(wake.label))
                    .child(wake.when),
            };
            content = content.child(
                line.child(
                    row()
                        .justify_end()
                        .gap(px(8.))
                        .flex_1()
                        .min_w(px(190.))
                        .when(self.preferences.phone, |s| s.min_h(px(32.)))
                        .child(preview.text_size(px(12.)).text_color(self.dim()))
                        .child(
                            self.settings_click(
                                format!("remove-snooze-{index}"),
                                cx,
                                move |this, w, cx| {
                                    let mut choices = this.snooze_presets();
                                    if index < choices.len() {
                                        choices.remove(index);
                                        if index == choices.len() {
                                            this.preferences
                                                .discovery
                                                .control(&"add-snooze".into(), cx)
                                                .focus(w, cx);
                                        }
                                        this.store_snooze(choices);
                                    }
                                },
                            )
                            .size(px(if self.preferences.phone { 32. } else { 28. }))
                            .focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
                            .aria_label(format!("Remove snooze option {}", index + 1))
                            .child(icon("x").size(px(16.)).text_color(self.dim())),
                        ),
                ),
            );
        }
        let ordered = wakes(&presets, now, twenty_four);
        let menu = ordered
            .iter()
            .map(|w| {
                if ordered
                    .iter()
                    .filter(|other| other.label == w.label)
                    .count()
                    > 1
                {
                    format!("{} {}", w.label, w.when)
                } else {
                    w.label.clone()
                }
            })
            .chain(std::iter::once("Indefinitely".into()))
            .collect::<Vec<String>>();
        content = content.child(
            small()
                .text_color(self.dim())
                .child(format!("Menu now: {}", menu.join(" · "))),
        );
        let add = self
            .settings_click("add-snooze", cx, |this, _, _| {
                let mut presets = this.snooze_presets();
                if presets.len() < LIMIT
                    && let Some(new) = candidates()
                        .into_iter()
                        .find(|c| !presets.iter().any(|p| p.same(c)))
                {
                    presets.push(new);
                    this.store_snooze(presets);
                }
            })
            .text_color(self.dim())
            .text_size(px(if self.preferences.phone { 16. } else { 14. }))
            .rounded(px(5.))
            .focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
            .px(px(6.))
            .gap(px(4.))
            .child(icon("plus").size(px(16.)))
            .child("Add option");
        content = content.child(
            row()
                .gap(px(8.))
                .child(add.when(presets.len() >= LIMIT, |s| s.opacity(0.5)))
                .when(presets.len() >= LIMIT, |s| {
                    s.child(muted_label("Up to 8 options"))
                }),
        );
        let section =
            self.section(
                "Snooze",
                vec![self.settings_destination(
                    self.focus_settings_row(content, KEY, cx),
                    "Snooze options",
                )],
            );
        div()
            .flex_none()
            .w_full()
            .child(
                section
                    .id("snooze-list")
                    .on_mouse_down_out(cx.listener(|this, _, w, cx| {
                        // The select popup is outside the list. A press on a menu item
                        // must still address the row where the popup was opened.
                        if this.preferences.snooze_clock.is_some()
                            || this
                                .preferences
                                .picker
                                .as_ref()
                                .is_some_and(|p| p.key.starts_with("snooze-"))
                        {
                            return;
                        }
                        if INPUT_KEYS.iter().any(|key| {
                            this.preferences
                                .inputs
                                .get(key)
                                .is_some_and(|input| input.read(cx).focus_handle(cx).is_focused(w))
                        }) {
                            this.focus.focus(w, cx);
                        }
                        cx.defer_in(w, |this, _, cx| {
                            if this.settings == Some("Threads") && this.preferences.scope.is_none()
                            {
                                this.settle_snooze_rows();
                                cx.notify();
                            }
                        });
                    })),
            )
    }
}
