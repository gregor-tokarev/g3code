mod drag;
mod hosts;
use hosts::Card;
pub(super) mod layout;
mod metadata;
mod navigation;
pub(super) mod selection;
pub(super) mod undo;
use super::*;
pub(super) use drag::ThreadDrag;
use layout::{Item, RowLayout};
pub(super) use metadata::ThreadHint;
pub(super) use navigation::SidebarRows;
use navigation::{Control, Row};
use unicode_normalization::UnicodeNormalization;
use unicode_segmentation::UnicodeSegmentation;

const INITIAL_SETTLED_ROWS: usize = 10;
const SETTLED_PAGE_SIZE: usize = 25;

pub(super) fn snooze_remaining(wake: Option<i64>) -> String {
    let Some(wake) = wake else {
        return "∞".into();
    };
    let now = now();
    if wake <= now {
        return "now".into();
    }
    let minutes = (wake / 60 - now / 60).max(1) as u64;
    match minutes {
        0..60 => format!("{minutes}m"),
        60..1440 => format!("{}h", minutes.div_ceil(60)),
        _ => format!("{}d", minutes.div_ceil(1440)),
    }
}

pub(super) fn badge_tint(tint: Rgba, muted: bool) -> Rgba {
    if !muted {
        return tint;
    }
    let gray = 0.2126 * tint.r + 0.7152 * tint.g + 0.0722 * tint.b;
    Rgba {
        r: gray,
        g: gray,
        b: gray,
        ..tint
    }
}

pub(super) fn project_color(index: usize, light: bool) -> Rgba {
    // Follow the projectIconColors.ts order, with shades 600 and 400.
    const COLORS: [(u32, u32); 18] = [
        (0x4a5565, 0x99a1af),
        (0xe7000b, 0xff6467),
        (0xf54900, 0xff8904),
        (0xe17100, 0xffb900),
        (0xd08700, 0xfdc700),
        (0x5ea500, 0x9ae600),
        (0x00a63e, 0x05df72),
        (0x009966, 0x00d492),
        (0x009689, 0x00d5be),
        (0x0092b8, 0x00d3f2),
        (0x0084d1, 0x00bcff),
        (0x155dfc, 0x51a2ff),
        (0x4f39f6, 0x7c86ff),
        (0x7f22fe, 0xa684ff),
        (0x9810fa, 0xc27aff),
        (0xc800de, 0xed6aff),
        (0xe60076, 0xfb64b6),
        (0xec003f, 0xff637e),
    ];
    let (day, night) = COLORS[index % COLORS.len()];
    rgb(if light { day } else { night })
}

pub(super) fn project_mark(name: &str) -> (String, usize) {
    let normalized: String = name.nfkc().collect();
    let name = normalized.trim();
    let seed = if name.is_empty() { "project" } else { name };
    let index = seed
        .to_lowercase()
        .chars()
        .fold(0, |i, c| (i * 31 + c as usize) % 18);
    static WORD: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"[\p{L}\p{N}][\p{L}\p{N}\p{M}\u{200d}]*").unwrap()
    });
    let mut words = WORD.find_iter(name).map(|m| m.as_str());
    let Some(first_word) = words.next() else {
        return ("PR".into(), index);
    };
    let mut glyphs = first_word.graphemes(true);
    let first = glyphs.next().unwrap_or("P");
    static SINGLE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"^[\p{scx=Han}\p{scx=Hiragana}\p{scx=Katakana}\p{scx=Hangul}]").unwrap()
    });
    if SINGLE.is_match(first) {
        return (first.to_owned(), index);
    }
    let second = glyphs
        .clone()
        .find(|g| g.chars().any(char::is_numeric))
        .or_else(|| words.last()?.graphemes(true).next())
        .or_else(|| glyphs.next_back())
        .unwrap_or(first);
    let mut mark = String::new();
    for glyph in [first, second] {
        mark.push_str(glyph.to_uppercase().graphemes(true).next().unwrap_or(glyph));
    }
    (mark, index)
}

// Save the trigger across the menu's own focus changes.
pub(super) struct SnoozeOrigin {
    pub(super) thread: Id,
    pub(super) clock: FocusHandle,
    bounds: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
    hovering: bool,
    left_control: bool,
}

impl Workspace {
    pub(super) fn snooze_action_ring(&self) -> Vec<BoxShadow> {
        let mut ring = self.inset_focus_ring(1.);
        if let Some(accent) = ring.first_mut() {
            accent.color.a *= 0.55;
        }
        ring
    }

    fn open_clock_menu(
        &mut self,
        id: Id,
        bounds: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.act(Act::Menu(Menu::Snooze(id)), window, cx);
        self.menu_anchor = bounds.get().bottom_left() + point(px(0.), px(4.));
        if window.last_input_was_keyboard() {
            self.cursor = 0;
            self.menu_navigated = true;
        }
        self.custom_snooze.origin = Some(SnoozeOrigin {
            thread: id,
            clock: self
                .area_focus
                .rows
                .control(id, Control::Snooze)
                .cloned()
                .unwrap_or_else(|| cx.focus_handle().tab_stop(true)),
            hovering: bounds.get().contains(&window.mouse_position()),
            left_control: false,
            bounds,
        });
    }

    // The menu intercepts normal hover events. Watch pointer motion in the
    // capture phase only for the clock that opened it.
    fn clock_anchor(
        bounds: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
        watch: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let track = watch.then(|| {
            cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                this.snooze_pointer(event.position, cx);
            })
        });
        canvas(
            move |b, _, _| bounds.set(b),
            move |_, _, window, _| {
                if let Some(track) = track {
                    window.on_mouse_event(move |e: &MouseMoveEvent, phase, w, cx| {
                        if phase == DispatchPhase::Capture {
                            track(e, w, cx);
                        }
                    });
                }
            },
        )
        .absolute()
        .inset_0()
    }

    fn snooze_pointer(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(origin) = self.custom_snooze.origin.as_mut() else {
            return;
        };
        let id = origin.thread;
        let open = self.menu == Some(Menu::Snooze(id));
        if !open && !origin.hovering {
            return;
        }
        let hovering = origin.bounds.get().contains(&position);
        if hovering == origin.hovering {
            return;
        }
        origin.hovering = hovering;
        origin.left_control = !open && !hovering;
        if hovering {
            self.start_hover_hint(format!("thread-control-snooze-{id}").into(), cx);
        } else {
            self.clear_clock_hint();
        }
        cx.notify();
    }

    fn clear_clock_hint(&mut self) {
        if self
            .hint
            .as_ref()
            .is_some_and(|h| h.trigger.starts_with("thread-control-snooze-"))
        {
            self.hint = None;
        }
    }

    pub(super) fn restore_clock_hint(&mut self, window: &Window, cx: &mut Context<Self>) {
        if let Some(origin) = self.custom_snooze.origin.as_mut() {
            origin.hovering = origin.bounds.get().contains(&window.mouse_position());
            if origin.hovering {
                let id = origin.thread;
                self.start_hover_hint(format!("thread-control-snooze-{id}").into(), cx);
            }
        }
    }

    pub(super) fn move_snooze_focus(
        &mut self,
        id: Id,
        backward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.clear_clock_hint();
        // The open menu sits between its trigger and Settle in tab order.
        let kind = if backward {
            Control::Snooze
        } else {
            Control::Settle
        };
        if let Some(control) = self
            .area_focus
            .rows
            .control(id, kind)
            .filter(|h| h.is_rendered(window))
        {
            control.focus(window, cx);
            if backward {
                self.start_hover_hint(format!("thread-control-snooze-{id}").into(), cx);
            } else if let Some(origin) = &mut self.custom_snooze.origin {
                origin.left_control = true;
            }
        } else {
            self.focus_thread_title(id, false, window, cx);
        }
        cx.notify();
    }

    pub(super) fn finish_rename(&mut self, apply: bool, cx: &mut Context<Self>) {
        let Some((id, _)) = self.renaming.take() else {
            return;
        };
        let name = self.rename_input.read(cx).value().trim().to_owned();
        if apply
            && !name.is_empty()
            && self
                .state
                .threads
                .iter()
                .any(|t| t.id == id && t.title != name)
        {
            self.request(Request::Edit(id, Edit::Rename(name)));
        }
        cx.notify();
    }
    pub(super) fn rename_box(&self, header: bool) -> Stateful<Div> {
        row()
            .id("rename-input")
            .min_w_0()
            .h(px(20.))
            .rounded(px(4.))
            .border_1()
            .border_color(if header {
                self.scheme_color(
                    "accent",
                    rgb(if self.state.options.light {
                        0x1b4ed8
                    } else {
                        0x346bf1
                    }),
                )
            } else {
                self.fg()
            })
            .bg(self.bg())
            .overflow_hidden()
            .child(
                div()
                    .mx(px(if header { -11. } else { -7. }))
                    .flex_1()
                    .child(
                        Input::new(&self.rename_input)
                            .aria_label(self.tr("Thread title"))
                            .appearance(false)
                            .bordered(false)
                            .font_weight(weight())
                            .h(px(20.))
                            .w_full(),
                    ),
            )
            .on_click(|_, _, cx| cx.stop_propagation())
    }
    fn click_thread(
        &mut self,
        id: Id,
        event: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.extend_thread_selection(id, event.modifiers()) {
            self.focus_thread_title(id, false, window, cx);
            self.thread_hint.clear();
            cx.notify();
            return;
        }
        let keyboard_row = self.thread_selection.keyboard_row == Some(id);
        self.thread_selection.clear();
        let already_open =
            self.selected == Some(id) && self.inbox.is_none() && self.workflows.is_none();
        if already_open && event.click_count() == 2 && !event.modifiers().modified() {
            self.act(Act::Rename(id, false), window, cx);
        } else if !already_open || self.sidebar_drawer {
            self.act(Act::Open(id), window, cx);
        } else {
            self.thread_hint.clear();
            cx.notify();
        }
        if self.thread_has_focus(id, window) {
            if already_open && keyboard_row {
                self.thread_selection.keyboard_row = Some(id);
            } else if matches!(event, ClickEvent::Mouse(_)) {
                self.thread_selection.pointer_focus = Some(id);
            }
        }
    }
    pub(super) fn project_badge(&self, project: Option<Id>) -> Div {
        self.project_badge_at(project, 14.)
    }

    pub(super) fn project_badge_at(&self, project: Option<Id>, size: f32) -> Div {
        self.badge_variant(project, size, false)
    }

    pub(super) fn badge_variant(&self, project: Option<Id>, size: f32, muted: bool) -> Div {
        let scale = size / 14.;
        let badge = row().size(px(size)).justify_center().flex_none();
        let Some(id) = project.filter(|id| !id.is_nil()) else {
            if let Some(custom) = self.project_badge_override(Id::nil(), size, muted) {
                return custom;
            }
            return badge.child(
                icon("message-square-dashed")
                    .size(px(size))
                    .text_color(self.dim()),
            );
        };
        if let Some(custom) = self.project_badge_override(id, size, muted) {
            return custom;
        }
        if let Some(icon) = self
            .state
            .projects
            .iter()
            .find(|p| p.id == id)
            .and_then(|p| p.badge.as_ref())
        {
            return badge
                .rounded(px(3.))
                .bg(badge_tint(rgb(icon.background), muted))
                .text_color(rgb(0xffffff))
                .text_size(px(scale
                    * if icon.initials.chars().count() > 1 {
                        6.
                    } else {
                        7.
                    }))
                .line_height(px(10.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(icon.initials.clone());
        }
        let name = self.project_name(Some(id));
        let (mark, index) = project_mark(&name);
        let tint = badge_tint(project_color(index, self.state.options.light), muted);
        self.project_monogram(&mark, size, tint)
    }

    fn terminal_tint(&self) -> Rgba {
        if self.state.options.light {
            rgb(0x0d9488)
        } else {
            rgb(0x5eead4).opacity(0.9)
        }
    }
    fn running_agent_badge(
        &self,
        key: &str,
        count: usize,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        if count == 0 {
            return None;
        }
        let noun = if count == 1 { "subagent" } else { "subagents" };
        let label = format!("{count} {noun} running");
        let trigger = format!("running-subagents-{key}");
        Some(
            self.with_hint(
                row()
                    .id(trigger.clone())
                    .flex_none()
                    .gap(px(4.))
                    .aria_label(label.clone())
                    .child(icon("bot").size(px(14.)).text_color(self.dim()))
                    .child(count.to_string()),
                trigger,
                label,
                true,
                cx,
            ),
        )
    }
    fn terminal_status(&self, thread: Id, cx: &Context<Self>) -> Option<Stateful<Div>> {
        let mut active = self
            .consoles
            .iter()
            .filter(|c| c.thread == thread && c.process.is_some());
        let id = active.next()?.id;
        let count = 1 + active.count();
        let noun = if count == 1 { "process" } else { "processes" };
        let label = format!("{count} terminal {noun} running. Open terminal");
        let opacity = if now() % 2 == 0 { 1. } else { 0.5 };
        let trigger = format!("running-terminal-{thread}");
        Some(
            self.with_hint(
                row()
                    .id(trigger.clone())
                    .size(px(14.))
                    .flex_none()
                    .cursor_pointer()
                    .aria_label(label.clone())
                    .hover(|s| s.opacity(0.8))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, w, cx| {
                        cx.stop_propagation();
                        this.reveal_terminal(thread, id, w, cx)
                    }))
                    .child(
                        icon("terminal")
                            .size(px(14.))
                            .text_color(self.terminal_tint().opacity(opacity)),
                    ),
                trigger,
                label,
                true,
                cx,
            ),
        )
    }
    pub(super) fn draft_preview(&self, t: &Thread) -> Option<String> {
        let text = self
            .drafts
            .get(&t.id)
            .map_or(t.draft.as_str(), |d| &d.text)
            .trim();
        let files = self.attachments.get(&t.id).unwrap_or(&t.draft_files);
        if let Some(line) = text.lines().next() {
            let mut label = api::prompt_label(line);
            if label.contains("](/") || label.contains("model:") {
                let input =
                    self.mention_tokens(kit::component::input::InputContent::new(label.clone()));
                for span in input.tokens().iter().rev() {
                    label.replace_range(span.range(), span.token().label());
                }
            }
            if label.contains("](") {
                for (_, path) in composer::reference::attached_paths(&t.cwd, files) {
                    if let Some(name) = path.file_name() {
                        let marker = composer::reference::mention(path);
                        if label.contains(&marker) {
                            label = label.replace(&marker, &name.to_string_lossy());
                        }
                    }
                }
            }
            return Some(label);
        }
        match files.len() {
            0 if !t.linked_pulls.is_empty() => Some(t.linked_pulls[0].title.clone()),
            0 => self
                .consoles
                .iter()
                .any(|c| c.thread == t.id)
                .then(|| "Terminal 1".into()),
            1 => Some("1 attachment".into()),
            n => Some(format!("{n} attachments")),
        }
    }

    fn pointer_thread_menu(&mut self, id: Id, window: &mut Window, cx: &mut Context<Self>) {
        // Keys used inside a native menu don't turn a right-click into
        // keyboard focus on the underlying row. Keep it as the arrow anchor.
        if self.thread_selection.keyboard_row != Some(id) || !self.thread_has_focus(id, window) {
            self.thread_selection.pointer_focus = Some(id);
            self.thread_selection.keyboard_row = None;
        }
        self.act(Act::Menu(Menu::Thread(id)), window, cx);
    }

    pub(super) fn sidebar_hover(&self) -> Rgba {
        self.scheme_color(
            "sidebarRowHover",
            if self.state.options.light {
                self.bg()
            } else {
                self.fg().opacity(0.08)
            },
        )
    }

    fn sidebar_surface(
        &self,
        card: Stateful<Div>,
        id: Id,
        active: bool,
        unsent: bool,
        hovered: bool,
    ) -> Stateful<Div> {
        let light = self.state.options.light;
        let warning = self.scheme_color("warning", rgb(0xfe9a00));
        let hover = if unsent {
            warning.opacity(0.08)
        } else {
            self.sidebar_hover()
        };
        if let Some(d) = self.dragging_thread() {
            if d.swept(id) {
                return card.bg(self.sidebar_hover());
            }
            if d.moving() && d.id == id {
                return card.bg(if light {
                    self.surface()
                } else if active {
                    rgb(0x1d1d1d)
                } else if unsent {
                    rgba(0x30291feb)
                } else {
                    rgba(0x343434e8)
                });
            }
        }
        if active || self.thread_selection.contains(id) {
            // The selected surface stays in place while its actions are hovered.
            let fill = if light {
                self.surface()
            } else {
                rgb(if self.sidebar_drawer {
                    0x2c2c2c
                } else {
                    0x1e1e1e
                })
            };
            let background = if active {
                self.scheme_color(
                    "sidebarRowActive",
                    self.scheme_color("sidebar-selected", fill),
                )
            } else {
                self.scheme_color(
                    "sidebarRowSelected",
                    if light {
                        self.surface()
                    } else {
                        self.fg().opacity(0.07)
                    },
                )
            };
            return card.bg(background).when(light, |s| {
                s.shadow(vec![BoxShadow {
                    inset: true,
                    color: self.edge().opacity(0.7).into(),
                    offset: Point::default(),
                    blur_radius: px(0.),
                    spread_radius: px(1.),
                }])
            });
        }
        card.when(unsent, |s| s.bg(warning.opacity(0.04)))
            .when(hovered, |s| s.bg(hover))
            .hover(move |s| s.bg(hover))
    }

    fn sidebar_card(
        &self,
        card: Card<'_>,
        layout: &RowLayout,
        pointer_row: Option<Id>,
        mut rows: Option<&mut SidebarRows>,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let Card {
            owner,
            thread: t,
            host,
        } = card;
        let id = t.id;
        let remote = host.is_some();
        let (agents, waiting_child) = rows
            .as_ref()
            .and_then(|rows| rows.subagents.get(&card.row()))
            .copied()
            .unwrap_or_default();
        let mut control = |kind| {
            rows.as_deref_mut()
                .filter(|_| !remote)
                .map(|rows| rows.button(id, kind, self, cx))
        };
        let preparing = owner.setting_up.get(&id);
        let draft = card.draft();
        let hovered = !remote && (pointer_row == Some(id) || self.thread_hint.current == Some(id));
        let active = card.selected() && self.inbox.is_none();
        let follow_up = !active && !t.unsent && owner.sidebar_has_draft(t);
        let pen = self.scheme_color(
            "warning-foreground",
            rgb(if self.state.options.light {
                0xbb4d00
            } else {
                0xffb900
            }),
        );
        let drag = self.dragging_thread().filter(|_| !remote);
        let moving = drag.filter(|d| d.moving() && d.id == id);
        let swept = drag.is_some_and(|d| d.swept(id));
        let preview = moving.is_some() || swept;
        let verb = moving.and_then(ThreadDrag::verb).or_else(|| {
            swept.then_some(match t.section {
                Section::Settled => ("undo-2", "Un-settle"),
                Section::Snoozed => ("alarm-clock-off", "Wake"),
                _ => ("circle-check", "Settle"),
            })
        });
        let key = host.map_or_else(|| id.to_string(), |h| format!("{}-{id}", h.as_u64()));
        let group = SharedString::from(format!("card-{key}"));
        let draft_mark = |dimmed: bool| {
            self.with_hint(
                row()
                    .id(format!("unsent-{key}"))
                    .flex_none()
                    .aria_label(self.tr("Unsent draft"))
                    .child(
                        icon("square-pen")
                            .size(px(12.))
                            .text_color(if dimmed && self.thread_hint.current != Some(id) {
                                self.dim()
                            } else {
                                pen
                            })
                            .group_hover(group.clone(), move |s| s.text_color(pen)),
                    ),
                format!("thread-control-pen-{key}"),
                self.tr("Unsent draft").to_string(),
                true,
                cx,
            )
        };
        let question = owner
            .questions
            .get(&id)
            .or_else(|| waiting_child.and_then(|child| owner.questions.get(&child)));
        let age = (now() - t.settled_at.unwrap_or(t.updated)).max(0);
        let when = if t.running && age < 60 {
            format!("{age}s")
        } else if age < 60 {
            self.tr("now").to_string()
        } else if age < 3600 {
            format!("{}m", age / 60)
        } else if age < 86400 {
            format!("{}h", age / 3600)
        } else {
            format!("{}d", age / 86400)
        };
        let secondary = if self.state.options.light {
            self.dim()
        } else {
            self.text_contrast(rgb(0x8f8f8f))
        };
        let pin_focus = (t.section == Section::Pinned || t.underlying_section() == Section::Pinned)
            .then(|| control(Control::Unpin))
            .flatten();
        let pin_active = pin_focus.as_ref().is_some_and(|h| h.is_focused(window));
        let pin = || {
            if remote {
                return row()
                    .id(format!("host-pin-{key}"))
                    .child(icon("pin").size(px(12.)));
            }
            let action = if self.pref_on("confirm-unpin", false) {
                Act::Menu(Menu::ConfirmOrganize(id, Section::Active))
            } else {
                Act::Request(Request::Edit(id, Edit::Unpin))
            };
            self.with_hint(
                self.button_base(format!("unpin-{id}"), action, cx)
                    .aria_label(self.tr("Unpin thread"))
                    .group("unpin-thread")
                    .relative()
                    .size(px(12.))
                    .p_0()
                    .when_some(pin_focus.as_ref(), |s, h| {
                        s.track_focus(h)
                            .rounded(px(4.))
                            .focus_visible(|s| s.shadow(self.snooze_action_ring()))
                    })
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        icon("pin")
                            .size(px(12.))
                            .when(pin_active, |s| s.invisible())
                            .group_hover("unpin-thread", |s| s.invisible()),
                    )
                    .child(
                        icon("pin-off")
                            .size(px(12.))
                            .absolute()
                            .inset_0()
                            .text_color(self.fg())
                            .invisible()
                            .when(pin_active, |s| s.visible())
                            .group_hover("unpin-thread", |s| s.visible()),
                    ),
                format!("thread-control-unpin-{id}"),
                self.tr("Unpin thread").to_string(),
                true,
                cx,
            )
        };
        if matches!(t.section, Section::Settled | Section::Snoozed) {
            if let Some(host) = host {
                return self.compact_host_card(card, host, when, cx);
            }
            let restore = control(Control::Restore);
            let restoring = restore.as_ref().is_some_and(|h| h.is_focused(window));
            let editing = self.renaming == Some((id, false));
            let focused = moving.is_some()
                || (drag.is_none() && self.thread_has_focus(id, window))
                || restoring
                || pin_active
                || self.menu == Some(Menu::Thread(id))
                || editing;
            let snoozed = t.section == Section::Snoozed;
            let highlighted = focused || hovered;
            let wake_color = rgb(if self.state.options.light {
                0x155dfc
            } else {
                0x51a2ff
            });
            return col()
                .id(format!("settled-{id}"))
                .group(group.clone())
                .w_full()
                .flex_none()
                .h(px(36.))
                .px(px(10.))
                .rounded(px(6.))
                .justify_center()
                .map(|s| self.sidebar_surface(s, id, active, follow_up, hovered))
                .cursor_pointer()
                .when(!draft, |r| self.with_thread_hint(r, t, window, cx))
                .on_click(
                    cx.listener(move |this, event, w, cx| this.click_thread(id, event, w, cx)),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, _, w, cx| this.pointer_thread_menu(id, w, cx)),
                )
                .child(
                    row()
                        .w_full()
                        .gap(px(10.))
                        .text_color(if active || highlighted {
                            self.fg()
                        } else {
                            secondary
                        })
                        .child(if (snoozed && active) || focused {
                            self.project_badge_at(t.project, 16.)
                        } else {
                            div()
                                .relative()
                                .flex_none()
                                .size(px(16.))
                                .child(
                                    self.badge_variant(t.project, 16., true)
                                        .opacity(0.4)
                                        .group_hover(group.clone(), |s| s.invisible()),
                                )
                                .child(
                                    self.project_badge_at(t.project, 16.)
                                        .absolute()
                                        .inset_0()
                                        .invisible()
                                        .group_hover(group.clone(), |s| s.visible()),
                                )
                        })
                        .when(follow_up, |r| r.child(draft_mark(!snoozed && !focused)))
                        .when(editing, |r| {
                            r.child(self.rename_box(false).flex_1().mx(px(-4.)))
                        })
                        .when(!editing, |r| {
                            r.child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .font_weight(if active { weight() } else { FontWeight::NORMAL })
                                    .group_hover(group.clone(), |s| s.text_color(self.fg()))
                                    .child(t.title.clone()),
                            )
                        })
                        .children(self.terminal_status(id, cx).map(|s| s.mr(px(16.))))
                        .when(snoozed && t.underlying_section() == Section::Pinned, |r| {
                            r.child(row().text_color(self.dim()).child(pin()))
                        })
                        .when_some(verb, |r, (glyph, label)| {
                            r.child(self.drag_badge(glyph, label, swept))
                        })
                        .when(!preview, |r| {
                            r.child(
                                row()
                                    .relative()
                                    .flex_none()
                                    .min_w(px(32.))
                                    .h(px(24.))
                                    .justify_end()
                                    .child(
                                        row()
                                            .text_size(px(12.))
                                            .gap(px(4.))
                                            .text_color(if snoozed {
                                                wake_color
                                            } else {
                                                secondary
                                            })
                                            .group_hover(group.clone(), |s| s.invisible())
                                            .when(hovered, |s| s.invisible())
                                            .when(snoozed, |r| {
                                                r.child(
                                                    icon("alarm-clock")
                                                        .size(px(12.))
                                                        .text_color(wake_color),
                                                )
                                            })
                                            .child(if snoozed {
                                                snooze_remaining(t.wake)
                                            } else {
                                                when
                                            }),
                                    )
                                    .child(
                                        self.button_base(
                                            format!("unsettle-{id}"),
                                            Act::Settle(id, false),
                                            cx,
                                        )
                                        .group("restore-thread")
                                        .when_some(restore.as_ref(), |s, h| {
                                            s.track_focus(h).focus_visible(|s| {
                                                s.shadow(self.snooze_action_ring())
                                            })
                                        })
                                        .w(px(if snoozed { 24. } else { 26. }))
                                        .h(px(24.))
                                        .p_0()
                                        .text_color(self.dim())
                                        .hover(|s| s.text_color(self.fg()))
                                        .when(!hovered && !restoring, |s| {
                                            s.opacity(0.).group_hover(group, |s| s.opacity(1.))
                                        })
                                        .aria_label(self.tr(if snoozed {
                                            "Wake thread now"
                                        } else {
                                            "Un-settle thread"
                                        }))
                                        .child(
                                            icon(if snoozed {
                                                "alarm-clock-off"
                                            } else {
                                                "undo-2"
                                            })
                                            .size(px(if snoozed { 12. } else { 14. }))
                                            .text_color(self.dim())
                                            .group_hover("restore-thread", |s| {
                                                s.text_color(self.fg())
                                            }),
                                        )
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |this, e, w, cx| {
                                                this.press_thread(id, e, true, cx);
                                                this.focus_thread_title(id, false, w, cx);
                                                cx.stop_propagation();
                                            }),
                                        )
                                        .when(!snoozed, |button| {
                                            self.with_hint(
                                                button,
                                                format!("thread-control-restore-{id}"),
                                                self.tr("Un-settle thread").to_string(),
                                                true,
                                                cx,
                                            )
                                        })
                                        .absolute()
                                        .right(px(-4.)),
                                    ),
                            )
                        }),
                );
        }
        let unread = owner.pref_on(&format!("unread.{id}"), false);
        let recede = !active && !draft && question.is_none() && (!unread || t.running);
        let snooze_open = !remote && self.menu == Some(Menu::Snooze(id));
        let origin = self
            .custom_snooze
            .origin
            .as_ref()
            .filter(|o| o.thread == id);
        let clock_focus = (!draft).then(|| control(Control::Snooze)).flatten();
        let settle = (!draft).then(|| control(Control::Settle)).flatten();
        let focused = clock_focus
            .iter()
            .chain(settle.iter())
            .any(|h| h.is_focused(window));
        let row_focus = !remote && self.thread_focus_visible(id, window);
        let clock_hover =
            origin.is_some_and(|o| o.hovering) && (snooze_open || focused || row_focus);
        // Reserve the full action width during layout. A paint-only hover would
        // leave a long project label underneath the clock and Settle button.
        let discard_focus = (draft || follow_up)
            .then(|| control(Control::Discard))
            .flatten();
        let discard_focused = discard_focus.as_ref().is_some_and(|h| h.is_focused(window));
        let show_controls = snooze_open || focused || clock_hover || hovered || discard_focused;
        let pinned = t.section == Section::Pinned
            && moving.is_none_or(|d| d.target == Some(Section::Pinned));
        let after_mark = pinned && layout.lines[0].first() == Some(&Item::Mark);
        let marks = (draft || follow_up || (pinned && !after_mark)).then(|| {
            row()
                .gap(px(6.))
                .flex_none()
                .when(follow_up, |r| r.child(draft_mark(false)))
                .when(draft, |r| {
                    r.child(icon("square-pen").size(px(12.)).text_color(pen))
                })
                .when(pinned && !after_mark, |r| r.child(pin()))
        });
        let result = unread && !show_controls && !draft && !t.running && preparing.is_none();
        let status = if preview {
            row()
                .h(px(16.))
                .flex_none()
                .children(verb.map(|(glyph, label)| self.drag_badge(glyph, label, false)))
        } else if question.is_some() || t.running || preparing.is_some() || result {
            let light = self.state.options.light;
            let (glyph, label, color) = match question {
                Some(q) if chat::inline_approval(q) => (
                    "shield-question-mark",
                    self.localized("Approval").to_owned(),
                    rgb(if light { 0xbb4d00 } else { 0xffb900 }),
                ),
                Some(_) => (
                    "message-circle-question-mark",
                    self.localized("Input").to_owned(),
                    rgb(if light { 0x4f39f6 } else { 0xa3b3ff }),
                ),
                None if result && t.last_error == Some(true) => (
                    "circle-alert",
                    self.localized("Failed").to_owned(),
                    rgb(if light { 0xe7000b } else { 0xfb414a }),
                ),
                None if result => (
                    "circle-check",
                    self.localized("Done").to_owned(),
                    rgb(if light { 0x008236 } else { 0x05df72 }),
                ),
                None => (
                    "circle-dashed",
                    preparing.map_or_else(
                        || format!("Working {when}"),
                        |job| format!("Setting up {}s", job.started.elapsed().as_secs()),
                    ),
                    rgb(0x51a2ff),
                ),
            };
            row()
                .flex_none()
                .gap(px(4.))
                .font_weight(weight())
                .text_color(color)
                .child(icon(glyph).size(px(16.)).text_color(color))
                .child(label)
        } else if remote {
            row().flex_none().when(
                !draft && !layout.lines[layout::HIDDEN].contains(&Item::Time),
                |r| r.child(when),
            )
        } else {
            let discard = || {
                self.with_hint(
                    self.button_base(format!("discard-draft-{id}"), Act::DiscardDraft(id), cx)
                        .group("discard-draft")
                        .when_some(discard_focus.as_ref(), |r, h| {
                            r.track_focus(h)
                                .focus_visible(|s| s.shadow(self.snooze_action_ring()))
                        })
                        .aria_label(self.tr("Discard draft"))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .h(px(if draft { 12. } else { 24. }))
                        .px(px(if draft { 4. } else { 6. }))
                        .child(
                            icon("x")
                                .size(px(if draft { 12. } else { 14. }))
                                .text_color(self.dim())
                                .group_hover("discard-draft", |s| s.text_color(self.fg())),
                        ),
                    if discard_focused {
                        "thread-control-discard".to_owned()
                    } else {
                        format!("thread-control-discard-{id}")
                    },
                    self.localized("Discard draft").to_owned(),
                    true,
                    cx,
                )
            };
            let action_width = if follow_up { 110. } else { 84. };
            row()
                .relative()
                .justify_end()
                .flex_none()
                .w(px(if draft {
                    20.
                } else if show_controls {
                    action_width
                } else {
                    36.
                }))
                .h(px(16.))
                .when(
                    !draft && !show_controls && !layout.lines[layout::HIDDEN].contains(&Item::Time),
                    |r| {
                        r.child(
                            div()
                                .group_hover(group.clone(), |s| s.invisible())
                                .child(when),
                        )
                    },
                )
                .child(
                    row()
                        .absolute()
                        .right(px(if draft { 0. } else { -4. }))
                        // A hidden parent drops its children from GPUI's Tab order.
                        .when(!show_controls, |r| {
                            r.opacity(0.).group_hover(group.clone(), |s| s.opacity(1.))
                        })
                        .when(draft || follow_up, |r| r.child(discard()))
                        .when(!draft, |r| {
                            let bounds = origin.map(|o| o.bounds.clone()).unwrap_or_default();
                            let keyboard_bounds = bounds.clone();
                            let clock = row()
                                .id(format!("snooze-{id}"))
                                .group("snooze-thread")
                                .when_some(clock_focus.as_ref(), |r, focus| {
                                    r.track_focus(focus)
                                        .rounded(px(6.))
                                        .focus_visible(|s| s.shadow(self.snooze_action_ring()))
                                })
                                .relative()
                                .w(px(24.))
                                .h(px(20.))
                                .justify_center()
                                .cursor_pointer()
                                .aria_label(self.tr("Snooze thread"))
                                .on_key_down(cx.listener(move |this, e: &KeyDownEvent, w, cx| {
                                    if e.keystroke.key == "down"
                                        && !e.keystroke.modifiers.modified()
                                    {
                                        cx.stop_propagation();
                                        w.prevent_default();
                                        this.open_clock_menu(id, keyboard_bounds.clone(), w, cx);
                                    }
                                }))
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .child(Self::clock_anchor(
                                    bounds.clone(),
                                    snooze_open || clock_hover,
                                    cx,
                                ))
                                .child(
                                    icon("clock")
                                        .size(px(12.))
                                        .text_color(if clock_hover {
                                            self.fg()
                                        } else {
                                            self.dim()
                                        })
                                        .group_hover("snooze-thread", |s| s.text_color(self.fg())),
                                )
                                .on_click(cx.listener(move |this, _, w, cx| {
                                    cx.stop_propagation();
                                    this.open_clock_menu(id, bounds.clone(), w, cx);
                                }));
                            r.child(self.with_hint(
                                clock,
                                format!("thread-control-snooze-{id}"),
                                self.localized("Snooze thread").to_owned(),
                                true,
                                cx,
                            ))
                            .child(
                                self.with_hint(
                                    self.button_base(
                                        format!("end-{id}"),
                                        Act::Settle(id, true),
                                        cx,
                                    )
                                    .group("end-thread")
                                    .when_some(settle.as_ref(), |r, focus| {
                                        r.track_focus(focus)
                                            .focus_visible(|s| s.shadow(self.snooze_action_ring()))
                                    })
                                    .aria_label(self.tr("Settle thread"))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, e, _, cx| {
                                            this.press_thread(id, e, true, cx);
                                            cx.stop_propagation();
                                        }),
                                    )
                                    .h(px(20.))
                                    .px(px(6.))
                                    .gap(px(4.))
                                    .text_size(px(12.))
                                    .font_weight(FontWeight::NORMAL)
                                    .text_color(self.dim())
                                    .hover(|s| s.text_color(self.fg()))
                                    .child(
                                        icon("check")
                                            .size(px(14.))
                                            .text_color(self.dim())
                                            .group_hover("end-thread", |s| s.text_color(self.fg())),
                                    )
                                    .child(self.tr("Settle")),
                                    format!("thread-control-restore-settle-{id}"),
                                    self.localized("Settle thread").to_owned(),
                                    true,
                                    cx,
                                ),
                            )
                        }),
                )
        };
        let mut title = if let Some(job) = preparing {
            job.title.clone()
        } else if draft {
            self.selected_draft_preview
                .as_ref()
                .filter(|(selected, _)| *selected == id && active)
                .map(|(_, preview)| preview.clone())
                .or_else(|| owner.draft_preview(t))
                .unwrap_or_default()
        } else {
            t.title.clone()
        };
        if title.is_empty() {
            title = if owner.consoles.iter().any(|c| c.thread == id) {
                "Terminal 1".into()
            } else {
                self.localized("Attachments").to_owned()
            };
        }
        let machine = owner.desktop_host_name(cx);
        col()
            .id(format!("thread-{key}"))
            .group(group.clone())
            .w_full()
            .min_h(px(if draft {
                layout.draft_height()
            } else if layout.fixed {
                78.
            } else {
                34.
            }))
            .flex_none()
            .px(px(10.))
            .pt(px(if draft { 8. } else { 10. }))
            .pb(px(8.))
            .rounded(px(6.))
            .cursor_pointer()
            .map(|s| {
                if let Some(host) = host {
                    let warning = self.scheme_color("warning", rgb(0xfe9a00));
                    let s = s
                        .when(draft || follow_up, |s| s.bg(warning.opacity(0.04)))
                        .hover(|s| {
                            s.bg(if draft || follow_up {
                                warning.opacity(0.08)
                            } else {
                                self.sidebar_hover()
                            })
                        });
                    self.host_card_target(s, host, t, &machine, cx)
                } else {
                    self.sidebar_surface(s, id, active, draft || follow_up, clock_hover || hovered)
                        .when(!draft, |r| self.with_thread_hint(r, t, window, cx))
                        .on_click(cx.listener(move |this, event, w, cx| {
                            this.click_thread(id, event, w, cx)
                        }))
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |this, _, w, cx| this.pointer_thread_menu(id, w, cx)),
                        )
                }
            })
            .child({
                // The draft block uses a fixed two-line arrangement even when
                // the user customizes the layout of existing conversations.
                let draft_layout;
                let layout = if draft {
                    draft_layout = RowLayout::default();
                    &draft_layout
                } else {
                    layout
                };
                let mut status = Some(status);
                layout.draw_card(secondary, marks, draft, |item| match item {
                    Item::Mark if after_mark => Some(
                        row()
                            .gap(px(6.))
                            .flex_none()
                            .child(owner.project_badge_at(t.project, 16.))
                            .child(pin())
                            .into_any_element(),
                    ),
                    Item::Mark => Some(owner.project_badge_at(t.project, 16.).into_any_element()),
                    Item::Project => Some(
                        div()
                            .min_w_0()
                            .when(draft, |r| r.font_weight(weight()))
                            .truncate()
                            .child(
                                t.project
                                    .map_or_else(
                                        || owner.scratch_project_name(),
                                        |id| owner.group_label(id),
                                    )
                                    .to_owned(),
                            )
                            .into_any_element(),
                    ),
                    Item::Time => status.take().map(IntoElement::into_any_element),
                    Item::Title if !remote && self.renaming == Some((id, false)) => {
                        Some(self.rename_box(false).flex_1().into_any_element())
                    }
                    Item::Title => Some(
                        layout
                            .title(
                                std::mem::take(&mut title),
                                if draft {
                                    self.fg().opacity(0.90)
                                } else if recede
                                    && moving.is_none()
                                    && !row_focus
                                    && !clock_hover
                                    && !hovered
                                {
                                    self.fg().opacity(0.75)
                                } else {
                                    self.fg()
                                },
                            )
                            .when(recede, |r| r.font_weight(FontWeight::NORMAL))
                            .into_any_element(),
                    ),
                    Item::Host if !draft || remote => Some(
                        layout
                            .label(item, owner.machine_glyph(), machine.clone())
                            .when(!t.labels.is_empty(), |r| {
                                r.child(div().truncate().child(t.labels.join(", ")))
                            })
                            .into_any_element(),
                    ),
                    Item::Branch if t.has_checkout_selection() => owner
                        .checkout_branches
                        .get(&t.cwd)
                        .filter(|b| !b.is_empty())
                        .map(|branch| {
                            layout
                                .label(item, "git-branch", branch.clone())
                                .into_any_element()
                        }),
                    Item::Terminals if !draft && remote => owner
                        .consoles
                        .iter()
                        .any(|c| c.thread == id && c.process.is_some())
                        .then(|| {
                            icon("terminal")
                                .size(px(14.))
                                .text_color(self.terminal_tint())
                                .into_any_element()
                        }),
                    Item::Terminals if !draft => self
                        .terminal_status(id, cx)
                        .map(IntoElement::into_any_element),
                    Item::Subagents if !draft => self
                        .running_agent_badge(&key, agents, cx)
                        .map(IntoElement::into_any_element),
                    Item::Pull if !draft => (if owner.selected == Some(id) {
                        owner.current_pull()
                    } else {
                        t.linked_pulls.first()
                    })
                    .map(|pull| {
                        let (glyph, color) = linked::indicator(pull);
                        row()
                            .gap(px(3.))
                            .flex_none()
                            .text_color(color)
                            .child(icon(glyph).size(px(12.)).text_color(color))
                            .child(pull.number.to_string())
                            .into_any_element()
                    }),
                    Item::Provider if !draft => Some(
                        provider_icon(owner.driver_for(&t.selection.provider))
                            .size(px(14.))
                            .opacity(0.60)
                            .into_any_element(),
                    ),
                    _ => None,
                })
            })
    }

    pub(super) fn visible_sidebar_threads(&self) -> Vec<&Thread> {
        self.sidebar_candidates(false)
            .filter(|t| self.in_project_scope(t.project))
            .collect()
    }

    fn sidebar_section<'a>(
        &self,
        visible: &[Card<'a>],
        section: Section,
        working: bool,
    ) -> Vec<Card<'a>> {
        let mut threads = visible
            .iter()
            .copied()
            .filter(|card| {
                let t = card.thread;
                !card.draft()
                    && t.section == section
                    && (section != Section::Active
                        || ((t.running || card.owner.setting_up.contains_key(&t.id))
                            && !card.owner.questions.contains_key(&t.id)
                            && !self.state.options.hide_working
                            && !self.state.options.group_by_project)
                            == working)
            })
            .collect::<Vec<_>>();
        // The order must also apply to keyboard shortcuts and the selection
        // after settling a thread. A draft edit does not count as a new run.
        if section == Section::Settled {
            threads.sort_by_key(|card| {
                let t = card.thread;
                (std::cmp::Reverse(t.settled_at.unwrap_or(t.updated)), t.id)
            });
        } else if section == Section::Snoozed {
            // A batch shares one deadline. Keep its prior shelf order, including
            // newly settled rows whose last message may be much older.
            threads.sort_by_key(|card| {
                let t = card.thread;
                (
                    t.wake.unwrap_or(i64::MAX),
                    std::cmp::Reverse(t.settled_at.unwrap_or(t.updated)),
                )
            });
        } else if section == Section::Pinned
            || (section == Section::Active && !working && !self.state.options.group_by_project)
        {
            threads.sort_by_cached_key(|card| card.thread.sidebar_order(section));
        } else if self.state.options.group_by_project
            && section == Section::Active
            && !threads.is_empty()
        {
            let order: HashMap<_, _> = self
                .ordered_projects()
                .into_iter()
                .enumerate()
                .map(|(index, p)| (p.id, index))
                .collect();
            threads.sort_by_cached_key(|card| {
                let (host, group) = card.group(self);
                let index = group
                    .filter(|_| host.is_none())
                    .and_then(|id| order.get(&id).copied())
                    .unwrap_or(usize::MAX);
                (index, host.map(|h| (h.as_u64(), group)))
            });
        }

        threads
    }

    // A selected thread opened from search stays visible even past the current page.
    fn page_settled(&self, rows: &mut Vec<Card<'_>>) -> usize {
        let limit = self
            .settled_page
            .as_ref()
            .map_or(INITIAL_SETTLED_ROWS, |(_, limit)| *limit);
        let total = rows.len();
        if total > limit {
            let selected = rows[limit..].iter().copied().find(|card| card.selected());
            rows.truncate(limit);
            rows.extend(selected);
        }
        total - rows.len()
    }

    fn show_more_settled(&self, hidden: usize, cx: &Context<Self>) -> Stateful<Div> {
        let count = hidden.min(SETTLED_PAGE_SIZE);
        row()
            .id("show-more-settled")
            .group("more-settled")
            .tab_index(0)
            .focus_visible(|s| s.shadow(self.inset_focus_ring(1.)))
            .h(px(36.))
            .flex_none()
            .mt(px(-1.))
            .gap(px(10.))
            .px(px(10.))
            .rounded(px(6.))
            .cursor_pointer()
            .text_color(self.dim())
            .hover(|s| s.bg(self.sidebar_hover()).text_color(self.fg()))
            .child(
                icon("chevron-down")
                    .size(px(16.))
                    .group_hover("more-settled", |s| s.text_color(self.fg())),
            )
            .child(
                self.localized("Show {count} more")
                    .replace("{count}", &count.to_string()),
            )
            .on_click(cx.listener(|this, _, _, cx| this.expand_settled(cx)))
    }

    fn expand_settled(&mut self, cx: &mut Context<Self>) {
        let (_, limit) = self
            .settled_page
            .get_or_insert_with(|| (self.project_filter.clone(), INITIAL_SETTLED_ROWS));
        *limit += SETTLED_PAGE_SIZE;
        cx.notify();
    }

    // Number keys address the rows as displayed, including drafts and expanded shelves.
    fn ordered_rows(&self, visible: &[Card<'_>]) -> Vec<Row> {
        let mut rows = visible
            .iter()
            .filter(|card| card.draft())
            .map(|card| card.row())
            .collect::<Vec<_>>();
        for (label, section, working) in [
            ("Pinned", Section::Pinned, false),
            ("Active", Section::Active, false),
            ("Working", Section::Active, true),
            ("Snoozed", Section::Snoozed, false),
            ("Settled", Section::Settled, false),
        ] {
            let expanded = matches!(label, "Active" | "Pinned")
                || self.pref_on(&format!("sidebar-expanded.{label}"), false);
            let mut threads = self.sidebar_section(visible, section, working);
            if section == Section::Settled {
                self.page_settled(&mut threads);
            }
            rows.extend(
                threads
                    .into_iter()
                    .filter(|card| expanded || card.selected())
                    .map(|card| card.row()),
            );
        }
        rows
    }
    // Range selections and Send and next stay on their server. A navigation
    // shortcut can switch hosts and follows the combined visual order.
    pub(super) fn shortcut_rows(&self) -> Vec<Id> {
        self.ordered_rows(&self.sidebar_cards([]))
            .into_iter()
            .filter_map(Row::local_id)
            .collect()
    }

    pub(super) fn neighboring_thread(&self, next: bool) -> Option<Id> {
        self.neighboring_row(next, &self.ordered_rows(&self.sidebar_cards([])))?
            .local_id()
    }

    fn neighboring_row(&self, next: bool, rows: &[Row]) -> Option<Row> {
        let Some(id) = self.selected else {
            return if next { rows.first() } else { rows.last() }.copied();
        };
        let i = rows.iter().position(|row| *row == Row::Thread(id))?;
        rows.get(if next { i + 1 } else { i.checked_sub(1)? })
            .copied()
    }

    pub(super) fn relative_thread_shortcut(&self, next: bool, cx: &App) -> Option<Act> {
        let rows = self.ordered_rows(&self.sidebar_cards(self.other_hosts(cx)));
        self.neighboring_row(next, &rows)?.open()
    }

    pub(super) fn numbered_thread_shortcut(&self, index: usize, cx: &App) -> Option<Act> {
        self.ordered_rows(&self.sidebar_cards(self.other_hosts(cx)))
            .get(index)?
            .open()
    }

    // Capture the order while the current thread still occupies its row.
    fn following_sidebar_threads(&self, selected: Id) -> Vec<Id> {
        let visible = self.sidebar_cards([]);
        let mut order = Vec::new();
        for (section, working, expanded) in [
            (Section::Pinned, false, true),
            (Section::Active, false, true),
            (
                Section::Active,
                true,
                self.pref_on("sidebar-expanded.Working", false),
            ),
        ] {
            order.extend(
                self.sidebar_section(&visible, section, working)
                    .into_iter()
                    .filter(|card| expanded || card.thread.id == selected)
                    .map(|card| card.thread.id),
            );
        }
        if let Some(i) = order.iter().position(|id| *id == selected) {
            order.rotate_left(i + 1);
            order.pop();
        }
        order
    }

    pub(super) fn thread_list(
        &self,
        rows: &mut SidebarRows,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let layout = RowLayout::read(self);
        let others = self.other_hosts(cx);
        for (host, owner) in
            std::iter::once((None, self)).chain(others.iter().map(|&(id, owner)| (Some(id), owner)))
        {
            for child in &owner.state.threads {
                if child.running
                    && child.delegation.is_some()
                    && let Some(parent) = child.parent
                {
                    let (count, waiting) =
                        rows.subagents.entry(Row::thread(host, parent)).or_default();
                    *count += 1;
                    if owner.questions.contains_key(&child.id) {
                        *waiting = Some(child.id);
                    }
                }
            }
        }
        // A stationary pointer still shows the row controls while the user
        // tabs through the composer or moves keyboard focus to another row.
        let pointer_row = if window.last_input_was_keyboard()
            && self.menu.is_none()
            && self.settings.is_none()
            && self.edit_menu.is_none()
            && self.dragging_thread().is_none()
        {
            self.area_focus
                .rows
                .thread_at(window.mouse_position(), &self.area_focus.row_scroll)
        } else {
            None
        };
        let mut list = col()
            .id("threads")
            .when(cfg!(target_os = "linux"), |s| {
                s.on_mouse_up(MouseButton::Right, cx.listener(Self::desktop_edit_menu))
            })
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.area_focus.row_scroll)
            .on_scroll(cx.listener(|this, _event, _, cx| {
                #[cfg(target_os = "linux")]
                adjust_wheel_step(&this.area_focus.row_scroll, _event);
                if this.thread_hint.clear() {
                    cx.notify();
                }
            }))
            .px(px(8.))
            .pt(px(2.))
            .gap(px(2.));
        let visible = self.sidebar_cards(others);
        if visible.is_empty() {
            // An in-progress draft already counts as sidebar content before
            // switching away creates its card.
            if let Some(t) = self.current()
                && t.unsent
                && self.in_project_scope(t.project)
                && (!self.composer.read(cx).value().trim().is_empty()
                    || !self
                        .attachments
                        .get(&t.id)
                        .unwrap_or(&t.draft_files)
                        .is_empty())
            {
                return list;
            }
            if !self.project_filter.is_empty() {
                let scope = match self.project_filter.as_slice() {
                    [id] => self.project_name(Some(*id)),
                    _ => "these projects".into(),
                };
                return list.child(
                    col()
                        .items_center()
                        .mt(px(22.))
                        .gap(px(7.))
                        .child(
                            small()
                                .text_color(rgb(0x666666))
                                .text_center()
                                .child(format!("No threads in {scope} yet")),
                        )
                        .child(
                            self.border_button("all-projects", Act::Filter(None), cx)
                                .bg(rgba(0))
                                .text_size(px(11.))
                                .h(px(26.))
                                .text_color(self.dim())
                                .child(self.tr("Show all projects")),
                        ),
                );
            }
            let empty = self.state.projects.is_empty() && self.selected.is_none();
            return list.child(
                col()
                    .items_center()
                    .mt(px(22.))
                    .gap(px(7.))
                    .child(small().text_color(rgb(0x666666)).child(self.tr(if empty {
                        "No projects yet"
                    } else {
                        "No threads yet"
                    })))
                    .when(empty, |s| {
                        s.child(
                            self.border_button("sidebar-add", Act::Menu(Menu::AddProject), cx)
                                .tab_index(0)
                                .focus_visible(|s| s.shadow(self.inset_focus_ring(1.)))
                                .bg(rgba(0))
                                .text_size(px(11.))
                                .h(px(26.))
                                .text_color(self.dim())
                                .child(icon("plus").size(px(12.)))
                                .child(self.tr("Add project")),
                        )
                    }),
            );
        }
        for (i, card) in visible
            .iter()
            .copied()
            .filter(|card| card.draft())
            .enumerate()
        {
            list = list.child(
                self.sidebar_card(card, &layout, pointer_row, Some(rows), window, cx)
                    .track_focus(rows.add(card.row(), self, cx))
                    .when(
                        card.host.is_none() && self.thread_focus_visible(card.thread.id, window),
                        |r| r.shadow(self.inset_focus_ring(0.)),
                    )
                    .when(i > 0, |s| s.mt(px(3.))),
            );
        }
        if visible.iter().any(|card| card.draft()) {
            rows.skip_divider();
            list = list.child(
                div()
                    .flex_none()
                    .mx(px(10.))
                    .my(px(7.))
                    .h(px(1.))
                    .bg(self.edge()),
            );
        }
        let has_threads = visible.iter().any(|card| !card.draft());
        if visible
            .iter()
            .all(|card| card.thread.section == Section::Settled)
        {
            list = list.pt_0();
        }
        let mut bottom_aligned = false;
        let mut has_snoozed = false;
        let drag = self.dragging_thread().filter(|d| d.moving());
        let mut has_pins = false;
        if let Some(d) = drag
            && matches!(d.from, Section::Pinned | Section::Active)
        {
            // The two drop labels take space above the bottom-aligned shelves.
            list = list.pb(px(if d.from == Section::Pinned { 24. } else { 48. }));
        }
        for (label, section, working) in [
            ("Pinned", Section::Pinned, false),
            ("Active", Section::Active, false),
            ("Working", Section::Active, true),
            ("Snoozed", Section::Snoozed, false),
            ("Settled", Section::Settled, false),
        ] {
            let mut threads = self.sidebar_section(&visible, section, working);
            let count = threads.len();
            if let Some(d) = drag {
                if !working
                    && (section == Section::Active
                        || section == Section::Pinned && d.from != Section::Pinned)
                {
                    rows.skip_divider();
                    list = list.child(self.drag_boundary(label, d.target == Some(section)));
                }
                if d.target.is_some()
                    && !(d.from == Section::Settled && d.target == Some(Section::Settled))
                {
                    threads.retain(|card| card.row() != Row::Thread(d.id));
                    if d.target == Some(section)
                        && !working
                        && let Some(thread) = visible
                            .iter()
                            .copied()
                            .find(|card| card.row() == Row::Thread(d.id))
                    {
                        let index = threads
                            .iter()
                            .position(|card| Some(card.row()) == d.before.map(Row::Thread))
                            .unwrap_or_else(|| {
                                if section == Section::Settled {
                                    0
                                } else {
                                    threads.len()
                                }
                            });
                        threads.insert(index, thread);
                    }
                }
                if section == Section::Active && !working && threads.is_empty() {
                    rows.skip_divider();
                    list = list.child(
                        row()
                            .h(px(36.))
                            .mx(px(2.))
                            .rounded(px(6.))
                            .border_1()
                            .border_dashed()
                            .border_color(self.fg().opacity(0.25))
                            .text_color(self.fg().opacity(0.8))
                            .text_size(px(12.))
                            .justify_center()
                            .child(self.tr("Active")),
                    );
                }
            }
            if section == Section::Pinned {
                has_pins = !threads.is_empty();
            }
            if threads.is_empty() && !(label == "Settled" && has_threads) {
                continue;
            }
            if !matches!(label, "Active" | "Pinned") {
                let align_bottom = !bottom_aligned;
                bottom_aligned = true;
                has_snoozed |= section == Section::Snoozed;
                if section == Section::Settled && !threads.is_empty() {
                    list = list.pb(px(4.
                        + drag.map_or(0., |d| match d.from {
                            Section::Pinned => 24.,
                            Section::Active => 48.,
                            _ => 0.,
                        })));
                }
                let folded = !self.pref_on(&format!("sidebar-expanded.{label}"), false);
                list = list.child(
                    self.button_base(label, Act::Fold(label.into()), cx)
                        .track_focus(rows.add(Row::Shelf(label), self, cx))
                        .focus_visible(|s| s.shadow(self.inset_focus_ring(0.)))
                        .mx(px(2.))
                        .px(px(8.))
                        .justify_start()
                        .h(px(32.))
                        .my(px(4.))
                        .when(section == Section::Settled && has_snoozed, |s| {
                            s.mt(px(-1.))
                        })
                        .when(align_bottom, |s| s.mt_auto())
                        .when(
                            matches!(section, Section::Settled | Section::Snoozed)
                                && !threads.is_empty(),
                            |s| s.mb_0(),
                        )
                        .gap(px(8.))
                        .text_size(px(12.))
                        .text_color(
                            if section == Section::Settled
                                && let Some(d) = drag
                            {
                                if d.target == Some(section) {
                                    self.scheme_color("accent", rgb(0x3174ff))
                                } else {
                                    self.fg().opacity(0.8)
                                }
                            } else {
                                self.dim()
                            },
                        )
                        .child(self.desktop_label(self.tr(label)))
                        .child(spacer())
                        .child(
                            div()
                                .font_weight(FontWeight::NORMAL)
                                .child(self.desktop_label(count.to_string())),
                        )
                        .child(
                            icon(if folded {
                                "chevron-right"
                            } else {
                                "chevron-down"
                            })
                            .size(px(12.)),
                        ),
                );
                if folded {
                    if let Some(card) = threads.iter().copied().find(|card| card.selected()) {
                        list = list.child(
                            self.sidebar_card(card, &layout, pointer_row, Some(rows), window, cx)
                                .track_focus(rows.add(card.row(), self, cx)),
                        );
                    }
                    continue;
                }
            }
            let hidden = if section == Section::Settled {
                self.page_settled(&mut threads)
            } else {
                0
            };
            let folders = self.state.options.group_by_project && section == Section::Active;
            let mut last = None;
            for (index, card) in threads.into_iter().enumerate() {
                let gap = !folders
                    && matches!(section, Section::Active | Section::Pinned)
                    && (index > 0 || (section == Section::Active && has_pins && drag.is_none()));
                if drag.is_some_and(|d| Row::Thread(d.id) == card.row()) {
                    let height = match section {
                        Section::Pinned | Section::Active => 78.,
                        _ => 35.,
                    };
                    list = list.child(
                        div()
                            .id("thread-drop-slot")
                            .when(gap, |r| r.mt(px(3.)))
                            .track_focus(rows.add(card.row(), self, cx))
                            .h(px(height))
                            .flex_none(),
                    );
                    continue;
                }
                if let Some((host, group)) = folders.then(|| card.group(self))
                    && last != Some((host, group))
                {
                    let owner = if host.is_some() { card.owner } else { self };
                    let new = host.map_or(Act::New(group), |h| Act::HostProject(h, group));
                    last = Some((host, group));
                    rows.skip_divider();
                    list = list.child(
                        row()
                            .flex_none()
                            .h(px(28.))
                            .pl(px(8.))
                            .gap(px(6.))
                            .child(owner.project_badge(group))
                            .child(
                                div()
                                    .truncate()
                                    .child(owner.group_label(group.unwrap_or_default()).to_owned()),
                            )
                            .child(spacer())
                            .child(
                                self.button(
                                    format!("new-{}-{}", owner.host_id.as_u64(), card.thread.id),
                                    new,
                                    cx,
                                )
                                .child(icon("plus")),
                            ),
                    );
                }
                list = list.child(
                    self.sidebar_card(card, &layout, pointer_row, Some(rows), window, cx)
                        .track_focus(rows.add(card.row(), self, cx))
                        .when(gap, |s| s.mt(px(3.)))
                        .when(
                            matches!(section, Section::Settled | Section::Snoozed),
                            |s| s.mt(px(-1.)),
                        ),
                );
            }
            if hidden > 0 {
                list = list.child(self.show_more_settled(hidden, cx).track_focus(rows.add(
                    Row::More,
                    self,
                    cx,
                )));
            }
        }
        list
    }
}
