use super::*;
use kit::component::scroll::{Scrollbar, ScrollbarMode};

const ROW_HEIGHT: f32 = 20.;

// Use the editor's syntax colors for the fixed preview, without mounting
// a second editor just to highlight four static lines.
fn preview_source(source: &'static str, cx: &App) -> StyledText {
    let theme = &Theme::global(cx).highlight_theme.style.syntax;
    let mut spans = Vec::new();
    let mut mark = |word: &str, scope: &str| {
        if let Some(style) = theme.style(scope) {
            for (i, _) in source.match_indices(word) {
                spans.push((i..i + word.len(), style));
            }
        }
    };
    for punctuation in ["(", ")", ".", ";"] {
        mark(punctuation, "punctuation");
    }
    if source.starts_with("export") {
        mark("export", "keyword");
        mark("function", "keyword");
        mark("formatUser", "function");
        mark("{", "punctuation");
        mark(":", "keyword");
        mark(" User", "type");
    } else if source.starts_with("  return") {
        mark("return", "keyword");
        mark("user", "variable");
        mark("name", "property");
        mark("email", "property");
        mark("toUpperCase", "function");
        mark("${", "keyword");
        mark("}", "keyword");
        mark("`", "string");
        mark("<", "string");
        mark(">", "string");
        mark("// 0O 1lI", "comment");
    } else {
        mark("}", "punctuation");
    }
    spans.sort_by_key(|(range, _)| range.start);
    StyledText::new(source).with_highlights(spans)
}

impl Workspace {
    pub(super) fn patch_sample(&self, cx: &Context<Self>) -> Div {
        let dark = !self.preview_light();
        let (add, del) = if self.state.options.accessible_diff {
            (rgb(0x458eff), rgb(0xfd9e28))
        } else if dark {
            (rgb(0x07c480), rgb(0xff2e3f))
        } else {
            (rgb(0x18a46c), rgb(0xd52c36))
        };
        let surface = self.font_preview_color(
            "codeBackground",
            rgb(if dark { 0x101010 } else { 0xffffff }),
        );
        let fg = self.font_preview_color("codeForeground", self.fg());
        let modified = rgb(if dark { 0x009fff } else { 0x1a85d4 });
        let size = self
            .preference("code-size", "13")
            .parse::<f32>()
            .unwrap_or(13.)
            .clamp(10., 18.);
        let body = self
            .sample_frame(Face::Code)
            .rounded_none()
            .border_0()
            .bg(surface)
            .text_color(fg)
            .line_height(px(ROW_HEIGHT))
            .pb(px(8.))
            .child(
                row()
                    .gap(px(8.))
                    .px(px(16.))
                    .h(px(44.))
                    .child(
                        row()
                            .size(px(16.))
                            .justify_center()
                            .rounded(px(4.))
                            .border_1()
                            .border_color(modified)
                            .child(div().size(px(6.)).rounded_full().bg(modified)),
                    )
                    .child(
                        div()
                            .font_family(self.preference("interface-font", SANS).to_owned())
                            .child("src/formatUser.ts"),
                    )
                    .child(spacer())
                    .child(div().text_color(del).child("-1"))
                    .child(div().text_color(add).child("+1")),
            );
        let preview = &self.preferences.fonts;
        let focus = preview.patch_focus.get_or_init(|| cx.focus_handle());
        let scroll = &preview.patch_scroll;
        let overflow = scroll.max_offset().x > px(0.);
        let mut code = col().min_w_0().flex_1();
        let lines = [
            ("1", "export function formatUser(user: User) {", None),
            (
                "2",
                "  return user.name.toUpperCase();",
                Some((del, "  return user.name.")),
            ),
            (
                "2",
                "  return `${user.name} <${user.email}>`; // 0O 1lI",
                Some((add, "  return ")),
            ),
            ("3", "}", None),
        ];
        let system = cx.text_system();
        let face = system.resolve_font(&font(self.preference("code-font", MONO).to_owned()));
        let cell = system
            .advance(face, px(size), '0')
            .map_or(px(size * 0.6), |s| s.width);
        let mut gutter = col().flex_none().w(cell * 4.).mr(px(2.));
        // The sample is ASCII. The changed suffixes and the scroll width
        // use the same cell advance so they track the chosen font and size.
        let columns = lines
            .iter()
            .map(|(_, line, _)| line.len())
            .max()
            .unwrap_or_default();
        let width = cell * (columns + 1) as f32;
        let inset = px(((ROW_HEIGHT - size * 1.2) / 2.).round().max(0.));
        for (line, source, change) in lines {
            let mut number = div()
                .relative()
                .pr(cell)
                .text_right()
                .text_color(self.dim());
            let mut text = div()
                .relative()
                .flex_none()
                .w(width)
                .min_w_full()
                .pl(cell)
                .whitespace_nowrap()
                .text_color(self.dim());
            if let Some((tint, unchanged)) = change {
                let deleted = tint == del;
                let rail = div().absolute().top_0().left_0().w(px(4.)).h_full();
                let rail = if deleted {
                    rail.children((0..ROW_HEIGHT as usize).step_by(2).map(|y| {
                        div()
                            .absolute()
                            .top(px(y as f32))
                            .w_full()
                            .h(px(1.))
                            .bg(tint)
                    }))
                } else {
                    rail.bg(tint)
                };
                // The line wash is softer than its marker and changed words.
                let wash = match (self.state.options.accessible_diff, deleted) {
                    (false, true) => rgb(0xff5544),
                    (false, false) => rgb(0x4dc382),
                    (true, _) => tint,
                };
                let alpha = if dark { 0.18 } else { 0.135 };
                number = number
                    .text_color(tint)
                    .bg(wash.opacity(alpha * 0.75))
                    .child(rail);
                let start = cell * unchanged.len() as f32;
                text = text.bg(wash.opacity(alpha)).child(
                    div()
                        .absolute()
                        .top(inset)
                        .bottom(inset)
                        .left(cell + start)
                        .w(cell * source.len() as f32 - start)
                        .rounded(px(3.))
                        .bg(tint.opacity(alpha)),
                );
            }
            gutter = gutter.child(number.child(line));
            code = code.child(text.child(preview_source(source, cx)));
        }
        // Only the code scrolls. Keep the file header and line numbers fixed.
        let layout = scroll.clone();
        let keys = scroll.clone();
        let code = code
            .id("font-preview-diff")
            .aria_label("Code font preview")
            .overflow_x_scroll()
            .restrict_scroll_to_axis()
            .track_scroll(scroll)
            .track_focus(&focus.clone().tab_stop(overflow))
            .on_key_down(move |e: &KeyDownEvent, w, cx| {
                let offset = keys.offset();
                let x = match e.keystroke.key.as_str() {
                    "left" => offset.x + px(40.),
                    "right" => offset.x - px(40.),
                    _ => return,
                };
                keys.set_offset(point(x.clamp(-keys.max_offset().x, px(0.)), offset.y));
                cx.stop_propagation();
                w.refresh();
            });
        body.on_children_prepainted(move |_, w, _| {
            if overflow != (layout.max_offset().x > px(0.)) {
                w.on_next_frame(|w, _| w.refresh());
            }
        })
        .child(row().items_stretch().child(gutter).child(code).when(
            self.preferences.reveal_row_control
                && self.preferences.row_focus.as_ref() == Some(focus),
            |s| self.reveal_settings_control(s, false),
        ))
        .when(overflow, |s| {
            s.relative().child(
                div()
                    .absolute()
                    .bottom_0()
                    .left_0()
                    .right_0()
                    .h(px(5.))
                    .child(
                        Scrollbar::horizontal(scroll)
                            .id("font-preview-diff-scroll")
                            .viewport_from_layout()
                            .mode(ScrollbarMode::Always)
                            .styles(|s| {
                                s.track(|t| t.width(px(5.)).bg(transparent_black()))
                                    .thumb(|t| {
                                        t.width(px(5.))
                                            .inset(px(0.))
                                            .radius(px(3.))
                                            .bg(rgba(0x88888822))
                                    })
                            }),
                    ),
            )
        })
    }
}
