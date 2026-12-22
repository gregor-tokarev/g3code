use super::super::diff::review::{ReviewLayout, color};
use super::*;
use kit::component::input::{Spacer, SpacerProvider};

pub(in crate::ui) struct FileReview {
    input: Entity<TextareaState>,
    quote: String,
    line: usize,
    pub(super) rows: std::cell::Cell<usize>,
    size: textarea::TextareaSize,
}

struct CommentSpace {
    line: usize,
    rows: usize,
    color: Rgba,
}
impl SpacerProvider for CommentSpace {
    fn spacers(&self, lines: std::ops::Range<usize>, _: &App) -> Vec<Spacer> {
        if !lines.contains(&self.line) {
            return Vec::new();
        }
        vec![Spacer::below(self.line, self.rows).with_background(self.color.into())]
    }
}

impl Document {
    pub(in crate::ui) fn review_text(&self, cx: &App) -> Option<String> {
        let review = self.review.as_ref()?;
        let text = review.input.read(cx).value();
        (!text.trim().is_empty()).then(|| format!("{}\n{}", review.quote, text.trim()))
    }
    pub(in crate::ui) fn reviewing(&self, cx: &App) -> bool {
        self.review
            .as_ref()
            .is_some_and(|r| !r.input.read(cx).value().trim().is_empty())
    }
}

impl Workspace {
    pub(super) fn hover_file_row(&mut self, pos: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        let row = pos.and_then(|p| {
            let doc = self.docs.get(&self.selected?)?;
            if doc.path.is_absolute() || self.current().is_some_and(Thread::conversation_locked) {
                return None;
            }
            let editor = doc.editor.read(cx);
            // Sample the source column, even while the pointer crosses
            // the gutter gap to reach the comment button.
            let hit = editor.hit_test(point(editor.text_bounds()?.left() + px(1.), p.y))?;
            let n = hit.row?;
            let bounds = editor.row_bounds(n)?;
            (!hit.spacer && p.y >= bounds.top() && p.y < bounds.bottom()).then_some(n)
        });
        if self.panel_state.files.hovered_row != row {
            self.panel_state.files.hovered_row = row;
            cx.notify();
        }
    }
    fn start_file_review(
        &mut self,
        line: usize,
        width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self.selected else {
            return;
        };
        let height = self.code_line_height();
        let background = color(!self.state.options.light);
        let Some(doc) = self.docs.get_mut(&id) else {
            return;
        };
        if doc.review.is_some() {
            return;
        }
        let value = doc.editor.read(cx).value();
        let Some(text) = value.split('\n').nth(line) else {
            return;
        };
        let quote = format!(
            "Review {}:{}\n> {}",
            doc.path.display(),
            line + 1,
            text.chars().take(500).collect::<String>()
        );
        let input = cx.new(|cx| TextareaState::new(window, cx).placeholder("Add a comment…"));
        let size = textarea::TextareaSize::new(68.);
        let rows = ((ReviewLayout::new(width - 54.).height(&size) + 24.) / height).ceil() as usize;
        doc.editor.update(cx, |s, cx| {
            s.set_spacer_provider(
                Some(Rc::new(CommentSpace {
                    line,
                    rows,
                    color: background,
                })),
                cx,
            )
        });
        input.update(cx, |s, cx| s.focus(window, cx));
        cx.subscribe(&input, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.draft_generation = this.draft_generation.wrapping_add(1);
            }
            cx.notify()
        })
        .detach();
        doc.review = Some(FileReview {
            input,
            quote,
            line,
            rows: std::cell::Cell::new(rows),
            size,
        });
        self.panel_state.files.hovered_row = None;
        cx.notify();
    }
    fn finish_file_review(&mut self, submit: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.selected.and_then(|id| self.docs.get_mut(&id)) else {
            return;
        };
        let note = doc.review.as_ref().and_then(|review| {
            let text = review.input.read(cx).value();
            (!text.trim().is_empty()).then(|| api::ReviewNote {
                id: Id::new_v4(),
                path: doc.path.display().to_string(),
                line: review.line + 1,
                original: false,
                section: None,
                quote: review.quote.clone(),
                comment: text.trim().to_owned(),
            })
        });
        if submit && note.is_none() {
            return;
        }
        doc.review = None;
        doc.editor
            .update(cx, |s, cx| s.set_spacer_provider(None, cx));
        if let Some(note) = note.filter(|_| submit) {
            self.add_review_note(note, window, cx);
            self.focus_composer(window, cx);
        } else {
            doc.editor.update(cx, |s, cx| s.focus(window, cx));
        }
        cx.notify();
    }
    pub(super) fn file_review_key(
        &mut self,
        k: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(review) = self
            .selected
            .and_then(|id| self.docs.get(&id))
            .and_then(|d| d.review.as_ref())
        else {
            return false;
        };
        if !review.input.read(cx).focus_handle(cx).is_focused(window) {
            return false;
        }
        match k.key.as_str() {
            "escape" => self.finish_file_review(false, window, cx),
            "enter" if k.modifiers.control || k.modifiers.platform => {
                self.finish_file_review(true, window, cx)
            }
            _ => return false,
        }
        true
    }
    pub(super) fn file_review_overlay(
        &self,
        doc: &Document,
        width: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if doc.path.is_absolute() || self.current().is_some_and(Thread::conversation_locked) {
            return None;
        }
        let outer = self.panel_state.files.source_bounds.get();
        let digits = doc
            .editor
            .read(cx)
            .text()
            .lines_len()
            .max(1)
            .ilog10()
            .min(2);
        let gutter = 34. + (self.code_size() * 0.602 * digits as f32).round();
        if let Some(review) = &doc.review {
            let layout = ReviewLayout::new(width - gutter - 24.);
            let h = layout.height(&review.size) + 24.;
            let rows = (h / self.code_line_height()).ceil() as usize;
            if review.rows.replace(rows) != rows {
                doc.editor.update(cx, |s, cx| {
                    s.set_spacer_provider(
                        Some(Rc::new(CommentSpace {
                            line: review.line,
                            rows,
                            color: color(!self.state.options.light),
                        })),
                        cx,
                    )
                });
            }
            let rect = doc.editor.read(cx).row_bounds(review.line);
            let top = rect
                .map_or(0., |b| unscale_px(b.bottom() - outer.top()))
                .clamp(0., (unscale_px(outer.size.height) - h).max(0.));
            let focused = review.input.read(cx).focus_handle(cx).is_focused(window);
            let dark = !self.state.options.light;
            let row_height = rect.map_or(px(0.), |b| b.size.height);
            let bg = self.bg();
            return Some(
                col()
                    .absolute()
                    .occlude()
                    .left_0()
                    .right_0()
                    .top(px(top))
                    .h(px(h))
                    .bg(if dark { rgb(0x2b3b50) } else { rgb(0xe5f3ff) })
                    .px(px(12.))
                    .pl(px(gutter + 12.))
                    .py(px(12.))
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .top_0()
                            .h_full()
                            .w(px(gutter - 2.))
                            .bg(if dark { rgb(0x294967) } else { rgb(0xc8e5ff) }),
                    )
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .top(-row_height)
                            .h(row_height)
                            .bg(if dark {
                                rgba(0x579ffb35)
                            } else {
                                rgba(0x4494ff2b)
                            }),
                    )
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .top(-row_height)
                            .h(row_height)
                            .w(px(gutter - 2.))
                            .bg(rgba(0x3399ee24)),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(px(gutter - 2.))
                            .top(-row_height)
                            .bottom_0()
                            .w(px(2.))
                            .bg(bg),
                    )
                    .child(self.comment_form(
                        &review.input,
                        &review.size,
                        layout,
                        focused,
                        Self::finish_file_review,
                        cx,
                    ))
                    .into_any_element(),
            );
        }
        if !outer.contains(&window.mouse_position()) {
            return None;
        }
        let n = self.panel_state.files.hovered_row?;
        let rect = doc.editor.read(cx).row_bounds(n)?;
        Some(
            row()
                .id("source-line-comment")
                .absolute()
                .occlude()
                .left(px(gutter - 10.))
                .top(rect.top() - outer.top())
                .size(px(20.))
                .rounded(px(5.))
                .bg(rgb(0x009fff))
                .cursor_pointer()
                .justify_center()
                .child(icon("plus").size(px(14.)).text_color(rgb(0x000000)))
                .tooltip(|w, cx| Tooltip::new("Add comment").build(w, cx))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.start_file_review(n, width, window, cx)
                }))
                .into_any_element(),
        )
    }
}
