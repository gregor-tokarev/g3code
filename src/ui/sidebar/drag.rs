use super::*;
mod folders;
mod groups;
use folders::FolderDrag;
use groups::GroupDrag;

pub(in crate::ui) struct ThreadDrag {
    source: Row,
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
    references: Vec<selection::ThreadKey>,
    groups: Option<GroupDrag>,
    folders: Option<FolderDrag>,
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
        self.source.hash(&mut h);
        self.folder_target().hash(&mut h);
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
        if let Some(folders) = &mut self.folders {
            folders.update(&self.positions, y);
            return;
        }
        if let Some(groups) = &mut self.groups {
            self.target = groups.update(&self.positions, y);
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

    pub(super) fn reserve_slot(&self) -> bool {
        self.moving() && self.groups.is_none() && self.folders.is_none()
    }

    fn heading(&self) -> bool {
        matches!(self.source, Row::Group(..) | Row::Folder(_))
    }

    pub(super) fn folder_target(&self) -> Option<Folder> {
        if self.context {
            return None;
        }
        self.folders.as_ref()?.target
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
        self.begin_sidebar_drag(Row::Thread(id), event, sweep, cx);
    }

    pub(in crate::ui) fn press_host_thread(
        &mut self,
        host: EntityId,
        id: Id,
        event: &MouseDownEvent,
        cx: &App,
    ) {
        self.begin_sidebar_drag(Row::Host(host, id), event, false, cx);
    }

    fn drag_source<'a>(&'a self, row: Row, cx: &'a App) -> Option<(&'a Workspace, &'a Thread)> {
        let (host, id) = row.thread_key()?;
        let owner = if let Some(host) = host {
            self.other_hosts(cx)
                .into_iter()
                .find(|(h, _)| *h == host)?
                .1
        } else {
            self
        };
        let thread =
            owner.state.threads.iter().find(|t| {
                t.id == id && !t.unsent && !t.side_chat && t.section != Section::Archived
            })?;
        Some((owner, thread))
    }

    pub(super) fn press_group(
        &mut self,
        section: Section,
        id: Id,
        event: &MouseDownEvent,
        cx: &App,
    ) {
        self.begin_sidebar_drag(Row::Group(section, id), event, false, cx);
    }

    pub(super) fn press_folder(&mut self, folder: Folder, event: &MouseDownEvent, cx: &App) {
        if self.project_order() == "Manual" {
            self.begin_sidebar_drag(Row::Folder(folder), event, false, cx);
        }
    }

    fn begin_sidebar_drag(&mut self, source: Row, event: &MouseDownEvent, sweep: bool, cx: &App) {
        self.thread_drag = None;
        self.thread_selection.pointer_focus = None;
        self.thread_selection.keyboard_row = None;
        if self.renaming.is_some() || self.menu.is_some() || event.modifiers.modified() {
            return;
        }
        let (id, from) = match source {
            Row::Thread(id) | Row::Host(_, id) => {
                let Some((_, t)) = self.drag_source(source, cx) else {
                    return;
                };
                (id, t.section)
            }
            Row::Group(section @ (Section::Active | Section::Pinned), id) => (id, section),
            Row::Folder(key) => (key.id(), Section::Active),
            _ => return,
        };
        let context_only = self.thread_search.active(cx);
        let scroll = if context_only {
            &self.thread_search.scroll
        } else {
            &self.area_focus.row_scroll
        };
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
        } else if let Some((_, b)) = positions.iter().find(|(row, _)| *row == source) {
            *b
        } else {
            return;
        };
        self.thread_drag = Some(ThreadDrag {
            source,
            id,
            from,
            start: event.position,
            point: event.position,
            initial,
            context_only,
            references: Vec::new(),
            groups: None,
            folders: None,
            sections: HashMap::new(),
            sweep: sweep.then(|| vec![id]),
            last_y: event.position.y,
            over_pins: from == Section::Pinned,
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

    // Capturing ranks and visibility can require sorting every connected shelf.
    // A plain click never needs that data.
    fn prepare_drag(&self, d: &mut ThreadDrag, cx: &App) -> bool {
        if let Some(key) = d.source.thread_key() {
            let Some((owner, thread)) = self
                .drag_source(d.source, cx)
                .filter(|(_, t)| t.section == d.from)
            else {
                return false;
            };
            let working = |t: &Thread| {
                t.section == Section::Active
                    && !(owner.groups_enabled() && t.can_group() && t.group.is_some())
                    && (t.has_live_provider() || owner.setting_up.contains_key(&t.id))
                    && !owner.questions.contains_key(&t.id)
                    && !self.state.options.hide_working
                    && !self.state.options.group_by_project
            };
            let source_working = working(thread);
            d.context_only |= d.sweep.is_none() && source_working
                || key.0.is_some() && !self.state.options.group_by_project;
            d.references = self.thread_selection.context_threads(key);
            if d.context_only {
                return true;
            }
            d.sections = self
                .state
                .threads
                .iter()
                .filter(|t| !t.unsent && working(t) == source_working)
                .map(|t| (t.id, t.section))
                .collect();
            if d.sweep.is_some() {
                return true;
            }
            if self.state.options.group_by_project {
                d.folders = FolderDrag::capture(self, d.source, cx);
                return d.folders.is_some();
            }
            if thread.can_group() && self.groups_enabled() {
                d.groups = GroupDrag::capture(self, d.source, cx);
            }
        } else if matches!(d.source, Row::Folder(_)) {
            d.folders = FolderDrag::capture(self, d.source, cx);
            return d.folders.is_some();
        } else {
            let Some(groups) = GroupDrag::capture(self, d.source, cx) else {
                return false;
            };
            d.references = groups.references();
            d.groups = Some(groups);
        }
        true
    }

    pub(in crate::ui) fn move_thread_drag(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(d) = self.thread_drag.as_ref() else {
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
        if !d.dragging {
            let mut drag = self.thread_drag.take().unwrap();
            if !self.prepare_drag(&mut drag, cx) {
                return false;
            }
            drag.dragging = true;
            self.thread_drag = Some(drag);
        }
        let d = self.thread_drag.as_mut().unwrap();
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
        let focus = !d.context_only && d.sweep.is_none() && matches!(d.source, Row::Thread(_));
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
        } else if !d.context_only && d.sweep.is_none() && matches!(d.source, Row::Thread(_)) {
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
            || !d.heading()
                && self
                    .drag_source(d.source, cx)
                    .is_none_or(|(_, t)| t.section != d.from)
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
                && !d.references.is_empty()
            {
                self.drop_context_threads(d.references, event.position, window, cx);
            }
            return;
        }
        if let Some(folder) = d.folders {
            folder.finish(self, d.source, window, cx);
            return;
        }
        if !d.heading() && !self.visible_sidebar_threads().iter().any(|t| t.id == d.id) {
            return;
        }
        let Some(section) = d.target else {
            return;
        };
        let id = d.id;
        if let Some(groups) = d.groups
            && section != Section::Settled
        {
            let Some(placements) = groups.placements() else {
                self.toast =
                    Some("That position is unavailable. Drag the thread to another spot.".into());
                return;
            };
            if placements.is_empty() {
                return;
            }
            if !groups.heading()
                && d.from == Section::Pinned
                && section == Section::Active
                && self.pref_on("confirm-unpin", false)
            {
                let req = Request::PlaceThreads(placements.into_iter().map(|(_, p)| p).collect());
                self.confirm_unpin_drop(id, req, window, cx);
            } else {
                self.drop_group_rows(placements, cx);
            }
            return;
        }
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
            self.confirm_unpin_drop(
                id,
                Request::Edit(
                    id,
                    Edit::Place {
                        from: d.from,
                        section,
                        before: d.before,
                    },
                ),
                window,
                cx,
            );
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

    fn confirm_unpin_drop(
        &mut self,
        id: Id,
        request: Request,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let menu = Menu::ConfirmOrganize(id, Section::Active);
        self.act(Act::Menu(menu), window, cx);
        if self.menu == Some(menu) {
            self.thread_selection.pending_drop = Some((id, Box::new(request)));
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
        let thread = self.drag_source(d.source, cx).map(|(_, thread)| thread);
        let title = if let Some(folder) = &d.folders {
            folder.title.clone()
        } else if d.heading() {
            d.groups.as_ref()?.group()?.name.clone()
        } else {
            thread?.title.clone()
        };
        if d.context || d.folders.is_some() {
            let count = d.references.len();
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
                    .child(
                        icon(if matches!(d.source, Row::Folder(_)) {
                            "folder"
                        } else {
                            "messages-square"
                        })
                        .size(px(16.))
                        .text_color(self.dim()),
                    )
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
        if let Some(groups) = &d.groups {
            let marker = groups.marker();
            let group = marker.and_then(|(_, g)| g);
            let accent = self.scheme_color("accent", rgb(0x346bf1));
            let mut overlay = div().absolute().inset_0();
            if let Some((line, _)) = marker {
                let y = line - d.start_offset + self.area_focus.row_scroll.offset().y;
                if y >= d.list.top() && y <= d.list.bottom() {
                    overlay = overlay.child(
                        div()
                            .absolute()
                            .left(d.list.left() + px(if group.is_some() { 28. } else { 8. }))
                            .top(y - px(1.))
                            .w(d.list.size.width - px(if group.is_some() { 36. } else { 16. }))
                            .h(px(2.))
                            .bg(accent),
                    );
                }
            }
            let label = group
                .map(|g| g.name.clone())
                .or_else(|| d.verb().map(|(_, s)| s.to_owned()));
            let top = (d.point.y + px(10.))
                .clamp(d.list.top(), (d.list.bottom() - px(56.)).max(d.list.top()));
            return Some(
                overlay.child(
                    col()
                        .absolute()
                        .left(d.list.left() + px(12.))
                        .top(top)
                        .w(d.list.size.width - px(24.))
                        .px(px(10.))
                        .py(px(7.))
                        .gap(px(2.))
                        .bg(self.surface())
                        .rounded(px(8.))
                        .border_1()
                        .border_color(if d.target.is_some() {
                            accent
                        } else {
                            self.edge()
                        })
                        .shadow_lg()
                        .child(
                            row()
                                .gap(px(6.))
                                .when(d.heading(), |r| {
                                    r.child(self.group_icon(
                                        groups.group().and_then(|g| g.icon.as_ref()),
                                        16.,
                                    ))
                                })
                                .child(div().truncate().child(title)),
                        )
                        .when_some(label, |r, text| {
                            r.child(
                                div()
                                    .truncate()
                                    .text_size(px(12.))
                                    .text_color(accent)
                                    .child(text),
                            )
                        }),
                ),
            );
        }
        let thread = thread?;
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
