use super::*;
use input::Pointer;
use regex::Regex;
use std::{
    cell::{Cell, RefCell},
    path::{Component, Path, PathBuf},
    rc::Rc,
    sync::LazyLock,
};

#[derive(Clone, PartialEq, Eq)]
struct HoveredLink {
    id: Id,
    scrollback: usize,
    cells: Vec<CellPosition>,
}

thread_local! {
    static HOVERED_LINK: RefCell<Option<HoveredLink>> = const { RefCell::new(None) };
}

fn set_hovered_link(next: Option<HoveredLink>) -> bool {
    HOVERED_LINK.with(|slot| {
        let mut slot = slot.borrow_mut();
        if *slot == next {
            false
        } else {
            *slot = next;
            true
        }
    })
}

fn hovered_link_cells(id: Id, scrollback: usize, mod_held: bool) -> Vec<CellPosition> {
    if !mod_held {
        return Vec::new();
    }
    HOVERED_LINK.with(|slot| {
        slot.borrow()
            .as_ref()
            .filter(|link| link.id == id && link.scrollback == scrollback)
            .map(|link| link.cells.clone())
            .unwrap_or_default()
    })
}

pub(super) type CellPosition = (u16, u16);

#[derive(Clone, Copy)]
pub(in crate::ui) struct ScrollDrag {
    id: Id,
    start: Pixels,
    offset: usize,
    scale: f32,
}

#[derive(Clone, Copy)]
pub(super) struct Metrics {
    pub font_size: f32,
    pub cell_width: f32,
    pub cell_height: f32,
    pub rows: u16,
    pub cols: u16,
    pub slack: f32,
}

impl Metrics {
    fn pointer_cell(&self, origin: Point<Pixels>, pos: Point<Pixels>) -> CellPosition {
        (
            ((unscale_px(pos.y - origin.y) / self.cell_height).floor() as u16).min(self.rows - 1),
            ((unscale_px(pos.x - origin.x) / self.cell_width).floor() as u16).min(self.cols - 1),
        )
    }
}

impl Console {
    pub(super) fn select_all(&mut self) -> Selection {
        // Capture the last printed character now. Later input should not
        // expand the selection, even when the prompt is mid-screen.
        let history = self.history_rows() as u16;
        let screen = self.parser.screen_mut();
        let saved = screen.scrollback();
        screen.set_scrollback(0);
        let end = (0..screen.size().0)
            .rev()
            .find_map(|row| {
                let col = line_end(screen, row);
                (col > 0).then_some((history + row, col))
            })
            .unwrap_or((history, 0));
        screen.set_scrollback(saved);
        Selection {
            start: (0, 0),
            end,
            alternate: screen.alternate_screen(),
        }
    }

    fn scroll_lines(&mut self, delta: ScrollDelta, cell_height: f32) -> isize {
        // A Linux wheel notch is three GPUI lines or 120 desktop pixels.
        // Like xterm, accumulate fractional rows at double precision in
        // the same terminal even when it switches to the alternate screen.
        let pixels = match delta {
            ScrollDelta::Lines(lines) if cfg!(target_os = "linux") => f64::from(lines.y) * 40.,
            _ => f64::from(unscale_px(delta.pixel_delta(px(cell_height)).y)) * 2.,
        };
        let rows = self.wheel_remainder + pixels / f64::from(cell_height);
        self.wheel_remainder = rows.fract();
        rows.clamp(-100., 100.) as isize
    }
}

impl Workspace {
    fn terminal_pointer(
        &mut self,
        id: Id,
        event: Pointer,
        pos: CellPosition,
        mods: Modifiers,
    ) -> bool {
        if !self.can_use_terminal() {
            return false;
        }
        let Some(term) = self.consoles.iter().find(|t| t.id == id) else {
            return false;
        };
        let screen = term.parser.screen();
        let state = &mut self.terminal_state;
        if let Pointer::Move(button) = event
            && (state.mouse_cell == Some((id, pos))
                || button.is_some_and(|b| state.mouse_down != Some((id, b))))
        {
            return false;
        }
        let bytes = if let Some(report) = input::report(screen, event, pos, mods) {
            if let Pointer::Press(b) = event {
                state.mouse_down = Some((id, b));
            }
            state.mouse_cell = Some((id, pos));
            report
        } else if let Pointer::Wheel(lines) = event
            && screen.alternate_screen()
            && screen.mouse_protocol_mode() == vt100::MouseProtocolMode::None
        {
            // A pager that doesn't request mouse events expects cursor keys.
            input::cursor(
                if lines > 0 { 'A' } else { 'B' },
                screen.application_cursor(),
            )
            .into_bytes()
        } else {
            return false;
        };
        let bytes = match event {
            Pointer::Wheel(lines) => bytes.repeat(lines.unsigned_abs()),
            _ => bytes,
        };
        self.request(Request::Terminal(
            term.thread,
            id,
            TerminalAction::Write(bytes),
        ));
        true
    }

    pub(in crate::ui) fn drag_terminal_scroll(&mut self, y: Pixels, cx: &mut Context<Self>) {
        let Some(drag) = self.terminal_state.scroll_drag else {
            return;
        };
        if let Some(term) = self.consoles.iter_mut().find(|t| t.id == drag.id) {
            let offset = (drag.offset as f32 - unscale_px(y - drag.start) * drag.scale).round();
            term.parser.screen_mut().set_scrollback(offset as usize);
            cx.notify();
        }
    }

    pub(super) fn terminal_screen(
        &self,
        t: &Console,
        metrics: Metrics,
        history: usize,
        family: SharedString,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let id = t.id;
        let screen = t.parser.screen();
        let top = history.saturating_sub(screen.scrollback()) as u16;
        let absolute = move |(r, c): CellPosition| (top + r, c);
        let active = self.console == Some(id);
        let frame = self
            .terminal_state
            .menu_focus
            .as_ref()
            .filter(|frame| frame.id == id);
        let outlined = frame.is_some_and(|frame| frame.outlined && frame.handle.is_focused(window));
        let origin = Rc::new(Cell::new(point(px(0.), px(0.))));
        let measure = origin.clone();
        let start = origin.clone();
        let end = origin.clone();
        let wheel = origin.clone();
        let Metrics {
            font_size,
            cell_width,
            cell_height,
            rows,
            cols,
            slack,
        } = metrics;
        let mut area = col()
            .on_children_prepainted(move |bounds, _, _| {
                if let Some(bounds) = bounds.first() {
                    measure.set(bounds.origin);
                }
            })
            .id(SharedString::from(format!("pty-{id}")))
            .when_some(frame, |s, frame| s.track_focus(&frame.handle))
            .cursor_text()
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .m(px(4.))
            // A terminal with scrollback keeps its last row at the bottom.
            // Moving the whole area also moves the cursor and hit-test origin.
            .when(history > 0, |s| s.mt(px(4. + slack)))
            .font_family(family)
            .text_size(px(font_size))
            .line_height(px(cell_height))
            .on_any_mouse_down(
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    let hit = metrics.pointer_cell(start.get(), event.position);
                    if this.terminal_pointer(id, Pointer::Press(event.button), hit, event.modifiers)
                    {
                        this.console = Some(id);
                        window.prevent_default();
                        this.focus.focus(window, cx);
                        this.terminal_state.selecting = false;
                        this.dismiss_terminal_selection_pill();
                        cx.stop_propagation();
                        cx.notify();
                        return;
                    }
                    if event.button == MouseButton::Right {
                        this.open_terminal_menu(id, event.position, window, cx);
                        return;
                    }
                    if event.button != MouseButton::Left {
                        return;
                    }
                    this.console = Some(id);
                    // The surrounding panel also tracks focus. Its default mouse
                    // handler must not take input back from the terminal.
                    window.prevent_default();
                    this.focus.focus(window, cx);
                    this.dismiss_terminal_selection_pill();
                    this.terminal_state.selections.remove(&id);
                    this.terminal_state.selecting = true;
                    if let Some(term) = this.consoles.iter().find(|t| t.id == id) {
                        if (event.modifiers.control || event.modifiers.platform)
                            && let Some((link, _)) = terminal_link(term.parser.screen(), hit, cols)
                        {
                            this.terminal_state.selecting = false;
                            set_hovered_link(None);
                            match link {
                                TerminalLink::Url(url) => {
                                    this.open_content_url(&url, window, cx);
                                }
                                TerminalLink::Path { path, line, col } => {
                                    this.open_terminal_path(&path, line, col, window, cx);
                                }
                            }
                            cx.stop_propagation();
                            cx.notify();
                            return;
                        }
                        let (a, b) = if event.click_count == 1 {
                            (hit, hit)
                        } else {
                            selection_bounds(term.parser.screen(), hit, event.click_count >= 3)
                        };
                        // Both endpoints of a drag include the cell under the
                        // pointer. A click by itself leaves the selection empty.
                        this.terminal_state.selection_anchor =
                            (absolute(a), absolute(b.max((hit.0, hit.1 + 1))));
                        this.terminal_state.selections.insert(
                            id,
                            Selection {
                                start: absolute(a),
                                end: absolute(b),
                                alternate: term.parser.screen().alternate_screen(),
                            },
                        );
                    }
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, _, cx| {
                let hit = metrics.pointer_cell(origin.get(), e.position);
                if this.terminal_state.selecting
                    && this.console == Some(id)
                    && let Some(selection) = this.terminal_state.selections.get_mut(&id)
                {
                    if set_hovered_link(None) {
                        cx.notify();
                    }
                    let (a, b) = this.terminal_state.selection_anchor;
                    selection.start = a.min(absolute(hit));
                    selection.end = b.max(absolute((hit.0, hit.1 + 1)));
                    cx.notify();
                } else {
                    let hovered = if (e.modifiers.control || e.modifiers.platform)
                        && e.pressed_button.is_none()
                    {
                        this.consoles.iter().find(|t| t.id == id).and_then(|term| {
                            let screen = term.parser.screen();
                            let (_, cells) = terminal_link(screen, hit, cols)?;
                            Some(HoveredLink {
                                id,
                                scrollback: screen.scrollback(),
                                cells,
                            })
                        })
                    } else {
                        None
                    };
                    if set_hovered_link(hovered) {
                        cx.notify();
                    }
                    this.terminal_pointer(id, Pointer::Move(e.pressed_button), hit, e.modifiers);
                }
            }))
            .capture_any_mouse_up(cx.listener(move |this, e: &MouseUpEvent, window, cx| {
                let was_selecting = e.button == MouseButton::Left
                    && this.terminal_state.selecting
                    && this.console == Some(id);
                if e.button == MouseButton::Left {
                    this.terminal_state.selecting = false;
                }
                if was_selecting {
                    this.open_terminal_selection_pill(id, e.position, window, cx);
                }
                if this.terminal_state.mouse_down == Some((id, e.button)) {
                    this.terminal_state.mouse_down = None;
                    let hit = metrics.pointer_cell(end.get(), e.position);
                    let mods = Modifiers {
                        shift: false,
                        ..e.modifiers
                    };
                    this.terminal_pointer(id, Pointer::Release(e.button), hit, mods);
                }
            }))
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(move |this, e: &MouseUpEvent, window, cx| {
                    if this.terminal_state.selecting && this.console == Some(id) {
                        this.terminal_state.selecting = false;
                        this.open_terminal_selection_pill(id, e.position, window, cx);
                    }
                }),
            )
            .on_scroll(cx.listener(move |this, e: &ScrollEvent, _, cx| {
                this.dismiss_terminal_selection_pill();
                set_hovered_link(None);
                let Some(index) = this.consoles.iter().position(|t| t.id == id) else {
                    return;
                };
                let lines = this.consoles[index].scroll_lines(e.delta, cell_height);
                let hit = metrics.pointer_cell(wheel.get(), e.position);
                if lines == 0 || this.terminal_pointer(id, Pointer::Wheel(lines), hit, e.modifiers)
                {
                    cx.stop_propagation();
                    return;
                }
                let screen = this.consoles[index].parser.screen_mut();
                screen.set_scrollback(screen.scrollback().saturating_add_signed(lines));
                cx.notify();
            }))
            .on_hover(cx.listener(move |_, hovered: &bool, _, cx| {
                if !*hovered && set_hovered_link(None) {
                    cx.notify();
                }
            }));
        let fg = self.fg();
        let bg = self.bg();
        let selection = self.terminal_state.selections.get(&id);
        let selected = |pos| selection.is_some_and(|s| (s.start..s.end).contains(&absolute(pos)));
        let mod_held = window.modifiers().control || window.modifiers().platform;
        let hovered_cells = hovered_link_cells(id, screen.scrollback(), mod_held);
        let link_hovered = !hovered_cells.is_empty();
        if link_hovered {
            area = area.cursor_pointer();
        }
        let hovered_cell =
            |pos: CellPosition| !hovered_cells.is_empty() && hovered_cells.contains(&pos);
        let masks = broadcast::enabled(cx).then(|| terminal_masks(screen));
        let hidden = |r: u16, c: u16| {
            masks.as_ref().is_some_and(|m| {
                let (height, width) = screen.size();
                c < width && r < height && m[usize::from(r) * usize::from(width) + usize::from(c)]
            })
        };
        for r in 0..rows {
            let mut line = row().flex_none().h(px(cell_height)).whitespace_nowrap();
            let mut next = 0;
            while next < cols {
                let start = next;
                let Some(cell) = screen.cell(r, start) else {
                    break;
                };
                let style = |c: &vt100::Cell, column| {
                    (
                        c.fgcolor(),
                        c.bgcolor(),
                        c.bold(),
                        c.dim(),
                        c.italic(),
                        c.underline() || hovered_cell((r, column)),
                        c.inverse(),
                        selected((r, column)),
                        hidden(r, column),
                    )
                };
                let mut text = String::new();
                while next < cols {
                    let Some(current) = screen.cell(r, next) else {
                        break;
                    };
                    if style(current, next) != style(cell, start) {
                        break;
                    }
                    if !current.is_wide_continuation() {
                        if current.contents().is_empty() {
                            text.push(' ');
                        } else {
                            text.push_str(current.contents());
                        }
                    }
                    next += 1;
                }
                let (mut a, mut b) = (color(cell.fgcolor(), fg), color(cell.bgcolor(), bg));
                if cell.inverse() {
                    std::mem::swap(&mut a, &mut b);
                }
                if selected((r, start)) {
                    b = b.blend(if self.state.options.light {
                        rgba(0x387fff44)
                    } else {
                        rgba(0xb4cbff40)
                    });
                }
                if cell.dim() {
                    a = b.blend(a.alpha(0.6));
                }
                if hidden(r, start) {
                    text.clear();
                    b = rgb(0x808080);
                }
                if b == bg && next == cols {
                    text.truncate(text.trim_end().len());
                    if text.is_empty() {
                        break;
                    }
                }
                let underlined = cell.underline() || hovered_cell((r, start));
                line = line.child(
                    div()
                        .flex_none()
                        .w(px((next - start) as f32 * cell_width))
                        .text_color(a)
                        .bg(b)
                        .when(cell.bold(), |s| s.font_weight(FontWeight::BOLD))
                        .when(cell.italic(), |s| s.italic())
                        .when(underlined, |s| s.underline())
                        .child(text),
                );
            }
            area = area.child(line);
        }
        if !screen.hide_cursor() && screen.scrollback() == 0 {
            let (r, c) = screen.cursor_position();
            let focused = active
                && self.focus.is_focused(window)
                && window.is_window_active()
                && !matches!(
                    self.terminal_state.popup,
                    Some(super::context::Popup::Actions { .. })
                );
            let cursor = if self.state.options.light {
                rgb(0x2563eb)
            } else {
                rgb(0xb4cbff)
            };
            if !focused || !self.terminal_state.blink.hidden {
                let cell = screen.cell(r, c);
                let width = if cell.is_some_and(vt100::Cell::is_wide) {
                    cell_width * 2.
                } else {
                    cell_width
                };
                let top = r as f32 * cell_height;
                let cursor_box = div()
                    .absolute()
                    .left(px(c as f32 * cell_width))
                    .top(px(top))
                    .w(px(width))
                    .h(px(cell_height));
                let cursor_box = if focused {
                    let mark = cursor_box.bg(cursor);
                    match t.parser.callbacks().shape {
                        emulator::Shape::Block => mark.text_color(bg).child(
                            cell.filter(|_| !hidden(r, c))
                                .map(|cell| cell.contents().to_owned())
                                .unwrap_or_default(),
                        ),
                        emulator::Shape::Underline => {
                            mark.top(px(top + cell_height - 2.)).h(px(2.))
                        }
                        emulator::Shape::Bar => mark.w(px(2.)),
                    }
                } else {
                    cursor_box.border_1().border_color(cursor)
                };
                area = area.child(cursor_box);
            }
        }
        col()
            .relative()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .child(area)
            .when(outlined, |s| {
                s.child(
                    div()
                        .absolute()
                        .inset(px(1.))
                        .rounded(px(4.))
                        .border_2()
                        .border_color(rgba(0x346bf180)),
                )
            })
            .when(history > 0, |s| {
                let offset = screen.scrollback();
                let fraction = f32::from(rows) / (history as f32 + f32::from(rows));
                let progress = 1. - offset as f32 / history as f32;
                let scale = history as f32 / ((1. - fraction) * f32::from(rows) * cell_height);
                s.child(
                    div()
                        .absolute()
                        .top(px(4.))
                        .bottom(px(4.))
                        .right_0()
                        .w(px(7.))
                        .child(
                            div()
                                .absolute()
                                .top(relative(progress * (1. - fraction)))
                                .h(relative(fraction))
                                .w_full()
                                // Keep the thumb narrow while accepting a drag
                                // on the track just inside the resize border.
                                .child(
                                    div()
                                        .absolute()
                                        .right(px(2.))
                                        .w(px(4.))
                                        .h_full()
                                        .rounded(px(3.))
                                        .bg(rgba(0x99999999))
                                        .hover(|s| s.bg(rgba(0xaaaaaacc))),
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                                        window.prevent_default();
                                        this.terminal_state.scroll_drag = Some(ScrollDrag {
                                            id,
                                            start: e.position.y,
                                            offset,
                                            scale,
                                        });
                                        cx.stop_propagation();
                                    }),
                                ),
                        ),
                )
            })
            .children(self.terminal_find_bar(t, cx))
    }
}

fn logical_line(screen: &vt100::Screen, row: u16) -> (u16, u16) {
    let mut first = row;
    while first > 0 && screen.row_wrapped(first - 1) {
        first -= 1;
    }
    let mut last = row;
    while last + 1 < screen.size().0 && screen.row_wrapped(last) {
        last += 1;
    }
    (first, last)
}

fn line_end(screen: &vt100::Screen, row: u16) -> u16 {
    (0..screen.size().1)
        .rev()
        .find(|&col| {
            screen.cell(row, col).is_some_and(|cell| {
                cell.is_wide_continuation() || !cell.contents().trim().is_empty()
            })
        })
        .map_or(0, |col| col + 1)
}

fn selection_bounds(
    screen: &vt100::Screen,
    (row, col): CellPosition,
    whole_line: bool,
) -> (CellPosition, CellPosition) {
    let (first, last) = logical_line(screen, row);
    let cols = screen.size().1;
    if whole_line {
        return ((first, 0), (last, line_end(screen, last)));
    }
    // Keep paths, dots and dashes together, including across soft wraps.
    // A separator under the pointer is itself a one-character selection.
    let class = |(r, c)| {
        let cell = screen.cell(r, c)?;
        if cell.is_wide_continuation() {
            return Some(false);
        }
        let ch = cell.contents().chars().next()?;
        if "()[]{}<>;:,|\"'\x60".contains(ch) {
            None
        } else {
            Some(ch.is_whitespace())
        }
    };
    let Some(kind) = class((row, col)) else {
        let width = u16::from(screen.cell(row, col).is_some_and(|c| c.has_contents()));
        return ((row, col), (row, col + width));
    };
    let mut start = (row, col);
    let mut end = (row, col + 1);
    while start != (first, 0) {
        let prev = if start.1 == 0 {
            (start.0 - 1, cols - 1)
        } else {
            (start.0, start.1 - 1)
        };
        if class(prev) != Some(kind) {
            break;
        }
        start = prev;
    }
    while end != (last, cols) {
        let next = if end.1 == cols { (end.0 + 1, 0) } else { end };
        if class(next) != Some(kind) {
            break;
        }
        end = (next.0, next.1 + 1);
    }
    (start, end)
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum TerminalLink {
    Url(String),
    Path {
        path: String,
        line: Option<usize>,
        col: Option<usize>,
    },
}

fn trim_closing_delimiters(raw: &str, is_path: bool) -> &str {
    fn trim_punct(value: &str, is_path: bool) -> &str {
        if is_path {
            value.trim_end_matches(['.', ',', ';', ':', '!', '?'])
        } else {
            value.trim_end_matches(['.', ',', ';', '!', '?'])
        }
    }
    let mut output = trim_punct(raw, is_path);
    for (open, close) in [('(', ')'), ('[', ']'), ('{', '}')] {
        while output.ends_with(close) {
            let opens = output.matches(open).count();
            let closes = output.matches(close).count();
            if opens >= closes {
                break;
            }
            output = &output[..output.len() - close.len_utf8()];
        }
    }
    trim_punct(output, is_path)
}

fn split_file_path_position(raw: &str) -> (&str, Option<usize>, Option<usize>) {
    let parse_pos = |s: &str| {
        (!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
            .then(|| s.parse::<usize>().ok())
            .flatten()
            .filter(|&n| n > 0)
    };
    let Some((left, last)) = raw.rsplit_once(':') else {
        return (raw, None, None);
    };
    let Some(first_num) = parse_pos(last) else {
        return (raw, None, None);
    };
    if left.is_empty() {
        return (raw, None, None);
    }
    if let Some((base, mid)) = left.rsplit_once(':')
        && let Some(line_num) = parse_pos(mid)
        && !base.is_empty()
    {
        return (base, Some(line_num), Some(first_num));
    }
    (left, Some(first_num), None)
}

fn looks_like_file_path(path: &str, line: Option<usize>) -> bool {
    if path.is_empty()
        || path.contains("://")
        || path.bytes().any(|b| b == 0 || b < 0x20)
        || matches!(path, "/" | "~/" | "./" | "../" | "." | "..")
    {
        return false;
    }
    let segments: Vec<&str> = path
        .split(['/', '\\'])
        .filter(|s| !s.is_empty() && *s != "." && *s != "..")
        .collect();
    if segments.is_empty() {
        return false;
    }
    if line.is_none()
        && segments
            .iter()
            .all(|s| s.bytes().all(|b| b.is_ascii_digit()))
    {
        return false;
    }
    true
}

fn extract_terminal_links(line: &str) -> Vec<(usize, usize, TerminalLink)> {
    static URL_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"(?i)https?://[^\s"'`<>]+"#).unwrap());
    static PATH_RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r#"(?:~/|\.{1,2}/|/|[A-Za-z]:[\\/]|\\\\)[^\s"'`<>]+|[A-Za-z0-9._-]+(?:/[A-Za-z0-9._-]+)+(?::\d+){0,2}|[A-Za-z0-9._-]+\.[A-Za-z0-9]+(?::\d+){1,2}"#,
        )
        .unwrap()
    });
    let mut matches: Vec<(usize, usize, TerminalLink)> = Vec::new();
    for m in URL_RE.find_iter(line) {
        let trimmed = trim_closing_delimiters(m.as_str(), false);
        if trimmed.is_empty() {
            continue;
        }
        let start = m.start();
        let end = start + trimmed.len();
        if matches.iter().any(|(s, e, _)| *s < end && start < *e) {
            continue;
        }
        matches.push((start, end, TerminalLink::Url(trimmed.to_owned())));
    }
    for m in PATH_RE.find_iter(line) {
        let trimmed = trim_closing_delimiters(m.as_str(), true);
        if trimmed.is_empty() || URL_RE.is_match(trimmed) {
            continue;
        }
        let start = m.start();
        let end = start + trimmed.len();
        if matches.iter().any(|(s, e, _)| *s < end && start < *e) {
            continue;
        }
        let (path, line_num, col_num) = split_file_path_position(trimmed);
        if !looks_like_file_path(path, line_num) {
            continue;
        }
        matches.push((
            start,
            end,
            TerminalLink::Path {
                path: path.to_owned(),
                line: line_num,
                col: col_num,
            },
        ));
    }
    matches.sort_by_key(|(start, _, _)| *start);
    matches
}

// VT cells, UTF-8 bytes and styled runs need not line up. Reassemble a
// logical line before looking for a link or a value to hide, including
// soft wraps, empty cells and both halves of a wide character.
#[derive(Default)]
pub(super) struct TerminalLine {
    pub(super) text: String,
    ends: Vec<usize>,
}

impl TerminalLine {
    pub(super) fn read(
        &mut self,
        screen: &vt100::Screen,
        first: u16,
        last: u16,
        cols: u16,
    ) -> Option<()> {
        self.text.clear();
        self.ends.clear();
        for r in first..=last {
            for c in 0..cols {
                let cell = screen.cell(r, c)?;
                if !cell.is_wide_continuation() {
                    if cell.contents().is_empty() {
                        self.text.push(' ');
                    } else {
                        self.text.push_str(cell.contents());
                    }
                }
                self.ends.push(self.text.len());
            }
        }
        Some(())
    }

    pub(super) fn cells(&self, bytes: std::ops::Range<usize>) -> std::ops::Range<usize> {
        let start = self.ends.partition_point(|end| *end <= bytes.start);
        let last = self.ends.partition_point(|end| *end < bytes.end);
        let end = self.ends.get(last).map_or(self.ends.len(), |end| {
            self.ends.partition_point(|e| e <= end)
        });
        start..end
    }
}

fn terminal_masks(screen: &vt100::Screen) -> Vec<bool> {
    let (rows, cols) = screen.size();
    let mut hidden = vec![false; usize::from(rows) * usize::from(cols)];
    let mut line = TerminalLine::default();
    let mut first = 0;
    for last in 0..rows {
        if last + 1 < rows && screen.row_wrapped(last) {
            continue;
        }
        if line.read(screen, first, last, cols).is_some() {
            let base = usize::from(first) * usize::from(cols);
            for bytes in broadcast::sensitive(&line.text) {
                let cells = line.cells(bytes);
                hidden[base + cells.start..base + cells.end].fill(true);
            }
        }
        first = last + 1;
    }
    hidden
}

fn terminal_link(
    screen: &vt100::Screen,
    (row, col): CellPosition,
    cols: u16,
) -> Option<(TerminalLink, Vec<CellPosition>)> {
    if cols == 0 {
        return None;
    }
    let (first, last) = logical_line(screen, row);
    let mut line = TerminalLine::default();
    line.read(screen, first, last, cols)?;
    let target = usize::from(row - first) * usize::from(cols) + usize::from(col.min(cols - 1));
    let (start, end, link) = extract_terminal_links(&line.text)
        .into_iter()
        .find(|(start, end, _)| line.cells(*start..*end).contains(&target))?;
    let cells = line
        .cells(start..end)
        .map(|i| {
            (
                first + (i / usize::from(cols)) as u16,
                (i % usize::from(cols)) as u16,
            )
        })
        .collect();
    Some((link, cells))
}

fn infer_home(cwd: Option<&Path>) -> Option<PathBuf> {
    if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(home));
    }
    let cwd = cwd?.to_str()?;
    for prefix in ["/home/", "/Users/"] {
        if let Some(rest) = cwd.strip_prefix(prefix)
            && let Some(user) = rest.split('/').next().filter(|u| !u.is_empty())
        {
            return Some(PathBuf::from(format!("{prefix}{user}")));
        }
    }
    None
}

fn normalize_path(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(out.components().next_back(), Some(Component::Normal(_))) {
                    out.pop();
                } else if !path.is_absolute() {
                    out.push(component);
                }
            }
            other => out.push(other),
        }
    }
    out
}

fn resolve_terminal_path(raw: &str, cwd: Option<&Path>) -> Option<PathBuf> {
    let expanded = if let Some(rest) = raw.strip_prefix("~/") {
        infer_home(cwd)?.join(rest)
    } else {
        PathBuf::from(raw)
    };
    let normalized = normalize_path(&expanded);
    if normalized.as_os_str().is_empty() {
        return None;
    }
    if normalized.is_absolute() {
        if let Some(cwd) = cwd {
            if let Ok(rel) = normalized.strip_prefix(cwd)
                && !rel.as_os_str().is_empty()
            {
                return Some(rel.to_path_buf());
            }
            if let (Ok(canon_file), Ok(canon_cwd)) = (normalized.canonicalize(), cwd.canonicalize())
                && let Ok(rel) = canon_file.strip_prefix(&canon_cwd)
                && !rel.as_os_str().is_empty()
            {
                return Some(rel.to_path_buf());
            }
        }
        return Some(normalized);
    }
    if normalized
        .components()
        .any(|c| matches!(c, Component::ParentDir))
    {
        let joined = normalize_path(&cwd?.join(&normalized));
        if let Some(cwd) = cwd
            && let Ok(rel) = joined.strip_prefix(cwd)
            && !rel.as_os_str().is_empty()
        {
            return Some(rel.to_path_buf());
        }
        return Some(joined);
    }
    Some(normalized)
}

impl Workspace {
    fn open_terminal_path(
        &mut self,
        raw: &str,
        line: Option<usize>,
        col: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let cwd = self.current().map(|t| t.cwd.clone());
        let Some(path) = resolve_terminal_path(raw, cwd.as_deref()) else {
            return;
        };
        if self.files.is_empty() {
            self.workspace(WorkspaceAction::Files(String::new()));
        }
        if let Some(line) = line {
            self.act(Act::Jump(path.clone(), line), window, cx);
            if let Some(col) = col.filter(|&c| c > 1)
                && let Some(doc) = self
                    .selected
                    .and_then(|id| self.docs.get(&id))
                    .filter(|doc| doc.path == path)
            {
                let text = doc.editor.read(cx).value();
                let row = line.saturating_sub(1).min(text.matches('\n').count());
                let line_start: usize = text.split_inclusive('\n').take(row).map(str::len).sum();
                let line_str = text[line_start..]
                    .split(['\n', '\r'])
                    .next()
                    .unwrap_or_default();
                let col_bytes: usize = line_str
                    .chars()
                    .take(col.saturating_sub(1))
                    .map(char::len_utf8)
                    .sum();
                let offset = line_start + col_bytes;
                doc.editor.update(cx, |s, cx| {
                    s.set_selected_range(offset..offset, cx);
                });
            }
        } else {
            self.choose_file(path, false, cx);
        }
        cx.notify();
    }
}
