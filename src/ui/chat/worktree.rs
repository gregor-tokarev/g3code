use super::*;

pub(in crate::ui) struct Setup {
    pub prompt: Id,
    pub started: std::time::Instant,
    pub title: String,
    pub stage: usize,
    pub labels: [String; 5],
    pub details: bool,
    pub info: api::SetupDetails,
}

impl Workspace {
    pub(super) fn setup_card(
        &self,
        thread: &api::Thread,
        job: &Setup,
        text: &str,
        width: f32,
        cx: &Context<Self>,
    ) -> Div {
        let mut body = col()
            .w_full()
            .max_w(px(width))
            .pt(px(24.))
            .text_size(px(14.))
            .line_height(px(22.))
            .child(
                row().justify_end().child(
                    div()
                        .max_w(relative(0.88))
                        .rounded(px(16.))
                        .bg(self.over())
                        .px(px(12.))
                        .py(px(12.))
                        .child(text.to_owned()),
                ),
            )
            .child(
                row()
                    .ml(px(4.))
                    .mt(px(48.))
                    .pb(px(10.))
                    .border_b_1()
                    .border_color(self.edge())
                    .text_color(self.dim())
                    .child("Setting up worktree…"),
            );
        for (idx, name) in [
            "Fetch base branch",
            "Check out files",
            "Init submodules",
            "Run setup script",
            "Start agent",
        ]
        .into_iter()
        .enumerate()
        {
            let label = &job.labels[idx];
            let icon_name = if idx >= job.stage {
                "circle"
            } else if matches!(label.as_str(), "none" | "skipped") {
                "minus"
            } else {
                "check"
            };
            body = body.child(
                row()
                    .h(px(28.))
                    .when(idx == 0, |r| r.mt(px(6.)))
                    .pl(px(8.))
                    .gap(px(10.))
                    .text_color(self.dim())
                    .when(idx > job.stage, |r| r.opacity(0.40))
                    .child(icon(icon_name).size(px(16.)))
                    .child(name)
                    .child(spacer())
                    .child(small().child(label.clone())),
            );
        }
        let id = thread.id;
        body = body.child(
            row()
                .pl(px(26.))
                .gap(px(8.))
                .text_size(px(12.))
                .child(
                    row()
                        .id("worktree-log")
                        .cursor_pointer()
                        .gap(px(4.))
                        .text_color(self.dim())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(job) = this.setting_up.get_mut(&id) {
                                job.details = !job.details;
                            }
                            cx.notify();
                        }))
                        .child(
                            icon(if job.details {
                                "chevron-down"
                            } else {
                                "chevron-right"
                            })
                            .size(px(12.)),
                        )
                        .child("Details"),
                )
                .child(
                    self.border_button(
                        "cancel-setup",
                        Act::Request(Request::CancelWorktree(id, job.prompt)),
                        cx,
                    )
                    .h(px(24.))
                    .px(px(7.))
                    .gap(px(4.))
                    .child(icon("x").size(px(12.)))
                    .child("Cancel"),
                ),
        );
        if job.details {
            let mut detail = col()
                .pl(px(32.))
                .pt(px(4.))
                .gap(px(2.))
                .text_size(px(12.))
                .line_height(px(16.));
            let path = job
                .info
                .path
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_default();
            for (label, value) in [
                ("Branch", &job.info.branch),
                ("Base", &job.info.base),
                ("Path", &path),
            ] {
                if !value.is_empty() {
                    detail = detail.child(
                        row()
                            .child(
                                div()
                                    .w(px(56.))
                                    .text_color(self.fg().opacity(0.80))
                                    .child(label),
                            )
                            .child(
                                menus::branch_label(value.clone())
                                    .text_color(self.dim())
                                    .font_family("monospace"),
                            ),
                    );
                }
            }
            body = body.child(detail);
        }
        body
    }
}
