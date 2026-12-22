use super::*;
mod context;
mod emulator;
mod input;
mod screen;
mod search;
mod tabs;
use screen::{CellPosition, Metrics};

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
struct SavedTerminalLayout {
    #[serde(default)]
    height: Option<f32>,
    #[serde(default)]
    threads: HashMap<Id, SavedThreadTerminals>,
}

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
struct SavedThreadTerminals {
    #[serde(default)]
    open: bool,
    #[serde(default)]
    active: Option<Id>,
    #[serde(default)]
    tabs: Vec<SavedTerminalTab>,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct SavedTerminalTab {
    id: Id,
    number: usize,
    group: Id,
    #[serde(default)]
    stacked: bool,
    #[serde(default)]
    in_panel: bool,
    rows: u16,
    cols: u16,
}

static SAVED_LAYOUT: std::sync::OnceLock<std::sync::Mutex<Option<(PathBuf, SavedTerminalLayout)>>> =
    std::sync::OnceLock::new();

fn read_terminal_layout(path: &std::path::Path) -> SavedTerminalLayout {
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn write_terminal_layout(path: &std::path::Path, layout: &SavedTerminalLayout) {
    let tmp = path.with_extension(format!("{}.tmp", Id::new_v4()));
    if let Ok(bytes) = serde_json::to_vec(layout)
        && (std::fs::write(&tmp, bytes).is_err() || std::fs::rename(&tmp, path).is_err())
    {
        let _ = std::fs::remove_file(tmp);
    }
}

fn ensure_terminal_layout(dir: Option<&std::path::Path>) -> SavedTerminalLayout {
    let cache = SAVED_LAYOUT.get_or_init(|| std::sync::Mutex::new(None));
    let Ok(mut guard) = cache.lock() else {
        return SavedTerminalLayout::default();
    };
    if let Some(dir) = dir {
        let path = dir.join("terminal-layout.json");
        if guard.as_ref().is_none_or(|(p, _)| p != &path) {
            let layout = read_terminal_layout(&path);
            *guard = Some((path, layout.clone()));
            return layout;
        }
        return guard.as_ref().unwrap().1.clone();
    }
    if let Some((_, layout)) = guard.as_ref() {
        return layout.clone();
    }
    if let Some(home) = std::env::var_os("G3_HOME").map(PathBuf::from) {
        let path = home.join("terminal-layout.json");
        let layout = read_terminal_layout(&path);
        *guard = Some((path, layout.clone()));
        return layout;
    }
    SavedTerminalLayout::default()
}

fn store_terminal_layout(dir: &std::path::Path, layout: &SavedTerminalLayout) {
    let path = dir.join("terminal-layout.json");
    let cache = SAVED_LAYOUT.get_or_init(|| std::sync::Mutex::new(None));
    if let Ok(mut guard) = cache.lock() {
        if guard
            .as_ref()
            .is_some_and(|(p, prev)| p == &path && prev == layout)
        {
            return;
        }
        *guard = Some((path.clone(), layout.clone()));
    }
    write_terminal_layout(&path, layout);
}

#[derive(Default)]
pub(super) struct TerminalState {
    pub(super) empty_drawer: Option<Id>,
    pub(super) height: Option<f32>,
    pub(super) resizing: bool,
    pub(super) drag_offset: f32,
    pub(super) scroll_drag: Option<screen::ScrollDrag>,
    pub(super) selecting: bool,
    selection_anchor: (CellPosition, CellPosition),
    selections: HashMap<Id, Selection>,
    mouse_down: Option<(Id, MouseButton)>,
    mouse_cell: Option<(Id, CellPosition)>,
    popup: Option<context::Popup>,
    menu_focus: Option<FrameFocus>,
    tab_focus: Option<tabs::TabFocus>,
    hovered_tab: Option<Id>,
    blink: emulator::Blink,
    last_active: HashMap<Id, Id>,
    drawer: Option<Id>,
    side: Option<Id>,
    layout_loaded: bool,
    tracked_thread: Option<Id>,
    restored_thread: Option<Id>,
    saved_layout: SavedTerminalLayout,
    was_resizing: bool,
    save_height_task: Option<Task<()>>,
}

impl TerminalState {
    pub(super) fn popup_open(&self) -> bool {
        self.popup.is_some()
    }
}

// Row numbers include scrollback, so typing and scrolling preserve the
// selected range even when its first or last row leaves the viewport.
#[derive(Clone, Copy)]
struct Selection {
    start: CellPosition,
    end: CellPosition,
    alternate: bool,
}

struct FrameFocus {
    id: Id,
    handle: FocusHandle,
    outlined: bool,
}

type TerminalGroup = (Id, Vec<(usize, Id)>, bool);
const MAX_SPLIT: usize = 4;
const SCROLLBACK_ROWS: usize = 5000;
#[derive(Clone, Copy, PartialEq, Eq)]
struct CellStyle {
    fg: vt100::Color,
    bg: vt100::Color,
    bold: bool,
    dim: bool,
    italic: bool,
    underline: bool,
    inverse: bool,
}

impl CellStyle {
    fn plain() -> Self {
        Self {
            fg: vt100::Color::Default,
            bg: vt100::Color::Default,
            bold: false,
            dim: false,
            italic: false,
            underline: false,
            inverse: false,
        }
    }

    fn of(cell: &vt100::Cell) -> Self {
        Self {
            fg: cell.fgcolor(),
            bg: cell.bgcolor(),
            bold: cell.bold(),
            dim: cell.dim(),
            italic: cell.italic(),
            underline: cell.underline(),
            inverse: cell.inverse(),
        }
    }

    fn write_sgr(self, out: &mut Vec<u8>) {
        use std::io::Write;
        out.extend_from_slice(b"\x1b[0");
        if self.bold {
            out.extend_from_slice(b";1");
        }
        if self.dim {
            out.extend_from_slice(b";2");
        }
        if self.italic {
            out.extend_from_slice(b";3");
        }
        if self.underline {
            out.extend_from_slice(b";4");
        }
        if self.inverse {
            out.extend_from_slice(b";7");
        }
        match self.fg {
            vt100::Color::Default => {}
            vt100::Color::Idx(i @ 0..=7) => {
                let _ = write!(out, ";{}", 30 + i);
            }
            vt100::Color::Idx(i @ 8..=15) => {
                let _ = write!(out, ";{}", 90 + (i - 8));
            }
            vt100::Color::Idx(i) => {
                let _ = write!(out, ";38;5;{i}");
            }
            vt100::Color::Rgb(r, g, b) => {
                let _ = write!(out, ";38;2;{r};{g};{b}");
            }
        }
        match self.bg {
            vt100::Color::Default => {}
            vt100::Color::Idx(i @ 0..=7) => {
                let _ = write!(out, ";{}", 40 + i);
            }
            vt100::Color::Idx(i @ 8..=15) => {
                let _ = write!(out, ";{}", 100 + (i - 8));
            }
            vt100::Color::Idx(i) => {
                let _ = write!(out, ";48;5;{i}");
            }
            vt100::Color::Rgb(r, g, b) => {
                let _ = write!(out, ";48;2;{r};{g};{b}");
            }
        }
        out.push(b'm');
    }
}

fn parser_history_rows(parser: &mut vt100::Parser) -> usize {
    let screen = parser.screen_mut();
    let saved = screen.scrollback();
    screen.set_scrollback(usize::MAX);
    let rows = screen.scrollback();
    screen.set_scrollback(saved);
    rows
}

fn emit_row_slice(
    screen: &vt100::Screen,
    row: u16,
    from: u16,
    to: u16,
    current_style: &mut CellStyle,
    out: &mut Vec<u8>,
) {
    for col in from..to {
        let Some(cell) = screen.cell(row, col) else {
            break;
        };
        if cell.is_wide_continuation() {
            continue;
        }
        let style = CellStyle::of(cell);
        if style != *current_style {
            style.write_sgr(out);
            *current_style = style;
        }
        if cell.contents().is_empty() {
            out.push(b' ');
        } else {
            out.extend_from_slice(cell.contents().as_bytes());
        }
    }
}

fn row_content_end(screen: &vt100::Screen, row: u16, width: u16) -> u16 {
    let plain = CellStyle::plain();
    for col in (0..width).rev() {
        if let Some(cell) = screen.cell(row, col)
            && (cell.is_wide_continuation()
                || !cell.contents().is_empty()
                || CellStyle::of(cell) != plain)
        {
            return col + 1;
        }
    }
    0
}

pub(super) struct Console {
    pub id: Id,
    pub thread: Id,
    pub process: Option<String>,
    pub parser: vt100::Parser<emulator::Modes>,
    pub end: u64,
    find: Option<search::TerminalFind>,
    wheel_remainder: f64,
    number: usize,
    pub(super) group: Id,
    stacked: bool,
    pub(super) in_panel: bool,
    reattached: bool,
    created_at: std::time::Instant,
}
impl Console {
    fn history_rows(&mut self) -> usize {
        let screen = self.parser.screen_mut();
        let offset = screen.scrollback();
        screen.set_scrollback(usize::MAX);
        let rows = screen.scrollback();
        screen.set_scrollback(offset);
        rows
    }

    pub fn new(id: Id, thread: Id, existing: &[Self]) -> Self {
        let layout = ensure_terminal_layout(None);
        let saved_thread = layout.threads.get(&thread);
        let saved_tab = saved_thread.and_then(|t| t.tabs.iter().find(|tab| tab.id == id));
        let mut used: HashSet<usize> = existing
            .iter()
            .filter(|t| t.thread == thread)
            .map(|t| t.number)
            .collect();
        let (number, rows, cols, group, stacked, in_panel, reattached) =
            if let Some(tab) = saved_tab {
                let number = if tab.number > 0 && !used.contains(&tab.number) {
                    tab.number
                } else {
                    (1..).find(|n| !used.contains(n)).unwrap()
                };
                (
                    number,
                    tab.rows.clamp(2, 500),
                    tab.cols.clamp(2, 1000),
                    tab.group,
                    tab.stacked,
                    tab.in_panel,
                    true,
                )
            } else {
                if let Some(st) = saved_thread {
                    for tab in &st.tabs {
                        if tab.number > 0 {
                            used.insert(tab.number);
                        }
                    }
                }
                let number = (1..).find(|n| !used.contains(n)).unwrap();
                (number, 13, 80, id, false, false, false)
            };
        Self {
            id,
            thread,
            number,
            process: None,
            parser: vt100::Parser::new_with_callbacks(
                rows,
                cols,
                SCROLLBACK_ROWS,
                Default::default(),
            ),
            end: 0,
            find: None,
            wheel_remainder: 0.,
            group,
            stacked,
            in_panel,
            reattached,
            created_at: std::time::Instant::now(),
        }
    }

    // vt100 truncates rows on set_size. Rebuild both scrollback and viewport
    // logical lines cell-by-cell on primary screen so resizing horizontally
    // never chops output regardless of cursor position or trailing text.
    fn resize(&mut self, rows: u16, cols: u16) {
        let rows = rows.max(1);
        let cols = cols.max(1);
        let (height, width) = self.parser.screen().size();
        if height == rows && width == cols {
            return;
        }
        if self.end == 0 || self.parser.screen().alternate_screen() {
            self.parser.screen_mut().set_size(rows, cols);
            return;
        }
        let screen = self.parser.screen_mut();
        let saved_scrollback = screen.scrollback();
        screen.set_scrollback(0);
        let (cursor_row, cursor_col) = screen.cursor_position();
        let hide_cursor = screen.hide_cursor();
        let input_mode = screen.input_mode_formatted();
        let live_attrs = screen.attributes_formatted();
        let last_non_empty = (0..height)
            .rev()
            .find(|&r| row_content_end(screen, r, width) > 0)
            .unwrap_or(0);
        let last_row = cursor_row.max(last_non_empty).min(height.saturating_sub(1));

        let mut expanded = vt100::Parser::new(rows, cols, SCROLLBACK_ROWS);
        let mut buf = Vec::with_capacity(4096);
        let mut current_style = CellStyle::plain();

        // 1. Replay all scrollback rows from oldest to newest.
        screen.set_scrollback(usize::MAX);
        let mut remaining = screen.scrollback();
        while remaining > 0 {
            let count = remaining.min(usize::from(height));
            for r in 0..count as u16 {
                let wrapped = screen.row_wrapped(r);
                let mut limit = if wrapped {
                    width
                } else {
                    row_content_end(screen, r, width)
                };
                if wrapped && width > 0 {
                    let last_empty = screen.cell(r, width - 1).is_some_and(|c| {
                        c.contents().is_empty() && CellStyle::of(c) == CellStyle::plain()
                    });
                    let next_wide = if usize::from(r + 1) < count {
                        screen.cell(r + 1, 0).is_some_and(vt100::Cell::is_wide)
                    } else {
                        false
                    };
                    if last_empty && next_wide {
                        limit = width - 1;
                    }
                }
                emit_row_slice(screen, r, 0, limit, &mut current_style, &mut buf);
                if !wrapped {
                    if current_style != CellStyle::plain() {
                        buf.extend_from_slice(b"\x1b[0m");
                        current_style = CellStyle::plain();
                    }
                    buf.extend_from_slice(b"\r\n");
                }
            }
            expanded.process(&buf);
            buf.clear();
            remaining -= count;
            screen.set_scrollback(remaining);
        }

        // 2. Replay live viewport rows 0..=last_row, capturing exact reflowed cursor position.
        screen.set_scrollback(0);
        let mut abs_cursor = None;
        let mut has_trailing = false;
        for r in 0..=last_row {
            let wrapped = screen.row_wrapped(r) && r < last_row;
            let mut limit = if wrapped {
                width
            } else {
                row_content_end(screen, r, width)
            };
            if r == cursor_row {
                limit = limit.max(cursor_col.min(width));
            }
            if wrapped && width > 0 {
                let last_empty = screen.cell(r, width - 1).is_some_and(|c| {
                    c.contents().is_empty() && CellStyle::of(c) == CellStyle::plain()
                });
                let next_wide = screen.cell(r + 1, 0).is_some_and(vt100::Cell::is_wide);
                if last_empty && next_wide {
                    limit = width - 1;
                }
            }
            if r == cursor_row {
                let split = cursor_col.min(limit);
                emit_row_slice(screen, r, 0, split, &mut current_style, &mut buf);
                expanded.process(&buf);
                buf.clear();
                let (er, ec) = expanded.screen().cursor_position();
                let hist = parser_history_rows(&mut expanded);
                if split < limit || r < last_row {
                    has_trailing = true;
                }
                let (ar, ac) = if ec >= cols && (split < limit || wrapped) {
                    (hist + usize::from(er) + 1, 0)
                } else {
                    (hist + usize::from(er), ec)
                };
                abs_cursor = Some((ar, ac));
                emit_row_slice(screen, r, split, limit, &mut current_style, &mut buf);
            } else {
                emit_row_slice(screen, r, 0, limit, &mut current_style, &mut buf);
            }
            if !wrapped && r < last_row {
                if current_style != CellStyle::plain() {
                    buf.extend_from_slice(b"\x1b[0m");
                    current_style = CellStyle::plain();
                }
                buf.extend_from_slice(b"\r\n");
            }
        }
        expanded.process(&buf);
        buf.clear();

        // 3. Restore cursor coordinates, attributes, input modes, and scrollback offset.
        if has_trailing && let Some((abs_row, abs_col)) = abs_cursor {
            let final_history = parser_history_rows(&mut expanded);
            let target_row = abs_row
                .saturating_sub(final_history)
                .min(usize::from(rows - 1)) as u16;
            let target_col = abs_col.min(cols.saturating_sub(1));
            let cup = format!("\x1b[{};{}H", target_row + 1, target_col + 1);
            expanded.process(cup.as_bytes());
        }
        expanded.process(&input_mode);
        expanded.process(&live_attrs);
        if hide_cursor {
            expanded.process(b"\x1b[?25l");
        }
        expanded.screen_mut().set_scrollback(saved_scrollback);
        std::mem::swap(expanded.screen_mut(), screen);
    }
}
fn color(c: vt100::Color, default: Rgba) -> Rgba {
    match c {
        vt100::Color::Default => default,
        vt100::Color::Rgb(r, g, b) => rgb(u32::from_be_bytes([0, r, g, b])),
        vt100::Color::Idx(i @ 0..16) => rgb([
            0x000000, 0xcd3131, 0x0dbc79, 0xe5e510, 0x2472c8, 0xbc3fbc, 0x11a8cd, 0xe5e5e5,
            0x666666, 0xf14c4c, 0x23d18b, 0xf5f543, 0x3b8eea, 0xd670d6, 0x29b8db, 0xe5e5e5,
        ][i as usize]),
        vt100::Color::Idx(i @ 16..232) => {
            let v = i - 16;
            let part = |n: u8| if n == 0 { 0 } else { 55 + n * 40 };
            rgb(u32::from_be_bytes([
                0,
                part(v / 36),
                part(v / 6 % 6),
                part(v % 6),
            ]))
        }
        vt100::Color::Idx(i) => rgb((8 + (i - 232) as u32 * 10) * 0x010101),
    }
}
impl Workspace {
    pub(in crate::ui) fn sync_terminal_layout(&mut self) {
        let dir = self
            .client
            .recovery_dir
            .parent()
            .map(std::path::Path::to_path_buf);
        if !self.terminal_state.layout_loaded
            && let Some(dir) = &dir
        {
            let layout = ensure_terminal_layout(Some(dir));
            if self.terminal_state.height.is_none() {
                self.terminal_state.height = layout.height.map(|h| h.clamp(180., 2000.));
            }
            self.terminal_state.saved_layout = layout;
            self.terminal_state.layout_loaded = true;
        }
        if self.selected != self.terminal_state.tracked_thread {
            self.terminal_state.tracked_thread = self.selected;
            self.terminal_state.restored_thread = None;
        }
        if let Some(thread) = self.selected {
            self.sort_thread_consoles(thread);
            if self.terminal_state.restored_thread != Some(thread) {
                let has_drawer = self
                    .consoles
                    .iter()
                    .any(|c| c.thread == thread && !c.in_panel);
                if has_drawer {
                    self.terminal_state.restored_thread = Some(thread);
                    let saved = self.terminal_state.saved_layout.threads.get(&thread);
                    if saved.is_some_and(|s| s.open)
                        && !self.terminal_in_panel()
                        && self.console.is_none()
                    {
                        let active = saved
                            .and_then(|s| s.active)
                            .filter(|id| {
                                self.consoles
                                    .iter()
                                    .any(|c| c.id == *id && c.thread == thread && !c.in_panel)
                            })
                            .or_else(|| {
                                self.consoles
                                    .iter()
                                    .find(|c| c.thread == thread && !c.in_panel)
                                    .map(|c| c.id)
                            });
                        self.console = active;
                        if let Some(id) = active {
                            self.terminal_state.last_active.insert(thread, id);
                        }
                    }
                } else if self.console.is_some() {
                    self.terminal_state.restored_thread = Some(thread);
                }
            }
        }
        if !self.terminal_state.resizing {
            let can_save_thread = self.selected.is_some_and(|thread| {
                self.terminal_state.restored_thread == Some(thread)
                    || self.consoles.iter().any(|c| c.thread == thread)
            });
            if can_save_thread || self.terminal_state.was_resizing {
                self.persist_terminal_layout();
            }
        }
        self.terminal_state.was_resizing = self.terminal_state.resizing;
    }

    fn sort_thread_consoles(&mut self, thread: Id) {
        let positions: Vec<usize> = self
            .consoles
            .iter()
            .enumerate()
            .filter_map(|(i, c)| (c.thread == thread).then_some(i))
            .collect();
        if positions.len() < 2 {
            return;
        }
        let saved_order: Vec<Id> = self
            .terminal_state
            .saved_layout
            .threads
            .get(&thread)
            .map(|s| s.tabs.iter().map(|t| t.id).collect())
            .unwrap_or_default();
        let mut sorted_indices = positions.clone();
        sorted_indices.sort_by(|&a, &b| {
            let ca = &self.consoles[a];
            let cb = &self.consoles[b];
            let pa = saved_order
                .iter()
                .position(|id| *id == ca.id)
                .unwrap_or(usize::MAX);
            let pb = saved_order
                .iter()
                .position(|id| *id == cb.id)
                .unwrap_or(usize::MAX);
            pa.cmp(&pb)
                .then_with(|| ca.number.cmp(&cb.number))
                .then_with(|| ca.id.as_bytes().cmp(cb.id.as_bytes()))
        });
        if sorted_indices == positions {
            return;
        }
        let mut slots: Vec<Option<Console>> = self.consoles.drain(..).map(Some).collect();
        let mut ordered = Vec::with_capacity(positions.len());
        for idx in sorted_indices {
            if let Some(c) = slots[idx].take() {
                ordered.push(c);
            }
        }
        let mut iter = ordered.into_iter();
        for pos in positions {
            slots[pos] = iter.next();
        }
        self.consoles = slots.into_iter().flatten().collect();
    }

    fn persist_terminal_layout(&mut self) {
        let Some(dir) = self
            .client
            .recovery_dir
            .parent()
            .map(std::path::Path::to_path_buf)
        else {
            return;
        };
        let mut layout = self.terminal_state.saved_layout.clone();
        if let Some(height) = self.terminal_state.height {
            layout.height = Some(height.round());
        }
        if let Some(thread) = self.selected {
            let has_consoles = self.consoles.iter().any(|c| c.thread == thread);
            if has_consoles || self.terminal_state.restored_thread == Some(thread) {
                let drawer_active = if self.terminal_in_panel() {
                    self.terminal_state.drawer
                } else {
                    self.console.filter(|id| {
                        self.consoles
                            .iter()
                            .any(|c| c.id == *id && c.thread == thread && !c.in_panel)
                    })
                };
                if let Some(id) = drawer_active {
                    self.terminal_state.last_active.insert(thread, id);
                }
                let tabs: Vec<SavedTerminalTab> = self
                    .consoles
                    .iter()
                    .filter(|c| c.thread == thread)
                    .map(|c| {
                        let (rows, cols) = c.parser.screen().size();
                        SavedTerminalTab {
                            id: c.id,
                            number: c.number,
                            group: c.group,
                            stacked: c.stacked,
                            in_panel: c.in_panel,
                            rows,
                            cols,
                        }
                    })
                    .collect();
                let active = drawer_active.or_else(|| {
                    self.terminal_state
                        .last_active
                        .get(&thread)
                        .copied()
                        .filter(|id| tabs.iter().any(|t| t.id == *id && !t.in_panel))
                });
                if tabs.is_empty() {
                    layout.threads.remove(&thread);
                } else {
                    layout.threads.insert(
                        thread,
                        SavedThreadTerminals {
                            open: drawer_active.is_some(),
                            active,
                            tabs,
                        },
                    );
                }
            }
        }
        if self.loaded {
            layout
                .threads
                .retain(|id, _| self.state.threads.iter().any(|t| t.id == *id));
        }
        if layout != self.terminal_state.saved_layout {
            self.terminal_state.saved_layout = layout.clone();
            store_terminal_layout(&dir, &layout);
        }
    }

    pub(super) fn terminal_label(&self, id: Id, index: usize) -> String {
        self.consoles
            .iter()
            .find(|c| c.id == id)
            .map(|term| {
                term.process
                    .clone()
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| format!("Terminal {}", term.number))
            })
            .unwrap_or_else(|| format!("Terminal {}", index + 1))
    }

    pub(super) fn terminal_closed(&mut self, id: Id, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.consoles.iter().position(|t| t.id == id) else {
            return;
        };
        let closed = self.consoles.remove(index);
        self.terminal_state.selections.remove(&id);
        let closed_thread = closed.thread;
        let side = closed.in_panel && Some(closed.thread) == self.selected;
        if side && !self.consoles.iter().any(|t| t.group == closed.group) {
            if self.console == Some(id) {
                self.console = None;
                self.terminal_state.popup = None;
            }
            if self.terminal_state.side == Some(id) {
                self.terminal_state.side = None;
            }
            self.close_tab(Panel::TerminalTab(closed.group), window, cx);
            self.persist_terminal_layout();
            return;
        }
        let background = side && !self.terminal_in_panel();
        if self.console != Some(id) && !(background && self.terminal_state.side == Some(id)) {
            if Some(closed_thread) == self.selected {
                self.persist_terminal_layout();
            }
            return;
        }
        // Prefer a sibling in the same split before moving to another tab.
        let (before, after) = self.consoles.split_at(index);
        let neighbors = || after.iter().chain(before.iter().rev());
        let next = neighbors()
            .find(|t| t.group == closed.group)
            .or_else(|| {
                neighbors().find(|t| t.thread == closed.thread && t.in_panel == closed.in_panel)
            })
            .map(|t| t.id);
        if background {
            // A background panel tab must not replace the drawer's shell.
            self.terminal_state.side = next;
        } else {
            self.console = next;
            self.terminal_state.popup = None;
            if next.is_none() && !self.can_use_terminal() && !closed.in_panel {
                self.terminal_state.empty_drawer = Some(closed_thread);
            }
        }
        if !background && self.console.is_none() && self.focus.is_focused(window) {
            self.focus_composer(window, cx);
        }
        if Some(closed_thread) == self.selected {
            self.terminal_state.restored_thread = Some(closed_thread);
            self.persist_terminal_layout();
        }
    }
    pub(super) fn terminal_in_panel(&self) -> bool {
        self.panel == Some(Panel::Terminal)
    }
    pub(super) fn terminal_drawer_visible(&self) -> bool {
        !self.terminal_in_panel()
            && (self.console.is_some()
                || self
                    .selected
                    .is_some_and(|id| self.terminal_state.empty_drawer == Some(id)))
    }
    pub(super) fn can_use_terminal(&self) -> bool {
        use g3_server::transport::pairing::Scope;
        self.has_scope(Scope::TerminalUse) && self.has_scope(Scope::TerminalRead)
    }
    pub(super) fn reveal_terminal(
        &mut self,
        thread: Id,
        id: Id,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(term) = self
            .consoles
            .iter()
            .find(|term| term.thread == thread && term.id == id)
        else {
            return;
        };
        let panel = term.in_panel;
        self.act(Act::Open(thread), window, cx);
        if self.selected != Some(thread) {
            return;
        }
        if panel && !self.terminal_in_panel() {
            self.open_panel(Panel::Terminal);
        }
        if !panel && self.terminal_in_panel() {
            self.hide_panel(window, cx);
        }
        self.console = Some(id);
        self.focus.focus(window, cx);
        cx.notify();
    }
    pub(super) fn next_terminal(&self) -> Option<Id> {
        let in_panel = self.terminal_in_panel();
        self.consoles
            .iter()
            .find(|c| Some(c.thread) == self.selected && c.in_panel == in_panel)
            .map(|c| c.id)
    }

    pub(super) fn leave_side_terminal(&mut self) {
        self.terminal_state.side = self.console;
        self.console = self.terminal_state.drawer.take().filter(|id| {
            self.consoles
                .iter()
                .any(|c| c.id == *id && Some(c.thread) == self.selected && !c.in_panel)
        });
    }
    pub(super) fn show_side_terminal(&mut self) {
        self.terminal_state.drawer = self.console;
        self.console = self
            .consoles
            .iter()
            .filter(|c| Some(c.thread) == self.selected && c.in_panel)
            .max_by_key(|t| self.terminal_state.side == Some(t.id))
            .map(|t| t.id);
    }
    pub(super) fn adjacent_terminal(&self, forward: bool) -> Option<Id> {
        let active = self.console?;
        let in_panel = self.terminal_in_panel();
        let ids = self
            .consoles
            .iter()
            .filter(|c| Some(c.thread) == self.selected && c.in_panel == in_panel)
            .map(|c| c.id)
            .collect::<Vec<_>>();
        let i = ids.iter().position(|&id| id == active)?;
        Some(ids[(i + if forward { 1 } else { ids.len() - 1 }) % ids.len()])
    }
    pub(super) fn terminal_shortcut(
        &mut self,
        k: &Keystroke,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let cmd = if cfg!(target_os = "macos") {
            k.modifiers.platform
        } else {
            k.modifiers.control
        };
        if !cmd || k.modifiers.alt {
            return false;
        }
        match k.key.as_str() {
            "c" => {
                let Some(id) = self.console else { return false };
                if self
                    .terminal_state
                    .selections
                    .get(&id)
                    .is_some_and(|s| s.start != s.end)
                {
                    if let Some(data) = self.terminal_selection() {
                        cx.write_to_clipboard(ClipboardItem::new_string(data.text));
                        if !k.modifiers.shift && !k.modifiers.platform {
                            self.terminal_state.selections.remove(&id);
                        }
                    }
                } else if !k.modifiers.shift && !k.modifiers.platform {
                    // Plain Ctrl+C still interrupts a program. The copy shortcut
                    // must never send CSI-u bytes to a shell without a selection.
                    return false;
                }
            }
            "v" if k.modifiers.shift || k.modifiers.platform => self.paste_terminal(cx),
            _ => return false,
        }
        cx.notify();
        true
    }

    pub(super) fn split_terminal(
        &mut self,
        stacked: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(active) = self.console else { return };
        let Some(group) = self
            .consoles
            .iter()
            .find(|t| t.id == active)
            .map(|t| t.group)
        else {
            return;
        };
        if self.consoles.iter().filter(|t| t.group == group).count() >= MAX_SPLIT {
            return;
        }
        self.toggle_terminal(true, window, cx);
        if self.console == Some(active) {
            return;
        }
        // Creation appends to the workspace list. Tab traversal follows the
        // displayed order, so place a split immediately after its source.
        if let Some(anchor) = self.consoles.iter().position(|t| t.id == active)
            && self
                .consoles
                .last()
                .is_some_and(|t| Some(t.id) == self.console)
        {
            self.consoles[anchor + 1..].rotate_right(1);
        }
        for term in &mut self.consoles {
            if term.group == group || Some(term.id) == self.console {
                term.group = group;
                term.stacked = stacked;
            }
        }
        self.persist_terminal_layout();
        cx.notify();
    }

    pub(super) fn toggle_terminal(
        &mut self,
        new: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_terminal(new, false, window, cx);
    }

    pub(super) fn open_terminal(
        &mut self,
        new: bool,
        stop_on_settle: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(thread) = self.selected else {
            return;
        };
        if !self.has_scope(g3_server::transport::pairing::Scope::TerminalRead) {
            self.temporary_notice("This connection cannot view terminals.".into(), cx);
            return;
        }
        if self.terminal_state.empty_drawer.take() == Some(thread)
            && !new
            && !self.terminal_in_panel()
        {
            self.focus_composer(window, cx);
            return;
        }
        self.terminal_state.selections.clear();
        let in_panel = self.terminal_in_panel();
        if !in_panel && self.near_bottom() {
            self.timeline.scroll_to_bottom();
        }
        if let Some(id) = self.console
            && !new
        {
            self.terminal_state.last_active.insert(thread, id);
            self.terminal_state.restored_thread = Some(thread);
            if in_panel {
                self.hide_panel(window, cx);
            } else {
                self.console = None;
            }
            self.persist_terminal_layout();
            self.focus_composer(window, cx);
            return;
        }
        if !new
            && let Some(t) = self
                .consoles
                .iter()
                .filter(|t| t.thread == thread && t.in_panel == in_panel)
                .max_by_key(|t| self.terminal_state.last_active.get(&thread) == Some(&t.id))
        {
            self.console = Some(t.id);
            self.terminal_state.restored_thread = Some(thread);
            self.persist_terminal_layout();
        } else if !self.can_use_terminal() {
            if in_panel {
                self.hide_panel(window, cx);
            } else if !new {
                self.terminal_state.empty_drawer = Some(thread);
                self.request(Request::Terminals(thread));
            }
            return;
        } else {
            let id = Id::new_v4();
            match self.client.send(Request::Terminal(
                thread,
                id,
                TerminalAction::Open {
                    rows: 13,
                    cols: 80,
                    stop_on_settle,
                },
            )) {
                Ok(key) => {
                    self.opening.insert(key, id);
                    self.console = Some(id);
                    let mut term = Console::new(id, thread, &self.consoles);
                    term.in_panel = in_panel;
                    self.consoles.push(term);
                    self.terminal_state.restored_thread = Some(thread);
                    self.persist_terminal_layout();
                }
                Err(error) => {
                    self.toast = Some(error.to_string());
                    return;
                }
            }
        }
        self.focus.focus(window, cx);
    }
    pub(super) fn write_terminal(&mut self, bytes: Vec<u8>) {
        if !self.can_use_terminal() {
            return;
        }
        if let (Some(t), Some(id)) = (self.selected, self.console) {
            self.request(Request::Terminal(t, id, TerminalAction::Write(bytes)));
        }
    }
    pub(super) fn terminal_key(&mut self, k: &Keystroke, cx: &App) {
        let key = k.key.as_str();
        if key == "insert" && k.modifiers.shift {
            return self.paste_terminal(cx);
        }
        let Some(term) = self
            .consoles
            .iter_mut()
            .find(|t| Some(t.id) == self.console)
        else {
            return;
        };
        let screen = term.parser.screen_mut();
        if k.modifiers.shift
            && !k.modifiers.control
            && !k.modifiers.alt
            && !screen.alternate_screen()
            && matches!(key, "pageup" | "pagedown")
        {
            let offset = screen.scrollback();
            let page = usize::from(screen.size().0);
            screen.set_scrollback(if key == "pageup" {
                offset + page
            } else {
                offset.saturating_sub(page)
            });
            return;
        }
        let value = input::key(k, screen);
        if !value.is_empty() {
            screen.set_scrollback(0);
            self.write_terminal(value.into_bytes());
        }
    }
    pub(super) fn terminal_height(&self, window: &Window) -> f32 {
        let height = unscale_px(window.viewport_size().height - app_menu::height());
        let composer = unscale_px(self.composer_bounds.get().size.height);
        let bottom = if window.viewport_size().width < px(640.) {
            16.
        } else {
            20.
        };
        let max = (height * 0.75)
            .floor()
            .max(180.)
            .min((height - 52. - bottom - composer).max(0.));
        self.terminal_state
            .height
            .unwrap_or(280.)
            .max(180.)
            .min(max)
    }

    pub(super) fn terminal_view(&mut self, window: &Window, cx: &Context<Self>) -> Div {
        let interactive = self.can_use_terminal();
        let Some(active) = self.console else {
            let create = if interactive {
                self.border_button("create-terminal", Act::NewTerminal, cx)
            } else {
                row()
                    .id("terminal-disabled")
                    .aria_label("New terminal (read-only)")
                    .h(px(28.))
                    .px(px(8.))
                    .rounded(px(7.))
                    .gap(px(5.))
                    .border_1()
                    .border_color(self.edge())
                    .opacity(0.5)
            };
            return col()
                .relative()
                .when(self.terminal_in_panel(), |s| s.flex_1())
                .when(!self.terminal_in_panel(), |s| {
                    s.flex_none()
                        .h(px(self.terminal_height(window)))
                        .border_t_1()
                        .border_color(self.edge())
                        .child(
                            self.button("hide-empty-terminal", Act::Terminal, cx)
                                .absolute()
                                .top(px(6.))
                                .right(px(6.))
                                .size(px(24.))
                                .aria_label("Hide terminal")
                                .child(icon("x").size(px(14.))),
                        )
                })
                .justify_center()
                .items_center()
                .gap(px(12.))
                .child(muted_label(if interactive {
                    "No terminals open"
                } else {
                    "No terminal sessions for this thread yet."
                }))
                .child(create.child(icon("plus")).child("New terminal"));
        };
        let in_panel = self.terminal_in_panel();
        let groups = self.terminal_groups();
        let Some((_, members, stacked)) = groups
            .iter()
            .find(|(_, members, _)| members.iter().any(|(_, id)| *id == active))
        else {
            return col();
        };
        // Visible split panes each own their selection. Switching groups
        // unmounts the previous set of terminal surfaces.
        self.terminal_state
            .selections
            .retain(|id, _| members.iter().any(|(_, member)| id == member));
        let height = if in_panel {
            self.panel_content_height(window)
        } else {
            self.terminal_height(window)
        };
        let total = unscale_px(window.viewport_size().width);
        let width = if in_panel {
            self.panel_width(window) - 1.
        } else {
            total
                - self.sidebar_space(window)
                - if self.panel.is_some() && !self.panel_sheet(window) && !self.panel_maximized() {
                    self.panel_width(window)
                } else {
                    0.
                }
        };
        let multiple = groups.len() > 1 || members.len() > 1;
        let n = members.len() as f32;
        let width = width - if multiple { 150. } else { 0. };
        let height = height - if in_panel { 0. } else { 1. };
        let family = self.preference("terminal-font", "");
        let family: SharedString = if family.is_empty() {
            if cfg!(target_os = "macos") {
                "Menlo".into()
            } else {
                "Liberation Mono".into()
            }
        } else {
            family.to_owned().into()
        };
        let font_size = self
            .preference("terminal-size", "13")
            .parse::<f32>()
            .unwrap_or(13.)
            .clamp(8., 40.);
        let text = cx.text_system();
        let face = text.resolve_font(&font(family.clone()));
        let cell_width = text
            .advance(face, px(font_size), 'M')
            .map(|v| unscale_px(v.width))
            .unwrap_or(font_size * 0.6)
            .max(1.);
        let cell_height = (font_size * 1.35).round();
        let mut panes = if *stacked {
            col()
        } else {
            row().items_stretch()
        }
        .flex_1()
        .min_h_0()
        .min_w_0()
        .overflow_hidden();
        let mut resized_any = false;
        for (i, (_, id)) in members.iter().enumerate() {
            // Split tracks meet at rounded pixel edges. Only the subsequent
            // pane pays for the one-pixel divider inside that track.
            let track = |length: f32| {
                (length * (i + 1) as f32 / n).round()
                    - (length * i as f32 / n).round()
                    - if i > 0 { 1. } else { 0. }
            };
            let w = if *stacked { width } else { track(width) };
            let h = if *stacked { track(height) } else { height };
            let rows = ((h - 8.) / cell_height).clamp(2., 500.) as u16;
            let cols = ((w - 8.) / cell_width).clamp(2., 1000.) as u16;
            let metrics = Metrics {
                font_size,
                cell_height,
                cell_width,
                rows,
                cols,
                slack: (h - 8. - f32::from(rows) * cell_height).max(0.),
            };
            let Some(index) = self.consoles.iter().position(|t| t.id == *id) else {
                continue;
            };
            let term = &mut self.consoles[index];
            let cleared = std::mem::take(&mut term.parser.callbacks_mut().cleared);
            if self
                .terminal_state
                .selections
                .get(id)
                .is_some_and(|s| cleared || s.alternate != term.parser.screen().alternate_screen())
            {
                self.terminal_state.selections.remove(id);
            }
            if term.end > 0 {
                term.reattached = false;
            }
            let waiting_scrollback = term.reattached
                && term.end == 0
                && term.created_at.elapsed() < std::time::Duration::from_millis(250);
            if !waiting_scrollback && term.parser.screen().size() != (rows, cols) {
                term.resize(rows, cols);
                if interactive {
                    let req = Request::Terminal(
                        term.thread,
                        term.id,
                        TerminalAction::Resize { rows, cols },
                    );
                    self.request(req);
                }
                self.terminal_state.selections.remove(id);
                resized_any = true;
            }
            let history = self.consoles[index].history_rows();
            if *id == active {
                let term = &self.consoles[index];
                let screen = term.parser.screen();
                let blinking = term.parser.callbacks().blinking
                    && !screen.hide_cursor()
                    && screen.scrollback() == 0
                    && self.focus.is_focused(window)
                    && window.is_window_active();
                self.terminal_state
                    .blink
                    .update(blinking.then_some((*id, term.end)), cx);
            }
            panes = panes.child(
                self.terminal_screen(
                    &self.consoles[index],
                    metrics,
                    history,
                    family.clone(),
                    window,
                    cx,
                )
                .when(i > 0, |s| {
                    if *stacked {
                        s.border_t_1()
                    } else {
                        s.border_l_1()
                    }
                    .border_color(self.edge())
                }),
            );
        }
        if resized_any && !self.terminal_state.resizing {
            self.persist_terminal_layout();
        } else if self.terminal_state.resizing
            && self.terminal_state.height.map(f32::round) != self.terminal_state.saved_layout.height
        {
            self.terminal_state.save_height_task = Some(cx.spawn(async move |weak, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(120))
                    .await;
                let _ = weak.update(cx, |this, _| {
                    this.persist_terminal_layout();
                });
            }));
        }
        let mut shell = row()
            .items_stretch()
            .relative()
            .min_w_0()
            .overflow_hidden()
            .bg(self.bg())
            .when(in_panel, |s| s.flex_1().min_h_0())
            .when(!in_panel, |s| {
                s.h(px(height))
                    .flex_none()
                    .border_t_1()
                    .border_color(self.edge())
            })
            .child(panes);
        let split = members.len() < MAX_SPLIT;
        if multiple {
            shell = shell
                .child(div().w(px(6.)))
                .child(self.terminal_tabs(&groups, active, split, window, cx));
        } else if !self
            .consoles
            .iter()
            .any(|term| term.id == active && term.find.is_some())
        {
            shell = shell.child(
                row()
                    .absolute()
                    .top(px(8.))
                    .right(px(8.))
                    .rounded(px(6.))
                    .overflow_hidden()
                    .border_1()
                    .border_color(self.edge())
                    .bg(self.bg())
                    .child(self.terminal_buttons(active, split, false, window, cx)),
            );
        }
        if !in_panel {
            shell = shell.child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top_0()
                    .h(px(6.))
                    .cursor_row_resize()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, e: &MouseDownEvent, window, cx| {
                            window.prevent_default();
                            this.terminal_state.drag_offset = this.terminal_height(window)
                                - unscale_px(window.viewport_size().height - e.position.y);
                            this.terminal_state.resizing = true;
                            cx.notify();
                        }),
                    ),
            );
        }
        shell
    }
}
