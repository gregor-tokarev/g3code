use super::*;

/// Resolve System on the client that owns the window. A paired server may
/// have a different desktop, and it cannot persist our current host setting.
pub(in crate::ui) fn system_light(window: &Window) -> bool {
    #[cfg(target_os = "linux")]
    {
        if let Ok(theme) = std::env::var("GTK_THEME") {
            let theme = theme.to_ascii_lowercase();
            if theme.ends_with(":dark") || theme.ends_with("-dark") {
                return false;
            }
            if theme.ends_with(":light") || theme.ends_with("-light") {
                return true;
            }
        }
        // GPUI can find another desktop's portal through XDG_RUNTIME_DIR
        // in an isolated X11 session. Chromium defaults to light here.
        if std::env::var_os("DISPLAY").is_some()
            && [
                "DBUS_SESSION_BUS_ADDRESS",
                "XDG_CURRENT_DESKTOP",
                "DESKTOP_SESSION",
                "WAYLAND_DISPLAY",
            ]
            .iter()
            .all(|key| std::env::var_os(key).is_none_or(|v| v.is_empty()))
        {
            return true;
        }
    }
    matches!(
        window.appearance(),
        WindowAppearance::Light | WindowAppearance::VibrantLight
    )
}
use std::{
    cell::Cell,
    rc::Rc,
    sync::{Arc, LazyLock},
};

// Paired light and dark samples from shared/themePreview.ts and themePalettes.ts.
// The first color is the canvas mixed 80/20 with the preview base in Oklab.
// The remaining colors are the accent, message action and message surface.
const SWATCHES: [[[u32; 4]; 2]; 6] = [
    [
        [0xfdfdfd, 0xf4f4f5, 0x4f46e5, 0xe4e4e7],
        [0x0a0a0a, 0x1c1c1f, 0x8b9cff, 0x27272a],
    ],
    [
        [0xfdf9fd, 0xdb2777, 0xdb2777, 0xf7def2],
        [0x1a171f, 0xa3004c, 0xa3004c, 0x2b2431],
    ],
    [
        [0xf5f9f6, 0x1b7d50, 0x8f6410, 0xcce1d7],
        [0x17211d, 0x69d69a, 0xe3b34e, 0x37664d],
    ],
    [
        [0xf7f8fa, 0x2672af, 0x0a6f75, 0xd0dfeb],
        [0x141c24, 0x70b9ee, 0x5bd0d6, 0x375871],
    ],
    [
        [0xfaf8f7, 0xae552a, 0xb23535, 0xebdad1],
        [0x221917, 0xf09a64, 0xf78a7a, 0x704b34],
    ],
    [
        [0xf9f8fb, 0x7253b9, 0xa82c87, 0xdfd9ee],
        [0x181623, 0x9d7df2, 0xf099d8, 0x4b3d72],
    ],
];

fn render_orb(base: u32, accent: u32, action: u32, mode: usize, blur: u8) -> Arc<Image> {
    let mid = if mode == 0 { 0.72 } else { 0.62 };
    let angle = mode * 180;
    let data = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="104" height="104" viewBox="0 0 52 52">
            <defs>
              <radialGradient id="accent" cx="72%" cy="22%" r="61.575%">
                <stop stop-color="#{accent:06x}"/>
                <stop offset="48.276%" stop-color="#{accent:06x}" stop-opacity="{mid}"/>
                <stop offset="1" stop-color="#{accent:06x}" stop-opacity="0"/>
              </radialGradient>
              <radialGradient id="action" cx="18%" cy="82%" r="63.78%">
                <stop stop-color="#{action:06x}" stop-opacity=".45"/>
                <stop offset="1" stop-color="#{action:06x}" stop-opacity="0"/>
              </radialGradient>
              <filter id="blur" color-interpolation-filters="sRGB"><feGaussianBlur stdDeviation="{blur}"/></filter>
              <clipPath id="circle"><circle cx="26" cy="26" r="26"/></clipPath>
            </defs>
            <g clip-path="url(#circle)">
              <g transform="rotate({angle} 26 26) translate(-2.6 -2.6) scale(1.1)" filter="url(#blur)">
                <circle cx="26" cy="26" r="26" fill="#{base:06x}"/>
                <circle cx="26" cy="26" r="26" fill="url(#action)"/>
                <circle cx="26" cy="26" r="26" fill="url(#accent)"/>
              </g>
            </g></svg>"##
    );
    Arc::new(Image::from_bytes(ImageFormat::Svg, data.into_bytes()))
}
pub(in crate::ui) fn theme_orb(index: usize, light: bool, compact: bool) -> Arc<Image> {
    // CSS radial gradients extend to the farthest corner of the 52px square.
    // Rotate the dark sample to put the accent at the opposite corner.
    // CSS keeps the blur at three screen pixels when shrinking the sample.
    type Samples = [[Arc<Image>; 2]; 6];
    fn orbs(blur: u8) -> Samples {
        SWATCHES.map(|samples| {
            std::array::from_fn(|mode| {
                let [base, accent, action, _] = samples[mode];
                render_orb(base, accent, action, mode, blur)
            })
        })
    }
    static ORBS: LazyLock<Samples> = LazyLock::new(|| orbs(3));
    static SMALL: LazyLock<Samples> = LazyLock::new(|| orbs(13));
    let images = if compact { &*SMALL } else { &*ORBS };
    images[index][usize::from(!light)].clone()
}

/// The preview mirrors the shell using ordinary primitives, so it scales with the preferences pane.
pub(super) fn saved_orb(t: &themes::Saved, light: bool) -> Option<Arc<Image>> {
    let colors = t.colors(light)?;
    let get = |role: &str| colors.get(role).copied().unwrap_or_default();
    let base = rgb(get("canvas")).blend(rgb(if light { 0xffffff } else { 0x09090b }).opacity(0.2));
    Some(
        t.orbs[usize::from(!light)]
            .get_or_init(|| {
                render_orb(
                    u32::from(base) >> 8,
                    get("accent"),
                    get("messageAction"),
                    usize::from(!light),
                    3,
                )
            })
            .clone(),
    )
}

fn scheme_preview(workspace: &Workspace, scheme: &str) -> Div {
    if scheme == "System" {
        // Clip two full previews at a common midpoint. Splitting each individual
        // bubble would put the day/night boundary in a different place on every row.
        return row()
            .w_full()
            .h(px(140.))
            .rounded(px(8.))
            .overflow_hidden()
            .children(["Light", "Dark"].map(|mode| {
                div()
                    .relative()
                    .w(relative(0.5))
                    .h_full()
                    .overflow_hidden()
                    .child(
                        scheme_preview(workspace, mode)
                            .absolute()
                            .top_0()
                            .w(relative(2.))
                            .when(mode == "Light", |s| s.left_0())
                            .when(mode == "Dark", |s| s.right_0()),
                    )
            }));
    }
    let light = scheme == "Light";
    let theme = workspace.theme_for_mode(light);
    let index = THEMES.iter().position(|name| *name == theme).unwrap_or(0);
    let [_, _, action, message] = SWATCHES[index][usize::from(!light)];
    let color =
        |role, day, night| workspace.mode_color(light, role, rgb(if light { day } else { night }));
    let paper = color("bg", 0xfcfcfc, 0x0a0a0a);
    let surface = color("surface", 0xffffff, 0x121212);
    let sidebar = color("sidebar", 0xfafafa, 0x0f0f10);
    let accent = color("over", 0xf4f4f5, 0x27272a);
    let message = workspace
        .theme_color(light, "messageSurface")
        .map_or(message, |c| u32::from(c) >> 8);
    let action = if theme == "Custom" {
        workspace.mode_color(light, "accent", rgb(action))
    } else {
        workspace
            .theme_color(light, "messageAction")
            .unwrap_or(rgb(action))
    };
    let line = rgb(0x7f7f7f).opacity(0.25);
    let bar = |x, y, width, height| {
        div()
            .absolute()
            .left(relative(x))
            .top(relative(y))
            .w(relative(width))
            .h(relative(height))
            .rounded_full()
            .bg(line)
    };
    row()
        .relative()
        .w_full()
        .h(px(140.))
        .rounded(px(8.))
        .overflow_hidden()
        .border_1()
        .border_color(workspace.edge().opacity(0.6))
        .bg(paper)
        .child(
            div()
                .w(relative(0.22))
                .h_full()
                .bg(sidebar)
                .border_r_1()
                .border_color(line),
        )
        .child(
            bar(0.03, 0.08, 0.16, 0.08)
                .bg(surface)
                .border_1()
                .border_color(line),
        )
        .child(bar(0.03, 0.22, 0.16, 0.07).bg(accent))
        .child(bar(0.03, 0.32, 0.16, 0.07).bg(rgb(message)).opacity(0.7))
        .child(bar(0.03, 0.42, 0.16, 0.07).bg(rgb(message)).opacity(0.5))
        .child(bar(0.48, 0.11, 0.24, 0.09).bg(rgb(message)))
        .child(bar(0.27, 0.28, 0.34, 0.05))
        .child(bar(0.27, 0.38, 0.26, 0.05))
        .child(
            row()
                .absolute()
                .left(relative(0.26))
                .right(relative(0.06))
                .bottom(relative(0.08))
                .h(relative(0.15))
                .px(px(4.))
                .justify_between()
                .border_1()
                .border_color(line)
                .rounded(px(6.))
                .bg(surface)
                .child(
                    div()
                        .w(relative(0.34))
                        .h(px(5.))
                        .rounded_full()
                        .bg(line)
                        .opacity(0.7),
                )
                .child(div().size(px(12.)).rounded_full().bg(action)),
        )
        .child(
            col()
                .absolute()
                .top(relative(0.08))
                .right(relative(0.05))
                .w(relative(0.2))
                .h(relative(0.46))
                .rounded(px(8.))
                .bg(surface)
                .border_1()
                .border_color(line)
                .shadow_md()
                .justify_around()
                .children([rgb(0x34d399), action, rgb(0xfbbf24)].map(|color| {
                    row()
                        .mx(relative(0.11))
                        .gap(px(4.))
                        .child(div().size(px(3.)).rounded_full().bg(color).opacity(0.55))
                        .child(div().w(relative(0.52)).h(px(4.)).rounded_full().bg(line))
                })),
        )
}

#[derive(Clone, Copy)]
pub(super) struct AppearanceRange {
    key: &'static str,
    label: &'static str,
    description: &'static str,
    min: u16,
    max: u16,
    default: u16,
    step: u16,
}

pub(in crate::ui) const UI_SCALE: AppearanceRange = AppearanceRange {
    key: scale::KEY,
    label: "Interface scale",
    description: "Scale text, controls, and spacing across the entire interface.",
    min: scale::MIN_PERCENT,
    max: scale::MAX_PERCENT,
    default: scale::DEFAULT_PERCENT,
    step: scale::STEP_PERCENT,
};
pub(super) const CONTRAST: AppearanceRange = AppearanceRange {
    key: "appearance-contrast",
    label: "Contrast",
    description: "Adjust the contrast of colors and borders across the interface.",
    min: 50,
    max: 200,
    default: 100,
    step: 5,
};
pub(super) const GLASS: AppearanceRange = AppearanceRange {
    key: "glass-opacity",
    label: "Glass opacity",
    description: "Higher values make menus, dialogs, and the composer more solid.",
    min: 40,
    max: 100,
    default: 80,
    step: 5,
};
const PANELS: AppearanceRange = AppearanceRange {
    key: "panel-animations",
    label: "Panel animations",
    description: "Set how fast panels open and close.",
    min: 0,
    max: 400,
    default: 0,
    step: 25,
};

impl AppearanceRange {
    pub(super) fn value(self, ws: &Workspace) -> u16 {
        ws.preference(self.key, "")
            .parse::<u16>()
            .ok()
            .filter(|v| (self.min..=self.max).contains(v) && v.is_multiple_of(self.step))
            .unwrap_or(self.default)
    }

    fn set(self, ws: &mut Workspace, value: u16, window: &mut Window, cx: &mut Context<Workspace>) {
        let previous = self.value(ws);
        if previous == value {
            return;
        }
        let prefs = &mut ws.state.options.preferences;
        if value == self.default {
            prefs.remove(self.key);
        } else {
            prefs.insert(self.key.into(), value.to_string());
        }
        if device_theme::is_theme_key(self.key) {
            ws.save_device_theme();
        } else {
            ws.save_settings();
        }
        if self.key == scale::KEY {
            scale::set(value);
            let rem = px(16.);
            Theme::global_mut(cx).font_size = rem;
            window.set_rem_size(rem);
            let offset = ws.preferences.scroll.offset();
            let ratio = f32::from(value) / f32::from(previous);
            ws.preferences
                .scroll
                .set_offset(point(offset.x, offset.y * ratio));
            cx.refresh_windows();
        }
        cx.notify();
    }
}

struct Reveal {
    scope: Option<Id>,
    start: std::time::Instant,
    from: f32,
    to: f32,
    fraction: f32,
}

impl Workspace {
    pub(in crate::ui) fn panel_reveal(
        &self,
        key: &'static str,
        open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> f32 {
        let duration = PANELS.value(self);
        let target = if open { 1. } else { 0. };
        if duration == 0 || cx.reduce_motion() {
            return target;
        }
        let now = std::time::Instant::now();
        let scope = self.selected;
        let state = window.use_keyed_state(key, cx, |_, _| Reveal {
            scope,
            start: now,
            from: target,
            to: target,
            fraction: target,
        });
        {
            let motion = state.read(cx);
            if motion.scope == scope && motion.to == target && motion.fraction == target {
                return target;
            }
        }
        let fraction = state.update(cx, |motion, _| {
            // Never carry a partially visible drawer to another conversation.
            if motion.scope != scope {
                motion.scope = scope;
                motion.fraction = target;
                motion.to = target;
            }
            if motion.to != target {
                motion.from = motion.fraction;
                motion.to = target;
                motion.start = now
                    .checked_sub(std::time::Duration::from_millis(16))
                    .unwrap_or(now);
            }
            if motion.fraction != target {
                let elapsed = now.duration_since(motion.start).as_secs_f32() * 1000.;
                let progress = (elapsed / f32::from(duration)).min(1.);
                // Match the CSS ease-out curve on the sidebar, terminal and preview.
                let ease = kit::base::animation::cubic_bezier(0., 0., 0.2, 1.);
                motion.fraction = target + (motion.from - target) * (1. - ease(progress));
            }
            motion.fraction
        });
        if fraction != target {
            window.request_animation_frame();
        }
        fraction
    }

    fn panel_animation_preview(
        &self,
        compact: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let state = window.use_keyed_state("panel-sample-open", cx, |_, _| true);
        let open = *state.read(cx);
        let fraction = self.panel_reveal("panel-sample-motion", open, window, cx);
        self.settings_click("panel-sample", cx, move |_, _, cx| {
            state.update(cx, |open, _| *open = !*open);
        })
        .aria_label("Replay panel animation preview")
        .w(px(if compact { 80. } else { 112. }))
        .h(px(40.))
        .when(!compact, |s| s.mr(px(4.)))
        .border_1()
        .border_color(self.edge())
        .bg(self.bg())
        .p(px(4.))
        .gap_0()
        .overflow_hidden()
        .child(
            div()
                .rounded(px(6.))
                .h_full()
                .w(px(16. * fraction))
                .bg(self.scheme_color("sidebar", self.surface())),
        )
        .child(
            col()
                .h_full()
                .min_w_0()
                .flex_1()
                .px(px(4.))
                .child(col().flex_1().gap(px(4.)).pt(px(4.)).children(
                    [(1., 0.25), (0.8, 0.2), (0.6, 0.15)].map(|(width, opacity)| {
                        div()
                            .h(px(2.))
                            .w(relative(width))
                            .rounded_full()
                            .bg(self.dim().opacity(opacity))
                    }),
                ))
                .child(
                    row()
                        .h(px(8. * fraction))
                        .overflow_hidden()
                        .bg(self.fg().opacity(0.05))
                        .px(px(8.))
                        .when(fraction > 0., |s| s.border_t_1().border_color(self.edge()))
                        .child(
                            div()
                                .h(px(1.))
                                .w(relative(0.66))
                                .bg(self.dim().opacity(0.25)),
                        ),
                ),
        )
        .child(
            div()
                .rounded(px(6.))
                .h_full()
                .w(px(20. * fraction))
                .bg(self.surface()),
        )
    }

    pub(super) fn appearance_action(&self) -> Rgba {
        // Maintainer themes use their message action color for sliders, switches and
        // their accent color for the rings around the selected tiles.
        let light = self.state.options.light;
        let theme = self.theme_for_mode(light);
        let accent = THEMES
            .iter()
            .position(|name| *name == theme)
            .filter(|index| *index != 0)
            .map_or_else(
                || self.settings_accent(),
                |index| rgb(SWATCHES[index][usize::from(!light)][2]),
            );
        self.preview_color("messageAction")
            .or_else(|| self.theme_color(light, "messageAction"))
            .unwrap_or(accent)
    }

    // The scheme outline and the slider's inner focus ring follow Contrast.
    // Swatches and the track keep the theme's original colors.
    fn appearance_focus_color(&self) -> Rgba {
        let accent = self.settings_accent();
        match CONTRAST.value(self) {
            v if v > 100 => palette::mix_oklab(accent, self.fg(), f32::from(v - 100) / 400.),
            _ => self.text_contrast(accent),
        }
    }

    fn appearance_slider(
        &self,
        range: AppearanceRange,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let value = range.value(self);
        let key = range.key;
        let label = range.label;
        let span = f32::from(range.max - range.min);
        let steps = span / f32::from(range.step);
        let panels = key == PANELS.key;
        let suffix = if panels { " ms" } else { "%" };
        let accent = self.appearance_action();
        let state = window.use_keyed_state(format!("{key}-state"), cx, |_, cx| {
            (
                cx.focus_handle().tab_stop(true),
                Rc::new(Cell::new(None::<(f32, f32)>)),
            )
        });
        let (focus, dragging) = state.read(cx).clone();
        let down = dragging.clone();
        let compact = self.preferences.phone;
        let width = if compact {
            let reserved = if panels { 168. } else { 60. };
            (self.preferences.row_width - reserved).max(32.)
        } else if panels {
            132.
        } else {
            148.
        };
        let thumb = (width - 16.) * f32::from(value - range.min) / span;
        let track = Rc::new(Cell::new((0_f32, f32::from(px(width - 16.)).max(1.))));
        let start = track.clone();
        let at = move |x: f32, (origin, usable): (f32, f32)| {
            let step = ((x - origin) / usable.max(1.) * steps)
                .round()
                .clamp(0., steps);
            range.min + range.step * step as u16
        };
        let slide = cx.listener(move |this, &(x, geom): &(f32, (f32, f32)), win, cx| {
            range.set(this, at(x, geom), win, cx);
        });
        let slider = row()
            .when(
                self.preferences.reveal_row_control
                    && self.preferences.row_focus.as_ref() == Some(&focus),
                |s| self.reveal_settings_control(s, false),
            )
            .id(key)
            .group(key)
            .aria_label(format!("{label}, {value}{suffix}"))
            .track_focus(&focus)
            .relative()
            .flex_none()
            .w(px(width))
            .h(px(24.))
            .cursor_pointer()
            .child(
                row()
                    .w_full()
                    .h(px(6.))
                    .rounded_full()
                    .bg(self.dim().opacity(0.22))
                    .child(div().w(px(thumb + 8.)).h_full().rounded_full().bg(accent)),
            )
            .child(
                div()
                    .id("thumb")
                    .absolute()
                    .top(px(4.))
                    .left(px(thumb))
                    .size(px(16.))
                    .rounded_full()
                    .bg(self.bg())
                    .border_2()
                    .border_color(accent)
                    .group_hover(key, |s| {
                        s.size(px(17.28)).top(px(3.36)).left(px(thumb - 0.64))
                    })
                    .group_active(key, |s| s.size(px(15.)).top(px(4.5)).left(px(thumb + 0.5)))
                    .when(self.preferences.nav_focus.as_ref() == Some(&focus), |s| {
                        s.p(px(1.)).child(
                            div()
                                .size_full()
                                .rounded_full()
                                .border_2()
                                .border_color(self.appearance_focus_color()),
                        )
                    }),
            )
            .child(
                canvas(
                    move |bounds, _, _| {
                        let inset = f32::from(px(8.));
                        let usable = (f32::from(bounds.size.width) - 2. * inset).max(1.);
                        track.set((f32::from(bounds.left()) + inset, usable));
                    },
                    move |_, _, w, _| {
                        // Keep tracking a drag when the pointer leaves the thin track,
                        // anchored to the track geometry captured on mouse-down.
                        let active = dragging.clone();
                        w.on_mouse_event(move |e: &MouseMoveEvent, phase, w, cx| {
                            if phase == DispatchPhase::Capture
                                && let Some(geom) = active.get()
                            {
                                if e.pressed_button == Some(MouseButton::Left) {
                                    slide(&(f32::from(e.position.x), geom), w, cx);
                                } else {
                                    active.set(None);
                                }
                            }
                        });
                        w.on_mouse_event(move |e: &MouseUpEvent, phase, _, _| {
                            if phase == DispatchPhase::Capture && e.button == MouseButton::Left {
                                dragging.set(None);
                            }
                        });
                    },
                )
                .absolute()
                .inset_0(),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &MouseDownEvent, win, cx| {
                    focus.focus(win, cx);
                    let geom = start.get();
                    down.set(Some(geom));
                    range.set(this, at(f32::from(e.position.x), geom), win, cx);
                    cx.stop_propagation();
                }),
            )
            .on_key_down(cx.listener(move |this, e: &KeyDownEvent, win, cx| {
                let value = range.value(this);
                let page = (steps / 10.).round().max(1.) as u16 * range.step;
                let next = match e.keystroke.key.as_str() {
                    "left" | "down" => value.saturating_sub(range.step),
                    "right" | "up" => value.saturating_add(range.step),
                    "pagedown" => value.saturating_sub(page),
                    "pageup" => value.saturating_add(page),
                    "home" => range.min,
                    "end" => range.max,
                    _ => return,
                };
                range.set(this, next.clamp(range.min, range.max), win, cx);
                cx.stop_propagation();
            }));
        let reset = (value != range.default).then(|| {
            self.settings_click(format!("reset-{key}"), cx, move |this, win, cx| {
                range.set(this, range.default, win, cx)
            })
            .size(px(20.))
            .rounded(px(3.))
            .aria_label(format!("Reset {} to default", label.to_lowercase()))
            .child(icon("undo-2").size(px(12.)).text_color(self.dim()))
        });
        let control = row()
            .gap(px(12.))
            .flex_none()
            .when(panels, |s| {
                s.child(self.panel_animation_preview(compact, window, cx))
            })
            .child(
                row()
                    .w(px(if panels { 64. } else { 48. }))
                    .h(px(24.))
                    .justify_center()
                    .rounded(px(6.))
                    .font_family(if cfg!(target_os = "macos") {
                        "Menlo"
                    } else {
                        "Liberation Mono"
                    })
                    .font_weight(weight())
                    .text_size(px(12.))
                    .bg(self.scheme_color(
                        "muted",
                        if self.state.options.light {
                            rgb(0xf4f4f5)
                        } else {
                            rgb(0x0f0f0f)
                        },
                    ))
                    .child(format!("{value}{suffix}")),
            )
            .child(slider);
        let setting_row = self.settings_row_with_reset(label, range.description, control, reset);
        if key != scale::KEY {
            return setting_row;
        }
        #[derive(Clone, Copy)]
        struct ScaleAnchor {
            rel_top: Pixels,
            visible: bool,
            percent: u16,
            settle_frames: u8,
        }
        let anchor_state = window.use_keyed_state("ui-scale-scroll-anchor", cx, |_, _| {
            Rc::new(Cell::new(None::<ScaleAnchor>))
        });
        let anchor = anchor_state.read(cx).clone();
        let scroll = self.preferences.scroll.clone();
        // Changing interface scale reflows the theme grid above this row and
        // resizes all heights. Keep this row anchored at the same vertical
        // position inside the settings viewport across scale changes and resets.
        setting_row.on_children_prepainted(move |children, window, _| {
            let Some(first) = children.first() else {
                return;
            };
            let view = scroll.bounds();
            if view.size.height <= px(0.) {
                return;
            }
            let top = first.top();
            let bottom = first.bottom();
            let row_h = first.size.height;
            let rel = top - view.top();
            let visible = bottom > view.top() && top < view.bottom();
            match anchor.get() {
                None => {
                    anchor.set(Some(ScaleAnchor {
                        rel_top: rel,
                        visible,
                        percent: value,
                        settle_frames: 0,
                    }));
                }
                Some(prev) if prev.percent != value => {
                    anchor.set(Some(ScaleAnchor {
                        rel_top: prev.rel_top,
                        visible: prev.visible,
                        percent: value,
                        settle_frames: if prev.visible { 2 } else { 0 },
                    }));
                    if prev.visible {
                        let offset_at_paint = scroll.offset();
                        let scroll = scroll.clone();
                        window.on_next_frame(move |window, _| {
                            let view = scroll.bounds();
                            if view.size.height <= px(0.) {
                                return;
                            }
                            let max_rel = (view.size.height - row_h).max(px(0.));
                            let target_top = view.top() + prev.rel_top.clamp(px(0.), max_rel);
                            let delta = target_top - top;
                            if delta.abs() > px(0.5) {
                                let y = (offset_at_paint.y + delta)
                                    .clamp(-scroll.max_offset().y, px(0.));
                                if (y - scroll.offset().y).abs() > px(0.5) {
                                    scroll.set_offset(point(offset_at_paint.x, y));
                                    window.refresh();
                                }
                            }
                        });
                    }
                }
                Some(prev) if prev.settle_frames > 0 && prev.visible => {
                    let max_rel = (view.size.height - row_h).max(px(0.));
                    let target_top = view.top() + prev.rel_top.clamp(px(0.), max_rel);
                    let delta = target_top - top;
                    let offset = scroll.offset();
                    let next_y = (offset.y + delta).clamp(-scroll.max_offset().y, px(0.));
                    if delta.abs() > px(1.) && (next_y - offset.y).abs() > px(0.5) {
                        anchor.set(Some(ScaleAnchor {
                            rel_top: prev.rel_top,
                            visible: true,
                            percent: value,
                            settle_frames: prev.settle_frames - 1,
                        }));
                        let scroll = scroll.clone();
                        window.on_next_frame(move |window, _| {
                            let y =
                                (offset.y + delta).clamp(-scroll.max_offset().y, px(0.));
                            if (y - scroll.offset().y).abs() > px(0.5) {
                                scroll.set_offset(point(offset.x, y));
                                window.refresh();
                            }
                        });
                    } else {
                        anchor.set(Some(ScaleAnchor {
                            rel_top: rel,
                            visible,
                            percent: value,
                            settle_frames: 0,
                        }));
                    }
                }
                Some(_) => {
                    anchor.set(Some(ScaleAnchor {
                        rel_top: rel,
                        visible,
                        percent: value,
                        settle_frames: 0,
                    }));
                }
            }
        })
    }

    fn theme_tile_fill(&self, selected: bool, hovered: bool) -> Rgba {
        if selected || hovered {
            let tint = self.scheme_color(
                "over",
                if self.state.options.light {
                    rgb(0xf4f4f5)
                } else {
                    rgb(0x141414)
                },
            );
            self.bg()
                .blend(tint.opacity(if selected { 0.3 } else { 0.1 }))
        } else {
            self.bg().blend(self.surface().opacity(0.6))
        }
    }

    fn theme_focus_ring(&self, inset: f32) -> Vec<BoxShadow> {
        // Keep keyboard focus distinguishable from the accent selection ring.
        let mut ring = self.inset_focus_ring(inset);
        if let Some(outline) = ring.first_mut() {
            outline.color = self.fg().opacity(0.6).into();
        }
        ring
    }

    fn theme_tab_stop(
        &self,
        button: Stateful<Div>,
        id: impl Into<SharedString>,
        ring: Vec<BoxShadow>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let handle = self.preferences.discovery.control(&id.into(), cx);
        let reveal = self.preferences.reveal_row_control
            && self.preferences.row_focus.as_ref() == Some(&handle);
        button
            .track_focus(&handle)
            .tab_index(0)
            .when(
                self.preferences.themes.grid_focus.as_ref() == Some(&handle),
                |s| {
                    s.focus(|s| s.shadow(ring)).on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.preferences.themes.grid_focus = None;
                            cx.notify();
                        }),
                    )
                },
            )
            .when(reveal, |s| {
                // Measure the whole control, including its padding, without changing the grid.
                let bounds = div().absolute().inset_0().child(div().size_full());
                s.relative()
                    .child(self.reveal_settings_control(bounds, false))
            })
    }

    fn theme_card(
        &self,
        index: usize,
        group: &[&themes::Saved],
        w: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let saved = self.selected_variant(group);
        let variants = group.len() > 1;
        let name = saved.map_or_else(
            || THEMES[index],
            |t| {
                if variants {
                    t.collection.as_ref().unwrap().1.as_str()
                } else {
                    t.name.as_str()
                }
            },
        );
        let key = saved.map_or_else(|| name.to_owned(), |t| format!("user:{}", t.id));
        let single = saved.and_then(themes::Saved::single);
        let sample = |light: bool| {
            let selected = self.theme_for_mode(light) == key;
            let key = key.clone();
            let image = if let Some(t) = saved {
                saved_orb(t, light)?
            } else {
                theme_orb(index, light, false)
            };
            let mode = if light { "light" } else { "dark" };
            let orb = div()
                .size(px(56.))
                .rounded_full()
                .children(self.theme_marker("canvas"))
                .border_2()
                .border_color(self.bg())
                .shadow(vec![BoxShadow {
                    color: rgba(0x00000014).into(),
                    offset: point(px(0.), px(1.)),
                    blur_radius: px(2.),
                    spread_radius: px(0.),
                    inset: false,
                }])
                .when(!selected, |s| {
                    s.group_hover("theme-orb", |s| s.size(px(58.8)))
                })
                .child(img(image).size_full());
            Some(
                self.settings_control(format!("theme-{index}-{mode}"), cx, move |this, _, _| {
                    this.apply_theme_mode(&key, light)
                })
                .map(|s| {
                    self.theme_tab_stop(
                        s,
                        format!("theme-{index}-{mode}"),
                        self.theme_focus_ring(3.),
                        cx,
                    )
                })
                .block_mouse_except_scroll()
                .hover_listener_mode(gpui::HoverListenerMode::InputModalityIndependent)
                .aria_label(format!("Use {name} {mode} mode"))
                .aria_selected(selected)
                .map(|s| {
                    self.with_hint(
                        s,
                        format!("theme-{index}-{mode}"),
                        format!("Use for {mode} mode only"),
                        true,
                        cx,
                    )
                })
                .group("theme-orb")
                .when(selected, |s| s.children(self.theme_marker("accent")))
                .rounded_full()
                .size(px(68.))
                .relative()
                .child(
                    row()
                        .justify_center()
                        .size_full()
                        .rounded_full()
                        .when(selected, |s| {
                            s.border_2().border_color(self.settings_accent())
                        })
                        .child(orb),
                )
                .when(selected, |s| {
                    s.child(
                        row()
                            .absolute()
                            .bottom(px(2.))
                            .right(px(2.))
                            .rounded_full()
                            .justify_center()
                            .size(px(20.))
                            .border_1()
                            .border_color(self.edge().opacity(0.7))
                            .shadow_sm()
                            .bg(self.bg())
                            .children(self.theme_marker("text"))
                            .child(
                                icon(if light { "sun" } else { "moon" })
                                    .size(px(12.))
                                    .text_color(self.fg()),
                            ),
                    )
                }),
            )
        };
        let choose = || {
            let key = key.clone();
            let defaults = [true, false].map(|light| {
                group
                    .iter()
                    .find(|t| t.colors(light).is_some())
                    .map(|t| format!("user:{}", t.id))
            });
            let reset = group.first().and_then(|t| {
                t.collection
                    .as_ref()
                    .map(|(id, _)| (id.clone(), t.id.clone()))
            });
            move |this: &mut Self, _: &mut Window, _: &mut Context<Self>| {
                if variants {
                    if let Some((id, first)) = &reset {
                        this.preferences
                            .themes
                            .variant
                            .insert(id.clone(), first.clone());
                    }
                    for (light, selected) in [true, false].into_iter().zip(defaults.iter()) {
                        if let Some(id) = selected {
                            this.apply_theme_mode(id, light);
                        }
                    }
                } else if let Some(light) = single {
                    this.apply_theme_mode(&key, light)
                } else {
                    this.apply_theme(&key)
                }
            }
        };
        let action = |kind: &'static str, glyph: &'static str, tip: &'static str| {
            let key = key.clone();
            self.settings_click(format!("theme-{kind}-{index}"), cx, move |s, w, cx| {
                s.hint = None;
                let id = key.strip_prefix("user:").unwrap_or(&key);
                match kind {
                    "export" => s.export_theme(id, w, cx),
                    "remove" => s.confirm_remove_theme(id, w, cx),
                    _ => s.open_theme(&key, kind == "duplicate", kind == "edit", w, cx),
                }
            })
            .map(|s| {
                self.theme_tab_stop(
                    s,
                    format!("theme-{kind}-{index}"),
                    self.inset_focus_ring(1.),
                    cx,
                )
            })
            .block_mouse_except_scroll()
            .hover_listener_mode(gpui::HoverListenerMode::InputModalityIndependent)
            .aria_label(format!("{kind} {name}"))
            .map(|s| self.with_hint(s, format!("theme-{kind}-{index}"), tip.to_owned(), true, cx))
            .children(self.theme_marker("mutedForeground"))
            .size(px(if self.preferences.phone { 28. } else { 24. }))
            .child(
                icon(glyph)
                    .size(px(if self.preferences.phone { 16. } else { 14. }))
                    .text_color(self.dim()),
            )
        };
        let tip = if variants {
            "Use the first variants for light and dark"
        } else {
            match single {
                Some(true) => "Use for light mode only",
                Some(false) => "Use for dark mode only",
                None => "Use for both light and dark",
            }
        };
        // The card owns the keyboard hint. Only pointing at a swatch or action
        // replaces it with a more specific hint.
        let card_id: SharedString = format!("theme-{index}").into();
        let group_focus = self
            .preferences
            .discovery
            .control(&card_id, cx)
            .tab_stop(false);
        let keyboard = self.preferences.themes.grid_focus_hint
            && self.preferences.themes.grid_focus.is_some()
            && group_focus.contains_focused(w, cx)
            && !self.preferences.themes.modal();
        self.settings_control(card_id.clone(), cx, choose())
            .track_focus(&group_focus)
            .tab_stop(false)
            .map(|s| self.usage_hint(s, card_id.to_string(), tip, keyboard, cx))
            .children(self.theme_marker("surface"))
            .flex_col()
            .flex_1()
            .min_w_0()
            .h(px(if self.preferences.phone { 130. } else { 126. }))
            .p(px(12.))
            .gap(px(6.))
            .rounded(px(12.))
            .border_1()
            .border_color(self.edge().opacity(0.7))
            .bg(self.theme_tile_fill(false, false))
            .hover(|s| s.bg(self.theme_tile_fill(false, true)))
            .child(if variants {
                self.variant_strip(group, w, cx)
            } else {
                row()
                    .h(px(68.))
                    .relative()
                    .justify_center()
                    .gap(px(10.))
                    .children(sample(true))
                    .children(sample(false))
            })
            .child(
                row()
                    .h(px(26.))
                    .w_full()
                    .text_size(px(14.))
                    .child(
                        self.settings_control(format!("theme-label-{index}"), cx, choose())
                            .map(|s| {
                                self.theme_tab_stop(
                                    s,
                                    format!("theme-label-{index}"),
                                    self.inset_focus_ring(1.),
                                    cx,
                                )
                            })
                            .aria_label(format!("Use {name} theme"))
                            .rounded(px(3.))
                            .h(px(20.))
                            .min_w_0()
                            .flex_shrink(1.)
                            .children(self.theme_marker("text"))
                            .child(div().truncate().child(name.to_string())),
                    )
                    .child(spacer())
                    .child(
                        row()
                            .gap(px(4.))
                            .child(action("duplicate", "copy", "Duplicate theme"))
                            .when(saved.is_some(), |s| {
                                s.child(action("edit", "pencil", "Edit theme"))
                                    .child(action("export", "upload", "Export theme file"))
                                    .child(action(
                                        "remove",
                                        "trash-2",
                                        if variants {
                                            "Remove themes"
                                        } else {
                                            "Remove theme"
                                        },
                                    ))
                            }),
                    ),
            )
    }

    pub(in crate::ui) fn appearance_mode(&self) -> &str {
        self.preference(
            "scheme",
            if self.state.options.light {
                "Light"
            } else {
                "System"
            },
        )
    }

    pub(super) fn appearance(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Vec<Div> {
        // A new Tab target takes the hint. A swatch that subsequently moves
        // under the pointer may replace the hint without stealing focus.
        let hovered = self
            .hint
            .as_ref()
            .is_some_and(|h| h.trigger.starts_with("theme-"));
        let focus = window.focused(cx);
        let themes = &mut self.preferences.themes;
        if themes.modal() && hovered {
            self.hint = None;
        }
        if window.last_input_was_keyboard() && themes.grid_focus != focus {
            if hovered {
                self.hint = None;
            }
            themes.grid_focus = focus;
            themes.grid_focus_hint = true;
        } else if themes.grid_focus != focus {
            themes.grid_focus = None;
        } else if hovered {
            themes.grid_focus_hint = false;
        }
        let current = self.appearance_mode();
        let schemes = row()
            .gap(px(12.))
            .flex_none()
            .children(["System", "Light", "Dark"].map(|name| {
                let checked = current == name;
                self.settings_control(format!("scheme-{name}"), cx, move |this, win, cx| {
                    this.apply_setting("scheme", name, win, cx)
                })
                .map(|s| {
                    self.theme_tab_stop(s, format!("scheme-{name}"), self.theme_focus_ring(5.), cx)
                })
                .aria_label(match name {
                    "Light" => "Use light mode",
                    "Dark" => "Use dark mode",
                    _ => "Follow the system appearance",
                })
                .aria_selected(checked)
                .when(checked, |s| s.children(self.theme_marker("accent")))
                .children(self.theme_marker("surface"))
                .flex_1()
                .min_w_0()
                .flex_col()
                .h(px(180.))
                .p(px(8.))
                .gap(px(4.))
                .rounded(px(12.))
                .text_size(px(12.))
                .line_height(px(18.))
                .bg(self.theme_tile_fill(checked, false))
                .border_1()
                .border_color(self.edge().opacity(0.7))
                .when(checked, |s| {
                    s.border_2()
                        .border_color(self.appearance_focus_color())
                        .p(px(7.))
                })
                .when(!checked, |s| {
                    s.text_color(self.dim())
                        .hover(|s| s.bg(self.theme_tile_fill(false, true)))
                })
                .child(scheme_preview(self, name))
                .child(name)
            }));
        let mut grid = col().flex_none().gap(px(8.));
        // Theme cards have a minimum width of 16rem, with 8px between columns.
        let room = self.preferences.row_width + if self.preferences.phone { 26. } else { 36. };
        let columns = (((room + 8.) / 264.).floor() as usize).max(1);
        let library = self.saved_themes();
        let groups = themes::collections::grouped(&library);
        let total = THEMES.len() + groups.len();
        for start in (0..total).step_by(columns) {
            let mut line = row().gap(px(8.));
            for i in start..start + columns.min(total) {
                if i >= total {
                    // Empty cells have the same padding and border footprint as a card.
                    line = line.child(spacer().px(px(13.)));
                } else {
                    line = line.child(
                        self.theme_card(
                            i,
                            i.checked_sub(THEMES.len())
                                .and_then(|j| groups.get(j))
                                .map_or(&[][..], Vec::as_slice),
                            window,
                            cx,
                        ),
                    );
                }
            }
            grid = grid.child(line);
        }
        let phone = self.preferences.phone;
        let action_fill = self.scheme_color("outline-fill", self.outline_fill());
        let action_padding = px(if phone { 6. } else { 5. });
        let theme_actions = row()
            .child(
                self.settings_button("create-theme", cx, Self::new_theme)
                    .bg(action_fill)
                    .border_color(self.edge())
                    .map(|s| self.theme_tab_stop(s, "create-theme", self.inset_focus_ring(1.), cx))
                    .h(px(if phone { 28. } else { 24. }))
                    .px(action_padding)
                    .text_size(px(if phone { 14. } else { 12. }))
                    .child(icon("paintbrush").size(px(14.)).text_color(self.dim()))
                    .child("Create theme"),
            )
            .child(
                self.settings_button("apply-theme", cx, Self::add_theme_dialog)
                    .bg(action_fill)
                    .border_color(self.edge())
                    .ml(px(8.))
                    .map(|s| self.theme_tab_stop(s, "apply-theme", self.inset_focus_ring(1.), cx))
                    .h(px(if phone { 28. } else { 24. }))
                    .px(action_padding)
                    .text_size(px(if phone { 14. } else { 12. }))
                    .child(icon("plus").size(px(14.)).text_color(self.dim()))
                    .child("Add theme"),
            );
        let mut theme_head = self.settings_heading("Themes");
        if self.preferences.row_width < 320. {
            theme_head = theme_head
                .flex_col()
                .items_start()
                .h(px(66.))
                .gap(px(12.))
                .child(theme_actions);
        } else {
            theme_head = theme_head.child(spacer()).child(theme_actions);
        }
        let select_width = if phone {
            self.preferences.row_width
        } else {
            160.
        };
        let width = match self.preference("chat-width", "Comfortable") {
            "Full width" => "Full",
            "Default" => "Comfortable",
            other => other,
        };
        let html_width = self.preference("html-preview-width", "Match chat");
        let effort = self.preference("effort-display", "Word");
        let mut layout = vec![
            self.appearance_slider(UI_SCALE, window, cx),
            self.appearance_slider(CONTRAST, window, cx),
            self.appearance_slider(GLASS, window, cx),
            self.general_switch(
                "shared-panel-width",
                "Shared panel width",
                "Use one right panel width in every thread. When off, each thread keeps its own width.",
                false,
                cx,
            ),
            self.settings_row_with_reset(
                "Chat width",
                "Set how wide messages and the composer can grow on large screens.",
                self.choice("chat-width", width, &["Comfortable", "Wide", "Full"], select_width, cx),
                self.reset_general("chat-width", width != "Comfortable", "chat width", cx),
            ),
            self.settings_row_with_reset(
                "HTML preview width",
                "Let HTML previews in a chat grow wider than its messages, which stay centered.",
                self.choice("html-preview-width", html_width, &["Match chat", "Wide", "Full"], select_width, cx),
                self.reset_general("html-preview-width", html_width != "Match chat", "HTML preview width", cx),
            ),
            self.detail_setting(cx),
            self.rows_setting(cx),
            self.settings_row_with_reset(
                "Effort display",
                "Show reasoning effort in the composer as its name, such as High, or as bars.",
                self.choice("effort-display", effort, &["Word", "Bars"], select_width, cx),
                self.reset_general("effort-display", effort != "Word", "effort display", cx),
            ),
            self.general_switch(
                "math-rendering",
                "Render math",
                r"Typeset LaTeX math, such as $x^2$ or \[x^2\], in messages and Markdown previews. The composer keeps TeX source editable.",
                false,
                cx,
            ),
            self.advanced("advanced-layout", "Advanced", cx),
        ];
        if self.preferences.expanded.contains("advanced-layout") {
            layout.push(self.appearance_slider(PANELS, window, cx));
            layout.push(self.identification_control(cx));
            layout.push(self.general_switch(
                "composer-context",
                "Composer context",
                "Keep branch and worktree controls below the composer after a thread starts.",
                false,
                cx,
            ));
        }
        // Both search results focus the entire library so Tab starts with System.
        let colors = col()
            .flex_none()
            .gap(px(12.))
            .children(self.theme_marker("text"))
            .child(self.settings_heading("Color scheme"))
            .child(schemes)
            .child(theme_head.mt(px(20.)))
            .child(grid);
        vec![
            self.settings_destination(colors, "Colors & themes"),
            self.preference_section(
                "Interface",
                layout,
                &[
                    UI_SCALE.key,
                    CONTRAST.key,
                    GLASS.key,
                    "shared-panel-width",
                    "chat-width",
                    "html-preview-width",
                    "details",
                    "sidebar-rows",
                    "effort-display",
                    "math-rendering",
                    "advanced-layout",
                    PANELS.key,
                    "identification",
                    "composer-context",
                ],
                cx,
            ),
            self.typography(window, cx),
        ]
    }
}

pub(super) fn parse_color(value: &str) -> Option<Rgba> {
    let digits = value.trim().trim_start_matches('#');
    if digits.len() != 6 {
        return None;
    }
    u32::from_str_radix(digits, 16).ok().map(rgb)
}
