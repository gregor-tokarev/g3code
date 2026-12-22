use super::*;
use std::rc::Rc;

pub(in crate::ui) fn jump(scroll: &ScrollHandle, row: usize) {
    if let Some(target) = scroll.bounds_for_item(row) {
        let mut offset = scroll.offset();
        offset.y = scroll.bounds().top() - target.top() + px(24.);
        scroll.set_offset(offset);
    } else {
        scroll.scroll_to_top_of_item(row);
    }
}

pub(super) fn summary(text: &str) -> String {
    let text: String = text.chars().take(1500).collect();
    let rendered = markdown::to_mdast(&text, &markdown::ParseOptions::gfm())
        .ok()
        .and_then(|doc| {
            doc.children().map(|blocks| {
                blocks
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" ")
            })
        })
        .unwrap_or(text);
    rendered.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl Workspace {
    pub(in crate::ui) fn navigate_turn(
        &mut self,
        next: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let side = self.side_input_focused(window, cx)
            || self.area_focus.side_transcript.contains_focused(window, cx);
        let (messages, scroll) = if side {
            let Some(Panel::Side(id)) = self.panel else {
                return;
            };
            let Some((messages, scroll, _)) = self.reply_context(id) else {
                return;
            };
            (messages, scroll)
        } else {
            (self.messages.as_slice(), &self.timeline)
        };
        let prompts = self.prompt_rows(messages, side);
        let current = current_index(&prompts, scroll);
        if let Some(row) = adjacent_prompt(&prompts, scroll, current, next) {
            jump(scroll, row);
            self.hint = None;
            cx.notify();
        }
    }

    fn prompt_rows(&self, messages: &[Message], side: bool) -> Vec<(usize, usize, Id)> {
        let mut prompts = Vec::new();
        // A side timeline begins with the "Context from" row.
        let mut row_index = usize::from(side || self.current().is_some_and(|t| t.side_chat));
        for (index, message) in messages.iter().enumerate() {
            if self.state.options.hide_activity && matches!(message.role, api::Role::Activity) {
                continue;
            }
            if matches!(message.role, api::Role::User) && message.resumed_from.is_none() {
                prompts.push((row_index, index, message.id));
            }
            row_index += 1;
        }
        prompts
    }

    // Use the same tab stops as the rendered controls. At the end of a
    // conversation Next turn is disabled, so the composer backs up to the rail.
    pub(in crate::ui) fn timeline_key(
        &mut self,
        k: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.menu.is_some()
            || self.settings.is_some()
            || self.welcome
            || self.inbox.is_some()
            || self.completion.is_some()
            || k.modifiers.control
            || k.modifiers.alt
            || k.modifiers.platform
            || !matches!(k.key.as_str(), "tab" | "escape")
        {
            return false;
        }
        let handles = &self.area_focus;
        let focused = |name: &str| handles.navigation[name].is_focused(window);
        let side = self.side_input_focused(window, cx)
            || handles.side_transcript.contains_focused(window, cx)
            || ["side-turn-prev", "side-turn-rail", "side-turn-next"]
                .into_iter()
                .any(focused);
        let (prev, rail, next) = if side {
            ("side-turn-prev", "side-turn-rail", "side-turn-next")
        } else {
            ("turn-prev", "turn-rail", "turn-next")
        };
        if k.key == "escape" {
            return !k.modifiers.shift && focused(rail) && self.prompt_preview.take().is_some();
        }
        let (messages, scroll, input, transcript) = if side {
            let Some(Panel::Side(id)) = self.panel else {
                return false;
            };
            let Some((messages, scroll, input)) = self.reply_context(id) else {
                return false;
            };
            (messages, scroll, input, &handles.side_transcript)
        } else {
            if self.current().is_none_or(|t| t.unsent) {
                return false;
            }
            (
                self.messages.as_slice(),
                &self.timeline,
                self.queue_input(),
                &handles.transcript,
            )
        };
        let from_input = input.read(cx).focus_handle(cx).is_focused(window);
        let from_timeline = transcript.contains_focused(window, cx)
            || [prev, rail, next].into_iter().any(focused)
            || (!side && focused("scroll-to-end"));
        // The warning paints above the messages. Keyboard order puts it
        // between the title and transcript, after the header tools.
        let setup = &handles.navigation["open-provider-setup"];
        let dismiss = &handles.navigation["dismiss-provider-setup"];
        let title = &handles.navigation["title"];
        let header = !side
            && title.is_rendered(window)
            && !(self.panel.is_some() && self.panel_sheet(window));
        let before_transcript = if dismiss.is_rendered(window) {
            dismiss
        } else {
            title
        };
        if header {
            let mut order = self.header_tab_order(window);
            order.extend([title, setup, dismiss]);
            order.retain(|h| h.is_rendered(window));
            if k.modifiers.shift {
                order.reverse();
            }
            if let Some(pair) = order.windows(2).find(|pair| pair[0].is_focused(window)) {
                pair[1].focus(window, cx);
                return true;
            }
            if before_transcript.is_focused(window) && !k.modifiers.shift {
                transcript.focus(window, cx);
                window.focus_next(cx);
                return true;
            }
        }
        if !(from_input && k.modifiers.shift || from_timeline) {
            return false;
        }
        if k.modifiers.shift {
            window.focus_prev(cx);
            if header && from_timeline && !handles.conversation.contains_focused(window, cx) {
                before_transcript.focus(window, cx);
            }
        } else {
            window.focus_next(cx);
            if !transcript.contains_focused(window, cx)
                && ![prev, rail, next, "scroll-to-end"]
                    .into_iter()
                    .any(|name| handles.navigation[name].is_focused(window))
            {
                // Expanding the compact composer takes space from the timeline.
                // Keep the last row visible just as clicking the editor does.
                if !side && window.viewport_size().width < px(640.) && self.near_bottom() {
                    scroll.scroll_to_bottom();
                }
                input.update(cx, |s, cx| s.focus(window, cx));
            }
        }
        self.prompt_preview = if handles.navigation[rail].is_focused(window) {
            let rows = self.prompt_rows(messages, side);
            rows.get(current_index(&rows, scroll)).map(|p| p.2)
        } else {
            None
        };
        self.area_focus.activated_turn_button = None;
        true
    }

    pub(in crate::ui) fn prompt_markers(
        &self,
        messages: &[Message],
        scroll: &ScrollHandle,
        inset: f32,
        side: bool,
        cx: &Context<Self>,
    ) -> Div {
        let prompts = self.prompt_rows(messages, side);
        let count = prompts.len();
        if count < 2 || inset <= 0. {
            return div().absolute();
        }
        let compact = inset < 46.;
        let width = if compact {
            inset.min(8.)
        } else {
            (inset - 32.).min(40.)
        };
        let viewport = unscale_px(scroll.bounds().size.height)
            + if side {
                140.
            } else {
                unscale_px(self.composer_bounds.get().size.height) + 72.
            };
        let height = ((count - 1) as f32 * 8.).min((viewport - 236.).max(64.));
        let strips = count.min((height / 5.).floor() as usize + 1).max(2);
        let strip = |index: usize| {
            (index as f32 * (strips - 1) as f32 / (count - 1) as f32).round() as usize
        };
        let active = self
            .prompt_preview
            .and_then(|id| prompts.iter().position(|p| p.2 == id));
        let first = scroll.top_item();
        let last = scroll.bottom_item();
        let current = current_index(&prompts, scroll);
        let mut seen = vec![false; strips];
        for (i, turn) in prompts.iter().enumerate() {
            if turn.0 <= last && prompts.get(i + 1).is_none_or(|n| n.0 > first) {
                seen[strip(i)] = true;
            }
        }
        let prompts = Rc::new(prompts);
        let keys = prompts.clone();
        let movement = prompts.clone();
        let click = prompts.clone();
        let key_scroll = scroll.clone();
        let click_scroll = scroll.clone();
        let wheel_scroll = scroll.clone();
        let bounds = Rc::new(std::cell::Cell::<Bounds<Pixels>>::default());
        let pointer_index = {
            let bounds = bounds.clone();
            move |y: Pixels| {
                let pos = (unscale_px(y - bounds.get().top()) - 4.) / height;
                (pos.clamp(0., 1.) * (count - 1) as f32).round() as usize
            }
        };
        let clicked_index = pointer_index.clone();
        let name = if side { "side-turn-rail" } else { "turn-rail" };
        let preview_title = active
            .map(|i| summary(&api::prompt_label(&messages[prompts[i].1].text)))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "User message".to_string());
        let mut rail = div()
            .id(name)
            .track_focus(&self.area_focus.navigation[name])
            .aria_label(format!("Jump to message: {preview_title}"))
            .cursor_pointer()
            .relative()
            .w(px(width))
            .h(px(height + 8.))
            .flex_none()
            .child(capture_bounds(&bounds))
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .on_scroll(cx.listener(move |_, event: &ScrollEvent, _, cx| {
                let mut offset = wheel_scroll.offset();
                offset.y += event.delta.pixel_delta(px(20.)).y;
                wheel_scroll.set_offset(offset);
                cx.stop_propagation();
                cx.notify();
            }))
            .on_hover(cx.listener(move |this, inside: &bool, _, cx| {
                if !*inside && this.prompt_preview.take().is_some() {
                    cx.notify();
                }
            }))
            .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, _, cx| {
                if !ev.dragging() {
                    let id = movement[pointer_index(ev.position.y)].2;
                    if this.prompt_preview.replace(id) != Some(id) {
                        cx.notify();
                    }
                }
            }))
            .on_click(cx.listener(move |_, event: &ClickEvent, _, cx| {
                if !matches!(event, ClickEvent::Mouse(_)) {
                    return;
                }
                jump(&click_scroll, click[clicked_index(event.position().y)].0);
                cx.stop_propagation();
                cx.notify();
            }))
            .on_key_down(cx.listener(move |this, ev: &KeyDownEvent, window, cx| {
                let index = active.unwrap_or(current);
                let next = match ev.keystroke.key.as_str() {
                    "escape" => None,
                    "home" => Some(0),
                    "end" => Some(count - 1),
                    "up" => Some(index.saturating_sub(1)),
                    "down" => Some((index + 1).min(count - 1)),
                    "enter" | "space" if active.is_some() => {
                        jump(&key_scroll, keys[index].0);
                        Some(index)
                    }
                    _ => return,
                };
                this.prompt_preview = next.map(|i| keys[i].2);
                window.prevent_default();
                cx.stop_propagation();
                cx.notify();
            }));
        for (index, visible) in seen.into_iter().enumerate() {
            let distance = active.map_or(usize::MAX, |i| strip(i).abs_diff(index));
            let length = match distance {
                0 => 24.,
                1 => 16.,
                2 => 10.,
                _ => 8.,
            };
            let color = if visible {
                self.fg().opacity(if distance == 0 { 0.73 } else { 0.63 })
            } else {
                self.dim().opacity(if distance == 0 { 0.6 } else { 0.25 })
            };
            rail = rail.child(
                div()
                    .absolute()
                    .left_0()
                    .top(px(3. + height * index as f32 / (strips - 1) as f32))
                    .h(px(2.))
                    .w(px(length))
                    .rounded_full()
                    .bg(color),
            );
        }
        if let Some(index) = active {
            let start = prompts[index].1;
            let end = prompts.get(index + 1).map_or(messages.len(), |n| n.1);
            let answer = messages[start + 1..end]
                .iter()
                .rev()
                .find(|m| matches!(m.role, api::Role::Assistant) && !m.text.trim().is_empty())
                .map(|m| summary(&m.text))
                .filter(|text| !text.is_empty());
            let y = 4. + height * index as f32 / (count - 1) as f32;
            rail = rail.child(
                col()
                    .absolute()
                    .left(px(32.))
                    .top(px(y))
                    .h_0()
                    .justify_center()
                    .child(
                        col()
                            .w(px(320.))
                            .flex_none()
                            .p(px(12.))
                            .gap(px(4.))
                            .rounded(px(12.))
                            .border_1()
                            .border_color(if self.state.options.light {
                                self.edge()
                            } else {
                                rgb(0x2c2c2c)
                            })
                            .bg(self.surface())
                            .shadow_lg()
                            .text_size(px(14.))
                            .line_height(px(20.))
                            .child(div().truncate().font_weight(weight()).child(preview_title))
                            .when_some(answer, |s, answer| {
                                s.child(
                                    div()
                                        .text_color(self.dim())
                                        .line_clamp(3)
                                        .overflow_hidden()
                                        .max_h(px(60.))
                                        .child(answer),
                                )
                            }),
                    ),
            );
        }
        let mut container = div().relative().w(px(width)).h(px(height + 8.)).flex_none();
        let mut focused = self.area_focus.keyboard_hint == Some(name);
        if focused {
            rail = rail.child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(px(4.))
                    .bottom(px(4.))
                    .border_2()
                    .border_color(self.scheme_color("accent", rgb(0x346bf1)).opacity(0.7)),
            );
        }
        let mut next_button = None;
        for (previous, name, icon_name) in [
            (true, "Previous turn", "chevron-up"),
            (false, "Next turn", "chevron-down"),
        ] {
            let target = adjacent_prompt(&prompts, scroll, current, !previous);
            let scroll = scroll.clone();
            let trigger = match (side, previous) {
                (true, true) => "side-turn-prev",
                (true, false) => "side-turn-next",
                (false, true) => "turn-prev",
                (false, false) => "turn-next",
            };
            let selected = self.area_focus.keyboard_hint == Some(trigger);
            focused |= selected;
            if compact && !selected && target.is_none() {
                continue;
            }
            let button = row()
                .id(trigger)
                .when(target.is_some(), |s| {
                    s.track_focus(&self.area_focus.navigation[trigger])
                })
                .aria_label(name)
                .size(px(if compact && !selected { 0. } else { 20. }))
                .left(px(-6.))
                .top(px(if previous { -22. } else { height + 10. }))
                .justify_center()
                .rounded(px(5.))
                .opacity(if selected { 1. } else { 0. })
                .focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
                .when(!compact, |s| {
                    s.hover(|s| {
                        s.opacity(if target.is_some() { 1. } else { 0.64 })
                            .bg(self.surface())
                    })
                })
                .child(
                    icon(icon_name)
                        .size(px(16.))
                        .text_color(self.fg().opacity(0.9)),
                )
                .when(!compact && target.is_some(), |s| s.cursor_pointer())
                .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                    if compact && matches!(event, ClickEvent::Mouse(_)) {
                        return;
                    }
                    if let Some(row) = target {
                        if !matches!(event, ClickEvent::Mouse(_)) {
                            this.area_focus.activated_turn_button = Some(trigger);
                        }
                        this.hint = None;
                        jump(&scroll, row);
                        cx.notify();
                    }
                    cx.stop_propagation();
                }));
            let button = button
                .when(
                    (!compact || selected)
                        && (!selected || self.area_focus.activated_turn_button != Some(trigger)),
                    |s| self.with_hint(s, trigger, name.to_string(), previous, cx),
                )
                .absolute();
            if previous {
                container = container.child(button);
            } else {
                next_button = Some(button);
            }
        }
        col()
            .absolute()
            .left(px(if compact { 0. } else { 32. }))
            .top_0()
            .bottom_0()
            .justify_center()
            .mt(px(if side { 42. } else { -52. }))
            .when(inset < 48. && active.is_none() && !focused, |s| {
                s.opacity(0.)
            })
            .child(container.child(rail).children(next_button))
    }
}

fn adjacent_prompt(
    prompts: &[(usize, usize, Id)],
    scroll: &ScrollHandle,
    current: usize,
    next: bool,
) -> Option<usize> {
    let target = if next {
        (scroll.max_offset().y + scroll.offset().y > px(1.)).then_some(current + 1)?
    } else {
        current.checked_sub(1)?
    };
    prompts.get(target).map(|p| p.0)
}

fn current_index(prompts: &[(usize, usize, Id)], scroll: &ScrollHandle) -> usize {
    let first = scroll.top_item();
    let last = scroll.bottom_item();
    prompts
        .iter()
        .position(|p| p.0 >= first && p.0 <= last)
        .or_else(|| prompts.iter().rposition(|p| p.0 < first))
        .unwrap_or(0)
}
