use super::*;
use std::time::{Duration, Instant};

enum ChatNotice {
    StillSending,
    TitleFailure(String),
}

struct Notice {
    id: Id,
    until: Instant,
    kind: ChatNotice,
}

// Keep these short-lived notices separate from persistent server errors.
#[derive(Default)]
pub(super) struct SendNotices {
    visible: Vec<Notice>,
    paused: Option<Instant>,
    timer: Option<Task<()>>,
}

impl SendNotices {
    pub(super) fn fingerprint(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.visible.len().hash(&mut h);
        for notice in &self.visible {
            notice.id.hash(&mut h);
        }
        self.paused.is_some().hash(&mut h);
        h.finish()
    }
}

impl Workspace {
    pub(in crate::ui) fn still_sending(&mut self, cx: &mut Context<Self>) {
        self.push_chat_notice(ChatNotice::StillSending, cx);
    }

    pub(in crate::ui) fn title_failure(&mut self, detail: &str, cx: &mut Context<Self>) {
        self.push_chat_notice(ChatNotice::TitleFailure(detail.to_owned()), cx);
    }

    fn push_chat_notice(&mut self, kind: ChatNotice, cx: &mut Context<Self>) {
        let stack = &mut self.queue.notices;
        let now = stack.paused.unwrap_or_else(Instant::now);
        stack.visible.insert(
            0,
            Notice {
                id: Id::new_v4(),
                until: now + Duration::from_secs(5),
                kind,
            },
        );
        stack.visible.truncate(3);
        self.schedule_send_notice(cx);
    }

    fn dismiss_chat_notice(&mut self, id: Id, cx: &mut Context<Self>) {
        self.queue.notices.visible.retain(|card| card.id != id);
        self.schedule_send_notice(cx);
        cx.stop_propagation();
    }

    fn schedule_send_notice(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let stack = &mut self.queue.notices;
        stack.timer = None;
        let Some(expiry) = stack.visible.last().map(|notice| notice.until) else {
            stack.paused = None;
            return;
        };
        if stack.paused.is_some() {
            return;
        }
        stack.timer = Some(cx.spawn(async move |weak, cx| {
            cx.background_executor()
                .timer(expiry.saturating_duration_since(Instant::now()))
                .await;
            let _ = weak.update(cx, |this, cx| {
                let now = Instant::now();
                this.queue.notices.visible.retain(|card| card.until > now);
                this.schedule_send_notice(cx);
            });
        }));
    }

    fn copy_title_failure(&self, id: Id, detail: String, cx: &Context<Self>) -> Stateful<Div> {
        let key = (id, "title-error");
        let copied = self.copied_messages.contains_key(&key);
        let button = row()
            .id(format!("copy-title-error-{id}"))
            .aria_label(if copied { "Copied error" } else { "Copy error" })
            .focusable()
            .tab_stop(true)
            .focus_visible(|s| s.shadow(self.inset_focus_ring(0.)))
            .flex_none()
            .size(px(20.))
            .justify_center()
            .rounded(px(6.))
            .cursor_pointer()
            .hover(|s| s.bg(self.over()))
            .child(
                icon(if copied { "check" } else { "copy" })
                    .size(px(12.))
                    .text_color(if copied {
                        rgb(0x00bc90)
                    } else {
                        self.dim().opacity(0.8)
                    }),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                cx.write_to_clipboard(ClipboardItem::new_string(detail.clone()));
                this.indicate_copied(key, cx);
            }));
        button.when(!copied, |s| action_hint(s, "Copy error"))
    }

    pub(in crate::ui) fn send_notices(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let stack = &self.queue.notices;
        let newest = stack.visible.first()?.id;
        let expanded = stack.paused.is_some();
        let viewport = window.viewport_size().width;
        let inset = px(if viewport < px(640.) { 16. } else { 32. });
        let width = (viewport - inset * 2.).min(px(360.)).max(px(0.));
        let mut list = col()
            .id("send-notices")
            .absolute()
            .top(px(52.) + inset)
            .right(inset)
            .w(width)
            .gap(px(12.))
            .occlude()
            .on_hover(cx.listener(|this, over: &bool, _, cx| {
                let stack = &mut this.queue.notices;
                if *over {
                    stack.paused.get_or_insert_with(Instant::now);
                } else if let Some(paused) = stack.paused.take() {
                    let elapsed = paused.elapsed();
                    for card in &mut stack.visible {
                        card.until += elapsed;
                    }
                }
                this.schedule_send_notice(cx);
            }));
        let border = self.fg().opacity(0.1);
        let card = || {
            col()
                .relative()
                .rounded(px(8.))
                .bg(self.surface())
                .border_1()
                .border_color(border)
                .shadow_xl()
        };
        if !expanded {
            for i in (1..stack.visible.len()).rev() {
                let scale = 1. - i as f32 * 0.1;
                list = list.child(
                    card()
                        .absolute()
                        .left(width * ((1. - scale) / 2.))
                        .w(width * scale)
                        .bottom(px(-12. * i as f32))
                        .h(px(56.)),
                );
            }
        }
        for notice in &stack.visible {
            let id = notice.id;
            if !expanded && id != newest {
                break;
            }
            let (title, detail, glyph, color, copy) = match &notice.kind {
                ChatNotice::StillSending => (
                    "Still sending your previous message.",
                    "Send again once it goes through or fails.",
                    "info",
                    rgb(0x2687fe),
                    None,
                ),
                ChatNotice::TitleFailure(detail) => (
                    "Failed to regenerate thread title",
                    detail.as_str(),
                    "circle-alert",
                    rgb(0xff323c),
                    Some(self.copy_title_failure(id, detail.clone(), cx)),
                ),
            };
            let content = col()
                .min_w_0()
                .flex_1()
                .gap(px(2.))
                .child(
                    row()
                        .gap(px(8.))
                        .when(copy.is_none(), |s| s.pr(px(24.)))
                        .font_weight(weight())
                        .child(icon(glyph).text_color(color))
                        .child(div().min_w_0().child(title)),
                )
                .child(div().text_color(self.dim()).child(detail.to_owned()));
            list = list.child(
                card()
                    .id(format!("chat-notice-{id}"))
                    .on_key_down(cx.listener(move |this, e: &KeyDownEvent, _, cx| {
                        if e.keystroke.key == "escape" {
                            this.dismiss_chat_notice(id, cx);
                        }
                    }))
                    .w_full()
                    .pl(px(14.))
                    .pr(px(if copy.is_some() { 24. } else { 14. }))
                    .py(px(12.))
                    .text_size(px(14.))
                    .line_height(px(20.))
                    .text_color(self.fg())
                    .child(row().gap(px(8.)).child(content).children(copy))
                    .child(
                        row()
                            .id(format!("dismiss-send-{id}"))
                            .group("dismiss-send")
                            .aria_label("Dismiss notification")
                            .focusable()
                            .tab_stop(true)
                            .focus_visible(|s| s.shadow(self.inset_focus_ring(0.)))
                            .absolute()
                            .right(px(-6.))
                            .top(px(-6.))
                            .size(px(24.))
                            .rounded_full()
                            .justify_center()
                            .cursor_pointer()
                            .bg(self.surface())
                            .border_1()
                            .border_color(self.edge())
                            .child(
                                icon("x")
                                    .size(px(12.))
                                    .text_color(self.dim())
                                    .group_hover("dismiss-send", |s| s.text_color(self.fg())),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.dismiss_chat_notice(id, cx);
                            })),
                    ),
            );
        }
        Some(list)
    }
}
