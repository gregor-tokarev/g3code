use super::*;

/// Keep the keyboard inside the editor. The main window remains mounted behind it.
pub(super) struct Controls {
    selects: [FocusHandle; 6],
    pub(super) model: FocusHandle,
    pub(super) traits: FocusHandle,
    pub(super) timing: [FocusHandle; 3],
    pub(super) picker: FocusHandle,
    pub(super) days: [FocusHandle; 7],
    pub(super) enabled: FocusHandle,
    pub(super) cancel: FocusHandle,
    pub(super) submit: FocusHandle,
    pub(super) close: FocusHandle,
}

impl Controls {
    pub(super) fn new(cx: &App) -> Self {
        Self {
            selects: std::array::from_fn(|_| cx.focus_handle()),
            model: cx.focus_handle(),
            traits: cx.focus_handle(),
            timing: std::array::from_fn(|_| cx.focus_handle()),
            picker: cx.focus_handle(),
            days: std::array::from_fn(|_| cx.focus_handle()),
            enabled: cx.focus_handle(),
            cancel: cx.focus_handle(),
            submit: cx.focus_handle(),
            close: cx.focus_handle(),
        }
    }

    pub(super) fn select(&self, key: Field) -> &FocusHandle {
        &self.selects[key as usize]
    }

    pub(super) fn arrow_key(&self, key: &str, w: &mut Window, cx: &mut App) -> bool {
        if !matches!(key, "left" | "right" | "home" | "end") {
            return false;
        }
        for group in [self.timing.as_slice(), self.days.as_slice()] {
            if let Some(i) = group.iter().position(|button| button.is_focused(w)) {
                let len = group.len();
                let monday = usize::from(len == 7);
                let next = match key {
                    "home" => monday,
                    "end" => (monday + len - 1) % len,
                    "left" => (i + len - 1) % len,
                    _ => (i + 1) % len,
                };
                group[next].focus(w, cx);
                return true;
            }
        }
        false
    }
}

impl Editor {
    pub(super) fn tab(&self, reverse: bool, with_traits: bool, w: &mut Window, cx: &mut App) {
        let controls = &self.focus;
        let select = |key| controls.select(key).clone();
        let mut order = Vec::new();
        if self.existing.is_none() {
            order.push((select(Field::Machine), Some(0)));
        }
        order.push((self.name.read(cx).focus_handle(cx), Some(1)));
        order.push((select(Field::Destination), Some(2)));
        if self.mode != TaskMode::NewThread {
            order.push((select(Field::Thread), Some(2)));
        }
        if self.existing.is_none() {
            order.push((select(Field::Project), Some(3)));
        }
        order.push((select(Field::Workspace), Some(3)));
        match self.workspace {
            WorkspaceMode::Worktree => order.push((select(Field::Base), Some(4))),
            WorkspaceMode::Checkout => {
                order.push((self.checkout.read(cx).focus_handle(cx), Some(4)))
            }
            WorkspaceMode::Root => {}
        }
        let prompt = 4 + usize::from(self.workspace != WorkspaceMode::Root);
        order.push((self.prompt.read(cx).focus_handle(cx), Some(prompt)));
        if self.thread.is_none() {
            order.push((controls.model.clone(), Some(prompt + 1)));
            if with_traits {
                order.push((controls.traits.clone(), Some(prompt + 1)));
            }
        }
        let timing = controls
            .timing
            .iter()
            .find(|button| button.is_focused(w))
            .unwrap_or(&controls.timing[self.timing as usize]);
        let time = match self.timing {
            Timing::Fixed => &self.time,
            Timing::Once => &self.date,
            Timing::Interval => &self.minutes,
        };
        order.push((timing.clone(), Some(prompt + 2)));
        order.push((time.read(cx).focus_handle(cx), Some(prompt + 2)));
        if self.timing != Timing::Interval {
            order.push((controls.picker.clone(), Some(prompt + 2)));
        }
        if self.timing == Timing::Fixed {
            let day = controls
                .days
                .iter()
                .find(|button| button.is_focused(w))
                .unwrap_or(&controls.days[1]);
            order.push((day.clone(), Some(prompt + 2)));
        }
        order.extend([
            (controls.enabled.clone(), Some(prompt + 3)),
            (controls.cancel.clone(), None),
            (controls.submit.clone(), None),
            (controls.close.clone(), None),
        ]);
        let n = order.len();
        if time.read(cx).focus_handle(cx).is_focused(w)
            && self.timing != Timing::Interval
            && Self::focus_segment(time, reverse, false, cx)
        {
            return;
        }
        let current = order.iter().position(|(h, _)| h.is_focused(w)).unwrap_or(0);
        let (next, row) = &order[(current + if reverse { n - 1 } else { 1 }) % n];
        next.focus(w, cx);
        if self.name.read(cx).focus_handle(cx).is_focused(w) {
            self.name.update(cx, |input, cx| input.select_all(w, cx));
        } else if time.read(cx).focus_handle(cx).is_focused(w) {
            if self.timing == Timing::Interval {
                time.update(cx, |input, cx| input.select_all(w, cx));
            } else {
                Self::focus_segment(time, reverse, true, cx);
            }
        }
        if let Some(row) = row {
            self.reveal(*row, prompt, w);
        }
    }

    // The browser navigates hours, minutes and AM/PM separately. Use the same
    // order for both supported clock formats and the one-time date field.
    fn focus_segment(
        input: &Entity<InputState>,
        reverse: bool,
        entering: bool,
        cx: &mut App,
    ) -> bool {
        let value = input.read(cx).value();
        if !value.is_ascii() {
            return false;
        }
        let mut segments = Self::segments(&value);
        if reverse {
            segments.reverse();
        }
        let current = input.read(cx).selected_range();
        let Some(index) = (if entering {
            Some(0)
        } else {
            segments
                .iter()
                .position(|r| r.start <= current.start && r.end >= current.end)
                .map(|i| i + 1)
        }) else {
            return false;
        };
        let Some(range) = segments.get(index).cloned() else {
            return false;
        };
        input.update(cx, |field, cx| field.set_selected_range(range, cx));
        true
    }

    pub(super) fn segments(value: &str) -> Vec<std::ops::Range<usize>> {
        let mut segments = Vec::new();
        let mut start = None;
        for (i, b) in value.bytes().chain(std::iter::once(b' ')).enumerate() {
            if b.is_ascii_alphanumeric() {
                start.get_or_insert(i);
            } else if let Some(first) = start.take() {
                segments.push(first..i);
            }
        }
        segments
    }

    fn reveal(&self, row: usize, prompt: usize, w: &Window) {
        let Some(bounds) = self.scroll.bounds_for_item(row) else {
            return;
        };
        let view = self.scroll.bounds();
        let offset = self.scroll.offset().y;
        let phone = w.viewport_size().width < px(640.);
        let height = if phone { 32. } else { 28. };
        let label = if phone { 24. } else { 22. };
        let second = (row == 2 && self.focus.select(Field::Thread).is_focused(w))
            || (row == 3 && phone && self.focus.select(Field::Workspace).is_focused(w));
        let (start, end) = if row == prompt + 2 {
            if self.focus.timing.iter().any(|t| t.is_focused(w)) {
                (bounds.top(), bounds.top() + px(28.))
            } else if self.focus.days.iter().any(|d| d.is_focused(w)) {
                (bounds.bottom() - px(height), bounds.bottom())
            } else {
                let top = bounds.top()
                    + px(if bounds.size.height > px(122.) {
                        68.
                    } else {
                        40.
                    });
                (top, top + px(height + 4.))
            }
        } else if row == 2 || (row == 3 && phone) {
            let start = bounds.top()
                + px(label
                    + if second {
                        height + if row == 2 { 6. } else { 42. }
                    } else {
                        0.
                    });
            (start, start + px(height))
        } else {
            (bounds.top(), bounds.bottom())
        };
        let margin = px(24.).min(((view.size.height - (end - start)) / 2.).max(px(0.)));
        let next = if start + offset >= view.bottom() || end + offset <= view.top() {
            view.center().y - (start + end) / 2.
        } else if end + offset > view.bottom() - margin {
            view.bottom() - margin - end
        } else if start + offset < view.top() + margin {
            view.top() + margin - start
        } else {
            return;
        };
        self.scroll.set_offset(point(
            px(0.),
            next.clamp(-self.scroll.max_offset().y, px(0.)),
        ));
    }
}
