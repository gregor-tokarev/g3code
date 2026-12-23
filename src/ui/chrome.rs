use super::*;

pub(super) mod project_icons;

pub(super) const PULL_REQUEST_ICON: &str = "git-pull-request-arrow";
const DEFAULT_SIDEBAR_WIDTH: f32 = 256.;
const SIDEBAR_WIDTH_FILE: &str = "chat_thread_sidebar_width";
const TITLE_MENU_OPEN_DELAY_MS: u64 = 400;

struct PendingTitleMenu {
    workspace: EntityId,
    thread: Id,
    _task: Task<()>,
}

thread_local! {
    static PENDING_TITLE_MENU: std::cell::RefCell<Option<PendingTitleMenu>> =
        const { std::cell::RefCell::new(None) };
    static HYDRATED_SIDEBAR_WIDTH: std::cell::RefCell<HashSet<EntityId>> =
        std::cell::RefCell::new(HashSet::new());
}

fn cancel_pending_title_menu(workspace: EntityId) {
    PENDING_TITLE_MENU.with(|slot| {
        let mut slot = slot.borrow_mut();
        if slot.as_ref().is_some_and(|p| p.workspace == workspace) {
            *slot = None;
        }
    });
}

fn has_pending_title_menu(workspace: EntityId) -> bool {
    PENDING_TITLE_MENU.with(|slot| {
        slot.borrow()
            .as_ref()
            .is_some_and(|p| p.workspace == workspace)
    })
}

pub(super) struct ChromeAssets;

// GPUI advances three 20px lines per X11 wheel notch. Apply the other
// 60px of Chromium's step only for vertical, discrete wheel events.
#[cfg(target_os = "linux")]
pub(super) fn adjust_wheel_step(scroll: &ScrollHandle, event: &ScrollEvent) {
    if let ScrollDelta::Lines(lines) = event.delta
        && lines.x == 0.
        && !event.modifiers.control
    {
        let mut offset = scroll.offset();
        offset.y += px(20.) * lines.y;
        scroll.set_offset(offset);
    }
}

pub(super) struct HoverHint {
    pub(super) trigger: SharedString,
    visible: bool,
    _delay: Task<()>,
}

impl HoverHint {
    pub(super) fn visible(&self) -> bool {
        self.visible
    }
}

// When the breadcrumb gets tight, keep the project suffix beside the ellipsis.
// GPUI measures the whole name before applying the affix, so short labels stay intact.
fn project_overflow(name: &str) -> TextOverflow {
    use unicode_segmentation::UnicodeSegmentation;

    let last_segment = name.rsplit_once('/').map(|(_, tail)| tail.chars().count());
    let keep = last_segment.filter(|n| (1..=16).contains(n)).unwrap_or(10);
    if name.chars().count() <= keep + 4 {
        return TextOverflow::Truncate("…".into());
    }
    let (cut, _) = name.char_indices().rev().nth(keep - 1).unwrap();
    let mut split = cut;
    if !name[..cut].ends_with(['-', '_', '.', '/']) {
        let mut words = name
            .match_indices(['-', '_', '.', '/'])
            .map(|(index, _)| index + 1)
            .filter(|&index| (4..=16).contains(&name[index..].chars().take(17).count()));
        split = words
            .clone()
            .find(|&index| index > cut)
            .or_else(|| words.rfind(|&index| index < cut && name[..index].chars().count() > 4))
            .unwrap_or(cut);
    }
    let tail = name
        .grapheme_indices(true)
        .rev()
        .find(|&(index, _)| index <= split)
        .map_or(cut, |(index, _)| index);
    TextOverflow::Truncate(format!("…{}", &name[tail..]).into())
}

impl AssetSource for ChromeAssets {
    fn load(&self, path: &str) -> anyhow::Result<Option<std::borrow::Cow<'static, [u8]>>> {
        use std::borrow::Cow;
        use std::sync::{LazyLock, Mutex};
        static CACHE: LazyLock<Mutex<HashMap<String, Option<&'static [u8]>>>> =
            LazyLock::new(|| Mutex::new(HashMap::new()));
        if path == "g3-wordmark.svg" {
            return Ok(Some(Cow::Borrowed(include_bytes!(
                "../../assets/g3-wordmark.svg"
            ))));
        }
        let cacheable = path.starts_with("icons/")
            || (path.starts_with("project-icons/") && path.ends_with(".svg"));
        if cacheable
            && let Ok(cache) = CACHE.lock()
            && let Some(entry) = cache.get(path)
        {
            return Ok(entry.map(Cow::Borrowed));
        }
        if let Some(name) = path
            .strip_prefix("project-icons/")
            .and_then(|s| s.strip_suffix(".svg"))
        {
            let bytes = project_icons::svg(name);
            if let Ok(mut cache) = CACHE.lock()
                && cache.len() < 512
            {
                let stored = bytes.map(|v| -> &'static [u8] { Box::leak(v.into_boxed_slice()) });
                cache.insert(path.to_owned(), stored);
                return Ok(stored.map(Cow::Borrowed));
            }
            return Ok(bytes.map(Cow::Owned));
        }
        let data = kit::assets::AllAssets.load(path)?;
        // The desktop stylesheet renders Lucide's default 2-unit paths at 1.75 units.
        if path.starts_with("icons/") {
            let rewritten = if let Some(bytes) = data.as_ref()
                && let Ok(svg) = std::str::from_utf8(bytes)
                && svg.contains(r#"stroke-width="2""#)
            {
                Some(Cow::Owned(
                    svg.replace(r#"stroke-width="2""#, r#"stroke-width="1.75""#)
                        .into_bytes(),
                ))
            } else {
                data
            };
            if let Ok(mut cache) = CACHE.lock()
                && cache.len() < 512
            {
                let stored = rewritten.map(|cow| -> &'static [u8] {
                    match cow {
                        Cow::Borrowed(slice) => slice,
                        Cow::Owned(vec) => Box::leak(vec.into_boxed_slice()),
                    }
                });
                cache.insert(path.to_owned(), stored);
                return Ok(stored.map(Cow::Borrowed));
            }
            return Ok(rewritten);
        }
        Ok(data)
    }
    fn list(&self, path: &str) -> anyhow::Result<Vec<SharedString>> {
        kit::assets::AllAssets.list(path)
    }
}

pub(super) fn row() -> Div {
    div().flex().flex_row().items_center()
}
pub(super) fn col() -> Div {
    div().flex().flex_col()
}
pub(super) fn spacer() -> Div {
    div().flex_1()
}
pub(super) fn send_arrow() -> Svg {
    svg()
        .data(include_bytes!("../../assets/send-arrow.svg").as_slice())
        .size(px(14.))
        .flex_none()
}
pub(super) fn icon(name: &'static str) -> Svg {
    let image = match name {
        "github" => svg().data(include_bytes!("../../assets/providers/github.svg").as_slice()),
        "machine-linux" => svg().data(include_bytes!("../../assets/machine-linux.svg").as_slice()),
        "machine-mini" => svg().data(include_bytes!("../../assets/machine-mini.svg").as_slice()),
        "machine-studio" => {
            svg().data(include_bytes!("../../assets/machine-studio.svg").as_slice())
        }
        _ => svg().path(project_icons::path(name)),
    };
    image.text_color(rgb(0x969696)).size(px(16.)).flex_none()
}
pub(super) fn weight() -> FontWeight {
    FontWeight::MEDIUM
}
pub(super) fn small() -> Div {
    div().text_size(px(12.)).line_height(px(17.))
}
pub(super) fn title(label: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(16.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(label.into())
}
pub(super) fn muted_label(text: impl Into<SharedString>) -> Div {
    small().text_color(rgb(0x888888)).child(text.into())
}

impl Workspace {
    // A row can own the action (New project, pairing) or attach an
    // independent click target to the mark (Git file selection).
    pub(super) fn checkbox_mark(&self, checked: bool, mixed: bool, compact: bool) -> Div {
        let mark = row()
            .justify_center()
            .size(px(if compact { 18. } else { 16. }))
            .flex_none()
            .rounded(px(4.));
        let size = px(if compact { 14. } else { 12. });
        if checked && !mixed {
            // The indicator covers the whole control including its border.
            return mark.bg(self.settings_accent()).child(
                svg()
                    .data(br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M5.252 12.7 10.2 18.63 18.748 5.37" fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round" stroke-width="3"/></svg>"#.as_slice())
                    .size(size)
                    .text_color(rgb(0xffffff)),
            );
        }
        let light = self.state.options.light;
        let input = self.scheme_color(
            "edge",
            if light {
                rgb(0xd4d4d8)
            } else {
                rgba(0xffffff1c)
            },
        );
        let inset = if light {
            rgba(0x0000000a)
        } else {
            rgba(0xffffff0f)
        };
        mark.bg(if light { self.bg() } else { input.opacity(0.32) })
            .border_1()
            .border_color(input)
            .shadow(vec![
                BoxShadow {
                    color: rgba(0x0000000d).into(),
                    offset: point(px(0.), px(1.)),
                    blur_radius: px(2.),
                    spread_radius: px(0.),
                    inset: false,
                },
                BoxShadow {
                    color: inset.into(),
                    offset: point(px(0.), px(if light { -1. } else { 1. })),
                    blur_radius: px(0.),
                    spread_radius: px(0.),
                    inset: true,
                },
            ])
            .when(mixed, |s| s.child(
                svg()
                    .data(br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M5.252 12h13.496" stroke="currentColor" stroke-linecap="round" stroke-width="3"/></svg>"#.as_slice())
                    .size(size)
                    .text_color(self.fg()),
            ))
    }

    /// The check fills the entire square. Draw the contrasting focus line
    /// inside its blue edge so the check cannot paint over an inset shadow.
    pub(super) fn focus_checkbox(&self, mark: Div, checked: bool) -> Div {
        if !checked {
            return mark.border_2().border_color(self.settings_accent());
        }
        mark.relative().child(
            div()
                .absolute()
                .inset(px(2.))
                .rounded(px(2.))
                .border_1()
                .border_color(self.bg()),
        )
    }

    pub(super) fn inset_focus_ring(&self, offset: f32) -> Vec<BoxShadow> {
        let accent = self.scheme_color(
            "accent",
            rgb(if self.state.options.light {
                0x1b4ed8
            } else {
                0x346bf1
            }),
        );
        [(accent, offset + 2.), (self.bg(), offset)]
            .into_iter()
            .filter(|(_, spread)| *spread > 0.)
            .map(|(color, spread)| BoxShadow {
                color: color.into(),
                spread_radius: px(spread),
                offset: Point::default(),
                blur_radius: px(0.),
                inset: true,
            })
            .collect()
    }

    pub(super) fn outline_fill(&self) -> Rgba {
        self.scheme_color(
            "surface",
            rgb(if self.state.options.light {
                0xffffff
            } else {
                0x090909
            }),
        )
    }

    pub(super) fn bg(&self) -> Rgba {
        self.scheme_color(
            "bg",
            rgb(if self.state.options.light {
                0xfcfcfc
            } else {
                0x000000
            }),
        )
    }
    pub(super) fn fg(&self) -> Rgba {
        self.text_contrast(self.base_fg())
    }
    pub(super) fn base_fg(&self) -> Rgba {
        self.base_color(
            "fg",
            rgb(if self.state.options.light {
                0x18181b
            } else {
                0xf5f5f5
            }),
        )
    }
    pub(super) fn dim(&self) -> Rgba {
        self.scheme_color(
            "dim",
            rgb(if self.state.options.light {
                0x71717a
            } else {
                0xa1a1a1
            }),
        )
    }
    pub(super) fn edge(&self) -> Rgba {
        self.scheme_color(
            "edge",
            rgb(if self.state.options.light {
                0xe4e4e7
            } else {
                0x191919
            }),
        )
    }
    pub(super) fn surface(&self) -> Rgba {
        self.scheme_color(
            "surface",
            rgb(if self.state.options.light {
                0xffffff
            } else {
                0x0e0e0e
            }),
        )
    }
    pub(super) fn over(&self) -> Rgba {
        self.scheme_color(
            "over",
            rgb(if self.state.options.light {
                0xe7e7e9
            } else {
                0x1a1a1a
            }),
        )
    }
    pub(super) fn button(
        &self,
        id: impl Into<SharedString>,
        action: Act,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        self.button_base(id, action, cx)
            .hover(|s| s.bg(self.over()))
    }
    pub(super) fn button_base(
        &self,
        id: impl Into<SharedString>,
        action: Act,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        row()
            .id(id.into())
            .cursor_pointer()
            .justify_center()
            .flex_none()
            .h(px(28.))
            .rounded(px(7.))
            .gap(px(5.))
            .px(px(8.))
            .font_weight(weight())
            .whitespace_nowrap()
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.activate(action.clone(), window, cx);
            }))
    }
    pub(super) fn shortcut_hint(&self, label: &str, command: &str) -> String {
        let label = self.localized(label);
        let key = self.binding(command);
        if key.is_empty() {
            label.into()
        } else {
            format!("{label} ({})", shortcuts::label(key))
        }
    }

    pub(super) fn start_hover_hint(&mut self, trigger: SharedString, cx: &mut Context<Self>) {
        let hover_delay = if trigger == "submit-project" {
            700
        } else {
            350
        };
        let observed = trigger.clone();
        let delay = cx.spawn(async move |weak, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(hover_delay))
                .await;
            let _ = weak.update(cx, |this, cx| {
                if let Some(hint) = &mut this.hint
                    && hint.trigger == observed
                {
                    hint.visible = true;
                    cx.notify();
                }
            });
        });
        self.hint = Some(HoverHint {
            trigger,
            visible: false,
            _delay: delay,
        });
    }

    // Keep the label centered on its trigger even when the pointer moves.
    pub(super) fn with_hint(
        &self,
        button: Stateful<Div>,
        trigger: impl Into<SharedString>,
        label: String,
        above: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let trigger = trigger.into();
        let anchor = if trigger.starts_with("thread-control-restore-") {
            Anchor::LeftCenter
        } else if trigger.starts_with("details-git-disabled-") {
            Anchor::RightCenter
        } else if trigger == "host-pressure" {
            Anchor::BottomLeft
        } else if trigger == "details-git-blocked" {
            Anchor::TopRight
        } else if above {
            Anchor::BottomCenter
        } else {
            Anchor::TopCenter
        };
        self.placed_hint(button, trigger, label, anchor, cx)
    }

    pub(super) fn placed_hint(
        &self,
        button: Stateful<Div>,
        trigger: SharedString,
        label: String,
        anchor: Anchor,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let branch_help = trigger == "start-ref-toggle";
        let selected_hint = trigger.starts_with("term-")
            || matches!(trigger.as_ref(), "panel-left-close" | "panel-left");
        let beside = anchor == Anchor::LeftCenter;
        let before = anchor == Anchor::RightCenter;
        let align_end = anchor == Anchor::TopRight;
        let align_start = anchor == Anchor::BottomLeft;
        let above = anchor == Anchor::BottomCenter;
        let file_option = trigger.starts_with("file-option-");
        let file_path = file_option || trigger.starts_with("file-path-");
        let side_gap = if file_option { 4. } else { 6. };
        let max_width = if branch_help {
            288.
        } else if (before && !file_option) || align_end {
            448.
        } else {
            320.
        };
        let keyboard = self.area_focus.keyboard_hint == Some(trigger.as_ref())
            && self.area_focus.dismissed_hint != self.area_focus.keyboard_hint;
        if keyboard {
            self.area_focus.hint_shown.set(true);
        }
        let show = keyboard
            || self
                .hint
                .as_ref()
                .is_some_and(|h| h.trigger == trigger && h.visible);
        let gap = match trigger.as_ref() {
            "title" => 0.,
            "panel-left" | "panel-left-close" | "square-menu" | "panel-bottom" | "panel-right" => {
                6.
            }
            _ => 4.,
        };
        button
            .relative()
            .on_hover(cx.listener(move |this, hover: &bool, _, cx| {
                if *hover {
                    this.start_hover_hint(trigger.clone(), cx);
                } else if this.hint.as_ref().is_some_and(|h| h.trigger == trigger) {
                    this.hint = None;
                    cx.notify();
                }
            }))
            .when(show, |b| {
                let content = div()
                    .text_size(px(12.))
                    .font_weight(FontWeight::NORMAL)
                    .line_height(px(if branch_help || file_path { 16.5 } else { 17. }))
                    .px(px(if branch_help { 7. } else { 8. }))
                    .py(px(4.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(if self.state.options.light {
                        self.edge()
                    } else {
                        rgb(0x2c2c2c)
                    })
                    .bg(if self.state.options.light {
                        self.bg()
                    } else {
                        rgb(0x101010)
                    })
                    .text_color(self.fg())
                    .max_w(px(max_width))
                    .whitespace_normal()
                    .child(if selected_hint {
                        self.desktop_tooltip(label)
                    } else if file_path {
                        // Keep a path component together until the component
                        // itself exceeds the full width of the tooltip.
                        row()
                            .items_start()
                            .flex_wrap()
                            .max_w(px(max_width - 18.))
                            .children(
                                broadcast::label(label, cx)
                                    .split_inclusive(['/', '\\'])
                                    .map(|part| {
                                        div()
                                            .flex_none()
                                            .max_w(px(max_width - 18.))
                                            .child(part.to_owned())
                                    }),
                            )
                            .into_any_element()
                    } else {
                        broadcast::label(label, cx).into_any_element()
                    });
                b.child(
                    deferred(
                        div()
                            .absolute()
                            .when(beside, |s| s.right(px(-side_gap)).top(relative(0.5)))
                            .when(before, |s| s.left(px(-side_gap)).top(relative(0.5)))
                            .when(align_start, |s| s.left_0().top(px(-4.)))
                            .when(!beside && !before && !align_start, |s| {
                                s.left(relative(if align_end { 1. } else { 0.5 }))
                                    .when(above, |s| s.top(px(-4.)))
                                    .when(!above, |s| s.bottom(px(-gap)))
                            })
                            .child(
                                anchored()
                                    .anchor(anchor)
                                    .snap_to_window_with_margin(px(5.))
                                    .child(content),
                            ),
                    )
                    .priority(6),
                )
            })
    }

    pub(super) fn tool(
        &self,
        name: &'static str,
        action: Act,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        self.navigation_tool(name, action, icon(name), false, cx)
    }

    pub(super) fn load_sidebar_width(client: &Client) -> Option<f32> {
        let dir = client.recovery_dir.parent()?;
        std::fs::read_to_string(dir.join(SIDEBAR_WIDTH_FILE))
            .ok()?
            .trim()
            .parse::<f32>()
            .ok()
            .filter(|w| w.is_finite() && *w >= 208.)
    }

    fn hydrate_sidebar_width(&mut self, workspace: EntityId) {
        let first = HYDRATED_SIDEBAR_WIDTH.with(|seen| seen.borrow_mut().insert(workspace));
        if !first {
            return;
        }
        if (self.sidebar_width - DEFAULT_SIDEBAR_WIDTH).abs() < f32::EPSILON
            && let Some(width) = Self::load_sidebar_width(&self.client)
        {
            self.sidebar_width = width;
        }
    }

    fn save_sidebar_width(&mut self) {
        if let Some(dir) = self.client.recovery_dir.parent() {
            let _ = std::fs::create_dir_all(dir);
            if let Err(error) =
                std::fs::write(dir.join(SIDEBAR_WIDTH_FILE), self.sidebar_width.to_string())
            {
                self.toast = Some(format!("Could not save the sidebar width. {error}"));
            }
        }
    }

    fn clear_sidebar_width(&mut self) {
        if let Some(dir) = self.client.recovery_dir.parent() {
            let path = dir.join(SIDEBAR_WIDTH_FILE);
            if let Err(error) = std::fs::remove_file(path)
                && error.kind() != std::io::ErrorKind::NotFound
            {
                self.toast = Some(format!("Could not reset the sidebar width. {error}"));
            }
        }
    }

    fn finish_sidebar_resize(&mut self) -> bool {
        if !self.resizing {
            return false;
        }
        self.resizing = false;
        self.save_sidebar_width();
        true
    }

    fn schedule_title_menu(&mut self, id: Id, window: &mut Window, cx: &mut Context<Self>) {
        let workspace = cx.entity_id();
        let task = cx.spawn_in(window, async move |weak, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(TITLE_MENU_OPEN_DELAY_MS))
                .await;
            let _ = weak.update_in(cx, |this, window, cx| {
                let still_pending = PENDING_TITLE_MENU.with(|slot| {
                    let mut slot = slot.borrow_mut();
                    if slot
                        .as_ref()
                        .is_some_and(|p| p.workspace == workspace && p.thread == id)
                    {
                        *slot = None;
                        true
                    } else {
                        false
                    }
                });
                if still_pending
                    && this.selected == Some(id)
                    && this.renaming.is_none()
                    && this.menu.is_none()
                    && this.settings.is_none()
                    && this.inbox.is_none()
                    && this.workflows.is_none()
                    && this.state.threads.iter().any(|t| t.id == id && !t.unsent)
                {
                    this.activate(Act::Menu(Menu::Title(id)), window, cx);
                }
            });
        });
        PENDING_TITLE_MENU.with(|slot| {
            *slot.borrow_mut() = Some(PendingTitleMenu {
                workspace,
                thread: id,
                _task: task,
            });
        });
    }

    fn prune_pending_title_menu(&self, window: &Window, workspace: EntityId) {
        PENDING_TITLE_MENU.with(|slot| {
            let mut slot = slot.borrow_mut();
            let invalid = slot.as_ref().is_some_and(|pending| {
                pending.workspace == workspace
                    && (self.selected != Some(pending.thread)
                        || self.renaming.is_some()
                        || self.menu.is_some()
                        || self.settings.is_some()
                        || self.inbox.is_some()
                        || self.workflows.is_some()
                        || !window.is_window_active())
            });
            if invalid {
                *slot = None;
            }
        });
    }

    pub(super) fn navigation_tool(
        &self,
        name: &'static str,
        action: Act,
        glyph: Svg,
        illustrated: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let glyph = glyph
            .when(matches!(action, Act::Back | Act::Forward), |s| {
                s.size(px(14.))
            })
            .when(illustrated, |s| s.text_color(rgba(0xffffffe6)));
        let (tip, command, above) = match (&action, name) {
            (Act::Sidebar, _) => ("Toggle main sidebar", "sidebar.toggle", false),
            (Act::Back, _) => ("Go back", "navigation.back", false),
            (Act::Forward, _) => ("Go forward", "navigation.forward", false),
            (Act::Menu(Menu::FilterProjects), _) => ("Filter threads by project", "", false),
            (Act::Menu(Menu::AddProject), _) => ("New project", "", false),
            (Act::NewDefault, _) => ("New thread", "chat.newAlternate", false),
            (Act::Settings("General"), _) => ("Settings", "", true),
            (Act::Settings("Usage"), _) => ("Usage", "", true),
            (Act::Inbox(true), _) => ("Pull requests", "", true),
            (Act::Inbox(false), _) => ("Issues", "", true),
            (Act::Panel(Panel::Details), _) => {
                ("Toggle thread details", "threadPanel.toggle", false)
            }
            (Act::Panel(Panel::Launcher) | Act::HidePanel, "panel-right") => {
                ("Toggle right panel", "rightPanel.toggle", false)
            }
            (Act::Terminal, "panel-bottom") => ("Toggle terminal drawer", "terminal.toggle", false),
            (Act::Menu(Menu::Attachments), "paperclip") => ("Attach files or a folder", "", true),
            _ => ("", "", false),
        };
        let disabled_opacity = if (matches!(action, Act::Back)
            && !self.has_reachable_history(true, cx)
            && self.inbox.is_none()
            && self.workflows.is_none())
            || (matches!(action, Act::Forward) && !self.has_reachable_history(false, cx))
        {
            Some(0.64)
        } else if matches!(action, Act::NewDefault) && self.state.projects.is_empty() {
            Some(0.4)
        } else {
            None
        };
        if let Some(opacity) = disabled_opacity {
            let button = row()
                .id(name)
                .flex_none()
                .size(px(28.))
                .justify_center()
                .cursor_default()
                .on_click(|_, _, cx| cx.stop_propagation())
                .child(
                    row()
                        .size_full()
                        .justify_center()
                        .opacity(opacity)
                        .child(glyph),
                );
            if tip.is_empty() {
                return button;
            }
            return self.with_hint(
                button.aria_label(tip),
                name,
                self.shortcut_hint(tip, command),
                above,
                cx,
            );
        }
        let button = self
            .button_base(name, action, cx)
            .when_some(self.area_focus.navigation.get(name), |s, focus| {
                s.track_focus(focus).tab_index(0).focus_visible(|s| {
                    let inset = match name {
                        "panel-left" | "panel-left-close" | "square-menu" | "panel-bottom"
                        | "panel-right" => 0.,
                        "paperclip" => 2.,
                        _ => 1.,
                    };
                    s.shadow(self.inset_focus_ring(inset))
                })
            })
            .hover(|s| {
                s.bg(if illustrated {
                    rgba(0xffffff1a)
                } else if above && name != "paperclip" {
                    self.sidebar_hover()
                } else if above || name == "folder" || name == "panel-right" {
                    self.surface()
                } else {
                    self.over()
                })
            })
            .p_0()
            .size(px(if above && name != "paperclip" {
                32.
            } else {
                28.
            }))
            .text_color(self.dim())
            .group(name)
            .child(glyph.group_hover(name, |s| {
                s.text_color(if illustrated {
                    rgb(0xffffff)
                } else {
                    self.fg()
                })
            }));
        if tip.is_empty() {
            return button;
        }
        self.with_hint(
            button.aria_label(tip),
            name,
            self.shortcut_hint(tip, command),
            above,
            cx,
        )
    }
    pub(super) fn primary(
        &self,
        id: &'static str,
        action: Act,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        self.button_base(id, action, cx)
            .bg(self.scheme_color("accent", rgb(0x3265f5)))
            .text_color(rgb(0xffffff))
            .hover(|s| s.bg(rgb(0x4779ff)))
    }
    pub(super) fn border_button(
        &self,
        id: impl Into<SharedString>,
        action: Act,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        self.button(id, action, cx)
            .bg(self.surface())
            .border_1()
            .border_color(self.edge())
    }
    pub(super) fn controls(&self, cx: &Context<Self>) -> Div {
        let mut controls = row().gap(px(13.)).px(px(10.)).ml(px(4.));
        if cfg!(target_os = "linux") {
            let restore = self.maximized;
            for (name, act, label, path) in [
                ("minus", Act::Minimize, "Minimize", "M2 8.5h8"),
                if restore {
                    (
                        "square",
                        Act::Maximize,
                        "Restore",
                        "M2.5 4.5h5v5h-5z M4 2.5h5.5V8",
                    )
                } else {
                    ("square", Act::Maximize, "Maximize", "M2.5 2.5h7v7h-7z")
                },
                ("x", Act::Quit, "Close", "M2.5 2.5l7 7M9.5 2.5l-7 7"),
            ] {
                let glyph = format!(
                    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12" width="12" height="12" fill="none"><path stroke="currentColor" d="{path}"/></svg>"#
                );
                let hover = if self.settings.is_some() {
                    rgba(if self.state.options.light {
                        0x00000028
                    } else {
                        0xffffff26
                    })
                } else if self.state.options.light {
                    rgb(0xd5d5d5)
                } else if self.sidebar_drawer {
                    rgb(0x393939)
                } else {
                    rgb(0x262626)
                };
                controls = controls.child(
                    self.button_base(format!("win-{name}"), act, cx)
                        .aria_label(label)
                        .size(px(24.))
                        .p_0()
                        .bg(if self.settings.is_some() {
                            // The native caption tint lets clipped popovers
                            // remain readable behind the window controls.
                            rgba(if self.state.options.light {
                                0x00000012
                            } else {
                                0xffffff19
                            })
                        } else if self.sidebar_drawer && !self.state.options.light {
                            self.scheme_color("over", rgb(0x2a2a2a))
                        } else {
                            self.over()
                        })
                        .hover(move |s| s.bg(hover))
                        .rounded_full()
                        .child(
                            svg()
                                .data(glyph.as_bytes())
                                .size(px(12.))
                                .text_color(self.fg()),
                        ),
                );
            }
        }
        controls
    }
    fn sidebar_limits(&self, window: &Window) -> (f32, f32) {
        let font = self
            .preference("interface-size", "16")
            .parse::<f32>()
            .unwrap_or(16.)
            .clamp(11., 24.);
        let mut min = (font * 13.).max(208.);
        if cfg!(target_os = "macos") {
            min = min.max(82. / scale::current() + 160.);
        }
        (
            min,
            (unscale_px(window.viewport_size().width) - 640.).max(min),
        )
    }

    pub(super) fn focus_project_trigger(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.area_focus.project_filter.focus(window, cx);
        self.hint = None;
        cx.notify();
    }

    pub(super) fn sidebar_space(&self, window: &Window) -> f32 {
        if self.sidebar && window.viewport_size().width >= px(768.) {
            let (min, max) = self.sidebar_limits(window);
            self.sidebar_width.clamp(min, max)
        } else {
            0.
        }
    }

    fn sidebar_fingerprint(&self, window: &Window, cx: &App) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        let vp = window.viewport_size();
        scale::current().to_bits().hash(&mut h);
        self.sidebar_width.to_bits().hash(&mut h);
        self.resizing.hash(&mut h);
        f32::from(vp.width).to_bits().hash(&mut h);
        f32::from(vp.height).to_bits().hash(&mut h);
        window.is_window_active().hash(&mut h);
        window.last_input_was_keyboard().hash(&mut h);
        self.maximized.hash(&mut h);
        Theme::global(cx).mode.is_dark().hash(&mut h);
        self.preferences.theme_draft_fingerprint().hash(&mut h);
        let live_tick = !self.setting_up.is_empty()
            || self.state.threads.iter().any(|t| t.has_live_provider())
            || self.consoles.iter().any(|c| c.process.is_some());
        if live_tick {
            now().hash(&mut h);
        } else {
            (now() / 60).hash(&mut h);
        }
        self.selected.hash(&mut h);
        self.area_focus.row_reveal.hash(&mut h);
        self.has_reachable_history(true, cx).hash(&mut h);
        self.has_reachable_history(false, cx).hash(&mut h);
        self.disconnected.hash(&mut h);
        self.welcome.hash(&mut h);
        self.settings.is_some().hash(&mut h);
        self.inbox.is_some().hash(&mut h);
        self.workflows.is_some().hash(&mut h);
        self.sidebar_drawer.hash(&mut h);
        self.project_filter.hash(&mut h);
        self.selected_labels.is_some().hash(&mut h);
        self.folded.len().hash(&mut h);
        let mut folded_xor = 0u64;
        for key in &self.folded {
            let mut kh = std::collections::hash_map::DefaultHasher::new();
            key.hash(&mut kh);
            folded_xor ^= kh.finish();
        }
        folded_xor.hash(&mut h);
        self.settled_page.hash(&mut h);
        self.renaming.hash(&mut h);
        self.rename_host.hash(&mut h);
        self.custom_snooze.host.hash(&mut h);
        self.thread_drag
            .as_ref()
            .map(|d| d.fingerprint())
            .hash(&mut h);
        self.thread_undo.fingerprint().hash(&mut h);
        self.thread_selection.fingerprint().hash(&mut h);
        self.device_sidebar.revision().hash(&mut h);
        self.groups_enabled().hash(&mut h);
        self.selected_draft_preview.hash(&mut h);
        self.thread_search.fingerprint(window).hash(&mut h);
        self.resources.shown().hash(&mut h);
        self.resources.popup_open().hash(&mut h);
        self.area_focus.keyboard_hint.hash(&mut h);
        self.area_focus.dismissed_hint.hash(&mut h);
        self.area_focus.rows.focus_fingerprint(window).hash(&mut h);
        self.desktop_menu.focused_hint.hash(&mut h);
        if let Some(hint) = &self.hint {
            true.hash(&mut h);
            hint.trigger.hash(&mut h);
            hint.visible.hash(&mut h);
        } else {
            false.hash(&mut h);
        }
        self.thread_hint.fingerprint().hash(&mut h);
        self.custom_snooze
            .origin
            .as_ref()
            .map(|o| o.fingerprint())
            .hash(&mut h);
        match self.menu {
            Some(Menu::Thread(id)) => (1u8, Some(id)).hash(&mut h),
            Some(Menu::Folder(folder)) => (7u8, folder).hash(&mut h),
            Some(Menu::FilterProjects) => (2u8, None::<Id>).hash(&mut h),
            Some(Menu::AutoSettle(id)) => (3u8, Some(id)).hash(&mut h),
            Some(Menu::Projects) => (4u8, None::<Id>).hash(&mut h),
            Some(Menu::NewThread) => (5u8, None::<Id>).hash(&mut h),
            Some(Menu::Snooze(id)) => (6u8, Some(id)).hash(&mut h),
            _ => 0u8.hash(&mut h),
        }
        self.state.options.light.hash(&mut h);
        self.state.options.font_size.hash(&mut h);
        self.state.options.group_by_project.hash(&mut h);
        self.state.options.hide_working.hash(&mut h);
        self.state.scratch_workspace_root.hash(&mut h);
        self.state.options.preferences.len().hash(&mut h);
        for (k, v) in &self.state.options.preferences {
            k.hash(&mut h);
            v.hash(&mut h);
        }
        self.state.projects.len().hash(&mut h);
        for p in &self.state.projects {
            p.id.hash(&mut h);
            p.name.hash(&mut h);
            p.path.hash(&mut h);
            if let Some(b) = &p.badge {
                b.initials.hash(&mut h);
                b.background.hash(&mut h);
            }
        }
        self.state.threads.len().hash(&mut h);
        for t in &self.state.threads {
            t.id.hash(&mut h);
            t.revision.hash(&mut h);
            t.group.hash(&mut h);
            t.group_order.hash(&mut h);
            t.project.hash(&mut h);
            std::mem::discriminant(&t.section).hash(&mut h);
            t.running.hash(&mut h);
            t.background_only.hash(&mut h);
            t.unsent.hash(&mut h);
            t.side_chat.hash(&mut h);
            t.title.hash(&mut h);
            t.updated.hash(&mut h);
            t.wake.hash(&mut h);
            t.settled_at.hash(&mut h);
            t.last_error.hash(&mut h);
            t.draft.len().hash(&mut h);
            t.draft_files.len().hash(&mut h);
            t.goal.is_some().hash(&mut h);
            t.selection.provider.hash(&mut h);
            t.labels.len().hash(&mut h);
            for label in &t.labels {
                label.hash(&mut h);
            }
            t.linked_pulls.len().hash(&mut h);
            for pull in &t.linked_pulls {
                pull.number.hash(&mut h);
                pull.state.hash(&mut h);
                pull.is_draft.hash(&mut h);
                pull.checks.hash(&mut h);
            }
        }
        self.opening.len().hash(&mut h);
        self.setting_up.len().hash(&mut h);
        self.questions.len().hash(&mut h);
        let mut questions_xor = 0u64;
        for (tid, q) in &self.questions {
            let mut qh = std::collections::hash_map::DefaultHasher::new();
            tid.hash(&mut qh);
            q.id.hash(&mut qh);
            questions_xor ^= qh.finish();
        }
        questions_xor.hash(&mut h);
        self.submissions.len().hash(&mut h);
        self.drafts.len().hash(&mut h);
        self.attachments.len().hash(&mut h);
        let mut attach_xor = 0u64;
        for (tid, files) in &self.attachments {
            let mut ah = std::collections::hash_map::DefaultHasher::new();
            tid.hash(&mut ah);
            files.len().hash(&mut ah);
            attach_xor ^= ah.finish();
        }
        attach_xor.hash(&mut h);
        self.checkout_branches.len().hash(&mut h);
        let mut branch_xor = 0u64;
        for (path, branch) in &self.checkout_branches {
            let mut bh = std::collections::hash_map::DefaultHasher::new();
            path.hash(&mut bh);
            branch.hash(&mut bh);
            branch_xor ^= bh.finish();
        }
        branch_xor.hash(&mut h);
        let hash_transfers = |ws: &Workspace, h: &mut std::collections::hash_map::DefaultHasher| {
            ws.transfers.len().hash(h);
            let mut tx_xor = 0u64;
            for (serial, tr) in &ws.transfers {
                let mut th = std::collections::hash_map::DefaultHasher::new();
                serial.hash(&mut th);
                tr.source.hash(&mut th);
                tr.original.hash(&mut th);
                tx_xor ^= th.finish();
            }
            tx_xor.hash(h);
            ws.after_new
                .as_ref()
                .and_then(|(_, d)| d.source.as_ref().map(|(host, id, _)| (*host, *id)))
                .hash(h);
        };
        let other_hosts = self.other_hosts(cx);
        other_hosts.len().hash(&mut h);
        for (host_id, host) in other_hosts {
            host_id.hash(&mut h);
            host.desktop_host_name(cx).hash(&mut h);
            host.disconnected.hash(&mut h);
            host.groups_enabled().hash(&mut h);
            host.setting_up.len().hash(&mut h);
            host.retire_drafts.len().hash(&mut h);
            host.retiring_drafts.len().hash(&mut h);
            hash_transfers(host, &mut h);
            host.state.threads.len().hash(&mut h);
            for t in &host.state.threads {
                t.id.hash(&mut h);
                t.revision.hash(&mut h);
                t.group.hash(&mut h);
                t.group_order.hash(&mut h);
                t.project.hash(&mut h);
                t.running.hash(&mut h);
                t.background_only.hash(&mut h);
                t.unsent.hash(&mut h);
                t.side_chat.hash(&mut h);
                std::mem::discriminant(&t.section).hash(&mut h);
                t.title.hash(&mut h);
                t.updated.hash(&mut h);
                t.wake.hash(&mut h);
                t.last_error.hash(&mut h);
                t.draft.hash(&mut h);
                t.draft_files.len().hash(&mut h);
                t.linked_pulls.len().hash(&mut h);
            }
            host.drafts.len().hash(&mut h);
            let mut host_drafts_xor = 0u64;
            for (tid, d) in &host.drafts {
                let mut dh = std::collections::hash_map::DefaultHasher::new();
                tid.hash(&mut dh);
                d.text.hash(&mut dh);
                host_drafts_xor ^= dh.finish();
            }
            host_drafts_xor.hash(&mut h);
            host.attachments.len().hash(&mut h);
            let mut host_attach_xor = 0u64;
            for (tid, files) in &host.attachments {
                let mut ah = std::collections::hash_map::DefaultHasher::new();
                tid.hash(&mut ah);
                files.len().hash(&mut ah);
                host_attach_xor ^= ah.finish();
            }
            host_attach_xor.hash(&mut h);
            host.consoles.len().hash(&mut h);
            for c in &host.consoles {
                c.id.hash(&mut h);
                c.thread.hash(&mut h);
                c.process.is_some().hash(&mut h);
            }
            host.questions.len().hash(&mut h);
            let mut host_q_xor = 0u64;
            for (tid, q) in &host.questions {
                let mut qh = std::collections::hash_map::DefaultHasher::new();
                tid.hash(&mut qh);
                q.id.hash(&mut qh);
                host_q_xor ^= qh.finish();
            }
            host_q_xor.hash(&mut h);
        }
        self.retire_drafts.len().hash(&mut h);
        self.retiring_drafts.len().hash(&mut h);
        hash_transfers(self, &mut h);
        self.consoles.len().hash(&mut h);
        for c in &self.consoles {
            c.id.hash(&mut h);
            c.thread.hash(&mut h);
            c.process.is_some().hash(&mut h);
        }
        self.console.hash(&mut h);
        if self.state.threads.len() > 10 {
            ((unscale_px(-self.area_focus.row_scroll.offset().y).max(0.0) / 75.0) as i32)
                .hash(&mut h);
        }
        if let Some(current) = self.current()
            && current.unsent
        {
            self.composer_text_state.is_blank.hash(&mut h);
            self.draft_preview(current).hash(&mut h);
        }
        cx.try_global::<Updates>().map(|u| u.revision).hash(&mut h);
        cx.reduce_motion().hash(&mut h);
        h.finish()
    }

    fn ensure_sidebar_pane(&mut self, cx: &mut Context<Self>) {
        if self.sidebar_pane.is_some() {
            return;
        }
        let ws = cx.weak_entity();
        self.sidebar_pane = Some(RetainedPaneHandle::new(cx, move |window, cx| {
            ws.upgrade()
                .map(|ws| {
                    ws.update(cx, |this, cx| {
                        this.sidebar_view(window, cx).into_any_element()
                    })
                })
                .unwrap_or_else(|| div().into_any_element())
        }));
    }

    fn retained_sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let key = self.sidebar_fingerprint(window, cx);
        self.ensure_sidebar_pane(cx);
        let rebuild = self
            .sidebar_pane
            .as_ref()
            .is_some_and(|p| p.needs_rebuild(key));
        if rebuild {
            let element = self.sidebar_view(window, cx).into_any_element();
            if let Some(pane) = self.sidebar_pane.as_ref() {
                pane.replace_built(key, element, cx);
            }
        }
        let (min, max) = self.sidebar_limits(window);
        let width = self.sidebar_width.clamp(min, max);
        let mut style = StyleRefinement::default();
        style.flex_grow = Some(0.);
        style.flex_shrink = Some(0.);
        style.flex_basis = Some(Length::Auto);
        style.size.width = Some(px(width).into());
        style.size.height = Some(relative(1.).into());
        self.sidebar_pane
            .as_ref()
            .expect("sidebar pane initialized")
            .element(style)
    }

    fn sidebar_view(&mut self, window: &Window, cx: &Context<Self>) -> Div {
        let (min, max) = self.sidebar_limits(window);
        let compact = window.viewport_size().width < px(768.);
        let width = if compact {
            unscale_px(window.viewport_size().width) - 12.
        } else {
            self.sidebar_width.clamp(min, max)
        };
        let full_page = self.inbox.is_some() || self.workflows.is_some();
        let mut rows = sidebar::SidebarRows::default();
        let list = if self.thread_search.show_history(window) {
            self.recent_search_rows(cx)
        } else if self.thread_search.active(cx) {
            self.thread_results(window, cx)
        } else {
            let list = self.thread_list(&mut rows, window, cx);
            self.reveal_selected_row(&rows);
            list
        };
        self.area_focus.rows = rows;
        let artwork = self.stage_art(false);
        let illustrated = artwork.is_some();
        let controls =
            |name, action| self.navigation_tool(name, action, icon(name), illustrated, cx);
        col()
            .relative()
            .flex_none()
            .w(px(width))
            .h_full()
            .border_r_1()
            .border_color(self.edge())
            .bg(self.scheme_color(
                "sidebar",
                rgb(if self.state.options.light {
                    0xfafafa
                } else if compact {
                    0x121212
                } else {
                    0x000000
                }),
            ))
            .children(artwork)
            .child(
                row()
                    .h(scale::titlebar_height())
                    .when(illustrated, |s| s.text_color(rgb(0xffffff)))
                    .flex_none()
                    .pl(if cfg!(target_os = "macos") {
                        scale::macos_inset(82.)
                    } else {
                        px(10.)
                    })
                    .child(controls("panel-left-close", Act::Sidebar))
                    .when(!compact, |s| {
                        s.child(
                            self.button_base("home", Act::Home, cx)
                                .tab_index(0)
                                .focus_visible(|s| s.shadow(self.inset_focus_ring(0.)))
                                .aria_label("G3 Code home")
                                .when(cfg!(target_os = "linux"), |s| {
                                    s.capture_any_mouse_down(cx.listener(Self::title_edit_menu))
                                })
                                .px_0()
                                .ml(px(12.))
                                .mr(px(3.))
                                .gap(px(3.))
                                .child(
                                    svg()
                                        .path("g3-wordmark.svg")
                                        .w(px(18.))
                                        .h(px(10.))
                                        .text_color(if illustrated {
                                            rgb(0xffffff)
                                        } else {
                                            self.fg()
                                        }),
                                )
                                .child(
                                    div()
                                        .font_weight(weight())
                                        .text_color(if illustrated {
                                            rgba(0xffffffb3)
                                        } else {
                                            self.dim()
                                        })
                                        .child(self.desktop_label("Code")),
                                ),
                        )
                        .child(controls("arrow-left", Act::Back))
                        .child(controls("arrow-right", Act::Forward))
                    })
                    .child(drag_region(cx))
                    .when(compact, |s| s.child(self.controls(cx).mr(px(-12.)))),
            )
            .child(
                row()
                    .h(px(48.))
                    .flex_none()
                    .px(px(8.))
                    .child(self.thread_search_box(window, cx))
                    .when(
                        !self.state.projects.is_empty()
                            || self.has_scratch_project()
                            || !self.sidebar_visible()
                            || !self.other_hosts(cx).is_empty(),
                        |s| {
                            s.child(
                                self.scope_trigger(window, cx)
                                    .track_focus(&self.area_focus.project_filter)
                                    .focus_visible(|s| s.shadow(self.inset_focus_ring(1.))),
                            )
                        },
                    )
                    .child(self.navigation_tool(
                        "square-pen",
                        Act::NewDefault,
                        icon("square-pen"),
                        false,
                        cx,
                    )),
            )
            .child(list)
            .children(self.pressure_notice(cx))
            .children(self.thread_undo_notice(cx))
            .child(
                row()
                    .h(px(48.))
                    .flex_none()
                    .px(px(8.))
                    .gap(px(4.))
                    .when(full_page, |s| {
                        s.child(
                            self.button("leave-inbox", Act::InboxBack, cx)
                                .gap(px(8.))
                                .text_color(self.dim())
                                .child(icon("arrow-left"))
                                .child("Back"),
                        )
                    })
                    .when(!full_page, |s| {
                        s.child(self.tool("settings", Act::Settings("General"), cx))
                    })
                    .when(!full_page && self.nav_enabled("Pull requests"), |s| {
                        s.child(self.tool(PULL_REQUEST_ICON, Act::Inbox(true), cx))
                    })
                    .when(!full_page && self.nav_enabled("Issues"), |s| {
                        s.child(self.tool("circle-dot", Act::Inbox(false), cx))
                    })
                    .when(!full_page && self.nav_enabled("Usage"), |s| {
                        s.child(self.tool("chart-no-axes-column", Act::Settings("Usage"), cx))
                    })
                    .child(spacer())
                    .child(self.sidebar_update_pill(cx)),
            )
            .when(!compact, |s| {
                let resizing = self.resizing;
                let accent = self.scheme_color(
                    "accent",
                    rgb(if self.state.options.light {
                        0x1b4ed8
                    } else {
                        0x346bf1
                    }),
                );
                let rail_highlight = if resizing {
                    accent.opacity(0.6)
                } else {
                    self.fg().opacity(0.22)
                };
                let rail = div()
                    .id("sidebar-resize")
                    .aria_label("Resize Sidebar")
                    .group("sidebar-resize")
                    .relative()
                    .size_full()
                    .cursor_col_resize()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, e: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            this.hint = None;
                            if e.click_count >= 2 {
                                this.resizing = false;
                                this.sidebar_width = DEFAULT_SIDEBAR_WIDTH;
                                this.clear_sidebar_width();
                            } else {
                                this.resizing = true;
                            }
                            cx.notify();
                        }),
                    )
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .left(px(2.))
                            .w(px(2.))
                            .when(resizing, |s| s.bg(rail_highlight))
                            .when(!resizing, |s| {
                                s.group_hover("sidebar-resize", move |s| s.bg(rail_highlight))
                            }),
                    );
                let rail = if resizing {
                    rail
                } else {
                    self.placed_hint(
                        rail,
                        "sidebar-resize".into(),
                        self.localized("Drag to resize sidebar").to_owned(),
                        Anchor::LeftCenter,
                        cx,
                    )
                };
                s.child(
                    div()
                        .absolute()
                        .right(px(-2.))
                        .top_0()
                        .bottom_0()
                        .w(px(6.))
                        .child(rail),
                )
            })
    }
    fn header(&self, window: &Window, cx: &Context<Self>) -> Div {
        let closed = self.sidebar_space(window) == 0.;
        let compact = window.viewport_size().width < px(640.);
        let mut header = row()
            .h(scale::titlebar_height())
            .flex_none()
            .pl(if closed && cfg!(target_os = "macos") {
                scale::macos_inset(84.)
            } else if closed {
                px(10.)
            } else {
                px(15.)
            })
            .gap(px(4.));
        if closed && self.popout.is_none() {
            header = header.child(self.tool("panel-left", Act::Sidebar, cx));
        }
        if let Some(t) = self.current() {
            let id = t.id;
            let project_name = self.project_name(t.project);
            let tip = if t.project.is_some_and(|p| !p.is_nil()) {
                format!("New thread in {project_name}")
            } else {
                "New thread without a project".to_owned()
            };
            let context = |s: Stateful<Div>| {
                s.when(self.renaming.is_none(), |s| {
                    s.on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, _, w, cx| {
                            this.act(Act::Menu(Menu::Header(id)), w, cx);
                        }),
                    )
                })
            };
            header = header
                .child(
                    context(self.button_base("project", Act::New(t.project), cx))
                        .when(!self.desktop_menu.open(), |s| {
                            self.with_hint(s, "project", tip, false, cx)
                        })
                        .min_w_0()
                        .flex_shrink(1.)
                        .mx(px(5.))
                        .when(closed, |s| s.ml(px(if compact { 12. } else { 10. })))
                        .track_focus(&self.area_focus.navigation["project"])
                        .tab_index(0)
                        .h(px(14.))
                        .rounded(px(4.))
                        .when(!self.desktop_menu.open(), |s| {
                            s.focus_visible(|s| s.shadow(self.inset_focus_ring(0.)))
                        })
                        .gap(px(6.))
                        .text_color(self.dim())
                        .px_0()
                        .hover(|s| s.text_color(self.fg()))
                        .child(self.project_badge(t.project))
                        .child(
                            div()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_overflow(project_overflow(&project_name))
                                .child(self.desktop_label(project_name)),
                        ),
                )
                .child(
                    div()
                        .flex_none()
                        .mx(px(if compact { -1. } else { 3. }))
                        .text_color(self.dim())
                        .child(self.desktop_label("/")),
                );
            // Give the title the remaining space first. Only shorten the
            // project when even the minimum title would no longer fit.
            if self.renaming == Some((t.id, true)) {
                header = header.child(
                    self.rename_box(true)
                        .flex_1()
                        .min_w(px(40.))
                        .ml(px(4.))
                        // With a docked panel the breadcrumb reserves 40px
                        // for its tools. The full header puts them inline.
                        .mr(px(if self.panel.is_some() { 16. } else { -1. })),
                );
            } else {
                let bounds = self.title_bounds.clone();
                let end_padding = if compact { 14. } else { 6. };
                let title = row()
                    .flex_1()
                    .min_w(px(if t.unsent { 48. } else { 55. }))
                    // The panel tools float over the breadcrumb's end
                    // padding. Let the chevron reach their leading edge.
                    .mr(px(-end_padding - if t.unsent { 0. } else { 5. }))
                    .when(t.unsent, |r| {
                        let title = self
                            .setting_up
                            .get(&t.id)
                            .map_or(Self::chat_title(t), |job| &job.title);
                        r.child(
                            div()
                                .px(px(4.))
                                .min_w_0()
                                .truncate()
                                .font_weight(weight())
                                .child(self.desktop_label(title.to_owned())),
                        )
                    })
                    .when(!t.unsent, |r| {
                        let title_focused = self.area_focus.keyboard_hint == Some("title")
                            || (self.menu == Some(Menu::Title(t.id)) && self.menu_navigated);
                        let title_bounds = bounds.clone();
                        let title_button = row()
                            .id("title")
                            .cursor_pointer()
                            .justify_center()
                            .flex_none()
                            .h(px(28.))
                            .rounded(px(7.))
                            .font_weight(weight())
                            .whitespace_nowrap()
                            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                                cx.stop_propagation();
                                cancel_pending_title_menu(cx.entity_id());
                                match event {
                                    ClickEvent::Mouse(click) => {
                                        let rect = title_bounds.get();
                                        let on_chevron = rect.size.width > px(0.)
                                            && click.up.position.x >= rect.right() - px(18.);
                                        if on_chevron {
                                            this.activate(Act::Menu(Menu::Title(id)), window, cx);
                                        } else if event.click_count() >= 2 {
                                            if !event.modifiers().modified() {
                                                this.activate(Act::Rename(id, true), window, cx);
                                            }
                                        } else {
                                            if this.hint.take().is_some() {
                                                cx.notify();
                                            }
                                            this.schedule_title_menu(id, window, cx);
                                        }
                                    }
                                    ClickEvent::Keyboard(_) | ClickEvent::Touch(_) => {
                                        this.activate(Act::Menu(Menu::Title(id)), window, cx);
                                    }
                                }
                            }));
                        r.child(
                            self.with_hint(
                                context(title_button),
                                "title",
                                t.title.clone(),
                                false,
                                cx,
                            )
                            .group("title-hover")
                            .track_focus(&self.area_focus.navigation["title"])
                            .tab_index(0)
                            .when(title_focused, |s| {
                                s.rounded(px(7.)).shadow(self.inset_focus_ring(3.))
                            })
                            .relative()
                            .flex_shrink(1.)
                            .min_w_0()
                            .px(px(4.))
                            .gap(px(4.))
                            .child(
                                canvas(move |b, _, _| bounds.set(b), |_, _, _, _| {})
                                    .absolute()
                                    .inset_0(),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .child(self.desktop_label(t.title.clone())),
                            )
                            .child(
                                icon("chevron-down")
                                    .size(px(14.))
                                    .text_color(self.dim())
                                    .when(!title_focused, |s| s.invisible())
                                    .group_hover("title-hover", |s| s.visible()),
                            ),
                        )
                    })
                    .child(drag_region(cx));
                header = header.child(title);
            }
            if self.panel.is_some() && self.panel_sheet(window) {
                // The sheet owns the panel tools below the title bar. Keep
                // the same space for the thread title when opening it.
                return header
                    .child(div().w(px(if compact { 100. } else { 92. })).flex_none())
                    .child(self.controls(cx));
            }
            header = header.child(
                self.tool("square-menu", Act::Panel(Panel::Details), cx)
                    .when(self.details_open(), |s| s.bg(self.surface())),
            );
            if self.panel.is_some() && !self.panel_sheet(window) {
                return header.pr(px(12.));
            }
            let terminal_open = self.terminal_drawer_visible();
            header = header
                .child(
                    self.tool("panel-bottom", Act::Terminal, cx)
                        .when(terminal_open, |s| s.bg(self.surface()))
                        .when(compact, |s| s.ml(px(4.))),
                )
                .child(
                    self.tool("panel-right", Act::Panel(Panel::Launcher), cx)
                        .when(compact, |s| s.ml(px(4.))),
                );
        } else {
            header = header.child(drag_region(cx));
        }
        header.child(self.controls(cx))
    }
    fn empty(&self, window: &Window, cx: &Context<Self>) -> Div {
        let scratch = self.state.scratch_workspace_root.is_some();
        let width = window.viewport_size().width;
        let narrow = width < px(640.);
        let content = width - px(self.sidebar_space(window));
        // Balance the title by wrapping at the phrase boundary. Keep the
        // reference's outer padding and the 32px inset on the inner column.
        let heading_width = content - px(if width < px(768.) { 112. } else { 160. });
        let button = |s: Stateful<Div>| {
            s.tab_index(0)
                .text_size(px(if narrow { 16. } else { 14. }))
                .h(px(if narrow { 32. } else { 28. }))
                .gap(px(6.))
                .rounded(px(8.))
                .px(px(9.))
                .border_1()
                .focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
        };
        let accent = self.scheme_color(
            "accent",
            rgb(if self.state.options.light {
                0x1b4ed8
            } else {
                0x346bf1
            }),
        );
        col()
            .flex_1()
            .items_center()
            .justify_center()
            .gap(px(4.))
            .child(
                row()
                    .w(heading_width.max(px(0.)))
                    .flex_wrap()
                    .justify_center()
                    .gap_x(px(if narrow { 6. } else { 7.5 }))
                    .text_size(px(if narrow { 24. } else { 30. }))
                    .line_height(px(if narrow { 32. } else { 36. }))
                    .font_weight(FontWeight::SEMIBOLD)
                    .map(|heading| {
                        let text = self.localized("What should we work on?");
                        if text == "What should we work on?" {
                            heading
                                .child(div().flex_none().child("What should"))
                                .child(div().flex_none().child("we work on?"))
                        } else {
                            heading.child(div().text_center().child(text.to_owned()))
                        }
                    }),
            )
            .child(div().text_color(self.dim()).child(self.tr(if scratch {
                "Add a project, or start without one."
            } else {
                "Add a project to start your first thread."
            })))
            .child(
                row()
                    .mt(px(20.))
                    .gap(px(8.))
                    .child(
                        button(self.primary("add", Act::Menu(Menu::AddProject), cx))
                            .bg(accent)
                            .border_color(accent)
                            .track_focus(&self.area_focus.conversation.clone().tab_stop(true))
                            .child(icon("plus").text_color(rgb(0xffffff)).mx(px(-2.)))
                            .child(self.tr("Add project")),
                    )
                    .when(scratch, |row| {
                        row.child(
                            button(self.border_button("scratch", Act::New(None), cx))
                                .bg(self.outline_fill())
                                .border_color(if self.state.options.light {
                                    self.edge()
                                } else {
                                    self.scheme_color("edge", rgb(0x2c2c2c))
                                })
                                .child(
                                    icon("message-square-dashed")
                                        .mx(px(-2.))
                                        .text_color(self.dim()),
                                )
                                .child(self.tr("Start without a project")),
                        )
                    }),
            )
    }
}
pub(super) fn drag_region(cx: &Context<Workspace>) -> Div {
    div().flex_1().h_full().on_mouse_down(
        MouseButton::Left,
        cx.listener(|this, e: &MouseDownEvent, window, _| {
            if e.click_count == 2 {
                this.title_press = None;
                window.zoom_window();
            } else if cfg!(target_os = "linux") {
                // An immediate _NET_WM_MOVERESIZE gives the first click to
                // the WM, swallowing a stationary double-click on X11.
                this.title_press = Some(e.position);
            } else {
                window.start_window_move();
            }
        }),
    )
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.hydrate_sidebar_width(cx.entity_id());
        if self.resizing && !window.is_window_active() {
            self.finish_sidebar_resize();
        }
        self.prune_pending_title_menu(window, cx.entity_id());
        self.sync_ui_scale(window, cx);
        self.sync_language(window, cx);
        if self.menu.is_some()
            || self.settings.is_some()
            || !(self.focus.is_focused(window)
                || self.terminal_tab_focused(window)
                || self.terminal_sidebar_focused(window))
        {
            self.selected_labels = None;
        } else if let Some(labels) = &self.selected_labels {
            labels.borrow_mut().clear();
        }
        self.sync_pressure(window);
        let drawer_closed = !self.sidebar_drawer && window.viewport_size().width < px(768.);
        self.settled_page
            .take_if(|(scope, _)| drawer_closed || *scope != self.project_filter);
        if drawer_closed && self.menu.is_none() {
            self.custom_snooze.origin = None;
        }
        self.maximized = window.is_maximized();
        self.area_focus.hint_shown.set(false);
        self.area_focus.keyboard_hint = self
            .area_focus
            .navigation
            .iter()
            .find(|(name, handle)| {
                // Moving the pointer leaves keyboard focus on draft controls.
                let retained = matches!(**name, "pick-project" | "without-project" | "paperclip")
                    && self.area_focus.keyboard_hint == Some(**name);
                (window.last_input_was_keyboard() || retained) && handle.is_focused(window)
            })
            .map(|(name, _)| *name)
            .or_else(|| {
                ((window.last_input_was_keyboard()
                    || self.area_focus.keyboard_hint == Some("composer-model"))
                    && self.area_focus.rest_model.is_focused(window))
                .then_some("composer-model")
            })
            .or_else(|| {
                (window.last_input_was_keyboard()
                    && self.area_focus.rest_permission.is_focused(window))
                .then_some("access")
            })
            .or_else(|| {
                (window.last_input_was_keyboard()
                    && self.area_focus.project_filter.is_focused(window))
                .then_some(if self.project_filter.is_empty() {
                    "folder"
                } else {
                    "scope-folder"
                })
            })
            .or_else(|| self.detail_keyboard_hint(window))
            .or_else(|| {
                (window.last_input_was_keyboard()
                    && self.area_focus.rows.focused_discard(window).is_some())
                .then_some("thread-control-discard")
            })
            .or_else(|| {
                let Panel::Side(id) = self.panel? else {
                    return None;
                };
                (window.last_input_was_keyboard()
                    && self
                        .side_menu_trigger(id, Menu::Attachments)?
                        .is_focused(window))
                .then_some("side-attach")
            })
            .or_else(|| self.launcher_keyboard_hint(window))
            .or_else(|| self.pressure_keyboard_hint(window));
        if self.area_focus.dismissed_hint != self.area_focus.keyboard_hint {
            self.area_focus.dismissed_hint = None;
        }
        self.sync_details(window);
        self.update_desktop_menu(window, cx);
        self.stop_hidden_recording();
        self.stop_hidden_login();
        #[cfg(target_os = "macos")]
        {
            let mode = if self.pref_on("font-smoothing", false) {
                TextRenderingMode::Grayscale
            } else {
                TextRenderingMode::PlatformDefault
            };
            if cx.text_rendering_mode() != mode {
                cx.set_text_rendering_mode(mode);
            }
        }
        self.apply_syntax_theme(window, cx);
        let title = broadcast::label(self.desktop_title(), cx);
        if title != self.window_title {
            window.set_window_title(&title);
            self.window_title = title;
        }
        let face = self.preference(
            "interface-font",
            if cfg!(target_os = "macos") {
                ".SystemUIFont"
            } else {
                "Inter Variable"
            },
        );
        let size = self
            .preference("interface-size", "16")
            .parse::<f32>()
            .unwrap_or(16.)
            .clamp(11., 24.);
        let mut root = row()
            .id("workspace")
            .pt(app_menu::height())
            .when(self.console.is_some(), |s| {
                self.terminal_menu_actions(s, cx)
            })
            .capture_any_mouse_down(cx.listener(|this, e: &MouseDownEvent, _, cx| {
                this.recent_threads.cancel_pending();
                let workspace = cx.entity_id();
                if has_pending_title_menu(workspace)
                    && (e.button != MouseButton::Left
                        || e.click_count >= 2
                        || !this.title_bounds.get().contains(&e.position))
                {
                    cancel_pending_title_menu(workspace);
                }
            }))
            .when(
                matches!(
                    self.area_focus.keyboard_hint,
                    Some("pick-project" | "without-project")
                ),
                |s| {
                    s.capture_any_mouse_down(cx.listener(|this, _, _, cx| {
                        this.area_focus.keyboard_hint = None;
                        cx.notify();
                    }))
                },
            )
            .when(
                self.selected_labels.is_some() && self.edit_menu.is_none(),
                |s| {
                    s.capture_any_mouse_down(cx.listener(|this, e: &MouseDownEvent, _, cx| {
                        if e.button == MouseButton::Left {
                            this.selected_labels = None;
                            cx.notify();
                        }
                    }))
                },
            )
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(self.bg())
            .text_color(self.fg())
            .font_family(face.to_string())
            .text_size(px(size * 0.875))
            .line_height(px(20.))
            .on_modifiers_changed(
                cx.listener(|this, event: &ModifiersChangedEvent, window, cx| {
                    if !event.control {
                        this.commit_recent_thread(window, cx);
                    }
                    if this.quit_key.is_some()
                        && !(if cfg!(target_os = "macos") {
                            event.platform
                        } else {
                            event.control
                        })
                    {
                        this.release_quit_key(cx);
                    }
                    // macOS may suppress the letter key-up while Command is pressed.
                    let modifier_released = |key: &mut Keystroke| {
                        let m = key.modifiers;
                        (m.platform && !event.platform)
                            || (m.control && !event.control)
                            || (m.alt && !event.alt)
                            || (m.shift && !event.shift)
                    };
                    this.stash_drawer.held.take_if(modifier_released);
                }),
            )
            .capture_key_up(cx.listener(|this, event: &KeyUpEvent, _, cx| {
                this.stash_drawer
                    .held
                    .take_if(|held| held.key.eq_ignore_ascii_case(&event.keystroke.key));
                if this.quit_key.is_some() && event.keystroke.key.eq_ignore_ascii_case("q") {
                    this.release_quit_key(cx);
                }
            }))
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, win, cx| {
                if this.move_thread_drag(e, win, cx) {
                    return;
                }
                if let Some(origin) = this.title_press {
                    if !e.dragging() {
                        this.title_press = None;
                    } else if (e.position - origin).magnitude() >= 3. {
                        this.title_press = None;
                        win.start_window_move();
                        return;
                    }
                }
                this.drag_panels(e, win, cx);
                if this.resizing {
                    if !e.dragging() {
                        if this.finish_sidebar_resize() {
                            cx.notify();
                        }
                    } else {
                        let (min, max) = this.sidebar_limits(win);
                        this.sidebar_width = unscale_px(e.position.x).clamp(min, max);
                        cx.notify();
                    }
                }
            }))
            .capture_any_mouse_up(cx.listener(|this, event: &MouseUpEvent, window, cx| {
                this.release_thread_drag(event, window, cx);
                this.release_tab_drag(event, window, cx);
                if event.button == MouseButton::Left {
                    this.title_press = None;
                    if this.finish_sidebar_resize() {
                        cx.notify();
                    }
                }
            }))
            // An occluding sheet or a keyboard event during a drag can
            // suppress hover until the next pointer move. Still finish a
            // stationary drop, e.g. after Escape clears a tab selection.
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, event: &MouseUpEvent, window, cx| {
                    this.release_thread_drag(event, window, cx);
                    this.release_tab_drag(event, window, cx);
                    this.title_press = None;
                    if this.finish_sidebar_resize() {
                        cx.notify();
                    }
                    this.end_panel_drag();
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.title_press = None;
                    if this.finish_sidebar_resize() {
                        cx.notify();
                    }
                    this.end_panel_drag();
                }),
            )
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                if this.selected.is_some_and(|id| this.popouts.contains(id)) {
                    return;
                }
                if let Some(owner) = this.desktop_drop_owner(window.mouse_position()) {
                    this.attach_desktop_files(owner, paths.paths().to_owned(), window, cx);
                    return;
                }
                if this.selected.and_then(|id| this.answer_for(id)).is_some() {
                    this.temporary_notice(
                        "Drop files on the answer box to attach them.".into(),
                        cx,
                    );
                    return;
                }
                if this.client.remote {
                    this.toast = Some("Drop local files on the message box to attach them.".into());
                    cx.notify();
                    return;
                }
                for path in paths.paths() {
                    if path.is_dir() {
                        this.request(Request::AddProject(path.clone()));
                    } else if let Some(id) = this.selected {
                        this.add_file(this.queue_owner(id), path.clone(), cx);
                    }
                }
                cx.notify();
            }));
        // Fontconfig may otherwise choose a monochrome symbol font before
        // the system emoji face. GPUI skips missing fallback families.
        #[cfg(target_os = "linux")]
        {
            root.text_style().font_fallbacks =
                Some(FontFallbacks::from_fonts(vec!["Noto Color Emoji".into()]));
        }
        if self.client.chooser {
            let chooser = self.environment_chooser(window, cx);
            let mut view = root.child(chooser);
            if let Some(overlay) = self.quit_hold_overlay() {
                view = view.child(deferred(overlay).priority(10));
            }
            return window_state::resize_edges(view, window);
        }
        if self.welcome && self.settings.is_none() {
            root = root.child(self.welcome_page(window, cx));
        } else if self.loaded {
            let compact = window.viewport_size().width < px(768.);
            self.update_sidebar_layout(compact, window, cx);
            self.prepare_row_reveal(
                if compact {
                    self.sidebar_drawer
                } else {
                    self.sidebar
                },
                window,
                cx,
            );
            let sidebar = if compact {
                0.
            } else {
                self.panel_reveal("sidebar-motion", self.sidebar, window, cx)
            };
            if sidebar == 1. && self.sidebar {
                root = root.child(self.retained_sidebar(window, cx));
            } else {
                if let Some(pane) = self.sidebar_pane.as_ref() {
                    pane.mark_unmounted();
                }
                if sidebar > 0. {
                    root = root.child(
                        div()
                            .relative()
                            .w(px(self.sidebar_width.clamp(
                                self.sidebar_limits(window).0,
                                self.sidebar_limits(window).1,
                            ) * sidebar))
                            .flex_none()
                            .h_full()
                            .overflow_hidden()
                            .child(self.sidebar_view(window, cx).absolute().top_0().right_0()),
                    );
                }
            }
            let mut main = col()
                .id("workspace-main")
                .flex_1()
                .min_w_0()
                .h_full()
                .overflow_hidden();
            if let Some(page) = &self.workflows {
                main = main.child(self.workflow_view(page, window, cx));
            } else if let Some(inbox) = &self.inbox {
                main = main.child(self.inbox_view(inbox, window, cx));
            } else if let Some(id) = self.selected.filter(|id| self.popouts.contains(*id)) {
                main = main.child(self.detached_chat(id, cx));
            } else if self.current().is_none() {
                main = main
                    .child(self.header(window, cx))
                    .child(self.empty(window, cx));
            } else {
                let mut body = row()
                    .id("workspace-body")
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .items_stretch();
                let mut chat = col()
                    .id("workspace-chat")
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .child(self.header(window, cx))
                    .child(
                        col()
                            .flex_1()
                            .min_h_0()
                            .track_focus(&self.area_focus.conversation)
                            .pr(px(self.details_inset(window)))
                            .child(self.chat(window, cx)),
                    );
                let terminal_open = self.terminal_drawer_visible();
                let terminal = self.panel_reveal("terminal-motion", terminal_open, window, cx);
                if terminal_open && terminal < 1. && self.near_bottom() {
                    self.timeline.scroll_to_bottom();
                }
                if terminal_open && terminal == 1. {
                    chat = chat.child(self.terminal_view(window, cx));
                } else if terminal > 0. || terminal_open {
                    // Clip a full-sized terminal. Animating the PTY geometry
                    // itself would reflow the shell at every frame.
                    chat = chat.child(
                        div()
                            .relative()
                            .flex_none()
                            .w_full()
                            .h(px(self.terminal_height(window) * terminal))
                            .overflow_hidden()
                            .when(terminal_open, |s| {
                                s.child(
                                    self.terminal_view(window, cx)
                                        .absolute()
                                        .top_0()
                                        .left_0()
                                        .right_0(),
                                )
                            })
                            .when(!terminal_open, |s| s.border_t_1().border_color(self.edge())),
                    );
                }
                body = body.child(chat);
                let open = self.panel.is_some();
                let fraction = self.panel_reveal("panel-motion", open, window, cx);
                let overlay = self.panel_sheet(window) || self.panel_maximized();
                if let Some(panel) = self.panel
                    && fraction == 1.
                {
                    body = body.child(
                        self.panel_view(panel, window, cx)
                            .track_focus(&self.area_focus.panel),
                    );
                } else if fraction > 0. || open {
                    let width = self.panel_width(window) * fraction;
                    let mut drawer = div()
                        .relative()
                        .flex_none()
                        .w(px(width))
                        .h_full()
                        .overflow_hidden()
                        .when(overlay, |s| s.absolute().top_0().right_0().occlude());
                    if let Some(panel) = self.panel {
                        drawer = drawer.child(
                            self.panel_view(panel, window, cx)
                                .track_focus(&self.area_focus.panel),
                        );
                    } else {
                        // Rendering the closed surface can restart its tools.
                        drawer = drawer.border_l_1().border_color(self.edge()).bg(self.bg());
                    }
                    body = body.child(drawer);
                }
                main = main.child(body);
            }
            root = root.child(main);
            if let Some(surface) = self.floating_preview(window, cx) {
                root = root.child(surface);
            }
        }
        self.prepare_backdrop(window, cx);
        if self.inbox.is_none()
            && self.workflows.is_none()
            && !self.settings_action_open()
            && !(self.panel.is_some() && self.panel_sheet(window))
            && let Some(overlay) = self.details_overlay(window, cx)
        {
            root = root.child(overlay);
        }
        root = root.children(self.suggestions(window, cx));
        if self.sidebar_drawer && self.loaded && !self.welcome {
            root =
                root.child(
                    row()
                        .absolute()
                        .inset_0()
                        .top(app_menu::height())
                        .occlude()
                        .bg(if self.state.options.light {
                            self.bg().opacity(0.6)
                        } else {
                            rgba(0x000000cc)
                        })
                        .child(self.sidebar_view(window, cx))
                        .child(
                            div().id("dismiss-sidebar").h_full().flex_1().on_click(
                                cx.listener(|this, _, w, cx| this.act(Act::Sidebar, w, cx)),
                            ),
                        ),
                );
        }
        if self.dragging_thread().is_some() {
            root = root.children(self.thread_drag_overlay(window, cx)).child(
                div()
                    .absolute()
                    .inset_0()
                    .occlude()
                    .cursor_grabbing()
                    .on_mouse_move(cx.listener(|this, event, window, cx| {
                        if this.move_thread_drag(event, window, cx) {
                            cx.stop_propagation();
                        }
                    })),
            );
        }
        root = root.children(self.pressure_popup(window, cx));
        if (self.menu.is_none() || self.finding_thread()) && self.settings.is_none() {
            root = root
                .children(self.selection_toolbar(window, cx))
                .children(self.quote_editor(window, cx));
        }
        if let Some(overlay) = self.media_overlay(window, cx) {
            root = root.child(overlay);
        }
        if let Some(preview) = self.review_overlay(window, cx) {
            root = root.child(preview);
        }
        root = root
            .children(self.skill_overlay(window, cx))
            .children(self.model_reference_overlay(window, cx));
        root = root.children(self.terminal_popup(window, cx));
        if let Some(overlay) = self.html_overlay(window, cx) {
            root = root.child(overlay);
        }
        root = root.children(self.backdrop.layer(false));
        root = root.children(self.remove_image_dialog(cx));
        root = root.children(self.attachment_dialog(window, cx));
        if let Some(dialog) = self.workflow_dialog(cx) {
            root = root.child(dialog);
        }
        if let Some(i) = &self.inbox
            && let Some(dialog) = self
                .pull_target_dialog(i, cx)
                .or_else(|| self.save_view_dialog(i, cx))
        {
            root = root.child(dialog);
        }
        if let Some(page) = self.settings {
            root = root.child(self.settings_view(page, window, cx));
            if page == "Projects"
                && let Some(dialog) = self.settings_action_dialog(window, cx)
            {
                root = root.child(dialog);
            }
        } else {
            root = root.children(self.floating_theme_editor(window, cx));
        }
        if self.finding_thread() {
            root = root.child(self.find_bar(window, cx));
        } else if let Some(menu) = self.menu {
            let overlay = self.menu_view(menu, window, cx);
            root = if matches!(menu, Menu::Thread(_)) {
                // A keyboard-opened context menu can overlap the focused row's hint.
                root.child(deferred(overlay).priority(7))
            } else {
                root.child(overlay)
            };
        }
        if let Some(copy) = &self.branch_copy {
            root = root.child(self.branch_copy_view(copy, window, cx));
        }
        if let Some(edit) = &self.edit_menu {
            // The field may belong to a deferred popup, such as the font picker.
            root = root.child(deferred(self.edit_menu_view(edit, window, cx)).priority(9));
        }
        if cfg!(target_os = "linux")
            && !matches!(
                self.menu,
                Some(
                    Menu::Thread(_)
                        | Menu::Folder(_)
                        | Menu::Group(GroupMenu::Heading)
                        | Menu::Header(_)
                        | Menu::Title(_)
                        | Menu::CopyThread(_)
                        | Menu::AutoSettle(_)
                )
            )
            && ((self.menu.is_some() && !self.finding_thread()) || self.settings.is_some())
        {
            let controls = row()
                .id("dialog-window-buttons")
                .absolute()
                .top(px(3.))
                .right_0()
                .occlude()
                .child(self.controls(cx));
            // Linux window buttons remain above attached dropdowns, even
            // when the viewport is too short to clear the title bar.
            root = root.child(deferred(controls).priority(8));
        }
        let import_notice = self.toast.as_deref().is_some_and(|s| {
            s.starts_with("Imported ") && (s.ends_with(" thread") || s.ends_with(" threads"))
        });
        let top_notice = self.toast.as_ref().filter(|s| {
            s.starts_with("Appearance: ")
                || *s == Self::PREVIEW_FIND_UNAVAILABLE
                || import_notice
                || *s == Self::MOVE_SUCCESS
        });
        if let Some(text) = top_notice {
            root = root.child(
                row()
                    .absolute()
                    .right(px(32.))
                    .top(px(84.))
                    .w(px(360.))
                    .h(px(46.))
                    .px(px(14.))
                    .bg(self.surface())
                    .rounded(px(8.))
                    .border_1()
                    .border_color(self.over())
                    .shadow_xl()
                    .font_weight(weight())
                    .when(text == Self::PREVIEW_FIND_UNAVAILABLE, |r| {
                        r.gap(px(8.)).child(icon("info").text_color(rgb(0x2687fe)))
                    })
                    .when(text == Self::MOVE_SUCCESS || import_notice, |r| {
                        r.gap(px(8.))
                            .child(icon("circle-check").text_color(rgb(0x00b981)))
                    })
                    .child(broadcast::label(text.clone(), cx))
                    .child(
                        self.tool("x", Act::Dismiss, cx)
                            .absolute()
                            .top(px(-6.))
                            .right(px(-6.))
                            .size(px(24.))
                            .bg(self.over())
                            .rounded_full(),
                    ),
            );
        } else if let Some(notice) = &self.project_sources.notice {
            root = root.child(
                row()
                    .absolute()
                    .right(px(32.))
                    .top(px(84.))
                    .w(px(360.))
                    .p(px(14.))
                    .items_start()
                    .gap(px(8.))
                    .rounded(px(8.))
                    .bg(self.surface())
                    .border_1()
                    .border_color(self.over())
                    .shadow_xl()
                    .child(if notice.success {
                        icon("circle-check").mt(px(2.)).text_color(rgb(0x00b981))
                    } else {
                        icon("triangle-alert").mt(px(2.)).text_color(rgb(0xd08700))
                    })
                    .child(
                        col()
                            .min_w_0()
                            .flex_1()
                            .gap(px(2.))
                            .child(
                                div()
                                    .font_weight(weight())
                                    .child(broadcast::label(notice.title.clone(), cx)),
                            )
                            .child(
                                div()
                                    .text_color(self.dim())
                                    .child(broadcast::label(notice.detail.clone(), cx)),
                            ),
                    )
                    .child(
                        self.tool("x", Act::Dismiss, cx)
                            .absolute()
                            .top(px(-6.))
                            .right(px(-6.))
                            .size(px(24.))
                            .bg(self.over())
                            .rounded_full(),
                    ),
            );
        } else {
            root = root.children(self.folder_failure(unscale_px(window.viewport_size().width), cx));
        }
        if let Some(badge) = self.ui_scale_badge() {
            root = root.child(deferred(badge).priority(10));
        }
        if let Some(overlay) = self.quit_hold_overlay() {
            root = root.child(deferred(overlay).priority(10));
        }
        if let Some(warning) = self.keybindings_warning(cx) {
            root = root.child(warning);
        } else if let Some(text) = &self.toast
            && top_notice.is_none()
            && self.project_sources.notice.is_none()
        {
            root = root.child(
                row()
                    .absolute()
                    .bottom(px(18.))
                    .right(px(18.))
                    .max_w(px(480.))
                    .p(px(12.))
                    .gap(px(10.))
                    .rounded(px(10.))
                    .bg(self.over())
                    .border_1()
                    .border_color(self.edge())
                    .shadow_lg()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(broadcast::label(text.clone(), cx)),
                    )
                    .child(self.tool("x", Act::Dismiss, cx)),
            );
        }
        root = root
            .children(self.github_prompt_layer(window, cx))
            .children(self.send_notices(window, cx));
        if let Some(alerts) = self.thread_alerts(window, cx) {
            root = root.child(deferred(alerts).priority(9));
        }
        if let Some(switcher) = self.recent_thread_overlay(cx) {
            root = root.child(deferred(switcher).priority(12));
        }
        window_state::resize_edges(
            self.announce_thread(root.children(self.connection_notice(cx))),
            window,
        )
    }
}

pub(super) fn provider_icon(name: &str) -> Svg {
    let data: &[u8] = match name.to_ascii_lowercase().as_str() {
        "claude" | "claude code" | "claudeagent" => {
            include_bytes!("../../assets/providers/claudeAgent.svg")
        }
        "anthropic" => include_bytes!("../../assets/providers/anthropic.svg"),
        "custom" => return icon("server"),
        "codex" | "openai" => include_bytes!("../../assets/providers/codex.svg"),
        "pi" => include_bytes!("../../assets/providers/pi.svg"),
        "grok" | "grok build" => include_bytes!("../../assets/providers/grok.svg"),
        "opencode" => include_bytes!("../../assets/providers/opencode.svg"),
        "ollama" => include_bytes!("../../assets/providers/ollama.svg"),
        "openrouter" => include_bytes!("../../assets/providers/openrouter.svg"),
        "fx" => include_bytes!("../../assets/providers/fx.svg"),
        "kiro" => include_bytes!("../../assets/providers/kiro.svg"),
        "cursor" => include_bytes!("../../assets/providers/cursor.svg"),
        "muse" => include_bytes!("../../assets/providers/muse.svg"),
        "antigravity" => return icon("chevron-up").text_color(rgb(0x588bfc)),
        _ => include_bytes!("../../assets/providers/acpRegistry.svg"),
    };
    svg()
        .data(data)
        .size(px(16.))
        .flex_none()
        .text_color(rgb(if name.starts_with("Claude") {
            0xd97757
        } else {
            0xa3a3a3
        }))
}

pub(super) fn antigravity_icon() -> Img {
    use std::sync::{Arc, LazyLock};
    static LOGO: LazyLock<Arc<Image>> = LazyLock::new(|| {
        Arc::new(Image::from_bytes(
            ImageFormat::Png,
            include_bytes!("../../assets/providers/antigravity.png").to_vec(),
        ))
    });
    img(LOGO.clone()).size(px(16.)).flex_none()
}

impl Workspace {
    fn quit_hold_overlay(&self) -> Option<Stateful<Div>> {
        let press = self.quit_key.as_ref()?;
        Some(
            row()
                .id("quit-hold-overlay")
                .absolute()
                .left_0()
                .right_0()
                .top(relative(0.22))
                .justify_center()
                .px(px(16.))
                .child(
                    row()
                        .justify_center()
                        .max_w_full()
                        .rounded_full()
                        .bg(self.fg().opacity(0.95))
                        .text_color(self.bg())
                        .px(px(32.))
                        .py(px(16.))
                        .text_size(px(24.))
                        .line_height(px(32.))
                        .font_weight(FontWeight::BOLD)
                        .text_center()
                        .shadow_xl()
                        .child(press.hint().to_owned()),
                ),
        )
    }

    pub(super) fn driver_for<'a>(&'a self, name: &'a str) -> &'a str {
        self.state
            .providers
            .iter()
            .find(|p| p.name == name)
            .or_else(|| self.state.generator(name).map(|g| &g.catalog))
            .map_or(name, |p| p.driver_name())
    }

    pub(super) fn provider_badge(&self, id: &str, logo: impl IntoElement) -> AnyElement {
        let Some(color) = self.provider_color(id) else {
            return logo.into_any_element();
        };
        let label = self
            .preference(&format!("provider-label.{id}"), id)
            .chars()
            .take(2)
            .collect::<String>()
            .to_uppercase();
        let text = if color.r * 0.299 + color.g * 0.587 + color.b * 0.114 > 0.6 {
            rgb(0x101010)
        } else {
            rgb(0xffffff)
        };
        div()
            .relative()
            .flex_none()
            .child(logo)
            .child(
                row()
                    .absolute()
                    .right(px(-4.))
                    .bottom(px(-4.))
                    .justify_center()
                    .h(px(10.))
                    .px(px(2.))
                    .rounded_full()
                    .bg(color)
                    .text_color(text)
                    .text_size(px(6.))
                    .line_height(px(8.))
                    .font_weight(FontWeight::BOLD)
                    .child(label),
            )
            .into_any_element()
    }

    pub(super) fn model_trait_icons(&self, selection: &Selection) -> Option<Div> {
        let driver = self.driver_for(&selection.provider);
        let controls = self.model_controls(selection);
        let fast = (controls.fast && selection.fast) || (controls.ultrafast && selection.ultrafast);
        let ultracode = selection.supports_ultracode(driver) && selection.ultracode;
        if !fast && !ultracode {
            return None;
        }
        Some(row().gap(px(6.)).flex_none()
            .when(fast, |s| {
                let ultra = selection.ultrafast && driver == "Codex";
                s.child(div().relative().h(px(12.)).w(px(if ultra {15.} else {12.}))
                    .when(ultra, |s| s.child(icon("zap").absolute().left(px(3.)).size(px(12.)).text_color(self.dim())))
                    .child(svg().absolute().size(px(12.)).text_color(self.dim()).data(
                        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="currentColor"><path d="M14 2L2 14h9l-2 8 13-13h-10z"/></svg>"# as &[u8]
                    ))
                )
            })
            .when(ultracode, |s| s.child(icon("workflow").size(px(12.)).text_color(self.dim()))))
    }

    pub(super) fn model_title(&self, selection: &Selection) -> String {
        if let Some(g) = self.state.generator(&selection.provider) {
            return g
                .catalog
                .model_labels
                .get(&selection.model)
                .unwrap_or(&selection.model)
                .clone();
        }
        if selection.model.is_empty() {
            return selection.provider.clone();
        }
        if let Some(label) = self
            .state
            .providers
            .iter()
            .find(|p| p.name == selection.provider)
            .and_then(|p| p.model_labels.get(&selection.model))
        {
            if let Some(rest) = label
                .strip_prefix("GPT-")
                .or_else(|| label.strip_prefix("GPT "))
                && rest
                    .split([' ', '-'])
                    .any(|s| s.chars().any(char::is_alphabetic))
            {
                return if rest.contains(char::is_whitespace) {
                    rest.to_owned()
                } else {
                    rest.replace('-', " ")
                };
            }
            return label.strip_prefix("Claude ").unwrap_or(label).to_owned();
        }
        if let Some(name) = self.custom_name(selection) {
            return name;
        }
        model_name(&selection.model)
    }
}

pub(super) fn effort_display(value: &str) -> String {
    if value == "persistent" {
        return value.into();
    }
    if value == "xhigh" {
        return "Extra High".into();
    }
    let mut name = value.to_owned();
    if let Some(c) = name.get_mut(..1) {
        c.make_ascii_uppercase();
    }
    name
}

pub(super) fn model_name(id: &str) -> String {
    let Some(slug) = id
        .strip_prefix("gpt-")
        .or_else(|| id.strip_prefix("claude-"))
    else {
        return if id.is_empty() {
            "Choose model".into()
        } else {
            id.to_string()
        };
    };
    let slug = slug
        .rsplit_once('-')
        .filter(|(_, suffix)| suffix.len() == 8 && suffix.bytes().all(|b| b.is_ascii_digit()))
        .map_or(slug, |(slug, _)| slug);
    let mut words = Vec::new();
    let mut previous_number = false;
    for part in slug.split('-') {
        let number = part.parse::<u32>().is_ok();
        if number && previous_number {
            if let Some(last) = words.last_mut() {
                *last = format!("{last}.{part}");
            }
        } else {
            let mut word = part.to_string();
            if let Some(first) = word.get_mut(..1) {
                first.make_ascii_uppercase();
            }
            words.push(word);
        }
        previous_number = number;
    }
    if id.starts_with("gpt-6-") {
        words[0] = "6.0".to_owned();
    }
    words.join(" ")
}
