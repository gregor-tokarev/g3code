use super::*;
use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

// The two virtualized gutters lay out their own rows, including wrapped
// lines. Use their actual paint coordinates rather than guessing text height.
#[derive(Clone)]
pub(super) struct Hatching {
    split: bool,
    layout: gutter::Layout,
    dark: bool,
    lines: [Rgba; 2],
    scrollbar: f32,
    expected_rows: Option<usize>,
    viewport: Rc<std::cell::Cell<Bounds<Pixels>>>,
    modified: Rc<HashSet<SharedString>>,
    rows: Rc<RefCell<BTreeMap<i32, Row>>>,
    header_edges: Rc<RefCell<Vec<Pixels>>>,
    pinned_title: Rc<std::cell::Cell<Option<Bounds<Pixels>>>>,
    reviews: Rc<RefCell<Vec<Bounds<Pixels>>>>,
    spacers: Rc<RefCell<Vec<Bounds<Pixels>>>>,
}

#[derive(Default)]
struct Row {
    bottom: Pixels,
    gutter: f32,
    positions: [Option<DiffLinePosition>; 2],
    original: bool,
    modified: bool,
    changed: bool,
    paired: bool,
    rails: [Option<(Pixels, Rgba)>; 2],
    reviewing: bool,
}

impl Hatching {
    pub(super) fn new(
        files: &[DiffFile],
        split: bool,
        layout: gutter::Layout,
        dark: bool,
        lines: [Rgba; 2],
        scrollbar: f32,
        expected_rows: Option<usize>,
    ) -> Self {
        Self {
            split,
            layout,
            dark,
            lines,
            scrollbar,
            expected_rows,
            viewport: Default::default(),
            modified: Rc::new(
                files
                    .iter()
                    .filter(|f| matches!(f.status(), DiffFileStatus::Modified))
                    .map(|f| f.path().clone())
                    .collect(),
            ),
            rows: Default::default(),
            header_edges: Default::default(),
            pinned_title: Default::default(),
            reviews: Default::default(),
            spacers: Default::default(),
        }
    }
    pub(super) fn mark(
        &self,
        pos: &DiffLinePosition,
        original: bool,
        changed: bool,
        reviewing: bool,
        rail: Rgba,
        words: Option<(Rc<words::Line>, Rgba)>,
    ) -> Option<impl IntoElement + use<>> {
        let rows = self.rows.clone();
        let viewport = self.viewport.clone();
        let source_rows = rows.clone();
        let tint = if reviewing {
            review::color(self.dark)
        } else {
            self.lines[usize::from(original)]
        };
        let paired = self.split && self.modified.contains(pos.path());
        let layout = self.layout;
        let scrollbar = self.scrollbar;
        let position = pos.clone();
        Some(
            canvas(
                move |bounds, _, _| {
                    let mut rows = rows.borrow_mut();
                    let row = rows
                        .entry(unscale_px(bounds.origin.y).round() as i32)
                        .or_default();
                    row.original |= original;
                    row.bottom = row.bottom.max(bounds.bottom());
                    row.positions[usize::from(original)] = Some(position);
                    row.gutter = unscale_px(bounds.size.width) + 10.;
                    row.modified |= !original;
                    row.changed |= changed;
                    row.paired |= paired;
                    row.reviewing |= reviewing;
                    if changed || reviewing {
                        row.rails[usize::from(original)] = Some((bounds.left(), rail));
                    }
                },
                move |bounds, _, window, _| {
                    if !reviewing && !changed {
                        return;
                    }
                    // The marker paints before the source glyphs. Use its
                    // actual virtual row, including continuations, to replace
                    // GPUI's solid text-selection blue on a line selection.
                    // Also cover the shorter half of a wrapped replacement.
                    let viewport = viewport.get();
                    let top = unscale_px(bounds.top()).round() as i32;
                    let bottom = source_rows
                        .borrow()
                        .range((top + 1)..)
                        .next()
                        .map_or(bounds.bottom(), |(n, _)| px(*n as f32));
                    let left = bounds.left();
                    let right = if paired && original {
                        viewport.center().x - px(1.)
                    } else {
                        // Cover the toolkit's own selection to the edge.
                        // Its scrollbar paints above this row.
                        viewport.right() + px(scrollbar)
                    };
                    if right > left {
                        window.paint_quad(fill(
                            Bounds::new(
                                point(left, bounds.top()),
                                size(right - left, bottom - bounds.top()),
                            ),
                            tint,
                        ));
                        if let Some((line, color)) = words {
                            let height = bounds.size.height;
                            let x = left + px(layout.inset + layout.rem * 1.5) + height;
                            let extra = if paired && original { layout.inset } else { 0. };
                            let width = right - x - px(layout.rem * 0.5 - extra);
                            let source = Bounds::new(
                                point(x, bounds.top()),
                                size(width, bottom - bounds.top()),
                            );
                            line.paint(source, height, color, window);
                        }
                    }
                },
            )
            .absolute()
            .inset_0(),
        )
    }

    // Marker lanes are always one line high even when the source wraps.
    // Stop a wrapped row at the next non-source block as well as the next
    // marker, so stripes never run through a review or the next file header.
    pub(super) fn boundary(&self, inset: f32) -> Option<impl IntoElement + use<>> {
        let rows = self.rows.clone();
        Some(
            canvas(
                move |bounds, _, _| {
                    let mut rows = rows.borrow_mut();
                    let row = rows
                        .entry((unscale_px(bounds.origin.y) - inset).round() as i32)
                        .or_default();
                    row.bottom = row.bottom.max(bounds.bottom() + px(inset));
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0(),
        )
    }
    // GPUI lays out the separators outside the custom header's content box.
    // Measure each visible header using its own rem size so these borders
    // blend into the section background at different text scales.
    pub(super) fn header(&self, separate: bool, pinned: bool) -> impl IntoElement + use<> {
        let edges = self.header_edges.clone();
        let pinned_title = self.pinned_title.clone();
        canvas(
            move |bounds, window, _| {
                if pinned {
                    pinned_title.set(Some(bounds));
                }
                let padding = window.rem_size() * 0.25;
                edges
                    .borrow_mut()
                    .extend([bounds.top() - padding - px(1.), bounds.bottom() + padding]);
                if separate {
                    for y in 1..=3 {
                        edges
                            .borrow_mut()
                            .push(bounds.bottom() + padding + px(y as f32));
                    }
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
    }

    // Annotation cards have a border outside the slot GPUI exposes to the
    // renderer. Extend the comment background and gutter to those two edges.
    pub(super) fn review_edges(&self) -> impl IntoElement + use<> {
        let reviews = self.reviews.clone();
        canvas(
            move |bounds, _, _| reviews.borrow_mut().push(bounds),
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
    }

    // An unpaired replacement has no annotation slot in the other column.
    // Size its neutral spacer from the real card, including wrapped text.
    pub(super) fn spacer(&self, pos: &DiffLinePosition) -> Option<impl IntoElement + use<>> {
        if !self.split || !self.modified.contains(pos.path()) {
            return None;
        }
        let spacers = self.spacers.clone();
        Some(
            canvas(
                move |bounds, _, _| spacers.borrow_mut().push(bounds),
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0(),
        )
    }

    // Both hover and gutter drags follow the actual row extent, including
    // any continuation and the taller side of a paired change.
    fn line_at(
        bounds: Bounds<Pixels>,
        rows: &BTreeMap<i32, Row>,
        pointer: Point<Pixels>,
        height: f32,
    ) -> Option<DiffLinePosition> {
        if !gutter::Layout::below_header(bounds).contains(&pointer) {
            return None;
        }
        let y = unscale_px(pointer.y).floor() as i32;
        let (top, row) = rows.range(..=y).next_back()?;
        if rows.range((top + 1)..).next().is_none() && (y - top) as f32 >= height {
            return None;
        }
        if row.paired {
            row.positions[usize::from(pointer.x < bounds.center().x)].clone()
        } else {
            row.positions.iter().flatten().next().cloned()
        }
    }

    pub(super) fn position_at(
        &self,
        pointer: Point<Pixels>,
        height: f32,
    ) -> Option<DiffLinePosition> {
        Self::line_at(self.viewport.get(), &self.rows.borrow(), pointer, height)
    }

    pub(super) fn paint(
        self,
        height: f32,
        bg: Rgba,
        workspace: WeakEntity<Workspace>,
        hovered: Option<DiffLinePosition>,
        widths: gutter::Widths,
        visible_gutter: Option<f32>,
    ) -> impl IntoElement {
        let dark = self.dark;
        let lines = self.lines;
        let viewport = self.viewport.clone();
        let rows = self.rows.clone();
        let expected_rows = self.expected_rows;
        let scrollbar = self.scrollbar;
        let pinned = self.pinned_title.clone();
        canvas(
            move |mut bounds, window, cx| {
                bounds.size.width -= px(scrollbar);
                viewport.set(bounds);
                let body = gutter::Layout::below_header(bounds);
                let rows = rows.borrow();
                // A pinned title means we already scrolled. At the top,
                // compare the actual visible rows to the unfolded patch.
                // Split changes occupy one visual row for two patch lines,
                // whereas split context occurs once in the patch.
                let scrolling = expected_rows.is_some_and(|expected| {
                    pinned.get().is_some()
                        || rows.values().any(|row| row.bottom > bounds.bottom())
                        || rows.len()
                            + rows
                                .values()
                                .filter(|row| row.changed && row.original && row.modified)
                                .count()
                            < expected
                });
                // A median is insensitive to the first or last sliver of
                // a neighbouring file. Keep room for a third digit while
                // any three-digit file is on screen.
                let mut visible = rows
                    .iter()
                    .filter(|(y, _)| {
                        let top = px(**y as f32);
                        top >= body.top() && top < body.bottom()
                    })
                    .filter_map(|(_, row)| {
                        let position = row.positions.iter().flatten().next()?;
                        widths.get(position.path())
                    })
                    .collect::<Vec<_>>();
                visible.sort_unstable_by(f32::total_cmp);
                let preferred = visible
                    .last()
                    .map(|widest| visible[visible.len() / 2].max(widest - 8.));
                // The pointer may stay still while a comment closes or the
                // list scrolls. Resolve it against the newly laid out rows,
                // including the continuation of a wrapped line.
                let pointer = window.mouse_position();
                let current = if window.is_window_hovered() {
                    Self::line_at(bounds, &rows, pointer, height)
                } else {
                    None
                };
                if current != hovered
                    || preferred != visible_gutter
                    || scrolling != (scrollbar > 0.)
                {
                    window.defer(cx, move |_, cx| {
                        let _ = workspace.update(cx, |this, cx| {
                            let panel = &mut this.panel_state.diff;
                            if panel.hovered_line == hovered
                                && panel.visible_gutter == visible_gutter
                            {
                                panel.hovered_line = current;
                                panel.visible_gutter = preferred;
                                panel.scrolling = scrolling;
                                cx.notify();
                            }
                        });
                    });
                }
            },
            move |mut bounds, _, window, _| {
                bounds.size.width -= px(scrollbar);
                let pinned_title = self.pinned_title.get();
                for y in self.header_edges.borrow().iter() {
                    // A scrolling file's header edge must not erase the
                    // pinned title that is sitting in front of it.
                    if *y >= bounds.top()
                        && *y < bounds.bottom()
                        && !pinned_title
                            .is_some_and(|title| *y >= title.top() && *y < title.bottom())
                    {
                        window.paint_quad(fill(
                            Bounds::new(point(bounds.left(), *y), size(bounds.size.width, px(1.))),
                            bg,
                        ));
                    }
                }
                let mask = ContentMask {
                    bounds: gutter::Layout::below_header(bounds),
                };
                window.with_content_mask(Some(mask), |window| {
                    let padding = px(self.layout.padding());
                    for card in self.spacers.borrow().iter() {
                        let column = (bounds.size.width - px(1.)) * 0.5;
                        let left = if card.left() < bounds.center().x {
                            bounds.right() - column
                        } else {
                            bounds.left()
                        };
                        let top = card.top() - padding - px(1.);
                        let h = card.size.height + padding * 2. + px(2.);
                        let gutter = px(self.layout.width).min(column);
                        for (x, width, color) in [
                            (left, gutter, if dark { rgb(0x0b0b0b) } else { bg }),
                            (
                                left + gutter,
                                column - gutter,
                                rgb(if dark { 0x171717 } else { 0xf7f7f7 }),
                            ),
                        ] {
                            window.paint_quad(fill(
                                Bounds::new(point(x, top), size(width, h)),
                                color,
                            ));
                        }
                    }
                    for card in self.reviews.borrow().iter() {
                        let left = card.left() - padding - px(self.layout.inset);
                        let top = card.top() - padding - px(1.);
                        let h = card.size.height + padding * 2. + px(2.);
                        window.paint_quad(fill(
                            Bounds::new(point(left, top), size(px(self.layout.inset), h)),
                            review::color(dark),
                        ));
                        window.paint_quad(fill(
                            Bounds::new(point(left, top), size(px(4.), h)),
                            rgb(0x009fff),
                        ));
                        for y in [card.top() - padding - px(1.), card.bottom() + padding] {
                            for (x, width, color) in [
                                (
                                    left,
                                    card.size.width + padding * 2. + px(self.layout.inset),
                                    review::color(dark),
                                ),
                                (left, px(4.), rgb(0x009fff)),
                                (left + px(self.layout.width - 2.), px(2.), bg),
                            ] {
                                window.paint_quad(fill(
                                    Bounds::new(point(x, y), size(width, px(1.))),
                                    color,
                                ));
                            }
                        }
                    }
                    let rows = self.rows.borrow();
                    let mut visible = rows.iter().peekable();
                    let x = unscale_px(bounds.origin.x);
                    let width = unscale_px(bounds.size.width);
                    let mut ink = PathBuilder::stroke(px(1.));
                    let mut painted = false;
                    while let Some((y, row)) = visible.next() {
                        let top = *y as f32;
                        let bottom = visible
                            .peek()
                            .map_or(top + height, |(next, _)| **next as f32);
                        let h = (bottom - top).min(unscale_px(bounds.size.height));
                        if row.paired && (row.original || row.modified) {
                            let left = bounds.center().x - px(1.);
                            window.paint_quad(fill(
                                Bounds::new(
                                    point(left, px(top)),
                                    size(px(2. + self.layout.inset), px(h)),
                                ),
                                bg,
                            ));
                        }
                        if !row.changed && !row.reviewing {
                            continue;
                        }
                        // Paint from the first visual row to the next measured
                        // boundary. Deleted lines use the same dashed edge as T3.
                        for (side, rail) in row.rails.iter().enumerate() {
                            let Some((left, tint)) = rail else { continue };
                            let fill_color = if row.reviewing {
                                review::color(dark)
                            } else {
                                lines[side]
                            };
                            window.paint_quad(fill(
                                Bounds::new(point(*left, px(top)), size(px(row.gutter), px(h))),
                                fill_color,
                            ));
                            let mut y = 0.;
                            while y < h {
                                let segment = if side == 1 && !row.reviewing { 1. } else { h };
                                window.paint_quad(fill(
                                    Bounds::new(
                                        point(*left, px(top + y)),
                                        size(px(4.), px(segment)),
                                    ),
                                    *tint,
                                ));
                                y += segment + 1.;
                            }
                            // Cover the built-in change bar at the end of the
                            // marker lane. The separator is only two pixels wide.
                            window.paint_quad(fill(
                                Bounds::new(
                                    point(
                                        *left
                                            + px(self.layout.inset + self.layout.rem * 0.5 - 1.)
                                            + px(height),
                                        px(top),
                                    ),
                                    size(px(5.), px(h)),
                                ),
                                fill_color,
                            ));
                            window.paint_quad(fill(
                                Bounds::new(
                                    point(*left + px(row.gutter - 2.), px(top)),
                                    size(px(2.), px(h)),
                                ),
                                bg,
                            ));
                        }
                        if !row.paired || row.original == row.modified {
                            continue;
                        }
                        let column = x + if row.modified { 0. } else { width * 0.5 };
                        let left = column + row.gutter;
                        let right = column + width * 0.5 - 2.;
                        window.paint_quad(fill(
                            Bounds::new(point(px(column), px(top)), size(px(row.gutter), px(h))),
                            if dark { rgb(0x0b0b0b) } else { bg },
                        ));
                        // Empty rows have the same surface as the surrounding
                        // file, even when the toolkit shades the empty column.
                        window.paint_quad(fill(
                            Bounds::new(
                                point(px(left), px(top)),
                                size(px((right - left).max(0.)), px(h)),
                            ),
                            bg,
                        ));
                        // Keep adjacent empty rows on the same stripe grid.
                        let mut x0 = left - h - (top - unscale_px(bounds.top())).rem_euclid(8.);
                        while x0 < right {
                            let x1 = x0.max(left);
                            let x2 = (x0 + h).min(right);
                            if x1 < x2 {
                                ink.move_to(point(px(x1), px(top + h - (x1 - x0))));
                                ink.line_to(point(px(x2), px(top + h - (x2 - x0))));
                                painted = true;
                            }
                            x0 += 8.;
                        }
                    }
                    if painted && let Ok(path) = ink.build() {
                        window.paint_path(
                            path,
                            if dark {
                                rgba(0xffffff1a)
                            } else {
                                rgba(0x00000018)
                            },
                        );
                    }
                });
            },
        )
        .absolute()
        .inset_0()
    }
}
