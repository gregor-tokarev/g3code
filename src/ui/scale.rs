use super::*;
use std::cell::Cell;

pub(super) const KEY: &str = "ui-scale";
pub(super) const MIN_PERCENT: u16 = 50;
pub(super) const MAX_PERCENT: u16 = 200;
pub(super) const DEFAULT_PERCENT: u16 = 100;
pub(super) const STEP_PERCENT: u16 = 5;

// Standard desktop zoom stops (all multiples of STEP_PERCENT so keyboard
// zooming and the Settings -> Appearance slider stay aligned).
const STOPS: &[u16] = &[50, 65, 75, 80, 90, 100, 110, 125, 150, 175, 200];

thread_local! {
    static SCALE: Cell<f32> = const { Cell::new(1.0) };
}

#[inline]
pub(super) fn current() -> f32 {
    SCALE.with(Cell::get)
}

#[inline]
pub(super) fn set(percent: u16) {
    let clamped = clamp_percent(percent);
    SCALE.with(|cell| cell.set(f32::from(clamped) / 100.0));
}

#[inline]
pub(super) fn clamp_percent(percent: u16) -> u16 {
    let rounded = ((percent.saturating_add(STEP_PERCENT / 2)) / STEP_PERCENT) * STEP_PERCENT;
    rounded.clamp(MIN_PERCENT, MAX_PERCENT)
}

pub(super) fn parse_percent(raw: &str) -> u16 {
    raw.trim()
        .trim_end_matches('%')
        .parse::<u16>()
        .ok()
        .filter(|v| (MIN_PERCENT..=MAX_PERCENT).contains(v) && v.is_multiple_of(STEP_PERCENT))
        .unwrap_or(DEFAULT_PERCENT)
}

pub(super) fn step_percent(current: u16, delta: i8) -> u16 {
    if delta == 0 {
        return DEFAULT_PERCENT;
    }
    if delta > 0 {
        STOPS
            .iter()
            .copied()
            .find(|&stop| stop > current)
            .unwrap_or(MAX_PERCENT)
    } else {
        STOPS
            .iter()
            .rev()
            .copied()
            .find(|&stop| stop < current)
            .unwrap_or(MIN_PERCENT)
    }
}

/// Convert raw OS display points without UI scaling.
#[inline]
pub(super) fn raw_px(value: f32) -> Pixels {
    gpui_kit::px(value)
}

/// Convert design-space pixels to scaled window pixels.
#[inline]
pub(super) fn px(value: f32) -> Pixels {
    gpui_kit::px(value * current())
}

/// Convert GPUI window pixels back to design-space `f32`.
#[inline]
pub(super) fn unscale_px(value: Pixels) -> f32 {
    f32::from(value) / current()
}

/// Horizontal clearance for OS-drawn macOS traffic lights: scales up above 100%
/// without shrinking below physical traffic-light width when zoomed out.
#[inline]
pub(super) fn macos_inset(design: f32) -> Pixels {
    px(design).max(raw_px(design))
}

/// Titlebar height that scales with the UI while remaining tall enough to clear
/// OS-drawn macOS window traffic lights when zoomed below 100%.
#[inline]
pub(super) fn titlebar_height() -> Pixels {
    if cfg!(target_os = "macos") {
        px(52.).max(raw_px(44.))
    } else {
        px(52.)
    }
}

impl Workspace {
    pub(super) fn ui_scale_percent(&self) -> u16 {
        self.state
            .options
            .preferences
            .get(KEY)
            .map_or(DEFAULT_PERCENT, |v| parse_percent(v))
    }

    pub(super) fn sync_ui_scale(&self, window: &mut Window, cx: &mut App) {
        let percent = self.ui_scale_percent();
        set(percent);
        let rem = px(16.);
        if Theme::global(cx).font_size != rem {
            Theme::global_mut(cx).font_size = rem;
        }
        if window.rem_size() != rem {
            window.set_rem_size(rem);
        }
    }

    pub(super) fn ui_scale_shortcut(&self, k: &Keystroke, window: &Window, cx: &App) -> Option<i8> {
        let chord = shortcuts::chord(k);
        match self.bound_command(&chord, window, cx) {
            Some("view.zoomIn" | "view.zoomInPlus") => return Some(1),
            Some("view.zoomOut") => return Some(-1),
            Some("view.resetZoom") => return Some(0),
            Some(_) => return None,
            None => {}
        }
        let mods = &k.modifiers;
        let primary = if cfg!(target_os = "macos") {
            mods.platform && !mods.control
        } else {
            mods.control && !mods.platform
        };
        if primary
            && mods.shift
            && !mods.alt
            && matches!(k.key.as_str(), "=" | "+")
            && !self.preview_has_focus(window, cx)
            && self.binding("view.zoomIn") == "Mod+="
        {
            return Some(1);
        }
        None
    }

    pub(super) fn adjust_ui_scale(
        &mut self,
        delta: i8,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current_percent = self.ui_scale_percent();
        let next = step_percent(current_percent, delta);
        if next == DEFAULT_PERCENT {
            self.state.options.preferences.remove(KEY);
        } else {
            self.state
                .options
                .preferences
                .insert(KEY.into(), next.to_string());
        }
        self.save_device_theme();
        set(next);
        let rem = px(16.);
        Theme::global_mut(cx).font_size = rem;
        window.set_rem_size(rem);
        self.scale_hint = Some(cx.spawn(async move |weak, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(1400))
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.scale_hint = None;
                cx.notify();
            });
        }));
        cx.refresh_windows();
        cx.notify();
    }

    pub(super) fn ui_scale_badge(&self) -> Option<Div> {
        self.scale_hint.as_ref()?;
        Some(
            row()
                .absolute()
                .top(app_menu::height() + titlebar_height() + px(6.))
                .right(px(16.))
                .px(px(10.))
                .py(px(5.))
                .rounded(px(8.))
                .bg(self.surface())
                .border_1()
                .border_color(self.edge())
                .shadow_md()
                .text_size(px(12.))
                .line_height(px(16.))
                .font_weight(weight())
                .text_color(self.fg())
                .child(format!("{}%", self.ui_scale_percent())),
        )
    }
}
