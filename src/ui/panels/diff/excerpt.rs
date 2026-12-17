use super::*;
use std::fmt::Write as _;

impl ReviewRow<'_> {
    fn matches(&self, side: DiffSide, n: usize) -> bool {
        match side {
            DiffSide::Original => self.old == n && !self.line.starts_with('+'),
            DiffSide::Modified => self.new == n && !self.line.starts_with('-'),
        }
    }

    fn next(&self) -> (usize, usize) {
        (
            self.old
                .saturating_add(usize::from(!self.line.starts_with('+'))),
            self.new
                .saturating_add(usize::from(!self.line.starts_with('-'))),
        )
    }

    pub(super) fn opposite(&self, p: &DiffLinePosition) -> Option<DiffLinePosition> {
        self.line.starts_with(' ').then(|| {
            let (side, n) = if p.side() == DiffSide::Original {
                (DiffSide::Modified, self.new)
            } else {
                (DiffSide::Original, self.old)
            };
            DiffLinePosition::new(p.path().clone(), side, n)
        })
    }
}

// Store a self-contained unified excerpt. In particular, a deleted line need
// not have the same number as the next insertion. Gaps get their own headers.
fn quote(mut rows: &[ReviewRow<'_>], end: &DiffLinePosition) -> String {
    let mut out = format!("Review {}:{} ({})", end.path(), end.line(), rows[0].source);
    while !rows.is_empty() {
        let n = rows
            .windows(2)
            .take_while(|pair| pair[0].next() == (pair[1].old, pair[1].new))
            .count()
            + 1;
        let (run, rest) = rows.split_at(n);
        let (old, new) = (run[0].old, run[0].new);
        let (after_old, after_new) = run[n - 1].next();
        let (a, b) = (after_old - old, after_new - new);
        let _ = write!(
            out,
            "\n> @@ -{},{a} +{},{b} @@",
            old.saturating_sub(usize::from(a == 0)),
            new.saturating_sub(usize::from(b == 0))
        );
        for row in run {
            out.push_str("\n> ");
            out.extend(row.line.chars().take(500));
        }
        rows = rest;
    }
    out
}

pub(super) fn selection(
    text: &str,
    range: &DiffLineRange,
) -> Option<(DiffLineRange, String, Option<DiffLinePosition>)> {
    let mut rows = Vec::new();
    let mut reverse = false;
    for row in review_rows(text)
        .filter_map(|(_, row)| row)
        .filter(|r| r.path == range.path().as_str())
    {
        let start = row.matches(range.side(), range.start());
        let end = row.matches(range.end_side(), range.end());
        if rows.is_empty() {
            if !start && !end {
                continue;
            }
            reverse = !start;
        }
        rows.push(row);
        if (reverse && start) || (!reverse && end) {
            let range = if reverse {
                DiffLineRange::new(
                    range.path().clone(),
                    range.end_side(),
                    range.end(),
                    range.start(),
                )
                .with_end_side(range.side())
            } else {
                range.clone()
            };
            let p = anchor(&range);
            return Some((range, quote(&rows, &p), row.opposite(&p)));
        }
    }
    None
}

pub(super) fn anchor(range: &DiffLineRange) -> DiffLinePosition {
    DiffLinePosition::new(range.path().clone(), range.end_side(), range.end())
}

pub(super) fn saved_matches(
    rows: &[ReviewRow<'_>],
    end: &DiffLinePosition,
    note: &api::ReviewNote,
) -> bool {
    if !note.excerpt().starts_with("@@ -") {
        // Drafts from the single-line viewer have no excerpt header.
        let row = rows.last().unwrap();
        return note.quote == review_quote(row.line, row.context(note.original));
    }
    let count = note
        .excerpt()
        .split("\n> ")
        .filter(|s| !s.starts_with("@@ -"))
        .count();
    count > 0 && count <= rows.len() && note.quote == quote(&rows[rows.len() - count..], end)
}
