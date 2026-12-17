use super::*;
use kit::component::tooltip::Tooltip;
use std::time::{Duration, Instant};

/// The transient card and the form's validation text have different lifetimes.
pub(in crate::ui::settings::system::environments) struct Notice {
    message: String,
    remaining: Duration,
    timer: Option<(Instant, Task<()>)>,
    copied: Option<Task<()>>,
}

impl EnvironmentState {
    pub(super) fn connection_error(&mut self, message: String, cx: &mut Context<Workspace>) {
        self.error = Some(message.clone());
        if matches!(&self.dialog, Some(Form::Add(form)) if !form.ssh) {
            self.notice = Some(Notice {
                message,
                remaining: Duration::from_secs(5),
                timer: None,
                copied: None,
            });
            self.resume_notice(cx);
        }
    }

    fn resume_notice(&mut self, cx: &mut Context<Workspace>) {
        let Some(card) = &mut self.notice else { return };
        let remaining = card.remaining;
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(remaining).await;
            let _ = this.update(cx, |this, cx| {
                this.preferences.environment.notice = None;
                cx.notify();
            });
        });
        card.timer = Some((Instant::now(), task));
    }

    fn copy_error(&mut self, cx: &mut Context<Workspace>) {
        let Some(card) = &mut self.notice else { return };
        cx.write_to_clipboard(ClipboardItem::new_string(card.message.clone()));
        card.copied = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(2)).await;
            let _ = this.update(cx, |this, cx| {
                if let Some(card) = &mut this.preferences.environment.notice {
                    card.copied = None;
                    cx.notify();
                }
            });
        }));
    }
}

impl Workspace {
    pub(in crate::ui) fn connection_notice(&self, cx: &Context<Self>) -> Option<Stateful<Div>> {
        let card = self.preferences.environment.notice.as_ref()?;
        let inset = px(if self.preferences.phone { 16. } else { 32. });
        let copied = card.copied.is_some();
        let label = if copied { "Copied error" } else { "Copy error" };
        Some(
            row()
                .id("backend-error")
                .occlude()
                .absolute()
                .right(inset)
                .left(inset)
                .ml_auto()
                .top(px(52.) + inset)
                .max_w(px(360.))
                .pl(px(14.))
                .pr(px(24.))
                .py(px(12.))
                .gap(px(8.))
                .text_size(px(14.))
                .line_height(px(20.))
                .bg(self.surface())
                .text_color(self.fg())
                .border_1()
                .border_color(self.edge())
                .rounded(px(8.))
                .shadow_xl()
                .on_click(|_, _, cx| cx.stop_propagation())
                .on_hover(cx.listener(|this, hovering: &bool, _, cx| {
                    let state = &mut this.preferences.environment;
                    if !*hovering {
                        state.resume_notice(cx);
                    } else if let Some(card) = &mut state.notice
                        && let Some((start, _)) = card.timer.take()
                    {
                        card.remaining = card.remaining.saturating_sub(start.elapsed());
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
                                .child(icon("circle-alert").text_color(rgb(0xff323c)))
                                .child("Could not add backend"),
                        )
                        .child(
                            div()
                                .whitespace_normal()
                                .text_color(self.dim())
                                .child(card.message.clone()),
                        ),
                )
                .child(
                    self.settings_click("copy-backend-error", cx, |this, _, cx| {
                        this.preferences.environment.copy_error(cx);
                    })
                    .size(px(20.))
                    .rounded(px(6.))
                    .aria_label(label)
                    .tooltip(move |w, cx| Tooltip::new(label).build(w, cx))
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
                    self.settings_click("dismiss-backend-error", cx, |this, _, _| {
                        this.preferences.environment.notice = None;
                    })
                    .absolute()
                    .top(px(-6.))
                    .right(px(-6.))
                    .size(px(24.))
                    .aria_label("Close")
                    .rounded_full()
                    .bg(self.surface())
                    .border_1()
                    .border_color(self.settings_line())
                    .child(icon("x").size(px(12.))),
                ),
        )
    }
}
