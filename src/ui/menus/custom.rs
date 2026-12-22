use super::*;
use chrono::{Datelike, Duration, Local, Months, NaiveDate, TimeZone, Timelike};

const UNITS: [&str; 3] = ["Minutes", "Hours", "Days"];
const PERIOD: [u32; 3] = [12, 60, 2];
const DATE_ERROR: &str = "Choose a valid date and time in the future.";
const DURATION_ERROR: &str = "Enter a positive duration.";

#[derive(Clone, Copy, PartialEq)]
enum Popup {
    Closed,
    Calendar(NaiveDate),
    Clock([u32; 3]),
    Units(usize),
}

#[derive(Clone, Copy, PartialEq)]
enum Focus {
    Mode,
    Date,
    PreviousMonth,
    NextMonth,
    Day,
    Time(usize),
    Amount,
    Unit,
    Edit,
    Cancel,
    Snooze,
    Close,
}

pub(in crate::ui) struct CustomSnooze {
    pub(in crate::ui) host: Option<EntityId>,
    pub(in crate::ui) group: bool,
    pub(in crate::ui) origin: Option<sidebar::SnoozeOrigin>,
    pub(in crate::ui) preset_times: Vec<(String, String, Option<i64>)>,
    twenty_four: bool,
    date: NaiveDate,
    today: NaiveDate,
    // Zero-based indexes for the time columns. Chromium lists 12 before 01.
    time: [Option<u32>; 3],
    digit: Option<u32>,
    duration: bool,
    unit: usize,
    popup: Popup,
    focus: Option<Focus>,
    pub(in crate::ui) error: Option<&'static str>,
}

impl Default for CustomSnooze {
    fn default() -> Self {
        let now = Local::now();
        let initial = now + Duration::hours(1);
        let (pm, hour) = initial.hour12();
        Self {
            host: None,
            group: false,
            origin: None,
            preset_times: Vec::new(),
            twenty_four: false,
            date: initial.date_naive(),
            today: now.date_naive(),
            time: [Some(hour % 12), Some(initial.minute()), Some(pm as u32)],
            digit: None,
            duration: false,
            unit: 1,
            popup: Popup::Closed,
            focus: Some(Focus::Mode),
            error: None,
        }
    }
}

fn part_label(column: usize, value: Option<u32>, twenty_four: bool) -> String {
    match (column, value) {
        (_, None) => "--".into(),
        (0, Some(0)) if !twenty_four => "12".into(),
        (2, Some(0)) => "AM".into(),
        (2, Some(_)) => "PM".into(),
        (_, Some(v)) => format!("{v:02}"),
    }
}

impl CustomSnooze {
    fn period(&self, column: usize) -> u32 {
        if column == 0 && self.twenty_four {
            24
        } else {
            PERIOD[column]
        }
    }

    fn time_columns(&self) -> usize {
        if self.twenty_four { 2 } else { 3 }
    }

    pub(super) fn reset_dialog(&mut self, twenty_four: bool) {
        let origin = self.origin.take();
        let now = Local::now();
        let initial = now + Duration::hours(1);
        let time = if twenty_four {
            [Some(initial.hour()), Some(initial.minute()), Some(0)]
        } else {
            let (pm, hour) = initial.hour12();
            [Some(hour % 12), Some(initial.minute()), Some(pm as u32)]
        };
        *self = Self {
            origin,
            twenty_four,
            date: initial.date_naive(),
            today: now.date_naive(),
            time,
            ..Self::default()
        };
    }

    pub(in crate::ui) fn calendar_changed(&mut self) -> bool {
        let today = Local::now().date_naive();
        std::mem::replace(&mut self.today, today) != today
    }

    fn wake(&self, amount: &str) -> Option<i64> {
        let now = Local::now();
        let wake = if self.duration {
            let seconds = amount.parse::<f64>().ok()? * [60., 3600., 86400.][self.unit];
            if !seconds.is_finite() || seconds <= 0. {
                return None;
            }
            // The wire protocol stores seconds. Never schedule before the positive delay.
            now.checked_add_signed(Duration::try_seconds(seconds.ceil() as i64)?)?
        } else {
            let [hour, minute, pm] = self.time;
            let hour = if self.twenty_four {
                hour?
            } else {
                hour? + pm? * 12
            };
            let local = self.date.and_hms_opt(hour, minute?, 0)?;
            // Reject missing local times in a DST gap, use the earlier occurrence in a fold.
            Local.from_local_datetime(&local).earliest()?
        };
        (wake > now).then_some(wake.timestamp())
    }

    fn change_mode(&mut self, duration: bool) {
        self.duration = duration;
        self.error = None;
        self.digit = None;
        self.focus = Some(Focus::Mode);
        self.popup = Popup::Closed;
    }

    fn set_focus(&mut self, focus: Focus) {
        self.focus = Some(focus);
        self.digit = None;
    }

    fn next_focus(&self, backward: bool) -> Focus {
        use Focus::*;
        let targets: &[Focus] = if self.duration {
            &[Mode, Amount, Unit, Edit, Cancel, Snooze, Close]
        } else if self.twenty_four {
            &[Mode, Date, Time(0), Time(1), Edit, Cancel, Snooze, Close]
        } else {
            &[
                Mode,
                Date,
                Time(0),
                Time(1),
                Time(2),
                Edit,
                Cancel,
                Snooze,
                Close,
            ]
        };
        let i = targets.iter().position(|&f| Some(f) == self.focus);
        let next = if backward {
            (i.unwrap_or(0) + targets.len() - 1) % targets.len()
        } else {
            i.map_or(0, |i| i + 1) % targets.len()
        };
        targets[next]
    }

    fn open_calendar(&mut self) {
        self.popup = Popup::Calendar(self.date);
        self.set_focus(Focus::PreviousMonth);
    }

    fn change_month(&mut self, previous: bool) {
        let Popup::Calendar(day) = self.popup else {
            return;
        };
        let next = if previous {
            day.checked_sub_months(Months::new(1))
        } else {
            day.checked_add_months(Months::new(1))
        };
        if let Some(next) = next
            && (1..=9999).contains(&next.year())
        {
            self.popup = Popup::Calendar(next);
        }
        self.set_focus(if previous {
            Focus::PreviousMonth
        } else {
            Focus::NextMonth
        });
    }

    fn calendar_tab(&mut self, backward: bool) {
        use Focus::*;
        let target = match (self.focus, backward) {
            (Some(PreviousMonth), true) => Date,
            (Some(PreviousMonth), false) | (Some(Day), true) => NextMonth,
            (Some(NextMonth), true) => PreviousMonth,
            (Some(NextMonth), false) => Day,
            _ => Time(0),
        };
        if matches!(target, Date | Time(_)) {
            self.popup = Popup::Closed;
        }
        self.set_focus(target);
    }

    fn select_day(&mut self, day: NaiveDate) {
        if day >= Local::now().date_naive() {
            self.set_focus(Focus::Date);
            self.date = day;
            self.error = None;
            self.popup = Popup::Closed;
        }
    }

    fn select_unit(&mut self, index: usize) {
        self.set_focus(Focus::Unit);
        self.unit = index;
        self.error = None;
        self.popup = Popup::Closed;
    }

    fn open_clock(&mut self) {
        self.popup = Popup::Clock(self.time.map(Option::unwrap_or_default));
        self.set_focus(Focus::Time(0));
    }

    fn scroll_clock(&mut self, column: usize, delta: i32) {
        let period = self.period(column) as i32;
        if let Popup::Clock(ref mut top) = self.popup
            && column < 2
        {
            top[column] = (top[column] as i32 + delta).rem_euclid(period) as u32;
        }
    }

    fn pick_time(&mut self, column: usize, value: Option<u32>) {
        self.set_focus(Focus::Time(column));
        self.time[column] = value;
        self.error = None;
    }

    fn time_key(&mut self, column: usize, key: &str) -> bool {
        let period = self.period(column);
        let last_column = self.time_columns() - 1;
        let value = self.time[column].unwrap_or_default();
        match key {
            "left" | "right" => {
                self.set_focus(Focus::Time(if key == "left" {
                    column.saturating_sub(1)
                } else {
                    (column + 1).min(last_column)
                }));
            }
            "up" | "down" => {
                let change = if (key == "up") == matches!(self.popup, Popup::Clock(_)) {
                    period - 1
                } else {
                    1
                };
                let v = (value + change) % period;
                self.pick_time(column, Some(v));
                if let Popup::Clock(ref mut top) = self.popup
                    && (v + period - top[column]) % period >= 7
                {
                    top[column] = v;
                }
            }
            "a" | "p" if !self.twenty_four && column == 2 => {
                self.pick_time(2, Some((key == "p") as u32))
            }
            "backspace" | "delete" => self.pick_time(column, None),
            _ if column < 2 && key.len() == 1 && key.as_bytes()[0].is_ascii_digit() => {
                let d = u32::from(key.as_bytes()[0] - b'0');
                let prev = self.digit.take();
                let n = prev.unwrap_or(0) * 10 + d;
                let limit = if column == 0 {
                    if self.twenty_four { 24 } else { 13 }
                } else {
                    60
                };
                let n = if n >= limit { d } else { n };
                self.pick_time(
                    column,
                    if !self.twenty_four && column == 0 && n == 0 {
                        None
                    } else {
                        Some(n % period)
                    },
                );
                let max_first = if column == 0 {
                    if self.twenty_four { 2 } else { 1 }
                } else {
                    5
                };
                if prev.is_none() && d <= max_first {
                    self.digit = Some(d);
                } else {
                    self.set_focus(Focus::Time((column + 1).min(last_column)));
                }
            }
            _ => return false,
        }
        true
    }
}

impl Workspace {
    pub(super) fn submit_snooze(
        &mut self,
        id: Id,
        value: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let state = &mut self.custom_snooze;
        let Some(wake) = state.wake(value) else {
            state.error = Some(if state.duration {
                DURATION_ERROR
            } else {
                DATE_ERROR
            });
            state.focus = None;
            self.focus.focus(window, cx);
            cx.notify();
            return;
        };
        let edit = Edit::Organize(Section::Snoozed, Some(wake));
        let action = if state.group {
            GroupAction::Organize(edit).into()
        } else if self
            .thread_selection
            .is_bulk_menu(Menu::Field(Field::Wake(id)))
        {
            Act::ApplySelection(sidebar::selection::Operation::Snooze(Some(wake)))
        } else {
            Act::Request(Request::Edit(id, edit)).on_host(state.host)
        };
        self.act(action, window, cx);
    }

    fn step_duration(&mut self, delta: f64, window: &mut Window, cx: &mut Context<Self>) {
        let current = self
            .query
            .read(cx)
            .value()
            .trim()
            .parse::<f64>()
            .unwrap_or(0.);
        self.query.update(cx, |q, cx| {
            q.set_value((current + delta).max(0.).to_string(), window, cx);
            q.focus(window, cx);
        });
        self.custom_snooze.error = None;
        self.custom_snooze.set_focus(Focus::Amount);
        cx.notify();
    }

    pub(in crate::ui) fn custom_snooze_key(
        &mut self,
        key: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let shift = key.modifiers.shift;
        let key = key.key.as_str();
        let state = &mut self.custom_snooze;
        if state.duration && self.query.read(cx).focus_handle(cx).is_focused(window) {
            state.focus = Some(Focus::Amount);
        }
        if key == "escape" {
            if state.popup == Popup::Closed {
                if matches!(
                    self.back_menu.last(),
                    Some((Menu::Palette | Menu::PaletteThread(..), _))
                ) && let Some(menu) = self.menu
                {
                    self.pop_palette(menu, true, window, cx);
                } else {
                    self.act(Act::Dismiss, window, cx);
                }
            } else {
                match state.popup {
                    Popup::Calendar(_) => state.set_focus(Focus::Date),
                    Popup::Units(_) => state.set_focus(Focus::Unit),
                    _ => {}
                }
                state.popup = Popup::Closed;
            }
        } else if key == "tab" && matches!(state.popup, Popup::Calendar(_)) {
            state.calendar_tab(shift);
        } else if key == "tab" {
            state.popup = Popup::Closed;
            let next = state.next_focus(shift);
            state.set_focus(next);
            if next == Focus::Amount {
                self.query.update(cx, |q, cx| {
                    q.focus(window, cx);
                    q.select_all(window, cx);
                });
            } else {
                self.focus.focus(window, cx);
            }
        } else if matches!(state.popup, Popup::Calendar(_))
            && matches!(state.focus, Some(Focus::PreviousMonth | Focus::NextMonth))
        {
            if matches!(key, "space" | "enter") {
                state.change_month(state.focus == Some(Focus::PreviousMonth));
            } else {
                return false;
            }
        } else if let Popup::Calendar(day) = state.popup {
            let next = match key {
                "up" => Some(day - Duration::days(7)),
                "down" => Some(day + Duration::days(7)),
                "left" => day.pred_opt(),
                "right" => day.succ_opt(),
                "pageup" => day.checked_sub_months(Months::new(if shift { 12 } else { 1 })),
                "pagedown" => day.checked_add_months(Months::new(if shift { 12 } else { 1 })),
                "enter" | "space" => {
                    state.select_day(day);
                    None
                }
                _ => return false,
            };
            if let Some(day) = next
                && day >= Local::now().date_naive()
                && day.year() <= 9999
            {
                state.set_focus(Focus::Day);
                state.popup = Popup::Calendar(day);
            }
        } else if let Popup::Units(i) = state.popup {
            match key {
                "home" => state.popup = Popup::Units(0),
                "end" => state.popup = Popup::Units(UNITS.len() - 1),
                "up" | "left" => state.popup = Popup::Units((i + 2) % 3),
                "down" | "right" => state.popup = Popup::Units((i + 1) % 3),
                "enter" | "space" => state.select_unit(i),
                _ => return false,
            }
        } else if key == "enter" || key == "space" {
            match state.focus {
                _ if matches!(state.popup, Popup::Clock(_)) => {
                    state.popup = Popup::Closed;
                    state.focus = None;
                }
                Some(Focus::Cancel | Focus::Close) => self.act(Act::Dismiss, window, cx),
                Some(Focus::Date) => state.open_calendar(),
                Some(Focus::Unit) => state.popup = Popup::Units(state.unit),
                Some(Focus::Edit) => {
                    self.act(Act::Setting("Threads", "Snooze options"), window, cx)
                }
                Some(Focus::Time(_)) if key == "space" => state.open_clock(),
                Some(Focus::Mode) => {}
                _ if key == "enter" || state.focus == Some(Focus::Snooze) => {
                    self.submit_field(window, cx)
                }
                _ => return false,
            }
        } else if let Some(Focus::Time(column)) = state.focus {
            if !state.time_key(column, key) {
                return false;
            }
        } else if state.focus == Some(Focus::Unit) && matches!(key, "up" | "down") {
            state.popup = Popup::Units(state.unit);
        } else if state.focus == Some(Focus::Amount) && matches!(key, "up" | "down") {
            self.step_duration(if key == "up" { 1. } else { -1. }, window, cx);
        } else if state.focus == Some(Focus::Mode) && matches!(key, "left" | "right") {
            state.change_mode(!state.duration);
            state.set_focus(Focus::Mode);
        } else {
            return false;
        }
        cx.notify();
        true
    }

    fn snooze_button(
        &self,
        id: impl Into<SharedString>,
        cx: &Context<Self>,
        run: impl Fn(&mut CustomSnooze) + 'static,
    ) -> Stateful<Div> {
        row()
            .id(id.into())
            .justify_center()
            .flex_none()
            .cursor_pointer()
            .rounded(px(6.))
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.focus.focus(window, cx);
                this.custom_snooze.focus = None;
                run(&mut this.custom_snooze);
                cx.notify();
            }))
    }

    fn snooze_border(&self, focused: bool) -> Rgba {
        if focused {
            self.scheme_color("accent", rgb(0x346bf1))
        } else if self.state.options.light {
            self.edge()
        } else {
            rgb(0x242424)
        }
    }

    fn snooze_input(&self, focused: bool) -> Div {
        row()
            .relative()
            .w_full()
            .h(px(32.))
            .rounded(px(8.))
            .border_1()
            .border_color(self.snooze_border(focused))
            .bg(if self.state.options.light {
                self.surface()
            } else {
                rgb(0x090909)
            })
            .when(focused, |input| {
                input.child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(px(7.))
                        .border(px(3.))
                        .border_color(self.snooze_border(true).opacity(0.24)),
                )
            })
    }

    fn snooze_duration(&self, window: &Window, cx: &Context<Self>) -> (Div, Div) {
        let state = &self.custom_snooze;
        let step = |glyph: &'static str, label: &'static str, delta: f64| {
            row()
                .id(glyph)
                .w(px(38.))
                .h(px(30.))
                .flex_none()
                .justify_center()
                .rounded(px(7.))
                .aria_label(label)
                .cursor_pointer()
                .hover(|s| s.bg(self.over()))
                .on_click(cx.listener(move |this, _, w, cx| {
                    cx.stop_propagation();
                    this.step_duration(delta, w, cx);
                }))
                .child(icon(glyph).text_color(self.fg()))
        };
        let amount = self
            .snooze_input(self.query.read(cx).focus_handle(cx).is_focused(window))
            .child(step("minus", "Decrease duration", -1.))
            .child(
                Input::new(&self.query)
                    .aria_label(self.tr("Snooze for"))
                    .appearance(false)
                    .bordered(false)
                    .flex_1()
                    .min_w_0()
                    .h(px(30.))
                    .text_size(px(14.))
                    .text_center(),
            )
            .child(step("plus", "Increase duration", 1.));
        let unit = self
            .snooze_input(
                state.focus == Some(Focus::Unit)
                    && state.popup == Popup::Closed
                    && window.last_input_was_keyboard(),
            )
            .child(
                self.snooze_button("snooze-unit", cx, |s| s.popup = Popup::Units(s.unit))
                    .hover(|s| s.bg(self.over()))
                    .size_full()
                    .px(px(11.))
                    .pr(px(8.))
                    .aria_label(self.tr("Unit"))
                    .child(self.tr(UNITS[state.unit]))
                    .child(spacer())
                    .child(icon("chevron-down").size(px(12.))),
            );
        (amount, unit)
    }

    fn snooze_date(&self, cx: &Context<Self>) -> (Div, Div) {
        let state = &self.custom_snooze;
        let date = self.snooze_input(state.focus == Some(Focus::Date)).child(
            self.snooze_button("snooze-date", cx, CustomSnooze::open_calendar)
                .hover(|s| s.bg(self.over()))
                .size_full()
                .pl(px(11.))
                .pr(px(9.))
                .aria_label(self.tr("Date"))
                .child(state.date.format("%b %-d, %Y").to_string())
                .child(spacer())
                .child(icon("calendar")),
        );
        let focused = state.popup == Popup::Closed && matches!(state.focus, Some(Focus::Time(_)));
        let mut time = self.snooze_input(focused).pl(px(11.)).pr(px(7.));
        for i in 0..state.time_columns() {
            let part = state.time[i];
            if i == 1 {
                time = time.child(":");
            }
            time = time.child(
                self.snooze_button(format!("time-part-{i}"), cx, move |s| {
                    s.set_focus(Focus::Time(i))
                })
                .aria_label(["Hour", "Minute", "AM or PM"][i])
                .cursor_text()
                .rounded_none()
                .h(px(17.))
                .when(i == 2, |r| r.ml(px(4.)))
                .when(focused && state.focus == Some(Focus::Time(i)), |s| {
                    s.bg(rgb(0x99c8ff)).text_color(rgb(0x141414))
                })
                .child(part_label(i, part, state.twenty_four)),
            );
        }
        time = time
            .child(
                self.snooze_button("time-gap", cx, |s| s.set_focus(Focus::Time(0)))
                    .flex_1()
                    .h_full()
                    .cursor_text(),
            )
            .child(
                self.snooze_button("open-clock", cx, CustomSnooze::open_clock)
                    .hover(|s| s.bg(self.over()))
                    .aria_label(self.tr("Show time picker"))
                    .size(px(28.))
                    .child(icon("clock").size(px(14.)).text_color(self.fg())),
            );
        (date, time)
    }

    pub(super) fn custom_snooze_dialog(&self, window: &Window, cx: &Context<Self>) -> Div {
        let state = &self.custom_snooze;
        let focus = state.focus.filter(|_| window.last_input_was_keyboard());
        let tab = |duration, label: &'static str| {
            self.snooze_button(label, cx, move |s| s.change_mode(duration))
                .flex_1()
                .h(px(24.))
                .font_weight(FontWeight::NORMAL)
                .text_color(self.dim())
                .when(state.duration != duration, |r| {
                    r.hover(|s| s.text_color(self.fg()))
                })
                .when(state.duration == duration, |r| {
                    r.text_color(self.fg())
                        .bg(if self.state.options.light {
                            self.surface()
                        } else {
                            rgb(0x1e1e1e)
                        })
                        .when(focus == Some(Focus::Mode), |r| {
                            r.shadow(self.inset_focus_ring(1.))
                        })
                })
                .child(self.tr(label))
        };
        let tabs = row()
            .p(px(2.))
            .w_full()
            .h(px(28.))
            .rounded(px(8.))
            .bg(if self.state.options.light {
                self.over()
            } else {
                rgb(0x0b0b0b)
            })
            .child(tab(false, "Date and time"))
            .child(tab(true, "Duration"));
        let (first, second) = if state.duration {
            self.snooze_duration(window, cx)
        } else {
            self.snooze_date(cx)
        };
        let field = |label: &'static str, control: Div| {
            col()
                .flex_1()
                .gap(px(8.))
                .child(
                    div()
                        .font_weight(weight())
                        .line_height(px(16.))
                        .child(self.tr(label)),
                )
                .child(control)
        };
        let inputs = row()
            .w_full()
            .gap(px(12.))
            .child(field(
                if state.duration { "Snooze for" } else { "Date" },
                first,
            ))
            .child(field(if state.duration { "Unit" } else { "Time" }, second));
        let content = col()
            .p(px(24.))
            .gap(px(16.))
            .child(
                col()
                    .gap(px(8.))
                    .child(
                        title(self.tr("Custom snooze"))
                            .text_size(px(20.))
                            .line_height(px(28.)),
                    )
                    .child(
                        div()
                            .text_color(self.dim())
                            .child(self.tr("Choose when snoozed threads return to your inbox.")),
                    ),
            )
            .child(tabs)
            .child(inputs)
            .when_some(state.error, |r, msg| {
                r.child(
                    div()
                        .text_size(px(14.))
                        .line_height(px(20.))
                        .text_color(rgb(if self.state.options.light {
                            0xb91c1c
                        } else {
                            0xff3333
                        }))
                        .child(self.tr(msg)),
                )
            });
        let footer = row()
            .flex_none()
            .px(px(24.))
            .h(px(65.))
            .gap(px(8.))
            .rounded_b(px(15.))
            .border_t_1()
            .border_color(self.edge())
            .bg(if self.state.options.light {
                self.surface()
            } else {
                rgb(0x070707)
            })
            .child(
                self.button(
                    "snooze-options",
                    Act::Setting("Threads", "Snooze options"),
                    cx,
                )
                .h(px(32.))
                .px(px(10.))
                .gap(px(7.))
                .font_weight(FontWeight::NORMAL)
                .text_color(self.dim())
                .when(focus == Some(Focus::Edit), |b| {
                    b.shadow(self.inset_focus_ring(2.))
                })
                .child(icon("settings-2").size(px(14.)))
                .child(self.tr("Edit snooze options")),
            )
            .child(spacer())
            .child(
                self.border_button("cancel-snooze", Act::Dismiss, cx)
                    .rounded(px(8.))
                    .h(px(32.))
                    .w(px(70.))
                    .border_color(self.snooze_border(false))
                    .when(focus == Some(Focus::Cancel), |b| {
                        b.shadow(self.inset_focus_ring(1.))
                    })
                    .child(self.tr("Cancel")),
            )
            .child(
                self.primary("submit-snooze", Act::Submit, cx)
                    .rounded(px(8.))
                    .h(px(32.))
                    .w(px(74.))
                    .when(focus == Some(Focus::Snooze), |b| {
                        b.shadow(self.inset_focus_ring(1.))
                    })
                    .child(self.tr("Snooze")),
            );
        let dialog = col()
            .id("custom-snooze")
            .relative()
            .flex_none()
            .w(px(448.))
            .text_size(px(14.))
            .line_height(px(20.))
            .bg(self.bg())
            .text_color(self.fg())
            .rounded(px(16.))
            .border_1()
            .border_color(self.edge())
            .shadow_xl()
            .on_click(cx.listener(|this, _, w, cx| {
                cx.stop_propagation();
                if !this.query.read(cx).focus_handle(cx).is_focused(w) {
                    this.custom_snooze.focus = None;
                    cx.notify();
                }
            }))
            .child(content)
            .child(footer)
            .child(
                self.tool("x", Act::Dismiss, cx)
                    .absolute()
                    .top(px(10.))
                    .right(px(10.))
                    .aria_label(self.tr("Close"))
                    .when(focus == Some(Focus::Close), |r| {
                        r.shadow(self.inset_focus_ring(0.))
                    }),
            );
        let mut root = col()
            .relative()
            .size_full()
            .pt(px(1.))
            .items_center()
            .justify_center()
            .child(dialog);
        if state.popup != Popup::Closed {
            let size = window.viewport_size();
            let left = (unscale_px(size.width) - 448.) / 2. + 25.;
            let top = (unscale_px(size.height) - 286.) / 2. + 165.
                - if state.error.is_some() { 20. } else { 0. };
            let popup = match state.popup {
                Popup::Calendar(day) => self.snooze_calendar(day, window, cx).left(px(left)).top(
                    px((top + 36.).min(unscale_px(size.height) - calendar_height(day) - 8.)),
                ),
                Popup::Clock(first) => self
                    .snooze_clock(first, cx)
                    .left(px(left + 206.))
                    .top(px((top + 30.).min(unscale_px(size.height) - 260.))),
                Popup::Units(index) => self
                    .snooze_units(index, cx)
                    .left(px(left + 204.))
                    .top(px(top - 4. - state.unit as f32 * 28.)),
                Popup::Closed => unreachable!(),
            };
            root = root.child(
                div()
                    .id("snooze-backdrop")
                    .absolute()
                    .inset_0()
                    .occlude()
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.custom_snooze.popup = Popup::Closed;
                        cx.notify();
                    }))
                    .child(popup),
            );
        }
        root
    }

    fn snooze_popup(&self, id: &'static str) -> Stateful<Div> {
        col()
            .id(id)
            .absolute()
            .text_size(px(14.))
            .line_height(px(20.))
            .bg(self.surface())
            .text_color(self.fg())
            .shadow_lg()
            .border_1()
            .border_color(self.snooze_border(false))
            .occlude()
            .on_click(|_, _, cx| cx.stop_propagation())
    }

    fn snooze_units(&self, index: usize, cx: &Context<Self>) -> Stateful<Div> {
        let mut choices = self
            .snooze_popup("snooze-units")
            .w(px(223.))
            .rounded(px(8.))
            .p(px(4.));
        for (i, label) in UNITS.into_iter().enumerate() {
            choices = choices.child(
                self.snooze_button(label, cx, move |s| s.select_unit(i))
                    .on_mouse_move(cx.listener(move |this, _, _, cx| {
                        if this.custom_snooze.popup != Popup::Units(i) {
                            this.custom_snooze.popup = Popup::Units(i);
                            cx.notify();
                        }
                    }))
                    .justify_start()
                    .h(px(28.))
                    .px(px(8.))
                    .rounded(px(4.))
                    .when(i == index || i == self.custom_snooze.unit, |r| {
                        r.bg(if self.state.options.light {
                            self.over()
                        } else {
                            rgb(if i == self.custom_snooze.unit {
                                0x212121
                            } else {
                                0x181818
                            })
                        })
                    })
                    .child(self.tr(label)),
            );
        }
        choices
    }

    fn snooze_calendar(
        &self,
        day: NaiveDate,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let today = Local::now().date_naive();
        let selected = self.custom_snooze.date;
        let month = day.with_day(1).unwrap();
        let first = month - Duration::days(month.weekday().num_days_from_sunday().into());
        let arrow = |prev: bool| {
            self.snooze_button(
                if prev { "prev-month" } else { "next-month" },
                cx,
                move |s| s.change_month(prev),
            )
            .aria_label(self.tr(if prev { "Previous month" } else { "Next month" }))
            .when(
                window.last_input_was_keyboard()
                    && self.custom_snooze.focus
                        == Some(if prev {
                            Focus::PreviousMonth
                        } else {
                            Focus::NextMonth
                        }),
                |r| r.shadow(self.snooze_action_ring()),
            )
            .hover(|s| s.bg(self.over()))
            .size(px(36.))
            .child(
                icon(if prev {
                    "chevron-left"
                } else {
                    "chevron-right"
                })
                .text_color(self.fg())
                .size(px(14.)),
            )
        };
        let header = row()
            .h(px(36.))
            .font_weight(weight())
            .child(arrow(true))
            .child(spacer())
            .child(month.format("%B %Y").to_string())
            .child(spacer())
            .child(arrow(false));
        let mut weekdays = row()
            .mt(px(4.))
            .h(px(36.))
            .text_size(px(12.))
            .text_color(self.dim().opacity(0.75));
        for label in ["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"] {
            weekdays = weekdays.child(row().size(px(36.)).justify_center().child(self.tr(label)));
        }
        let accent = self.scheme_color("accent", rgb(0x3265f5));
        let mut calendar = self
            .snooze_popup("snooze-calendar")
            .rounded(px(12.))
            .w(px(270.))
            .p(px(8.))
            .child(header)
            .child(weekdays);
        for week in 0..calendar_weeks(day) {
            let mut days = row().h(px(38.));
            for col in 0..7 {
                let date = first + Duration::days(week * 7 + col);
                let active = date == selected;
                let disabled = date < today;
                let dimmed = date.month() != month.month();
                let mut cell = row()
                    .id(("snooze-day", (week * 7 + col) as usize))
                    .relative()
                    .size(px(36.))
                    .justify_center()
                    .aria_label(date.format("%B %-d, %Y").to_string())
                    .rounded(px(8.))
                    .when(disabled, |r| {
                        r.text_color(self.dim()).opacity(0.5).line_through()
                    })
                    .when(dimmed && !disabled && !active, |r| {
                        r.text_color(self.dim()).opacity(0.65)
                    })
                    .when(
                        date == day
                            && !active
                            && !disabled
                            && self.custom_snooze.focus == Some(Focus::Day),
                        |r| r.border(px(3.)).border_color(accent.opacity(0.55)),
                    )
                    .when(active, |r| r.bg(accent).text_color(rgb(0xffffff)))
                    .child(date.day().to_string());
                if date == today {
                    cell = cell.child(
                        div()
                            .absolute()
                            .bottom(px(4.))
                            .size(px(3.))
                            .rounded_full()
                            .bg(if active { self.bg() } else { accent }),
                    );
                }
                if !disabled {
                    cell = cell
                        .cursor_pointer()
                        .when(!active, |r| r.hover(|s| s.bg(self.over())))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.custom_snooze.select_day(date);
                            cx.notify();
                        }));
                }
                days = days.child(cell);
            }
            calendar = calendar.child(days);
        }
        calendar
    }

    fn snooze_clock(&self, first: [u32; 3], cx: &Context<Self>) -> Stateful<Div> {
        let light = self.state.options.light;
        let fg = rgb(if light { 0x222222 } else { 0xffffff });
        let bg = rgb(if light { 0xffffff } else { 0x3b3b3b });
        let columns = self.custom_snooze.time_columns();
        let width = if columns == 2 { 116. } else { 172. };
        let mut clock = self
            .snooze_popup("snooze-clock")
            .font_family(if cfg!(target_os = "linux") {
                "Liberation Sans"
            } else {
                "Arial"
            })
            .w(px(width))
            .h(px(260.))
            .p(px(3.))
            .gap(px(4.))
            .flex_row()
            .bg(bg)
            .border_color(rgb(0x858585))
            .text_color(fg);
        for i in 0..columns {
            let period = self.custom_snooze.period(i);
            let mut column = col()
                .id(("snooze-time-column", i))
                .w(px(52.))
                .h_full()
                .on_scroll(cx.listener(move |this, e: &ScrollEvent, _, cx| {
                    cx.stop_propagation();
                    let dy = unscale_px(e.delta.pixel_delta(px(36.)).y);
                    if dy != 0. {
                        this.custom_snooze
                            .scroll_clock(i, if dy > 0. { -1 } else { 1 });
                        cx.notify();
                    }
                }));
            for j in 0..period.min(7) {
                let value = (first[i] + j) % period;
                let selected = self.custom_snooze.time[i] == Some(value);
                column = column.child(
                    self.snooze_button(format!("clock-{i}-{j}"), cx, move |s| {
                        s.pick_time(i, Some(value))
                    })
                    .w(px(52.))
                    .h(px(36.))
                    .rounded(px(2.))
                    .when(selected, |r| {
                        r.bg(rgb(0x99c8ff))
                            .text_color(rgb(0x282828))
                            .font_weight(FontWeight::BOLD)
                            .border_2()
                            .border_color(fg)
                            .hover(|r| r.bg(rgb(0x99c8ff)))
                    })
                    .when(!selected, |r| {
                        r.hover(|s| s.bg(rgb(if light { 0xeeeeee } else { 0x555555 })))
                    })
                    .child(part_label(
                        i,
                        Some(value),
                        self.custom_snooze.twenty_four,
                    )),
                );
            }
            clock = clock.child(column);
        }
        clock
    }
}

fn calendar_weeks(day: NaiveDate) -> i64 {
    let month = day.with_day(1).unwrap();
    let days = (month + Months::new(1) - month).num_days();
    (days + i64::from(month.weekday().num_days_from_sunday()) + 6) / 7
}

fn calendar_height(day: NaiveDate) -> f32 {
    94. + 38. * calendar_weeks(day) as f32
}
