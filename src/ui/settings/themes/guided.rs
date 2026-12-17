use super::*;

// Guided theme colors follow createVividThemeColors in themePalette.ts.
// Calculate contrast from the final, gamut-mapped sRGB values.
#[derive(Clone, Copy)]
struct Oklch {
    light: f32,
    chroma: f32,
    hue: f32,
}

fn linear(color: u32) -> [f32; 3] {
    linear_channels(rgb(color))
}

fn linear_channels(c: Rgba) -> [f32; 3] {
    [c.r, c.g, c.b].map(|v| {
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    })
}

fn luminance(color: u32) -> f32 {
    let [r, g, b] = linear(color);
    0.2126 * r + 0.7152 * g + 0.0722 * b
}
fn ratio(a: u32, b: u32) -> f32 {
    let a = luminance(a) + 0.05;
    let b = luminance(b) + 0.05;
    a.max(b) / a.min(b)
}

impl Oklch {
    fn from_rgb(color: u32) -> Self {
        let [r, g, b] = linear(color);
        let l = (0.41222146 * r + 0.53633255 * g + 0.051445995 * b).cbrt();
        let m = (0.2119035 * r + 0.6806995 * g + 0.10739696 * b).cbrt();
        let s = (0.08830246 * r + 0.28171885 * g + 0.6299787 * b).cbrt();
        let a = 1.9779985 * l - 2.4285922 * m + 0.4505937 * s;
        let b = 0.025904037 * l + 0.78277177 * m - 0.80867577 * s;
        Self {
            light: 0.21045426 * l + 0.7936178 * m - 0.004072047 * s,
            chroma: a.hypot(b),
            hue: b.atan2(a),
        }
    }

    fn rgb(self) -> u32 {
        let light = self.light;
        let (sin, cos) = self.hue.sin_cos();
        let channels = |chroma: f32| {
            let a = chroma * cos;
            let b = chroma * sin;
            let l = (light + 0.39633778 * a + 0.21580376 * b).powi(3);
            let m = (light - 0.105561346 * a - 0.06385417 * b).powi(3);
            let s = (light - 0.08948418 * a - 1.2914855 * b).powi(3);
            [
                4.0767417 * l - 3.3077116 * m + 0.23096994 * s,
                -1.268438 * l + 2.6097574 * m - 0.3413194 * s,
                -0.0041960863 * l - 0.7034186 * m + 1.7076147 * s,
            ]
        };
        let in_gamut = |v| {
            channels(v)
                .into_iter()
                .all(|c| (-0.0001..=1.0001).contains(&c))
        };
        let mut c = self.chroma;
        if !in_gamut(c) {
            let mut lo = 0.;
            for _ in 0..18 {
                let mid = (lo + c) / 2.;
                if in_gamut(mid) { lo = mid } else { c = mid }
            }
            c = lo;
        }
        let [r, g, b] = channels(c).map(|v| {
            if v <= 0.0031308 {
                v * 12.92
            } else {
                1.055 * v.powf(1. / 2.4) - 0.055
            }
        });
        bytes(Rgba { r, g, b, a: 1. })
    }

    fn solve(self, bg: u32, min: f32, lighter: bool) -> u32 {
        let color = self.rgb();
        if ratio(color, bg) >= min {
            return color;
        }
        let mut from = self.light;
        let mut to = if lighter { 1. } else { 0. };
        for _ in 0..18 {
            let light = (from + to) / 2.;
            if ratio(Self { light, ..self }.rgb(), bg) >= min {
                to = light;
            } else {
                from = light;
            }
        }
        Self { light: to, ..self }.rgb()
    }
}

fn foreground(bg: u32) -> u32 {
    let (light, dark) = (0xfffaff, 0x241523);
    let (lc, dc) = (ratio(bg, light), ratio(bg, dark));
    if lc.max(dc) >= 4.5 {
        if lc >= dc { light } else { dark }
    } else if ratio(bg, 0xffffff) >= ratio(bg, 0) {
        0xffffff
    } else {
        0
    }
}

fn muted(bg: u32, fg: u32, minimum: f32) -> u32 {
    // The web editor rounds only after the search for the target contrast.
    let mix = |opacity| rgb(fg).blend(rgb(bg).opacity(opacity));
    let base = luminance(bg) + 0.05;
    let (mut lo, mut hi) = (0., 1.);
    for _ in 0..12 {
        let mid = (lo + hi) / 2.;
        let [r, g, b] = linear_channels(mix(mid));
        let candidate = 0.2126 * r + 0.7152 * g + 0.0722 * b + 0.05;
        if candidate.max(base) / candidate.min(base) >= minimum {
            lo = mid
        } else {
            hi = mid
        }
    }
    bytes(mix(lo))
}

pub(super) fn derived(mode: usize, canvas: u32, accent: u32) -> Colors {
    let bg = Oklch::from_rgb(canvas);
    let a = Oklch::from_rgb(accent);
    let dark = luminance(canvas) < 0.179;
    let pick = |night: f32, day: f32| if dark { night } else { day };
    let tint = (a.chroma * 0.22).clamp(0.008, 0.045);
    let hue = if a.chroma < 0.02 { bg.hue } else { a.hue };
    let at = |delta: f32, chroma: f32| {
        Oklch {
            light: (bg.light + pick(delta, -delta)).clamp(0.05, 0.98),
            chroma,
            hue,
        }
        .rgb()
    };
    let surface =
        |night, day, limit: f32, factor: f32| at(pick(night, day), limit.min(factor * a.chroma));
    let ink = Oklch {
        light: pick(0.95, 0.2),
        chroma: (a.chroma * 0.25).min(0.035),
        hue,
    };
    let text = ink.solve(canvas, 7., dark);
    let dim = |bg| muted(bg, text, if luminance(bg) < 0.179 { 5.082 } else { 4.705 });
    let action = Oklch {
        light: (a.light + pick(0.06, -0.02)).clamp(0.35, 0.85),
        chroma: (a.chroma * 0.9).max(0.06),
        hue: hue + 50f32.to_radians(),
    };
    let mut c = builtin(1, mode);
    for (role, value) in [
        ("canvas", canvas),
        ("toolbar", canvas),
        ("chrome", canvas),
        ("terminalBackground", canvas),
        ("accent", accent),
        ("accentForeground", foreground(accent)),
        ("focus", accent),
        ("update", accent),
        ("terminalCursor", accent),
        ("text", text),
        ("textMuted", dim(canvas)),
        ("iconMuted", dim(canvas)),
        ("secondaryLabel", dim(canvas)),
        ("toolbarForeground", text),
        ("toolbarControlForeground", text),
        ("terminalForeground", text),
        ("codeForeground", text),
        ("toolbarBorder", surface(0.14, 0.10, 0.08, 0.4)),
        ("toolbarControl", at(pick(0.09, 0.05), tint * 1.3)),
        ("toolbarControlHover", at(pick(0.14, 0.09), tint * 1.6)),
        ("surface", at(0.015, tint)),
        ("surfaceRaised", at(0.05, tint)),
        ("surfaceOverlay", at(0.075, tint)),
        ("border", surface(0.16, 0.12, 0.07, 0.35)),
        ("input", surface(0.21, 0.16, 0.08, 0.4)),
        ("secondary", surface(0.1, 0.06, 0.09, 0.5)),
        ("muted", surface(0.06, 0.04, 0.06, 0.35)),
        ("accentSurface", surface(0.13, 0.08, 0.11, 0.55)),
        ("messageSurface", surface(0.16, 0.1, 0.13, 0.6)),
        ("updateSurface", surface(0.14, 0.09, 0.12, 0.55)),
        ("messageAction", action.rgb()),
        ("messageActionForeground", foreground(action.rgb())),
        (
            "messageActionHover",
            Oklch {
                light: action.light + pick(0.06, -0.06),
                ..action
            }
            .rgb(),
        ),
        ("codeBackground", at(0.035, tint * 0.8)),
        ("searchMatchBackground", at(0.22, a.chroma.min(0.12))),
        ("searchMatchActiveBackground", at(0.4, a.chroma.min(0.18))),
        ("sidebar", at(0.045, tint * 1.4)),
        ("sidebarControlSurface", at(pick(0.1, 0.07), tint * 1.5)),
        ("sidebarRowHover", surface(0.08, 0.06, 0.08, 0.45)),
        ("sidebarRowActive", surface(0.12, 0.09, 0.1, 0.55)),
        ("sidebarRowSelected", surface(0.14, 0.1, 0.11, 0.6)),
        ("sidebarBorder", surface(0.17, 0.12, 0.08, 0.4)),
        ("terminalSelection", surface(0.18, 0.12, 0.12, 0.55)),
        ("terminalScrollbar", at(pick(0.22, 0.16), tint)),
        ("terminalScrollbarHover", at(pick(0.30, 0.22), tint)),
    ] {
        c.insert(role.into(), value);
    }
    for (fg, bg) in [
        ("secondaryForeground", "secondary"),
        ("accentSurfaceForeground", "accentSurface"),
        ("messageForeground", "messageSurface"),
        ("updateForeground", "updateSurface"),
        ("sidebarForeground", "sidebar"),
    ] {
        c.insert(fg.into(), ink.solve(c[bg], 4.6, dark));
    }
    c.insert("sidebarMutedForeground".into(), dim(c["sidebar"]));
    c.insert("mutedForeground".into(), muted(c["muted"], text, 4.6));
    c.insert("placeholder".into(), muted(c["surfaceRaised"], text, 4.6));
    for role in ["searchMatch", "searchMatchActive"] {
        c.insert(
            format!("{role}Foreground"),
            foreground(c[&format!("{role}Background")]),
        );
    }
    for (name, base, fg) in [
        (
            "error",
            if dark { 0xfb414a } else { 0xfb2c36 },
            if dark { 0xff6467 } else { 0xc10007 },
        ),
        ("warning", 0xfe9a00, if dark { 0xffb900 } else { 0xbb4d00 }),
    ] {
        let surface = bytes(rgb(canvas).blend(rgb(base).opacity(pick(0.16, 0.08))));
        c.insert(name.into(), base);
        c.insert(format!("{name}Surface"), surface);
        c.insert(
            format!("{name}Foreground"),
            Oklch::from_rgb(fg).solve(surface, 4.6, dark),
        );
    }
    c
}
