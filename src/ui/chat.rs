use super::*;
use kit::base::ElementExt as _;
use kit::component::tooltip::Tooltip;

mod answers;
pub(super) use answers::AnswerDraft;
mod availability;
mod citation;
pub(super) use citation::Citations;
mod code;
pub(in crate::ui) use code::{CodeExamples, code_file};
mod controls;
pub(super) use controls::CompactComposer;
mod failures;
mod heading;
mod html;
mod links;
pub(super) use html::{Expanded, file_view};
mod media;
mod queue;
pub(super) use queue::Queue;
mod rail;
mod reply;
mod stash;
pub(in crate::ui) use rail::jump as jump_to_turn;
pub(super) use stash::StashDrawer;
mod timeline;
use prompt_links::shareable as link_prompt;
pub(super) use timeline::{elapsed, prompt_url};
mod worktree;
pub(super) use media::MediaPreview;
pub(super) use worktree::Setup;

// Each code block and message has its own actions. Position the tip over
// the actual button, including when the message is in a side conversation.
struct ActionHint {
    bounds: Bounds<Pixels>,
    label: SharedString,
}

impl Render for ActionHint {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        anchored()
            .anchor(Anchor::BottomCenter)
            .attach(self.bounds, Anchor::TopCenter)
            .offset(point(px(0.), px(-4.)))
            .snap_to_window_with_margin(px(5.))
            .child(hint_card(self.label.clone(), cx))
    }
}

pub(super) fn hint_card(label: SharedString, cx: &App) -> Div {
    let theme = Theme::global(cx);
    div()
        .text_size(px(12.))
        .font_family(if cfg!(target_os = "macos") {
            ".SystemUIFont"
        } else {
            "Inter Variable"
        })
        .font_weight(FontWeight::NORMAL)
        .line_height(px(17.))
        .px(px(8.))
        .py(px(4.))
        .rounded(px(6.))
        .border_1()
        .border_color(if theme.is_dark() {
            rgb(0x2c2c2c).into()
        } else {
            theme.border
        })
        .bg(if theme.is_dark() {
            rgb(0x101010).into()
        } else {
            theme.background
        })
        .text_color(theme.foreground)
        .max_w(px(320.))
        .child(broadcast::label(label.to_string(), cx))
}

pub(super) fn action_hint(button: Stateful<Div>, label: impl Into<SharedString>) -> Stateful<Div> {
    let label = label.into();
    deferred_hint(button, move || label.clone())
}

pub(super) fn deferred_hint(
    button: Stateful<Div>,
    label: impl Fn() -> SharedString + 'static,
) -> Stateful<Div> {
    let bounds = Default::default();
    button
        .relative()
        .child(capture_bounds(&bounds))
        .tooltip(move |_, cx| {
            cx.new(|_| ActionHint {
                bounds: bounds.get(),
                label: label(),
            })
            .into()
        })
}

// Moving the pointer can change the tooltip without moving keyboard focus.
// Keep the outline until the control loses focus.
fn local_focus(id: ElementId, window: &mut Window, cx: &App) -> (FocusHandle, bool) {
    window.with_global_id(id, |id, window| {
        window.with_element_state(id, |state: Option<(FocusHandle, bool)>, window| {
            let (handle, outlined) = state.unwrap_or_else(|| (cx.focus_handle(), false));
            let outlined =
                handle.is_focused(window) && (outlined || window.last_input_was_keyboard());
            ((handle.clone(), outlined), (handle, outlined))
        })
    })
}

// Inline controls keep keyboard focus when the pointer moves across a
// neighboring control. They have no keyboard tooltip of their own.
#[derive(gpui::IntoElement)]
struct InlineAction {
    button: Stateful<Div>,
    ring: Vec<BoxShadow>,
}

impl RenderOnce for InlineAction {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = Element::id(&self.button).expect("inline action id");
        let (focus, outlined) = local_focus(id, window, cx);
        self.button
            .track_focus(&focus.tab_stop(true))
            .when(outlined, |s| s.shadow(self.ring))
    }
}

// Escape closes the keyboard hint for this focus visit. The outline stays
// put, and an unrelated control can still show its own pointer hint.
fn keyboard_hint(
    button: Stateful<Div>,
    outlined: bool,
    hovered: bool,
    window: &mut Window,
) -> (Stateful<Div>, bool) {
    use std::cell::Cell;
    use std::rc::Rc;
    let id = Element::id(&button).expect("chat action id");
    let dismissed = window.with_global_id(id, |id, window| {
        window.with_element_state(id, |state: Option<Rc<Cell<bool>>>, _| {
            let dismissed = state.unwrap_or_default();
            if !outlined {
                dismissed.set(false);
            }
            (dismissed.clone(), dismissed)
        })
    });
    let show = outlined && (window.last_input_was_keyboard() || hovered) && !dismissed.get();
    let button = button.when(show, |s| {
        s.on_key_down(move |event, window, cx| {
            if event.keystroke.key == "escape" {
                dismissed.set(true);
                window.refresh();
                cx.stop_propagation();
            }
        })
    });
    (button, show)
}

// An active Copy message button temporarily leaves the tab order while
// displaying the checkmark. Only consider peers in this rendered timeline.
#[derive(Clone, Default)]
struct MessageCopies(std::rc::Rc<std::cell::RefCell<Vec<FocusHandle>>>);

enum ActionFocus {
    Normal,
    Code(ActionIcon),
    CopyMessage(MessageCopies, ActionIcon),
    Disabled,
    MenuOpen,
}

struct ActionIcon {
    name: &'static str,
    color: Hsla,
    active: Hsla,
    hover: Rgba,
}

#[derive(Default)]
struct ActionPointer {
    visible: bool,
    hovered: bool,
    focus: bool,
    outlined: bool,
    hint: PointerHint,
    dismiss: Option<Subscription>,
}

#[derive(Default)]
enum PointerHint {
    #[default]
    Idle,
    Dismissed,
    Copied,
    Waiting {
        _delay: Task<()>,
    },
    Restored,
}

impl ActionPointer {
    fn clear_hint(&mut self, cx: &mut Context<Self>) {
        self.hint = PointerHint::Idle;
        self.dismiss = None;
        cx.notify();
    }

    fn checkmark(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.hint = PointerHint::Copied;
        // Focus has already moved to another message's copy control.
        // Watch for navigation only until this pointer hint goes away.
        let handle = window.window_handle();
        let weak = cx.weak_entity();
        self.dismiss = Some(cx.intercept_keystrokes(move |event, window, cx| {
            if window.window_handle() == handle
                && matches!(event.keystroke.key.as_str(), "tab" | "escape")
            {
                let _ = weak.update(cx, Self::clear_hint);
            }
        }));
    }

    fn resume_hint(&mut self, cx: &mut Context<Self>) {
        // Re-enabling Copy message restarts its hover delay, even if
        // the pointer never moved while the checkmark was showing.
        self.hint = PointerHint::Waiting {
            _delay: cx.spawn(async move |weak, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(500))
                    .await;
                let _ = weak.update(cx, |pointer, cx| {
                    pointer.hint = PointerHint::Restored;
                    cx.notify();
                });
            }),
        };
    }
}

#[derive(gpui::IntoElement)]
struct ChatAction {
    button: Stateful<Div>,
    label: &'static str,
    focus: ActionFocus,
}

impl ChatAction {
    fn new(button: Stateful<Div>, label: &'static str) -> Self {
        Self {
            button,
            label,
            focus: ActionFocus::Normal,
        }
    }
}

impl RenderOnce for ChatAction {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = Element::id(&self.button).expect("chat action id");
        let disabled = matches!(self.focus, ActionFocus::Disabled);
        let glyph = match &self.focus {
            ActionFocus::Code(icon) | ActionFocus::CopyMessage(_, icon) => Some(icon),
            _ => None,
        };
        let pointer = (glyph.is_some() || disabled).then(|| {
            window.with_id(id.clone(), |window| {
                window.use_keyed_state("action-pointer", cx, |_, _| ActionPointer::default())
            })
        });
        // The desktop leaves the previous word selected when copying the
        // whole message or snippet. GPUI remembers these hitboxes for the
        // window's lifetime, so only mark controls in view. Waiting for
        // hover would miss a quick move and press in a single frame.
        let keep_selection = pointer.as_ref().is_some_and(|state| state.read(cx).visible)
            && kit::base::TextSelection::has_selection(window, cx);
        let (focus, outlined) = local_focus(id, window, cx);
        if let Some(state) = &pointer {
            if disabled && matches!(state.read(cx).hint, PointerHint::Dismissed) {
                state.update(cx, |pointer, cx| pointer.checkmark(window, cx));
            } else if !disabled && matches!(state.read(cx).hint, PointerHint::Copied) {
                state.update(cx, ActionPointer::resume_hint);
            }
            // Ctrl+C after a pointer click copies the selection without
            // activating keyboard focus styling. Tab starts a new focus visit.
            let mouse = focus.is_focused(window) && (!outlined || state.read(cx).focus);
            if mouse != state.read(cx).focus {
                state.update(cx, |pointer, _| {
                    pointer.focus = mouse;
                    pointer.outlined = false;
                });
            }
        }
        let state = pointer.as_ref().map(|state| state.read(cx));
        let hovered = state.is_some_and(|pointer| pointer.hovered);
        let mouse = state.filter(|pointer| pointer.focus);
        let outline = mouse.map_or(outlined, |pointer| pointer.outlined);
        let keyboard = outlined && mouse.is_none();
        let restored = state.is_some_and(|p| matches!(p.hint, PointerHint::Restored));
        let hide_hint = disabled || state.is_some_and(|p| !matches!(p.hint, PointerHint::Idle));
        let menu_open = matches!(self.focus, ActionFocus::MenuOpen);
        let focus = focus.tab_stop(!disabled);
        if let ActionFocus::CopyMessage(peers, _) = &self.focus {
            peers.0.borrow_mut().push(focus.clone());
        }
        let button = self
            .button
            .track_focus(&focus)
            .aria_label(self.label)
            .when_some(glyph, |button, glyph| {
                // Keyboard navigation leaves the stationary pointer's
                // hover colors in place, even over a different control.
                button.when(hovered, |s| s.bg(glyph.hover)).child(
                    icon(glyph.name).size(px(12.)).text_color(if hovered {
                        glyph.active
                    } else {
                        glyph.color
                    }),
                )
            })
            .when(keep_selection, |button| {
                button.keep_text_selection("chat-control-selection")
            })
            .when_some(pointer.clone(), |button, state| {
                let visible = state.clone();
                let key = state.clone();
                button
                    .on_prepaint(move |bounds, window, cx| {
                        let inside = window.content_mask().bounds.intersects(&bounds);
                        if visible.read(cx).visible != inside {
                            visible.update(cx, |pointer, _| pointer.visible = inside);
                        }
                    })
                    .on_key_down(move |event, _, cx| {
                        let mods = &event.keystroke.modifiers;
                        if key.read(cx).focus && !mods.control && !mods.alt && !mods.platform {
                            key.update(cx, |pointer, cx| {
                                pointer.outlined = true;
                                cx.notify();
                            });
                        }
                    })
                    .hover_listener_mode(HoverListenerMode::InputModalityIndependent)
                    .on_hover(move |hover, _, cx| {
                        state.update(cx, |pointer, cx| {
                            pointer.hovered = *hover;
                            if *hover {
                                cx.notify();
                            } else {
                                pointer.clear_hint(cx);
                            }
                        });
                    })
            })
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                // The selectable Markdown view would otherwise take focus
                // back at the end of the mouse-down event.
                focus.focus(window, cx);
                if let Some(state) = &pointer {
                    state.update(cx, |pointer, cx| {
                        // Clicking a keyboard-focused button keeps its
                        // outline but closes its keyboard hint.
                        pointer.focus = true;
                        pointer.outlined = outline;
                        pointer.hint = PointerHint::Dismissed;
                        cx.notify();
                    });
                }
                cx.stop_propagation();
            })
            .when(outline && !menu_open, |s| {
                s.relative().child(
                    div()
                        .absolute()
                        .inset(px(2.))
                        .rounded(px(5.))
                        .border_2()
                        .border_color(rgb(0x346bf1)),
                )
            });
        if menu_open {
            return button;
        }
        let (button, show) = keyboard_hint(button, keyboard, hovered, window);
        if !show && !restored {
            return if hide_hint || outline && window.last_input_was_keyboard() {
                button
            } else {
                action_hint(button, self.label)
            };
        }
        button.child(
            deferred(
                div().absolute().left(relative(0.5)).top(px(-4.)).child(
                    anchored()
                        .anchor(Anchor::BottomCenter)
                        .snap_to_window_with_margin(px(5.))
                        .child(hint_card(self.label.into(), cx)),
                ),
            )
            .priority(6),
        )
    }
}

pub(in crate::ui) fn capture_bounds(
    bounds: &std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
) -> impl IntoElement {
    let saved = bounds.clone();
    canvas(move |bounds, _, _| saved.set(bounds), |_, _, _, _| {})
        .absolute()
        .inset_0()
}

// The model and permissions menus stay open while effort labels change.
// A new effort can resize the anchor after the menu position was calculated.
pub(in crate::ui) fn picker_anchor(
    bounds: &std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
    open: bool,
) -> impl IntoElement {
    let saved = bounds.clone();
    canvas(
        move |bounds, window, _| {
            if saved.replace(bounds) != bounds && open {
                window.request_animation_frame();
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
}

#[derive(Clone, Copy)]
pub(super) struct TimelineLayout {
    thread: Id,
    size: Size<Pixels>,
    compact: bool,
    scrolled_up: bool,
}

impl Workspace {
    fn resize_timeline(&self, thread: Id, size: Size<Pixels>, compact: bool) -> bool {
        // The scroll handle still describes the old layout. Growing the window
        // can fit the entire conversation without the reader scrolling down.
        let previous = self.timeline_layout.get().filter(|p| p.thread == thread);
        let resized = previous.is_some_and(|p| p.size != size || p.compact != compact);
        let max = self.timeline.max_offset().y;
        // Changing between compact and desktop starts a new layout. Retain the
        // current offset, then follow again if the whole transcript fits.
        let scrolled_up = previous.is_some_and(|p| {
            p.compact == compact
                && ((resized && !self.near_bottom())
                    || p.scrolled_up && (max == px(0.) || max + self.timeline.offset().y > px(0.)))
        });
        if resized && !scrolled_up && self.near_bottom() && !self.finding_thread() {
            self.timeline.scroll_to_bottom();
        }
        self.timeline_layout.set(Some(TimelineLayout {
            thread,
            size,
            compact,
            scrolled_up,
        }));
        scrolled_up
    }

    fn timeline_fingerprint(
        &self,
        thread: &api::Thread,
        lane: f32,
        pad: f32,
        max_width: f32,
        window: &Window,
        cx: &App,
    ) -> u64 {
        use std::hash::{Hash, Hasher};
        fn hash_selection(sel: &api::Selection, h: &mut impl Hasher) {
            sel.provider.hash(h);
            sel.model.hash(h);
            sel.effort.hash(h);
            sel.permission.label().hash(h);
            sel.plan.hash(h);
            sel.fast.hash(h);
            sel.ultrafast.hash(h);
            sel.ultracode.hash(h);
            sel.model_options.len().hash(h);
            for (k, v) in &sel.model_options {
                k.hash(h);
                v.hash(h);
            }
        }
        fn hash_text_sample(text: &str, h: &mut impl Hasher) {
            let bytes = text.as_bytes();
            bytes.len().hash(h);
            if bytes.len() <= 96 {
                bytes.hash(h);
            } else {
                bytes[..32].hash(h);
                let mid = bytes.len() / 2;
                bytes[mid.saturating_sub(16)..(mid + 16).min(bytes.len())].hash(h);
                bytes[bytes.len() - 32..].hash(h);
            }
        }
        let mut h = std::collections::hash_map::DefaultHasher::new();
        thread.id.hash(&mut h);
        thread.running.hash(&mut h);
        thread.background_only.hash(&mut h);
        thread.active_turn.hash(&mut h);
        self.disconnected.hash(&mut h);
        thread.side_chat.hash(&mut h);
        std::mem::discriminant(&thread.section).hash(&mut h);
        thread.project.hash(&mut h);
        thread.wake.hash(&mut h);
        thread.settled_at.hash(&mut h);
        thread.checkpoints.len().hash(&mut h);
        thread.last_file_rewind.hash(&mut h);
        hash_selection(&thread.selection, &mut h);
        thread.queue.len().hash(&mut h);
        for item in &thread.queue {
            item.id.hash(&mut h);
            item.text.hash(&mut h);
            item.files.len().hash(&mut h);
            for path in &item.files {
                path.hash(&mut h);
            }
            hash_selection(&item.selection, &mut h);
        }
        self.queue.fingerprint(thread.id, window, cx).hash(&mut h);
        thread.sessions.len().hash(&mut h);
        thread.goal.is_some().hash(&mut h);
        if let Some(d) = thread.delegation.as_deref() {
            true.hash(&mut h);
            std::mem::discriminant(&d.status).hash(&mut h);
            d.started_at.hash(&mut h);
            d.completed_at.hash(&mut h);
            d.result
                .as_deref()
                .map(|r| (r.len(), r.as_bytes().last()))
                .hash(&mut h);
            d.remote
                .as_ref()
                .map(|r| (r.environment_id, r.name.as_str(), r.question.is_some()))
                .hash(&mut h);
        } else {
            false.hash(&mut h);
        }
        let mut any_child_running = false;
        for child in &self.state.threads {
            if child.parent == Some(thread.id) {
                any_child_running |= child.running;
                child.id.hash(&mut h);
                child.revision.hash(&mut h);
                child.running.hash(&mut h);
                child.side_chat.hash(&mut h);
                child.title.hash(&mut h);
                if let Some(d) = child.delegation.as_deref() {
                    true.hash(&mut h);
                    std::mem::discriminant(&d.status).hash(&mut h);
                    d.completed_at.hash(&mut h);
                    d.result.as_deref().map(str::len).hash(&mut h);
                    d.remote
                        .as_ref()
                        .map(|r| (r.environment_id, r.name.as_str(), r.question.is_some()))
                        .hash(&mut h);
                } else {
                    false.hash(&mut h);
                }
                if let Some(q) = self.questions.get(&child.id) {
                    true.hash(&mut h);
                    q.id.hash(&mut h);
                    q.prompt.len().hash(&mut h);
                    q.choices.len().hash(&mut h);
                } else {
                    false.hash(&mut h);
                }
            } else if thread.parent == Some(child.id) {
                child.id.hash(&mut h);
                child.title.hash(&mut h);
            }
        }
        self.messages.len().hash(&mut h);
        for m in &self.messages {
            m.id.hash(&mut h);
            std::mem::discriminant(&m.role).hash(&mut h);
            hash_text_sample(&m.text, &mut h);
            m.files.len().hash(&mut h);
            m.timestamp.hash(&mut h);
            m.steered_turn.hash(&mut h);
            m.resumed_from.hash(&mut h);
            m.interrupted_prompt.hash(&mut h);
            m.approval_summary.as_deref().hash(&mut h);
            m.html.is_some().hash(&mut h);
            m.agent_origin.hash(&mut h);
            if let Some(sel) = m.selection.as_ref() {
                sel.provider.hash(&mut h);
                sel.model.hash(&mut h);
                sel.effort.hash(&mut h);
                sel.plan.hash(&mut h);
            }
        }
        lane.to_bits().hash(&mut h);
        pad.to_bits().hash(&mut h);
        max_width.to_bits().hash(&mut h);
        let vp = window.viewport_size();
        scale::current().to_bits().hash(&mut h);
        f32::from(vp.height).to_bits().hash(&mut h);
        (vp.width < px(640.)).hash(&mut h);
        Theme::global(cx).mode.is_dark().hash(&mut h);
        self.preferences.theme_draft_fingerprint().hash(&mut h);
        if thread.running || any_child_running {
            now().hash(&mut h);
        } else if self.state.options.show_timestamps
            || thread.wake.is_some()
            || thread.settled_at.is_some()
        {
            (now() / 60).hash(&mut h);
        }
        self.highlight.hash(&mut h);
        self.finding_thread().hash(&mut h);
        self.device_sidebar.enabled("broadcast-mode").hash(&mut h);
        self.highlight_line.hash(&mut h);
        self.reply_highlight.as_ref().map(|hit| hit.0).hash(&mut h);
        self.citations.fingerprint().hash(&mut h);
        Self::timeline_select_all(window, cx).hash(&mut h);
        self.folded.len().hash(&mut h);
        let mut folded_xor = 0u64;
        for key in &self.folded {
            let mut kh = std::collections::hash_map::DefaultHasher::new();
            key.hash(&mut kh);
            folded_xor ^= kh.finish();
        }
        folded_xor.hash(&mut h);
        self.expanded.len().hash(&mut h);
        let mut expanded_xor = 0u64;
        for id in &self.expanded {
            let mut eh = std::collections::hash_map::DefaultHasher::new();
            id.hash(&mut eh);
            expanded_xor ^= eh.finish();
        }
        expanded_xor.hash(&mut h);
        self.expanded_prompts.len().hash(&mut h);
        let mut exp_prompts_xor = 0u64;
        for id in &self.expanded_prompts {
            let mut eh = std::collections::hash_map::DefaultHasher::new();
            id.hash(&mut eh);
            exp_prompts_xor ^= eh.finish();
        }
        exp_prompts_xor.hash(&mut h);
        self.tall_prompts.len().hash(&mut h);
        self.copied_messages.len().hash(&mut h);
        if let Some(q) = self.questions.get(&thread.id) {
            true.hash(&mut h);
            q.id.hash(&mut h);
            q.prompt.hash(&mut h);
            q.choices.len().hash(&mut h);
        } else {
            false.hash(&mut h);
        }
        self.edit_menu.is_some().hash(&mut h);
        self.in_workflow_transcript().hash(&mut h);
        self.workflow_thread_marker(thread.id)
            .is_some()
            .hash(&mut h);
        if let Some(hint) = &self.hint {
            true.hash(&mut h);
            hint.trigger.hash(&mut h);
            hint.visible().hash(&mut h);
        } else {
            false.hash(&mut h);
        }
        let term_below = self.terminal_drawer_visible();
        term_below.hash(&mut h);
        if term_below {
            f32::from(self.composer_bounds.get().size.height)
                .to_bits()
                .hash(&mut h);
            self.terminal_height(window).to_bits().hash(&mut h);
        }
        self.state.options.light.hash(&mut h);
        self.state.options.font_size.hash(&mut h);
        self.state.options.show_timestamps.hash(&mut h);
        self.state.options.hide_activity.hash(&mut h);
        self.state.options.preferences.len().hash(&mut h);
        for (k, v) in &self.state.options.preferences {
            k.hash(&mut h);
            v.hash(&mut h);
        }
        self.state.providers.len().hash(&mut h);
        for p in &self.state.providers {
            p.name.hash(&mut h);
            p.installed.hash(&mut h);
            p.ready.hash(&mut h);
            p.health.checking.hash(&mut h);
        }
        self.setup_banner_provider().is_some().hash(&mut h);
        self.thread_failure(thread).is_some().hash(&mut h);
        self.failed_provider().is_some().hash(&mut h);
        self.dismissed_provider_failures.len().hash(&mut h);
        self.dismissed_thread_errors.len().hash(&mut h);
        self.area_focus.keyboard_hint.hash(&mut h);
        self.timeline_scroll_fingerprint(window).hash(&mut h);
        h.finish()
    }

    fn handle_timeline_scroll(
        &mut self,
        event: &ScrollEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        #[cfg(target_os = "linux")]
        adjust_wheel_step(&self.timeline, event);
        if !self.pref_on("composer-collapse", false) {
            return;
        }
        let Some(thread) = self.current() else {
            return;
        };
        if thread.unsent || self.messages.is_empty() || self.timeline.max_offset().y <= px(0.) {
            return;
        }
        let delta_y: f32 = match event.delta {
            ScrollDelta::Lines(delta) => delta.y,
            ScrollDelta::Pixels(delta) => delta.y.into(),
        };
        if delta_y.abs() <= f32::EPSILON {
            return;
        }
        let owner = thread.id;
        if self.composer_scroll_collapsed.get() != Some(owner) {
            self.composer_scroll_collapsed.set(Some(owner));
            if self.composer_focus.is_focused(window) {
                self.focus.focus(window, cx);
            }
            cx.notify();
        }
    }

    pub(super) fn chat(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let thread = self.current().unwrap();
        let setup = self.setting_up.get(&thread.id).and_then(|job| {
            self.submissions
                .values()
                .find(|s| s.0 == thread.id)
                .map(|s| (job, &s.1))
        });
        let fresh = thread.unsent
            && !thread.side_chat
            && self.messages.is_empty()
            && !thread.running
            && setup.is_none();
        let viewport = window.viewport_size();
        let width = unscale_px(viewport.width);
        let panel_width = if self.panel.is_some() && !self.panel_sheet(window) {
            self.panel_width(window)
        } else {
            0.
        };
        let inset = self.details_inset(window);
        let content = width - self.sidebar_space(window);
        let lane = content - panel_width - inset - self.workflow_transcript_inset(content);
        let pad = if width < 640. { 12. } else { 48. };
        let max_width = match self.preference("chat-width", "Default") {
            "Narrow" => 608.,
            "Wide" => 1152.,
            "Full width" => width,
            _ => 736.,
        };
        let available = (lane - 2. * pad).min(max_width);
        let mut view = col()
            .relative()
            .when(cfg!(target_os = "linux") && fresh, |s| {
                s.on_mouse_up(
                    MouseButton::Right,
                    cx.listener(|this, event: &MouseUpEvent, w, cx| {
                        // The input resolves its own selection on release before
                        // offering Cut, Copy, Paste and Select All.
                        if !this.composer_bounds.get().contains(&event.position) {
                            this.desktop_edit_menu(event, w, cx);
                        }
                    }),
                )
            })
            .flex_1()
            .min_h_0()
            .items_center()
            .overflow_hidden();
        let mut dock = col()
            .relative()
            .w_full()
            .max_w(px(max_width))
            .min_w_0()
            .flex_none();
        if let Some((job, text)) = setup.filter(|_| self.messages.is_empty() && !thread.running) {
            if let Some((handle, _)) = self.timeline_pane.borrow().as_ref() {
                handle.mark_unmounted();
            }
            view = view.child(
                col()
                    .id("worktree-setup")
                    .overflow_y_scroll()
                    .w_full()
                    .min_h_0()
                    .flex_1()
                    .px(px(pad))
                    .items_center()
                    .child(self.setup_card(thread, job, text, available.max(0.), cx)),
            );
        } else if fresh {
            if let Some((handle, _)) = self.timeline_pane.borrow().as_ref() {
                handle.mark_unmounted();
            }
            // The top edge of the draft stays still when the prompt or attachments grow.
            let short = unscale_px(viewport.height) <= 544.;
            // Chromium rounds a half-pixel top edge up. GPUI floors it.
            let half_height = f32::from(viewport.height) * window.scale_factor() * 0.5;
            let snap = (half_height.round() - half_height) / window.scale_factor();
            view = view.child(
                div()
                    .h(relative(if short { 1. } else { 0.5 }))
                    .mt(if short {
                        px(-192.)
                    } else {
                        px(-80.) + raw_px(snap)
                    })
                    .flex_shrink(1.),
            );
            dock = dock.child(self.draft_heading(thread, available, window, cx));
        } else {
            use kit::component::scroll::{Scrollbar, ScrollbarMode};
            let scrolled_up = self.resize_timeline(
                thread.id,
                size(px(available.max(0.)), viewport.height),
                width < 640.,
            );
            let timeline_el = if self.finding_thread() {
                if let Some((handle, _)) = self.timeline_pane.borrow().as_ref() {
                    handle.mark_unmounted();
                }
                let tl = self
                    .message_timeline(thread, pad, available.max(0.), window, None, cx)
                    .on_scroll(cx.listener(|this, event, window, cx| {
                        this.handle_timeline_scroll(event, window, cx);
                    }));
                tl.into_any_element()
            } else {
                let max_w = available.max(0.);
                let key = self.timeline_fingerprint(thread, lane, pad, max_w, window, cx);
                if self.timeline_pane.borrow().is_none() {
                    let dims = std::rc::Rc::new(std::cell::Cell::new((pad, max_w)));
                    let fb_dims = dims.clone();
                    let ws = cx.weak_entity();
                    let handle = RetainedPaneHandle::new(cx, move |window, cx| {
                        let (p, mw) = fb_dims.get();
                        ws.upgrade()
                            .map(|ws| {
                                ws.update(cx, |this, cx| {
                                    let Some(t) = this.current() else {
                                        return div().into_any_element();
                                    };
                                    let tl = this
                                        .message_timeline(t, p, mw, window, None, cx)
                                        .h_full()
                                        .on_scroll(cx.listener(|this, event, window, cx| {
                                            this.handle_timeline_scroll(event, window, cx);
                                        }));
                                    tl.into_any_element()
                                })
                            })
                            .unwrap_or_else(|| div().into_any_element())
                    });
                    *self.timeline_pane.borrow_mut() = Some((handle, dims));
                }
                let rebuild = if let Some((handle, dims)) = self.timeline_pane.borrow().as_ref() {
                    dims.set((pad, max_w));
                    handle.needs_rebuild(key)
                } else {
                    false
                };
                if rebuild {
                    let tl = self
                        .message_timeline(thread, pad, max_w, window, None, cx)
                        .h_full()
                        .on_scroll(cx.listener(|this, event, window, cx| {
                            this.handle_timeline_scroll(event, window, cx);
                        }));
                    if let Some((handle, _)) = self.timeline_pane.borrow().as_ref() {
                        handle.replace_built(key, tl.into_any_element(), cx);
                    }
                }
                let mut style = StyleRefinement::default();
                style.flex_grow = Some(1.);
                style.flex_shrink = Some(1.);
                style.flex_basis = Some(relative(0.).into());
                style.size.width = Some(relative(1.).into());
                style.min_size.height = Some(px(0.).into());
                self.timeline_pane
                    .borrow()
                    .as_ref()
                    .expect("timeline pane initialized")
                    .0
                    .element(style)
            };
            view = view
                .child(timeline_el)
                .child(
                    Scrollbar::vertical(&self.timeline)
                        .mode(ScrollbarMode::Always)
                        .styles(|styles| {
                            styles
                                .track(|s| s.width(px(6.)).bg(transparent_black()))
                                .thumb(|s| {
                                    s.width(px(6.))
                                        .radius(px(3.))
                                        .inset(px(0.))
                                        .bg(rgba(0x99999999))
                                })
                        }),
                )
                .child(self.timeline_scroll_guard(window, cx));
            if self.timeline.offset().y < px(0.) && !self.in_workflow_transcript() {
                let background = self.bg();
                view = view.child(
                    div()
                        .absolute()
                        .left_0()
                        .right(px(6.))
                        .top_0()
                        .h(px(24.))
                        .bg(linear_gradient(
                            0.,
                            linear_color_stop(background.opacity(0.), 0.),
                            linear_color_stop(background, 1.),
                        )),
                );
            }
            if available > 330. {
                view = view.child(self.prompt_markers(
                    &self.messages,
                    &self.timeline,
                    (lane - available) * 0.5,
                    false,
                    cx,
                ));
            }
            // The final response has a hover toolbar below the text. Expanding an
            // activity should not cover a response that is still fully in view.
            let answer_visible = !thread.running
                && self
                    .messages
                    .last()
                    .is_some_and(|m| matches!(m.role, api::Role::Assistant | api::Role::Plan))
                && self.timeline.max_offset().y + self.timeline.offset().y <= px(25. + 9. + 39.);
            if !self.messages.is_empty()
                && (scrolled_up || !self.near_bottom() && !answer_visible)
                && !self.finding_thread()
                && self.completion.is_none()
            {
                dock = dock.child(
                    row()
                        .absolute()
                        .bottom(relative(1.))
                        .pb(px(16.))
                        .w_full()
                        .justify_center()
                        .child(
                            row()
                                .id("scroll-to-end")
                                .track_focus(&self.area_focus.navigation["scroll-to-end"])
                                .focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
                                .on_mouse_down(MouseButton::Left, |_, window, _| {
                                    window.prevent_default()
                                })
                                .aria_label("Scroll to end")
                                .h(px(if width < 640. { 28. } else { 24. }))
                                .px(px(8.))
                                .gap(px(6.))
                                .text_size(px(if width < 640. { 14. } else { 12. }))
                                .font_weight(weight())
                                .rounded_full()
                                .bg(self.bg())
                                .border_1()
                                .border_color(self.edge().opacity(0.6))
                                .justify_center()
                                .cursor_pointer()
                                .shadow_sm()
                                .hover(|s| s.bg(self.over()))
                                .on_click(cx.listener(|this, event: &ClickEvent, window, cx| {
                                    if !matches!(event, ClickEvent::Mouse(_)) {
                                        this.focus_composer(window, cx);
                                    }
                                    this.timeline_layout.set(None);
                                    let max_y = this.timeline.max_offset().y;
                                    if max_y > px(0.) {
                                        let mut offset = this.timeline.offset();
                                        offset.y = -max_y;
                                        this.timeline.set_offset(offset);
                                    }
                                    this.timeline.scroll_to_bottom();
                                    cx.notify();
                                }))
                                .child(
                                    icon("chevron-down")
                                        .mx(px(-2.))
                                        .size(px(14.))
                                        .text_color(self.dim()),
                                )
                                .child("Scroll to end")
                                .when(!thread.queue.is_empty(), |s| {
                                    s.child(
                                        div()
                                            .text_color(self.dim())
                                            .child(format!("· {} queued", thread.queue.len())),
                                    )
                                }),
                        ),
                );
            }
            if let Some(reset) = thread.limit_resume {
                let when = chrono::DateTime::from_timestamp(reset, 0)
                    .map(|t| {
                        t.with_timezone(&chrono::Local)
                            .format("%a %-I:%M %p")
                            .to_string()
                    })
                    .unwrap_or_default();
                dock = dock.child(
                    row()
                        .gap(px(8.))
                        .w_full()
                        .py(px(6.))
                        .child(icon("clock"))
                        .child(format!("Resuming after usage limits reset · {when}"))
                        .child(spacer())
                        .child(
                            self.border_button(
                                "cancel-usage-resume",
                                Act::Request(Request::Edit(thread.id, Edit::CancelResume(reset))),
                                cx,
                            )
                            .child("Cancel auto-resume"),
                        ),
                );
            }
            if let Some(goal) = &thread.goal {
                dock = dock.child(self.goal_banner(thread, goal, cx));
            }
            if let Some(q) = self.questions.get(&thread.id)
                && !inline_approval(q)
                && !self.answer_drafts.contains_key(&q.id)
            {
                dock = dock.child(self.user_question(thread, q, cx));
            }
        }
        if !thread.extension_statuses.is_empty()
            && !thread.conversation_locked()
            && thread.section != Section::Archived
            && !self.questions.contains_key(&thread.id)
            && self.driver_for(&thread.selection.provider) == "Pi"
        {
            dock = dock.child(self.extension_status(thread, cx));
        }
        if thread.section == Section::Archived {
            dock = dock.child(
                row()
                    .w_full()
                    .justify_between()
                    .p(px(12.))
                    .bg(self.surface())
                    .rounded(px(16.))
                    .child(muted_label("This thread is archived"))
                    .child(
                        self.border_button(
                            "unarchive",
                            Act::Request(Request::Edit(
                                thread.id,
                                Edit::Organize(Section::Active, None),
                            )),
                            cx,
                        )
                        .child("Unarchive"),
                    ),
            );
        } else if thread.conversation_locked() {
            dock = dock.child(self.transfer_notice(thread, available, cx));
        } else if let Some(remote) = thread.delegation.as_ref().and_then(|d| d.remote.as_ref()) {
            dock = dock.child(self.linked_task_notice(thread, remote, cx));
        } else if let Some(answer) = self.answer_composer(thread, available, cx) {
            dock = dock.child(answer);
        } else {
            if thread.section == Section::Snoozed {
                dock = dock.child(self.snoozed_banner(thread, cx));
            }
            if self.status.missing && !self.disconnected {
                dock = dock.child(self.missing_folder_banner(thread, cx));
            }
            dock = dock
                .children(
                    self.composer_shelf(thread.id, available, window, cx)
                        .map(|s| {
                            s.id("composer-shelf")
                                .track_focus(self.main_shelf_focus(cx))
                        }),
                )
                .child(self.compose_box(thread, fresh, available, window, cx));
            if fresh || self.pref_on("composer-context", false) {
                dock = dock.child(self.context_strip(thread, available, width < 640., cx));
            }
        }
        if self.disconnected && self.client.endpoint.is_some() {
            dock = dock.child(self.disconnected_banner(cx));
        } else if (!fresh
            || self.has_composer_model(thread, &self.selection)
            || self.retained_unavailable_model(thread))
            && thread.section != Section::Archived
            && !thread.conversation_locked()
        {
            if let Some(alerts) = self.failure_alerts(thread, width < 640., cx) {
                view = view.child(alerts);
            } else {
                view = view.children(self.provider_setup_alert(width < 640., cx));
            }
        }
        view.child(
            col()
                .w_full()
                .items_center()
                .flex_none()
                .px(px(pad))
                .pb(px(if fresh || self.pref_on("composer-context", false) {
                    0.
                } else if width < 640. {
                    16.
                } else {
                    20.
                }))
                .child(dock),
        )
    }

    fn missing_folder_banner(&self, thread: &api::Thread, cx: &Context<Self>) -> Div {
        let warning = rgb(if self.state.options.light {
            0x915500
        } else {
            0xf6c761
        });
        let mut buttons = row().flex_wrap().gap(px(6.)).text_color(self.fg());
        if let Some(label) = self.replacement_folder_label(thread) {
            buttons = buttons.child(
                self.primary("recover-folder", Act::RecoverFolder(thread.id), cx)
                    .aria_label(label)
                    .h(px(25.))
                    .child(label),
            );
        }
        if self.can_leave_missing(thread) {
            buttons = buttons.child(
                self.border_button("leave-missing", Act::LeaveMissing(thread.id), cx)
                    .aria_label("Continue without project")
                    .h(px(25.))
                    .child("Continue without project"),
            );
        }
        buttons = buttons.child(
            self.button("check-workspace", Act::Work(WorkspaceAction::Status), cx)
                .aria_label("Check again")
                .h(px(25.))
                .child("Check again"),
        );
        let path = broadcast::label(thread.cwd.display().to_string(), cx);
        col()
            .w_full()
            .mb(px(8.))
            .p(px(10.))
            .gap(px(6.))
            .rounded(px(10.))
            .border_1()
            .border_color(warning.opacity(0.35))
            .bg(warning.opacity(0.06))
            .text_size(px(12.))
            .line_height(px(16.))
            .child(
                row()
                    .gap(px(6.))
                    .font_weight(weight())
                    .text_color(warning)
                    .child(icon("folder").size(px(15.)))
                    .child(if self.status.restore_worktree {
                        format!(
                            "Send a message or open a terminal to restore the worktree on {}",
                            self.status.branch
                        )
                    } else {
                        "Workspace folder missing".to_string()
                    }),
            )
            .child(
                div()
                    .id("missing-workspace-path")
                    .line_clamp(3)
                    .overflow_hidden()
                    .text_color(self.dim())
                    .child(path.clone())
                    .tooltip(move |w, cx| Tooltip::new(path.clone()).build(w, cx)),
            )
            .child(buttons)
    }

    fn snoozed_banner(&self, thread: &api::Thread, cx: &Context<Self>) -> Stateful<Div> {
        let label = match thread.wake {
            None => "Snoozed ·".to_owned(),
            Some(_) => format!("Snoozed, {} left ·", sidebar::snooze_remaining(thread.wake)),
        };
        let id = thread.id;
        let wake_color = rgb(if self.state.options.light {
            0x155dfc
        } else {
            0x51a2ff
        });
        let wake = row()
            .id("wake-thread")
            .cursor_pointer()
            .flex_none()
            .font_weight(weight())
            .whitespace_nowrap()
            .hover(|s| s.underline())
            .h(px(16.))
            .text_color(self.fg())
            .child("Wake now")
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.activate(Act::Settle(id, false), window, cx);
                if this.selected == Some(id) {
                    this.focus_composer(window, cx);
                }
            }));
        row()
            .id("snoozed-banner")
            .w_full()
            .mb(px(6.))
            .px(px(10.))
            .py(px(6.))
            .gap(px(6.))
            .rounded(px(10.))
            .bg(self.surface())
            .border_1()
            .border_color(self.edge())
            .text_size(px(12.))
            .line_height(px(16.))
            .text_color(self.dim())
            .child(icon("alarm-clock").size(px(14.)).text_color(wake_color))
            .child(label)
            .child(InlineAction {
                button: wake,
                ring: self.inset_focus_ring(0.),
            })
    }

    fn draft_heading(
        &self,
        thread: &api::Thread,
        available: f32,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let name = self.project_name(thread.project);
        let viewport = unscale_px(window.viewport_size().width);
        let short = window.viewport_size().height <= px(448.);
        let (before, after) = self
            .localized("What should we build in {project}?")
            .split_once("{project}")
            .unwrap_or(("What should we build in", "?"));
        let (before, after) = (before.trim(), after.trim_end());
        // Measure the unwrapped heading even when its visible text is stacked
        // or hidden. T3 uses 30px type with -0.025em tracking on this line.
        let inline = thread.project.is_some() && viewport >= 1024. && {
            let mut style = window.text_style();
            style.font_family = self
                .preference(
                    "interface-font",
                    if cfg!(target_os = "macos") {
                        ".SystemUIFont"
                    } else {
                        "Inter Variable"
                    },
                )
                .to_owned()
                .into();
            let mut measure = |label: &str, weight| {
                if label.is_empty() {
                    return 0.;
                }
                style.font_weight = weight;
                let run = style.to_run(label.len());
                let line = window.text_system().shape_line(
                    label.replace(['\r', '\n'], " ").into(),
                    px(30.),
                    &[run],
                    None,
                );
                unscale_px(line.width)
                    - 0.75
                        * unicode_segmentation::UnicodeSegmentation::graphemes(label, true).count()
                            as f32
            };
            let total = measure(before, FontWeight::NORMAL)
                + 8.
                + measure(&name, weight())
                + measure(after, FontWeight::NORMAL);
            total <= available
        };
        let heading = col()
            .absolute()
            .bottom(relative(1.))
            .left_0()
            .right_0()
            .pb(px(16.))
            .items_center()
            .gap(px(8.))
            .text_center();
        let size = if viewport < 640. { 24. } else { 30. };
        let heading_text = |text: String| self.draft_heading_text(text, size, available);
        let project_hovered = self
            .hint
            .as_ref()
            .is_some_and(|hint| hint.trigger == "pick-project");
        let project = self
            .button_base("pick-project", Act::Menu(Menu::Projects), cx)
            .relative()
            .track_focus(&self.area_focus.navigation["pick-project"])
            .when(self.area_focus.keyboard_hint == Some("pick-project"), |s| {
                s.rounded(px(0.)).shadow(self.inset_focus_ring(0.))
            })
            .child(self.draft_picker.track(self.menu == Some(Menu::Projects)))
            .min_w_0()
            .max_w_full()
            .flex_shrink(1.)
            .h(px(24.))
            .px_0()
            .group("draft-project")
            .child(
                div()
                    .truncate()
                    .when(self.menu == Some(Menu::Projects) || project_hovered, |s| {
                        s.underline()
                    })
                    .group_hover("draft-project", |s| s.underline())
                    .child(if inline {
                        heading_text(name.clone())
                    } else {
                        self.desktop_label(name.clone())
                    }),
            );
        if self.triage_playbook(thread, cx).is_some() {
            let machine = self.desktop_host_name(cx);
            let version = self
                .state
                .triage_version
                .as_ref()
                .map(|v| format!("v{v}"))
                .unwrap_or_default();
            let command = self
                .button_base("triage-command", Act::CopyTriage, cx)
                .px_0()
                .h(px(24.))
                .gap(px(5.))
                .font_weight(FontWeight::NORMAL)
                .text_color(self.dim())
                .hover(|s| s.underline())
                .child("or run")
                .child(
                    div()
                        .font_family(self.code_font().to_owned())
                        .text_size(px(12.))
                        .child("g3code triage"),
                );
            return heading
                .child(
                    div()
                        .text_size(px(size))
                        .line_height(px(36.))
                        .child(heading_text("What went wrong?".into())),
                )
                .child(
                    row()
                        .max_w_full()
                        .min_w_0()
                        .gap(px(6.))
                        .h(px(24.))
                        .text_size(px(14.))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .font_weight(weight())
                                .child(self.desktop_label(machine)),
                        )
                        .child(div().text_color(self.dim()).child(version))
                        .child("·")
                        .child(self.with_hint(
                            command,
                            "triage-command",
                            "Copy command for a terminal".into(),
                            false,
                            cx,
                        )),
                );
        }
        let hero = if thread.project.is_some() {
            let project = self.with_hint(project, "pick-project", name, true, cx);
            let mut hero = if inline {
                heading.child(
                    row()
                        .h(px(36.))
                        .text_size(px(size))
                        .line_height(px(36.))
                        .when(!short, |s| s.child(heading_text(before.to_owned())))
                        .child(project.when(!short, |s| s.ml(px(8.))).h(px(36.)))
                        .when(!short, |s| s.child(heading_text(after.to_owned()))),
                )
            } else {
                heading
                    .when(!short, |s| {
                        s.child(
                            div()
                                .text_size(px(size))
                                .line_height(px(if viewport < 640. { 32. } else { 36. }))
                                .child(heading_text(self.tr("What should we build?").to_string())),
                        )
                    })
                    .child(project.text_size(px(16.)))
            };
            if self.state.scratch_workspace_root.is_some()
                && !(self.groups_enabled() && thread.group.is_some())
            {
                let shortcut = self.binding("chat.newWithoutProject");
                hero = hero.child(
                    self.button_base(
                        "without-project",
                        Act::Request(Request::Edit(thread.id, Edit::Move(None))),
                        cx,
                    )
                    .h(px(20.))
                    .my(px(2.))
                    .px_0()
                    .track_focus(&self.area_focus.navigation["without-project"])
                    .when(
                        self.area_focus.keyboard_hint == Some("without-project"),
                        |s| s.rounded(px(0.)).shadow(self.inset_focus_ring(0.)),
                    )
                    .text_color(self.dim())
                    .font_weight(FontWeight::NORMAL)
                    .hover(|s| s.underline())
                    .when(!shortcut.is_empty(), |button| {
                        self.with_hint(
                            button,
                            "without-project",
                            shortcuts::label(shortcut),
                            false,
                            cx,
                        )
                    })
                    .child(self.desktop_label(self.tr("or start without a project"))),
                );
            }
            hero
        } else {
            heading
                .child(
                    div()
                        .text_size(px(size))
                        .line_height(px(36.))
                        .child(heading_text(self.tr("What should we work on?").to_string())),
                )
                .child(project)
        };
        hero.when_some(
            thread.group.as_ref().filter(|_| self.groups_enabled()),
            |r, group| {
                r.child(
                    row()
                        .max_w_full()
                        .gap(px(6.))
                        .text_size(px(14.))
                        .line_height(px(20.))
                        .text_color(self.dim())
                        .child(icon("list-tree").size(px(14.)))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .child(format!("In group {}", group.name)),
                        ),
                )
            },
        )
    }
}

pub(super) fn inline_approval(q: &Question) -> bool {
    q.is_approval()
}
