use super::*;
use kit::component::{
    input::{InlineToken, InputContent},
    tooltip::Tooltip,
};
mod notice;
mod patch;
mod picker;
mod terminal;

#[derive(Default)]
pub(super) struct FontState {
    triggers: std::cell::OnceCell<[FocusHandle; 8]>,
    menu: Option<picker::FontMenu>,
    notice: Option<notice::Notice>,
    patch_scroll: ScrollHandle,
    patch_focus: std::cell::OnceCell<FocusHandle>,
    terminal: terminal::Preview,
    interface_top: std::rc::Rc<std::cell::Cell<Option<Pixels>>>,
    keep_interface_top: bool,
}

pub(super) const SANS: &str = if cfg!(target_os = "macos") {
    ".SystemUIFont"
} else {
    "Inter Variable"
};
pub(super) const MONO: &str = if cfg!(target_os = "macos") {
    "Menlo"
} else {
    "Liberation Mono"
};
const PROMPT: &str = "Use $frontend-design to fix the flaky test in surface.test.ts and align the header with SettingsPanels.tsx before shipping.";
const SOURCE: &str = "https://github.com/pingdotgg/t3code/blob/4dc9050a32cbc5c67b8919e01593ed6aeee0be7b/apps/web/src/";

// Existing consumers read preferences as strings. Unified mode follows the interface's 0.875rem type.
pub(super) fn scaled_prompt(base: &str) -> &'static str {
    let index = base.parse::<usize>().unwrap_or(16).clamp(12, 20) - 12;
    [
        "10.5", "11.375", "12.25", "13.125", "14", "14.875", "15.75", "16.625", "17.5",
    ][index]
}

fn is_monospace(name: &str, cx: &App) -> bool {
    let system = cx.text_system();
    let id = system.resolve_font(&font(name.to_owned()));
    let width = |c| system.advance(id, px(16.), c).ok().map(|size| size.width);
    width('i').is_some() && width('i') == width('W') && width('M') == width('0')
}

pub(super) fn installed_faces(options: &mut Vec<String>, mono: bool, cx: &App) {
    for name in cx.text_system().all_font_names() {
        if name.starts_with('.') || options.contains(&name) || (mono && !is_monospace(&name, cx)) {
            continue;
        }
        options.push(name);
    }
}

#[derive(Copy, Clone, PartialEq)]
enum Face {
    Interface,
    Prompt,
    Code,
    Terminal,
}

impl Face {
    fn fields(self) -> (&'static str, &'static str, &'static str, &'static str) {
        match self {
            Self::Interface => ("interface-font", "interface-size", SANS, "16"),
            Self::Prompt => ("prompt-font", "prompt-size", SANS, "14"),
            Self::Code => ("code-font", "code-size", MONO, "13"),
            Self::Terminal => ("terminal-font", "terminal-size", MONO, "12"),
        }
    }
    fn sizes(self) -> &'static [&'static str] {
        match self {
            Self::Interface | Self::Prompt => {
                &["12", "13", "14", "15", "16", "17", "18", "19", "20"]
            }
            Self::Code => &["10", "11", "12", "13", "14", "15", "16", "17", "18"],
            Self::Terminal => &[
                "8", "9", "10", "11", "12", "13", "14", "15", "16", "17", "18", "19", "20",
            ],
        }
    }
}

impl Workspace {
    fn sample_frame(&self, face: Face) -> Div {
        let (family, size, default_family, default_size) = face.fields();
        let number = self
            .preference(size, default_size)
            .parse::<f32>()
            .ok()
            .filter(|n| n.is_finite())
            .unwrap_or(14.)
            .clamp(8., 22.);
        let size = if face == Face::Interface {
            number * 0.875
        } else {
            number
        };
        col()
            .bg(self.bg())
            .border_1()
            .border_color(self.settings_line())
            .rounded(px(8.))
            .overflow_hidden()
            .min_w_0()
            .font_family(self.preference(family, default_family).to_owned())
            .text_size(px(size))
            .line_height(px((size
                * if matches!(face, Face::Interface | Face::Prompt) {
                    1.625
                } else {
                    1.4
                })
            .round()))
    }

    fn prompt_sample(&mut self, face: Face, window: &mut Window, cx: &mut Context<Self>) -> Div {
        const FILES: [&str; 2] = [
            "terminal/ghostty/surface.test.ts",
            "components/settings/SettingsPanels.tsx",
        ];
        const REFERENCES: [&str; 3] = ["$frontend-design", "surface.test.ts", "SettingsPanels.tsx"];
        let input = self
            .preferences
            .font_preview
            .get_or_insert_with(|| {
                let field = cx.new(|cx| {
                    let mut value = InputContent::new(PROMPT);
                    for word in REFERENCES {
                        let start = PROMPT.find(word).expect("preview contains reference");
                        let token =
                            InlineToken::new(word, word).with_label(word.trim_start_matches('$'));
                        value = value
                            .with_token(start..start + word.len(), token)
                            .expect("non-overlapping preview references");
                    }
                    let mut field = TextareaState::new(window, cx)
                        .placeholder("Ask anything. @ files, $ skills, / commands")
                        .auto_grow(2, 7);
                    field.set_value(value, window, cx);
                    field.set_selected_range(PROMPT.len()..PROMPT.len(), cx);
                    field
                });
                cx.subscribe(&field, |_, _, _: &InputEvent, cx| cx.notify())
                    .detach();
                field
            })
            .clone();
        let (family, key, default_family, default_size) = face.fields();
        let mut size = self
            .preference(key, default_size)
            .parse::<f32>()
            .unwrap_or(14.)
            .clamp(12., 20.);
        if face == Face::Interface {
            size *= 0.875;
        }
        let light = self.state.options.light;
        let fg = self.fg();
        let surface = self.surface();
        let focus = REFERENCES.map(|name| {
            self.preferences
                .discovery
                .control(&format!("prompt-sample-{name}").into(), cx)
        });
        let editor = Textarea::new(&input)
            .aria_label("Prompt font preview")
            .appearance(false)
            .bordered(false)
            .w_full()
            .font_family(self.preference(family, default_family).to_owned())
            .text_color(fg)
            .text_size(px(size))
            .line_height(px((size * 1.625).round()))
            .token(move |token, w, _| {
                let index = REFERENCES
                    .iter()
                    .position(|word| *word == token.token().id().as_ref())
                    .unwrap_or_default();
                let file = index.checked_sub(1).map(|i| FILES[i]);
                let color = rgb(match (file.is_some(), light) {
                    (true, true) => 0x007d96,
                    (true, false) => 0x00c8e8,
                    (false, true) => 0x9725aa,
                    (false, false) => 0xde6fea,
                });
                let glyph = match index {
                    0 => row().child(icon("box").size(px(14.)).text_color(color)),
                    1 => row()
                        .justify_center()
                        .size(px(12.))
                        .rounded(px(3.))
                        .bg(rgba(0xe0474030))
                        .text_size(px(7.))
                        .line_height(px(10.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(0xdb5248))
                        .child("TS"),
                    _ => row().child(icon("atom").size(px(14.)).text_color(rgb(0x53d4fa))),
                };
                let keyboard = focus[index].is_focused(w) && w.last_input_was_keyboard();
                let mut badge = row()
                    .id(("prompt-reference", index))
                    .track_focus(&focus[index])
                    .tab_index(0)
                    .cursor_pointer()
                    .gap(px(3.))
                    .max_w(token.available_width())
                    .h(px(size + 2.))
                    .rounded(px(2.))
                    .text_color(color)
                    .font_weight(weight())
                    .when(token.is_selected(), |s| s.bg(rgba(0x346bf126)))
                    .when(keyboard, |s| {
                        s.shadow(vec![BoxShadow {
                            inset: true,
                            color: color.into(),
                            offset: Point::default(),
                            blur_radius: px(0.),
                            spread_radius: px(1.),
                        }])
                    })
                    .child(glyph)
                    .child(
                        div()
                            .when(keyboard, |s| s.underline())
                            .hover(|s| s.underline())
                            .child(token.token().label().clone()),
                    );
                if let Some(file) = file {
                    let path = format!("apps/web/src/{file}");
                    if keyboard {
                        let hint = small()
                            .max_w(px(320.))
                            .whitespace_normal()
                            .line_height(px(17.))
                            .px(px(8.))
                            .py(px(4.))
                            .rounded(px(6.))
                            .font_weight(FontWeight::NORMAL)
                            .border_1()
                            .border_color(fg.opacity(0.12))
                            .bg(surface)
                            .text_color(fg)
                            .child(path);
                        badge = badge.relative().child(
                            deferred(
                                div().absolute().top(px(-4.)).left(relative(0.5)).child(
                                    anchored()
                                        .anchor(Anchor::BottomCenter)
                                        .snap_to_window_with_margin(px(5.))
                                        .child(hint),
                                ),
                            )
                            .priority(6),
                        );
                    } else {
                        badge = badge.tooltip(move |w, cx| Tooltip::new(path.clone()).build(w, cx));
                    }
                    badge = badge.on_key_down(move |e, w, cx| {
                        if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                            w.prevent_default();
                            cx.stop_propagation();
                            cx.open_url(&format!("{SOURCE}{file}"));
                        }
                    });
                }
                row().h(token.line_height()).child(badge)
            })
            .on_token_click(move |e, _, cx| {
                if let Some(i) = REFERENCES[1..]
                    .iter()
                    .position(|word| *word == e.token().id().as_ref())
                {
                    cx.open_url(&format!("{SOURCE}{}", FILES[i]));
                }
            });
        self.sample_frame(face).px(px(2.)).py(px(1.)).child(editor)
    }

    fn font_row(
        &self,
        face: Face,
        title: &'static str,
        detail: &'static str,
        previews: Vec<Div>,
        cx: &Context<Self>,
    ) -> Div {
        let (family, size, _, default_size) = face.fields();
        let edited = self.state.options.preferences.contains_key(family)
            || self.preference(size, default_size) != default_size;
        let reset = edited.then(|| {
            let hint = format!("Reset {} to default", title.to_lowercase());
            self.settings_click(format!("reset-{family}"), cx, move |this, _, _| {
                this.preferences.fonts.keep_interface_top = face == Face::Interface;
                this.state.options.preferences.remove(family);
                this.state.options.preferences.remove(size);
                this.save_settings();
            })
            .aria_label(hint)
            .size(px(20.))
            .text_color(self.dim())
            .child(icon("undo-2").size(px(12.)))
        });
        let compact = self.preferences.phone;
        let stacked = self.preferences.stacked;
        let controls = row()
            .min_w_0()
            .flex_none()
            .when(stacked, |s| s.w_full())
            .flex_wrap()
            .gap(px(8.))
            .child(self.font_trigger(face, title, false, cx))
            .child(self.font_trigger(face, title, true, cx));
        let header = (if stacked { col().items_start() } else { row() })
            .gap(px(if stacked { 12. } else { 24. }))
            .child(
                self.label_with_reset(title.into(), detail, reset)
                    .when(stacked, |s| s.flex_none().w_full()),
            )
            .child(controls);
        // A different interface face can rewrap every setting above this one.
        // Preserve the row's position across that reflow, including a reset.
        let result = col()
            .when(face == Face::Interface, |s| {
                let previous = self.preferences.fonts.interface_top.clone();
                let keep = self.preferences.fonts.keep_interface_top;
                let scroll = self.preferences.scroll.clone();
                s.on_children_prepainted(move |children, window, _| {
                    let Some(header) = children.first() else {
                        return;
                    };
                    let top = header.top();
                    if let Some(old) = previous.replace(Some(top))
                        && keep
                        && old != top
                        && old >= scroll.bounds().top()
                        && old < scroll.bounds().bottom()
                    {
                        let offset = scroll.offset();
                        let y = (offset.y + old - top).clamp(-scroll.max_offset().y, px(0.));
                        scroll.set_offset(point(offset.x, y));
                        window.on_next_frame(|w, _| w.refresh());
                    }
                })
            })
            .px(px(if compact { 12. } else { 16. }))
            .py(px(12.))
            .gap(px(4.))
            .child(header)
            .children(previews);
        let row = self.settings_destination(result, title);
        if self.preferences.targets(title) {
            div().w_full().flex_none().child(row)
        } else {
            row
        }
    }

    pub(super) fn typography(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let separate = self.separate_fonts();
        let prompt = self.prompt_sample(
            if separate {
                Face::Prompt
            } else {
                Face::Interface
            },
            window,
            cx,
        );
        let mut rows = Vec::new();
        if separate {
            rows.push(self.font_row(
                Face::Interface,
                "Interface font",
                "Everything outside code blocks and the terminal.",
                vec![],
                cx,
            ));
            rows.push(self.font_row(
                Face::Prompt,
                "Prompt font",
                "Only the box you write prompts in. Mono works well here.",
                vec![prompt],
                cx,
            ));
            rows.push(self.font_row(
                Face::Code,
                "Code font",
                "Code blocks, diffs, and file previews.",
                vec![self.patch_sample(cx)],
                cx,
            ));
            rows.push(self.font_row(
                Face::Terminal,
                "Terminal font",
                "Terminal output, independent from code blocks and diffs.",
                vec![self.terminal_sample(window, cx)],
                cx,
            ));
        } else {
            rows.push(self.font_row(
                Face::Interface,
                "Interface font",
                "Everything outside code blocks and the terminal.",
                vec![prompt],
                cx,
            ));
            rows.push(self.font_row(
                Face::Code,
                "Monospace font",
                "Code blocks, diffs, file previews, and the terminal.",
                vec![
                    self.patch_sample(cx),
                    self.terminal_sample(window, cx).mt(px(4.)),
                ],
                cx,
            ));
        }
        rows.push(self.general_switch(
            "word-wrap",
            "Word wrap",
            "Wrap long lines in code blocks, diffs, and file previews by default.",
            true,
            cx,
        ));
        rows.push(self.advanced("advanced-fonts", "Advanced", cx));
        if self.preferences.expanded.contains("advanced-fonts") {
            rows.push(self.toggle(
                "separate-fonts",
                "Separate fonts",
                "Set the prompt, code, and terminal fonts separately instead of one monospace font.",
                separate,
                cx,
            ));
            #[cfg(target_os = "macos")]
            rows.push(self.toggle(
                "font-smoothing",
                "Font smoothing",
                "Use thinner grayscale text smoothing instead of the macOS default.",
                self.pref_on("font-smoothing", false),
                cx,
            ));
        }
        let mut keys = if separate {
            vec![
                "interface-font",
                "prompt-font",
                "code-font",
                "terminal-font",
            ]
        } else {
            vec!["interface-font", "code-font"]
        };
        keys.extend([
            "word-wrap",
            "advanced-fonts",
            "separate-fonts",
            "font-smoothing",
        ]);
        self.preferences.fonts.keep_interface_top = false;
        self.preference_section("Typography", rows, &keys, cx)
            .children(self.font_notice(window, cx))
    }
}
