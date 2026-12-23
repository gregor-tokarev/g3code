use super::*;
use std::time::{Duration, Instant};

// One delay for the entire list. A press, a wheel event, or leaving the row
// drops the pending task, and moving between recently open cards is instant.
#[derive(Default)]
pub(in crate::ui) struct ThreadHint {
    pub(super) current: Option<Row>,
    delay: Option<Task<()>>,
    last_closed: Option<Instant>,
    pressed: bool,
    returned: bool,
}

impl ThreadHint {
    pub(in crate::ui) fn visible(&self) -> bool {
        self.current.is_some() && self.delay.is_none() && !self.pressed
    }

    pub(in crate::ui) fn fingerprint(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.current.hash(&mut h);
        self.visible().hash(&mut h);
        self.returned.hash(&mut h);
        h.finish()
    }

    pub(in crate::ui) fn clear(&mut self) -> bool {
        let visible = self.visible();
        self.current = None;
        self.pressed = false;
        self.returned = false;
        self.delay = None;
        if visible {
            self.last_closed = Some(Instant::now());
        }
        visible
    }
}

impl Workspace {
    // GPUI suppresses pointer hover after a key press. Dismissing a native
    // menu over its original row must restore that row's controls and delay.
    pub(in crate::ui) fn restore_thread_hover(
        &mut self,
        origin: Option<Id>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if !window.last_input_was_keyboard() || self.menu_anchor != window.mouse_position() {
            if self.thread_hint.returned {
                self.thread_hint.clear();
            }
            return;
        }
        if let Some(id) = origin
            && (self.thread_selection.pointer_focus == Some(id)
                || self.thread_selection.keyboard_row == Some(id))
            && self.menu.is_none()
            && self.settings.is_none()
            && self.renaming.is_none()
        {
            self.start_thread_hint(Row::Thread(id), cx);
            self.thread_hint.returned = true;
        }
    }

    fn start_thread_hint(&mut self, key: Row, cx: &mut Context<Self>) {
        let hint = &mut self.thread_hint;
        hint.clear();
        hint.current = Some(key);
        cx.notify();
        if hint
            .last_closed
            .is_none_or(|at| at.elapsed() >= Duration::from_millis(400))
        {
            hint.delay = Some(cx.spawn(async move |weak, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(600))
                    .await;
                let _ = weak.update(cx, |this, cx| {
                    if this.thread_hint.current == Some(key) {
                        this.thread_hint.delay = None;
                        cx.notify();
                    }
                });
            }));
        }
    }

    pub(in crate::ui) fn with_thread_hint(
        &self,
        row: Stateful<Div>,
        owner: &Workspace,
        thread: &Thread,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let id = thread.id;
        let host = (owner.host_id != self.host_id).then_some(owner.host_id);
        let key = host.map_or(Row::Thread(id), |host| Row::Host(host, id));
        let keep_search = self.thread_search.active(cx)
            && self
                .thread_search
                .input
                .read(cx)
                .focus_handle(cx)
                .is_focused(window);
        let focused = self.dragging_thread().is_none()
            && if host.is_some() {
                window.last_input_was_keyboard() && self.area_focus.rows.has_row_focus(key, window)
            } else {
                self.thread_focus_visible(id, window)
            };
        let show = if self.thread_hint.visible() {
            self.thread_hint.current == Some(key)
        } else {
            ((focused && (host.is_some() || self.thread_selection.pointer_row != Some(id)))
                || self.area_focus.rows.has_control_focus(key, window))
                && !self
                    .custom_snooze
                    .origin
                    .as_ref()
                    .is_some_and(|o| o.thread == id && o.left_control)
        };
        let visible =
            show && !self.hint.as_ref().is_some_and(|h| {
                h.trigger.starts_with("running-terminal-")
                    || h.trigger.starts_with("thread-control-")
            }) && (self.rename_host != host || self.renaming != Some((id, false)))
                && (self.menu.is_none()
                    || (focused
                        && self.menu == Some(Menu::Thread(id))
                        && self.desktop_menu.focused_hint == Some(id)))
                && self.settings.is_none()
                && self.dragging_thread().is_none();
        row.relative()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &MouseDownEvent, w, cx| {
                    // The result is a drag source. Keep the text field focused
                    // until the user actually opens it or drops a reference.
                    if keep_search {
                        w.prevent_default();
                        this.thread_search.input.update(cx, |i, cx| i.focus(w, cx));
                    }
                    if this.thread_hint.current == Some(key) {
                        this.thread_hint.pressed = true;
                        this.thread_hint.delay = None;
                        cx.notify();
                    }
                    if let Some(host) = host {
                        this.press_host_thread(host, id, e, cx);
                    } else {
                        this.press_thread(id, e, false, cx);
                    }
                }),
            )
            .when(focused && host.is_none(), |r| {
                r.child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(px(6.))
                        .border_2()
                        .border_color(self.scheme_color("accent", rgb(0x346bf1))),
                )
            })
            .on_hover(cx.listener(move |this, hover: &bool, _, cx| {
                if this.dragging_thread().is_some() {
                    return;
                }
                let hint = &mut this.thread_hint;
                if !*hover {
                    if hint.current == Some(key) {
                        hint.clear();
                        cx.notify();
                    }
                    return;
                }
                if this.settings.is_some() || this.menu.is_some() || this.renaming.is_some() {
                    return;
                }
                this.start_thread_hint(key, cx);
            }))
            .when(visible, |item| {
                // The lower shelves sit just above the footer. Align the end of
                // the card to the row there, instead of covering the footer.
                let top = self
                    .area_focus
                    .rows
                    .row_top(key, &self.area_focus.row_scroll)
                    .unwrap_or(window.mouse_position().y);
                let above = if self.sidebar_drawer {
                    top + px(170.) > window.viewport_size().height
                } else {
                    top + px(120.) > window.viewport_size().height
                };
                item.child(
                    deferred(
                        div()
                            .absolute()
                            .map(|d| match (self.sidebar_drawer, above) {
                                // A drawer row fills the viewport. Open the card
                                // against its vertical edge to keep the row visible.
                                (true, false) => d.left_0().top(relative(1.)).mt(px(4.)),
                                (true, true) => d.left_0().bottom(relative(1.)).mb(px(4.)),
                                (false, false) => d.right(px(-4.)).top_0(),
                                (false, true) => d.right(px(-4.)).bottom_0(),
                            })
                            .child(
                                anchored()
                                    .anchor(if above {
                                        Anchor::BottomLeft
                                    } else {
                                        Anchor::TopLeft
                                    })
                                    .snap_to_window_with_margin(px(5.))
                                    .child(owner.thread_metadata(thread, true)),
                            ),
                    )
                    .priority(6),
                )
            })
    }

    pub(in crate::ui) fn thread_metadata(&self, t: &Thread, detailed: bool) -> Div {
        let line = |image: AnyElement, text: String| {
            row()
                .gap(px(8.))
                .min_w_0()
                .text_color(self.fg().opacity(0.75))
                .child(image)
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .child(self.screen_label(text.into())),
                )
        };
        let glyph = |name| {
            icon(name)
                .size(px(12.))
                .text_color(self.dim())
                .into_any_element()
        };
        let badge = if t.project.is_some() {
            self.project_badge_at(t.project, 12.).into_any_element()
        } else {
            glyph("message-square-dashed")
        };
        let mut body = col()
            .gap(px(6.))
            .pl(px(2.))
            .child(line(
                badge,
                t.project
                    .map_or_else(|| self.scratch_project_name(), |id| self.group_label(id))
                    .into(),
            ))
            .when(detailed, |s| {
                s.child(line(glyph(self.machine_glyph()), self.machine().to_owned()))
            });
        if detailed
            && t.has_checkout_selection()
            && let Some(branch) = self.checkout_branches.get(&t.cwd).filter(|b| !b.is_empty())
        {
            body = body.child(line(glyph("git-branch"), branch.clone()));
        }
        if detailed
            && self
                .state
                .projects
                .iter()
                .any(|p| Some(p.id) == t.project && p.path != t.cwd)
            && let Some(directory) = t.cwd.file_name()
        {
            body = body.child(line(
                glyph("folder-git-2"),
                directory.to_string_lossy().into_owned(),
            ));
        }
        let instance = &t.selection.provider;
        let driver = self.driver_for(instance);
        if !instance.is_empty() {
            let mut label = self.composer_model_label(&t.selection);
            if self
                .state
                .providers
                .iter()
                .filter(|p| p.driver_name() == driver)
                .count()
                > 1
            {
                label.push_str(" · ");
                label.push_str(instance);
            }
            body = body.child(line(
                provider_icon(driver)
                    .size(px(12.))
                    .opacity(0.6)
                    .into_any_element(),
                label,
            ));
        }
        if !detailed {
            return self.thread_card(t, body);
        }
        let earlier: Vec<_> = t
            .sessions
            .keys()
            .filter(|name| *name != instance)
            .cloned()
            .collect();
        if !earlier.is_empty() {
            body = body.child(line(
                glyph("arrow-right-left"),
                format!("Handed off from {}", earlier.join(", ")),
            ));
        }
        let count = self
            .consoles
            .iter()
            .filter(|c| c.thread == t.id && c.process.is_some())
            .count();
        if count > 0 {
            let noun = if count == 1 { "process" } else { "processes" };
            body = body.child(line(
                icon("terminal")
                    .size(px(12.))
                    .text_color(self.terminal_tint())
                    .into_any_element(),
                format!("{count} terminal {noun} running"),
            ));
        }
        let failure = if t.limit_resume.is_some() {
            Some(("Usage limit reached", rgb(0xf6a723)))
        } else if !t.has_live_provider()
            && t.last_error.unwrap_or_else(|| {
                self.messages
                    .last()
                    .is_some_and(|m| m.thread == t.id && matches!(m.role, api::Role::Error))
            })
        {
            Some(("Error occurred", rgb(0xfb414a)))
        } else {
            None
        };
        if let Some((reason, color)) = failure {
            body = body.child(
                row()
                    .gap(px(8.))
                    .text_color(color)
                    .child(icon("circle-alert").size(px(12.)).text_color(color))
                    .child(self.tr(reason)),
            );
        }
        self.thread_card(t, body)
            .when(!t.linked_pulls.is_empty(), |card| {
                card.child(
                    col()
                        .gap(px(6.))
                        .pl(px(2.))
                        .pt(px(8.))
                        .border_t_1()
                        .border_color(self.edge())
                        .children(t.linked_pulls.iter().map(|pr| {
                            let (name, color) = linked::indicator(pr);
                            line(
                                icon(name)
                                    .size(px(12.))
                                    .text_color(color)
                                    .into_any_element(),
                                format!("#{} {}", pr.number, pr.title),
                            )
                        })),
                )
            })
    }

    fn thread_card(&self, t: &Thread, body: Div) -> Div {
        let light = self.state.options.light;
        col()
            .max_w(px(320.))
            .p(px(12.))
            .gap(px(8.))
            .rounded(px(6.))
            .shadow(
                [(20., 12.5, -5.), (8., 5., -6.)]
                    .into_iter()
                    .map(|(y, blur, spread)| BoxShadow {
                        color: rgba(0x00000040).into(),
                        offset: point(px(0.), px(y)),
                        blur_radius: px(blur),
                        spread_radius: px(spread),
                        inset: false,
                    })
                    .collect::<Vec<_>>(),
            )
            .border_1()
            .border_color(if light { self.edge() } else { rgb(0x282828) })
            .bg(if light { self.surface() } else { rgb(0x101010) })
            .text_size(px(12.))
            .font_weight(FontWeight::NORMAL)
            .line_height(px(16.))
            .text_color(self.fg())
            .child(
                div()
                    .truncate()
                    .line_height(px(15.))
                    .font_weight(weight())
                    .child(self.screen_label(t.title.clone().into())),
            )
            .child(body)
    }
}
