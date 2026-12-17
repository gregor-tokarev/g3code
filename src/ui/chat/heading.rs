use super::*;
use std::sync::Arc;
use unicode_segmentation::UnicodeSegmentation;

#[derive(gpui::IntoElement)]
struct Heading {
    text: SharedString,
    size: f32,
    available: f32,
}

impl RenderOnce for Heading {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let style = window.text_style();
        let mut run = style.to_run(self.text.len());
        if let Some(line) = &mut run.underline {
            line.thickness = px(2.);
        }
        let mut line =
            window
                .text_system()
                .shape_line(self.text.clone(), px(self.size), &[run], None);
        let tracking = px(self.size * -0.025);
        let starts = self
            .text
            .grapheme_indices(true)
            .map(|(i, _)| i)
            .collect::<Vec<_>>();
        let width = line.width + tracking * starts.len() as f32;
        if width > px(self.available) || width <= px(0.) {
            return self.text.into_any_element();
        }
        // with_len makes a private copy of the shared layout. Apply tracking
        // after shaping so ligatures and combining marks stay together.
        line = line.with_len(self.text.len());
        let Some(layout) = Arc::get_mut(&mut *line) else {
            return self.text.into_any_element();
        };
        layout.width = width;
        for run in &mut layout.runs {
            let mut glyphs = std::mem::take(&mut run.glyphs).into_vec();
            for glyph in &mut glyphs {
                let index = starts
                    .partition_point(|i| *i <= glyph.index)
                    .saturating_sub(1);
                glyph.position.x += tracking * index as f32;
            }
            run.glyphs = glyphs.into_iter().collect();
        }
        canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                let _ = line.paint(
                    bounds.origin,
                    bounds.size.height,
                    TextAlign::Left,
                    None,
                    window,
                    cx,
                );
            },
        )
        .w(width)
        .h(px(if self.size == 24. { 32. } else { 36. }))
        .into_any_element()
    }
}

impl Workspace {
    pub(super) fn draft_heading_text(&self, text: String, size: f32, available: f32) -> AnyElement {
        if self.selected_labels.is_some() || text.contains(['\r', '\n']) {
            return self.desktop_label(text);
        }
        Heading {
            text: text.into(),
            size,
            available,
        }
        .into_any_element()
    }
}
