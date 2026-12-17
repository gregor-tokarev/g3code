use super::*;
use kit::base::{Popup, text::TableData};
use std::{fmt::Write as _, rc::Rc, time::Instant};
#[cfg(target_os = "linux")]
mod clipboard;

#[cfg(target_os = "linux")]
pub(in crate::ui::chat) fn publish_png(item: &ClipboardItem) -> anyhow::Result<()> {
    clipboard::publish(item, Format::Png)
}

#[derive(Clone, Copy)]
enum Format {
    Markdown,
    Csv,
    Html,
    Chat,
    Png,
}

const CHOICES: [(Format, &str); 5] = [
    (Format::Markdown, "Copy as Markdown"),
    (Format::Csv, "Copy as CSV"),
    (Format::Html, "Copy as HTML"),
    (Format::Chat, "Copy for chat apps"),
    (Format::Png, "Copy as PNG"),
];

#[derive(Default)]
struct Menu {
    trigger: Option<FocusHandle>,
    selected: Option<usize>,
    result: Option<(Instant, bool)>,
}

impl Menu {
    fn close(&mut self, cx: &mut Context<Self>) {
        self.trigger = None;
        self.selected = None;
        cx.notify();
    }

    fn copy(&mut self, data: &TableData, index: usize, width: f32, cx: &mut Context<Self>) {
        self.close(cx);
        let format = CHOICES[index].0;
        let align = alignment(data);
        let item = match format {
            Format::Png => {
                png(data, &align, width, cx).map(|image| ClipboardItem::new_image(&image))
            }
            Format::Markdown => Some(ClipboardItem::new_string(markdown(data, &align))),
            Format::Csv => Some(ClipboardItem::new_string(csv(data))),
            Format::Html => Some(ClipboardItem::new_string(html(data, &align))),
            Format::Chat => chat(data, &align).map(ClipboardItem::new_string),
        };
        let now = Instant::now();
        let copied = item.is_some_and(|item| {
            #[cfg(target_os = "linux")]
            if matches!(format, Format::Html | Format::Chat | Format::Png) {
                if clipboard::publish(&item, format).is_ok() {
                    return true;
                }
                if matches!(format, Format::Png) {
                    return false;
                }
            }
            cx.write_to_clipboard(item);
            true
        });
        self.result = Some((now, copied));
        cx.spawn(async move |weak, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(1200))
                .await;
            let _ = weak.update(cx, |menu, cx| {
                if menu.result.is_some_and(|result| result.0 == now) {
                    menu.result = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

pub(super) fn actions(data: &TableData, window: &mut Window, cx: &mut App) -> Div {
    let offset = data.span.as_ref().map_or(0, |r| r.start);
    let state = window.use_keyed_state(("table-copy", offset), cx, |_, _| Menu::default());
    // The timeline moves focus itself on Tab, before the button sees the key.
    if state
        .read(cx)
        .trigger
        .as_ref()
        .is_some_and(|focus| !focus.is_focused(window))
    {
        state.update(cx, Menu::close);
    }
    let open = state.read(cx).trigger.is_some();
    let (glyph, label) = match state.read(cx).result {
        Some((_, true)) => ("check", "Copied"),
        Some((_, false)) => ("x", "Could not copy table"),
        None => ("copy", "Copy table"),
    };
    let toggle = state.clone();
    let hover = rgba(0x88888820);
    let compact = window.viewport_size().width < px(640.);
    let size = if compact { 28. } else { 24. };
    let bounds = Rc::new(std::cell::Cell::<Bounds<Pixels>>::default());
    let panel_data = open.then(|| Rc::new(data.clone()));
    let click_data = panel_data.clone();
    let click_bounds = bounds.clone();
    let mut trigger = row()
        .id("copy-table")
        .aria_expanded(open)
        .cursor_pointer()
        .size(px(size))
        .justify_center()
        .rounded(px(6.))
        .hover(move |s| s.bg(hover))
        .when(open, |s| s.bg(hover))
        .child(icon(glyph).size(px(12.)))
        .on_click(move |event, window, cx| {
            toggle.update(cx, |menu, cx| {
                // GPUI sends a keyboard click on release. Activating on key
                // down would dismiss the menu and then immediately reopen it.
                if matches!(event, ClickEvent::Keyboard(_))
                    && let Some(data) = &click_data
                {
                    menu.copy(
                        data,
                        menu.selected.unwrap_or(0),
                        unscale_px(click_bounds.get().size.width),
                        cx,
                    );
                    return;
                }
                if open {
                    menu.close(cx);
                    return;
                }
                menu.trigger = window.focused(cx);
                menu.selected = matches!(event, ClickEvent::Keyboard(_)).then_some(0);
                cx.notify();
            });
            cx.stop_propagation();
        });
    let mut panel = None;
    if let Some(data) = panel_data {
        let out = state.clone();
        let edge = bounds.clone();
        let keys = state.clone();
        trigger = trigger.on_key_down(move |event, _, cx| {
            keys.update(cx, |menu, cx| {
                let count = CHOICES.len();
                menu.selected = match event.keystroke.key.as_str() {
                    "up" => Some(menu.selected.map_or(count - 1, |i| (i + count - 1) % count)),
                    "down" => Some(menu.selected.map_or(0, |i| (i + 1) % count)),
                    "home" => Some(0),
                    "end" => Some(count - 1),
                    "escape" => {
                        menu.close(cx);
                        None
                    }
                    _ => return,
                };
                cx.notify();
                cx.stop_propagation();
            });
        });
        let theme = Theme::global(cx);
        let selected = state.read(cx).selected;
        panel = Some(
            col()
                .id("table-copy-options")
                .occlude()
                .w(px(if compact { 172. } else { 160. }))
                .p(px(4.))
                .rounded(px(8.))
                .border_1()
                .border_color(theme.border)
                .text_color(theme.foreground)
                .text_size(px(if compact { 16. } else { 14. }))
                .font_weight(FontWeight::NORMAL)
                .line_height(px(if compact { 24. } else { 20. }))
                .bg(if theme.is_dark() {
                    rgb(0x0e0e0e).into()
                } else {
                    theme.background
                })
                .shadow_lg()
                .on_mouse_down(MouseButton::Left, |_, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                })
                .on_mouse_down_out(move |event, _, cx| {
                    let bar = edge.get();
                    if !bar.contains(&event.position) || event.position.x < bar.right() - px(size) {
                        out.update(cx, Menu::close);
                    }
                })
                .children(CHOICES.into_iter().enumerate().map(|(index, (_, title))| {
                    let state = state.clone();
                    let pointer = state.clone();
                    let data = data.clone();
                    let frame = bounds.clone();
                    row()
                        .id(title)
                        .aria_label(title)
                        .cursor_pointer()
                        .px(px(8.))
                        .h(px(size + 4.))
                        .w_full()
                        .rounded(px(4.))
                        .when(selected == Some(index), |s| s.bg(hover))
                        .on_hover(move |inside, _, cx| {
                            pointer.update(cx, |menu, cx| {
                                if menu.trigger.is_some()
                                    && (*inside || menu.selected == Some(index))
                                {
                                    menu.selected = inside.then_some(index);
                                    cx.notify();
                                }
                            });
                        })
                        .child(title)
                        .on_click(move |_, _, cx| {
                            state.update(cx, |menu, cx| {
                                menu.copy(&data, index, unscale_px(frame.get().size.width), cx)
                            });
                            cx.stop_propagation();
                        })
                })),
        );
    }
    let mut button = ChatAction::new(trigger, label);
    if open {
        button.focus = ActionFocus::MenuOpen;
    }
    row()
        .relative()
        .w_full()
        .justify_end()
        .child(capture_bounds(&bounds))
        .child(
            Popup::new("table-menu", button)
                .mr(px(-4.))
                .anchor(Anchor::TopRight)
                .offset(px(4.))
                .when_some(panel, |popup, panel| popup.content(panel)),
        )
}

// TableData provides its alignments in the GFM delimiter row.
fn alignment(data: &TableData) -> Vec<&'static str> {
    data.markdown
        .lines()
        .nth(1)
        .unwrap_or_default()
        .trim_matches('|')
        .split('|')
        .map(
            |cell| match (cell.trim().starts_with(':'), cell.trim().ends_with(':')) {
                (true, true) => "center",
                (_, true) => "right",
                _ => "left",
            },
        )
        .collect()
}

fn rows(data: &TableData) -> impl Iterator<Item = &Vec<String>> {
    std::iter::once(&data.headers).chain(&data.rows)
}

fn markdown(data: &TableData, align: &[&str]) -> String {
    let mut lines = data.markdown.lines().map(str::to_owned).collect::<Vec<_>>();
    if let Some(line) = lines.get_mut(1) {
        let cells = align
            .iter()
            .map(|a| match *a {
                "center" => ":---:",
                "right" => "---:",
                _ => "---",
            })
            .collect::<Vec<_>>();
        *line = format!("| {} |", cells.join(" | "));
    }
    lines.join("\n")
}

// Render only the table, including cells beyond the visible viewport.
fn png(data: &TableData, align: &[&str], available: f32, cx: &App) -> Option<Image> {
    use resvg::{tiny_skia, usvg};

    let mut widths = vec![0.; data.headers.len()];
    let text = cx.text_system();
    for (i, row) in rows(data).enumerate() {
        let mut face = font("Inter Variable");
        if i == 0 {
            face.weight = FontWeight::SEMIBOLD;
        }
        let id = text.resolve_font(&face);
        for (cell, width) in row.iter().zip(&mut widths) {
            let pixels: f32 = cell
                .chars()
                .map(|c| {
                    text.advance(id, px(14.), c)
                        .map_or(14., |s| unscale_px(s.width))
                })
                .sum();
            *width = f32::max(*width, pixels.ceil() + 24.);
        }
    }
    let natural: f32 = widths.iter().sum();
    let width = (available.max(natural).ceil() as u32).checked_add(32)?;
    let height = u32::try_from(data.rows.len())
        .ok()?
        .checked_mul(38)?
        .checked_add(73)?;
    if natural == 0. || u64::from(width) * u64::from(height) > 32_000_000 {
        return None;
    }
    let (bg, fg, rule) = if Theme::global(cx).is_dark() {
        ("#000000", "#dbdbdb", "#0e0e0e")
    } else {
        ("#fcfcfc", "#252525", "#e4e4e7")
    };
    let mut svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}"><rect width="100%" height="100%" fill="{bg}"/><g font-family="Inter Variable" font-size="14" fill="{fg}">"#
    );
    for (i, row) in rows(data).enumerate() {
        let weight = if i == 0 { 600 } else { 400 };
        let bottom = 56 + i * 38;
        let y = bottom - 15;
        let mut start = 16.;
        for (j, (cell, w)) in row.iter().zip(&widths).enumerate() {
            let col = (width - 32) as f32 * w / natural;
            let (x, anchor) = match align.get(j) {
                Some(&"right") => (start + col, "end"),
                Some(&"center") => (start + col / 2., "middle"),
                _ => (start, "start"),
            };
            let _ = write!(
                svg,
                r#"<text x="{x}" y="{y}" font-weight="{weight}" text-anchor="{anchor}">{}</text>"#,
                escape(cell)
            );
            start += col;
        }
        let _ = write!(
            svg,
            r#"<rect x="16" y="{bottom}" width="{}" height="1" fill="{rule}"/>"#,
            width - 32
        );
    }
    svg.push_str("</g></svg>");
    let mut options = usvg::Options::default();
    let db = options.fontdb_mut();
    db.load_font_data(include_bytes!("../../../../assets/Inter-400.ttf").to_vec());
    db.load_font_data(include_bytes!("../../../../assets/Inter-600.ttf").to_vec());
    let tree = usvg::Tree::from_str(&svg, &options).ok()?;
    let mut layer = tiny_skia::Pixmap::new(width, height)?;
    resvg::render(&tree, tiny_skia::Transform::default(), &mut layer.as_mut());
    Some(Image::from_bytes(
        ImageFormat::Png,
        layer.encode_png().ok()?,
    ))
}

fn csv(data: &TableData) -> String {
    rows(data)
        .map(|row| {
            row.iter()
                .map(|cell| {
                    if cell.contains([',', '"', '\n', '\r']) {
                        format!("\"{}\"", cell.replace('"', "\"\""))
                    } else {
                        cell.to_owned()
                    }
                })
                .collect::<Vec<_>>()
                .join(",")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn html(data: &TableData, align: &[&str]) -> String {
    let mut out = String::from("<table dir=\"ltr\" style=\"border-collapse:collapse\">\n  <thead>");
    for (i, row) in rows(data).enumerate() {
        let (tag, style) = if i == 0 {
            (
                "th",
                "background-color:#f6f8fa;color:#1f2328;font-weight:600;",
            )
        } else {
            ("td", "")
        };
        out.push_str("\n    <tr>");
        for (j, cell) in row.iter().enumerate() {
            let side = align.get(j).unwrap_or(&"left");
            let _ = write!(
                out,
                "<{tag} style=\"border:1px solid #d0d7de;padding:6px 12px;vertical-align:top;{style}text-align:{side}\">{}</{tag}>",
                escape(cell)
            );
        }
        out.push_str("</tr>");
        if i == 0 {
            out.push_str("\n  </thead>\n  <tbody>");
        }
    }
    out.push_str("\n  </tbody>\n</table>");
    out
}

fn chat(data: &TableData, align: &[&str]) -> Option<String> {
    let widths = (0..data.headers.len())
        .map(|j| {
            rows(data)
                .filter_map(|r| r.get(j))
                .map(|v| v.chars().count())
                .max()
                .unwrap_or_default()
        })
        .collect::<Vec<_>>();
    // A single very long cell adds padding to every row in this format.
    let row_width = widths.iter().sum::<usize>() + widths.len() * 2;
    if row_width.saturating_mul(data.rows.len() + 2) > 16 * 1024 * 1024 {
        return None;
    }
    let mut lines = vec!["```".to_owned()];
    for (i, row) in rows(data).enumerate() {
        let cells = widths
            .iter()
            .enumerate()
            .map(|(j, &w)| {
                let value = row.get(j).map_or("", String::as_str);
                match align.get(j) {
                    Some(&"center") => format!("{value:^w$}"),
                    Some(&"right") => format!("{value:>w$}"),
                    _ => format!("{value:<w$}"),
                }
            })
            .collect::<Vec<_>>();
        lines.push(cells.join("  ").trim_end().to_owned());
        if i == 0 {
            lines.push(
                widths
                    .iter()
                    .map(|&w| "-".repeat(w))
                    .collect::<Vec<_>>()
                    .join("  "),
            );
        }
    }
    lines.push("```".to_owned());
    Some(lines.join("\n"))
}
