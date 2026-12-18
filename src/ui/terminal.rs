use super::*;
mod context;
mod emulator;
mod input;
mod screen;
mod tabs;
use screen::{CellPosition, Metrics};

#[derive(Default)]
pub(super) struct TerminalState {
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
pub(super) struct Console {
    pub id: Id,
    pub thread: Id,
    pub process: Option<String>,
    pub parser: vt100::Parser<emulator::Modes>,
    pub end: u64,
    wheel_remainder: f64,
    number: usize,
    pub(super) group: Id,
    stacked: bool,
    pub(super) in_panel: bool,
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
        let used: HashSet<_> = existing
            .iter()
            .filter(|t| t.thread == thread)
            .map(|t| t.number)
            .collect();
        let number = (1..).find(|n| !used.contains(n)).unwrap();
        Self {
            id,
            thread,
            number,
            process: None,
            parser: vt100::Parser::new_with_callbacks(13, 80, SCROLLBACK_ROWS, Default::default()),
            end: 0,
            wheel_remainder: 0.,
            group: id,
            stacked: false,
            in_panel: false,
        }
    }

    // vt100 truncates rows on a resize. Rebuild the logical lines for
    // a shell at the end of its output. Screen applications redraw on SIGWINCH.
    fn resize(&mut self, rows: u16, cols: u16) {
        let screen = self.parser.screen();
        let (height, width) = screen.size();
        let (row, col) = screen.cursor_position();
        let mut replay = Vec::new();
        if self.end > 0
            && !screen.alternate_screen()
            && screen.scrollback() == 0
            && !screen.hide_cursor()
            && (col..width).all(|c| {
                screen
                    .cell(row, c)
                    .is_none_or(|cell| cell.contents().is_empty())
            })
            && screen
                .rows(0, width)
                .skip(usize::from(row) + 1)
                .all(|line| line.is_empty())
        {
            for (index, line) in screen
                .rows_formatted(0, width)
                .take(usize::from(row) + 1)
                .enumerate()
            {
                if index != 0 && !screen.row_wrapped(index as u16 - 1) {
                    replay.extend_from_slice(b"\r\n");
                }
                replay.extend_from_slice(b"\x1b[0m");
                // The last row can hold output from a process that won't repaint
                // on SIGWINCH. Let it wrap with the rest of the logical line.
                replay.extend(line);
            }
            replay.extend(screen.attributes_formatted());
            let screen = self.parser.screen_mut();
            if rows > height {
                // A taller shell pulls rows out of history. vt100 can view
                // these rows but cannot remove them from the back of history.
                // Rebuild the grid in order so Select all sees each row once.
                screen.set_scrollback(usize::MAX);
                if screen.scrollback() > 0 {
                    let mut expanded = vt100::Parser::new(rows, cols, SCROLLBACK_ROWS);
                    while screen.scrollback() > 0 {
                        let left = screen.scrollback();
                        let count = left.min(usize::from(height));
                        for (r, line) in screen.rows_formatted(0, width).take(count).enumerate() {
                            expanded.process(b"\x1b[0m");
                            expanded.process(&line);
                            if !screen.row_wrapped(r as u16) {
                                expanded.process(b"\r\n");
                            }
                        }
                        screen.set_scrollback(left - count);
                    }
                    expanded.process(&screen.input_mode_formatted());
                    // Preserve any partial input sequence in the live parser.
                    expanded.process(&replay);
                    std::mem::swap(expanded.screen_mut(), screen);
                    return;
                }
            }
        }
        self.parser.screen_mut().set_size(rows, cols);
        if !replay.is_empty() {
            self.parser.process(b"\x1b[0m\x1b[H\x1b[2J");
            self.parser.process(&replay);
        }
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
            return;
        }
        let background = side && !self.terminal_in_panel();
        if self.console != Some(id) && !(background && self.terminal_state.side == Some(id)) {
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
        }
        if !background && self.console.is_none() && self.focus.is_focused(window) {
            self.focus_composer(window, cx);
        }
    }
    pub(super) fn terminal_in_panel(&self) -> bool {
        self.panel == Some(Panel::Terminal)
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
        self.terminal_state.selections.clear();
        let in_panel = self.terminal_in_panel();
        if !in_panel && self.near_bottom() {
            self.timeline.scroll_to_bottom();
        }
        if let Some(id) = self.console
            && !new
        {
            self.terminal_state.last_active.insert(thread, id);
            if in_panel {
                self.hide_panel(window, cx);
            } else {
                self.console = None;
            }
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
        let value = input::key(k, screen.application_cursor());
        if !value.is_empty() {
            self.write_terminal(value.into_bytes());
        }
    }
    pub(super) fn terminal_height(&self, window: &Window) -> f32 {
        let height = unscale_px(window.viewport_size().height);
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
        let Some(active) = self.console else {
            return col()
                .flex_1()
                .justify_center()
                .items_center()
                .gap(px(12.))
                .child(muted_label("No terminals open"))
                .child(
                    self.border_button("create-terminal", Act::NewTerminal, cx)
                        .child(icon("plus"))
                        .child("New terminal"),
                );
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
            if term.parser.screen().size() != (rows, cols) {
                term.resize(rows, cols);
                let req =
                    Request::Terminal(term.thread, term.id, TerminalAction::Resize { rows, cols });
                self.request(req);
                self.terminal_state.selections.remove(id);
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
        } else {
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
