use super::*;
use std::{fmt::Write as _, ops::Range};

/// A disclosure in the compact view. Its coordinates are indexes into the
/// original unified patch, never indexes into what is currently visible.
#[derive(Clone, PartialEq)]
pub(super) struct Fold {
    path: SharedString,
    hidden: Range<usize>,
    after: Option<DiffLinePosition>,
    tail: bool,
    resolved: bool,
}

impl Fold {
    pub(super) fn annotation(&self, i: usize) -> DiffAnnotation {
        let id = ("diff-context", i);
        match &self.after {
            Some(pos) => DiffAnnotation::line(id, pos.clone()),
            None => DiffAnnotation::file(id, self.path.clone()),
        }
    }
    pub(super) fn leading(&self) -> bool {
        self.after.is_none()
    }
    pub(super) fn path(&self) -> &SharedString {
        &self.path
    }
}

/// Keep Git's complete source for search, reviews, syntax and expansion.
/// GPUI Kit renders the visible hunks with the original line coordinates,
/// so revealing context never changes a line's identity on either side.
pub(super) struct ContextLines {
    pub files: Vec<DiffFile>,
    pub folds: Vec<Fold>,
    original: Vec<Fold>,
    changes: HashSet<DiffLinePosition>,
}

impl ContextLines {
    pub(super) fn new(files: &[DiffFile], changes: &[DiffLineRange]) -> Option<Self> {
        let changes = changes
            .iter()
            .map(|r| DiffLinePosition::new(r.path().clone(), r.side(), r.start()))
            .collect::<HashSet<_>>();
        let mut folds = Vec::new();
        for file in files
            .iter()
            .filter(|f| f.status() == DiffFileStatus::Modified && !f.is_binary())
        {
            let source = file.source_lines().map(|(p, _)| p).collect::<Vec<_>>();
            if source.is_empty() {
                continue;
            }
            let mut old = 1;
            let mut new = 1;
            let mut start = 0;
            let mut add = |start: usize, end: usize, tail| {
                if start < end || tail {
                    folds.push(Fold {
                        path: file.path().clone(),
                        hidden: start..end,
                        after: start.checked_sub(1).map(|i| source[i].clone()),
                        tail,
                        resolved: false,
                    });
                }
            };
            for (i, pos) in source.iter().enumerate() {
                let original = pos.side() == DiffSide::Original;
                // An ordinary short patch, a PR excerpt or a very large file
                // can omit source entirely. Leave such patches to the native
                // viewer. Never obtain missing context from a different tree.
                if pos.line() != if original { old } else { new } {
                    return None;
                }
                new += usize::from(!original);
                let changed = changes.contains(pos);
                old += usize::from(original || !changed);
                if changed {
                    add(start, i.saturating_sub(3), false);
                    start = (i + 4).min(source.len());
                }
            }
            add(start, source.len(), true);
        }
        Some(Self {
            files: files.to_vec(),
            changes,
            original: folds.clone(),
            folds,
        })
    }

    fn project(&self, file: &DiffFile) -> Option<DiffFile> {
        let mut gaps = self
            .folds
            .iter()
            .filter(|f| f.path == *file.path() && !f.hidden.is_empty())
            .peekable();
        if gaps.peek().is_none() {
            return Some(file.clone());
        }
        let mut patch = format!("--- a/{0}\n+++ b/{0}\n", file.path());
        let (mut old, mut new) = (1usize, 1usize);
        let (mut first_old, mut first_new) = (old, new);
        let mut rows = String::new();
        let flush =
            |patch: &mut String, rows: &mut String, a: usize, b: usize, old: usize, new: usize| {
                if !rows.is_empty() {
                    let _ = writeln!(patch, "@@ -{a},{} +{b},{} @@", old - a, new - b);
                    patch.push_str(rows);
                    rows.clear();
                }
            };
        for (i, (pos, text)) in file.source_lines().enumerate() {
            if let Some(gap) = gaps.peek()
                && gap.hidden.contains(&i)
            {
                if i == gap.hidden.start {
                    flush(&mut patch, &mut rows, first_old, first_new, old, new);
                }
                old += 1;
                new += 1;
                if i + 1 == gap.hidden.end {
                    first_old = old;
                    first_new = new;
                    gaps.next();
                }
                continue;
            }
            let sign = if pos.side() == DiffSide::Original {
                '-'
            } else if self.changes.contains(&pos) {
                '+'
            } else {
                ' '
            };
            old += usize::from(sign != '+');
            new += usize::from(sign != '-');
            let _ = writeln!(rows, "{sign}{text}");
        }
        flush(&mut patch, &mut rows, first_old, first_new, old, new);
        let mut parsed = DiffFile::parse(&patch).ok()?;
        let clipped = parsed.pop()?;
        (parsed.is_empty()
            && clipped.path() == file.path()
            && clipped.additions() == file.additions()
            && clipped.deletions() == file.deletions())
        .then_some(clipped)
    }

    pub(super) fn visible(&self) -> Option<Vec<DiffFile>> {
        self.files.iter().map(|file| self.project(file)).collect()
    }

    fn reveal(&mut self, fold: &Fold) {
        self.folds.retain_mut(|other| {
            if other.path != fold.path {
                return true;
            }
            other.resolved = true;
            !other.hidden.is_empty() && other.hidden != fold.hidden
        });
    }
}

impl DiffPanelState {
    // T3 restores the compact view when a comment is added to the draft.
    // Keep the expanded range containing the target if a revealed line is
    // being reviewed, without changing any other file.
    pub(super) fn review_context(&mut self, pos: &DiffLinePosition, cx: &mut App) {
        let (Some(context), Some(entity)) = (&mut self.context, &self.state) else {
            return;
        };
        if context.original == context.folds {
            return;
        }
        let Some(index) = context
            .files
            .iter()
            .find(|f| f.path() == pos.path())
            .and_then(|file| file.source_lines().position(|(p, _)| p == *pos))
        else {
            return;
        };
        let updated = context
            .original
            .iter()
            .filter(|f| f.path() == pos.path() && !f.hidden.contains(&index));
        if context
            .folds
            .iter()
            .filter(|f| f.path() == pos.path())
            .eq(updated.clone())
        {
            return;
        }
        context.folds.retain(|f| f.path() != pos.path());
        context.folds.extend(updated.cloned());
        let Some(files) = context.visible() else {
            return;
        };
        self.widths = gutter::Widths::new(&files, &self.pairs);
        let files = self.filter.apply(files);
        let state = entity.read(cx);
        let top = state
            .top_visible_line(DiffSide::Modified)
            .or_else(|| state.top_visible_line(DiffSide::Original));
        let first = state
            .files()
            .iter()
            .find(|f| !state.is_file_collapsed(f.path()))
            .and_then(|f| f.source_lines().next())
            .map(|(p, _)| p);
        entity.update(cx, |state, cx| {
            state.set_files(files, cx);
            if top != first {
                state.scroll_to_line(pos.clone(), cx);
            }
        });
    }

    pub(super) fn reveal_position(&mut self, pos: &DiffLinePosition, cx: &mut App) {
        let Some(entity) = self.state.as_ref() else {
            return;
        };
        if !self.filter.visible(pos.path()) {
            entity.update(cx, |state, cx| self.filter.set_hidden(false, state, cx));
        }
        if entity.read(cx).has_line(pos) {
            return;
        }
        let Some(context) = self.context.as_mut() else {
            return;
        };
        context.folds.retain(|f| &f.path != pos.path());
        if let Some(files) = context.visible() {
            self.widths = gutter::Widths::new(&files, &self.pairs);
            let files = self.filter.apply(files);
            entity.update(cx, |state, cx| state.set_files(files, cx));
        }
    }
    fn reveal_fold(&mut self, fold: &Fold, cx: &mut App) {
        let (Some(context), Some(entity)) = (&mut self.context, &self.state) else {
            return;
        };
        let state = entity.read(cx);
        let top = state
            .top_visible_line(DiffSide::Modified)
            .or_else(|| state.top_visible_line(DiffSide::Original));
        let first = state
            .files()
            .iter()
            .find(|f| !state.is_file_collapsed(f.path()))
            .and_then(|f| f.source_lines().next())
            .map(|(pos, _)| pos);
        context.reveal(fold);
        if fold.hidden.is_empty() {
            return;
        }
        let files = context.visible().unwrap_or_else(|| context.files.clone());
        self.widths = gutter::Widths::new(&files, &self.pairs);
        let files = self.filter.apply(files);
        entity.update(cx, |state, cx| {
            state.set_files(files, cx);
            if top != first
                && let Some(pos) = top
            {
                state.scroll_to_line(pos, cx);
            }
        });
    }
}

impl Workspace {
    pub(super) fn context_control(
        &self,
        fold: &Fold,
        split: bool,
        column: f32,
        layout: gutter::Layout,
        cx: &Context<Self>,
    ) -> Div {
        let shift = if split
            && fold
                .after
                .as_ref()
                .is_some_and(|p| p.side() == DiffSide::Modified)
        {
            column + 1.
        } else {
            0.
        };
        let arrow = if fold.tail {
            "chevron-down"
        } else if fold.after.is_none() {
            "chevron-up"
        } else {
            "chevrons-up-down"
        };
        let count = fold.hidden.len();
        let label = if fold.tail && !fold.resolved {
            "More unchanged context may be available".to_owned()
        } else {
            format!(
                "{count} unmodified line{}",
                if count == 1 { "" } else { "s" }
            )
        };
        let over = self.fg().opacity(0.08);
        let fg = self.fg();
        let fold = fold.clone();
        let width = if split { column * 2. + 1. } else { column };
        let bg = self.bg();
        // The compact annotation contributes 20px. A following hunk adds
        // another 3px unless this is the final disclosure in the file.
        div()
            .relative()
            .h(px(if fold.tail { 4. } else { 1. }))
            .child(
                layout.overlay(
                    row()
                        .id("show-context")
                        .absolute()
                        .top(px(-10.))
                        .left(px(-9. - shift - layout.inset))
                        .w(px(width))
                        .h(px(24.))
                        .bg(bg)
                        .px(px(8.))
                        .text_size(px(11.))
                        .text_color(if self.state.options.light {
                            self.dim()
                        } else {
                            rgb(0x818181)
                        })
                        .cursor_pointer()
                        .child(
                            row()
                                .relative()
                                .h(px(24.))
                                .w_full()
                                .gap(px(8.))
                                .rounded(px(6.))
                                .bg(if self.state.options.light {
                                    self.surface()
                                } else {
                                    rgb(0x080808)
                                })
                                .hover(move |s| s.bg(over).text_color(fg))
                                .child(
                                    row()
                                        .h_full()
                                        .flex_none()
                                        .w(px(34.))
                                        .border_r_2()
                                        .border_color(bg)
                                        .justify_center()
                                        .child(icon(arrow).size(px(16.))),
                                )
                                .child(
                                    div()
                                        .min_w_0()
                                        .flex_1()
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .when(split, |s| s.max_w(px((column - 49.).max(0.))))
                                        .child(label),
                                )
                                .when(split, |s| {
                                    // The row is clickable across both panes.
                                    // Keep its label on the original side.
                                    s.child(
                                        div()
                                            .absolute()
                                            .left(px(column - 9.))
                                            .w(px(2.))
                                            .h_full()
                                            .bg(bg),
                                    )
                                }),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.panel_state.diff.reveal_fold(&fold, cx);
                            cx.notify();
                        })),
                    false,
                ),
            )
    }
}
