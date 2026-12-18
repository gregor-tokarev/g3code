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
            rows.push(
                col()
                    .p(px(16.))
                    .py(px(12.))
                    .gap(px(6.))
                    .child(
                        row()
                            .gap(px(8.))
                            .font_weight(weight())
                            .child(icon("archive").size(px(14.)))
                            .child("No archived threads"),
                    )
                    .child(
                        small()
                            .line_height(px(18.))
                            .text_color(self.dim())
                            .child("Archived threads will appear here."),
                    ),
            );
        }
        vec![
            self.scope_row(false, cx),
            self.section("Archived threads", rows),
        ]
    }
}
