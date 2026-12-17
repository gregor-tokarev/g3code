use super::*;

impl Workspace {
    pub(in crate::ui) fn default_ref_warning(&self) -> Option<&str> {
        match self.menu? {
            Menu::Field(Field::CommitChanges) => self.change_draft.as_ref()?.warning.as_deref(),
            Menu::ConfirmPush => self.push_review.as_ref()?.warning.as_deref(),
            _ => None,
        }
    }

    fn can_name_feature(&self) -> bool {
        self.menu != Some(Menu::ConfirmPush) || !self.status.changes.is_empty()
    }

    pub(in crate::ui) fn default_ref_key(
        &mut self,
        key: &str,
        reverse: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match key {
            "escape" => self.act(Act::Dismiss, w, cx),
            "tab" => {
                let step = if reverse { 3 } else { 1 };
                self.cursor = (self.cursor + step) % 4;
                if self.cursor == 2 && !self.can_name_feature() {
                    self.cursor = (self.cursor + step) % 4;
                }
                self.menu_navigated = true;
            }
            "space" | "enter" => self.choose_default_ref(self.cursor, w, cx),
            _ => return,
        }
        cx.notify();
    }

    pub(super) fn default_ref_view(
        &self,
        branch: &str,
        w: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let committing = self.menu == Some(Menu::Field(Field::CommitChanges));
        let heading = if committing { "Commit & push" } else { "Push" };
        let action = if committing {
            "commit and push changes"
        } else {
            "push local commits"
        };
        let description = format!(
            "This action will {action} on \"{branch}\". You can continue on this ref or create a feature ref and run the same action there."
        );
        let accent = self.scheme_color("accent", rgb(0x346bf1));
        let compact = unscale_px(w.viewport_size().width) < 640.;
        let mut controls = row()
            .w_full()
            .gap(px(8.))
            .pt(px(if compact { 32. } else { 40. }))
            .when(compact, |s| s.flex_col_reverse());
        for (index, label) in [
            "Abort".to_owned(),
            format!("{heading} to {branch}"),
            "Check out feature branch & continue".into(),
        ]
        .into_iter()
        .enumerate()
        {
            let disabled = index == 2 && !self.can_name_feature();
            let button = row()
                .id(("default-ref-option", index))
                .aria_label(label.clone())
                .relative()
                .h(px(if compact { 32. } else { 28. }))
                .px(px(9.))
                .rounded(px(8.))
                .min_w_0()
                .justify_center()
                .when(disabled, |s| {
                    s.opacity(0.6).cursor(CursorStyle::OperationNotAllowed)
                })
                .when(!disabled, |s| s.cursor_pointer())
                .font_weight(weight())
                .when(compact, |s| s.w_full().text_size(px(16.)))
                .when(index != 1, |s| s.flex_none())
                .when(index == 0 && !compact, |s| s.mr_auto())
                .when(index == 2, |s| s.bg(accent).text_color(rgb(0xffffff)))
                .when(index != 2, |s| {
                    s.bg(self.outline_fill())
                        .border_1()
                        .border_color(self.fg().opacity(0.14))
                })
                .when(self.menu_navigated && self.cursor == index, |s| {
                    s.child(
                        div()
                            .absolute()
                            .inset(px(if index == 2 { -2. } else { -1. }))
                            .rounded(px(8.))
                            .border_2()
                            .border_color(accent)
                            .shadow(vec![BoxShadow {
                                inset: true,
                                spread_radius: px(3.),
                                blur_radius: px(0.),
                                offset: Point::default(),
                                color: self.bg().into(),
                            }]),
                    )
                })
                .when(!disabled, |s| s.hover(|s| s.opacity(0.88)))
                .child(div().min_w_0().truncate().child(label))
                .on_click(cx.listener(move |this, _, w, cx| {
                    cx.stop_propagation();
                    if !disabled {
                        this.choose_default_ref(index, w, cx);
                    }
                    cx.notify();
                }));
            controls = controls.child(button);
        }
        col()
            .id("default-ref-dialog")
            .relative()
            .when(compact, |s| {
                s.w_full().mt_auto().rounded_t(px(16.)).border_t_1()
            })
            .when(!compact, |s| {
                s.w(px(576.)).max_w_full().rounded(px(16.)).border_1()
            })
            .max_h_full()
            .pt(px(24.))
            .pb(px(16.))
            .px(px(24.))
            .bg(self.bg())
            .overflow_y_scroll()
            .border_color(self.edge())
            .occlude()
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                title(format!("{heading} to default ref?"))
                    .relative()
                    .top(px(-1.))
                    .line_height(px(28.))
                    .text_size(px(20.)),
            )
            .child(
                div()
                    .mt(px(8.))
                    .line_height(px(20.))
                    .text_color(self.dim())
                    .child(description),
            )
            .when(!self.can_name_feature(), |s|s.child(
                div().mt(px(8.)).text_size(px(12.)).line_height(px(16.)).text_color(self.dim())
                    .child(format!("There are no changes to commit, so a feature branch can't be named. Create a branch yourself or continue on {branch}."))))
            .child(controls)
            .child(
                self.tool("x", Act::Dismiss, cx)
                    .absolute()
                    .top(px(10.))
                    .right(px(10.))
                    .when(self.menu_navigated && self.cursor == 3, |s| {
                        s.rounded(px(5.)).shadow(self.inset_focus_ring(0.))
                    }),
            )
    }
}
