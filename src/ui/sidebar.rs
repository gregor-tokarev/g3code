pub(super) mod device;
mod drag;
mod folders;
pub(in crate::ui) use folders::Folder;
pub(super) mod groups;
mod hosts;
use hosts::Card;
pub(super) mod layout;
mod metadata;
mod navigation;
pub(super) mod recent;
pub(super) mod selection;
pub(super) mod undo;
use super::*;
pub(super) use drag::ThreadDrag;
use layout::{CardMode, Item, RowLayout};
pub(super) use metadata::ThreadHint;
use navigation::{Control, Row};
pub(super) use navigation::{RowReveal, SidebarRows};
use unicode_normalization::UnicodeNormalization;
use unicode_segmentation::UnicodeSegmentation;

const INITIAL_SETTLED_ROWS: usize = 10;
const SETTLED_PAGE_SIZE: usize = 25;

/// Hide a departed copy only when the same list can open its destination.
/// An offline machine or a project filter can make the original the only
/// reachable copy. Remote IDs are never compared outside their environment.
pub(in crate::ui) fn moved_copies<'a>(
    listed: impl Iterator<Item = (&'a Workspace, &'a Thread)> + Clone,
) -> HashSet<(EntityId, Id)> {
    let copies = listed
        .clone()
        .filter_map(|(owner, t)| {
            if let Some(ThreadTransfer::Moved {
                environment,
                thread,
                ..
            }) = t.transfer
            {
                Some(((owner.host_id, t.id), (environment, thread)))
            } else {
                None
            }
        })
        .collect::<Vec<_>>();
    if copies.is_empty() {
        return HashSet::new();
    }
    let present = listed
        .map(|(o, t)| (o.state.environment_id, t.id))
        .collect::<HashSet<_>>();
    copies
        .into_iter()
        .filter_map(|(source, target)| present.contains(&target).then_some(source))
        .collect()
}

static DEFAULT_LAYOUT: std::sync::LazyLock<RowLayout> =
    std::sync::LazyLock::new(RowLayout::default);

fn read_sidebar_layout(ws: &Workspace) -> std::borrow::Cow<'static, RowLayout> {
    let Some(raw) = ws.state.options.preferences.get(layout::PREF) else {
        return std::borrow::Cow::Borrowed(&*DEFAULT_LAYOUT);
    };
    thread_local! {
        static CACHE: std::cell::RefCell<Option<(String, RowLayout)>> =
            const { std::cell::RefCell::new(None) };
    }
    CACHE.with(|cache| {
        if let Some((saved, parsed)) = cache.borrow().as_ref()
            && saved == raw
        {
            return std::borrow::Cow::Owned(parsed.clone());
        }
        let parsed = RowLayout::read(ws);
        *cache.borrow_mut() = Some((raw.clone(), parsed.clone()));
        std::borrow::Cow::Owned(parsed)
    })
}

#[inline]
fn has_pref_prefix(prefs: &std::collections::BTreeMap<String, String>, prefix: &str) -> bool {
    !prefs.is_empty()
        && prefs
            .range::<str, _>((
                std::ops::Bound::Included(prefix),
                std::ops::Bound::Unbounded,
            ))
            .next()
            .is_some_and(|(k, _)| k.starts_with(prefix))
}

#[inline]
fn pref_uuid_lookup<'a>(
    prefs: &'a std::collections::BTreeMap<String, String>,
    prefix: &str,
    id: Id,
) -> Option<&'a str> {
    if prefs.is_empty() {
        return None;
    }
    let mut buf = [0u8; 80];
    let p = prefix.as_bytes();
    debug_assert!(p.len() + 36 <= buf.len());
    buf[..p.len()].copy_from_slice(p);
    let mut uuid_buf = [0u8; 36];
    let uuid = id.hyphenated().encode_lower(&mut uuid_buf);
    buf[p.len()..p.len() + 36].copy_from_slice(uuid.as_bytes());
    let key = std::str::from_utf8(&buf[..p.len() + 36]).ok()?;
    prefs.get(key).map(String::as_str)
}

#[inline]
fn has_project_icon(prefs: &std::collections::BTreeMap<String, String>, id: Id) -> bool {
    pref_uuid_lookup(prefs, "project.icon.", id).is_some()
}

#[inline]
fn shelf_expanded_key(label: &str) -> &'static str {
    match label {
        "Pinned" => "sidebar-expanded.Pinned",
        "Active" => "sidebar-expanded.Active",
        "Working" => "sidebar-expanded.Working",
        "Snoozed" => "sidebar-expanded.Snoozed",
        "Settled" => "sidebar-expanded.Settled",
        _ => "",
    }
}

#[derive(Clone)]
struct CardIds {
    key: SharedString,
    group: SharedString,
    thread: SharedString,
    settled: SharedString,
    snooze: SharedString,
    snooze_hint: SharedString,
    woke: SharedString,
    woke_hint: SharedString,
    end: SharedString,
    settle_hint: SharedString,
    unsettle: SharedString,
    restore_hint: SharedString,
}

fn card_ids(host: Option<EntityId>, id: Id) -> CardIds {
    thread_local! {
        static CACHE: std::cell::RefCell<HashMap<(Option<u64>, Id), CardIds>> =
            std::cell::RefCell::new(HashMap::new());
    }
    let cache_key = (host.map(EntityId::as_u64), id);
    CACHE.with(|cache| {
        if let Some(hit) = cache.borrow().get(&cache_key) {
            return hit.clone();
        }
        let key_str = host.map_or_else(|| id.to_string(), |h| format!("{}-{id}", h.as_u64()));
        let built = CardIds {
            group: SharedString::from(format!("card-{key_str}")),
            thread: SharedString::from(format!("thread-{key_str}")),
            key: SharedString::from(key_str.clone()),
            settled: SharedString::from(format!("settled-{key_str}")),
            snooze: SharedString::from(format!("snooze-{key_str}")),
            snooze_hint: SharedString::from(format!("thread-control-snooze-{key_str}")),
            woke: SharedString::from(format!("woke-{key_str}")),
            woke_hint: SharedString::from(format!("thread-control-woke-{key_str}")),
            end: SharedString::from(format!("end-{key_str}")),
            settle_hint: SharedString::from(format!("thread-control-restore-settle-{key_str}")),
            unsettle: SharedString::from(format!("unsettle-{key_str}")),
            restore_hint: SharedString::from(format!("thread-control-restore-{key_str}")),
        };
        let mut map = cache.borrow_mut();
        if map.len() >= 512 {
            map.clear();
        }
        map.insert(cache_key, built.clone());
        built
    })
}

struct SidebarRenderCtx<'a> {
    now: i64,
    light: bool,
    fg: Rgba,
    dim: Rgba,
    edge: Rgba,
    surface: Rgba,
    warning: Rgba,
    pen: Rgba,
    hover: Rgba,
    secondary: Rgba,
    wake_color: Rgba,
    active_bg: Rgba,
    selected_bg: Rgba,
    snooze_ring: Vec<BoxShadow>,
    terminal_tint: Rgba,
    has_any_unread: bool,
    has_any_woke: bool,
    has_any_project_icon: bool,
    has_active_consoles: bool,
    local_machine: SharedString,
    scratch_label: SharedString,
    tr_now: SharedString,
    tr_settle: SharedString,
    tr_woke: SharedString,
    tr_dismiss_woke: SharedString,
    tr_wake_now: SharedString,
    tr_unsettle: SharedString,
    tr_unsent_draft: SharedString,
    tr_unpin_thread: SharedString,
    tr_discard_draft: SharedString,
    tr_snooze_thread: SharedString,
    tr_settle_thread: SharedString,
    projects_by_id: Option<HashMap<Id, &'a Project>>,
    project_labels: std::cell::RefCell<HashMap<Id, SharedString>>,
}

impl<'a> SidebarRenderCtx<'a> {
    fn new(ws: &'a Workspace, cx: &App) -> Self {
        let light = ws.state.options.light;
        let fg = ws.fg();
        let dim = ws.dim();
        let edge = ws.edge();
        let surface = ws.surface();
        let warning = ws.scheme_color("warning", rgb(0xfe9a00));
        let pen = ws.scheme_color(
            "warning-foreground",
            rgb(if light { 0xbb4d00 } else { 0xffb900 }),
        );
        let hover = ws.sidebar_hover();
        let secondary = if light {
            dim
        } else {
            ws.text_contrast(rgb(0x8f8f8f))
        };
        let wake_color = rgb(if light { 0x155dfc } else { 0x51a2ff });
        let fill = if light {
            surface
        } else {
            rgb(if ws.sidebar_drawer {
                0x2c2c2c
            } else {
                0x1e1e1e
            })
        };
        let active_bg = ws.scheme_color(
            "sidebarRowActive",
            ws.scheme_color("sidebar-selected", fill),
        );
        let selected_bg = ws.scheme_color(
            "sidebarRowSelected",
            if light { surface } else { fg.opacity(0.07) },
        );
        let prefs = &ws.state.options.preferences;
        let projects_by_id = (ws.state.projects.len() > 4)
            .then(|| ws.state.projects.iter().map(|p| (p.id, p)).collect());
        Self {
            now: now(),
            light,
            fg,
            dim,
            edge,
            surface,
            warning,
            pen,
            hover,
            secondary,
            wake_color,
            active_bg,
            selected_bg,
            snooze_ring: ws.snooze_action_ring(),
            terminal_tint: ws.terminal_tint(),
            has_any_unread: has_pref_prefix(prefs, "unread."),
            has_any_woke: has_pref_prefix(prefs, "woke."),
            has_any_project_icon: has_pref_prefix(prefs, "project.icon."),
            has_active_consoles: ws.consoles.iter().any(|c| c.process.is_some()),
            local_machine: SharedString::from(ws.desktop_host_name(cx)),
            scratch_label: SharedString::from(ws.scratch_project_name().to_owned()),
            tr_now: ws.tr("now"),
            tr_settle: ws.tr("Settle"),
            tr_woke: ws.tr("Woke"),
            tr_dismiss_woke: ws.tr("Dismiss Woke notification"),
            tr_wake_now: ws.tr("Wake thread now"),
            tr_unsettle: ws.tr("Un-settle thread"),
            tr_unsent_draft: ws.tr("Unsent draft"),
            tr_unpin_thread: ws.tr("Unpin thread"),
            tr_discard_draft: ws.tr("Discard draft"),
            tr_snooze_thread: ws.tr("Snooze thread"),
            tr_settle_thread: ws.tr("Settle thread"),
            projects_by_id,
            project_labels: std::cell::RefCell::new(HashMap::new()),
        }
    }

    fn local_project_label(&self, ws: &Workspace, project: Option<Id>) -> SharedString {
        let Some(id) = project else {
            return self.scratch_label.clone();
        };
        if let Some(label) = self.project_labels.borrow().get(&id) {
            return label.clone();
        }
        let label = SharedString::from(ws.group_label(id).to_owned());
        self.project_labels.borrow_mut().insert(id, label.clone());
        label
    }
}

fn snooze_remaining_at(wake: Option<i64>, current_time: i64) -> SharedString {
    let Some(wake) = wake else {
        return SharedString::new_static("∞");
    };
    if wake <= current_time {
        return SharedString::new_static("now");
    }
    let minutes = (wake / 60 - current_time / 60).max(1) as u64;
    match minutes {
        0..60 => format!("{minutes}m").into(),
        60..1440 => format!("{}h", minutes.div_ceil(60)).into(),
        _ => format!("{}d", minutes.div_ceil(1440)).into(),
    }
}

pub(super) fn snooze_remaining(wake: Option<i64>) -> String {
    snooze_remaining_at(wake, now()).to_string()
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

fn compute_project_mark(name: &str) -> (String, usize) {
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

fn project_mark_cached(name: &str) -> (SharedString, usize) {
    thread_local! {
        static MARKS: std::cell::RefCell<HashMap<String, (SharedString, usize)>> =
            std::cell::RefCell::new(HashMap::new());
    }
    MARKS.with(|cache| {
        if let Some(hit) = cache.borrow().get(name) {
            return hit.clone();
        }
        let (mark, index) = compute_project_mark(name);
        let shared = (SharedString::from(mark), index);
        let mut map = cache.borrow_mut();
        if map.len() >= 256 {
            map.clear();
        }
        map.insert(name.to_owned(), shared.clone());
        shared
    })
}

pub(super) fn project_mark(name: &str) -> (String, usize) {
    let (mark, index) = project_mark_cached(name);
    (mark.to_string(), index)
}

// Save the trigger across the menu's own focus changes.
pub(super) struct SnoozeOrigin {
    pub(super) thread: Id,
    pub(super) clock: FocusHandle,
    bounds: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
    hovering: bool,
    left_control: bool,
}

impl SnoozeOrigin {
    pub(in crate::ui) fn fingerprint(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.thread.hash(&mut h);
        self.hovering.hash(&mut h);
        self.left_control.hash(&mut h);
        h.finish()
    }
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
        host: Option<EntityId>,
        id: Id,
        bounds: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.act(Act::Menu(Menu::Snooze(id)), window, cx);
        self.custom_snooze.host = host;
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
                .control(Row::thread(host, id), Control::Snooze)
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
            self.start_hover_hint(card_ids(self.custom_snooze.host, id).snooze_hint, cx);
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
                self.start_hover_hint(card_ids(self.custom_snooze.host, id).snooze_hint, cx);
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
            .control(Row::thread(self.custom_snooze.host, id), kind)
            .filter(|h| h.is_rendered(window))
        {
            control.focus(window, cx);
            if backward {
                self.start_hover_hint(card_ids(self.custom_snooze.host, id).snooze_hint, cx);
            } else if let Some(origin) = &mut self.custom_snooze.origin {
                origin.left_control = true;
            }
        } else {
            self.focus_sidebar_thread(self.custom_snooze.host, id, window, cx);
        }
        cx.notify();
    }

    pub(super) fn finish_rename(&mut self, apply: bool, cx: &mut Context<Self>) {
        let Some((id, _)) = self.renaming.take() else {
            return;
        };
        let host = self.rename_host.take();
        let name = self.rename_input.read(cx).value().trim().to_owned();
        if apply {
            if name.is_empty() {
                self.temporary_notice("Thread title cannot be empty".into(), cx);
            } else if let Some(host) = host {
                if let Some(view) = self.other_host(host, cx) {
                    self.update_sidebar_owner(&view, cx, |owner, _| {
                        if owner.state.threads.iter().any(|t| {
                            t.id == id
                                && t.title != name
                                && !t.unsent
                                && t.section != Section::Archived
                        }) {
                            owner.request(Request::Edit(id, Edit::Rename(name)));
                        }
                    });
                } else {
                    self.toast = Some("This machine is no longer connected.".into());
                }
            } else if self
                .state
                .threads
                .iter()
                .any(|t| t.id == id && t.title != name)
            {
                self.request(Request::Edit(id, Edit::Rename(name)));
            }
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
    fn dismiss_woke(&mut self, id: Id, cx: &mut Context<Self>) {
        if self
            .state
            .options
            .preferences
            .remove(&format!("woke.{id}"))
            .is_some()
        {
            if self
                .hint
                .as_ref()
                .is_some_and(|h| h.trigger == format!("thread-control-woke-{id}"))
            {
                self.hint = None;
            }
            self.save_settings();
            cx.notify();
        }
    }
    fn check_selected_woke_dismiss(&self, cx: &Context<Self>) -> Option<Id> {
        if !self.loaded {
            return None;
        }
        let current = (self.inbox.is_none() && self.workflows.is_none() && self.settings.is_none())
            .then_some(self.selected)
            .flatten();
        let entity = cx.entity_id();
        thread_local! {
            static LAST_OPEN: std::cell::RefCell<HashMap<EntityId, Option<Id>>> =
                std::cell::RefCell::new(HashMap::new());
        }
        let transitioned = LAST_OPEN.with(|cell| {
            let mut map = cell.borrow_mut();
            match map.get_mut(&entity) {
                Some(prev) if *prev != current => {
                    *prev = current;
                    true
                }
                Some(_) => false,
                None => {
                    map.insert(entity, current);
                    false
                }
            }
        });
        transitioned.then_some(current).flatten().filter(|&id| {
            pref_uuid_lookup(&self.state.options.preferences, "woke.", id) == Some("true")
        })
    }
    fn woke_badge(
        &self,
        host: Option<EntityId>,
        id: Id,
        (woke_id, woke_hint): (SharedString, SharedString),
        compact: bool,
        ctx: &SidebarRenderCtx<'_>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let amber = ctx.pen;
        let badge = row()
            .id(woke_id)
            .flex_none()
            .h(px(if compact { 20. } else { 16. }))
            .gap(px(4.))
            .rounded(px(4.))
            .cursor_pointer()
            .when(compact, |r| r.text_size(px(12.)))
            .font_weight(weight())
            .text_color(amber)
            .hover(|s| s.underline())
            .aria_label(ctx.tr_dismiss_woke.clone())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                if let Some(host) = host {
                    if let Some(view) = this.other_host(host, cx) {
                        view.update(cx, |owner, cx| owner.dismiss_woke(id, cx));
                    }
                } else {
                    this.dismiss_woke(id, cx);
                }
            }))
            .child(
                icon("alarm-clock")
                    .size(px(if compact { 12. } else { 16. }))
                    .text_color(amber),
            )
            .child(ctx.tr_woke.clone());
        self.with_hint(badge, woke_hint, ctx.tr_dismiss_woke.to_string(), true, cx)
    }
    fn click_thread(
        &mut self,
        id: Id,
        event: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.extend_thread_selection((None, id), event.modifiers(), cx) {
            self.focus_thread_title(id, false, window, cx);
            self.thread_hint.clear();
            cx.notify();
            return;
        }
        self.dismiss_woke(id, cx);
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
        let prefs = &self.state.options.preferences;
        let Some(id) = project.filter(|id| !id.is_nil()) else {
            if has_project_icon(prefs, Id::nil())
                && let Some(custom) = self.project_badge_override(Id::nil(), size, muted)
            {
                return custom;
            }
            return badge.child(
                icon("message-square-dashed")
                    .size(px(size))
                    .text_color(self.dim()),
            );
        };
        if has_project_icon(prefs, id)
            && let Some(custom) = self.project_badge_override(id, size, muted)
        {
            return custom;
        }
        let found = self.state.projects.iter().find(|p| p.id == id);
        if let Some(icon) = found.and_then(|p| p.badge.as_ref()) {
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
        let name = found.map_or("No project", |p| p.name.as_str());
        let (mark, index) = project_mark_cached(name);
        let tint = badge_tint(project_color(index, self.state.options.light), muted);
        self.project_monogram(mark.as_ref(), size, tint)
    }

    fn badge_variant_ctx(
        &self,
        project: Option<Id>,
        size: f32,
        muted: bool,
        ctx: &SidebarRenderCtx<'_>,
    ) -> Div {
        let scale = size / 14.;
        let badge = row().size(px(size)).justify_center().flex_none();
        let prefs = &self.state.options.preferences;
        let Some(id) = project.filter(|id| !id.is_nil()) else {
            if ctx.has_any_project_icon
                && has_project_icon(prefs, Id::nil())
                && let Some(custom) = self.project_badge_override(Id::nil(), size, muted)
            {
                return custom;
            }
            return badge.child(
                icon("message-square-dashed")
                    .size(px(size))
                    .text_color(ctx.dim),
            );
        };
        if ctx.has_any_project_icon
            && has_project_icon(prefs, id)
            && let Some(custom) = self.project_badge_override(id, size, muted)
        {
            return custom;
        }
        let found = match &ctx.projects_by_id {
            Some(map) => map.get(&id).copied(),
            None => self.state.projects.iter().find(|p| p.id == id),
        };
        if let Some(icon) = found.and_then(|p| p.badge.as_ref()) {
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
        let name = found.map_or("No project", |p| p.name.as_str());
        let (mark, index) = project_mark_cached(name);
        let tint = badge_tint(project_color(index, ctx.light), muted);
        self.project_monogram(mark.as_ref(), size, tint)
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
        dim: Rgba,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        if count == 0 {
            return None;
        }
        let noun = if count == 1 { "subagent" } else { "subagents" };
        let label = format!("{count} {noun} running");
        let trigger = SharedString::from(format!("running-subagents-{key}"));
        Some(
            self.with_hint(
                row()
                    .id(trigger.clone())
                    .flex_none()
                    .gap(px(4.))
                    .aria_label(label.clone())
                    .child(icon("bot").size(px(14.)).text_color(dim))
                    .child(count.to_string()),
                trigger,
                label,
                true,
                cx,
            ),
        )
    }
    fn terminal_status_at(
        &self,
        host: Option<EntityId>,
        thread: Id,
        current_time: i64,
        tint: Rgba,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let mut active = self
            .consoles
            .iter()
            .filter(|c| c.thread == thread && c.process.is_some());
        let id = active.next()?.id;
        let count = 1 + active.count();
        let noun = if count == 1 { "process" } else { "processes" };
        let label = format!("{count} terminal {noun} running. Open terminal");
        let opacity = if current_time % 2 == 0 { 1. } else { 0.5 };
        let trigger =
            SharedString::from(format!("running-terminal-{}", card_ids(host, thread).key));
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
                        if let Some(host) = host {
                            this.act(Act::HostThread(host, thread), w, cx);
                            let view = settings::Desktop::foreground(cx);
                            if view.entity_id() == host {
                                view.update(cx, |owner, cx| {
                                    owner.reveal_terminal(thread, id, w, cx)
                                });
                            }
                        } else {
                            this.reveal_terminal(thread, id, w, cx)
                        }
                    }))
                    .child(
                        icon("terminal")
                            .size(px(14.))
                            .text_color(tint.opacity(opacity)),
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
            return Some(self.prompt_chip_labels(t, files, line));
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

    fn sidebar_surface_with(
        &self,
        card: Stateful<Div>,
        id: Id,
        active: bool,
        unsent: bool,
        hovered: bool,
        ctx: &SidebarRenderCtx<'_>,
    ) -> Stateful<Div> {
        let light = ctx.light;
        let warning = ctx.warning;
        let hover = if unsent {
            warning.opacity(0.08)
        } else {
            ctx.hover
        };
        if let Some(d) = self.dragging_thread() {
            if d.swept(id) {
                return card.bg(ctx.hover);
            }
            if d.moving() && d.id == id {
                return card.bg(if light {
                    ctx.surface
                } else if active {
                    rgb(0x1d1d1d)
                } else if unsent {
                    rgba(0x30291feb)
                } else {
                    rgba(0x343434e8)
                });
            }
        }
        if active || self.thread_selection.contains((None, id)) {
            // The selected surface stays in place while its actions are hovered.
            let background = if active {
                ctx.active_bg
            } else {
                ctx.selected_bg
            };
            return card.bg(background).when(light, |s| {
                s.shadow(vec![BoxShadow {
                    inset: true,
                    color: ctx.edge.opacity(0.7).into(),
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
        rows: Option<&mut SidebarRows>,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let ctx = SidebarRenderCtx::new(self, cx);
        self.sidebar_card_with(card, layout, pointer_row, rows, &ctx, window, cx)
    }

    #[allow(clippy::too_many_arguments)]
    fn sidebar_card_with(
        &self,
        card: Card<'_>,
        layout: &RowLayout,
        pointer_row: Option<Id>,
        rows: Option<&mut SidebarRows>,
        ctx: &SidebarRenderCtx<'_>,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let host = card.host;
        let id = card.thread.id;
        let remote = card.owner.client.remote;
        self.sidebar_card_content(card, layout, pointer_row, rows, ctx, window, cx)
            .drag_over::<ExternalPaths>(|style, _, _, _| style.bg(rgba(0x346bf133)))
            .on_drop(cx.listener(move |this, paths: &ExternalPaths, window, cx| {
                // Consume the drop even if the row disappeared. The root drop
                // handler would otherwise attach it to a different conversation.
                cx.stop_propagation();
                if remote {
                    this.toast = Some("Attach files using their server path.".into());
                } else if let Some(host) = host {
                    this.act(Act::HostThread(host, id), window, cx);
                    if let Some(view) = this.other_host(host, cx) {
                        view.update(cx, |owner, cx| {
                            if owner.selected == Some(id) && owner.is_foreground(cx) {
                                for path in paths.paths() {
                                    owner.add_file(owner.queue_owner(id), path.clone(), cx);
                                }
                                cx.notify();
                            }
                        });
                    }
                } else {
                    this.act(Act::Open(id), window, cx);
                    if this.selected == Some(id) {
                        for path in paths.paths() {
                            this.add_file(this.queue_owner(id), path.clone(), cx);
                        }
                    }
                }
                cx.notify();
            }))
    }

    #[allow(clippy::too_many_arguments)]
    fn sidebar_card_content(
        &self,
        card: Card<'_>,
        layout: &RowLayout,
        pointer_row: Option<Id>,
        mut rows: Option<&mut SidebarRows>,
        ctx: &SidebarRenderCtx<'_>,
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
                .map(|rows| rows.button(card.row(), kind, self, cx))
        };
        let preparing = owner.setting_up.get(&id);
        let draft = card.draft();
        let folder = !draft
            && self.state.options.group_by_project
            && t.section == Section::Active
            && !self.thread_search.active(cx);
        let outlined =
            !folder && !draft && card.group_id().is_some() && !self.thread_search.active(cx);
        let compact = folder || outlined;
        let mode = if draft {
            CardMode::Draft
        } else if folder {
            CardMode::Folder {
                multiline: self.pref_on("boring-sidebar-multiline", false),
            }
        } else if outlined {
            CardMode::Group
        } else {
            CardMode::Standard
        };
        let parked = matches!(t.section, Section::Settled | Section::Snoozed);
        let hovered =
            (!remote && pointer_row == Some(id)) || self.thread_hint.current == Some(card.row());
        let active = card.selected() && self.inbox.is_none();
        let follow_up = !active && !t.unsent && owner.sidebar_has_draft(t);
        let pen = ctx.pen;
        let fg = ctx.fg;
        let dim = ctx.dim;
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
        let ids = card_ids(host, id);
        let group = ids.group;
        let key = ids.key;
        let draft_mark = |dimmed: bool| {
            self.with_hint(
                row()
                    .id(format!("unsent-{key}"))
                    .flex_none()
                    .aria_label(ctx.tr_unsent_draft.clone())
                    .child(
                        icon("square-pen")
                            .size(px(12.))
                            .text_color(if dimmed && self.thread_hint.current != Some(card.row()) {
                                dim
                            } else {
                                pen
                            })
                            .group_hover(group.clone(), move |s| s.text_color(pen)),
                    ),
                format!("thread-control-pen-{key}"),
                ctx.tr_unsent_draft.to_string(),
                true,
                cx,
            )
        };
        let question = owner
            .questions
            .get(&id)
            .or_else(|| waiting_child.and_then(|child| owner.questions.get(&child)));
        let age = ctx
            .now
            .saturating_sub(t.settled_at.unwrap_or_else(|| t.activity_at()))
            .max(0);
        let when: SharedString = if t.running && age < 60 {
            format!("{age}s").into()
        } else if age < 60 {
            ctx.tr_now.clone()
        } else if age < 3600 {
            format!("{}m", age / 60).into()
        } else if age < 86400 {
            format!("{}h", age / 3600).into()
        } else {
            format!("{}d", age / 86400).into()
        };
        let secondary = ctx.secondary;
        let pin_focus = (t.section == Section::Pinned || t.underlying_section() == Section::Pinned)
            .then(|| control(Control::Unpin))
            .flatten();
        let pin_active = pin_focus.as_ref().is_some_and(|h| h.is_focused(window));
        let pin = || {
            let action = if owner.pref_on("confirm-unpin", false) {
                Act::Menu(Menu::ConfirmOrganize(id, Section::Active))
            } else {
                Act::Request(Request::Edit(id, Edit::Unpin))
            };
            self.with_hint(
                self.button_base(format!("unpin-{key}"), action.on_host(host), cx)
                    .aria_label(ctx.tr_unpin_thread.clone())
                    .group("unpin-thread")
                    .relative()
                    .size(px(12.))
                    .p_0()
                    .when_some(pin_focus.as_ref(), |s, h| {
                        s.track_focus(h)
                            .rounded(px(4.))
                            .focus_visible(|s| s.shadow(ctx.snooze_ring.clone()))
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
                            .text_color(fg)
                            .invisible()
                            .when(pin_active, |s| s.visible())
                            .group_hover("unpin-thread", |s| s.visible()),
                    ),
                format!("thread-control-unpin-{key}"),
                ctx.tr_unpin_thread.to_string(),
                true,
                cx,
            )
        };
        let woke = !draft
            && if remote {
                pref_uuid_lookup(&owner.state.options.preferences, "woke.", id) == Some("true")
            } else {
                ctx.has_any_woke
                    && pref_uuid_lookup(&self.state.options.preferences, "woke.", id)
                        == Some("true")
            };
        if parked && !outlined {
            let restore = control(Control::Restore);
            let restoring = restore.as_ref().is_some_and(|h| h.is_focused(window));
            let editing = self.rename_host == host && self.renaming == Some((id, false));
            let focused = moving.is_some()
                || (!remote && drag.is_none() && self.thread_has_focus(id, window))
                || restoring
                || pin_active
                || self.menu
                    == Some(host.map_or(Menu::Thread(id), |host| Menu::HostThread(host, id)))
                || editing;
            let snoozed = t.section == Section::Snoozed;
            let show_woke = !snoozed && woke;
            let highlighted = focused || hovered;
            let wake_color = ctx.wake_color;
            return col()
                .id(ids.settled)
                .group(group.clone())
                .w_full()
                .flex_none()
                .h(px(36.))
                .px(px(10.))
                .rounded(px(6.))
                .justify_center()
                .map(|s| {
                    if let Some(host) = host {
                        self.host_card_target(
                            s.hover(|s| s.bg(ctx.hover)),
                            host,
                            t,
                            &owner.desktop_host_name(cx),
                            ctx.selected_bg,
                            cx,
                        )
                    } else {
                        self.sidebar_surface_with(s, id, active, follow_up, hovered, ctx)
                            .on_click(cx.listener(move |this, event, w, cx| {
                                this.click_thread(id, event, w, cx)
                            }))
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(move |this, _, w, cx| {
                                    this.pointer_thread_menu(id, w, cx)
                                }),
                            )
                    }
                })
                .when(!draft, |r| self.with_thread_hint(r, owner, t, window, cx))
                .child(
                    row()
                        .w_full()
                        .gap(px(10.))
                        .text_color(if active || highlighted { fg } else { secondary })
                        .child(if remote {
                            owner.badge_variant(t.project, 16., !focused)
                        } else if (snoozed && active) || focused {
                            self.badge_variant_ctx(t.project, 16., false, ctx)
                        } else {
                            div()
                                .relative()
                                .flex_none()
                                .size(px(16.))
                                .child(
                                    self.badge_variant_ctx(t.project, 16., true, ctx)
                                        .opacity(0.4)
                                        .group_hover(group.clone(), |s| s.invisible()),
                                )
                                .child(
                                    self.badge_variant_ctx(t.project, 16., false, ctx)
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
                                    .group_hover(group.clone(), move |s| s.text_color(fg))
                                    .child(broadcast::label(t.title.clone(), cx)),
                            )
                        })
                        .children(
                            (remote || ctx.has_active_consoles)
                                .then(|| {
                                    owner.terminal_status_at(
                                        host,
                                        id,
                                        ctx.now,
                                        ctx.terminal_tint,
                                        cx,
                                    )
                                })
                                .flatten()
                                .map(|s| s.mr(px(16.))),
                        )
                        .when(snoozed && t.underlying_section() == Section::Pinned, |r| {
                            r.child(row().text_color(dim).child(pin()))
                        })
                        .when_some(verb, |r, (glyph, label)| {
                            r.child(self.drag_badge(glyph, label, swept))
                        })
                        .when(!preview, |r| {
                            let settled_controls = hovered || restoring;
                            let unsettle_btn = self
                                .button_base(
                                    ids.unsettle.clone(),
                                    Act::Settle(id, false).on_host(host),
                                    cx,
                                )
                                .group("restore-thread")
                                .when_some(restore.as_ref(), |s, h| {
                                    s.track_focus(h)
                                        .focus_visible(|s| s.shadow(ctx.snooze_ring.clone()))
                                })
                                .w(px(if snoozed { 24. } else { 26. }))
                                .h(px(24.))
                                .p_0()
                                .text_color(dim)
                                .hover(move |s| s.text_color(fg))
                                .when(!settled_controls, |s| {
                                    s.opacity(0.).when(!show_woke, |s| {
                                        s.group_hover(group.clone(), |s| s.opacity(1.))
                                    })
                                })
                                .aria_label(if snoozed {
                                    ctx.tr_wake_now.clone()
                                } else {
                                    ctx.tr_unsettle.clone()
                                })
                                .child(
                                    icon(if snoozed { "alarm-clock-off" } else { "undo-2" })
                                        .size(px(if snoozed { 12. } else { 14. }))
                                        .text_color(dim)
                                        .group_hover("restore-thread", move |s| s.text_color(fg)),
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, e, w, cx| {
                                        if !remote {
                                            this.press_thread(id, e, true, cx);
                                            this.focus_thread_title(id, false, w, cx);
                                        }
                                        cx.stop_propagation();
                                    }),
                                )
                                .when(!snoozed, |button| {
                                    self.with_hint(
                                        button,
                                        ids.restore_hint.clone(),
                                        ctx.tr_unsettle.to_string(),
                                        true,
                                        cx,
                                    )
                                });
                            if show_woke {
                                let badge = self.woke_badge(
                                    host,
                                    id,
                                    (ids.woke, ids.woke_hint),
                                    true,
                                    ctx,
                                    cx,
                                );
                                if settled_controls {
                                    r.child(
                                        row()
                                            .relative()
                                            .flex_none()
                                            .min_w(px(32.))
                                            .h(px(24.))
                                            .gap(px(4.))
                                            .justify_end()
                                            .child(badge)
                                            .child(unsettle_btn.flex_none().mr(px(-4.))),
                                    )
                                } else {
                                    r.child(
                                        row()
                                            .relative()
                                            .flex_none()
                                            .min_w(px(32.))
                                            .h(px(24.))
                                            .justify_end()
                                            .child(unsettle_btn.absolute().right(px(-4.)))
                                            .child(badge),
                                    )
                                }
                            } else {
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
                                                    snooze_remaining_at(t.wake, ctx.now)
                                                } else {
                                                    when
                                                }),
                                        )
                                        .child(unsettle_btn.absolute().right(px(-4.))),
                                )
                            }
                        }),
                );
        }
        let unread = t.unread.unwrap_or_else(|| {
            if remote {
                pref_uuid_lookup(&owner.state.options.preferences, "unread.", id) == Some("true")
            } else {
                ctx.has_any_unread
                    && pref_uuid_lookup(&self.state.options.preferences, "unread.", id)
                        == Some("true")
            }
        });
        let recede = !active && !draft && question.is_none() && ((!unread && !woke) || t.running);
        let can_snooze = !draft && !parked && !question.is_some_and(chat::inline_approval);
        let snooze_open =
            self.custom_snooze.host == host && can_snooze && self.menu == Some(Menu::Snooze(id));
        let origin = self
            .custom_snooze
            .origin
            .as_ref()
            .filter(|o| o.thread == id && self.custom_snooze.host == host);
        let clock_focus = can_snooze.then(|| control(Control::Snooze)).flatten();
        let settle = (!draft)
            .then(|| {
                control(if parked {
                    Control::Restore
                } else {
                    Control::Settle
                })
            })
            .flatten();
        let focused = clock_focus
            .iter()
            .chain(settle.iter())
            .any(|h| h.is_focused(window));
        let row_focus = !remote && self.thread_focus_visible(id, window);
        let clock_hover = can_snooze
            && origin.is_some_and(|o| o.hovering)
            && (snooze_open || focused || row_focus);
        // Reserve the full action width during layout. A paint-only hover would
        // leave a long project label underneath the clock and Settle button.
        let discard_focus = (draft || follow_up)
            .then(|| control(Control::Discard))
            .flatten();
        let discard_focused = discard_focus.as_ref().is_some_and(|h| h.is_focused(window));
        let show_controls = snooze_open || focused || clock_hover || hovered || discard_focused;
        let pinned = t.underlying_section() == Section::Pinned
            && moving.is_none_or(|d| d.target == Some(Section::Pinned));
        let after_mark = pinned && !outlined && layout.lines[0].first() == Some(&Item::Mark);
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
        let result = unread && !draft && !t.has_live_provider() && preparing.is_none();
        let failed = result && t.last_error == Some(true);
        let show_woke = woke
            && !draft
            && !t.has_live_provider()
            && preparing.is_none()
            && question.is_none()
            && !failed;
        let status_badge = (!draft
            && (question.is_some()
                || t.has_live_provider()
                || preparing.is_some()
                || failed
                || (!show_woke && result)))
            .then(|| {
                let light = ctx.light;
                let (glyph, label, color) = match question {
                    Some(q) if chat::inline_approval(q) => (
                        "shield-question-mark",
                        self.tr("Approval"),
                        rgb(if light { 0xbb4d00 } else { 0xffb900 }),
                    ),
                    Some(_) => (
                        "message-circle-question-mark",
                        self.tr("Input"),
                        rgb(if light { 0x4f39f6 } else { 0xa3b3ff }),
                    ),
                    None if t.background_only => {
                        ("circle-dashed", self.tr("Background"), rgb(0x51a2ff))
                    }
                    None if failed => (
                        "circle-alert",
                        self.tr("Failed"),
                        rgb(if light { 0xe7000b } else { 0xfb414a }),
                    ),
                    None if show_woke => ("alarm-clock", ctx.tr_woke.clone(), ctx.pen),
                    None if result => (
                        "circle-check",
                        self.tr("Done"),
                        rgb(if light { 0x008236 } else { 0x05df72 }),
                    ),
                    None => (
                        "circle-dashed",
                        preparing
                            .map_or_else(
                                || format!("Working {when}"),
                                |job| format!("Setting up {}s", job.started.elapsed().as_secs()),
                            )
                            .into(),
                        rgb(0x51a2ff),
                    ),
                };
                row()
                    .flex_none()
                    .gap(px(4.))
                    .font_weight(weight())
                    .text_color(color)
                    .child(icon(glyph).size(px(16.)).text_color(color))
                    .when(!outlined, |r| r.child(label))
            });
        let status = if preview {
            row()
                .h(px(16.))
                .flex_none()
                .children(verb.map(|(glyph, label)| self.drag_badge(glyph, label, false)))
        } else {
            let discard = || {
                self.with_hint(
                    self.button_base(
                        format!("discard-draft-{key}"),
                        Act::DiscardDraft(id).on_host(host),
                        cx,
                    )
                    .group("discard-draft")
                    .when_some(discard_focus.as_ref(), |r, h| {
                        r.track_focus(h)
                            .focus_visible(|s| s.shadow(ctx.snooze_ring.clone()))
                    })
                    .aria_label(ctx.tr_discard_draft.clone())
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .h(px(if draft { 12. } else { 24. }))
                    .px(px(if draft { 4. } else { 6. }))
                    .child(
                        icon("x")
                            .size(px(if draft { 12. } else { 14. }))
                            .text_color(dim)
                            .group_hover("discard-draft", move |s| s.text_color(fg)),
                    ),
                    if discard_focused {
                        SharedString::new_static("thread-control-discard")
                    } else {
                        SharedString::from(format!("thread-control-discard-{id}"))
                    },
                    ctx.tr_discard_draft.to_string(),
                    true,
                    cx,
                )
            };
            let action_width = if compact {
                22. + if follow_up { 26. } else { 0. } + if can_snooze { 24. } else { 0. }
            } else {
                match (follow_up, can_snooze) {
                    (true, true) => 110.,
                    (true, false) => 86.,
                    (false, true) => 84.,
                    (false, false) => 60.,
                }
            };
            let has_badge = status_badge.is_some();
            let woke_inline = show_woke && show_controls && !snooze_open;
            let action_controls = row()
                .when(!woke_inline, |r| {
                    r.absolute().right(px(if draft { 0. } else { -4. }))
                })
                .when(woke_inline, |r| r.flex_none().mr(px(-4.)))
                // A hidden parent drops its children from GPUI's Tab order.
                .when(!show_controls, |r| {
                    r.opacity(0.).when(!show_woke, |r| {
                        r.group_hover(group.clone(), |s| s.opacity(1.))
                    })
                })
                .when(draft || follow_up, |r| r.child(discard()))
                .when(!draft, |r| {
                    let r = if can_snooze {
                        let bounds = origin.map(|o| o.bounds.clone()).unwrap_or_default();
                        let keyboard_bounds = bounds.clone();
                        let clock = row()
                            .id(ids.snooze)
                            .group("snooze-thread")
                            .when_some(clock_focus.as_ref(), |r, focus| {
                                r.track_focus(focus)
                                    .rounded(px(6.))
                                    .focus_visible(|s| s.shadow(ctx.snooze_ring.clone()))
                            })
                            .relative()
                            .w(px(24.))
                            .h(px(20.))
                            .justify_center()
                            .cursor_pointer()
                            .aria_label(ctx.tr_snooze_thread.clone())
                            .on_key_down(cx.listener(move |this, e: &KeyDownEvent, w, cx| {
                                if e.keystroke.key == "down" && !e.keystroke.modifiers.modified() {
                                    cx.stop_propagation();
                                    w.prevent_default();
                                    this.open_clock_menu(host, id, keyboard_bounds.clone(), w, cx);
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
                                    .text_color(if clock_hover { fg } else { dim })
                                    .group_hover("snooze-thread", move |s| s.text_color(fg)),
                            )
                            .on_click(cx.listener(move |this, _, w, cx| {
                                cx.stop_propagation();
                                this.open_clock_menu(host, id, bounds.clone(), w, cx);
                            }));
                        r.child(self.with_hint(
                            clock,
                            ids.snooze_hint,
                            ctx.tr_snooze_thread.to_string(),
                            true,
                            cx,
                        ))
                    } else {
                        r
                    };
                    let (glyph, action_label) = match t.section {
                        Section::Snoozed => ("alarm-clock-off", ctx.tr_wake_now.clone()),
                        Section::Settled => ("undo-2", ctx.tr_unsettle.clone()),
                        _ => ("check", ctx.tr_settle_thread.clone()),
                    };
                    r.child(
                        self.with_hint(
                            self.button_base(ids.end, Act::Settle(id, !parked).on_host(host), cx)
                                .group("end-thread")
                                .when_some(settle.as_ref(), |r, focus| {
                                    r.track_focus(focus)
                                        .focus_visible(|s| s.shadow(ctx.snooze_ring.clone()))
                                })
                                .aria_label(action_label.clone())
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, e, _, cx| {
                                        if !remote {
                                            this.press_thread(id, e, true, cx);
                                        }
                                        cx.stop_propagation();
                                    }),
                                )
                                .h(px(20.))
                                .px(px(6.))
                                .gap(px(4.))
                                .text_size(px(12.))
                                .font_weight(FontWeight::NORMAL)
                                .text_color(dim)
                                .hover(move |s| s.text_color(fg))
                                .child(
                                    icon(glyph)
                                        .size(px(14.))
                                        .text_color(dim)
                                        .group_hover("end-thread", move |s| s.text_color(fg)),
                                )
                                .when(!compact, |s| s.child(ctx.tr_settle.clone())),
                            ids.settle_hint,
                            action_label.to_string(),
                            true,
                            cx,
                        ),
                    )
                });
            if show_woke {
                if woke_inline {
                    row()
                        .relative()
                        .justify_end()
                        .flex_none()
                        .gap(px(4.))
                        .h(px(16.))
                        .child(self.woke_badge(host, id, (ids.woke, ids.woke_hint), false, ctx, cx))
                        .child(action_controls)
                } else if show_controls {
                    row()
                        .relative()
                        .justify_end()
                        .flex_none()
                        .w(px(action_width))
                        .h(px(16.))
                        .child(action_controls)
                } else {
                    row()
                        .relative()
                        .justify_end()
                        .flex_none()
                        .min_w(px(36.))
                        .h(px(16.))
                        .child(action_controls)
                        .child(self.woke_badge(host, id, (ids.woke, ids.woke_hint), false, ctx, cx))
                }
            } else {
                row()
                    .relative()
                    .justify_end()
                    .flex_none()
                    .map(|r| {
                        if draft {
                            r.w(px(20.))
                        } else if show_controls {
                            r.w(px(action_width))
                        } else if outlined {
                            r.w(px(if has_badge { 16. } else { 0. }))
                        } else if has_badge {
                            r.min_w(px(36.))
                        } else {
                            r.w(px(36.))
                        }
                    })
                    .h(px(16.))
                    .when(!draft && !show_controls, |r| {
                        if let Some(badge) = status_badge {
                            r.child(badge.group_hover(group.clone(), |s| s.invisible()))
                        } else if !outlined && !layout.lines[layout::HIDDEN].contains(&Item::Time) {
                            r.child(
                                div()
                                    .group_hover(group.clone(), |s| s.invisible())
                                    .child(when),
                            )
                        } else {
                            r
                        }
                    })
                    .child(action_controls)
            }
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
        let mut title = broadcast::label(title, cx);
        let remote_machine = host.map(|_| broadcast::label(owner.desktop_host_name(cx), cx));
        col()
            .id(ids.thread)
            .group(group)
            .w_full()
            .min_h(px(if draft {
                layout.draft_height()
            } else if compact {
                36.
            } else if layout.fixed {
                78.
            } else {
                34.
            }))
            .flex_none()
            .px(px(10.))
            .pt(px(if compact {
                6.
            } else if draft {
                8.
            } else {
                10.
            }))
            .pb(px(if compact { 6. } else { 8. }))
            .when(outlined, |s| s.pl(px(12.)))
            .when(folder, |s| s.pl(px(36.)))
            .rounded(px(6.))
            .cursor_pointer()
            .map(|s| {
                if let Some(host) = host {
                    let warning = ctx.warning;
                    let hover = ctx.hover;
                    let s = s
                        .when(draft || follow_up, |s| s.bg(warning.opacity(0.04)))
                        .hover(move |s| {
                            s.bg(if draft || follow_up {
                                warning.opacity(0.08)
                            } else {
                                hover
                            })
                        });
                    self.host_card_target(
                        s,
                        host,
                        t,
                        remote_machine.as_deref().unwrap_or(""),
                        ctx.selected_bg,
                        cx,
                    )
                } else {
                    self.sidebar_surface_with(
                        s,
                        id,
                        active,
                        draft || follow_up,
                        clock_hover || hovered,
                        ctx,
                    )
                    .on_click(
                        cx.listener(move |this, event, w, cx| this.click_thread(id, event, w, cx)),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, _, w, cx| this.pointer_thread_menu(id, w, cx)),
                    )
                }
            })
            .when(!draft, |r| self.with_thread_hint(r, owner, t, window, cx))
            .child({
                // The draft block uses a fixed two-line arrangement even when
                // the user customizes the layout of existing conversations.
                let layout = if draft { &*DEFAULT_LAYOUT } else { layout };
                let mut status = Some(status);
                layout.draw_card(secondary, marks, mode, |item| match item {
                    Item::Mark if after_mark => Some(
                        row()
                            .gap(px(6.))
                            .flex_none()
                            .child(if remote {
                                owner.project_badge_at(t.project, 16.)
                            } else {
                                self.badge_variant_ctx(t.project, 16., false, ctx)
                            })
                            .child(pin())
                            .into_any_element(),
                    ),
                    Item::Mark => Some(
                        if remote {
                            owner.project_badge_at(t.project, 16.)
                        } else {
                            self.badge_variant_ctx(t.project, 16., false, ctx)
                        }
                        .into_any_element(),
                    ),
                    Item::Project => Some(
                        div()
                            .min_w_0()
                            .when(draft, |r| r.font_weight(weight()))
                            .truncate()
                            .child(if remote {
                                SharedString::from(
                                    t.project
                                        .map_or_else(
                                            || owner.scratch_project_name(),
                                            |id| owner.group_label(id),
                                        )
                                        .to_owned(),
                                )
                            } else {
                                ctx.local_project_label(self, t.project)
                            })
                            .into_any_element(),
                    ),
                    Item::Time => status.take().map(IntoElement::into_any_element),
                    Item::Title
                        if self.rename_host == host && self.renaming == Some((id, false)) =>
                    {
                        Some(self.rename_box(false).flex_1().into_any_element())
                    }
                    Item::Title => Some(
                        layout
                            .title(
                                std::mem::take(&mut title),
                                if draft {
                                    fg.opacity(0.90)
                                } else if recede
                                    && moving.is_none()
                                    && !row_focus
                                    && !clock_hover
                                    && !hovered
                                {
                                    fg.opacity(0.75)
                                } else {
                                    fg
                                },
                            )
                            .when(compact, |r| {
                                r.text_size(px(13.)).line_clamp(1).max_h(px(20.)).truncate()
                            })
                            .when(recede, |r| r.font_weight(FontWeight::NORMAL))
                            .into_any_element(),
                    ),
                    Item::Host if !draft || remote => Some(
                        layout
                            .label(
                                item,
                                owner.machine_glyph(),
                                if layout.compact_host {
                                    String::new()
                                } else if let Some(machine) = &remote_machine {
                                    machine.clone()
                                } else {
                                    ctx.local_machine.to_string()
                                },
                            )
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
                    Item::Terminals if !draft => (remote || ctx.has_active_consoles)
                        .then(|| owner.terminal_status_at(host, id, ctx.now, ctx.terminal_tint, cx))
                        .flatten()
                        .map(IntoElement::into_any_element),
                    Item::Subagents if !draft && agents > 0 => self
                        .running_agent_badge(&key, agents, dim, cx)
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

    fn toggle_project_folder(&mut self, folder: Folder, cx: &mut Context<Self>) {
        if let Err(e) = self.device_sidebar.toggle_project(folder.scope) {
            self.toast = Some(format!("Could not remember folder expansion. {e}"));
        }
        cx.notify();
    }

    fn sort_sidebar_section(&self, threads: &mut [Card<'_>], section: Section, working: bool) {
        if threads.len() <= 1 {
            return;
        }
        // The order must also apply to keyboard shortcuts and the selection
        // after settling a thread. A draft edit does not count as a new run.
        if section == Section::Settled {
            threads.sort_by_key(|card| {
                let t = card.thread;
                // Imported logs and batch actions often settle together.
                // Preserve conversation recency when their clocks tie.
                (
                    std::cmp::Reverse(t.settled_at.unwrap_or(t.updated)),
                    std::cmp::Reverse(t.latest_user_at),
                    std::cmp::Reverse(t.created_at_ms),
                    t.id,
                )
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
            threads.sort_by_cached_key(|card| {
                // Group members have a stable position while their runs come and go.
                // Only an actual pin determines a group's place among other pins.
                let t = card.thread;
                (
                    section == Section::Pinned && t.section != section,
                    t.sidebar_order(section),
                )
            });
        } else if working || self.state.options.group_by_project && section == Section::Active {
            // Working and project folders follow sends, independent of a chat's
            // manually chosen Active position or time of return from a shelf.
            threads.sort_by_key(|card| {
                let t = card.thread;
                let created = t.created_at_ms.unwrap_or_default();
                let sent = t.latest_user_at.unwrap_or_default().saturating_mul(1000);
                (std::cmp::Reverse(sent.max(created)), t.id, card.host)
            });
        }
        if !working
            && section != Section::Settled
            && !(section == Section::Active && self.state.options.group_by_project)
        {
            groups::gather(threads, section);
        }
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
        groups::gather(rows, Section::Settled);
        total - rows.len()
    }

    fn show_more_settled(
        &self,
        hidden: usize,
        ctx: &SidebarRenderCtx<'_>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let count = hidden.min(SETTLED_PAGE_SIZE);
        let fg = ctx.fg;
        let hover = ctx.hover;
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
            .text_color(ctx.dim)
            .hover(move |s| s.bg(hover).text_color(fg))
            .child(
                icon("chevron-down")
                    .size(px(16.))
                    .group_hover("more-settled", move |s| s.text_color(fg)),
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
    fn ordered_rows(&self, others: &[(EntityId, &Workspace)]) -> Vec<Row> {
        let visible = self.sidebar_cards(others.iter().copied());
        let shelves = self.shelves(&visible);
        let mut rows = shelves
            .drafts
            .iter()
            .map(|card| card.row())
            .collect::<Vec<_>>();
        for (label, section, working, mut threads) in shelves.sections() {
            let expanded = matches!(label, "Active" | "Pinned")
                || self
                    .state
                    .options
                    .preferences
                    .get(shelf_expanded_key(label))
                    .is_some_and(|v| v == "true");
            self.sort_sidebar_section(&mut threads, section, working);
            if section == Section::Settled {
                self.page_settled(&mut threads);
            }
            let folders =
                self.state.options.group_by_project && section == Section::Active && !working;
            if folders {
                for folder in self.project_folders(&threads, others) {
                    rows.extend(folder.shown.into_iter().map(|card| card.row()));
                }
            } else {
                rows.extend(
                    threads
                        .into_iter()
                        .filter(|card| {
                            (expanded && self.group_row_visible(*card, section)) || card.selected()
                        })
                        .map(|card| card.row()),
                );
            }
        }
        rows
    }
    pub(super) fn next_sidebar_thread(&self, cx: &App) -> Option<(Option<EntityId>, Id)> {
        let rows = self.ordered_rows(&self.other_hosts(cx));
        match self.neighboring_row(true, &rows)? {
            Row::Thread(id) => Some((None, id)),
            Row::Host(host, id) => Some((Some(host), id)),
            _ => None,
        }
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
        let rows = self.ordered_rows(&self.other_hosts(cx));
        // Traversal wraps, unlike Send and next. A filtered-out thread has
        // no position, so enter the visible list from the appropriate end.
        let current = self.selected.map(Row::Thread);
        let target = self
            .neighboring_row(next, &rows)
            .or_else(|| if next { rows.first() } else { rows.last() }.copied())?;
        (Some(target) != current).then(|| target.open()).flatten()
    }

    pub(super) fn numbered_thread_shortcut(&self, index: usize, cx: &App) -> Option<Act> {
        self.ordered_rows(&self.other_hosts(cx)).get(index)?.open()
    }

    // Capture the order while the current thread still occupies its row.
    fn following_sidebar_threads(&self, selected: Id) -> Vec<selection::ThreadKey> {
        // Use the order that was actually rendered, including collapsed
        // folders and other machines. The drawer may have no mounted rows.
        let mut rendered = self
            .area_focus
            .rows
            .order
            .iter()
            .filter_map(|(row, _)| row.thread_key())
            .collect::<Vec<_>>();
        if let Some(i) = rendered.iter().position(|key| *key == (None, selected)) {
            rendered.rotate_left(i + 1);
            rendered.pop();
            return rendered;
        }
        let visible = self.sidebar_cards([]);
        let mut order = Vec::new();
        for (label, section, working, mut threads) in
            self.shelves(&visible).sections().into_iter().take(3)
        {
            let expanded = !working || self.pref_on(shelf_expanded_key(label), false);
            self.sort_sidebar_section(&mut threads, section, working);
            order.extend(
                threads
                    .into_iter()
                    .filter(|card| {
                        (expanded && self.group_row_visible(*card, section))
                            || card.thread.id == selected
                    })
                    .map(|card| card.thread.id),
            );
        }
        if let Some(i) = order.iter().position(|id| *id == selected) {
            order.rotate_left(i + 1);
            order.pop();
        }
        order.into_iter().map(|id| (None, id)).collect()
    }

    pub(super) fn thread_list(
        &self,
        rows: &mut SidebarRows,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let layout = read_sidebar_layout(self);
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
        let scroll_bucket =
            (unscale_px(-self.area_focus.row_scroll.offset().y).max(0.0) / 75.0) as i32;
        let last_scroll_bucket = std::rc::Rc::new(std::cell::Cell::new(scroll_bucket));
        let mut list = col()
            .id("threads")
            .when(cfg!(target_os = "linux"), |s| {
                s.on_mouse_up(MouseButton::Right, cx.listener(Self::desktop_edit_menu))
            })
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.area_focus.row_scroll)
            .on_scroll(cx.listener(move |this, _event, _, cx| {
                #[cfg(target_os = "linux")]
                adjust_wheel_step(&this.area_focus.row_scroll, _event);
                let bucket =
                    (unscale_px(-this.area_focus.row_scroll.offset().y).max(0.0) / 75.0) as i32;
                let bucket_changed =
                    last_scroll_bucket.replace(bucket) != bucket && this.state.threads.len() > 10;
                if this.thread_hint.clear() || bucket_changed {
                    cx.notify();
                }
            }))
            .px(px(8.))
            .pt(px(2.))
            .gap(px(2.));
        if let Some(woke_id) = self.check_selected_woke_dismiss(cx) {
            rows.skip_divider();
            let pending = std::cell::Cell::new(Some(woke_id));
            let weak = cx.weak_entity();
            list = list.child(
                canvas(
                    move |_, _, cx| {
                        if let Some(id) = pending.take() {
                            let weak = weak.clone();
                            cx.defer(move |cx| {
                                if let Some(ws) = weak.upgrade() {
                                    ws.update(cx, |this, cx| this.dismiss_woke(id, cx));
                                }
                            });
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_0(),
            );
        }
        let visible = self.sidebar_cards(others.iter().copied());
        // A project with only settled threads keeps its Settled shelf below
        // the empty-state action. An environment filter never closes the chat.
        let only_settled = !visible.is_empty()
            && visible
                .iter()
                .all(|c| c.thread.section == Section::Settled && !c.draft());
        let mut has_folders = false;
        if visible.is_empty() || only_settled {
            let projects = self.sidebar_projects(&others);
            let selected = projects
                .iter()
                .filter(|(p, _, _)| self.project_filter.contains(&p.key))
                .collect::<Vec<_>>();
            has_folders = self.state.options.group_by_project
                && (!selected.is_empty()
                    || self.project_filter.is_empty()
                        && projects.iter().any(|(_, _, pinned)| *pinned));
            let draft = self.current().is_some_and(|t| {
                t.unsent
                    && self.in_project_scope(t.project)
                    && (!self.composer_text_state.is_blank
                        || !self
                            .attachments
                            .get(&t.id)
                            .unwrap_or(&t.draft_files)
                            .is_empty())
            });
            if !has_folders && !draft && (!only_settled || !selected.is_empty()) {
                let mut placeholder = col().items_center().mt(px(22.)).mx(px(8.)).gap(px(7.));
                let (label, button) = if !selected.is_empty() {
                    let scope = match selected.as_slice() {
                        [(p, owner, _)] => owner.group_label(p.id),
                        _ => "these projects",
                    };
                    let label = if visible.is_empty() {
                        format!("No threads in {scope} yet")
                    } else {
                        format!("No active threads in {scope}")
                    };
                    (
                        SharedString::from(label),
                        Some(("all-projects", Act::Filter(None), "Show all projects")),
                    )
                } else if !self.sidebar_visible()
                    || others.iter().any(|(_, o)| !o.sidebar_visible())
                {
                    (
                        self.tr("No threads in the selected environments"),
                        Some((
                            "all-environments",
                            Act::ShowAllEnvironments,
                            "Show all environments",
                        )),
                    )
                } else if self.state.projects.is_empty()
                    && self.selected.is_none()
                    && projects.is_empty()
                {
                    (
                        self.tr("No projects yet"),
                        Some(("sidebar-add", Act::Menu(Menu::AddProject), "Add project")),
                    )
                } else {
                    (self.tr("No threads yet"), None)
                };
                placeholder =
                    placeholder.child(small().text_color(self.dim()).text_center().child(label));
                if let Some((id, action, text)) = button {
                    placeholder = placeholder.child(
                        self.border_button(id, action, cx)
                            .tab_index(0)
                            .focus_visible(|s| s.shadow(self.inset_focus_ring(1.)))
                            .bg(rgba(0))
                            .text_size(px(11.))
                            .h(px(26.))
                            .text_color(self.dim())
                            .when(id == "sidebar-add", |s| s.child(icon("plus").size(px(12.))))
                            .child(self.tr(text)),
                    );
                }
                rows.skip_divider();
                list = list.child(placeholder);
            }
            if visible.is_empty() && !has_folders {
                return list;
            }
        }
        let ctx = SidebarRenderCtx::new(self, cx);
        let inset_ring_0 = self.inset_focus_ring(0.);
        let mut shelves = self.shelves(&visible);
        let drafts = std::mem::take(&mut shelves.drafts);
        let draft_count = drafts.len();
        let pinned_count = shelves.pinned.len();
        let has_drafts = !drafts.is_empty();
        let has_threads = visible.len() > drafts.len();
        for (i, card) in drafts.into_iter().enumerate() {
            list = list.child(
                self.sidebar_card_with(card, &layout, pointer_row, Some(rows), &ctx, window, cx)
                    .track_focus(rows.add(card.row(), self, cx))
                    .when(
                        card.host.is_none() && self.thread_focus_visible(card.thread.id, window),
                        |r| r.shadow(inset_ring_0.clone()),
                    )
                    .when(i > 0, |s| s.mt(px(3.))),
            );
        }
        if has_drafts {
            rows.skip_divider();
            list = list.child(
                div()
                    .flex_none()
                    .mx(px(10.))
                    .my(px(7.))
                    .h(px(1.))
                    .bg(ctx.edge),
            );
        }
        if only_settled && !has_folders && self.project_filter.is_empty() {
            list = list.pt_0();
        }
        let mut bottom_aligned = false;
        let mut has_snoozed = false;
        let drag = self.dragging_thread().filter(|d| d.reserve_slot());
        let mut has_pins = false;
        if let Some(d) = drag
            && matches!(d.from, Section::Pinned | Section::Active)
        {
            // The two drop labels take space above the bottom-aligned shelves.
            list = list.pb(px(if d.from == Section::Pinned { 24. } else { 48. }));
        }
        let prefs = &self.state.options.preferences;
        for (label, section, working, mut threads) in shelves.sections() {
            let collapsible = !matches!(label, "Active" | "Pinned");
            let folded = collapsible
                && !prefs
                    .get(shelf_expanded_key(label))
                    .is_some_and(|v| v == "true");
            if !folded {
                self.sort_sidebar_section(&mut threads, section, working);
            }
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
                            .border_color(ctx.fg.opacity(0.25))
                            .text_color(ctx.fg.opacity(0.8))
                            .text_size(px(12.))
                            .justify_center()
                            .child(self.tr("Active")),
                    );
                }
            }
            let folders =
                self.state.options.group_by_project && section == Section::Active && !working;
            if section == Section::Pinned {
                has_pins = !threads.is_empty();
            }
            if threads.is_empty() && !(label == "Settled" && has_threads) && !folders {
                continue;
            }
            if collapsible {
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
                list = list.child(
                    self.button_base(label, Act::Fold(label.into()), cx)
                        .track_focus(rows.add(Row::Shelf(label), self, cx))
                        .focus_visible(|s| s.shadow(inset_ring_0.clone()))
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
                                    ctx.fg.opacity(0.8)
                                }
                            } else {
                                ctx.dim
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
                            self.sidebar_card_with(
                                card,
                                &layout,
                                pointer_row,
                                Some(rows),
                                &ctx,
                                window,
                                cx,
                            )
                            .track_focus(rows.add(
                                card.row(),
                                self,
                                cx,
                            )),
                        );
                    }
                    continue;
                }
            }
            let mut settled_counts = HashMap::<Id, usize>::new();
            if section == Section::Settled {
                for id in threads.iter().filter_map(|c| c.group_id()) {
                    *settled_counts.entry(id).or_default() += 1;
                }
            }
            let hidden = if section == Section::Settled {
                self.page_settled(&mut threads)
            } else {
                0
            };
            if folders {
                for (i, folder) in self.project_folders(&threads, &others).iter().enumerate() {
                    list = list.child(
                        self.project_folder_heading(folder, &ctx, cx)
                            .track_focus(rows.add(Row::Folder(folder.key), self, cx))
                            .when(i > 0 || has_pins || has_drafts, |s| s.mt(px(6.))),
                    );
                    for &card in &folder.shown {
                        list = list.child(
                            self.sidebar_card_with(
                                card,
                                &layout,
                                pointer_row,
                                Some(rows),
                                &ctx,
                                window,
                                cx,
                            )
                            .track_focus(rows.add(card.row(), self, cx))
                            .mt(px(-1.)),
                        );
                    }
                    if let Some(more) = self.folder_more(folder, cx) {
                        list = list.child(more.track_focus(rows.add(
                            Row::FolderMore(folder.key),
                            self,
                            cx,
                        )));
                    }
                }
                continue;
            }
            let is_default_layout = *layout == *DEFAULT_LAYOUT;
            let cull_active = section == Section::Active
                && !threads.iter().any(|c| c.group_id().is_some())
                && (is_default_layout || layout.fixed)
                && drag.is_none()
                && threads.len() > 10
                && self.renaming.is_none()
                && self.area_focus.rows.focused_handle(window).is_none();
            let est_card_h = if layout.fixed {
                layout.draft_height()
            } else {
                74.0
            };
            let sidebar_scroll_y = unscale_px(-self.area_focus.row_scroll.offset().y).max(0.0);
            let sidebar_vp_h = (unscale_px(window.viewport_size().height) - 120.0).max(200.0);
            let sidebar_win_top = (sidebar_scroll_y - 300.0).max(0.0);
            let sidebar_win_bot = sidebar_scroll_y + sidebar_vp_h + 300.0;
            let mut active_cursor_y = (draft_count + pinned_count) as f32 * (est_card_h + 3.0);
            let mut last_group = None;
            let mut active_group = false;
            for (index, card) in threads.iter().copied().enumerate() {
                if let Some(group) = card.thread_group() {
                    if last_group != Some(group.id) {
                        let len = threads[index..]
                            .iter()
                            .take_while(|c| c.group_id() == Some(group.id))
                            .count();
                        let more = settled_counts.get(&group.id).is_some_and(|n| *n > len);
                        let members = &threads[index..index + len];
                        active_group = members.iter().any(|c| c.selected());
                        let heading = self.group_heading(section, group, members, more, cx);
                        list = list.child(heading.track_focus(rows.add(
                            Row::Group(section, group.id),
                            self,
                            cx,
                        )));
                    }
                    last_group = Some(group.id);
                    if !self.group_row_visible(card, section) {
                        continue;
                    }
                } else {
                    last_group = None;
                }
                let gap = matches!(section, Section::Active | Section::Pinned)
                    && (index > 0 || (section == Section::Active && has_pins && drag.is_none()));
                if cull_active {
                    let row_top = active_cursor_y;
                    let row_bot = row_top + est_card_h + if gap { 3.0 } else { 0.0 };
                    active_cursor_y = row_bot;
                    let keep = index < 2
                        || card.selected()
                        || pointer_row == Some(card.thread.id)
                        || (row_bot >= sidebar_win_top && row_top <= sidebar_win_bot);
                    if !keep {
                        let focus = rows.add(card.row(), self, cx);
                        list = list.child(
                            div()
                                .w_full()
                                .flex_none()
                                .h(px(est_card_h))
                                .when(gap, |s| s.mt(px(3.)))
                                .track_focus(focus),
                        );
                        continue;
                    }
                }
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
                let content = self
                    .sidebar_card_with(card, &layout, pointer_row, Some(rows), &ctx, window, cx)
                    .track_focus(rows.add(card.row(), self, cx));
                if let Some(group) = card.thread_group() {
                    let last = self.device_sidebar.collapsed(section, group.id)
                        || threads.get(index + 1).and_then(|card| card.group_id())
                            != Some(group.id);
                    list = list.child(
                        self.group_row(content, group, active_group, last)
                            .mt(px(-1.)),
                    );
                } else {
                    list = list.child(content.when(gap, |s| s.mt(px(3.))).when(
                        matches!(section, Section::Settled | Section::Snoozed),
                        |s| s.mt(px(-1.)),
                    ));
                }
            }
            if hidden > 0 {
                list = list.child(
                    self.show_more_settled(hidden, &ctx, cx)
                        .track_focus(rows.add(Row::More, self, cx)),
                );
            }
        }
        list
    }
}
