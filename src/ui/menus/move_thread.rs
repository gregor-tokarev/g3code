use super::*;
use projects::search_text;
use unicode_segmentation::UnicodeSegmentation;

#[derive(Default, Copy, Clone, PartialEq)]
enum Focus {
    #[default]
    Search,
    List,
    Destination,
    Cancel,
    Submit,
    Close,
}

#[derive(Default)]
pub(in crate::ui) struct MoveThread {
    leave_missing: Option<PathBuf>,
    pub(in crate::ui) host: Option<EntityId>,
    // No selection is different from deliberately moving to No project.
    target: Option<Id>,
    focus: Focus,
    keyboard: bool,
    pub(in crate::ui) pending: Option<u64>,
    error: Option<String>,
}

impl Workspace {
    pub(in crate::ui) const MOVE_SUCCESS: &'static str = "Thread workspace updated";

    pub(in crate::ui) fn leave_missing_workspace(
        &mut self,
        id: Id,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(t) = self.current().filter(|t| t.id == id && self.status.missing) else {
            return;
        };
        let previous = t.cwd.clone();
        self.show_menu(Menu::Move(id), window, cx);
        self.move_thread.leave_missing = Some(previous);
        self.move_thread.target = Some(Id::nil());
        self.move_thread.focus = Focus::Cancel;
        self.move_thread.keyboard = true;
        self.focus.focus(window, cx);
        cx.notify();
    }

    pub(in crate::ui) fn move_into_folder(
        &mut self,
        (host, id): sidebar::selection::ThreadKey,
        target: Id,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = host.and_then(|h| self.other_host(h, cx));
        if host.is_some() && view.is_none() {
            return;
        }
        let owner = view.as_ref().map_or(&*self, |v| v.read(cx));
        if !owner.state.threads.iter().any(|t| {
            t.id == id
                && !t.running
                && !t.unsent
                && t.project
                    .map(|id| owner.project_group_id(id))
                    .unwrap_or_default()
                    != target
        }) {
            return;
        }
        self.act(Act::Menu(Menu::Move(id)).on_host(host), window, cx);
        if self.menu == Some(Menu::Move(id)) && self.move_targets(id, cx).contains(&target) {
            self.move_thread.target = Some(target);
            self.move_thread.focus = Focus::Submit;
            self.focus.focus(window, cx);
            cx.notify();
        }
    }

    fn move_targets(&self, id: Id, cx: &App) -> Vec<Id> {
        let view = self
            .move_thread
            .host
            .and_then(|host| self.other_host(host, cx));
        if self.move_thread.host.is_some() && view.is_none() {
            return vec![];
        }
        let owner = view.as_ref().map_or(self, |v| v.read(cx));
        let Some(t) = owner
            .state
            .threads
            .iter()
            .find(|t| t.id == id && !t.running && !t.unsent && t.section != Section::Archived)
        else {
            return vec![];
        };
        if self.move_thread.leave_missing.is_some() {
            return vec![Id::nil()];
        }
        let q = search_text(self.query.read(cx).value().trim());
        let mut targets: Vec<_> = owner
            .state
            .projects
            .iter()
            .filter(|p| {
                !owner.project_archived(p.id)
                    && (Some(p.id) != t.project || p.path != t.cwd)
                    && (q.is_empty()
                        || search_text(&p.name).contains(&q)
                        || search_text(&p.path.to_string_lossy()).contains(&q))
            })
            .map(|p| p.id)
            .collect();
        if q.is_empty() && t.project.is_some() && owner.state.scratch_workspace_root.is_some() {
            targets.push(Id::nil());
        }
        targets
    }

    pub(in crate::ui) fn submit_thread_move(
        &mut self,
        id: Id,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.move_thread.pending.is_some() {
            return;
        }
        let Some(target) = self
            .move_thread
            .target
            .filter(|t| self.move_targets(id, cx).contains(t))
        else {
            return;
        };
        let edit = match self.move_thread.leave_missing.clone() {
            Some(path) => Edit::LeaveMissing(path),
            None => Edit::Move((!target.is_nil()).then_some(target)),
        };
        if let Some(host) = self.move_thread.host {
            let Some(view) = self.other_host(host, cx) else {
                return;
            };
            if view
                .read(cx)
                .docs
                .get(&id)
                .is_some_and(|d| d.dirty(cx) || d.reviewing(cx))
            {
                self.move_thread.error =
                    Some("Save or discard the open file on that machine first.".into());
                cx.notify();
                return;
            }
            let origin = cx.weak_entity();
            self.move_thread.error = None;
            match view.update(cx, |owner, _| {
                owner
                    .client
                    .send(Request::Edit(id, edit))
                    .inspect(|serial| {
                        owner.routed_moves.insert(*serial, origin);
                    })
            }) {
                Ok(serial) => self.move_thread.pending = Some(serial),
                Err(error) => self.move_thread.error = Some(error.to_string()),
            }
            cx.notify();
            return;
        }
        if !self.guard_document(id, window, cx) {
            self.menu = None;
            self.back_menu.clear();
            return;
        }
        self.move_thread.error = None;
        match self.client.send(Request::Edit(id, edit)) {
            Ok(serial) => self.move_thread.pending = Some(serial),
            Err(error) => self.move_thread.error = Some(error.to_string()),
        }
        cx.notify();
    }

    pub(in crate::ui) fn move_thread_reply(
        &mut self,
        serial: Option<u64>,
        event: &api::Event,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let host = self.host_id;
        if matches!(event, api::Event::Disconnected(_)) {
            for (serial, origin) in std::mem::take(&mut self.routed_moves) {
                let _ = origin.update(cx, |win, cx| {
                    if win.move_thread.host == Some(host) && win.move_thread.pending == Some(serial)
                    {
                        win.move_thread.pending = None;
                        win.move_thread.error = Some(
                            "This machine disconnected. Check the thread before trying again."
                                .into(),
                        );
                        cx.notify();
                    }
                });
            }
        } else if let Some(serial) = serial
            && let Some(origin) = self.routed_moves.remove(&serial)
        {
            let event = event.clone();
            window.defer(cx, move |window, cx| {
                let _ = origin.update(cx, |win, cx| {
                    if win.move_thread.host == Some(host) && win.move_thread.pending == Some(serial)
                    {
                        win.finish_thread_move(&event, window, cx);
                    }
                });
            });
            return true;
        }
        if self.move_thread.host.is_some() {
            return false;
        }
        let Some(waiting) = self.move_thread.pending else {
            return false;
        };
        if matches!(event, api::Event::Disconnected(_)) {
            self.move_thread.pending = None;
            return false;
        }
        if serial != Some(waiting) {
            return false;
        }
        self.finish_thread_move(event, window, cx)
    }
    fn finish_thread_move(
        &mut self,
        event: &api::Event,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.move_thread.pending = None;
        if !matches!(self.menu, Some(Menu::Move(_))) {
            return false;
        }
        match event {
            api::Event::Ok => {
                if self.move_thread.keyboard {
                    self.close_thread_move(window, cx);
                } else {
                    self.act(Act::Dismiss, window, cx);
                }
                self.temporary_notice(Self::MOVE_SUCCESS.into(), cx);
            }
            api::Event::Error(message) => self.move_thread.error = Some(message.clone()),
            _ => return false,
        }
        cx.notify();
        true
    }

    fn move_focus(&self, window: &Window, cx: &App) -> Focus {
        if self.query.read(cx).focus_handle(cx).is_focused(window) {
            Focus::Search
        } else {
            self.move_thread.focus
        }
    }

    fn close_thread_move(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let origin = self.back_menu.last().map(|&(menu, _)| menu);
        self.act(Act::Dismiss, window, cx);
        if let Some(Menu::Title(id)) = origin
            && self.selected == Some(id)
        {
            self.area_focus.navigation["title"].focus(window, cx);
        } else if let Some(Menu::Thread(id)) = origin
            && self.sidebar
            && window.viewport_size().width >= px(768.)
            && self.visible_sidebar_threads().iter().any(|t| t.id == id)
        {
            let handle = cx.focus_handle();
            handle.focus(window, cx);
            self.area_focus.settings_row = Some((id, handle));
        }
    }

    // Focus follows the radio, not the surrounding full-width label. Scroll
    // it to the center only if it would fall into one of the edge fades.
    fn reveal_move_target(&self, index: usize) {
        let scroll = &self.menu_scroll;
        let Some(row) = scroll.bounds_for_item(index + 1) else {
            return;
        };
        let view = scroll.bounds();
        let center = row.top() + row.size.height / 2.;
        let shown = center + scroll.offset().y;
        let pad = px(24.).min(view.size.height / 2.);
        if shown < view.top() + pad || shown > view.bottom() - pad {
            let y = (view.top() + view.size.height / 2. - center).round();
            scroll.set_offset(point(px(0.), y.clamp(-scroll.max_offset().y, px(0.))));
        }
    }

    pub(in crate::ui) fn move_thread_key(
        &mut self,
        id: Id,
        k: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.move_thread.pending.is_some() {
            return true;
        }
        if k.modifiers.modified()
            && self.has_palette_back()
            && self.bound_command(&shortcuts::chord(k), window, cx) == Some("palette.open")
        {
            self.act(Act::Dismiss, window, cx);
            return true;
        }
        let key = k.key.as_str();
        let focus = self.move_focus(window, cx);
        if focus == Focus::List
            && Self::dialog_scroll_key(&self.menu_scroll, key, k.modifiers.shift)
        {
            return true;
        }
        let targets = self.move_targets(id, cx);
        let selected = targets
            .iter()
            .position(|t| Some(*t) == self.move_thread.target);
        match key {
            "escape" => {
                if matches!(
                    self.back_menu.last(),
                    Some((Menu::Palette | Menu::PaletteThread(..), _))
                ) {
                    self.pop_palette(Menu::Move(id), true, window, cx);
                } else {
                    self.close_thread_move(window, cx);
                }
            }
            "tab" => {
                let mut stops = Vec::new();
                if self.move_thread.leave_missing.is_none() {
                    stops.push(Focus::Search);
                    if self.menu_scroll.max_offset().y > px(1.) || focus == Focus::List {
                        stops.push(Focus::List);
                    }
                    if !targets.is_empty() {
                        stops.push(Focus::Destination);
                    }
                }
                stops.push(Focus::Cancel);
                if selected.is_some() {
                    stops.push(Focus::Submit);
                }
                stops.push(Focus::Close);
                let index = stops.iter().position(|s| *s == focus).unwrap_or(0);
                self.move_thread.focus = stops[(index
                    + if k.modifiers.shift {
                        stops.len() - 1
                    } else {
                        1
                    })
                    % stops.len()];
                self.move_thread.keyboard = true;
                if self.move_thread.focus == Focus::Search {
                    self.query.update(cx, |q, cx| q.focus(window, cx));
                } else {
                    self.focus.focus(window, cx);
                    if self.move_thread.focus == Focus::Destination {
                        self.reveal_move_target(selected.unwrap_or(0));
                    }
                }
            }
            "up" | "down" | "left" | "right" | "space"
                if focus == Focus::Destination && !targets.is_empty() =>
            {
                let index = selected.unwrap_or(0);
                let n = targets.len();
                let next = match key {
                    "up" | "left" => (index + n - 1) % n,
                    "down" | "right" => (index + 1) % n,
                    _ => index,
                };
                self.move_thread.keyboard = true;
                self.move_thread.target = Some(targets[next]);
                self.reveal_move_target(next);
            }
            "enter" | "space" if matches!(focus, Focus::Cancel | Focus::Close) => {
                self.close_thread_move(window, cx)
            }
            "enter" | "space" if focus == Focus::Submit => self.submit_thread_move(id, window, cx),
            "enter" if focus == Focus::Destination => self.submit_thread_move(id, window, cx),
            _ => return false,
        }
        true
    }

    pub(super) fn move_thread_dialog(
        &self,
        id: Id,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let viewport = window.viewport_size();
        let narrow = viewport.width < px(640.);
        let width = if narrow {
            unscale_px(viewport.width)
        } else {
            512.
        };
        let state = &self.move_thread;
        let leaving = state.leave_missing.is_some();
        let busy = state.pending.is_some();
        let targets = self.move_targets(id, cx);
        let selected = state.target.filter(|t| targets.contains(t));
        let disabled = busy || selected.is_none();
        let accent = self.scheme_color("accent", rgb(0x3265f5));
        let focus = self.move_focus(window, cx);
        let active = !self.sheet_over_query(window, cx);
        let highlighted = |f| active && state.keyboard && focus == f;
        let search_focused = active && focus == Focus::Search;
        let view = state.host.and_then(|host| self.other_host(host, cx));
        let owner = if state.host.is_some() {
            view.as_ref().map(|v| v.read(cx))
        } else {
            Some(self)
        };
        let source = owner.and_then(|owner| {
            owner
                .state
                .threads
                .iter()
                .find(|t| t.id == id)
                .map(|t| &t.cwd)
        });
        let path_label = |path: &PathBuf, available: f32| {
            // The desktop uses break-all. Once we break the monospace path at
            // the column edge, don't let the text engine wrap it again at '/'.
            let mut text = String::new();
            let cols = (available / 7.2).floor().max(1.) as usize;
            for (i, ch) in path.to_string_lossy().graphemes(true).enumerate() {
                if i > 0 && i % cols == 0 {
                    text.push('\n');
                }
                text.push_str(ch);
            }
            div()
                .whitespace_nowrap()
                .text_size(px(12.))
                .line_height(px(16.))
                .font_family(if cfg!(target_os = "macos") {
                    "Menlo"
                } else {
                    "DejaVu Sans Mono"
                })
                .text_color(self.dim())
                .child(text)
        };
        let search = row()
            .relative()
            .w_full()
            .h(px(if narrow { 36. } else { 32. }))
            .gap(px(6.))
            .px(px(10.))
            .rounded(px(8.))
            .border_1()
            .border_color(if search_focused { accent } else { self.over() })
            .bg(if self.state.options.light {
                self.surface()
            } else {
                rgb(0x090909)
            })
            .when(search_focused, |s| {
                s.child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(px(7.))
                        .border(px(3.))
                        .border_color(accent.opacity(0.24)),
                )
            })
            .child(icon("search").text_color(self.dim()))
            .child(
                div().flex_1().min_w_0().ml(px(-10.)).child(
                    Input::new(&self.query)
                        .appearance(false)
                        .bordered(false)
                        .disabled(busy)
                        .when(narrow, |i| i.text_size(px(16.)))
                        .w_full(),
                ),
            );
        let header = col()
            .flex_none()
            .px(px(24.))
            .pt(px(24.))
            .pb(px(if narrow { 16. } else { 12. }))
            .gap(px(8.))
            .child(
                title(if leaving {
                    "Continue without project"
                } else {
                    "Move thread to project"
                })
                .text_size(px(20.))
                .line_height(px(28.)),
            )
            .child(div().text_color(self.dim()).child(if leaving {
                "This thread will continue in an empty folder. Its conversation stays here."
            } else {
                "The conversation stays with the thread. Files stay in their current folder."
            }))
            .when(!leaving, |h| h.child(search));
        let mut body = col()
            .id("move-destinations")
            .min_h_0()
            .px(px(24.))
            .pt(px(4.))
            .pb(px(24.))
            .gap(px(12.))
            .overflow_y_scroll()
            .track_scroll(&self.menu_scroll)
            .when_some(source.filter(|_| !leaving), |s, path| {
                s.child(
                    col()
                        .gap(px(4.))
                        .flex_none()
                        .mb(px(4.))
                        .child(div().font_weight(weight()).child("Current folder"))
                        .child(path_label(path, width - 50.)),
                )
            });
        if targets.is_empty() {
            body = body.child(div().text_color(self.dim()).child(if owner.is_none() {
                "This machine is no longer connected."
            } else {
                "No matching projects."
            }));
        }
        for (index, target) in targets.into_iter().filter(|_| !leaving).enumerate() {
            let project = owner.and_then(|o| o.state.projects.iter().find(|p| p.id == target));
            let checked = Some(target) == selected;
            let focused =
                highlighted(Focus::Destination) && (checked || (selected.is_none() && index == 0));
            let radio = row()
                .justify_center()
                .flex_none()
                .size(px(16.))
                .rounded_full()
                .border_1()
                .border_color(if checked || focused {
                    accent
                } else {
                    self.dim()
                })
                .when(checked, |r| {
                    r.bg(accent)
                        .child(div().size(px(6.)).rounded_full().bg(rgb(0xffffff)))
                })
                .when(focused, |r| {
                    r.relative().border_2().child(
                        div()
                            .absolute()
                            .inset_0()
                            .rounded_full()
                            .border_1()
                            .border_color(self.bg()),
                    )
                });
            let label = col()
                .min_w_0()
                .flex_1()
                .child(
                    div()
                        .font_weight(weight())
                        .child(project.map_or_else(|| "No project".into(), |p| p.name.clone())),
                )
                .when_some(project, |r, p| r.child(path_label(&p.path, width - 104.)));
            body = body.child(
                row()
                    .id(("move-project", index))
                    .flex_none()
                    .gap(px(12.))
                    .p(px(12.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(self.edge())
                    .when(!busy, |r| {
                        r.cursor_pointer()
                            .on_click(cx.listener(move |this, _, w, cx| {
                                cx.stop_propagation();
                                this.move_thread.target = Some(target);
                                this.move_thread.focus = Focus::Destination;
                                this.move_thread.keyboard = false;
                                this.focus.focus(w, cx);
                                cx.notify();
                            }))
                    })
                    .child(radio)
                    .child(label),
            );
        }
        if let Some(message) = &state.error {
            body = body.child(
                div()
                    .mt(px(8.))
                    .text_color(rgb(0xf24e4e))
                    .child(message.clone()),
            );
        }
        let cancel = self
            .border_button("cancel-move", Act::Dismiss, cx)
            .rounded(px(8.))
            .h(px(if narrow { 36. } else { 32. }))
            .when(narrow, |r| r.w_full().text_size(px(16.)))
            .when(!narrow, |r| r.w(px(70.)))
            .when(highlighted(Focus::Cancel), |r| {
                r.relative().child(
                    div()
                        .absolute()
                        .inset(px(1.))
                        .rounded(px(6.))
                        .border_2()
                        .border_color(accent),
                )
            })
            .when(busy, |r| r.opacity(0.6).cursor_default())
            .child("Cancel");
        let submit = self
            .button_base("confirm-move", Act::Submit, cx)
            .bg(accent)
            .text_color(rgb(0xffffff))
            .rounded(px(8.))
            .h(px(if narrow { 36. } else { 32. }))
            .when(narrow, |r| r.w_full().text_size(px(16.)))
            .when(!narrow, |r| r.w(px(108.)))
            .when(highlighted(Focus::Submit), |r| {
                r.relative().child(
                    div()
                        .absolute()
                        .inset(px(1.))
                        .rounded(px(7.))
                        .border_1()
                        .border_color(self.bg()),
                )
            })
            .when(disabled, |r| {
                r.opacity(0.6).cursor_default().hover(move |s| s.bg(accent))
            })
            .when(!disabled, |r| r.hover(|s| s.bg(rgb(0x4779ff))))
            .child(if busy {
                "Saving…"
            } else if leaving {
                "Continue"
            } else {
                "Move thread"
            });
        let footer = row()
            .flex_none()
            .px(px(24.))
            .gap(px(8.))
            .h(px(if narrow { 113. } else { 65. }))
            .border_t_1()
            .border_color(self.edge())
            .bg(if self.state.options.light {
                self.surface()
            } else {
                rgb(0x070707)
            });
        let footer = if narrow {
            footer
                .flex_col()
                .justify_center()
                .child(submit)
                .child(cancel)
        } else {
            footer.child(spacer()).child(cancel).child(submit)
        };
        col()
            .id("move-thread")
            .relative()
            .w(px(width))
            .max_h((viewport.height * 0.8).min(px(576.)))
            .when(narrow, |r| r.mt_auto().rounded_t(px(16.)).border_t_1())
            .when(!narrow, |r| r.rounded(px(16.)).border_1())
            .border_color(self.edge())
            .bg(self.bg())
            .overflow_hidden()
            .text_size(px(14.))
            .line_height(px(20.))
            .text_color(self.fg())
            .shadow_xl()
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(header)
            .when(!leaving || state.error.is_some(), |s| {
                s.child(self.dialog_panel(
                    body,
                    &self.menu_scroll,
                    highlighted(Focus::List),
                    narrow,
                ))
            })
            .child(footer)
            .when(!busy, |r| {
                r.child(
                    self.tool("x", Act::Dismiss, cx)
                        .absolute()
                        .top(px(if narrow { 14. } else { 10. }))
                        .right(px(if narrow { 12. } else { 10. }))
                        .aria_label("Close")
                        .when(highlighted(Focus::Close), |r| {
                            r.border_1().border_color(accent)
                        }),
                )
            })
    }
}
