use super::*;

#[derive(Clone, Default)]
pub(super) struct Widths(Rc<HashMap<SharedString, FileWidth>>);

struct FileWidth {
    gutter: f32,
    plain_columns: Option<usize>,
}

impl FileWidth {
    // Short plain runs can move without influencing the shared wrap width.
    fn fits(&self, column: f32, cell: f32) -> bool {
        self.plain_columns
            .is_some_and(|n| self.gutter + 14. + n as f32 * cell <= column)
    }
}

impl Widths {
    pub(super) fn get(&self, path: &SharedString) -> Option<f32> {
        self.0.get(path).map(|width| width.gutter)
    }

    // Size the number lane from the displayed hunks. A folded tail might
    // contain the first two- or three-digit number in the file. Both sides
    // of unchanged lines share a marker in the unified patch.
    pub(super) fn new(
        files: &[DiffFile],
        pairs: &HashMap<DiffLinePosition, DiffLinePosition>,
    ) -> Self {
        let mut widths = HashMap::with_capacity(files.len());
        // Leave unusually large patches entirely to the virtualized source
        // renderer. Reflow measures both sides of each visible hunk.
        let mut remaining = 32 * 1024usize;
        for file in files {
            let language = file.language();
            let prose = matches!(language.as_str(), "markdown" | "mdx");
            let mut plain_columns = (file.status() == DiffFileStatus::Modified
                && (language.as_str() == "text" || prose))
                .then_some(0);
            let mut bytes = 0;
            let mut last = 0;
            for (pos, text) in file.source_lines() {
                last = last
                    .max(pos.line())
                    .max(pairs.get(&pos).map_or(0, DiffLinePosition::line));
                bytes += text.len();
                plain_columns = plain_columns
                    .filter(|_| text.len() <= 1000 && bytes <= remaining && !text.contains('\t'))
                    .filter(|_| {
                        if prose {
                            // Preserve Markdown highlighting for any markup.
                            text.chars().all(|c| c.is_alphabetic() || " ,.".contains(c))
                        } else {
                            text.is_ascii()
                        }
                    })
                    .map(|n| n.max(text.len()));
            }
            if plain_columns.is_some() {
                remaining -= bytes;
            }
            let gutter = match last {
                0..=9 => 34.,
                10..=99 => 42.,
                _ => 50.,
            };
            widths.insert(
                file.path().clone(),
                FileWidth {
                    gutter,
                    plain_columns,
                },
            );
        }
        Self(Rc::new(widths))
    }
}

// GPUI gives every source row a shared leading inset. For plain text
// we can lay out the selectable run in the file's own lane instead.
// Preserve the original row for wrapping, context and review anchors.
#[derive(Clone, Default)]
pub(super) struct Columns(Rc<HashMap<DiffLinePosition, SharedString>>);

impl Columns {
    pub(super) fn new(
        panel: &DiffPanelState,
        state: &DiffState,
        layout: Layout,
        wrap: bool,
    ) -> Self {
        let mut lines = HashMap::new();
        if wrap && panel.context.is_some() {
            for file in state.files() {
                if state.is_file_collapsed(file.path())
                    || panel.single_column_files.contains_key(file.path())
                    || panel.widths.0.get(file.path()).is_none_or(|w| {
                        w.plain_columns.is_none()
                            || (w.gutter == layout.width
                                && (!layout.reflow || w.fits(layout.column, layout.cell)))
                    })
                    || file
                        .source_lines()
                        .any(|(_, line)| panel.tabs.projected(line))
                {
                    continue;
                }
                for (position, text) in file.source_lines() {
                    lines.insert(position, text.clone());
                }
            }
            for marker in &panel.originals {
                let original = marker.position();
                if let Some(modified) = panel.pairs.get(original)
                    && let Some(text) = lines.get(modified).cloned()
                {
                    lines.insert(original.clone(), text);
                }
            }
        }
        Self(Rc::new(lines))
    }
}

// GPUI reserves a square marker lane, a one-rem change indicator and
// half a rem of padding before the code. Keep its source font and row height
// intact while allowing the number column to grow with the open files.
#[derive(Clone, Copy)]
pub(super) struct Layout {
    pub width: f32,
    pub rem: f32,
    pub inset: f32,
    pub occluded: bool,
    column: f32,
    cell: f32,
    reflow: bool,
}

impl Layout {
    pub fn new(
        panel: &DiffPanelState,
        state: &DiffState,
        height: f32,
        column: f32,
        wrap: bool,
        window: &Window,
        cx: &App,
    ) -> Self {
        if panel.context.is_none() {
            return Self {
                width: 33.,
                rem: 16.,
                inset: 0.,
                occluded: false,
                column: 0.,
                cell: 0.,
                reflow: false,
            };
        }
        let face = cx
            .text_system()
            .resolve_font(&font(Theme::global(cx).mono_font_family.clone()));
        let cell = cx
            .text_system()
            .advance(face, px(height / 1.6), 'M')
            .map_or(height, |v| unscale_px(v.width).ceil());
        let room = if wrap { column } else { 0. };
        let open = state
            .files()
            .iter()
            .filter(|file| !state.is_file_collapsed(file.path()))
            .filter_map(|file| panel.widths.0.get(file.path()));
        let wide = open
            .clone()
            .map(|w| w.gutter)
            .reduce(f32::max)
            .unwrap_or(34.);
        // Give syntax, tabs and wrapping priority for GPUI's shared source
        // position. Other plain files can move in either direction.
        let fixed = open.filter(|w| !w.fits(room, cell)).map(|w| w.gutter);
        let narrow = fixed.clone().reduce(f32::min).unwrap_or(wide);
        let limit = fixed.reduce(f32::max).unwrap_or(wide);
        let width = panel
            .visible_gutter
            .unwrap_or((limit + narrow) / 2.)
            .clamp(narrow, limit);
        // The left half and right gutter share the toolkit's trailing
        // padding. Reserve it for text when an original line could wrap.
        let mut inset = (width + 8. - height - 18.).max(0.);
        if state.mode() == DiffMode::Split && inset > 6. {
            let wrap = column - height - 24.;
            let mut budget = 8192usize;
            for (_, text) in state
                .files()
                .iter()
                .filter(|file| !state.is_file_collapsed(file.path()))
                .flat_map(DiffFile::source_lines)
            {
                if text.contains('\t') || budget < text.len() || wrap <= 0. {
                    inset = 6.;
                    break;
                }
                if text.len() as f32 * height * 0.5 <= wrap + 6. - inset {
                    continue;
                }
                // Measure only the lines that could crowd the center divider.
                // A long but neatly wrapped line can leave ample room.
                budget -= text.len();
                let mut run = window.text_style().to_run(text.len());
                run.font.family = Theme::global(cx).mono_font_family.clone();
                let Ok(lines) = window.text_system().shape_text(
                    text.clone(),
                    px(height / 1.6),
                    &[run],
                    Some(px(wrap)),
                    None,
                ) else {
                    inset = 6.;
                    break;
                };
                for line in lines {
                    let mut start = px(0.);
                    let breaks = line
                        .wrap_boundaries()
                        .iter()
                        .map(|b| line.runs()[b.run_ix].glyphs[b.glyph_ix].position.x)
                        .chain([line.unwrapped_layout.width]);
                    for end in breaks {
                        inset = inset
                            .min((wrap - unscale_px(end - start)).floor() + 4.)
                            .max(6.);
                        start = end;
                    }
                }
                if inset <= 6. {
                    break;
                }
            }
        }
        Self {
            width: wide.min(height + inset + 10.),
            rem: 12.,
            inset,
            occluded: false,
            column: room,
            cell,
            reflow: wrap && state.mode() == DiffMode::Split,
        }
    }

    // Source columns share one viewport, but the digits, comment button
    // and gutter divider belong to their individual files.
    pub(super) fn for_file(mut self, widths: &Widths, path: &SharedString) -> Self {
        if let Some(width) = widths.0.get(path) {
            self.width = if width.fits(self.column, self.cell)
                || (self.reflow
                    && width.plain_columns.is_some()
                    && self.column > width.gutter + 16.)
            {
                width.gutter
            } else {
                self.width.min(width.gutter)
            };
        }
        self
    }

    // Custom controls sit over the toolkit's own gutter and dividers. Clip
    // both their paint and pointer targets to the scrolling list, leaving
    // the pinned header clear as a row moves underneath it.
    pub fn overlay(self, child: impl IntoElement + 'static, header: bool) -> impl IntoElement {
        canvas(
            move |bounds, window, cx| {
                if self.occluded {
                    return;
                }
                let mut mask = window.content_mask();
                mask.bounds.origin.x -= px(self.inset);
                mask.bounds.size.width += px(self.inset);
                if !header {
                    mask.bounds = Self::below_header(mask.bounds);
                }
                if !mask.bounds.intersects(&bounds.dilate(px(32.))) {
                    return;
                }
                let mut layer = div()
                    .relative()
                    .w(bounds.size.width)
                    .h(bounds.size.height)
                    .child(child)
                    .into_any_element();
                layer.layout_as_root(bounds.size.map(AvailableSpace::Definite), window, cx);
                window.defer_draw(layer, bounds.origin, usize::from(header), Some(mask));
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
    }

    pub fn below_header(mut bounds: Bounds<Pixels>) -> Bounds<Pixels> {
        let header = px(32.).min(bounds.size.height);
        bounds.origin.y += header;
        bounds.size.height -= header;
        bounds
    }

    pub fn padding(self) -> f32 {
        self.rem * 0.75
    }
    pub fn separator(self) -> f32 {
        self.rem * 0.25
    }
}

pub(super) struct MarkerView {
    pub hatching: hatching::Hatching,
    pub layout: Layout,
    pub widths: Widths,
    pub columns: Columns,
    pub column: f32,
    pub split: bool,
    pub fg: Rgba,
    pub bg: Rgba,
    pub line_colors: [Rgba; 2],
    pub height: f32,
    pub size: f32,
    pub words: words::Changes,
    pub word_style: words::Style,
    pub entity: Entity<DiffState>,
    pub active: HashSet<DiffLinePosition>,
    pub reviewing: bool,
    pub drag: Drag,
    pub selected: Option<(DiffLinePosition, DiffLineRange)>,
    pub hovered: Option<DiffLinePosition>,
    pub dim: Rgba,
    pub add: Rgba,
    pub remove: Rgba,
    pub dark: bool,
}

// DiffState normalizes its selected range after each move. Keep the actual
// press point for the duration of the drag so upward drags retain their end.
#[derive(Clone, Default)]
pub(super) struct Drag(Rc<std::cell::RefCell<Option<Gesture>>>);

struct Gesture {
    anchor: DiffLinePosition,
    last: DiffLinePosition,
    comment: Option<DiffLineRange>,
}

impl Drag {
    fn begin(
        &self,
        anchor: DiffLinePosition,
        last: DiffLinePosition,
        comment: Option<DiffLineRange>,
    ) {
        self.0.replace(Some(Gesture {
            anchor,
            last,
            comment,
        }));
    }

    pub(super) fn pending(&self) -> Option<DiffLineRange> {
        self.0.borrow().as_ref()?.comment.clone()
    }

    pub(super) fn finish(&self) -> Option<DiffLineRange> {
        self.0.take()?.comment
    }

    pub(super) fn extend(
        &self,
        pointer: Point<Pixels>,
        rows: &hatching::Hatching,
        height: f32,
        state: &Entity<DiffState>,
        cx: &mut App,
    ) {
        if let Some(gesture) = self.0.borrow_mut().as_mut()
            && let Some(pos) = rows.position_at(pointer, height)
            && pos != gesture.last
        {
            state.update(cx, |state, cx| {
                select_line(state, &gesture.anchor, &pos, cx)
            });
            gesture.last = pos;
        }
    }
}

fn select_line(
    state: &mut DiffState,
    anchor: &DiffLinePosition,
    p: &DiffLinePosition,
    cx: &mut Context<DiffState>,
) {
    if anchor.path() == p.path() && (anchor.side() == p.side() || state.mode() == DiffMode::Unified)
    {
        let range = DiffLineRange::new(p.path().clone(), anchor.side(), anchor.line(), p.line())
            .with_end_side(p.side());
        state.set_selected_lines(Some(range), cx);
    }
}

impl MarkerView {
    fn text_width(&self, width: f32, original: bool, text: &str) -> f32 {
        if self.layout.reflow {
            // GPUI derives its font from row height. Keep eight pixels of
            // padding on each side and allow for the two column borders.
            let room = ((self.column - width - 18.) * self.height / (1.6 * self.size))
                .floor()
                .max(1.);
            // Browser pre-wrap hangs the trailing space outside the line.
            // On long paragraphs, counting that space at every break can
            // add a whole row. Give it one cell of the trailing padding.
            let cell = self.layout.cell.max(1.);
            let columns = (self.column - width - 16.) / cell;
            return if text.chars().count() > 2 * columns.ceil() as usize && text.contains(' ') {
                room + cell + 2.
            } else {
                room
            };
        }
        let extra = if self.split && original {
            self.layout.inset
        } else {
            0.
        };
        (self.column - self.layout.width - 14. + extra).max(1.)
    }

    // A wider number lane can push text onto another visual row. Reserve
    // the difference through the same annotation slots as review cards so
    // the virtual list, mouse targets and paired rows move together.
    pub(super) fn continuations(
        &self,
        changes: &[DiffLineRange],
        window: &Window,
        cx: &App,
    ) -> Vec<(DiffLinePosition, f32, Rgba)> {
        let mut rows = Vec::new();
        if !self.layout.reflow || self.columns.0.is_empty() {
            return rows;
        }
        let changed = changes.iter().map(excerpt::anchor).collect::<HashSet<_>>();
        for (p, text) in self.columns.0.iter() {
            let width = self.layout.for_file(&self.widths, p.path()).width;
            let original = p.side() == DiffSide::Original;
            let target = self.text_width(width, original, text);
            if text.len() as f32 * self.layout.cell <= target {
                continue;
            }
            let native = self.column + 0.5 - self.height - 2. * self.layout.rem
                + if original { -1. } else { -self.layout.inset };
            let mut run = window.text_style().to_run(text.len());
            run.font.family = Theme::global(cx).mono_font_family.clone();
            let breaks = |w: f32| {
                window
                    .text_system()
                    .shape_text(
                        text.clone(),
                        px(self.height / 1.6),
                        std::slice::from_ref(&run),
                        Some(px(w.max(1.))),
                        None,
                    )
                    .ok()
                    .and_then(|lines| lines.first().map(|l| l.wrap_boundaries().len()))
            };
            if let Some(wrapped) = breaks(target)
                && wrapped > 0
                && let Some(existing) = breaks(native)
                && wrapped > existing
            {
                let fill = if self.active.contains(p) {
                    review::color(self.dark)
                } else if changed.contains(p) {
                    self.line_colors[usize::from(original)]
                } else {
                    self.bg
                };
                rows.push((p.clone(), (wrapped - existing) as f32 * self.height, fill));
            }
        }
        rows.sort_unstable_by_key(|(p, _, _)| {
            (p.path().clone(), p.line(), p.side() == DiffSide::Modified)
        });
        rows
    }

    pub(super) fn render(&self, marker: &DiffGutterMarker) -> Stateful<Div> {
        let pos = marker.position();
        let changed = !marker.label().is_empty();
        let removed = pos.side() == DiffSide::Original || marker.label().as_str() == "deleted";
        let reviewing = self.active.contains(pos);
        let width = self.layout.for_file(&self.widths, pos.path()).width;
        let shifted = self.columns.0.get(pos);
        let words = self
            .words
            .rounded(pos, reviewing, self.word_style, shifted.is_some());
        let rail = if reviewing {
            rgb(0x009fff)
        } else if removed {
            self.remove
        } else if self.dark && self.add == rgb(0x00dca7) {
            rgb(0x07c480)
        } else {
            self.add
        };
        let ink = if reviewing {
            rgb(if self.dark { 0x69b1ff } else { 0x006abd })
        } else if changed {
            rail
        } else {
            self.dim
        };
        let start = self.drag.clone();
        let press = self.entity.clone();
        let down = pos.clone();
        let selected = self
            .selected
            .as_ref()
            .filter(|(end, _)| end == pos)
            .map(|(_, range)| range);
        let target = selected.cloned();
        let button =
            selected.is_some() || (self.selected.is_none() && self.hovered.as_ref() == Some(pos));
        let quick = !self.reviewing && (button || self.selected.is_none());
        // The first digit of a three-digit number can extend outside
        // GPUI's marker lane. Give every visible digit the same hit area.
        let number = row()
            .id("diff-line-number")
            .absolute()
            .left_0()
            .top_0()
            .w(px(width - 10.))
            .h_full()
            .justify_end()
            .text_color(ink)
            .child(pos.line().to_string())
            .on_mouse_down(MouseButton::Left, move |e, window, cx| {
                cx.stop_propagation();
                let previous = press.read(cx).selected_lines();
                kit::base::TextSelection::clear(window, cx);
                press.update(cx, |state, cx| {
                    window.focus(&state.focus_handle(cx), cx);
                    let anchor = previous
                        .as_ref()
                        .filter(|r| {
                            e.modifiers.shift
                                && r.path() == down.path()
                                && (state.mode() == DiffMode::Unified || r.side() == down.side())
                        })
                        .map_or_else(
                            || down.clone(),
                            |r| DiffLinePosition::new(r.path().clone(), r.side(), r.start()),
                        );
                    if !e.modifiers.shift
                        && previous.is_some_and(|r| {
                            r.start() == r.end()
                                && r.side() == r.end_side()
                                && excerpt::anchor(&r) == down
                        })
                    {
                        state.set_selected_lines(None, cx);
                    } else {
                        select_line(state, &anchor, &down, cx);
                    }
                    start.begin(anchor, down.clone(), None);
                });
            });
        row()
            .id(marker.id().clone())
            .absolute()
            .top_0()
            .left(px(-self.layout.rem * 0.5 - self.layout.inset))
            .w(px(width - 10.))
            .h_full()
            .justify_end()
            .text_color(ink)
            .children(self.hatching.mark(
                pos,
                removed,
                changed,
                reviewing,
                rail,
                if shifted.is_some() {
                    None
                } else {
                    words.clone()
                },
            ))
            .when_some(shifted, |s, text| {
                // Cover the annotation borders beneath wrapped, unchanged
                // rows too. Changed rows keep the rail in their own lane.
                let start = if changed || reviewing {
                    width.min(self.layout.width) + 7.
                } else {
                    0.
                };
                let shift = width + 7. - start;
                let text_width = self.text_width(width, pos.side() == DiffSide::Original, text);
                let fill = if reviewing {
                    review::color(self.dark)
                } else if changed {
                    self.line_colors[usize::from(pos.side() == DiffSide::Original)]
                } else {
                    self.bg
                };
                let height = px(self.height);
                let order = if self.split {
                    ((pos.side() == DiffSide::Modified) as u64) << 32 | pos.line() as u64
                } else if let ElementId::NamedInteger(_, i) = marker.id() {
                    *i
                } else {
                    pos.line() as u64
                };
                s.child(
                    self.layout.overlay(
                        div()
                            .absolute()
                            .left(px(start))
                            .top_0()
                            .w(px((self.column - start).max(1.)))
                            .pl(px(shift))
                            .bg(fill)
                            .when_some(words, |s, (line, color)| {
                                s.child(
                                    canvas(
                                        |_, _, _| {},
                                        move |mut bounds, _, window, cx| {
                                            bounds.size.width = px(text_width);
                                            let style = TextStyleRefinement {
                                                font_family: Some(
                                                    Theme::global(cx).mono_font_family.clone(),
                                                ),
                                                ..Default::default()
                                            };
                                            window.with_text_style(Some(style), |window| {
                                                line.paint(bounds, height, color, window);
                                            });
                                        },
                                    )
                                    .absolute()
                                    .inset_0()
                                    .left(px(shift)),
                                )
                            })
                            .text_color(self.fg)
                            .whitespace_normal()
                            .child(
                                div().w(px(text_width)).child(
                                    kit::base::SelectableText::new("diff-source", text.clone())
                                        .document_order(order),
                                ),
                            ),
                        false,
                    ),
                )
            })
            // The toolkit draws its bar above the ordinary marker lane.
            // Paint digits after the bar mask, followed by the hover button.
            .child(self.layout.overlay(number, false))
            // The plus accepts a press four pixels before its visible edge.
            // The viewport tracks the drag over both digits and text.
            .when(quick, |s| {
                let start = self.drag.clone();
                let press = self.entity.clone();
                let down = pos.clone();
                s.child(
                    self.layout.overlay(
                        row()
                            .id("add-diff-comment")
                            .absolute()
                            .left(px(width - 15.))
                            .top_0()
                            .w(px(23.))
                            .h(px(20.))
                            .cursor_pointer()
                            .aria_label("Add a comment")
                            .when(button, |s| {
                                s.child(
                                    row()
                                        .absolute()
                                        .left(px(4.))
                                        .top_0()
                                        .size(px(20.))
                                        .rounded(px(5.))
                                        .bg(rgb(0x009fff))
                                        .justify_center()
                                        .child(
                                            icon("plus").size(px(14.)).text_color(rgb(0x000000)),
                                        ),
                                )
                            })
                            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                                cx.stop_propagation();
                                if target.is_none() {
                                    kit::base::TextSelection::clear(window, cx);
                                }
                                let range = target.clone().unwrap_or_else(|| {
                                    DiffLineRange::new(
                                        down.path().clone(),
                                        down.side(),
                                        down.line(),
                                        down.line(),
                                    )
                                });
                                press.update(cx, |state, cx| {
                                    window.focus(&state.focus_handle(cx), cx);
                                    state.set_selected_lines(Some(range.clone()), cx);
                                });
                                start.begin(down.clone(), down.clone(), Some(range));
                            }),
                        false,
                    ),
                )
            })
    }
}
