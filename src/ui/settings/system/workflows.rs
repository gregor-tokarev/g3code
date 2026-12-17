use super::*;
const KEEP: &str = "workflowSkippedRunsKept";

impl Workspace {
    pub(in crate::ui) fn workflow_count_changed(&mut self) {
        self.preferences.inputs.remove(KEEP);
    }

    fn configure_workflows(&mut self, enabled: bool, keep: usize) {
        self.preferences.inputs.remove(KEEP);
        self.request(Request::Workflow(WorkflowRequest::Configure {
            enabled,
            keep,
        }));
    }
    pub(super) fn workflow_labs(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        use g3_server::transport::pairing::Scope;
        let enabled = self.state.options.workflows_enabled();
        let keep = self.state.options.workflow_keep();
        let allowed = self.state.client_scopes.as_ref().is_none_or(|scopes| {
            scopes.contains(&Scope::Settings) && scopes.contains(&Scope::TerminalUse)
        });
        let mut rows=col().flex_none().w_full().child(self.settings_row(
            "Workflows",
            "Run multi-step workflows from files in the workflows folder of this server's T3 home. Open them from the command palette. While off, nothing in that folder runs; runs wait until it is on again.",
            self.lab_switch("workflows", enabled, allowed, cx, move |this, _| {
                this.configure_workflows(!enabled, keep);
            }).aria_label("Workflows")
        ));
        if enabled {
            let field = if let Some(input) = self.preferences.inputs.get(KEEP) {
                input.clone()
            } else {
                let input =
                    cx.new(|cx| InputState::new(window, cx).default_value(keep.to_string()));
                cx.subscribe_in(
                    &input,
                    window,
                    |this, field, event: &InputEvent, window, cx| {
                        if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur)
                            && this.preferences.inputs.get(KEEP) == Some(field)
                        {
                            this.preferences.inputs.remove(KEEP);
                            if this.state.options.workflows_enabled()
                                && let Ok(value) = field.read(cx).value().trim().parse::<i64>()
                            {
                                let value = value.clamp(0, 10000) as usize;
                                if value != this.state.options.workflow_keep() {
                                    this.configure_workflows(true, value);
                                }
                            }
                            if matches!(event, InputEvent::PressEnter { .. }) {
                                this.focus.focus(window, cx);
                            }
                        }
                        cx.notify();
                    },
                )
                .detach();
                self.preferences.inputs.insert(KEEP, input.clone());
                input
            };
            let focused = field.read(cx).focus_handle(cx).is_focused(window);
            let reset = (allowed && keep != 500).then(|| {
                self.settings_click("workflows-default", cx, |this, _, _| {
                    this.configure_workflows(true, 500)
                })
                .aria_label("Reset skipped runs kept")
                .size(px(18.))
                .child(icon("rotate-ccw").size(px(12.)))
            });
            rows=rows.child(self.settings_row_with_reset("Skipped runs kept","How many skipped runs each workflow keeps in its history. Older skipped runs are deleted; runs that did something are always kept.",
                row().flex_none().rounded(px(8.)).h(px(28.)).w(px(96.)).bg(self.surface()).border_1().border_color(if focused{self.settings_accent()}else{self.edge()}).child(
                    Input::new(&field).appearance(false).bordered(false).disabled(!allowed).aria_label("Skipped runs kept").text_center().text_size(px(14.)).h(px(26.)).w_full()
                ),reset
            ).border_t_1().border_color(self.settings_line()));
        }
        rows
    }
}
