//! The two channel illustrations use upstream SidebarStageBackdrop.tsx shapes.
//! Each pigment table follows index.css, including the light and dark variants
//! of every built-in theme. GPUI's SVG renderer expects sRGB color literals.
use super::*;
use std::sync::{Arc, OnceLock};

const NIGHT_SKY: &str = include_str!("../../../assets/stage/nightly.svg");
const DEV_BLUEPRINT: &str = include_str!("../../../assets/stage/blueprint.svg");

// Product of the CSS opacity mask and the header's fade to the sidebar color.
const FADE: &str = r##"
  <linearGradient id="fade" x1="0" y1="0" x2="0" y2="1">
    <stop offset="0.28" stop-color="white"/>
    <stop offset="0.40" stop-color="white" stop-opacity="0.9"/>
    <stop offset="0.52" stop-color="white" stop-opacity="0.7"/>
    <stop offset="0.55" stop-color="white" stop-opacity="0.63"/>
    <stop offset="0.64" stop-color="white" stop-opacity="0.318"/>
    <stop offset="0.75" stop-color="white" stop-opacity="0.083"/>
    <stop offset="0.85" stop-color="white" stop-opacity="0.008"/>
    <stop offset="0.92" stop-color="white" stop-opacity="0"/>
  </linearGradient>
  <mask id="mask"><rect width="100%" height="96" fill="url(#fade)"/></mask>
  </defs><g mask="url(#mask)">"##;

fn stage_image(nightly: bool, theme: usize, compact: bool) -> Arc<Image> {
    // Keep resizing independent of the SVG cache. Only bake a variant once
    // the user has actually selected that illustration and theme.
    static CACHE: [OnceLock<Arc<Image>>; 48] = [const { OnceLock::new() }; 48];
    let index = theme * 4 + usize::from(nightly) * 2 + usize::from(compact);
    CACHE[index]
        .get_or_init(|| {
            let (template, original, colors): (&str, &[&str], &[&str]) = if nightly {
                (NIGHT_SKY, &NIGHTLY[0], &NIGHTLY[theme])
            } else {
                (DEV_BLUEPRINT, &BLUEPRINT[0], &BLUEPRINT[theme])
            };
            let mut svg = template.to_owned();
            for (source, pigment) in original.iter().zip(colors) {
                if source != pigment {
                    svg = svg.replace(source, pigment);
                }
            }
            if compact {
                let offset = if nightly { 96 } else { 64 };
                svg = svg
                    .replace("100%", "2304")
                    .replace(
                        "width=\"2304\" height=\"96\" fill=\"none\"",
                        "width=\"96\" height=\"96\" fill=\"none\"",
                    )
                    .replace("0 0 2304 96", &format!("{offset} 0 96 96"));
            } else {
                svg = svg.replace("</defs>", FADE).replace("</svg>", "</g></svg>");
            }
            Arc::new(Image::from_bytes(ImageFormat::Svg, svg.into_bytes()))
        })
        .clone()
}

impl Workspace {
    pub(in crate::ui) fn stage_art(&self, compact: bool) -> Option<Div> {
        let nightly = match self.preference("environment-identification", "None") {
            "Dev artwork" => false,
            "Nightly artwork" => true,
            _ => return None,
        };
        let current = self.theme_for_mode(self.state.options.light);
        let theme = THEMES.iter().position(|name| *name == current)?;
        let image = stage_image(
            nightly,
            2 * theme + usize::from(!self.state.options.light),
            compact,
        );
        let slot = div().absolute().top_0().left_0().overflow_hidden();
        Some(if compact {
            slot.size(px(32.))
                .rounded_full()
                .child(img(image).size_full().rounded_full())
        } else {
            slot.w_full()
                .h(px(80.))
                .child(img(image).w(px(1920.)).h(px(80.)))
        })
    }

    pub(super) fn identification_control(&self, cx: &Context<Self>) -> Div {
        let key = "environment-identification";
        let value = self.preference(key, "None");
        let reset = (value != "None").then(|| {
            self.settings_click("reset-identification", cx, move |this, window, cx| {
                this.apply_setting(key, "None", window, cx)
            })
            .aria_label("Reset environment identification to default")
            .size(px(20.))
            .rounded(px(3.))
            .child(icon("undo-2").size(px(12.)).text_color(self.dim()))
        });
        let current = self.theme_for_mode(self.state.options.light);
        let description = if reset.is_some() && !THEMES.contains(&current) {
            "Only built-in themes show artwork."
        } else {
            "Show Dev or Nightly artwork in the sidebar header."
        };
        let select_width = if self.preferences.phone {
            self.preferences.row_width
        } else {
            160.
        };
        self.settings_row_with_reset(
            "Environment identification",
            description,
            self.choice(
                key,
                value,
                &["None", "Nightly artwork", "Dev artwork"],
                select_width,
                cx,
            ),
            reset,
        )
    }
}

const NIGHTLY: [[&str; 10]; 12] = [
    // g3-code
    [
        "#4ea4ff", "#696fea", "#a85bea", "#e4eaff", "#5165d8", "#283075", "#c8d7ff", "#32155b",
        "#151443", "#07152f",
    ],
    [
        "#4ea4ff", "#696fea", "#a85bea", "#e4eaff", "#5165d8", "#283075", "#c8d7ff", "#32155b",
        "#151443", "#07152f",
    ],
    // g3-chat
    [
        "#ffe6f6", "#ac56a2", "#a562c5", "#ffebf9", "#ffe6f6", "#ac56a2", "#ffebf9", "#753f88",
        "#4f2671", "#2a1b4b",
    ],
    [
        "#ffd8ee", "#8d4186", "#834ba7", "#ffe9f6", "#ffd8ee", "#8d4186", "#ffe9f6", "#5c276f",
        "#371a53", "#1b1336",
    ],
    // grove
    [
        "#c4eed5", "#54a878", "#b79b4d", "#d7f6e2", "#c4eed5", "#54a878", "#d7f6e2", "#286548",
        "#174a35", "#0a2c21",
    ],
    [
        "#b5dfc4", "#478d66", "#a9853b", "#d0ead9", "#b5dfc4", "#478d66", "#d0ead9", "#24523a",
        "#113323", "#071d16",
    ],
    // ocean
    [
        "#e5faff", "#4387b1", "#349dba", "#edfcff", "#e5faff", "#4387b1", "#edfcff", "#435999",
        "#243b71", "#0f294b",
    ],
    [
        "#d9f5ff", "#3c76a0", "#268baa", "#e5f8ff", "#d9f5ff", "#3c76a0", "#e5f8ff", "#364281",
        "#1c2f5d", "#0b1e39",
    ],
    // ember
    [
        "#ffd6ba", "#cb7148", "#ad4b45", "#ffe0c9", "#ffd6ba", "#cb7148", "#ffe0c9", "#8a442c",
        "#5c271c", "#32100d",
    ],
    [
        "#efc4a9", "#a85e3f", "#8f413e", "#f2d2bc", "#efc4a9", "#a85e3f", "#f2d2bc", "#6a3425",
        "#3e1b15", "#1d0d0b",
    ],
    // iris
    [
        "#f2eaff", "#7968b7", "#b064b8", "#f8f1ff", "#f2eaff", "#7968b7", "#f8f1ff", "#60468e",
        "#362e73", "#18204e",
    ],
    [
        "#e8ddff", "#6556a3", "#9f53a9", "#f1ebff", "#e8ddff", "#6556a3", "#f1ebff", "#4e3281",
        "#292260", "#11193d",
    ],
];

const BLUEPRINT: [[&str; 11]; 12] = [
    // g3-code
    [
        "#67c2ff", "#347ff8", "#1538d0", "#d4f6ff", "#65c8ff", "#7c8bff", "#ddf7ff", "#d2ffff",
        "#48dcf5", "#d9d8ff", "#eaf6ff",
    ],
    [
        "#3a7ad1", "#2050ae", "#101f6e", "#d4f6ff", "#65c8ff", "#7c8bff", "#ddf7ff", "#d2ffff",
        "#48dcf5", "#d9d8ff", "#eaf6ff",
    ],
    // g3-chat
    [
        "#f28ac1", "#cb3e86", "#73194f", "#ffe6f6", "#ff82bc", "#c67bf1", "#ffe7f8", "#ffe6f6",
        "#ff82bc", "#ffe6f6", "#ffe7f8",
    ],
    [
        "#a8467e", "#742253", "#390e2d", "#ffd8ee", "#de639e", "#9c64cf", "#ffe4f4", "#ffd8ee",
        "#de639e", "#ffd8ee", "#ffe4f4",
    ],
    // grove
    [
        "#6cc492", "#2d8a5e", "#174a33", "#e4fff0", "#79d8a5", "#d5b563", "#eafff2", "#e4fff0",
        "#79d8a5", "#e4fff0", "#eafff2",
    ],
    [
        "#438e65", "#286447", "#123525", "#d2fbe2", "#62bf88", "#c99b45", "#e0fae9", "#d2fbe2",
        "#62bf88", "#d2fbe2", "#e0fae9",
    ],
    // ocean
    [
        "#77c9e3", "#3384bd", "#174d7a", "#e5faff", "#70c9df", "#5cc7be", "#e9fbff", "#e5faff",
        "#70c9df", "#e5faff", "#e9fbff",
    ],
    [
        "#4288ac", "#285d84", "#132e49", "#d9f5ff", "#61b5d4", "#51b8b3", "#dff7ff", "#d9f5ff",
        "#61b5d4", "#d9f5ff", "#dff7ff",
    ],
    // ember
    [
        "#f4a26e", "#d66036", "#7c291e", "#fff0df", "#ffad77", "#ef6f69", "#fff3e7", "#fff0df",
        "#ffad77", "#fff0df", "#fff3e7",
    ],
    [
        "#ba6540", "#803a29", "#3c1916", "#ffe1cd", "#e68156", "#d85b58", "#ffe8d7", "#ffe1cd",
        "#e68156", "#ffe1cd", "#ffe8d7",
    ],
    // iris
    [
        "#b49ae8", "#7a5ac4", "#422d80", "#f2eaff", "#b79af1", "#ec79c7", "#f6eeff", "#f2eaff",
        "#b79af1", "#f2eaff", "#f6eeff",
    ],
    [
        "#8063c4", "#513990", "#261c53", "#e8ddff", "#9e83dc", "#d96ab7", "#eee7ff", "#e8ddff",
        "#9e83dc", "#e8ddff", "#eee7ff",
    ],
];
