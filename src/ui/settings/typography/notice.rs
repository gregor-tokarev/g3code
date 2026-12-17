use super::*;
use std::time::{Duration, Instant};

const DETAIL: &str = "Code and terminal need a fixed-width font, so the current font was kept.";

pub(super) struct Notice {
    family: String,
    remaining: Duration,
    timer: Option<(Instant, Task<()>)>,
    copied: Option<Task<()>>,
}

impl FontState {
    pub(super) fn warn(&mut self, family: &str, cx: &mut Context<Workspace>) {
        let mut notice = Notice {
            family: family.to_owned(),
            remaining: Duration::from_secs(5),
            timer: None,
            copied: None,
        };
        notice.resume(cx);
        self.notice = Some(notice);
    }
}

impl Notice {
    fn resume(&mut self, cx: &mut Context<Workspace>) {
        let wait = self.remaining;
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update(cx, |this, cx| {
                this.preferences.fonts.notice = None;
                cx.notify();
            });
        });
        self.timer = Some((Instant::now(), task));
    }

    fn copy(&mut self, cx: &mut Context<Workspace>) {
        cx.write_to_clipboard(ClipboardItem::new_string(DETAIL.to_owned()));
        self.copied = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(2)).await;
            let _ = this.update(cx, |this, cx| {
                if let Some(note) = &mut this.preferences.fonts.notice {
                    note.copied = None;
                    cx.notify();
                }
            });
        }));
    }
}

impl Workspace {
    pub(super) fn font_notice(&self, w: &Window, cx: &Context<Self>) -> Option<impl IntoElement> {
        let note = self.preferences.fonts.notice.as_ref()?;
        let right = if self.preferences.phone { 14. } else { 32. };
        let width = unscale_px(w.viewport_size().width);
        let copied = note.copied.is_some();
        let label = if copied { "Copied error" } else { "Copy error" };
        let card = row()
            .id("font-warning")
            .occlude()
            .w(px((width - right * 2.).clamp(120., 360.)))
            .pl(px(14.))
            .pr(px(24.))
            .py(px(12.))
            .gap(px(8.))
            .text_size(px(14.))
            .line_height(px(20.))
            .bg(self.surface())
            .border_1()
            .border_color(self.edge())
            .rounded(px(8.))
            .shadow_xl()
            .on_click(|_, _, cx| cx.stop_propagation())
            .on_hover(cx.listener(|this, over: &bool, _, cx| {
                if let Some(note) = &mut this.preferences.fonts.notice {
                    if !*over {
                        note.resume(cx);
                    } else if let Some((start, _)) = note.timer.take() {
                        note.remaining = note.remaining.saturating_sub(start.elapsed());
                    }
                }
            }))
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(2.))
                    .child(
                        row()
                            .gap(px(8.))
                            .font_weight(weight())
                            .child(icon("circle-alert").size(px(16.)).text_color(rgb(0xff323c)))
                            .child(
                                div()
                                    .min_w_0()
                                    .child(format!("\"{}\" isn't monospace", note.family)),
                            ),
                    )
                    .child(div().text_color(self.dim()).child(DETAIL)),
            )
            .child(
                self.settings_click("copy-font-warning", cx, |this, _, cx| {
                    if let Some(note) = &mut this.preferences.fonts.notice {
                        note.copy(cx);
                    }
                })
                .aria_label(label)
                .tooltip(move |w, cx| Tooltip::new(label).build(w, cx))
                .size(px(20.))
                .rounded(px(6.))
                .child(
                    icon(if copied { "check" } else { "copy" })
                        .size(px(12.))
                        .text_color(if copied {
                            rgb(0x00bc90)
                        } else {
                            self.dim().opacity(0.8)
                        }),
                ),
            )
            .child(
                self.settings_click("dismiss-font-warning", cx, |this, _, _| {
                    this.preferences.fonts.notice = None;
                })
                .aria_label("Close")
                .absolute()
                .top(px(-6.))
                .right(px(-6.))
                .size(px(24.))
                .rounded_full()
                .bg(self.surface())
                .border_1()
                .border_color(self.settings_line())
                .child(icon("x").size(px(12.))),
            );
        Some(
            deferred(
                div().absolute().child(
                    anchored()
                        .position_mode(AnchoredPositionMode::Window)
                        .anchor(Anchor::TopRight)
                        .position(point(px(width - right), px(84.)))
                        .child(card),
                ),
            )
            .priority(6),
        )
    }
}
