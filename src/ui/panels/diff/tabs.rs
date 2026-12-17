use super::*;

// DiffFile expands tabs to four columns. The Changes panel uses two.
// Only adjust indentation in the display patch. File names, embedded tabs,
// the repository and the patch used for review quotes stay untouched.
#[derive(Default, Clone)]
pub(super) struct Tabs(Rc<HashMap<SharedString, usize>>);

impl Tabs {
    pub(super) fn projected(&self, line: &SharedString) -> bool {
        self.0.get(line).is_some_and(|n| *n > 0)
    }

    pub(super) fn project(text: &str, files: &mut Vec<DiffFile>) -> Self {
        if !text.contains('\t') || text.len() > 2 * 1024 * 1024 {
            return Self::default();
        }
        let mut prefixes = HashMap::new();
        for (i, (_, raw)) in files.iter().flat_map(DiffFile::source_lines).enumerate() {
            if i >= 2048 {
                return Self::default();
            }
            let tail = raw.trim_start_matches('\t');
            let tabs = raw.len() - tail.len();
            if tabs == 0 && !tail.starts_with("  ") {
                continue;
            }
            let shown = SharedString::from(format!("{}{tail}", "  ".repeat(tabs)));
            // Do not project two different sources onto identical lines.
            if prefixes.insert(shown, tabs).is_some_and(|old| old != tabs) {
                return Self::default();
            }
        }
        if !prefixes.values().any(|n| *n != 0) {
            return Self::default();
        }
        let mut view = String::with_capacity(text.len());
        for row in text.split_inclusive('\n') {
            if row.starts_with([' ', '+', '-']) && row.as_bytes().get(1) == Some(&b'\t') {
                let tail = row[1..].trim_start_matches('\t');
                view.push_str(&row[..1]);
                view.push_str(&"  ".repeat(row.len() - 1 - tail.len()));
                view.push_str(tail);
            } else {
                view.push_str(row);
            }
        }
        let Some(projected) = parse_files(&view) else {
            return Self::default();
        };
        if files.len() != projected.len()
            || files.iter().zip(&projected).any(|(a, b)| {
                a.path() != b.path()
                    || a.status() != b.status()
                    || a.additions() != b.additions()
                    || a.deletions() != b.deletions()
            })
        {
            return Self::default();
        }
        *files = projected;
        Self(Rc::new(prefixes))
    }

    fn indent(&self, line: &str, last: bool) -> usize {
        if !line.starts_with("  ") {
            return 0;
        }
        if let Some(n) = self.0.get(line) {
            return *n;
        }
        // A selection can end halfway through the last line. Restore its
        // complete tab stops only when every matching prefix agrees.
        if !last {
            return 0;
        }
        let spaces = line.len() - line.trim_start_matches(' ').len();
        let mut choices = self
            .0
            .iter()
            .filter(|(shown, _)| shown.starts_with(line))
            .map(|(_, n)| (*n).min(spaces / 2));
        let Some(n) = choices.next() else {
            return 0;
        };
        if choices.all(|other| n == other) {
            n
        } else {
            0
        }
    }

    pub(super) fn copy(&self, entity: &Entity<DiffState>, window: &Window, cx: &mut App) {
        let state = entity.read(cx);
        if self.0.is_empty() || !state.focus_handle(cx).is_focused(window) {
            return;
        }
        let selected = state.selected_text(cx);
        let mut original = String::with_capacity(selected.len());
        for (i, row) in selected.split_inclusive('\n').enumerate() {
            let line = row.strip_suffix('\n').unwrap_or(row);
            let n = self.indent(line, !row.ends_with('\n'));
            // The first selected row can also start in the middle of a
            // source line. Never convert such literal spaces into a tab.
            if i == 0
                && n > 0
                && state.selected_lines().is_none()
                && state
                    .files()
                    .iter()
                    .flat_map(DiffFile::source_lines)
                    .any(|(_, source)| {
                        let tail = source.trim_start_matches(' ');
                        if row.ends_with('\n') {
                            tail.ends_with(line)
                        } else {
                            tail.contains(line)
                        }
                    })
            {
                original.push_str(row);
                continue;
            }
            original.push_str(&"\t".repeat(n));
            original.push_str(&row[2 * n..]);
        }
        if original != selected {
            cx.stop_propagation();
            cx.write_to_clipboard(ClipboardItem::new_string(original));
        }
    }
}
