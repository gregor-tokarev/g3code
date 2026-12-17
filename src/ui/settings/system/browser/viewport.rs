use super::*;

const MODE: &str = "browser-viewport";
const WIDTH: &str = "browser-width";
const HEIGHT: &str = "browser-height";
const APPEARANCE: &str = "browser-appearance";
const ZOOM: &str = "browser-zoom";
const ZOOMS: &[&str] = &[
    "25%", "33%", "50%", "67%", "75%", "80%", "90%", "100%", "110%", "125%", "150%", "175%",
    "200%", "250%", "300%", "400%", "500%",
];
const FILL: &str = "Fill panel";
const RESPONSIVE: &str = "Responsive";
const ROTATE: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
<rect x="7.25" y="7.25" width="9.5" height="9.5" rx="1.4" transform="rotate(-45 12 12)"/>
<path d="M12.5 2a10 10 0 0 1 8.4 5.4 M20.8 3.5v4h-4 M11.5 22a10 10 0 0 1-8.4-5.4 M3.2 20.5v-4h4"/></svg>"#;

// CSS viewport sizes in the same order as the desktop device toolbar.
const PRESETS: &[(&str, u32, u32)] = &[
    ("iPhone SE", 375, 667),
    ("iPhone XR", 414, 896),
    ("iPhone 12 Pro", 390, 844),
    ("iPhone 14 Pro Max", 430, 932),
    ("Pixel 7", 412, 915),
    ("Samsung Galaxy S8+", 360, 740),
    ("Samsung Galaxy S20 Ultra", 412, 915),
    ("iPad Mini", 768, 1024),
    ("iPad Air", 820, 1180),
    ("iPad Pro", 1024, 1366),
    ("Surface Pro 7", 912, 1368),
    ("Surface Duo", 540, 720),
    ("Galaxy Z Fold 5", 344, 882),
    ("Asus Zenbook Fold", 853, 1280),
    ("Samsung Galaxy A51/71", 412, 914),
    ("Nest Hub", 1024, 600),
    ("Nest Hub Max", 1280, 800),
];

fn preset(mode: &str) -> Option<(u32, u32)> {
    PRESETS
        .iter()
        .find(|p| p.0 == mode)
        .map(|&(_, w, h)| (w, h))
}

fn valid_size(w: u32, h: u32) -> bool {
    (240..=3840).contains(&w) && (240..=3840).contains(&h) && w * h <= 3840 * 2160
}

impl Workspace {
    pub(in crate::ui::settings) fn viewport_detail(mode: &str) -> Option<String> {
        preset(mode).map(|(w, h)| format!("{w} × {h}"))
    }

    pub(in crate::ui) fn browser_viewport(&self) -> Option<(u32, u32)> {
        let mode = self.preference(MODE, FILL);
        if mode == FILL {
            return None;
        }
        let defaults = preset(mode).unwrap_or((1280, 800));
        let number = |key: &str| self.preference(key, "").parse::<u32>().ok();
        match (number(WIDTH), number(HEIGHT)) {
            (Some(w), Some(h)) if valid_size(w, h) => Some((w, h)),
            _ => Some(defaults),
        }
    }

    pub(in crate::ui) fn browser_zoom(&self) -> f64 {
        let zoom = self.preference(ZOOM, "100%");
        if !ZOOMS.contains(&zoom) {
            return 1.;
        }
        zoom.trim_end_matches('%').parse::<f64>().unwrap_or(100.) / 100.
    }

    pub(in crate::ui) fn browser_appearance(&self) -> &str {
        match self.preference(APPEARANCE, "System") {
            "Dark" => "Dark",
            "Light" => "Light",
            _ => "System",
        }
    }

    fn store_viewport_size(&mut self, w: u32, h: u32) {
        for (key, value) in [(WIDTH, w), (HEIGHT, h)] {
            self.preferences.inputs.remove(key);
            self.state
                .options
                .preferences
                .insert(key.into(), value.to_string());
        }
    }

    pub(in crate::ui::settings) fn select_viewport(&mut self, mode: &str) {
        if mode == FILL {
            for key in [WIDTH, HEIGHT] {
                self.state.options.preferences.remove(key);
                self.preferences.inputs.remove(key);
            }
        } else {
            let (w, h) = preset(mode)
                .or_else(|| self.browser_viewport())
                .unwrap_or((1280, 800));
            self.store_viewport_size(w, h);
        }
    }

    fn dimension_field(
        &mut self,
        key: &'static str,
        dimension: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let input = if let Some(field) = self.preferences.inputs.get(key) {
            field.clone()
        } else {
            let field =
                cx.new(|cx| InputState::new(window, cx).default_value(dimension.to_string()));
            cx.subscribe_in(
                &field,
                window,
                move |this, input, event: &InputEvent, win, cx| {
                    if !matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. })
                        || this.preferences.inputs.get(key) != Some(input)
                    {
                        return;
                    }
                    let Some((w, h)) = this.browser_viewport() else {
                        return;
                    };
                    let next = input
                        .read(cx)
                        .value()
                        .trim()
                        .parse::<u32>()
                        .unwrap_or_default();
                    let (width, height) = if key == WIDTH { (next, h) } else { (w, next) };
                    if valid_size(width, height) && (w, h) != (width, height) {
                        this.state
                            .options
                            .preferences
                            .insert(MODE.into(), RESPONSIVE.into());
                        this.store_viewport_size(width, height);
                        this.save_settings();
                    } else {
                        input.update(cx, |s, cx| s.set_value(dimension.to_string(), win, cx));
                    }
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        this.focus.focus(win, cx);
                    }
                    cx.notify();
                },
            )
            .detach();
            self.preferences.inputs.insert(key, field.clone());
            field
        };
        self.browser_input(
            &input,
            if key == WIDTH {
                "Default viewport width"
            } else {
                "Default viewport height"
            },
            window,
            cx,
        )
        .w(px(80.))
    }

    pub(super) fn browser_advanced(
        &mut self,
        content_width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Div> {
        let choices = std::iter::once(FILL)
            .chain([RESPONSIVE])
            .chain(PRESETS.iter().map(|p| p.0))
            .collect::<Vec<_>>();
        let viewport = self.browser_viewport();
        let controls = if content_width >= 655. {
            row().justify_end()
        } else {
            col().items_end()
        };
        let mut controls = controls.flex_none().gap(px(8.)).child(self.choice(
            MODE,
            self.preference(MODE, FILL),
            &choices,
            176.,
            cx,
        ));
        if let Some((w, h)) = viewport {
            controls = controls.child(
                row()
                    .gap(px(4.))
                    .child(self.dimension_field(WIDTH, w, window, cx))
                    .child(small().text_color(self.dim()).child("×"))
                    .child(self.dimension_field(HEIGHT, h, window, cx))
                    .child(
                        self.settings_click("rotate-viewport", cx, |this, _, _| {
                            if let Some((w, h)) = this.browser_viewport() {
                                this.store_viewport_size(h, w);
                                this.save_settings();
                            }
                        })
                        .aria_label(if h >= w {
                            "Rotate to landscape"
                        } else {
                            "Rotate to portrait"
                        })
                        .w(px(28.))
                        .child(svg().data(ROTATE).text_color(self.dim()).size(px(16.))),
                    ),
            );
        }
        vec![
            self.settings_row_with_reset("Default browser viewport","Tab size for you and agents. Fill fits the panel; other sizes show the device toolbar.",controls,
                self.reset_general(MODE,viewport.is_some(),"default browser viewport",cx)),
            self.settings_row_with_reset("Default browser zoom","Page zoom applied to new browser tabs.",
                self.choice(ZOOM,self.preference(ZOOM,"100%"),ZOOMS,160.,cx),
                self.reset_general(ZOOM,self.browser_zoom()!=1.,"default browser zoom",cx)),
            self.settings_row_with_reset("Default browser appearance","The color scheme pages are told to prefer. System follows your OS setting.",
                self.choice(APPEARANCE,self.browser_appearance(),&["System","Light","Dark"],160.,cx),
                self.reset_general(APPEARANCE,self.browser_appearance()!="System","default browser appearance",cx)),
        ]
    }
}
