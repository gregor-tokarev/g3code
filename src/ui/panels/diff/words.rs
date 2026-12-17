use super::*;
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Default)]
pub(super) struct Changes(Rc<HashMap<DiffLinePosition, Rc<Line>>>);

pub(super) struct Line {
    text: SharedString,
    ranges: Vec<Range<usize>>,
}

#[derive(Clone, Copy)]
pub(super) struct Style {
    pub colors: [Rgba; 2],
    pub standard: bool,
    pub rounded: bool,
}

impl Style {
    fn color(self, p: &DiffLinePosition, selected: bool) -> Rgba {
        let removed = p.side() == DiffSide::Original;
        if self.standard {
            rgb(match (removed, selected) {
                (true, true) => 0x37141d,
                (true, false) => 0x450e11,
                (false, true) => 0x05322a,
                (false, false) => 0x023422,
            })
        } else {
            self.colors[usize::from(removed)].opacity(0.2)
        }
    }

    // GPUI's own text backgrounds track horizontal scrolling, tab stops
    // and complex script shaping. Use those on rows that need them.
    fn rounded(self, line: &Line) -> bool {
        self.rounded && line.text.is_ascii() && !line.text.contains('\t')
    }
}

impl Changes {
    // Compare the same pairs that share a split row. Insertions against
    // an empty row have no counterpart and keep just the whole-line fill.
    pub(super) fn new(
        files: &[DiffFile],
        pairs: &HashMap<DiffLinePosition, DiffLinePosition>,
    ) -> Self {
        let mut out = HashMap::new();
        let lines: HashMap<_, _> = files.iter().flat_map(DiffFile::source_lines).collect();
        for (original, before) in &lines {
            if original.side() != DiffSide::Original {
                continue;
            }
            let Some(modified) = pairs.get(original) else {
                continue;
            };
            let Some(after) = lines.get(modified) else {
                continue;
            };
            if before == after || before.len().max(after.len()) > 1000 {
                continue;
            }
            for ((side, text), ranges) in [(original, before), (modified, after)]
                .into_iter()
                .zip(changes(before, after))
            {
                if !ranges.is_empty() {
                    out.insert(
                        side.clone(),
                        Rc::new(Line {
                            text: (*text).clone(),
                            ranges,
                        }),
                    );
                }
            }
        }
        Self(Rc::new(out))
    }

    pub(super) fn rounded(
        &self,
        p: &DiffLinePosition,
        active: bool,
        style: Style,
        shifted: bool,
    ) -> Option<(Rc<Line>, Rgba)> {
        let line = self.0.get(p)?;
        (shifted || style.rounded(line)).then(|| (line.clone(), style.color(p, active)))
    }

    pub(super) fn highlights<'a>(
        &'a self,
        active: &'a HashSet<DiffLinePosition>,
        style: Style,
    ) -> impl Iterator<Item = DiffSpanHighlight> + 'a {
        self.0
            .iter()
            .filter(move |(_, line)| !style.rounded(line))
            .flat_map(move |(p, line)| {
                let color = style.color(p, active.contains(p));
                line.ranges.iter().map(move |range| {
                    DiffSpanHighlight::new(p.clone(), range.clone()).with_background(color)
                })
            })
    }
}

impl Line {
    pub(super) fn paint(
        &self,
        source: Bounds<Pixels>,
        height: Pixels,
        color: Rgba,
        window: &mut Window,
    ) {
        if source.size.width <= px(0.) {
            return;
        }
        let run = window.text_style().to_run(self.text.len());
        let Ok(lines) = window.text_system().shape_text(
            self.text.clone(),
            height / 1.6,
            &[run],
            Some(source.size.width),
            None,
        ) else {
            return;
        };
        let Some(line) = lines.first() else { return };
        let breaks = line
            .wrap_boundaries()
            .iter()
            .map(|b| line.runs()[b.run_ix].glyphs[b.glyph_ix].index)
            .chain([line.len()]);
        let mut start = 0;
        let mut y = source.top();
        for end in breaks {
            if y >= source.bottom() {
                break;
            }
            let x = source.left() - line.unwrapped_layout.x_for_index(start);
            for span in &self.ranges {
                let from = start.max(span.start);
                let to = end.min(span.end);
                if from < to {
                    let left = x + line.unwrapped_layout.x_for_index(from);
                    let right = x + line.unwrapped_layout.x_for_index(to);
                    let area =
                        Bounds::new(point(left, y + px(2.)), size(right - left, height - px(5.)));
                    window.paint_quad(fill(area, color).corner_radii(px(3.)));
                }
            }
            y += height;
            start = end;
        }
    }
}

// Find the longest common sequence of words and punctuation. A gap
// between matches is one continuous highlight, including internal spaces.
// Work in byte offsets so GPUI can wrap and shape the original source.
fn changes(before: &str, after: &str) -> [Vec<Range<usize>>; 2] {
    fn tokens(text: &str) -> Vec<(usize, &str)> {
        text.split_word_bound_indices()
            .filter(|(_, part)| !part.trim().is_empty())
            .collect()
    }
    let (a, b) = (tokens(before), tokens(after));
    let cols = b.len() + 1;
    // Bound work on generated files. Keep whole-line coloring on huge rows.
    if (a.len() + 1) * cols > 16_384 {
        return Default::default();
    }
    let mut common = vec![0u16; (a.len() + 1) * cols];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            let k = i * cols + j;
            common[k] = if a[i].1 == b[j].1 {
                common[k + cols + 1] + 1
            } else {
                common[k + cols].max(common[k + 1])
            };
        }
    }
    let mut out = [Vec::new(), Vec::new()];
    let (mut i, mut j) = (0, 0);
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && a[i].1 == b[j].1 {
            i += 1;
            j += 1;
            continue;
        }
        let (start, other) = (i, j);
        while i < a.len() || j < b.len() {
            let k = i * cols + j;
            if i < a.len() && j < b.len() && a[i].1 == b[j].1 {
                break;
            }
            if j == b.len() || (i < a.len() && common[k + cols] >= common[k + 1]) {
                i += 1;
            } else {
                j += 1;
            }
        }
        for (side, gap) in [&a[start..i], &b[other..j]].into_iter().enumerate() {
            if let (Some(first), Some(last)) = (gap.first(), gap.last()) {
                out[side].push(first.0..last.0 + last.1.len());
            }
        }
    }
    out
}
