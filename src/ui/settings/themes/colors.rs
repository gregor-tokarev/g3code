use super::*;

// The editor groups related design tokens under one human-readable control.
pub(super) const GROUPS: &[(&str, &[(&str, &str)])] = &[
    (
        "Foundation",
        &[
            ("canvas", "Background"),
            ("surface", "Surface"),
            ("surfaceRaised", "Raised surface"),
            ("surfaceOverlay", "Overlay"),
            ("text", "Text"),
            ("mutedForeground", "Muted text"),
            ("border", "Border"),
            ("input", "Input"),
        ],
    ),
    (
        "Brand & content",
        &[
            ("secondary", "Subtle surface"),
            ("accentSurface", "Highlight surface"),
            ("accent", "Accent"),
            ("messageAction", "Action"),
            ("messageSurface", "Message surface"),
            ("codeBackground", "Code surface"),
        ],
    ),
    (
        "Search",
        &[
            ("searchMatchBackground", "Search matches"),
            ("searchMatchActiveBackground", "Current match"),
        ],
    ),
    (
        "Context",
        &[
            ("sidebar", "Sidebar background"),
            ("sidebarControlSurface", "Sidebar controls"),
            ("sidebarRowSelected", "Sidebar selection"),
            ("terminalBackground", "Terminal background"),
        ],
    ),
    ("Status", &[("error", "Error"), ("warning", "Warning")]),
];
pub(super) fn fields() -> impl Iterator<Item = (&'static str, &'static str)> {
    GROUPS.iter().flat_map(|(_, roles)| roles.iter().copied())
}
pub(super) fn builtin(index: usize, mode: usize) -> Colors {
    swatches::COLORS
        .iter()
        .map(|(r, v)| (r.to_string(), v[2 * index + mode]))
        .collect()
}
pub(super) fn bytes(c: Rgba) -> u32 {
    let byte = |v: f32| (v.clamp(0., 1.) * 255.).round() as u32;
    (byte(c.r) << 16) | (byte(c.g) << 8) | byte(c.b)
}

pub(super) fn parse_css(s: &str) -> Option<u32> {
    let text = s.trim().to_ascii_lowercase();
    let hex = text.strip_prefix('#').unwrap_or(&text);
    if hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return match hex.len() {
            3 | 4 => u32::from_str_radix(
                &hex[..3].chars().flat_map(|c| [c, c]).collect::<String>(),
                16,
            )
            .ok(),
            6 | 8 => u32::from_str_radix(&hex[..6], 16).ok(),
            _ => None,
        };
    }
    match text.as_str() {
        "white" => return Some(0xffffff),
        "black" => return Some(0),
        "red" => return Some(0xff0000),
        "green" => return Some(0x008000),
        "blue" => return Some(0x0000ff),
        "gray" | "grey" => return Some(0x808080),
        "orange" => return Some(0xffa500),
        "purple" => return Some(0x800080),
        "rebeccapurple" => return Some(0x663399),
        _ => {}
    }
    let (model, params) = text.strip_suffix(')')?.split_once('(')?;
    let values = params
        .split([' ', ',', '/'])
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>();
    if !(3..=4).contains(&values.len()) {
        return None;
    }
    let value = |i: usize, scale: f32| {
        let s = values[i].trim_end_matches("deg");
        let n = s.trim_end_matches('%').parse::<f32>().ok()?;
        n.is_finite().then_some(if s.ends_with('%') {
            n * scale / 100.
        } else {
            n
        })
    };
    if values.len() == 4 {
        value(3, 1.)?;
    }
    match model {
        "rgb" | "rgba" => Some(bytes(Rgba {
            r: value(0, 255.)? / 255.,
            g: value(1, 255.)? / 255.,
            b: value(2, 255.)? / 255.,
            a: 1.,
        })),
        "hsl" | "hsla" => Some(bytes(
            hsla(
                (value(0, 360.)? / 360.).rem_euclid(1.),
                value(1, 1.)?,
                value(2, 1.)?,
                1.,
            )
            .into(),
        )),
        "oklch" | "oklab" => {
            let l = value(0, 1.)?;
            let a = value(1, 0.4)?;
            let b = value(2, if model == "oklch" { 360. } else { 0.4 })?;
            let (a, b) = if model == "oklch" {
                (a * b.to_radians().cos(), a * b.to_radians().sin())
            } else {
                (a, b)
            };
            let x = (l + 0.39633778 * a + 0.21580376 * b).powi(3);
            let y = (l - 0.105561346 * a - 0.06385417 * b).powi(3);
            let z = (l - 0.08948418 * a - 1.2914855 * b).powi(3);
            let srgb = |d: f32| {
                if d <= 0.0031308 {
                    12.92 * d
                } else {
                    1.055 * d.powf(1. / 2.4) - 0.055
                }
            };
            Some(bytes(Rgba {
                r: srgb(4.0767417 * x - 3.3077116 * y + 0.23096994 * z),
                g: srgb(-1.268438 * x + 2.6097574 * y - 0.3413194 * z),
                b: srgb(-0.0041960863 * x - 0.7034186 * y + 1.7076147 * z),
                a: 1.,
            }))
        }
        _ => None,
    }
}
pub(super) fn slug(name: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    let lower = name.trim().nfc().collect::<String>().to_lowercase();
    let id = lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    if !id.is_empty() {
        return id.chars().take(48).collect();
    }
    let hash = lower.encode_utf16().fold(2_166_136_261u32, |h, c| {
        (h ^ u32::from(c)).wrapping_mul(16_777_619)
    });
    format!("theme-{hash:x}")
}
pub(super) fn validate_name(name: &str, id: &str) -> Result<(), String> {
    if name.trim().is_empty() || name.trim().encode_utf16().count() > 48 {
        return Err("Theme files need a name (48 characters or fewer).".into());
    }
    if id.is_empty()
        || id.len() > 48
        || id.starts_with('-')
        || !id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        return Err("Theme ids may only contain lowercase letters, numbers, and hyphens.".into());
    }
    if matches!(
        id,
        "system"
            | "dark"
            | "light"
            | "g3-chat"
            | "g3-grove"
            | "g3-ocean"
            | "g3-ember"
            | "g3-iris"
            | "g3-chat-dark"
            | "t3-chat"
            | "grove"
            | "ocean"
            | "ember"
            | "iris"
            | "t3-grove"
            | "t3-ocean"
            | "t3-ember"
            | "t3-iris"
            | "t3-chat-dark"
    ) {
        return Err(format!("The theme id \"{id}\" is reserved."));
    }
    Ok(())
}
