use super::*;
use crate::client::ssh_hosts::{self, Suggestion};
use std::cell::Cell;

#[derive(Default)]
pub(super) struct Hosts {
    aliases: Vec<Suggestion>,
    pending: Option<Id>,
    open: bool,
    above: Cell<Option<bool>>,
    cursor: Option<usize>,
    pointer: bool,
    scroll: ScrollHandle,
}

impl Hosts {
    fn open(&mut self) {
        if !self.open {
            self.above.set(None);
        }
        self.open = true;
        self.cursor = None;
        self.pointer = false;
        self.scroll.set_offset(Point::default());
    }
}

impl ConnectionForm {
    pub(super) fn refresh_hosts(&mut self, cx: &mut Context<Workspace>) {
        let id = Id::new_v4();
        self.hosts.pending = Some(id);
        self.hosts.cursor = None;
        let task = cx.background_spawn(async { ssh_hosts::discover() });
        cx.spawn(async move |weak, cx| {
            let result = task.await;
            let _ = weak.update(cx, |this, cx| {
                let state = &mut this.preferences.environment;
                let Some(Form::Add(form)) = &mut state.dialog else {
                    return;
                };
                if form.hosts.pending != Some(id) {
                    return;
                }
                form.hosts.pending = None;
                form.hosts.cursor = None;
                if let Ok(mut aliases) = result {
                    if let Some(routes) = cx.try_global::<Routes>() {
                        aliases.retain(|s| {
                            !routes.saved.iter().any(|route| {
                            matches!(&route.endpoint, Endpoint::Ssh {host,..} if host == &s.alias)
                        })
                        });
                    }
                    form.hosts.aliases = aliases;
                } else if form.ssh && state.error.is_none() {
                    state.error = Some("Failed to discover SSH hosts.".into());
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn watch_host(&self, cx: &mut Context<Workspace>) {
        cx.subscribe(&self.host, |this, field, event: &InputEvent, cx| {
            let Some(Form::Add(form)) = &mut this.preferences.environment.dialog else {
                return;
            };
            if field != form.host {
                return;
            }
            form.hosts.cursor = None;
            match event {
                InputEvent::Change if form.hosts.open || !field.read(cx).value().is_empty() => {
                    form.hosts.open()
                }
                InputEvent::Blur => form.hosts.open = false,
                _ => {}
            }
            cx.notify();
        })
        .detach();
    }

    fn matches(&self, cx: &App) -> Vec<&Suggestion> {
        if !self.ssh || !self.hosts.open || self.pending.is_some() {
            return Vec::new();
        }
        let search = self.host.read(cx).value().trim().to_lowercase();
        let mut prefix = Vec::new();
        let mut other = Vec::new();
        for item in &self.hosts.aliases {
            let name = item.alias.to_lowercase();
            if name.starts_with(&search) {
                prefix.push(item);
            } else if name.contains(&search) || item.hostname.to_lowercase().contains(&search) {
                other.push(item);
            }
        }
        prefix.extend(other);
        prefix
    }

    fn choose(&mut self, entry: Suggestion, window: &mut Window, cx: &mut Context<Workspace>) {
        let port = entry.port.map(|p| p.to_string()).unwrap_or_default();
        self.host
            .update(cx, |s, cx| s.set_value(entry.alias, window, cx));
        self.username
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.port.update(cx, |s, cx| s.set_value(port, window, cx));
        self.hosts.open = false;
        cx.defer_in(window, |this, w, cx| {
            if let Some(Form::Add(f)) = &this.preferences.environment.dialog
                && f.ssh
            {
                this.focus.focus(w, cx);
                this.submit_environment(w, cx);
            }
        });
    }

    pub(super) fn host_key(
        &mut self,
        key: &str,
        primary: bool,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> bool {
        if !self.ssh || !self.host.read(cx).focus_handle(cx).is_focused(window) {
            return false;
        }
        if !primary && !self.hosts.open && matches!(key, "down" | "up") {
            self.hosts.open();
            return !self.hosts.aliases.is_empty();
        }
        if !self.hosts.open || self.hosts.aliases.is_empty() {
            return false;
        }
        if !primary && key == "escape" {
            self.hosts.open = false;
            self.hosts.cursor = None;
            return true;
        }
        let options = self.matches(cx);
        if options.is_empty() {
            return false;
        }
        let n = options.len();
        let i = self.hosts.cursor;
        if primary {
            return false;
        }
        // The input itself sits between the last and first suggestions.
        match key {
            "up" => self.hosts.cursor = i.unwrap_or(n).checked_sub(1),
            "down" => self.hosts.cursor = Some(i.map_or(0, |i| i + 1)).filter(|i| *i < n),
            "enter" if i.is_some() => {
                if let Some(choice) = i.and_then(|i| options.get(i)) {
                    self.choose((*choice).clone(), window, cx);
                }
                return true;
            }
            _ => return false,
        }
        self.hosts.pointer = false;
        if let Some(index) = self.hosts.cursor {
            let scroll = &self.hosts.scroll;
            if index == 0 {
                scroll.set_offset(Point::default());
            } else if index + 1 == n {
                scroll.scroll_to_bottom();
            } else if let Some(row) = scroll.bounds_for_item(index) {
                // The viewport fades its first and last 24 px. Keep the
                // highlighted alias inside the fully visible part.
                let view = scroll.bounds();
                let pad = px(24.).min(((view.size.height - row.size.height) / 2.).max(px(0.)));
                let offset = scroll
                    .offset()
                    .y
                    .min(view.bottom() - pad - row.bottom())
                    .max(view.top() + pad - row.top())
                    .clamp(-scroll.max_offset().y, px(0.));
                scroll.set_offset(point(px(0.), offset));
            } else {
                scroll.scroll_to_item(index);
            }
        }
        true
    }
}

impl Workspace {
    pub(in crate::ui) fn ssh_suggestion_shortcut(
        &mut self,
        k: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(Form::Add(form)) = &self.preferences.environment.dialog else {
            return false;
        };
        if !form.hosts.open || !form.host.read(cx).focus_handle(cx).is_focused(window) {
            return false;
        }
        let key = shortcuts::chord(k);
        let Some(n) = (1..=9).find(|&n| self.jump_binding(n) == key) else {
            return false;
        };
        if let Some(Form::Add(form)) = &mut self.preferences.environment.dialog
            && let Some(name) = form.matches(cx).get(n - 1)
        {
            form.choose((*name).clone(), window, cx);
            return true;
        }
        false
    }

    pub(super) fn host_picker(
        &self,
        form: &ConnectionForm,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let items = form.matches(cx);
        let field = self
            .environment_field(
                "SSH host or alias",
                &form.host,
                form.pending.is_some(),
                window,
                cx,
            )
            .relative()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if let Some(Form::Add(f)) = &mut this.preferences.environment.dialog {
                        f.hosts.open();
                        cx.notify();
                    }
                }),
            );
        if !form.hosts.open
            || form.pending.is_some()
            || (form.hosts.pending.is_none() && form.hosts.aliases.is_empty())
            || !form.host.read(cx).focus_handle(cx).is_focused(window)
        {
            return field;
        }
        let Some(fields) = form.scroll.bounds_for_item(1) else {
            return field;
        };
        let compact = window.viewport_size().width < px(640.);
        let input_height = px(if compact { 36. } else { 32. });
        let gap = px(if compact { 3. } else { 2. });
        let label_height = px(22.);
        let input_y = fields.top() + form.scroll.offset().y + label_height;
        let above = input_y - gap - px(3.);
        let below = window.viewport_size().height - input_y - input_height - gap - px(3.);
        let height = px(32. * items.len().max(1) as f32 + 10.).min(px(290.));
        // Keep the host field clear and avoid flipping the list while filtering.
        let flip = match form.hosts.above.get() {
            Some(true) if above >= px(42.) => true,
            Some(false) if below >= px(42.) => false,
            _ => above > below && height > below,
        };
        form.hosts.above.set(Some(flip));
        let (anchor, top, available) = if flip {
            (Anchor::BottomLeft, label_height - gap, above)
        } else {
            (Anchor::TopLeft, label_height + input_height + gap, below)
        };
        let highlight = self.environment_hover();
        // A stationary pointer still gets the subtle hover fill when the
        // keyboard moves selection to a different row.
        let scroll = &form.hosts.scroll;
        let pointer = window.mouse_position();
        let pointer_row = if window.last_input_was_keyboard() && scroll.bounds().contains(&pointer)
        {
            (0..items.len()).find(|&i| {
                scroll
                    .bounds_for_item(i)
                    .is_some_and(|bounds| bounds.contains(&(pointer - scroll.offset())))
            })
        } else {
            None
        };
        let background = if self.state.options.light {
            self.surface()
        } else {
            self.scheme_color("surface", rgb(0x111111))
        };
        let popup = div()
            .relative()
            .group("ssh-hosts")
            .w((fields.size.width - px(2.)).max(px(1.)))
            .rounded(px(8.))
            .overflow_hidden()
            .shadow(vec![
                BoxShadow {
                    color: rgba(0x0000000d).into(),
                    offset: point(px(0.), px(10.)),
                    blur_radius: px(7.5),
                    spread_radius: px(-3.),
                    inset: false,
                },
                BoxShadow {
                    color: rgba(0x0000000d).into(),
                    offset: point(px(0.), px(4.)),
                    blur_radius: px(3.),
                    spread_radius: px(-4.),
                    inset: false,
                },
            ])
            .border_1()
            .border_color(if self.state.options.light {
                self.edge()
            } else {
                self.edge_contrast(rgb(0x242424))
            })
            .bg(background)
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, w, cx| {
                w.prevent_default();
                cx.stop_propagation();
            });
        let list = col()
            .id("ssh-host-picker")
            .max_h((available - px(2.)).clamp(px(1.), px(288.)))
            .overflow_y_scroll()
            .track_scroll(scroll)
            .p(px(4.))
            .when(cfg!(target_os = "linux"), |s| s.line_height(px(40.)))
            .on_scroll(cx.listener(|_, _, _, cx| cx.notify()))
            // A wheel moves rows under a stationary pointer. Keep the
            // navigation target until the pointer exits the list itself.
            .hover_listener_mode(HoverListenerMode::InputModalityIndependent)
            .on_hover(cx.listener(|this, inside: &bool, _, cx| {
                if !*inside
                    && let Some(Form::Add(f)) = &mut this.preferences.environment.dialog
                    && f.hosts.pointer
                {
                    f.hosts.cursor = None;
                    f.hosts.pointer = false;
                    cx.notify();
                }
            }))
            .when(items.is_empty(), |s| {
                if form.hosts.pending.is_some() {
                    return s.child(
                        small()
                            .px(px(12.))
                            .py(px(8.))
                            .text_color(self.dim())
                            .child("Loading hosts…"),
                    );
                }
                s.child(
                    div()
                        .text_center()
                        .line_height(px(20.))
                        .when(compact, |s| s.text_size(px(16.)).line_height(px(24.)))
                        .px(px(8.))
                        .py(px(4.))
                        .text_color(self.dim())
                        .child(format!(
                            "No hosts match \"{}\".",
                            form.host.read(cx).value().trim()
                        )),
                )
            })
            .children(items.into_iter().enumerate().map(|(i, name)| {
                let choice = name.clone();
                let address = name.address();
                self.settings_control(format!("ssh-choice-{i}"), cx, move |this, w, cx| {
                    if let Some(Form::Add(f)) = &mut this.preferences.environment.dialog {
                        f.choose(choice.clone(), w, cx);
                    }
                })
                .cursor_default()
                .hover(move |s| s.bg(highlight))
                // Pointer motion replaces the keyboard highlight. Leaving
                // clears only a pointer highlight, so an arrow selection
                // survives when the pointer subsequently exits the list.
                .on_mouse_move(cx.listener(move |this, _, w, cx| {
                    if !w.last_input_was_keyboard()
                        && let Some(Form::Add(f)) = &mut this.preferences.environment.dialog
                        && f.hosts.open
                        && (f.hosts.cursor != Some(i) || !f.hosts.pointer)
                    {
                        f.hosts.cursor = Some(i);
                        f.hosts.pointer = true;
                        cx.notify();
                    }
                }))
                .justify_start()
                .px(px(8.))
                .gap(px(8.))
                .flex_none()
                .h(px(32.))
                .line_height(px(20.))
                .rounded(px(4.))
                .when(
                    form.hosts.cursor == Some(i) || pointer_row == Some(i),
                    |s| s.bg(highlight),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .font_weight(weight())
                        .child(name.alias.clone()),
                )
                .child(
                    small()
                        .font_weight(FontWeight::NORMAL)
                        .min_w_0()
                        .flex_1()
                        .truncate()
                        .text_color(self.dim())
                        .child(if address == name.alias {
                            String::new()
                        } else {
                            address
                        }),
                )
                .when(i < 9, |s| {
                    let binding = self.jump_binding(i + 1);
                    s.when(!binding.is_empty(), |s| {
                        s.child(
                            row()
                                .text_size(px(12.))
                                .text_color(self.dim())
                                .gap(px(1.))
                                .children(
                                    shortcuts::label(&binding)
                                        .replace("Cmd+", "⌘")
                                        .chars()
                                        .map(|ch| div().child(ch.to_string())),
                                ),
                        )
                    })
                })
            }));
        let popup = popup
            .child(list)
            .child(navigation::scroll_fade(scroll.clone(), background))
            .child(
                div()
                    .absolute()
                    .top(px(6.))
                    .bottom(px(6.))
                    .right(px(3.))
                    .w(px(6.))
                    .when(pointer_row.is_none(), |s| {
                        s.invisible().group_hover("ssh-hosts", |s| s.visible())
                    })
                    .child(settings_scrollbar(scroll)),
            );
        field.child(
            deferred(
                div().absolute().left(px(1.)).top(top).child(
                    anchored()
                        .anchor(anchor)
                        .snap_to_window_with_margin(px(3.))
                        .child(popup),
                ),
            )
            .priority(5),
        )
    }
}
