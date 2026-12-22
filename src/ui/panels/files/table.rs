//! Preview the live editor buffer. All writes, downloads and whole-table
//! copies use the unmodified source, never a re-encoded table.
use super::*;
use kit::component::scroll::{Scrollbar, ScrollbarMode};
use std::cell::Cell;
static TABULAR: std::sync::LazyLock<FontFeatures> =
    std::sync::LazyLock::new(|| FontFeatures(vec![("tnum".into(), 1)].into()));

const MIN_GUTTER: f32 = 32.;
const MAX_COLUMNS: usize = 1024;
const MIN_COL_WIDTH: f32 = 48.;
const MAX_COL_MIN: f32 = 128.;
const WIDE_COL_MIN: f32 = 88.;

pub(in crate::ui) fn supported(path: &Path) -> bool {
    path.extension()
        .and_then(|s| s.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("csv") || ext.eq_ignore_ascii_case("tsv"))
}

// A quoted field can span lines. Compare delimiter counts in whole records,
// preferring commas when records don't distinguish the two CSV conventions.
fn delimiter(path: &Path, source: &str) -> u8 {
    if path
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("tsv"))
    {
        return b'\t';
    }
    let mut header = None;
    let mut record = (0, 0);
    let mut data = false;
    let mut quoted = false;
    let mut first = true;
    let mut field = true;
    let mut bytes = source.bytes().chain(std::iter::once(b'\n')).peekable();
    while let Some(byte) = bytes.next() {
        if quoted {
            if byte == b'"' {
                if bytes.peek() == Some(&b'"') {
                    bytes.next();
                } else {
                    quoted = false;
                    if first && let Some(&separator @ (b',' | b';')) = bytes.peek() {
                        return separator;
                    }
                }
            }
            continue;
        }
        match byte {
            b'"' if field => quoted = true,
            b'\r' | b'\n' => {
                if !field || record != (0, 0) {
                    if let Some((commas, semis)) = header {
                        data = true;
                        if record.1 != semis {
                            return b',';
                        }
                        if commas == 0 || record.0 != commas {
                            return b';';
                        }
                    } else if record.1 == 0 {
                        return b',';
                    } else {
                        header = Some(record);
                    }
                }
                record = (0, 0);
                first = true;
                field = true;
                continue;
            }
            b',' => record.0 += 1,
            b';' => record.1 += 1,
            _ => {}
        }
        if !quoted {
            first = false;
        }
        field = matches!(byte, b',' | b';');
    }
    if !data && header.is_some_and(|(c, s)| s > c) {
        b';'
    } else {
        b','
    }
}

// Workspace reads are bounded to 2 MB. Store only offsets and decode
// visible cells on demand, even if the file contains thousands of rows.
struct Records {
    source: SharedString,
    starts: Vec<u32>,
    fields: Vec<(u32, u32)>,
    columns: usize,
}

impl Records {
    fn parse(path: &Path, source: SharedString) -> Self {
        let text = source
            .strip_prefix('\u{feff}')
            .unwrap_or(&source)
            .trim_start_matches(['\n', '\r']);
        let sep = delimiter(path, text);
        let bytes = source.as_bytes();
        let mut start = bytes.len() - text.len();
        let mut i = start;
        let mut quoted = false;
        let mut starts = vec![0];
        let mut fields = Vec::new();
        let mut columns = 0;
        while i < bytes.len() {
            let b = bytes[i];
            if b == b'"' && (i == start || quoted) {
                if quoted && bytes.get(i + 1) == Some(&b'"') {
                    i += 1;
                } else {
                    quoted = !quoted;
                }
            } else if !quoted && (b == sep || matches!(b, b'\n' | b'\r')) {
                fields.push((start as u32, i as u32));
                if b != sep {
                    columns = columns.max(fields.len() - *starts.last().unwrap() as usize);
                    starts.push(fields.len() as u32);
                    if b == b'\r' && bytes.get(i + 1) == Some(&b'\n') {
                        i += 1;
                    }
                }
                start = i + 1;
            }
            i += 1;
        }
        if start < bytes.len() || *starts.last().unwrap() as usize != fields.len() {
            fields.push((start as u32, bytes.len() as u32));
            columns = columns.max(fields.len() - *starts.last().unwrap() as usize);
            starts.push(fields.len() as u32);
        }
        Self {
            source,
            starts,
            fields,
            columns,
        }
    }

    fn cell(&self, row: usize, column: usize) -> Option<String> {
        let index = *self.starts.get(row)? as usize + column;
        if index >= *self.starts.get(row + 1)? as usize {
            return None;
        }
        Some(self.display(index))
    }

    fn display(&self, index: usize) -> String {
        let (a, b) = self.fields[index];
        let raw = &self.source[a as usize..b as usize];
        let text = if let Some(value) = raw.strip_prefix('"') {
            value
                .strip_suffix('"')
                .unwrap_or(value)
                .replace("\"\"", "\"")
        } else {
            raw.to_owned()
        };
        text.replace("\r\n", "\n").replace('\r', "\n")
    }

    fn count(&self) -> usize {
        self.starts.len().saturating_sub(2)
    }

    fn gutter(&self) -> f32 {
        let rows = self.count().max(1);
        let digits = rows.ilog10() as usize + 1;
        match digits {
            0..=2 => MIN_GUTTER,
            3 => 40.,
            4 => 48.,
            _ => (digits as f32 * 8. + 16.).max(56.),
        }
    }

    fn widths(&self, window: &Window) -> (Vec<f32>, Vec<f32>) {
        let count = self.columns.min(MAX_COLUMNS);
        let mut widths = vec![MIN_COL_WIDTH; count];
        let mut mins = vec![MIN_COL_WIDTH; count];
        if self.columns <= 30 {
            let header = (self.starts.get(1).copied().unwrap_or(0) as usize).min(count);
            for row in 0..self.starts.len().saturating_sub(1).min(50) {
                for (column, width) in widths.iter_mut().enumerate() {
                    let Some(text) = self.cell(row, column) else {
                        break;
                    };
                    for line in text.lines() {
                        if line.len() > 256 {
                            *width = 320.;
                            if row == 0 {
                                mins[column] = MAX_COL_MIN;
                            }
                            break;
                        }
                        let mut run = window.text_style().to_run(line.len());
                        if row == 0 {
                            run.font.weight = weight();
                        }
                        let shape = window.text_system().shape_line(
                            line.to_owned().into(),
                            px(12.),
                            &[run],
                            None,
                        );
                        let measured = (unscale_px(shape.width) + 28.).min(320.);
                        *width = width.max(measured);
                        if row == 0 {
                            mins[column] = mins[column].max(measured.min(MAX_COL_MIN));
                        }
                    }
                }
            }
            for column in header..count {
                mins[column] = widths[column].clamp(MIN_COL_WIDTH, 96.);
            }
        }
        (widths, mins)
    }

    fn summary(&self) -> String {
        let size = match self.source.len().div_ceil(1024) {
            0 => "0 bytes".into(),
            n @ 1..1024 => format!("{n} KB"),
            _ => format!("{:.1} MB", self.source.len() as f64 / 1_048_576.),
        };
        let label = |n: usize, what: &str| {
            let mut value = n.to_string();
            for pos in (1..value.len()).rev().skip(2).step_by(3) {
                value.insert(pos, ',');
            }
            format!("{value} {what}{}", if n == 1 { "" } else { "s" })
        };
        format!(
            "{} · {} · {size}",
            label(self.count(), "row"),
            label(self.columns.min(MAX_COLUMNS), "column")
        )
    }
}

pub(in crate::ui::panels) fn source_fields(
    path: &Path,
    source: &str,
    mut color: impl FnMut(std::ops::Range<usize>, &'static str),
) {
    let records = Records::parse(path, source.to_owned().into());
    let palette = [
        "string",
        "type",
        "keyword",
        "number",
        "function",
        "operator",
        "variable",
        "variable.special",
    ];
    for pair in records.starts.windows(2) {
        let cells = &records.fields[pair[0] as usize..pair[1] as usize];
        for (index, &(a, b)) in cells.iter().enumerate() {
            if a < b {
                color(a as usize..b as usize, palette[index % palette.len()]);
            }
            if index + 1 < cells.len() {
                color(b as usize..b as usize + 1, "comment");
            }
        }
    }
}

// Positions use the flattened field number and a byte boundary in the
// displayed value. Quotes and separators belong to source view only.
type Cursor = (usize, usize);

#[derive(Clone, Copy, Default)]
enum Selection {
    #[default]
    Empty,
    All,
    Span(Cursor, Cursor),
}

impl Selection {
    fn range(self, field: usize, len: usize) -> std::ops::Range<usize> {
        match self {
            Self::Empty => 0..0,
            Self::All => 0..len,
            Self::Span(a, b) => {
                let ((first, start), (last, end)) = (a.min(b), a.max(b));
                if field < first || field > last {
                    return 0..0;
                }
                let start = if field == first { start } else { 0 };
                let end = if field == last { end } else { len };
                start.min(len)..end.min(len)
            }
        }
    }

    fn copy(self, records: &Records) -> Option<String> {
        match self {
            Self::Empty => None,
            Self::All => Some(records.source.to_string()),
            Self::Span(a, b) => {
                let mut output = String::new();
                for field in a.0.min(b.0)..=a.0.max(b.0) {
                    let value = records.display(field);
                    let selected = &value[self.range(field, value.len())];
                    if selected.is_empty() {
                        continue;
                    }
                    if !output.is_empty() {
                        output.push('\n');
                    }
                    output.push_str(selected);
                }
                (!output.is_empty()).then_some(output)
            }
        }
    }
}

pub(in crate::ui) struct Preview {
    focus: FocusHandle,
    records: Rc<Records>,
    widths: Vec<f32>,
    min_widths: Vec<f32>,
    path: PathBuf,
    selected: Rc<Cell<Selection>>,
    scroll: ListState,
    horizontal: ScrollHandle,
    limit: f32,
    group: usize,
}

impl Preview {
    pub(in crate::ui) fn focus(&self, window: &mut Window, cx: &mut App) {
        self.focus.focus(window, cx);
    }

    pub(super) fn position(&self) -> (PathBuf, usize) {
        let top = if self.scroll.is_scrolled_to_end() == Some(true)
            && self.scroll.logical_scroll_top().item_ix > 0
        {
            usize::MAX
        } else {
            self.scroll.logical_scroll_top().item_ix * self.group
        };
        (self.path.clone(), top)
    }

    fn columns(&self, space: f32) -> Vec<f32> {
        let mut widths = self.widths.clone();
        if widths.is_empty() {
            return widths;
        }
        if widths.len() > 30 {
            widths.fill((space / 6.).clamp(WIDE_COL_MIN, 320.));
            return widths;
        }
        let required: f32 = self.min_widths.iter().sum();
        let available = space.max(required);
        let natural: f32 = widths.iter().sum();
        if natural > available && natural > required {
            let ratio = ((available - required) / (natural - required)).clamp(0., 1.);
            for (col, &minimum) in widths.iter_mut().zip(&self.min_widths) {
                *col = minimum + (*col - minimum) * ratio;
            }
        } else if natural > available {
            widths = self.min_widths.clone();
        } else if natural > 0. {
            let scale = (available / natural).max(1.);
            for col in &mut widths {
                *col *= scale;
            }
        }
        widths
    }

    pub(in crate::ui) fn new(
        path: &Path,
        source: SharedString,
        focus: FocusHandle,
        window: &Window,
    ) -> Self {
        let records = Rc::new(Records::parse(path, source));
        let group = records.count().div_ceil(32_768).max(1);
        let (widths, min_widths) = records.widths(window);
        Self {
            focus,
            widths,
            min_widths,
            scroll: ListState::new(
                records.count().div_ceil(group),
                ListAlignment::Top,
                px(128.),
            )
            .with_uniform_item_height(px(29. * group as f32)),
            path: path.to_owned(),
            selected: Rc::default(),
            horizontal: ScrollHandle::new(),
            limit: 0.,
            group,
            records,
        }
    }
}

impl Workspace {
    pub(super) fn prefer_table(&mut self, enabled: bool) {
        self.panel_state.render_table = enabled;
        if let Some(dir) = self.client.recovery_dir.parent()
            && let Err(error) = std::fs::write(dir.join("render-table"), enabled.to_string())
        {
            self.toast = Some(format!("Could not save the table preview setting. {error}"));
        }
    }

    pub(super) fn table_shortcut(
        &self,
        key: &Keystroke,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let state = &self.panel_state.files;
        let table = state.table.borrow();
        let Some(t) = table.as_ref().filter(|_| state.preview) else {
            return false;
        };
        t.shortcut(key, window, cx)
    }
}

impl Preview {
    pub(in crate::ui) fn shortcut(
        &self,
        key: &Keystroke,
        window: &Window,
        cx: &mut Context<Workspace>,
    ) -> bool {
        if !self.focus.is_focused(window) {
            return false;
        }
        let t = self;
        let primary = if cfg!(target_os = "macos") {
            key.modifiers.platform
        } else {
            key.modifiers.control
        };
        let height = t.scroll.viewport_bounds().size.height;
        let pan = |delta: f32| {
            let x = (t.horizontal.offset().x + px(delta)).clamp(-px(t.limit), px(0.));
            t.horizontal.set_offset(point(x, px(0.)));
        };
        if primary {
            match key.key.as_str() {
                "a" => t.selected.set(Selection::All),
                "c" => {
                    if let Some(copy) = t.selected.get().copy(&t.records) {
                        cx.write_to_clipboard(ClipboardItem::new_string(copy));
                    }
                }
                _ => return false,
            }
        } else if !key.modifiers.alt {
            match key.key.as_str() {
                "right" => pan(-40.),
                "left" => pan(40.),
                "up" => t.scroll.scroll_by(px(-29.)),
                "down" => t.scroll.scroll_by(px(29.)),
                "home" => t.scroll.scroll_to(ListOffset {
                    item_ix: 0,
                    offset_in_item: px(0.),
                }),
                "end" => t.scroll.scroll_to_end(),
                "space" if key.modifiers.shift => t.scroll.scroll_by(-height),
                "pageup" => t.scroll.scroll_by(-height),
                "pagedown" | "space" => t.scroll.scroll_by(height),
                _ => return false,
            }
        } else {
            return false;
        }
        cx.notify();
        true
    }
}

struct Grid {
    records: Rc<Records>,
    columns: Vec<(usize, f32)>,
    gutter: f32,
    offset: f32,
    edge: Rgba,
    dim: Rgba,
    stripe: Rgba,
    selection: Hsla,
    mask: bool,
    focus: FocusHandle,
    selected: Rc<Cell<Selection>>,
}

impl Grid {
    fn row(&self, index: usize) -> Div {
        let header = index == 0;
        let mut cells = row()
            .flex_1()
            .min_w_0()
            .items_stretch()
            .overflow_hidden()
            .child(div().flex_none().ml(px(self.offset)));
        for &(column, width) in &self.columns {
            let text = self.records.cell(index, column).unwrap_or_else(|| {
                if !header {
                    return String::new();
                }
                let mut n = column + 1;
                let mut value = String::new();
                while n > 0 {
                    n -= 1;
                    value.insert(0, (b'A' + (n % 26) as u8) as char);
                    n /= 26;
                }
                value
            });
            let mut label = StyledText::new(text.clone());
            let field = self.records.starts[index] as usize + column;
            let real = field < self.records.starts[index + 1] as usize;
            let range = self.selected.get().range(field, text.len());
            if self.mask && broadcast::sensitive(&text).next().is_some() {
                let ink = rgb(0x808080).into();
                label = label.with_highlights([(
                    0..text.len(),
                    HighlightStyle {
                        background_color: Some(ink),
                        color: Some(ink),
                        ..Default::default()
                    },
                )]);
            } else if real && !range.is_empty() {
                label = label.with_highlights([(
                    range,
                    HighlightStyle {
                        background_color: Some(self.selection),
                        color: Some(rgb(0xffffff).into()),
                        ..Default::default()
                    },
                )]);
            }
            let layout = label.layout().clone();
            let cell = div()
                .w(px(width))
                .flex_none()
                .px(px(12.))
                .py(px(6.))
                .border_r_1()
                .border_color(self.edge.opacity(0.32))
                .overflow_hidden()
                .when(header, |s| s.truncate().font_weight(weight()))
                .child(label)
                .when(real && !text.is_empty(), |s| {
                    let word = text.clone();
                    let place = move |pos: Point<Pixels>| {
                        let i = layout.index_for_position(pos).unwrap_or_else(|i| i);
                        word.floor_char_boundary(i.min(word.len()))
                    };
                    let drag = place.clone();
                    let down = self.selected.clone();
                    let moved = self.selected.clone();
                    let focus = self.focus.clone();
                    let value = text.clone();
                    s.cursor_text()
                        .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                            let pos = place(event.position);
                            let here = (field, pos);
                            let range = if event.click_count >= 3 {
                                Selection::Span((field, 0), (field, value.len()))
                            } else if event.click_count == 2 {
                                let (i, part) = value
                                    .split_word_bound_indices()
                                    .find(|(i, part)| pos < i + part.len())
                                    .unwrap_or((pos, ""));
                                Selection::Span((field, i), (field, i + part.len()))
                            } else if event.modifiers.shift
                                && let Selection::Span(origin, _) = down.get()
                            {
                                Selection::Span(origin, here)
                            } else {
                                Selection::Span(here, here)
                            };
                            down.set(range);
                            focus.focus(window, cx);
                            cx.stop_propagation();
                            window.refresh();
                        })
                        .on_mouse_move(move |event, window, _| {
                            if event.dragging()
                                && let Selection::Span(anchor, end) = moved.get()
                            {
                                let here = (field, drag(event.position));
                                if end != here {
                                    moved.set(Selection::Span(anchor, here));
                                    window.refresh();
                                }
                            }
                        })
                });
            cells = if header {
                cells.child(
                    cell.id(("table-heading", column))
                        .tooltip(move |window, cx| {
                            Tooltip::new(broadcast::label(text.clone(), cx)).build(window, cx)
                        }),
                )
            } else {
                cells.child(cell)
            };
        }
        row()
            .w_full()
            .items_stretch()
            .flex_none()
            .min_h(px(29.))
            .border_b_1()
            .border_color(if header {
                self.edge
            } else {
                self.edge.opacity(0.48)
            })
            .child(
                div()
                    .flex_none()
                    .w(px(self.gutter))
                    .text_right()
                    .px(px(8.))
                    .py(px(6.))
                    .border_r_1()
                    .border_color(self.edge.opacity(0.8))
                    .text_color(self.dim)
                    .when(!header, |s| s.child(index.to_string())),
            )
            .child(
                cells
                    .when(header, |s| s.bg(self.stripe.opacity(0.36)))
                    .when(!header && index.is_multiple_of(2), |s| {
                        s.bg(self.stripe.opacity(0.15))
                    }),
            )
    }
}

impl Workspace {
    pub(super) fn table_preview(
        &self,
        path: &Path,
        content: SharedString,
        width: f32,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let mut cache = self.panel_state.files.table.borrow_mut();
        if cache
            .as_ref()
            .is_none_or(|t| t.path != path || t.records.source != content)
        {
            let next = Preview::new(
                path,
                content,
                self.area_focus.navigation["file-table"].clone(),
                window,
            );
            if let Some(&row) = self.panel_state.files.table_positions.get(path) {
                if row == usize::MAX {
                    next.scroll.scroll_to_end();
                } else if row > 0 {
                    next.scroll.scroll_to(ListOffset {
                        item_ix: row / next.group,
                        offset_in_item: px(0.),
                    });
                }
            }
            *cache = Some(next);
        }
        self.render_table(cache.as_mut().unwrap(), width, window, cx)
    }

    pub(in crate::ui) fn render_table(
        &self,
        t: &mut Preview,
        width: f32,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let gutter = t.records.gutter();
        let space = (width - gutter).max(0.);
        let widths = t.columns(space);
        let total = widths.iter().sum::<f32>();
        let limit = (total - space).max(0.);
        t.limit = limit;
        let horizontal = t.horizontal.clone();
        let mut offset = unscale_px(horizontal.offset().x).clamp(-limit, 0.);
        let mut pos = offset;
        let mut columns = Vec::new();
        for (i, &w) in widths.iter().enumerate() {
            if pos + w > 0. {
                columns.push((i, w));
            } else {
                offset += w;
            }
            pos += w;
            if pos >= space {
                break;
            }
        }
        let selected = t.selected.clone();
        let focus = t.focus.clone();
        if !focus.is_focused(window) {
            selected.set(Selection::Empty);
        }
        let grid = Grid {
            records: t.records.clone(),
            columns,
            gutter,
            offset,
            edge: self.edge(),
            dim: self.dim(),
            stripe: self.surface(),
            selection: Theme::global(cx).selection,
            mask: broadcast::enabled(cx),
            selected: selected.clone(),
            focus: focus.clone(),
        };
        let mut result = col()
            .id("records-preview")
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .text_color(self.fg())
            .text_size(px(12.))
            .line_height(px(16.))
            .font_features(TABULAR.clone())
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                focus.focus(window, cx);
                selected.set(Selection::Empty);
                window.refresh();
            })
            .child(
                row()
                    .min_h(px(40.))
                    .flex_none()
                    .px(px(12.))
                    .py(px(8.))
                    .border_b_1()
                    .border_color(self.edge().opacity(0.48))
                    .text_color(self.dim())
                    .child(
                        div()
                            .min_w_0()
                            .w_full()
                            .whitespace_normal()
                            .child(t.records.summary()),
                    ),
            );
        if t.records.columns == 0 {
            return result.child(
                row()
                    .flex_1()
                    .justify_center()
                    .text_color(self.dim())
                    .child("This file is empty."),
            );
        }
        if t.records.columns > MAX_COLUMNS {
            result =
                result.child(div().p(px(12.)).child(
                    "Showing the first 1,024 columns. Source and Save retain every column.",
                ));
        }
        let scroll = t.scroll.clone();
        let wheel = move |event: &ScrollEvent, window: &mut Window, cx: &mut App| {
            let delta =
                event
                    .delta
                    .pixel_delta(px(if cfg!(target_os = "linux") { 40. } else { 20. }));
            let x = (horizontal.offset().x + delta.x).clamp(-px(limit), px(0.));
            horizontal.set_offset(point(x, px(0.)));
            scroll.scroll_by(-delta.y);
            cx.stop_propagation();
            window.refresh();
        };
        let group = t.group;
        let height = t.scroll.viewport_bounds().size.height;
        let more = limit > 0.5;
        let tail = if height > px(0.) {
            unscale_px(height) % 29.
        } else {
            0.
        };
        let heading = grid.row(0).on_scroll(wheel.clone());
        let rows = list(t.scroll.clone(), move |block, _, _| {
            let start = 1 + block * group;
            let end = (start + group).min(grid.records.count() + 1);
            col()
                .w_full()
                .children((start..end).map(|i| grid.row(i)))
                .when(end > grid.records.count(), |s| s.pb(px(tail)))
                .on_scroll(wheel.clone())
                .into_any_element()
        })
        .flex_1()
        .min_h_0()
        .w_full();
        result
            .child(heading)
            .child(
                col()
                    .relative()
                    .id("record-rows")
                    .track_focus(&t.focus)
                    .flex_1()
                    .min_h_0()
                    .child(rows)
                    .when(
                        window.last_input_was_keyboard() && t.focus.is_focused(window),
                        |s| {
                            s.child(
                                div()
                                    .absolute()
                                    .top_0()
                                    .bottom_0()
                                    .left(px(gutter))
                                    .right_0()
                                    .border_t_2()
                                    .border_b_2()
                                    .border_color(rgba(0x346bf1aa)),
                            )
                        },
                    )
                    .child(Scrollbar::vertical(&t.scroll)),
            )
            .when(more, |s| {
                s.child(
                    div()
                        .relative()
                        .h(px(15.))
                        .w_full()
                        .flex_none()
                        .child(
                            div()
                                .id("records-columns")
                                .track_scroll(&t.horizontal)
                                .size_full()
                                .overflow_x_scroll()
                                .child(div().w(px(total + gutter)).h(px(1.))),
                        )
                        .child(
                            Scrollbar::horizontal(&t.horizontal)
                                .mode(ScrollbarMode::Always)
                                .styles(|s| {
                                    s.track(|s| s.width(px(15.)).bg(transparent_black())).thumb(
                                        |s| {
                                            s.width(px(15.))
                                                .radius(px(3.))
                                                .inset(px(0.))
                                                .bg(rgba(0x99999999))
                                        },
                                    )
                                }),
                        ),
                )
            })
    }
}
