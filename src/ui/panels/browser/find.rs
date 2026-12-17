use super::*;

pub(super) struct Find {
    pub(super) input: Entity<InputState>,
    pub(super) result: Option<(u32, u32)>,
}

pub(super) fn search_expression(query: &str, step: i8) -> String {
    // Let Chromium choose a visible match and scroll to it. The query is a
    // JSON value, so quotes in the user's search can never become source.
    format!(
        r#"((query, step) => {{
        const selection = window.getSelection();
        if (!step || !query) selection?.removeAllRanges();
        if (!query || !window.find(query, false, step < 0, true)) return [0, 0];
        const count = text => text.toLowerCase().split(query.toLowerCase()).length - 1;
        const range = selection.getRangeAt(0).cloneRange();
        range.setStart(document.body, 0);
        const total = Math.max(1, count(document.body.innerText));
        return [Math.min(total, Math.max(1, count(range.toString()))), total];
    }})({}, {})"#,
        json!(query),
        step
    )
}

impl Browser {
    fn find_text(&self, text: String, step: i8) {
        if let Some(channel) = &self.channel {
            let _ = channel.try_send(Action::Find(text, step));
        }
    }

    fn step_find(&self, step: i8, cx: &App) {
        if let Some(find) = &self.find {
            self.find_text(find.input.read(cx).value().to_string(), step);
        }
    }
}

impl Workspace {
    pub(in crate::ui) const PREVIEW_FIND_UNAVAILABLE: &'static str =
        "Find on page isn't available for this page";

    pub(super) fn begin_preview_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let browser = &mut self.panel_state.browser;
        if browser.url.is_empty() || browser.error.is_some() {
            self.temporary_notice(Self::PREVIEW_FIND_UNAVAILABLE.into(), cx);
            cx.notify();
            return;
        }
        let tab = self.panel_state.browser_id;
        let find = browser.find.get_or_insert_with(|| {
            let input = cx.new(|cx| InputState::new(window, cx).placeholder("Find in page"));
            cx.subscribe(&input, move |this, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change)
                    && let Some(b) = this.panel_state.browser_tab_mut(tab)
                {
                    b.find_text(input.read(cx).value().to_string(), 0);
                    cx.notify();
                }
            })
            .detach();
            Find {
                input,
                result: None,
            }
        });
        find.input.update(cx, |s, cx| {
            s.focus(window, cx);
            s.select_all(window, cx)
        });
        cx.notify();
    }

    fn close_preview_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let b = &mut self.panel_state.browser;
        b.find = None;
        b.find_text(String::new(), 0);
        if let Some(focus) = &b.focus {
            focus.focus(window, cx);
        }
        cx.notify();
    }

    pub(super) fn preview_find_key(
        &mut self,
        command: Option<&str>,
        k: &Keystroke,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if command == Some("preview.find") {
            self.begin_preview_find(w, cx);
            return true;
        }
        let b = &self.panel_state.browser;
        if let Some(find) = &b.find
            && find.input.read(cx).focus_handle(cx).is_focused(w)
        {
            match k.key.as_str() {
                "enter" => b.step_find(if k.modifiers.shift { -1 } else { 1 }, cx),
                "escape" => self.close_preview_find(w, cx),
                _ => return false,
            }
            return true;
        }
        false
    }

    pub(super) fn preview_find_bar(&self, cx: &Context<Self>) -> Option<Div> {
        let find = self.panel_state.browser.find.as_ref()?;
        let result = find
            .result
            .filter(|_| !find.input.read(cx).value().is_empty());
        let disabled = result.is_none_or(|(_, n)| n == 0);
        let mut bar = row()
            .absolute()
            .occlude()
            .top(px(52.))
            .right(px(12.))
            .w(px(352.))
            .max_w(relative(0.94))
            .h(px(40.))
            .gap(px(4.))
            .rounded(px(8.))
            .px(px(6.))
            .border_1()
            .border_color(self.over())
            .bg(self.surface())
            .shadow_lg()
            .child(
                Input::new(&find.input)
                    .appearance(false)
                    .bordered(false)
                    .flex_1()
                    .min_w_0()
                    .text_size(px(14.)),
            )
            .child(
                div()
                    .min_w(px(40.))
                    .text_center()
                    .text_size(px(12.))
                    .text_color(if disabled && result.is_some() {
                        rgb(0xf55353)
                    } else {
                        self.dim()
                    })
                    .child(result.map_or_else(String::new, |(a, n)| format!("{a}/{n}"))),
            );
        let over = self.over();
        for (i, (name, label, step)) in [
            ("chevron-up", "Previous match", -1),
            ("chevron-down", "Next match", 1),
            ("x", "Close", 0),
        ]
        .into_iter()
        .enumerate()
        {
            bar = bar.child(
                row()
                    .id(("preview-find", i))
                    .aria_label(label)
                    .size(px(24.))
                    .justify_center()
                    .rounded(px(5.))
                    .when(disabled && step != 0, |s| s.opacity(0.5))
                    .when(!disabled || step == 0, |s| {
                        s.cursor_pointer()
                            .hover(move |s| s.bg(over))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if step == 0 {
                                    this.close_preview_find(window, cx)
                                } else {
                                    this.panel_state.browser.step_find(step, cx)
                                }
                            }))
                    })
                    .child(icon(name).size(px(14.))),
            );
        }
        Some(bar)
    }
}
