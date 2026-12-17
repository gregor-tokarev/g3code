use super::*;

impl Workspace {
    pub(in crate::ui) fn review_chip(label: SharedString, selected: bool, cx: &App) -> Div {
        let color = rgb(if Theme::global(cx).is_dark() {
            0xa78bfa
        } else {
            0x7250c5
        });
        row()
            .relative()
            .gap(px(3.))
            .cursor_pointer()
            .text_color(color)
            .when(selected, |s| {
                s.underline().child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(px(6.))
                        .border_2()
                        .border_color(rgb(0x346bf1)),
                )
            })
            .child(icon("message-circle").size(px(14.)).text_color(color))
            .child(div().min_w_0().truncate().child(label))
    }

    pub(in crate::ui) fn review_overlay(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let (note, b) = self.review_preview.as_ref()?;
        let viewport = window.viewport_size();
        let x = (b.center().x - px(192.)).clamp(px(8.), (viewport.width - px(392.)).max(px(8.)));
        let height = px(375.).min(viewport.height - px(16.));
        let y = if b.bottom() + px(2.) + height > viewport.height - px(8.)
            && b.top() > height + px(8.)
        {
            (b.top() - height - px(4.)).max(px(8.))
        } else {
            (b.bottom() + px(2.)).min(viewport.height - height - px(8.))
        };
        let excerpt = note.excerpt();
        let diff = note.section.is_some();
        let n = note.line;
        let header = if excerpt.starts_with('+') {
            format!("@@ -{},0 +{n},1 @@", n.saturating_sub(1))
        } else if excerpt.starts_with('-') {
            format!("@@ -{n},1 +{},0 @@", n.saturating_sub(1))
        } else {
            format!("@@ -{n},1 +{n},1 @@")
        };
        let dark = !self.state.options.light;
        let mut lines = Vec::new();
        if diff {
            if !excerpt.starts_with("@@ -") {
                lines.push(header.as_str());
            }
            lines.extend(excerpt.split("\n> "));
        } else {
            lines.push(excerpt);
        }
        let source = col()
            .py(px(8.))
            .px(px(16.))
            .bg(rgb(if dark { 0x101010 } else { 0xf6f6f6 }))
            .text_size(px(13.))
            .line_height(px(19.5))
            .font_family(self.code_font().to_owned())
            .children(lines.into_iter().enumerate().map(|(i, line)| {
                let color = match (diff, line.as_bytes().first()) {
                    (true, Some(b'@')) => rgb(if dark { 0x59c9a4 } else { 0x00774f }),
                    (true, Some(b'+')) => rgb(if dark { 0x00dca7 } else { 0x00774f }),
                    (true, Some(b'-')) => rgb(if dark { 0xff4d56 } else { 0xb31d28 }),
                    _ => self.fg(),
                };
                row()
                    .items_start()
                    .gap(px(17.))
                    .child(div().text_color(self.dim()).child((i + 1).to_string()))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .whitespace_normal()
                            .text_color(color)
                            .child(line.to_owned()),
                    )
            }));
        Some(
            col()
                .id("review-preview")
                .absolute()
                .occlude()
                .left(x)
                .top(y)
                .w(px(384.))
                .h(height)
                .rounded(px(10.))
                .border_1()
                .border_color(self.edge())
                .bg(self.surface())
                .shadow_lg()
                .p(px(12.))
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    this.review_preview = None;
                    cx.notify();
                }))
                .child(
                    col()
                        .flex_1()
                        .min_h_0()
                        .rounded(px(7.))
                        .gap(px(6.))
                        .p(px(12.))
                        .bg(rgb(if dark { 0x050505 } else { 0xffffff }))
                        .text_color(self.fg())
                        .child(
                            div()
                                .text_size(px(12.))
                                .line_height(px(16.))
                                .font_weight(FontWeight::MEDIUM)
                                .truncate()
                                .child(note.path.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(11.))
                                .line_height(px(14.))
                                .text_color(self.dim())
                                .child(note.subtitle()),
                        )
                        .child(
                            div()
                                .id("preview-comment")
                                .max_h(px(90.))
                                .overflow_y_scroll()
                                .text_size(px(14.))
                                .line_height(px(20.))
                                .child(note.comment.clone()),
                        )
                        .child(
                            col()
                                .id("preview-source")
                                .overflow_y_scroll()
                                .border_1()
                                .border_color(self.edge())
                                .rounded(px(6.))
                                .mt(px(4.))
                                .flex_1()
                                .min_h_0()
                                .child(source),
                        ),
                ),
        )
    }

    pub(in crate::ui) fn add_review_note(
        &mut self,
        note: api::ReviewNote,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut text = self.composer.read(cx).value().to_string();
        let mut caret = self.composer.read(cx).selected_range().end;
        if !text.is_char_boundary(caret) {
            caret = text.len();
        }
        if let Some((span, _)) =
            api::reviews(&text).find(|(span, _)| span.start < caret && span.end > caret)
        {
            caret = span.end;
        }
        let mut insert = note.marker();
        if caret > 0 && !text[..caret].ends_with(char::is_whitespace) {
            insert.insert(0, ' ');
        }
        insert.push(' ');
        let end = caret + insert.len();
        text.insert_str(caret, &insert);
        self.replace_draft(text, w, cx);
        self.composer
            .update(cx, |s, cx| s.set_selected_range(end..end, cx));
    }
    pub(in crate::ui) fn remove_review_note(
        &mut self,
        id: Id,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut text = self.composer.read(cx).value().to_string();
        let Some((mut span, _)) = api::reviews(&text).find(|(_, note)| note.id == id) else {
            return;
        };
        if text[span.end..].starts_with(' ') {
            span.end += 1;
        }
        text.replace_range(span, "");
        self.review_preview = None;
        self.replace_draft(text, w, cx);
    }
}
