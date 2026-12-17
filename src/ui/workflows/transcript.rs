use super::*;

pub(super) struct Transcript {
    previous: Option<Id>,
    thread: Id,
    label: String,
}

impl Workspace {
    pub(in crate::ui) fn in_workflow_transcript(&self) -> bool {
        self.workflows
            .as_ref()
            .is_some_and(|p| p.transcript.is_some())
    }

    pub(in crate::ui) fn workflow_transcript_inset(&self, width: f32) -> f32 {
        if self.in_workflow_transcript() && width >= 768. {
            inbox::list_width(width)
        } else {
            0.
        }
    }

    pub(in crate::ui) fn workflow_thread_marker(&self, id: Id) -> Option<Div> {
        let view = self.workflows.as_ref()?.transcript.as_ref()?;
        (view.thread == id).then(|| {
            row()
                .w_full()
                .flex_none()
                .gap(px(10.))
                .mb(px(8.))
                .child(spacer().h(px(1.)).bg(self.edge()))
                .child(
                    row()
                        .min_w_0()
                        .rounded_full()
                        .gap(px(6.))
                        .border_1()
                        .border_color(self.edge())
                        .px(px(10.))
                        .h(px(26.))
                        .text_size(px(11.))
                        .text_color(self.dim())
                        .child(icon("bot").size(px(12.)))
                        .child("Step of the workflow run")
                        .child(div().truncate().opacity(0.72).child(view.label.clone())),
                )
                .child(spacer().h(px(1.)).bg(self.edge()))
        })
    }

    pub(super) fn show_workflow_transcript(
        &mut self,
        run: Id,
        step: &str,
        id: Id,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.state.threads.iter().any(|t| t.id == id) {
            return;
        }
        let Some(mut page) = self.workflows.take() else {
            return;
        };
        if let Some(item) = page.data.runs.iter().find(|r| r.id == run) {
            page.transcript = Some(Transcript {
                previous: self.selected,
                thread: id,
                label: format!("· {} · {step}", item.workflow),
            });
            page.selected = Some(run);
            page.focus_row = false;
            // Reuse the normal conversation, including its draft, live stream,
            // approval and send handling. This nested view owns no history entry.
            self.select(id, false, w, cx);
            self.focus.focus(w, cx);
        }
        self.workflows = Some(page);
    }

    pub(in crate::ui) fn close_workflow_transcript(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.in_workflow_transcript() {
            return;
        }
        let Some(mut page) = self.workflows.take() else {
            return;
        };
        if let Some(view) = page.transcript.take() {
            match view.previous {
                Some(id) if self.state.threads.iter().any(|t| t.id == id) => {
                    self.select(id, false, w, cx)
                }
                _ => self.open_home(false, w, cx),
            }
            page.focus_row = true;
            self.focus.focus(w, cx);
        }
        self.workflows = Some(page);
    }

    pub(super) fn workflow_transcript(
        &self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let body = col().flex_1().min_h_0().min_w_0().overflow_hidden().child(
            row()
                .h(px(36.))
                .flex_none()
                .pl(px(6.))
                .border_b_1()
                .border_color(self.edge())
                .child(
                    self.workflow_button("wf-back-to-run", cx, |this, w, cx| {
                        this.close_workflow_transcript(w, cx)
                    })
                    .child(icon("arrow-left").size(px(14.)).text_color(self.dim()))
                    .child("Back to run")
                    .child(self.workflow_kbd("Esc")),
                ),
        );
        if self.current().is_some_and(|thread| {
            self.workflows
                .as_ref()
                .and_then(|page| page.transcript.as_ref())
                .is_some_and(|view| view.thread == thread.id)
        }) {
            body.child(self.chat(w, cx))
        } else {
            body.child(muted_label("This thread is unavailable.").p(px(16.)))
        }
    }
}
