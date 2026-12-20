use super::*;
#[path = "about.rs"]
mod about;

impl Workspace {
    pub(super) fn settings_pages(
        &mut self,
        page: &'static str,
        content_width: f32,
        viewport_height: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Div> {
        // Only a new keyboard target should move the scroller. A focused
        // control must not pull the page back while the user reads elsewhere.
        let focus = if self.row_settings() && window.last_input_was_keyboard() {
            window.focused(cx)
        } else {
            None
        };
        self.preferences.reveal_row_control =
            focus.is_some() && focus != self.preferences.row_focus;
        self.preferences.row_focus = focus;
        match page {
            "Keybindings" => self.keybindings(window, cx),
            "Projects" => self.projects_preferences(window, cx),
            "Threads" => self.thread_preferences(window, cx),
            "Source control & issues" => self.source_preferences(window, cx),
            "Worktrees" => self.worktree_preferences(window, cx),
            "Browser" => self.browser_preferences(content_width, window, cx),
            "Devices" => self.devices_preferences(cx),
            "Environments" => self.environments_preferences(content_width, window, cx),
            "Sharing & access" => self.access_preferences(window, cx),
            "Maintenance" => self.maintenance_preferences(cx),
            "Diagnostics" => self.diagnostics_preferences(window, cx),
            "Labs" => self.labs_preferences(window, cx),
            "Appearance" => self.appearance(window, cx),
            "Providers" => self.provider_preferences(window, cx),
            "Tools" => self.gateway_preferences(cx),
            "Open source licenses" => self.licenses_preferences(window, cx),
            "General" => self.general(viewport_height, window, cx),
            "Chat" => self.chat_preferences(cx),
            "Diffs & pull requests" => self.diff_preferences(cx),
            "Scheduled tasks" => self.scheduled_preferences(cx),
            "Archive" => self.archive_preferences(cx),
            "About" => self.about_preferences(cx),
            _ => vec![
                self.scope_row(page == "Providers", cx),
                self.section(
                    page,
                    vec![self.unavailable(page, "This server does not support this setting.")],
                ),
            ],
        }
    }

    pub(super) fn scoped_threads(&self) -> impl Iterator<Item = &api::Thread> {
        self.state.threads.iter().filter(|t| {
            self.preferences.scope.is_none()
                || t.project.or(Some(Id::nil())) == self.preferences.scope
        })
    }

    fn archive_preferences(&self, cx: &Context<Self>) -> Vec<Div> {
        let mut rows = Vec::new();
        for t in self
            .scoped_threads()
            .filter(|t| t.section == Section::Archived)
        {
            rows.push(
                self.settings_row(
                    t.title.clone(),
                    self.project_name(t.project),
                    self.button(
                        t.id.to_string(),
                        Act::Request(Request::Edit(t.id, Edit::Organize(Section::Active, None))),
                        cx,
                    )
                    .child("Unarchive"),
                ),
            );
        }
        if rows.is_empty() {
            let hint_card = |icon_name: &'static str, title: &'static str, detail: &'static str| {
                col()
                    .flex_1()
                    .min_w(px(180.))
                    .p(px(14.))
                    .gap(px(4.))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(self.settings_line())
                    .bg(self.surface())
                    .child(
                        row()
                            .gap(px(6.))
                            .font_weight(weight())
                            .child(icon(icon_name).size(px(14.)).text_color(self.dim()))
                            .child(title),
                    )
                    .child(
                        small()
                            .line_height(px(18.))
                            .text_color(self.dim())
                            .child(detail),
                    )
            };
            let empty = col()
                .flex_none()
                .w_full()
                .items_center()
                .pt(px(88.))
                .pb(px(32.))
                .gap(px(16.))
                .child(
                    row()
                        .size(px(44.))
                        .justify_center()
                        .rounded(px(12.))
                        .border_1()
                        .border_color(self.settings_line())
                        .bg(self.surface())
                        .child(icon("archive").size(px(20.)).text_color(self.fg())),
                )
                .child(
                    col()
                        .items_center()
                        .gap(px(6.))
                        .child(
                            div()
                                .text_size(px(15.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child("No archived threads"),
                        )
                        .child(
                            div()
                                .text_color(self.dim())
                                .text_center()
                                .child("Threads you archive stay here and can be restored at any time."),
                        ),
                )
                .child(
                    row()
                        .mt(px(4.))
                        .w_full()
                        .max_w(px(440.))
                        .flex_wrap()
                        .gap(px(12.))
                        .child(hint_card(
                            "archive",
                            "Archive a thread",
                            "From its menu in the sidebar.",
                        ))
                        .child(hint_card(
                            "check-check",
                            "Settled threads",
                            "Cleared from Settled.",
                        )),
                );
            return vec![self.scope_row(false, cx), empty];
        }
        vec![
            self.scope_row(false, cx),
            self.section("Archived threads", rows),
        ]
    }
}
