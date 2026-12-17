use super::*;
use kit::component::Sizable as _;

pub(super) struct InlineReview {
    // The range refers to the Git patch. The editor is anchored to the
    // displayed position, which can differ for a full-file deletion.
    pub range: DiffLineRange,
    pub position: DiffLinePosition,
    pub opposite: Option<DiffLinePosition>,
    pub quote: String,
    pub input: Entity<TextareaState>,
    pub size: textarea::TextareaSize,
    pub detached: bool,
}

pub(super) struct SavedComment {
    pub position: DiffLinePosition,
    note: api::ReviewNote,
    mirror: bool,
}

impl DiffPanelState {
    // Like the split view, pair deletions and insertions by offset. Extra
    // lines keep their hatched spacer and have no review target on that side.
    pub(super) fn index_pairs(&mut self) {
        let mut originals = self.originals.iter();
        let mut deleted = std::collections::VecDeque::new();
        let mut path = None;
        for marker in &self.markers {
            let p = marker.position();
            if path != Some(p.path()) {
                path = Some(p.path());
                deleted.clear();
            }
            let opposite = if marker.label().is_empty() {
                deleted.clear();
                originals.next().map(DiffGutterMarker::position)
            } else if p.side() == DiffSide::Original {
                deleted.push_back(p);
                None
            } else {
                deleted.pop_front()
            };
            if let Some(other) = opposite {
                self.pairs.insert(p.clone(), other.clone());
                self.pairs.insert(other.clone(), p.clone());
            }
        }
    }

    pub(super) fn highlighted(
        &self,
        range: &DiffLineRange,
        split: bool,
    ) -> HashSet<DiffLinePosition> {
        let mut marked = HashSet::new();
        if split && range.side() == range.end_side() {
            for marker in self.markers.iter().chain(&self.originals) {
                let p = marker.position();
                if p.path() == range.path()
                    && p.side() == range.side()
                    && (range.start()..=range.end()).contains(&p.line())
                {
                    marked.insert(p.clone());
                    marked.extend(self.pairs.get(p).cloned());
                }
            }
        } else {
            // Context is represented by its modified position in stacked view.
            let index = |side, n| {
                let p = DiffLinePosition::new(range.path().clone(), side, n);
                self.markers.iter().position(|m| {
                    m.position() == &p
                        || (m.label().is_empty() && self.pairs.get(m.position()) == Some(&p))
                })
            };
            if let (Some(a), Some(b)) = (
                index(range.side(), range.start()),
                index(range.end_side(), range.end()),
            ) {
                for marker in &self.markers[a.min(b)..=a.max(b)] {
                    marked.insert(marker.position().clone());
                    if split {
                        marked.extend(self.pairs.get(marker.position()).cloned());
                    }
                }
            }
        }
        marked
    }
}

// Reserve the same height on the other side without creating a second editor
// or attaching duplicate focus and click handlers to an invisible control.
#[derive(Clone, Copy)]
pub(in crate::ui::panels) enum ReviewLayout {
    SingleRow,
    WrapSubmit,
    WrapButtons,
    Stack,
}

impl ReviewLayout {
    pub(in crate::ui::panels) fn new(available: f32) -> Self {
        if available >= 227. {
            Self::SingleRow
        } else if available >= 153. {
            Self::WrapSubmit
        } else if available >= 132. {
            Self::WrapButtons
        } else {
            Self::Stack
        }
    }

    pub(in crate::ui::panels) fn height(self, size: &textarea::TextareaSize) -> f32 {
        size.height()
            + 6.
            + match self {
                Self::SingleRow => 24.,
                Self::WrapSubmit | Self::WrapButtons => 52.,
                Self::Stack => 84.,
            }
    }
}

// Each side lays out a card immediately after its own source line. Measure
// those two starting points before any adjustment, then move the shorter
// side's card down by the difference. The whole row already has this space.
#[derive(Default, Clone)]
pub(super) struct CardOffsets(Rc<std::cell::RefCell<HashMap<DiffLinePosition, Pixels>>>);

impl CardOffsets {
    pub(super) fn align(
        &self,
        card: Div,
        position: &DiffLinePosition,
        counterpart: &DiffLinePosition,
        tops: &Self,
        background: Rgba,
        inset: f32,
    ) -> Div {
        let offsets = self.0.clone();
        let tops = tops.0.clone();
        let pos = position.clone();
        let opposite = counterpart.clone();
        let shift = offsets.borrow().get(&pos).copied().unwrap_or_default();
        card.relative()
            .mt(shift)
            .when(shift > px(0.), |card| {
                card.child(
                    div()
                        .absolute()
                        .left(px(1. - inset))
                        .right(px(1. - inset))
                        .top(-shift - px(inset))
                        .h(shift)
                        .bg(background),
                )
            })
            .child(
                canvas(
                    move |bounds, window, _| {
                        let mut tops = tops.borrow_mut();
                        if tops.contains_key(&pos) {
                            return;
                        }
                        let top = bounds.top() - shift;
                        tops.insert(pos.clone(), top);
                        if let Some(other) = tops.get(&opposite) {
                            let diff = *other - top;
                            let mut offsets = offsets.borrow_mut();
                            for (p, delta) in [(&pos, diff), (&opposite, -diff)] {
                                let next = delta.max(px(0.));
                                if offsets.get(p).copied().unwrap_or_default() != next {
                                    offsets.insert(p.clone(), next);
                                    window.refresh();
                                }
                            }
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
    }
}

pub(in crate::ui::panels) fn color(dark: bool) -> Rgba {
    rgb(if dark { 0x060e15 } else { 0xe5f3ff })
}

impl Workspace {
    // Compare the entire saved excerpt against the patch ending at the
    // annotation. A refresh must never attach a note to unrelated code.
    pub(super) fn saved_reviews(&self, state: &DiffState, cx: &App) -> Vec<SavedComment> {
        let draft = self.composer.read(cx).value();
        let mut pending = HashMap::new();
        for (_, note) in api::reviews(&draft).filter(|(_, n)| n.section.is_some()) {
            let side = if note.original {
                DiffSide::Original
            } else {
                DiffSide::Modified
            };
            let p = DiffLinePosition::new(note.path.clone(), side, note.line);
            if state.has_line(&self.panel_state.diff.display_position(p.clone())) {
                pending.entry(p).or_insert_with(Vec::new).push(note);
            }
        }
        if pending.is_empty() {
            return Vec::new();
        }
        let mut result = Vec::new();
        let mut rows: Vec<ReviewRow<'_>> = Vec::new();
        let mut path = SharedString::default();
        for row in review_rows(&self.diff).filter_map(|(_, row)| row) {
            if row.path != path.as_str() {
                rows.clear();
                path = row.path.to_owned().into();
            }
            rows.push(row);
            for (side, n, skip) in [
                (DiffSide::Original, row.old, '+'),
                (DiffSide::Modified, row.new, '-'),
            ] {
                if row.line.starts_with(skip) {
                    continue;
                }
                let position = DiffLinePosition::new(path.clone(), side, n);
                let Some(notes) = pending.remove(&position) else {
                    continue;
                };
                for note in notes {
                    if !excerpt::saved_matches(&rows, &position, &note) {
                        continue;
                    }
                    if state.mode() == DiffMode::Split
                        && let Some(opposite) = row
                            .opposite(&position)
                            .or_else(|| self.panel_state.diff.pairs.get(&position).cloned())
                        && state.has_line(&opposite)
                    {
                        result.push(SavedComment {
                            position: opposite,
                            note: note.clone(),
                            mirror: true,
                        });
                    }
                    result.push(SavedComment {
                        position: self.panel_state.diff.display_position(position.clone()),
                        note,
                        mirror: false,
                    });
                }
            }
            if pending.is_empty() {
                break;
            }
        }
        result
    }
    pub(super) fn saved_comment(
        &self,
        saved: &SavedComment,
        gutter: gutter::Layout,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let pad = unscale_px(window.rem_size()) * 0.75;
        let note = &saved.note;
        let mirror = saved.mirror;
        let id = note.id;
        let blue = rgb(0x346bf1);
        let dark = !self.state.options.light;
        let group = format!("saved-comment-{id}");
        col()
            .relative()
            .group(group.clone())
            .min_h(px(40. - pad * 2.))
            .justify_center()
            .pl(px(gutter.width - gutter.inset + 13. - pad))
            .pr(px(14. - pad))
            .child(
                div()
                    .absolute()
                    .left(px(-pad - gutter.inset))
                    .right(px(-pad))
                    .top(px(-pad - 1.))
                    .bottom(px(-pad - 1.))
                    .bg(if dark { rgb(0x0b0b0b) } else { self.bg() })
                    .child(
                        div()
                            .absolute()
                            .left(px(gutter.width))
                            .top_0()
                            .bottom_0()
                            .right_0()
                            .when(!mirror, |s| s.border_l_2().border_color(blue.opacity(0.6)))
                            .bg(rgb(match (dark, mirror) {
                                (true, true) => 0x171717,
                                (true, false) => 0x191c20,
                                (false, true) => 0xf7f7f7,
                                (false, false) => 0xf0f5ff,
                            })),
                    ),
            )
            .child(
                row()
                    .relative()
                    .items_start()
                    .when(mirror, |s| s.invisible())
                    .my(px(-2.))
                    .gap(px(10.))
                    .text_size(px(14.))
                    .line_height(px(20.))
                    .font_family(
                        self.preference(
                            "interface-font",
                            if cfg!(target_os = "macos") {
                                ".SystemUIFont"
                            } else {
                                "Inter Variable"
                            },
                        )
                        .to_owned(),
                    )
                    .child(
                        icon("message-circle")
                            .mt(px(3.))
                            .size(px(14.))
                            .text_color(blue),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .whitespace_normal()
                            .child(note.comment.clone()),
                    )
                    .when(mirror, |s| s.child(div().size(px(12.))))
                    .when(!mirror, |s| {
                        s.child(
                            row()
                                .id("remove-comment")
                                .mt(px(4.))
                                .cursor_pointer()
                                .invisible()
                                .group_hover(group, |s| s.visible())
                                .child(icon("trash").size(px(12.)))
                                .tooltip(|w, cx| Tooltip::new("Delete comment").build(w, cx))
                                .on_click(cx.listener(move |this, _, w, cx| {
                                    this.remove_review_note(id, w, cx)
                                })),
                        )
                    }),
            )
    }

    pub(super) fn review_annotation(
        &self,
        annotation: &DiffAnnotation,
        layout: ReviewLayout,
        gutter: gutter::Layout,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let Some(review) = &self.panel_state.diff.review else {
            return div();
        };
        let Some(position) = annotation.position() else {
            return div();
        };
        let pad = unscale_px(window.rem_size()) * 0.75;
        let active = position == &review.position;
        let focused = review.input.read(cx).focus_handle(cx).is_focused(window);
        // GPUI adds a 1px top border outside the annotation slot. Keep the
        // editor 12px from the source and the inside edge of the divider.
        col()
            .relative()
            .min_w_0()
            .w_full()
            .h(px(layout.height(&review.size) + 22. - 2. * pad))
            .pt(px(11. - pad))
            .pl(px(gutter.width - gutter.inset + 11. - pad))
            .pr(px(12. - pad))
            .child(
                div()
                    .absolute()
                    .left(px(-pad - gutter.inset))
                    .right(px(-pad))
                    .top(px(-pad - 1.))
                    .bottom(px(-pad - 1.))
                    .bg(color(!self.state.options.light))
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .w(px(4.))
                            .h_full()
                            .bg(rgb(0x009fff)),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(px(gutter.width - 2.))
                            .w(px(2.))
                            .h_full()
                            .bg(self.bg()),
                    ),
            )
            .when(active, |s| s.child(self.review_entry(layout, focused, cx)))
    }

    pub(super) fn review_entry(
        &self,
        layout: ReviewLayout,
        focused: bool,
        cx: &Context<Self>,
    ) -> Div {
        let Some(review) = &self.panel_state.diff.review else {
            return div();
        };
        self.comment_form(
            &review.input,
            &review.size,
            layout,
            focused,
            Self::finish_review,
            cx,
        )
    }

    pub(in crate::ui::panels) fn comment_form(
        &self,
        input: &Entity<TextareaState>,
        size: &textarea::TextareaSize,
        layout: ReviewLayout,
        focused: bool,
        finish: fn(&mut Self, bool, &mut Window, &mut Context<Self>),
        cx: &Context<Self>,
    ) -> Div {
        let enabled = !input.read(cx).value().trim().is_empty();
        let face = self
            .preference(
                "interface-font",
                if cfg!(target_os = "macos") {
                    ".SystemUIFont"
                } else {
                    "Inter Variable"
                },
            )
            .to_owned();
        let hint_text = if cfg!(target_os = "macos") {
            "⌘ + Enter to send"
        } else {
            "Ctrl + Enter to send"
        };
        let hint = small()
            .h(px(24.))
            .min_w_0()
            .font_weight(FontWeight::NORMAL)
            .text_size(px(10.))
            .line_height(px(12.))
            .text_color(self.dim().opacity(0.7))
            .when(!matches!(layout, ReviewLayout::Stack), |s| {
                s.flex().items_center()
            })
            .child(hint_text);
        let over = self.over();
        let cancel = row()
            .id("review-cancel")
            .text_color(self.dim())
            .cursor_pointer()
            .h(px(24.))
            .px(px(8.))
            .rounded(px(7.))
            .hover(move |s| s.bg(over))
            .child("Cancel")
            .on_click(cx.listener(move |this, _, window, cx| finish(this, false, window, cx)));
        let submit = row()
            .id("review-submit")
            .text_color(rgb(0xffffff))
            .rounded(px(7.))
            .bg(rgb(0x346bf1))
            .when(enabled, |s| {
                s.cursor_pointer().hover(|s| s.bg(rgb(0x2c60dc)))
            })
            .when(!enabled, |s| s.opacity(0.6))
            .h(px(24.))
            .px(px(8.))
            .child("Comment")
            .on_click(cx.listener(move |this, _, window, cx| finish(this, true, window, cx)));
        let actions = col()
            .gap(px(4.))
            .w_full()
            .text_size(px(12.))
            .font_weight(weight());
        let actions = match layout {
            ReviewLayout::SingleRow => actions.child(
                row()
                    .child(hint)
                    .child(spacer())
                    .child(cancel)
                    .child(div().w(px(4.)))
                    .child(submit),
            ),
            ReviewLayout::WrapSubmit => actions
                .child(row().child(hint).child(spacer()).child(cancel))
                .child(row().child(submit)),
            ReviewLayout::WrapButtons => actions
                .child(hint)
                .child(row().gap(px(4.)).child(cancel).child(submit)),
            ReviewLayout::Stack => actions
                .items_start()
                .child(hint.w_full().whitespace_normal().h(px(28.)))
                .child(cancel)
                .child(submit),
        };
        col()
            .font_family(face)
            .w_full()
            .flex_none()
            .gap(px(6.))
            .min_w_0()
            .child(
                row()
                    .w_full()
                    .relative()
                    .h(px(size.height()))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(if focused {
                        rgb(0x346bf1)
                    } else {
                        self.dim().opacity(0.25)
                    })
                    .when(focused, |s| {
                        let inset = self.panel == Some(Panel::Diff);
                        s.shadow(vec![BoxShadow {
                            color: rgba(if inset { 0x346bf13d } else { 0x346bf144 }).into(),
                            offset: Point::default(),
                            blur_radius: px(0.),
                            spread_radius: px(if inset { 4. } else { 2. }),
                            inset,
                        }])
                    })
                    .overflow_hidden()
                    .bg(if self.state.options.light {
                        rgb(0xffffff)
                    } else if self.panel == Some(Panel::Document) {
                        rgb(0x344356)
                    } else {
                        rgb(0x0f161d)
                    })
                    // The native placeholder is one unbroken line. A narrow
                    // split editor may need three rows even for this hint.
                    .when(
                        self.panel == Some(Panel::Diff) && input.read(cx).value().is_empty(),
                        |s| {
                            s.child(
                                div()
                                    .absolute()
                                    .left(px(9.))
                                    .right(px(9.))
                                    .top(px(3.))
                                    .text_size(px(14.))
                                    .line_height(px(20.))
                                    .text_color(self.dim().opacity(0.85))
                                    .whitespace_normal()
                                    .child("Add a comment…"),
                            )
                        },
                    )
                    .child(
                        Textarea::new(input)
                            .appearance(false)
                            .bordered(false)
                            .with_size(kit::component::Size::Small)
                            .w_full()
                            // Small already supplies 8 px horizontal and 2 px
                            // vertical editor insets inside the outer frame.
                            .p(px(1.))
                            .text_size(px(14.))
                            .line_height(px(20.))
                            .aria_label("Add a comment")
                            .h(px(size.height() - 2.)),
                    )
                    .child(size.handle("resize-diff-comment", cx)),
            )
            .child(actions)
    }
}
