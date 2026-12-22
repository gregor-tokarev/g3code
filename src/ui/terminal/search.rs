use super::*;
use crate::ui::find::Matcher;

// Find searches physical rows in scrollback order. Store a small ordinal
// within the row, then resolve only the active match to terminal columns.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Hit {
    row: u16,
    ordinal: u16,
}

pub(super) struct TerminalFind {
    input: Entity<InputState>,
    matches: Vec<Hit>,
    active: Option<usize>,
    revision: Option<(u64, (u16, u16))>,
    source: Option<Vec<String>>,
}

impl TerminalFind {
    fn update(
        &mut self,
        screen: &mut vt100::Screen,
        end: u64,
        step: i8,
        cx: &App,
    ) -> Option<Selection> {
        let query = self.input.read(cx).value();
        let current = self.active.and_then(|i| self.matches.get(i)).copied();
        let revision = (end, screen.size());
        let changed = self.revision != Some(revision);
        if changed {
            self.revision = Some(revision);
            self.source = None;
        }
        let pattern = Matcher::new(&query);
        let (rows, cols) = screen.size();
        let saved = screen.scrollback();
        screen.set_scrollback(usize::MAX);
        let history = screen.scrollback();
        screen.set_scrollback(saved);

        if step == 0 || changed {
            self.matches.clear();
            self.active = None;
            let re = pattern.as_ref()?;
            let mut scan = |row: usize, text: &str| {
                let count = re.find_iter(text).count();
                self.matches.extend((0..count).map(|index| Hit {
                    row: row as u16,
                    ordinal: index as u16,
                }));
            };
            if let Some(source) = &self.source {
                for (row, text) in source.iter().enumerate() {
                    scan(row, text);
                }
            } else {
                let mut saved_lines = Some(Vec::new());
                let mut bytes = 0;
                // Walk one viewport at a time. The last page can overlap
                // its predecessor when the scrollback is short.
                let height = usize::from(rows);
                let mut next = 0;
                while next < history + height {
                    let top = next.min(history);
                    screen.set_scrollback(history - top);
                    for text in screen.rows(0, cols).skip(next - top) {
                        scan(next, &text);
                        bytes += text.len();
                        if bytes > 1024 * 1024 {
                            saved_lines = None;
                        }
                        if let Some(lines) = &mut saved_lines {
                            lines.push(text);
                        }
                        next += 1;
                    }
                }
                screen.set_scrollback(saved);
                self.source = saved_lines;
            }
        }
        let total = self.matches.len();
        if total == 0 {
            return None;
        }
        let active = match current.filter(|_| step != 0) {
            None if step > 0 => 0,
            None => total - 1,
            Some(previous) if step > 0 => {
                self.matches.partition_point(|hit| *hit <= previous) % total
            }
            Some(previous) => {
                (self.matches.partition_point(|hit| *hit < previous) + total - 1) % total
            }
        };
        self.active = Some(active);
        let hit = self.matches[active];
        let top = history.saturating_sub(saved);
        let row = usize::from(hit.row);
        if !(top..top + usize::from(rows)).contains(&row) {
            let center = row.saturating_sub(usize::from(rows) / 2);
            screen.set_scrollback(history.saturating_sub(center));
        }
        let visible = (row - (history - screen.scrollback())) as u16;
        let mut line = screen::TerminalLine::default();
        line.read(screen, visible, visible, cols)?;
        let bytes = pattern?
            .find_iter(line.text.trim_end())
            .nth(usize::from(hit.ordinal))?
            .range();
        let cells = line.cells(bytes);
        Some(Selection {
            start: (hit.row, cells.start as u16),
            end: (hit.row, cells.end as u16),
            alternate: screen.alternate_screen(),
        })
    }
}

impl Workspace {
    fn step_terminal_find(&mut self, id: Id, step: i8, cx: &mut Context<Self>) {
        let Some(term) = self.consoles.iter_mut().find(|t| t.id == id) else {
            return;
        };
        let Some(find) = &mut term.find else {
            return;
        };
        let had_match = find.active.is_some();
        if let Some(selection) = find.update(term.parser.screen_mut(), term.end, step, cx) {
            self.terminal_state.selections.insert(id, selection);
        } else if had_match {
            self.terminal_state.selections.remove(&id);
        }
        cx.notify();
    }

    fn close_terminal_find(&mut self, id: Id, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(term) = self.consoles.iter_mut().find(|t| t.id == id) {
            if term.find.take().is_some_and(|find| find.active.is_some()) {
                self.terminal_state.selections.remove(&id);
            }
            self.console = Some(id);
            self.focus.focus(w, cx);
            cx.notify();
        }
    }

    pub(in crate::ui) fn terminal_find_key(
        &mut self,
        key: &Keystroke,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.menu.is_some()
            || self.settings.is_some()
            || self.welcome
            || self.inbox.is_some()
            || self.workflows.is_some()
        {
            return false;
        }
        let mods = key.modifiers;
        let open = key.key == "f"
            && !mods.alt
            && if cfg!(target_os = "macos") {
                mods.platform && !mods.control && !mods.shift
            } else {
                mods.control && mods.shift && !mods.platform
            };
        let focused = self.consoles.iter().find_map(|t| {
            let find = t.find.as_ref()?;
            (Some(t.thread) == self.selected && find.input.read(cx).focus_handle(cx).is_focused(w))
                .then_some(t.id)
        });
        if open && (focused.is_some() || self.terminal_focused(w)) {
            let Some(id) = focused.or(self.console) else {
                return false;
            };
            self.dismiss_terminal_selection_pill();
            let Some(term) = self.consoles.iter_mut().find(|t| t.id == id) else {
                return false;
            };
            let find = term.find.get_or_insert_with(|| {
                let input = cx.new(|cx| {
                    InputState::new(w, cx)
                        .placeholder("Find in terminal")
                        .validate(|s, _| s.encode_utf16().count() <= 200)
                });
                cx.subscribe(&input, move |this, _, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        this.step_terminal_find(id, 0, cx);
                    }
                })
                .detach();
                TerminalFind {
                    input,
                    matches: Vec::new(),
                    active: None,
                    revision: None,
                    source: None,
                }
            });
            find.input.update(cx, |input, cx| {
                input.focus(w, cx);
                input.select_all(w, cx);
            });
            cx.notify();
            return true;
        }
        let Some(id) = focused else {
            return false;
        };
        match key.key.as_str() {
            "escape" => self.close_terminal_find(id, w, cx),
            "enter" => self.step_terminal_find(id, if mods.shift { -1 } else { 1 }, cx),
            _ => return false,
        }
        true
    }

    pub(super) fn terminal_find_bar(&self, term: &Console, cx: &Context<Self>) -> Option<Div> {
        let find = term.find.as_ref()?;
        let result = (!find.input.read(cx).value().is_empty())
            .then(|| (find.active.map_or(0, |i| i + 1), find.matches.len()));
        let id = term.id;
        Some(
            self.surface_find_bar(
                &find.input,
                "Find in terminal",
                result,
                move |this, step, window, cx| {
                    if step == 0 {
                        this.close_terminal_find(id, window, cx);
                    } else {
                        this.step_terminal_find(id, step, cx);
                    }
                },
                cx,
            )
            .top(px(8.))
            .right(px(8.))
            .rounded_full()
            .h(px(36.)),
        )
    }
}
