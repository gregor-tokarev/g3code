use super::*;
use std::cell::{Cell, OnceCell};

/// The sample echoes local typing only. It never opens a terminal session.
#[derive(Default)]
pub(super) struct Preview {
    focus: OnceCell<FocusHandle>,
    scroll_focus: OnceCell<FocusHandle>,
    text: String,
    scroll: ScrollHandle,
    grid: Cell<(usize, f32)>,
}

impl Preview {
    fn key(&mut self, key: &Keystroke) -> bool {
        if key.modifiers.control || key.modifiers.platform || key.modifiers.alt {
            return false;
        }
        match key.key.as_str() {
            "backspace" => {
                if !self.text.ends_with('\n') {
                    self.text.pop();
                }
            }
            "enter" => self.text.push('\n'),
            "space" => self.text.push(' '),
            _ => {
                let Some(text) = key.key_char.as_deref() else {
                    return false;
                };
                if text.chars().any(char::is_control) {
                    return false;
                }
                self.text.push_str(text);
            }
        }
        if self.text.len() > 8192 {
            self.text.drain(..self.text.ceil_char_boundary(1024));
        }
        self.scroll.scroll_to_bottom();
        true
    }
}

impl Workspace {
    pub(super) fn terminal_sample(&self, w: &Window, cx: &Context<Self>) -> Div {
        let face = if self.separate_fonts() {
            Face::Terminal
        } else {
            Face::Code
        };
        let (family, size, font_name, default) = face.fields();
        let size = self
            .preference(size, default)
            .parse::<f32>()
            .unwrap_or(13.)
            .clamp(8., 22.);
        let system = cx.text_system();
        let font = system.resolve_font(&font(self.preference(family, font_name).to_owned()));
        let cell = system
            .advance(font, px(size), '0')
            .map_or(size * 0.6, |s| unscale_px(s.width))
            .max(1.);
        let height = (size * 1.35).round();
        let columns = ((self.preferences.row_width - 10.) / cell).floor().max(1.) as usize;
        let preview = &self.preferences.fonts.terminal;
        if preview.grid.replace((columns, height)) != (columns, height) {
            preview.scroll.scroll_to_bottom();
        }
        let focus = preview
            .focus
            .get_or_init(|| cx.focus_handle().tab_stop(true));
        let active = focus.is_focused(w);
        let handle = focus.clone();
        let mut body = col()
            .id("terminal-font-preview")
            .aria_label("Terminal font preview")
            .cursor_text()
            .track_focus(focus)
            .tab_index(0)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |_, _, w, cx| {
                    handle.focus(w, cx);
                    cx.notify();
                }),
            )
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, _, cx| {
                if this.preferences.fonts.terminal.key(&e.keystroke) {
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .track_scroll(&preview.scroll)
            .overflow_y_scroll()
            .h(px(height * 12.))
            .line_height(px(height));
        let color = |day, night| rgb(if self.preview_light() { day } else { night });
        // The transcript uses the regular ANSI colors, even for bold glyphs.
        let green = color(0x107c10, 0x0dbc79);
        let red = rgb(0xcd3131);
        let blue = color(0x0451a5, 0x2472c8);
        let cyan = color(0x0598bc, 0x11a8cd);
        let yellow = color(0x949800, 0xe5e510);
        let bg = self.font_preview_color("terminalBackground", self.bg());
        let fg = self.font_preview_color("terminalForeground", self.fg());
        let caret = self.font_preview_color("terminalCursor", color(0x26384e, 0xb4cbff));
        let dim = bg.blend(fg.opacity(155. / 255.));
        // Wrap on a cell boundary, including in the middle of a styled run.
        let line = |pieces: &[(Rgba, &str)], cursor: bool| {
            let mut line = row()
                .flex_none()
                .flex_wrap()
                .min_h(px(height))
                .whitespace_nowrap();
            let mut used = 0;
            for &(ink, text) in pieces {
                let mut rest = text;
                while !rest.is_empty() {
                    let end = rest
                        .char_indices()
                        .nth(columns - used)
                        .map_or(rest.len(), |(n, _)| n);
                    let (chunk, tail) = rest.split_at(end);
                    let cells = chunk.chars().count();
                    used = (used + cells) % columns;
                    rest = tail;
                    line = line.child(
                        div()
                            .flex_none()
                            .h(px(height))
                            .w(px(cell * cells as f32))
                            .text_color(ink)
                            .when(text.starts_with("http"), |s| s.underline())
                            .when(text == " READY ", |s| s.bg(green))
                            .when(
                                matches!(
                                    text,
                                    "→ " | "g3code "
                                        | "git:("
                                        | "main"
                                        | ") "
                                        | "✗ "
                                        | "VITE "
                                        | "1.24s"
                                        | "q"
                                ),
                                |s| s.font_weight(FontWeight::BOLD),
                            )
                            .child(chunk.to_owned()),
                    );
                }
            }
            line.when(cursor, |s| {
                // A terminal wraps on the next printable character. While
                // the last column is full, the cursor still covers its glyph.
                let pending_wrap = used == 0;
                s.relative().child(
                    div()
                        .flex_none()
                        .w(px(cell))
                        .h(px(height))
                        .when(pending_wrap, |s| {
                            s.absolute()
                                .bottom_0()
                                .left(px(cell * (columns - 1) as f32))
                        })
                        .when_else(
                            active,
                            |s| {
                                s.bg(caret).text_color(bg).when(pending_wrap, |s| {
                                    let last = pieces
                                        .iter()
                                        .rev()
                                        .find_map(|(_, text)| text.chars().next_back());
                                    s.when_some(last, |s, ch| s.child(ch.to_string()))
                                })
                            },
                            |s| s.border_1().border_color(caret),
                        ),
                )
            })
        };
        let prompt = |text: &str, cursor| {
            line(
                &[
                    (green, "→ "),
                    (cyan, "g3code "),
                    (blue, "git:("),
                    (red, "main"),
                    (blue, ") "),
                    (yellow, "✗ "),
                    (fg, text),
                ],
                cursor,
            )
        };
        let blank = || line(&[], false);
        body = body
            .child(prompt("vpr dev", false))
            .child(blank())
            .child(line(
                &[
                    (green, "  "),
                    (green, "VITE "),
                    (green, "v7.1.1  "),
                    (dim, "ready in "),
                    (fg, "1.24s"),
                ],
                false,
            ))
            .child(blank())
            .child(line(
                &[
                    (green, "  →  "),
                    (dim, "Local:    "),
                    (cyan, "http://127.0.0.1:5173/"),
                ],
                false,
            ))
            .child(line(
                &[
                    (green, "  →  "),
                    (dim, "Network:  "),
                    (cyan, "http://192.168.1.24:5173/"),
                ],
                false,
            ))
            .child(blank())
            .child(line(
                &[
                    (green, "  ✓ 85 passed   "),
                    (yellow, "△ 2 warnings   "),
                    (red, "✗ 0 failed"),
                ],
                false,
            ))
            .child(blank())
            .child(line(
                &[
                    (fg, "  "),
                    (rgb(0), " READY "),
                    (dim, " watching for changes, press "),
                    (fg, "q"),
                    (dim, " to quit"),
                ],
                false,
            ))
            .child(blank());
        let mut lines = preview.text.split('\n').peekable();
        while let Some(value) = lines.next() {
            body = body.child(prompt(value, lines.peek().is_none()));
        }
        // When lines wrap, the scrollback is a separate stop after the input.
        // Recheck overflow after layout when the window or font size changes.
        let scroll_focus = preview.scroll_focus.get_or_init(|| cx.focus_handle());
        let overflow = preview.scroll.max_offset().y > px(0.);
        let layout = preview.scroll.clone();
        let keys = preview.scroll.clone();
        let focused = scroll_focus.is_focused(w);
        let thumb = if self.preview_light() {
            rgb(0xd9d9d9)
        } else {
            rgba(0xffffff5c)
        };
        let hover = if self.preview_light() {
            rgb(0xbfbfbf)
        } else {
            rgba(0xffffff73)
        };
        let bar = div()
            .id("terminal-preview-scrollback")
            .aria_label("Terminal scrollback")
            .absolute()
            .right(px(-2.))
            .top_0()
            .bottom_0()
            .w(px(4.))
            .track_focus(&scroll_focus.clone().tab_stop(overflow))
            .when(focused, |s| s.bg(self.settings_accent().opacity(0.3)))
            .on_key_down(move |e: &KeyDownEvent, w, cx| {
                let offset = keys.offset();
                let bottom = -keys.max_offset().y;
                let y = match e.keystroke.key.as_str() {
                    "up" => offset.y + px(height),
                    "down" => offset.y - px(height),
                    "pageup" => offset.y + keys.bounds().size.height,
                    "pagedown" => offset.y - keys.bounds().size.height,
                    "home" => px(0.),
                    "end" => bottom,
                    _ => return,
                };
                keys.set_offset(point(offset.x, y.clamp(bottom, px(0.))));
                cx.stop_propagation();
                w.refresh();
            })
            .child(settings_scrollbar(&preview.scroll).styles(move |s| {
                s.track(|s| s.width(px(4.)))
                    .track_hover(|s| s.width(px(4.)))
                    .track_active(|s| s.width(px(4.)))
                    .thumb(move |s| s.width(px(4.)).bg(if focused { hover } else { thumb }))
                    .thumb_hover(move |s| s.width(px(4.)).bg(hover))
                    .thumb_active(move |s| s.width(px(4.)).bg(hover))
            }));
        self.sample_frame(face)
            .bg(bg)
            .border_color(self.edge())
            .p(px(4.))
            .on_children_prepainted(move |_, w, _| {
                if overflow != (layout.max_offset().y > px(0.)) {
                    w.on_next_frame(|w, _| w.refresh());
                }
            })
            .child(
                div()
                    .relative()
                    // The input lives on the last line. Reveal its caret when
                    // tabbing in, but the full track when focusing scrollback.
                    .when(active && self.preferences.reveal_row_control, |s| {
                        s.child(div().absolute().bottom_0().w(px(1.)).h(px(height)))
                    })
                    .when(
                        self.preferences.reveal_row_control && (active || focused),
                        |s| self.reveal_settings_control(s, false),
                    )
                    .child(body)
                    .child(bar),
            )
    }
}
