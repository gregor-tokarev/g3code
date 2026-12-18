use super::*;

pub(in crate::ui) struct ThreadDrag {
    pub(super) id: Id,
    pub(super) from: Section,
    start: Point<Pixels>,
    point: Point<Pixels>,
    initial: Bounds<Pixels>,
    list: Bounds<Pixels>,
    start_offset: Pixels,
    // Hit-test against the undisturbed list. The extra headers and the
    // moving card must not push the target back and forth under the pointer.
    positions: Vec<(Row, Bounds<Pixels>)>,
    sections: HashMap<Id, Section>,
    sweep: Option<Vec<Id>>,
    context_only: bool,
    references: Vec<Id>,
    last_y: Pixels,
    over_pins: bool,
    pub(super) target: Option<Section>,
    pub(super) before: Option<Id>,
    dragging: bool,
    cancelled: bool,
    pub(super) context: bool,
}

impl ThreadDrag {
    pub(in crate::ui) fn fingerprint(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.id.hash(&mut h);
        std::mem::discriminant(&self.from).hash(&mut h);
        self.dragging.hash(&mut h);
        self.cancelled.hash(&mut h);
        self.context.hash(&mut h);
        self.target.map(|s| std::mem::discriminant(&s)).hash(&mut h);
        self.before.hash(&mut h);
        if let Some(sweep) = &self.sweep {
            true.hash(&mut h);
            sweep.len().hash(&mut h);
            for id in sweep {
                id.hash(&mut h);
            }
        } else {
            false.hash(&mut h);
        }
        h.finish()
    }

    pub(super) fn verb(&self) -> Option<(&'static str, &'static str)> {
        match self.target? {
            next if next == self.from => None,
            Section::Pinned => Some(("pin", "Pin")),
            Section::Settled => Some(("circle-check", "Settle")),
            Section::Active if self.from == Section::Pinned => Some(("pin-off", "Unpin")),
            Section::Active if self.from == Section::Settled => Some(("undo-2", "Un-settle")),
            Section::Active => Some(("alarm-clock-off", "Wake")),
            _ => None,
        }
    }

    fn update(&mut self, scroll: &ScrollHandle, point: Point<Pixels>) {
        self.point = point;
        self.target = None;
        self.before = None;
        let y = point.y + self.start_offset - scroll.offset().y;
        if let Some(sweep) = &mut self.sweep {
            let near = self
                .positions
                .iter()
                .rposition(|(row, b)| matches!(row, Row::Thread(_)) && b.top() <= y)
                .unwrap_or(0);
            let start = self
                .positions
                .iter()
                .position(|(row, _)| *row == Row::Thread(self.id))
                .unwrap_or(near);
            sweep.clear();
            sweep.extend(
                self.positions[start.min(near)..=start.max(near)]
                    .iter()
                    .filter_map(|(row, _)| match row {
                        Row::Thread(id) if self.sections.get(id) == Some(&self.from) => Some(*id),
                        _ => None,
                    }),
            );
            return;
        }
        self.context =
            self.context_only || point.x > self.list.right() || point.x < self.list.left();
        if self.context {
            return;
        }
        let header = |name| {
            self.positions
                .iter()
                .find(|(row, _)| *row == Row::Shelf(name))
                .map(|(_, b)| b.top())
        };
        // Follow the moving Active divider in the direction of travel.
        // Opening a gap moves the divider, but must not move the target
        // back across it while the pointer rests in the same place.
        let pin = Section::Pinned;
        let label = if self.from == pin { px(0.) } else { px(24.) };
        let mut divider = self
            .positions
            .iter()
            .rev()
            .find_map(|(row, b)| match row {
                Row::Thread(id) if self.sections.get(id) == Some(&pin) => Some(b.bottom() + px(3.)),
                _ => None,
            })
            .unwrap_or_else(|| {
                self.positions
                    .iter()
                    .find_map(|(row, b)| match row {
                        Row::Thread(id) if self.sections.get(id) == Some(&Section::Active) => {
                            Some(b.top())
                        }
                        _ => None,
                    })
                    .unwrap_or(self.list.top() + self.start_offset)
            })
            + label;
        if self.over_pins != (self.from == pin) {
            divider += if self.over_pins {
                px(81.)
            } else {
                -self.initial.size.height - px(3.)
            };
        }
        if y < self.last_y && y <= divider + px(24.) {
            self.over_pins = true;
        } else if y > self.last_y && y >= divider {
            self.over_pins = false;
        }
        self.last_y = y;
        let target = if self.over_pins {
            pin
        } else if header("Settled").is_some_and(|top| y >= top) {
            self.target = Some(Section::Settled);
            return;
        } else if header("Working").is_some_and(|top| y >= top)
            || header("Snoozed").is_some_and(|top| y >= top)
        {
            return;
        } else {
            Section::Active
        };
        self.target = Some(target);
        // Use the middle of the lifted card, not the point where it
        // happened to be grabbed. A row moving up goes before its closest
        // neighbour. A row moving down goes after that neighbour.
        let center = y + self.initial.center().y - self.start.y;
        let offset = label
            + if target == Section::Active {
                px(24.)
            } else {
                px(0.)
            };
        let mut rows = self
            .positions
            .iter()
            .filter_map(|(row, b)| match row {
                Row::Thread(id) if self.sections.get(id) == Some(&target) => Some((*id, b)),
                _ => None,
            })
            .peekable();
        let mut closest = None;
        let mut distance = px(f32::MAX);
        while let Some((id, b)) = rows.next() {
            let local = b.center().y + offset;
            let delta = (center - local).abs();
            if delta > distance {
                break;
            }
            distance = delta;
            closest = if b.top() > self.initial.top() || id == self.id {
                rows.peek().map(|(next, _)| *next)
            } else if rows.peek().is_none() && center > local + b.size.height / 3. {
                None
            } else {
                Some(id)
            };
        }
        self.before = closest.filter(|id| *id != self.id);
    }

    pub(super) fn moving(&self) -> bool {
        !self.context && self.sweep.is_none()
    }

    pub(super) fn swept(&self, id: Id) -> bool {
        self.sweep.as_ref().is_some_and(|rows| rows.contains(&id))
    }
}

impl Workspace {
    pub(in crate::ui) fn dragging_thread(&self) -> Option<&ThreadDrag> {
        self.thread_drag
            .as_ref()
            .filter(|d| d.dragging && !d.cancelled)
    }

    pub(in crate::ui) fn thread_drag_point(&self) -> Option<Point<Pixels>> {
        self.dragging_thread()
            .filter(|d| d.context)
            .map(|d| d.point)
    }

    pub(super) fn press_thread(&mut self, id: Id, event: &MouseDownEvent, sweep: bool, cx: &App) {
        self.thread_drag = None;
        self.thread_selection.pointer_focus = None;
        self.thread_selection.keyboard_row = None;
        if self.renaming.is_some() || self.menu.is_some() || event.modifiers.modified() {
            return;
        }
        let Some(thread) = self.state.threads.iter().find(|t| t.id == id && !t.unsent) else {
            return;
        };
        let search = self.thread_search.active(cx);
        let scroll = if search {
            &self.thread_search.scroll
        } else {
            &self.area_focus.row_scroll
        };
        let working = |t: &Thread| {
            t.section == Section::Active
                && (t.running || self.setting_up.contains_key(&t.id))
                && !self.questions.contains_key(&t.id)
                && !self.state.options.hide_working
                && !self.state.options.group_by_project
        };
        let context_only =
            search || !sweep && (self.state.options.group_by_project || working(thread));
        let sections = self
            .state
            .threads
            .iter()
            .filter(|row| !row.unsent && working(row) == working(thread))
            .map(|row| (row.id, row.section))
            .collect();
        let positions: Vec<_> = self
            .area_focus
            .rows
            .order
            .iter()
            .filter_map(|(row, index)| {
                let mut bounds = scroll.bounds_for_item(*index)?;
                bounds.origin += scroll.offset();
                Some((*row, bounds))
            })
            .collect();
        let initial = if context_only {
            scroll.bounds()
        } else if let Some((_, b)) = positions.iter().find(|(row, _)| *row == Row::Thread(id)) {
            *b
        } else {
            return;
        };
        self.thread_drag = Some(ThreadDrag {
            id,
            from: thread.section,
            start: event.position,
            point: event.position,
            initial,
            context_only,
            references: self.thread_selection.context_threads(id),
            sections,
            sweep: sweep.then(|| vec![id]),
            last_y: event.position.y,
            over_pins: thread.section == Section::Pinned,
            list: scroll.bounds(),
            start_offset: scroll.offset().y,
            positions,
            target: None,
            before: None,
            dragging: false,
            cancelled: false,
            context: false,
        });
    }

    pub(in crate::ui) fn move_thread_drag(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(d) = &mut self.thread_drag else {
            return false;
        };
        if !event.dragging() {
            self.thread_drag = None;
            cx.notify();
            return false;
        }
        if d.cancelled || !d.dragging && (event.position - d.start).magnitude() < 6. {
            return true;
        }
        d.dragging = true;
        let scroll = &self.area_focus.row_scroll;
        if !d.context_only && event.position.x < d.list.right() && event.position.x >= d.list.left()
        {
            let delta = if event.position.y < d.list.top() + px(18.) {
                14.
            } else if event.position.y > d.list.bottom() - px(18.) {
                -14.
            } else {
                0.
            };
            let mut offset = scroll.offset();
            offset.y = (offset.y + px(delta)).clamp(-scroll.max_offset().y, px(0.));
            scroll.set_offset(offset);
        } else if !d.context_only {
            scroll.set_offset(point(scroll.offset().x, d.start_offset));
        }
        d.update(scroll, event.position);
        let focus = !d.context_only && d.sweep.is_none();
        let id = d.id;
        self.hint = None;
        self.thread_hint.clear();
        if focus && !self.thread_has_focus(id, window) {
            self.focus_thread_title(id, false, window, cx);
        }
        cx.notify();
        true
    }

    pub(in crate::ui) fn cancel_thread_drag(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(d) = self.thread_drag.as_mut().filter(|d| d.dragging) else {
            return false;
        };
        d.cancelled = true;
        let id = d.id;
        if d.context_only && self.thread_search.active(cx) {
            self.thread_search.cancel_filter(window, cx);
        } else if !d.context_only && d.sweep.is_none() {
            self.thread_selection.pointer_row = Some(id);
            self.thread_selection.keyboard_row = Some(id);
            self.focus_thread_title(id, false, window, cx);
        }
        cx.notify();
        true
    }

    pub(in crate::ui) fn release_thread_drag(
        &mut self,
        event: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.button != MouseButton::Left {
            return;
        }
        let Some(mut d) = self.thread_drag.take().filter(|d| d.dragging) else {
            return;
        };
        cx.stop_propagation();
        cx.notify();
        if d.cancelled
            || self.settings.is_some()
            || self.menu.is_some()
            || !self
                .state
                .threads
                .iter()
                .any(|t| t.id == d.id && t.section == d.from && !t.unsent)
        {
            return;
        }
        d.update(&self.area_focus.row_scroll, event.position);
        if let Some(mut ids) = d.sweep {
            let visible = self.visible_sidebar_threads();
            if !ids.iter().all(|id| {
                visible
                    .iter()
                    .any(|t| t.id == *id && t.section == d.from && !t.unsent)
            }) {
                return;
            }
            let settle = matches!(d.from, Section::Pinned | Section::Active);
            if settle && !ids.iter().all(|id| self.guard_document(*id, window, cx)) {
                return;
            }
            self.thread_selection.clear();
            ids.sort_by_key(|id| Some(*id) == self.selected);
            for id in ids {
                if settle {
                    self.organize_thread(id, Section::Settled, None, true);
                } else {
                    self.request(Request::Edit(id, Edit::Organize(Section::Active, None)));
                }
            }
            return;
        }
        if d.context {
            if (event.position.x < d.list.left() || event.position.x > d.list.right())
                && self.accepts_thread_context(event.position)
            {
                self.drop_context_threads(d.references, event.position, window, cx);
            }
            return;
        }
        if !self.visible_sidebar_threads().iter().any(|t| t.id == d.id) {
            return;
        }
        let Some(section) = d.target else {
            return;
        };
        let id = d.id;
        if section == d.from {
            let next = d
                .positions
                .iter()
                .skip_while(|(row, _)| *row != Row::Thread(id))
                .skip(1)
                .find_map(|(row, _)| match row {
                    Row::Thread(key) if d.sections.get(key) == Some(&section) => Some(*key),
                    _ => None,
                });
            if d.before == next {
                return;
            }
        }
        self.thread_selection.clear();
        // Keep the row as the anchor for the next arrow key. A shortcut
        // such as Undo must not reveal a keyboard tooltip after a drop.
        self.thread_selection.pointer_focus = Some(id);
        if section == Section::Settled {
            if d.from != section && self.guard_document(id, window, cx) {
                self.organize_thread(id, section, None, true);
            }
        } else if section == Section::Active
            && d.from == Section::Pinned
            && self.pref_on("confirm-unpin", false)
        {
            self.act(Act::Menu(Menu::ConfirmOrganize(id, section)), window, cx);
        } else {
            self.submit_organization(
                id,
                Edit::Place {
                    from: d.from,
                    section,
                    before: d.before,
                },
                false,
            );
        }
    }

    pub(super) fn drag_boundary(&self, name: &'static str, selected: bool) -> Div {
        let tint = if selected {
            self.scheme_color("accent", rgb(0x3174ff))
        } else {
            self.fg().opacity(0.8)
        };
        let line = if selected {
            tint.opacity(0.5)
        } else {
            self.fg().opacity(0.25)
        };
        row()
            .h(px(24.))
            .flex_none()
            .mb(px(-1.))
            .mx(px(10.))
            .gap(px(8.))
            .text_size(px(12.))
            .font_weight(weight())
            .text_color(tint)
            .child(self.tr(name))
            .child(div().h(px(1.)).flex_1().bg(line))
    }

    pub(in crate::ui) fn thread_drag_overlay(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let d = self.dragging_thread()?;
        let thread = self.state.threads.iter().find(|t| t.id == d.id)?;
        if d.context {
            let count = d.references.len();
            let title = thread.title.clone();
            return Some(
                row()
                    .absolute()
                    .left(d.point.x + px(12.))
                    .top(d.point.y + px(12.))
                    .h(px(38.))
                    .max_w(px(288.))
                    .px(px(12.))
                    .gap(px(8.))
                    .border_1()
                    .border_color(self.scheme_color(
                        "edge",
                        if self.state.options.light {
                            self.edge()
                        } else {
                            rgb(0x272727)
                        },
                    ))
                    .rounded(px(8.))
                    .bg(self.surface())
                    .shadow_lg()
                    .child(icon("messages-square").size(px(16.)).text_color(self.dim()))
                    .child(div().min_w_0().truncate().child(title))
                    .when(count > 1, |r| {
                        r.child(
                            row()
                                .h(px(16.))
                                .px(px(6.))
                                .flex_none()
                                .rounded_full()
                                .bg(self.over())
                                .text_size(px(12.))
                                .text_color(self.dim())
                                .child(format!("+{}", count - 1)),
                        )
                    }),
            );
        }
        if d.sweep.is_some() {
            return None;
        }
        let bounds = d.initial;
        let min = d.list.top() + px(if d.from == Section::Pinned { 0. } else { 24. });
        let top = (bounds.top() + (d.point.y - d.start.y))
            .clamp(min, (d.list.bottom() - bounds.size.height).max(min));
        Some(
            div()
                .absolute()
                .left(bounds.left())
                .top(top)
                .w(bounds.size.width)
                .child(self.sidebar_card(
                    Card::local(self, thread),
                    &RowLayout::read(self),
                    None,
                    None,
                    window,
                    cx,
                )),
        )
    }

    pub(super) fn drag_badge(&self, glyph: &'static str, label: &'static str, muted: bool) -> Div {
        let accent = self.scheme_color(
            "accent",
            rgb(if self.state.options.light {
                0x1b4ed8
            } else {
                0x397aff
            }),
        );
        let color = if muted { self.dim() } else { accent };
        row()
            .h(px(20.))
            .px(px(6.))
            .flex_none()
            .gap(px(4.))
            .rounded(px(4.))
            .text_size(px(11.))
            .font_weight(weight())
            .border_1()
            .border_color(accent.opacity(0.4))
            .bg(accent.opacity(0.08))
            .text_color(color)
            .child(icon(glyph).size(px(12.)).text_color(color))
            .child(self.tr(label))
    }
}
