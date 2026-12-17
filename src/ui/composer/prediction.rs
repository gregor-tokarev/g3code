use super::*;

impl Workspace {
    // Re-read every guard on both pointer and keyboard activation. A late hint
    // click must not update a different thread or overwrite a new draft.
    pub(in crate::ui) fn offered_prompt(&self, cx: &App) -> Option<&PromptSuggestion> {
        let thread = self.current()?;
        let id = thread.id;
        if !self.state.options.suggest_next_prompt(thread.project)
            || thread.running
            || thread.unsent
            || thread.sessions.is_empty()
            || self.disconnected
            || self.completion.is_some()
            || self.questions.contains_key(&id)
            || self.setting_up.contains_key(&id)
            || self.rewinding.values().any(|t| *t == id)
            || self.submissions.values().any(|(t, ..)| *t == id)
            || self.attachments.get(&id).is_some_and(|a| !a.is_empty())
            || !self.composer.read(cx).value().is_empty()
            || !self.provider_enabled(&self.selection.provider)
            || !self
                .state
                .providers
                .iter()
                .any(|p| p.name == self.selection.provider && p.installed)
        {
            return None;
        }
        self.state
            .suggestions
            .get(&id)
            .filter(|s| self.dismissed_prompts.get(&id) != Some(&s.turn))
    }

    pub(in crate::ui) fn prediction_key(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !matches!(key, "escape" | "tab" | "right") {
            return false;
        }
        let Some(offer) = self.offered_prompt(cx) else {
            return false;
        };
        if key == "escape" {
            self.dismissed_prompts
                .insert(self.selected.unwrap(), offer.turn);
        } else {
            self.replace_draft(offer.text.clone(), window, cx);
        }
        cx.notify();
        true
    }

    pub(in crate::ui) fn prediction_hint(
        &self,
        offer: &PromptSuggestion,
        cx: &Context<Self>,
    ) -> Div {
        let turn = offer.turn;
        let owner = self.selected;
        row()
            .absolute()
            .top(px(8.))
            .left(px(10.))
            .right(px(10.))
            .gap(px(8.))
            .text_color(self.dim())
            .child(div().min_w_0().truncate().child(offer.text.clone()))
            .child(
                row()
                    .id("prompt-suggestion")
                    .aria_label("Use suggested prompt")
                    .flex_none()
                    .h(px(18.))
                    .px(px(5.))
                    .text_size(px(11.))
                    .line_height(px(16.))
                    .rounded(px(4.))
                    .border_1()
                    .border_color(self.fg().opacity(0.15))
                    .cursor_pointer()
                    .hover(|s| s.text_color(self.fg()))
                    .child("⇥ Tab")
                    .on_mouse_down(MouseButton::Left, |_, w, cx| {
                        w.prevent_default();
                        cx.stop_propagation();
                    })
                    .on_click(cx.listener(move |this, _, w, cx| {
                        cx.stop_propagation();
                        if this.selected == owner
                            && this.offered_prompt(cx).is_some_and(|s| s.turn == turn)
                        {
                            this.prediction_key("tab", w, cx);
                        }
                    })),
            )
    }
}
