use super::*;
use chrono::{Datelike, Duration, Months, NaiveDate, Timelike};

pub(super) fn parse_time(text: &str) -> Option<NaiveTime> {
    NaiveTime::parse_from_str(text.trim(), "%H:%M")
        .or_else(|_| NaiveTime::parse_from_str(text.trim(), "%I:%M %p"))
        .ok()
}

pub(super) fn parse_date(text: &str) -> Option<NaiveDateTime> {
    NaiveDateTime::parse_from_str(text.trim(), "%Y-%m-%d %H:%M")
        .or_else(|_| NaiveDateTime::parse_from_str(text.trim(), "%m/%d/%Y, %I:%M %p"))
        .ok()
}

#[derive(Clone, Copy, PartialEq)]
enum Focus {
    Day,
    Clear,
    Today,
    Time(usize),
    Header,
    Previous,
    Next,
    Month,
}

struct MonthsMenu {
    selected: NaiveDate,
    expanded: i32,
    top: i32,
    offset: f32,
}

impl MonthsMenu {
    fn new(day: NaiveDate) -> Self {
        Self {
            selected: day.with_day(1).unwrap(),
            expanded: day.year(),
            top: day.year(),
            offset: 0.,
        }
    }

    // Chromium scrolls four pixels per wheel notch in the year list.
    // Account for the three month rows inserted under the expanded year.
    fn scroll(&mut self, delta: ScrollDelta) {
        let height = |year| {
            if year == self.expanded {
                25. + 3. * 34.
            } else {
                25.
            }
        };
        self.offset -= unscale_px(delta.pixel_delta(px(4. / 3.)).y);
        while self.offset < 0. && self.top > 1 {
            self.top -= 1;
            self.offset += height(self.top);
        }
        while self.offset >= height(self.top) && self.top < 9999 {
            self.offset -= height(self.top);
            self.top += 1;
        }
        self.offset = self.offset.clamp(
            0.,
            if self.top == 9999 {
                0.
            } else {
                height(self.top)
            },
        );
    }

    fn move_by(&mut self, delta: i32) {
        let month = (self.selected.year() - 1) * 12 + self.selected.month0() as i32 + delta;
        if (0..9999 * 12).contains(&month) {
            self.selected =
                NaiveDate::from_ymd_opt(1 + month / 12, (month % 12 + 1) as u32, 1).unwrap();
            self.expanded = self.selected.year();
            self.top = self.expanded;
            self.offset = 0.;
        }
    }
}

// Preserve fractional wheel and touchpad motion between rows.
fn scroll_steps(delta: ScrollDelta, remainder: &mut f32, row_height: f32) -> i32 {
    *remainder -= unscale_px(delta.pixel_delta(px(40.)).y) / row_height;
    let rows = remainder.round();
    *remainder -= rows;
    rows as i32
}

pub(in crate::ui::settings) struct Clock {
    before: String,
    value: NaiveDateTime,
    // Zero-based scroll positions for hour, minute and AM/PM.
    first: [u32; 3],
    focus: Focus,
    months: Option<MonthsMenu>,
    offset: [f32; 3],
}

impl Clock {
    pub(in crate::ui::settings) fn for_time(time: NaiveTime, twenty_four: bool) -> Self {
        let value = Local::now().date_naive().and_time(time);
        Self {
            before: time.to_string(),
            value,
            first: [
                part(value, 0, twenty_four),
                time.minute(),
                part(value, 2, twenty_four),
            ],
            focus: Focus::Time(0),
            months: None,
            offset: [0.; 3],
        }
    }

    pub(in crate::ui::settings) fn time(&self) -> NaiveTime {
        self.value.time()
    }

    // Escape first undoes a preview. A second press closes the picker.
    pub(in crate::ui::settings) fn revert_time(&mut self, twenty_four: bool) -> bool {
        let Ok(time) = self.before.parse::<NaiveTime>() else {
            return false;
        };
        if self.time() == time {
            return false;
        }
        self.value = self.value.date().and_time(time);
        self.first = [
            part(self.value, 0, twenty_four),
            time.minute(),
            part(self.value, 2, twenty_four),
        ];
        self.offset = [0.; 3];
        true
    }

    pub(in crate::ui::settings) fn time_key(&mut self, key: &str, shift: bool, twenty_four: bool) {
        let Focus::Time(i) = self.focus else { return };
        let columns = if twenty_four { 2 } else { 3 };
        match key {
            "tab" => self.tab(shift, twenty_four, false),
            "left" | "right" => {
                self.focus =
                    Focus::Time((i + if key == "left" { columns - 1 } else { 1 }) % columns);
            }
            "up" | "down" => {
                let count = periods(twenty_four)[i];
                let next = step(
                    part(self.value, i, twenty_four),
                    if key == "up" { -1 } else { 1 },
                    count,
                );
                self.value = set_part(self.value, i, next, twenty_four);
                if (next + count - self.first[i]) % count >= 7 {
                    self.first[i] = if key == "up" {
                        next
                    } else {
                        step(next, -6, count)
                    };
                }
            }
            _ => {}
        }
    }

    fn open_months(&mut self) {
        self.focus = Focus::Month;
        self.months = Some(MonthsMenu::new(self.value.date()));
    }

    fn choose_month(&mut self, first: NaiveDate) {
        let last = (first + Months::new(1) - first).num_days() as u32;
        let day = first.with_day(self.value.day().min(last)).unwrap();
        self.value = day.and_time(self.value.time());
        self.focus = Focus::Day;
        self.months = None;
    }

    fn tab(&mut self, reverse: bool, twenty_four: bool, once: bool) {
        use Focus::*;
        let mut order = if !once {
            vec![]
        } else if self.months.is_some() {
            vec![Month]
        } else {
            vec![Header, Previous, Next, Day, Clear, Today]
        };
        order.extend((0..if twenty_four { 2 } else { 3 }).map(Time));
        let i = order
            .iter()
            .position(|item| *item == self.focus)
            .unwrap_or_default();
        self.focus = order[(i + if reverse { order.len() - 1 } else { 1 }) % order.len()];
    }
}

fn periods(twenty_four: bool) -> [u32; 3] {
    if twenty_four {
        [24, 60, 0]
    } else {
        [12, 60, 2]
    }
}

fn part(value: NaiveDateTime, column: usize, twenty_four: bool) -> u32 {
    match column {
        0 => value.hour() % periods(twenty_four)[0],
        1 => value.minute(),
        _ => value.hour() / 12,
    }
}

fn set_part(value: NaiveDateTime, column: usize, index: u32, twenty_four: bool) -> NaiveDateTime {
    match column {
        0 if twenty_four => value.with_hour(index),
        0 => value.with_hour(value.hour() / 12 * 12 + index),
        1 => value.with_minute(index),
        _ => value.with_hour(value.hour() % 12 + index * 12),
    }
    .unwrap_or(value)
}

fn step(value: u32, delta: i32, count: u32) -> u32 {
    (value as i32 + delta).rem_euclid(count as i32) as u32
}

fn shift_month(date: NaiveDateTime, forward: bool) -> NaiveDateTime {
    let month = Months::new(1);
    let next = if forward {
        date.checked_add_months(month)
    } else {
        date.checked_sub_months(month)
    };
    next.filter(|v| (1..=9999).contains(&v.year()))
        .unwrap_or(date)
}

impl Editor {
    fn clock_input(&self) -> &Entity<InputState> {
        if self.timing == Timing::Once {
            &self.date
        } else {
            &self.time
        }
    }

    fn local_value(&self, value: &str) -> Option<NaiveDateTime> {
        if self.timing == Timing::Once {
            parse_date(value).filter(|v| (1..=9999).contains(&v.year()))
        } else {
            Some(Local::now().date_naive().and_time(parse_time(value)?))
        }
    }

    fn display_time(&self, value: NaiveDateTime) -> String {
        value
            .format(match (self.timing, self.twenty_four) {
                (Timing::Once, true) => "%Y-%m-%d %H:%M",
                (Timing::Once, false) => "%m/%d/%Y, %I:%M %p",
                (_, true) => "%H:%M",
                (_, false) => "%I:%M %p",
            })
            .to_string()
    }

    pub(super) fn open_clock(&mut self, w: &mut Window, cx: &mut App) {
        let input = self.clock_input();
        let before = input.read(cx).value().to_string();
        let value = self
            .local_value(&before)
            .unwrap_or_else(|| Local::now().naive_local());
        let focus = if self.timing == Timing::Once {
            Focus::Day
        } else {
            Focus::Time(0)
        };
        if !self.focus.picker.is_focused(w) {
            input.read(cx).focus_handle(cx).focus(w, cx);
        }
        self.clock = Some(Clock {
            before,
            value,
            focus,
            months: None,
            offset: [0.; 3],
            first: [
                part(value, 0, self.twenty_four),
                value.minute(),
                part(value, 2, self.twenty_four),
            ],
        });
    }

    // Preview changes directly in the field. Escape restores even a partially typed draft.
    fn preview(&self, w: &mut Window, cx: &mut App) {
        if let Some(clock) = &self.clock {
            let text = self.display_time(clock.value);
            self.clock_input()
                .update(cx, |field, cx| field.set_value(text, w, cx));
        }
    }

    pub(super) fn clock_key(&mut self, key: &str, shift: bool, w: &mut Window, cx: &mut App) {
        let Some(clock) = &mut self.clock else { return };
        use Focus::*;
        let mut close = false;
        match (clock.focus, key) {
            (_, "tab") => {
                clock.tab(shift, self.twenty_four, self.timing == Timing::Once);
                return;
            }
            (Month, "escape") => {
                clock.months = None;
                clock.focus = Day;
                return;
            }
            (_, "escape") => {
                // Chromium first reverts an edited value. Escape on an
                // unchanged field dismisses the picker, leaving Edit open.
                let input = if self.timing == Timing::Once {
                    &self.date
                } else {
                    &self.time
                };
                if input.read(cx).value().as_ref() == clock.before.as_str() {
                    self.clock = None;
                } else {
                    let before = clock.before.clone();
                    input.update(cx, |field, cx| field.set_value(before, w, cx));
                    self.open_clock(w, cx);
                }
                return;
            }
            (Header, "enter" | "space") => {
                clock.open_months();
                return;
            }
            (Month, "enter" | "space") => {
                if let Some(menu) = &clock.months {
                    clock.choose_month(menu.selected);
                }
            }
            (Month, _) => {
                let delta = match key {
                    "left" => -1,
                    "right" => 1,
                    "up" => -4,
                    "down" => 4,
                    "pageup" => -12,
                    "pagedown" => 12,
                    _ => return,
                };
                if let Some(menu) = &mut clock.months {
                    menu.move_by(delta);
                }
                return;
            }
            (Clear, "enter" | "space") => {
                self.date.update(cx, |input, cx| input.set_value("", w, cx));
                self.clock = None;
                return;
            }
            (Today, "enter" | "space") => {
                clock.value = Local::now().date_naive().and_time(clock.value.time());
                close = true;
            }
            (Previous | Next, "enter" | "space") => {
                clock.value = shift_month(clock.value, clock.focus == Next)
            }
            (_, "enter" | "space") => close = true,
            (Day, "pageup" | "pagedown") => {
                clock.value = shift_month(clock.value, key == "pagedown")
            }
            (Day, "left" | "right" | "up" | "down") => {
                let offset = match key {
                    "left" => -1,
                    "right" => 1,
                    "up" => -7,
                    _ => 7,
                };
                let next = clock.value + Duration::days(offset);
                if (1..=9999).contains(&next.year()) {
                    clock.value = next;
                }
            }
            (Time(_), "left" | "right") => {
                clock.time_key(key, shift, self.twenty_four);
                return;
            }
            (Time(_), "up" | "down") => clock.time_key(key, shift, self.twenty_four),
            _ => return,
        }
        self.preview(w, cx);
        if close {
            self.clock = None;
        }
    }
}

impl Editor {
    pub(super) fn time_key(&mut self, key: &str, w: &mut Window, cx: &mut App) -> bool {
        if self.timing == Timing::Interval {
            if !self.minutes.read(cx).focus_handle(cx).is_focused(w)
                || !matches!(key, "up" | "down")
            {
                return false;
            }
            let n = self
                .minutes
                .read(cx)
                .value()
                .parse::<f64>()
                .unwrap_or_default();
            let n = if key == "up" {
                n.floor() + 1.
            } else {
                n.ceil() - 1.
            };
            self.minutes.update(cx, |field, cx| {
                field.set_value(n.clamp(1., 5256000.).to_string(), w, cx)
            });
            return true;
        }
        let input = self.clock_input();
        if !input.read(cx).focus_handle(cx).is_focused(w) {
            return false;
        }
        if key == "down" && w.modifiers().alt {
            self.open_clock(w, cx);
            return true;
        }
        if !matches!(key, "up" | "down" | "left" | "right" | "a" | "p") {
            return false;
        }
        let text = input.read(cx).value();
        let Some(value) = self.local_value(&text) else {
            return false;
        };
        let selected = input.read(cx).selected_range();
        let segments = Self::segments(&text);
        let Some(index) = segments
            .iter()
            .position(|r| r.start <= selected.start && r.end >= selected.end)
        else {
            return false;
        };
        if matches!(key, "left" | "right") {
            let next = if key == "left" {
                index.saturating_sub(1)
            } else {
                (index + 1).min(segments.len() - 1)
            };
            input.update(cx, |field, cx| {
                field.set_selected_range(segments[next].clone(), cx)
            });
            return true;
        }
        let once = self.timing == Timing::Once;
        let twenty_four = segments.len() == if once { 5 } else { 2 };
        let delta = if key == "up" { 1 } else { -1 };
        let col = index.checked_sub(if once { 3 } else { 0 });
        if matches!(key, "a" | "p") && col != Some(2) {
            return false;
        }
        let result = if col == Some(0) {
            // Stepping from 11 to 12 crosses noon or midnight. Selecting
            // an hour in the popup instead preserves its AM/PM column.
            value.with_hour(step(value.hour(), delta, 24)).unwrap()
        } else if let Some(col) = col {
            let next = match key {
                "a" => 0,
                "p" => 1,
                _ => step(
                    part(value, col, twenty_four),
                    delta,
                    periods(twenty_four)[col],
                ),
            };
            set_part(value, col, next, twenty_four)
        } else {
            let mut first = value.with_day(1).unwrap();
            match if twenty_four { [2, 0, 1][index] } else { index } {
                0 => first = first.with_month0(step(value.month0(), delta, 12)).unwrap(),
                1 => {}
                _ => {
                    first = first
                        .with_year((value.year() + delta).clamp(1, 9999))
                        .unwrap()
                }
            }
            let days = (first + Months::new(1) - first).num_days() as u32;
            let day = if index == usize::from(twenty_four) + 1 {
                step(value.day0(), delta, days) + 1
            } else {
                value.day().min(days)
            };
            first.with_day(day).unwrap()
        };
        let text = self.display_time(result);
        let range = Self::segments(&text).get(index).cloned();
        input.update(cx, |field, cx| {
            field.set_value(text, w, cx);
            if let Some(range) = range {
                field.set_selected_range(range, cx);
            }
        });
        true
    }
}

impl Workspace {
    fn clock_highlight(&self) -> Rgba {
        if self.state.options.light {
            rgb(0x0075ff)
        } else {
            rgb(0x99c8ff)
        }
    }

    fn clock_button(
        &self,
        id: impl Into<SharedString>,
        selected: bool,
        cx: &Context<Self>,
        choose: impl Fn(&mut Clock) + 'static,
    ) -> Stateful<Div> {
        let hover = if selected {
            self.clock_highlight()
        } else {
            self.over()
        };
        row()
            .id(id.into())
            .cursor_pointer()
            .justify_center()
            .flex_none()
            .hover(move |s| s.bg(hover))
            .on_click(cx.listener(move |this, _, w, cx| {
                if let Some((_, clock)) = &mut this.preferences.snooze_clock {
                    choose(clock);
                    cx.notify();
                } else if let Some(f) = &mut this.preferences.schedule
                    && let Some(clock) = &mut f.clock
                {
                    let previous = clock.value;
                    choose(clock);
                    if clock.value != previous || clock.focus == Focus::Day {
                        f.preview(w, cx);
                    }
                    cx.notify();
                }
                cx.stop_propagation();
            }))
    }

    fn calendar_focus(&self) -> Rgba {
        rgb(if self.state.options.light {
            0xff9900
        } else {
            0xffffff
        })
    }

    fn task_months(&self, menu: &MonthsMenu, focused: bool, cx: &Context<Self>) -> Stateful<Div> {
        let light = self.state.options.light;
        let mut list = col()
            .id("scheduled-years")
            .h(px(227.))
            .overflow_hidden()
            .mt(px(2.))
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
                cx.stop_propagation();
                if let Some(menu) = this
                    .preferences
                    .schedule
                    .as_mut()
                    .and_then(|f| f.clock.as_mut())
                    .and_then(|clock| clock.months.as_mut())
                {
                    menu.scroll(event.delta);
                    cx.notify();
                }
            }));
        // Only nine collapsed years fit in this viewport. Opening a year
        // inserts the four-column grid immediately below its heading.
        for year in menu.top..(menu.top + 10).min(10000) {
            list = list.child(
                self.clock_button(format!("year-{year}"), false, cx, move |clock| {
                    if let Some(menu) = &mut clock.months {
                        menu.top = year;
                        menu.expanded = year;
                        menu.offset = 0.;
                        clock.focus = Focus::Month;
                    }
                })
                .h(px(25.))
                .when(year == menu.top, |s| s.mt(px(-menu.offset)))
                .justify_start()
                .px(px(8.))
                .mr(px(16.))
                .bg(rgb(if light { 0xeeeeee } else { 0x3b3b3b }))
                .border_b_1()
                .border_color(rgb(if light { 0xd0d0d0 } else { 0xc8c8c8 }))
                .child(year.to_string()),
            );
            if year != menu.expanded {
                continue;
            }
            for quarter in 0..3 {
                let mut months = row().mr(px(16.)).h(px(34.)).flex_none();
                for i in 0..4 {
                    let month = NaiveDate::from_ymd_opt(year, quarter * 4 + i + 1, 1).unwrap();
                    let selected = month == menu.selected;
                    months = months.child(
                        self.clock_button(format!("month-{month}"), selected, cx, move |clock| {
                            clock.choose_month(month)
                        })
                        .aria_label(month.format("%B %Y").to_string())
                        .h_full()
                        .flex_1()
                        .when(selected, |s| {
                            s.bg(self.clock_highlight())
                                .font_weight(FontWeight::BOLD)
                                .text_color(rgb(if light { 0xffffff } else { 0x282828 }))
                        })
                        .when(selected && focused, |s| {
                            s.border_2().border_color(self.calendar_focus())
                        })
                        .child(month.format("%b").to_string()),
                    );
                }
                list = list.child(months);
            }
        }
        list
    }

    fn task_calendar(&self, clock: &Clock, cell: f32, cx: &Context<Self>) -> Div {
        let month = clock.value.date().with_day(1).unwrap();
        let first = month - Duration::days(month.weekday().num_days_from_sunday().into());
        let today = Local::now().date_naive();
        let arrow = |forward| {
            self.clock_button(
                if forward { "next-month" } else { "prev-month" },
                false,
                cx,
                move |clock| {
                    clock.focus = Focus::Day;
                    clock.value = shift_month(clock.value, forward);
                },
            )
            .aria_label(if forward {
                "Next month"
            } else {
                "Previous month"
            })
            .size(px(30.))
            .when(
                clock.focus
                    == if forward {
                        Focus::Next
                    } else {
                        Focus::Previous
                    },
                |s| {
                    s.border_2()
                        .rounded(px(3.))
                        .border_color(self.calendar_focus())
                },
            )
            .child(
                icon(if forward { "arrow-down" } else { "arrow-up" })
                    .size(px(16.))
                    .text_color(self.fg()),
            )
        };
        let header = self
            .clock_button("schedule-month", false, cx, |clock| {
                if clock.months.is_some() {
                    clock.months = None;
                    clock.focus = Focus::Day;
                } else {
                    clock.open_months();
                }
            })
            .aria_label("Choose month and year")
            .pl(px(2.))
            .h(px(24.))
            .font_weight(FontWeight::BOLD)
            .when(clock.months.is_some(), |s| s.text_color(self.dim()))
            .when(clock.focus == Focus::Header, |s| {
                s.border_2()
                    .rounded(px(3.))
                    .border_color(self.calendar_focus())
            })
            .child(month.format("%B %Y").to_string())
            .child(icon("chevron-down").size(px(12.)));
        let mut calendar = col()
            .w(px(cell * 7. + 17.))
            .h(px(274.))
            .text_size(px(13.))
            .border_r_1()
            .border_color(self.edge())
            .px(px(8.))
            .pt(px(5.))
            .gap(px(2.))
            .child(
                row()
                    .h(px(30.))
                    .flex_none()
                    .child(header)
                    .child(spacer())
                    .when(clock.months.is_none(), |s| {
                        s.child(arrow(false)).child(arrow(true))
                    }),
            );
        if let Some(menu) = &clock.months {
            return calendar.child(self.task_months(menu, clock.focus == Focus::Month, cx));
        }
        let mut names = row().h(px(28.)).mt(px(4.));
        for name in ["S", "M", "T", "W", "T", "F", "S"] {
            names = names.child(row().w(px(cell)).justify_center().child(name));
        }
        calendar = calendar.child(names);
        for week in 0..6 {
            let mut days = row().h(px(26.));
            for col in 0..7 {
                let day = first + Duration::days(week * 7 + col);
                let selected = day == clock.value.date();
                let button = self
                    .clock_button(format!("date-{day}"), selected, cx, move |clock| {
                        if (1..=9999).contains(&day.year()) {
                            clock.focus = Focus::Day;
                            clock.value = day.and_time(clock.value.time());
                        }
                    })
                    .aria_label(day.format("%B %-d, %Y").to_string())
                    .w(px(cell))
                    .h_full()
                    .when(day.month() != month.month(), |s| s.text_color(self.dim()))
                    .when(day == today, |s| {
                        s.border_1().border_color(self.clock_highlight())
                    })
                    .when(selected, |s| {
                        s.bg(self.clock_highlight())
                            .text_color(rgb(if self.state.options.light {
                                0xffffff
                            } else {
                                0x282828
                            }))
                    })
                    .when(selected && clock.focus == Focus::Day, |s| {
                        s.border_2().border_color(self.calendar_focus())
                    })
                    .child(day.day().to_string());
                days = days.child(button);
            }
            calendar = calendar.child(days);
        }
        let action = |label: &'static str, day: Option<NaiveDate>| {
            row()
                .id(label)
                .when(
                    clock.focus
                        == if day.is_some() {
                            Focus::Today
                        } else {
                            Focus::Clear
                        },
                    |s| {
                        s.border_2()
                            .rounded(px(3.))
                            .border_color(self.calendar_focus())
                    },
                )
                .h(px(22.))
                .mx(px(8.))
                .px(px(2.))
                .cursor_pointer()
                .text_color(self.clock_highlight())
                .hover(|s| s.bg(self.over()))
                .child(label)
                .on_click(cx.listener(move |this, _, w, cx| {
                    if let Some(f) = &mut this.preferences.schedule
                        && let Some(clock) = f.clock.take()
                    {
                        let text = day
                            .map(|d| f.display_time(d.and_time(clock.value.time())))
                            .unwrap_or_default();
                        f.date.update(cx, |input, cx| input.set_value(text, w, cx));
                        cx.notify();
                    }
                    cx.stop_propagation();
                }))
        };
        calendar.child(
            row()
                .h(px(32.))
                .justify_between()
                .child(action("Clear", None))
                .child(action("Today", Some(today))),
        )
    }

    pub(super) fn task_clock(
        &self,
        f: &Editor,
        clock: &Clock,
        w: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        self.time_picker(clock, f.timing == Timing::Once, f.twenty_four, w, cx)
    }

    pub(in crate::ui::settings) fn time_picker(
        &self,
        clock: &Clock,
        once: bool,
        twenty_four: bool,
        w: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let snooze = self.preferences.snooze_clock.is_some();
        let cell = if w.viewport_size().width < px(420.) {
            26.
        } else {
            28.
        };
        let mut picker = row()
            .id("scheduled-clock")
            .items_center()
            .p(px(3.))
            .gap(px(4.))
            .font_family(if cfg!(target_os = "linux") {
                "Liberation Sans"
            } else {
                "Arial"
            })
            .text_size(px(14.))
            .line_height(px(18.))
            .bg(rgb(if self.state.options.light {
                0xffffff
            } else {
                0x3b3b3b
            }))
            .text_color(self.fg())
            .border_1()
            .border_color(if snooze { rgb(0xbfbfbf) } else { self.dim() })
            .when(!snooze, |s| s.shadow_lg())
            .occlude()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                if this.preferences.snooze_clock.is_some() {
                    this.close_snooze_clock(true);
                } else if let Some(f) = &mut this.preferences.schedule {
                    f.clock = None;
                }
                cx.notify();
            }))
            .on_click(|_, _, cx| cx.stop_propagation())
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .when(once, |s| s.child(self.task_calendar(clock, cell, cx)));
        for (i, count) in periods(twenty_four)
            .into_iter()
            .enumerate()
            .filter(|(_, n)| *n > 0)
        {
            let mut column = col()
                .id(("scheduled-clock-column", i))
                .w(px(52.))
                .h(px(252.))
                .on_scroll(cx.listener(move |this, event: &ScrollEvent, _, cx| {
                    cx.stop_propagation();
                    if count > 2
                        && let Some(clock) = this
                            .preferences
                            .schedule
                            .as_mut()
                            .and_then(|f| f.clock.as_mut())
                            .or_else(|| {
                                this.preferences
                                    .snooze_clock
                                    .as_mut()
                                    .map(|(_, clock)| clock)
                            })
                    {
                        let delta = scroll_steps(event.delta, &mut clock.offset[i], 36.);
                        clock.first[i] = step(clock.first[i], delta, count);
                        cx.notify();
                    }
                }));
            for j in 0..count.min(7) {
                let index = (clock.first[i] + j) % count;
                let selected = index == part(clock.value, i, twenty_four);
                let label = match (i, index) {
                    (0, 0) if !twenty_four => "12".to_owned(),
                    (2, 0) => "AM".to_owned(),
                    (2, _) => "PM".to_owned(),
                    _ => format!("{index:02}"),
                };
                column = column.child(
                    self.clock_button(format!("clock-{i}-{j}"), selected, cx, move |clock| {
                        clock.value = set_part(clock.value, i, index, twenty_four);
                        clock.focus = Focus::Time(i);
                    })
                    .w(px(52.))
                    .h(px(36.))
                    .rounded(px(2.))
                    .when(selected, |s| {
                        s.bg(self.clock_highlight())
                            .text_color(rgb(if self.state.options.light {
                                0xffffff
                            } else {
                                0x282828
                            }))
                            .font_weight(FontWeight::BOLD)
                    })
                    .when(selected && clock.focus == Focus::Time(i), |s| {
                        s.border_2().border_color(self.fg())
                    })
                    .child(label),
                );
            }
            picker = picker.child(column);
        }
        let anchor = anchored()
            .anchor(Anchor::TopLeft)
            .position_mode(AnchoredPositionMode::Local)
            .attach(
                Bounds::new(
                    Point::default(),
                    size(
                        px(if once { 224. } else { 128. }),
                        px(if self.preferences.phone { 36. } else { 32. })
                            - px(if snooze { 5. } else { 0. }),
                    ),
                ),
                Anchor::BottomLeft,
            )
            .snap_to_window_with_margin(Edges {
                top: px(48.),
                right: px(8.),
                bottom: px(8.),
                left: px(8.),
            })
            .child(picker);
        deferred(div().absolute().left_0().top_0().child(anchor)).priority(5)
    }
}
