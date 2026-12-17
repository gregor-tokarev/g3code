use super::*;
use std::{cell::RefCell, ops::Bound};

// sRGB equivalents of the built-in colors from upstream packages/shared/src/themePalettes.ts.
// The default theme comes from the platform shell; custom colors use these same roles.
pub(in crate::ui) const THEMES: &[&str] =
    &["G3 Code", "G3 Chat", "Grove", "Ocean", "Ember", "Iris"];

#[inline]
fn mode_key(light: bool) -> &'static str {
    if light { "theme-light" } else { "theme-dark" }
}

#[derive(Clone, Copy)]
struct OklabEntry {
    valid: bool,
    key: [u32; 7],
    rgb: [f32; 3],
}

const EMPTY_OKLAB: OklabEntry = OklabEntry {
    valid: false,
    key: [0; 7],
    rgb: [0.; 3],
};

// CSS color-mix(in oklab, ...). Oklab's final transform is linear, so
// interpolating the cube roots of LMS directly cancels that matrix pair.
pub(super) fn mix_oklab(color: Rgba, target: Rgba, ratio: f32) -> Rgba {
    if ratio == 1. {
        return target;
    }
    if ratio == 0. {
        return color;
    }
    let key = [
        color.r.to_bits(),
        color.g.to_bits(),
        color.b.to_bits(),
        target.r.to_bits(),
        target.g.to_bits(),
        target.b.to_bits(),
        ratio.to_bits(),
    ];
    let mut hash = 0u64;
    for &word in &key {
        hash = (hash ^ u64::from(word)).wrapping_mul(0x517cc1b727220a95);
    }
    let slot = ((hash ^ (hash >> 32)) as usize) & 127;

    thread_local! {
        static CACHE: RefCell<Box<[OklabEntry; 128]>> =
            RefCell::new(Box::new([EMPTY_OKLAB; 128]));
    }
    if let Some([r, g, b]) = CACHE.with(|cache| {
        let entry = cache.borrow()[slot];
        (entry.valid && entry.key == key).then_some(entry.rgb)
    }) {
        return Rgba {
            r,
            g,
            b,
            a: color.a,
        };
    }

    let linear = |v: f32| {
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    let lms = |c: Rgba| {
        let [r, g, b] = [c.r, c.g, c.b].map(linear);
        [
            0.41222146 * r + 0.53633255 * g + 0.051445995 * b,
            0.2119035 * r + 0.6806995 * g + 0.10739696 * b,
            0.08830246 * r + 0.28171885 * g + 0.6299787 * b,
        ]
        .map(f32::cbrt)
    };
    let from = lms(color);
    let to = lms(target);
    let [l, m, s] = [0, 1, 2].map(|i| (from[i] + (to[i] - from[i]) * ratio).powi(3));
    let out = lms_to_rgb(l, m, s, color.a);
    CACHE.with(|cache| {
        cache.borrow_mut()[slot] = OklabEntry {
            valid: true,
            key,
            rgb: [out.r, out.g, out.b],
        };
    });
    out
}

pub(super) fn oklch(lightness: f32, chroma: f32, hue: f32) -> Rgba {
    let (sin, cos) = hue.to_radians().sin_cos();
    let (a, b) = (chroma * cos, chroma * sin);
    lms_to_rgb(
        (lightness + 0.39633778 * a + 0.21580376 * b).powi(3),
        (lightness - 0.105561346 * a - 0.06385417 * b).powi(3),
        (lightness - 0.08948418 * a - 1.2914855 * b).powi(3),
        1.,
    )
}

fn lms_to_rgb(l: f32, m: f32, s: f32, alpha: f32) -> Rgba {
    let srgb = |v: f32| {
        let v = v.clamp(0., 1.);
        if v <= 0.0031308 {
            12.92 * v
        } else {
            1.055 * v.powf(1. / 2.4) - 0.055
        }
    };
    Rgba {
        r: srgb(4.0767417 * l - 3.3077116 * m + 0.23096994 * s),
        g: srgb(-1.268438 * l + 2.6097574 * m - 0.3413194 * s),
        b: srgb(-0.0041960863 * l - 0.7034186 * m + 1.7076147 * s),
        a: alpha,
    }
}

impl Workspace {
    #[inline]
    fn contrast_value(&self) -> u16 {
        let prefs = &self.state.options.preferences;
        if prefs.is_empty() {
            return 100;
        }
        match prefs.get("appearance-contrast") {
            None => 100,
            Some(value) => value
                .parse::<u16>()
                .ok()
                .filter(|v| (50..=200).contains(v) && v % 5 == 0)
                .unwrap_or(100),
        }
    }

    #[inline]
    fn glass_value(&self) -> u16 {
        let prefs = &self.state.options.preferences;
        if prefs.is_empty() {
            return 80;
        }
        match prefs.get("glass-opacity") {
            None => 80,
            Some(value) => value
                .parse::<u16>()
                .ok()
                .filter(|v| (40..=100).contains(v) && v % 5 == 0)
                .unwrap_or(80),
        }
    }

    pub(in crate::ui) fn glass(&self, color: Rgba) -> Rgba {
        let opacity = f32::from(self.glass_value()) / 100.;
        // GPUI doesn't blur what is behind the surface. Leave a backing tint
        // underneath glass so the text beneath a dialog doesn't compete with it.
        color.opacity(0.8 + 0.2 * opacity)
    }

    pub(in crate::ui) fn dropdown_glass(&self, color: Rgba) -> Rgba {
        // T3 adds a second 18% coat to dropdowns.
        color.alpha(0.18 + 0.82 * self.glass(color).a)
    }

    pub(in crate::ui) fn picker_tint(&self, color: Rgba) -> Rgba {
        let strength = f32::from(self.glass_value()) / 100.;
        color.alpha(0.18 + 0.82 * strength)
    }

    pub(in crate::ui) fn composer_glass(&self) -> Rgba {
        // The composer has its own row with no overlapping text. On the dark
        // canvas the default 80% of #121212 reproduces its #0e0e0e fill.
        let tint = if self.state.options.light {
            self.surface()
        } else {
            self.scheme_color("surface", rgb(0x121212))
        };
        tint.opacity(f32::from(self.glass_value()) / 100.)
    }

    pub(super) fn theme_for_mode(&self, light: bool) -> &str {
        let prefs = &self.state.options.preferences;
        if prefs.is_empty() {
            return "G3 Code";
        }
        // A profile with one saved theme uses it for both appearances.
        // Both mode_key(light) and "theme-name" are ordered with mode_key < "theme-name",
        // so a single lower-bound search resolves both in one B-tree lookup.
        let key = mode_key(light);
        for (k, v) in prefs.range::<str, _>((Bound::Included(key), Bound::Unbounded)) {
            let k = k.as_str();
            if k == key || k == "theme-name" {
                return match v.as_str() {
                    "T3 Code" => "G3 Code",
                    "T3 Chat" => "G3 Chat",
                    name => name,
                };
            }
            if k > "theme-name" {
                break;
            }
        }
        "G3 Code"
    }

    pub(super) fn apply_theme_mode(&mut self, name: &str, light: bool) {
        if name == self.theme_for_mode(!light) {
            self.apply_theme(name);
            return;
        }
        self.state
            .options
            .preferences
            .insert(mode_key(light).into(), name.into());
        self.save_device_theme();
    }

    pub(in crate::ui) fn apply_theme(&mut self, name: &str) {
        let prefs = &mut self.state.options.preferences;
        prefs.remove("theme-light");
        prefs.remove("theme-dark");
        prefs.insert("theme-name".into(), name.into());
        self.save_device_theme();
    }

    pub(in crate::ui) fn scheme_color(&self, role: &str, fallback: Rgba) -> Rgba {
        let color = self.base_color(role, fallback);
        match role {
            "fg" | "dim" => self.text_contrast(color),
            "edge" | "over" => self.edge_contrast(color),
            _ => color,
        }
    }

    pub(in crate::ui) fn text_contrast(&self, color: Rgba) -> Rgba {
        let contrast = self.contrast_value();
        if contrast == 100 {
            return color;
        }
        let target = if contrast < 100 {
            self.bg()
        } else if self.state.options.light {
            rgb(0)
        } else {
            rgb(0xffffff)
        };
        mix_oklab(color, target, f32::from(contrast.abs_diff(100)) / 100.)
    }

    pub(super) fn edge_contrast(&self, color: Rgba) -> Rgba {
        match self.contrast_value() {
            100 => color,
            v if v < 100 => color.opacity(f32::from(v) / 100.),
            v => color.blend(self.base_fg().opacity(f32::from(v - 100) / 400.)),
        }
    }

    pub(in crate::ui) fn base_color(&self, role: &str, fallback: Rgba) -> Rgba {
        self.preview_color(role)
            .unwrap_or_else(|| self.mode_color(self.state.options.light, role, fallback))
    }

    pub(super) fn mode_color(&self, light: bool, role: &str, fallback: Rgba) -> Rgba {
        let name = self.theme_for_mode(light);
        if name == "G3 Code" {
            return fallback;
        }
        if name.starts_with("user:") {
            return self.theme_color(light, role).unwrap_or(fallback);
        }
        if name == "Custom" {
            let static_key = match role {
                "bg" => Some("custom.bg"),
                "fg" => Some("custom.fg"),
                "dim" => Some("custom.dim"),
                "edge" => Some("custom.edge"),
                "surface" => Some("custom.surface"),
                "over" => Some("custom.over"),
                "accent" => Some("custom.accent"),
                "sidebar" => Some("custom.sidebar"),
                "sidebar-selected" => Some("custom.sidebar-selected"),
                "outline-fill" => Some("custom.outline-fill"),
                "muted" => Some("custom.muted"),
                _ => None,
            };
            let value = match static_key {
                Some(key) => self
                    .state
                    .options
                    .preferences
                    .get(key)
                    .map_or("", String::as_str),
                None => self.preference(&format!("custom.{role}"), ""),
            };
            return appearance::parse_color(value).unwrap_or(fallback);
        }
        let idx = match role {
            "bg" => 0,
            "fg" => 1,
            "dim" => 2,
            "edge" => 3,
            "surface" => 4,
            "over" => 5,
            "accent" => 6,
            "sidebar" => 7,
            "sidebar-selected" => 8,
            "outline-fill" => 9,
            "muted" => 10,
            _ => return fallback,
        };
        let colors = match (name, light) {
            ("G3 Chat", true) => [
                0xfdf7fd, 0x501854, 0xac1668, 0xeee1ed, 0xfaf3fb, 0xf3e6f5, 0xdb2777, 0xf2e1f4,
                0xf8f8f7, 0xffffff, 0xeaa7cb,
            ],
            ("G3 Chat", false) => [
                0x1f1a24, 0xf9f8fb, 0xe7d0dd, 0x27242c, 0x29232d, 0x463753, 0xa3004c, 0x171018,
                0x261922, 0x241b25, 0x423a45,
            ],
            ("Grove", true) => [
                0xf3f7f4, 0x241523, 0x746c73, 0xcbd5d1, 0xf3f7f4, 0xd5e6dd, 0x1b7d50, 0xe2ede7,
                0xb2d2c3, 0xe7e9e8, 0xe6f0eb,
            ],
            ("Grove", false) => [
                0x1b2821, 0xfffaff, 0x919595, 0x415f4f, 0x1b2821, 0x325c46, 0x69d69a, 0x21362b,
                0x325c46, 0x2b4035, 0x253e31,
            ],
            ("Ocean", true) => [
                0xf5f7f8, 0x241523, 0x746c75, 0xcdd4dc, 0xf5f7f8, 0xd8e4ee, 0x2672af, 0xe4ecf2,
                0xb7cfe2, 0xe8e9eb, 0xe8eff4,
            ],
            ("Ocean", false) => [
                0x17212b, 0xfffaff, 0x8d8f97, 0x405567, 0x17212b, 0x324e66, 0x70b9ee, 0x1e2d3b,
                0x324f66, 0x283745, 0x233544,
            ],
            ("Ember", true) => [
                0xf9f7f5, 0x241523, 0x766c74, 0xddd2ce, 0xf9f7f5, 0xeee0d9, 0xae552a, 0xf3eae5,
                0xe2c6b8, 0xece9e9, 0xf4ede9,
            ],
            ("Ember", false) => [
                0x291e1a, 0xfffaff, 0x968e8f, 0x664c3f, 0x291e1a, 0x644330, 0xf09a64, 0x39281f,
                0x654330, 0x42322a, 0x432e23,
            ],
            ("Iris", true) => [
                0xf8f7f9, 0x241523, 0x766c76, 0xd6d1de, 0xf8f7f9, 0xe5e0f0, 0x7253b9, 0xedeaf4,
                0xcfc6e6, 0xebe9ed, 0xf0edf6,
            ],
            ("Iris", false) => [
                0x1d1929, 0xfffaff, 0x8e8a95, 0x4d4366, 0x1d1929, 0x433765, 0x9d7df2, 0x272139,
                0x433766, 0x312a43, 0x2d2643,
            ],
            _ => return fallback,
        };
        rgb(colors[idx])
    }
}
