use super::*;

#[derive(Default)]
pub(in crate::ui::panels) struct Bookmark {
    pub(in crate::ui::panels) chosen: Option<(String, Option<PathBuf>)>,
    pub(in crate::ui::panels) url: String,
    pub(in crate::ui::panels) file: Option<std::sync::Arc<HtmlRender>>,
}

impl Browser {
    pub(in crate::ui::panels) fn bookmark(&self) -> Bookmark {
        Bookmark {
            chosen: self.chosen.clone(),
            url: self.url.clone(),
            file: self.file.clone(),
        }
    }

    pub(in crate::ui::panels) fn toggle_mute(&mut self) {
        self.muted = !self.muted;
        if let Some(sender) = &self.channel {
            let _ = sender.try_send(Action::Mute(self.muted));
        }
    }
}

impl PanelState {
    pub(in crate::ui::panels) fn browser_tab(&self, id: Id) -> Option<&Browser> {
        if self.browser_id == id {
            Some(&self.browser)
        } else {
            self.background_browsers.get(&id)
        }
    }

    pub(in crate::ui::panels) fn browser_tab_mut(&mut self, id: Id) -> Option<&mut Browser> {
        if self.browser_id == id {
            Some(&mut self.browser)
        } else {
            self.background_browsers.get_mut(&id)
        }
    }

    pub(in crate::ui::panels) fn activate_browser(&mut self, id: Id) {
        if let Some(next) = self.background_browsers.remove(&id) {
            self.install_browser(id, next);
        }
    }

    fn install_browser(&mut self, id: Id, next: Browser) {
        let old_id = std::mem::replace(&mut self.browser_id, id);
        let mut old = std::mem::replace(&mut self.browser, next);
        if self.tabs.contains(&Panel::BrowserTab(old_id)) {
            old.recording = None;
            self.background_browsers.insert(old_id, old);
        }
        self.request_focus = true;
        self.popup = None;
    }
}

impl Workspace {
    pub(in crate::ui::panels) fn new_browser(
        &mut self,
        bookmark: Bookmark,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.terminal_in_panel() {
            self.leave_side_terminal();
        }
        let chosen = bookmark.chosen.or_else(|| {
            self.browser_profile_dir()
                .map(|dir| (self.browser_profile_name(), Some(dir)))
        });
        self.panel_state.install_browser(
            Id::new_v4(),
            Browser {
                chosen,
                ..Default::default()
            },
        );
        self.record_panel_open(Panel::Browser);
        self.panel = Some(Panel::Browser);
        if bookmark.file.is_some() {
            self.load_preview(bookmark.url, bookmark.file, window, cx);
        } else if !bookmark.url.is_empty() {
            self.navigate_preview(bookmark.url, window, cx);
        }
        cx.notify();
    }
}
