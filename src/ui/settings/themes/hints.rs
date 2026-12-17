use super::*;
use std::time::{Duration, Instant};

impl Workspace {
    // Keyboard navigation needs a hint even when the pointer is elsewhere.
    pub(in crate::ui::settings) fn theme_hint(
        &self,
        button: Stateful<Div>,
        id: impl Into<SharedString>,
        text: impl Into<SharedString>,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let id = id.into();
        let label = id.starts_with("theme-label-");
        let focus = self.preferences.discovery.control(&id, cx);
        let keyboard = window.last_input_was_keyboard() && focus.is_focused(window);
        let pointer = self
            .preferences
            .themes
            .hint
            .as_ref()
            .is_some_and(|(key, since)| {
                key == &id && since.elapsed() >= Duration::from_millis(300)
            });
        let state = &self.preferences.themes;
        let show = (keyboard || pointer)
            && !state.modal()
            && state
                .draft
                .as_ref()
                .is_none_or(|d| id.starts_with("editor-hint-") && d.picker.is_none());
        button
            .track_focus(&focus)
            .on_hover(cx.listener(move |s, over: &bool, _, cx| {
                let hint = &mut s.preferences.themes.hint;
                if *over {
                    *hint = Some((id.clone(), Instant::now()));
                    cx.spawn(async move |weak, cx| {
                        cx.background_executor()
                            .timer(Duration::from_millis(310))
                            .await;
                        let _ = weak.update(cx, |_, cx| cx.notify());
                    })
                    .detach();
                } else if hint.as_ref().is_some_and(|(current, _)| current == &id) {
                    *hint = None;
                    cx.notify();
                }
            }))
            .when(show, |s| {
                s.child(
                    deferred(
                        div()
                            .absolute()
                            .when_else(
                                label,
                                |s| s.left(px(118.)).top(px(-94.)),
                                |s| s.left(relative(0.5)).top(px(-4.)),
                            )
                            .child(
                                anchored()
                                    .anchor(Anchor::BottomCenter)
                                    .snap_to_window_with_margin(px(6.))
                                    .child(
                                        div()
                                            .max_w(px(320.))
                                            .rounded(px(6.))
                                            .border_1()
                                            .border_color(self.edge())
                                            .shadow_md()
                                            .bg(self.scheme_color("surfaceOverlay", self.surface()))
                                            .text_color(self.fg())
                                            .font_weight(FontWeight::NORMAL)
                                            .text_size(px(12.))
                                            .line_height(px(16.))
                                            .whitespace_normal()
                                            .px(px(8.))
                                            .py(px(4.))
                                            .child(text.into()),
                                    ),
                            ),
                    )
                    .priority(7),
                )
            })
    }
}
