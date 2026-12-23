use super::*;

#[derive(Clone, PartialEq, Eq)]
pub(super) enum Stop {
    Panel,
    Title,
    Body,
    All,
    Edit,
    Include(PathBuf),
    File(PathBuf),
    Retry,
    Cancel,
    Alternative,
    Submit,
    Close,
}

impl ChangeDraft {
    pub(super) fn active(&self, w: &Window) -> Option<&Stop> {
        (self.controls.is_focused(w) && w.last_input_was_keyboard()).then_some(&self.cursor)
    }

    fn stops(&self, ui: &Workspace, cx: &App) -> Vec<Stop> {
        let mut stops = vec![];
        if self.panel.max_offset().y > px(0.) {
            stops.push(Stop::Panel);
        }
        if self.pull {
            stops.push(Stop::Title);
        } else if self.ready() && !ui.status.changes.is_empty() {
            if self.editing {
                stops.push(Stop::All);
            }
            stops.push(Stop::Edit);
            for change in &ui.status.changes {
                if self.editing {
                    stops.push(Stop::Include(change.path.clone()));
                }
                stops.push(Stop::File(change.path.clone()));
            }
        }
        if !self.writing && self.submitting.is_none() {
            stops.push(Stop::Body);
        }
        if self.load_failed {
            stops.push(Stop::Retry);
        }
        stops.push(Stop::Cancel);
        if self.ready() && (self.pull || !ui.selected_changes().is_empty()) {
            if !self.feature && (!self.pull || !ui.query.read(cx).value().trim().is_empty()) {
                stops.push(Stop::Alternative);
            }
            stops.push(Stop::Submit);
        }
        stops.push(Stop::Close);
        stops
    }

    // The file rows scroll inside the card, which itself scrolls between
    // the fixed dialog header and footer. Reveal in both coordinate spaces.
    fn reveal(&self, target: &Stop, ui: &Workspace) {
        let panel = &self.panel;
        let view = panel.bounds();
        let Some(card) = panel.bounds_for_item(0) else {
            return;
        };
        let (top, height) = match target {
            Stop::Title => (card.top(), card.size.height),
            Stop::Body => {
                let Some(body) = panel.bounds_for_item(1) else {
                    return;
                };
                // Focus moves to the caret on the first line of the textarea.
                (body.top() + px(30.), px(20.))
            }
            Stop::Edit | Stop::All => {
                let list = self.scroll.bounds();
                let height = list.top() - panel.offset().y - card.top() - px(72.);
                (card.top() + px(68.), height.max(px(16.)))
            }
            Stop::File(path) | Stop::Include(path) => {
                let Some(i) = ui.status.changes.iter().position(|c| c.path == *path) else {
                    return;
                };
                let Some(row) = self.scroll.bounds_for_item(i) else {
                    return;
                };
                let list = self.scroll.bounds();
                let scroll = self
                    .scroll
                    .offset()
                    .y
                    .max(list.top() - row.top())
                    .min(list.bottom() - row.bottom())
                    .clamp(-self.scroll.max_offset().y, px(0.));
                self.scroll.set_offset(point(px(0.), scroll));
                (row.top() + scroll - panel.offset().y + px(4.), px(20.))
            }
            Stop::Retry => return panel.scroll_to_bottom(),
            _ => return,
        };
        let start = top + panel.offset().y;
        let end = start + height;
        let margin = px(24.).min(((view.size.height - height) / 2.).max(px(0.)));
        let middle = (start + end) / 2.;
        let delta = if middle >= view.bottom() - px(4.) || middle <= view.top() + px(4.) {
            view.center().y - middle
        } else if end > view.bottom() - margin {
            view.bottom() - margin - end
        } else if start < view.top() + margin {
            view.top() + margin - start
        } else {
            return;
        };
        panel.set_offset(point(
            px(0.),
            (panel.offset().y + delta)
                .round()
                .clamp(-panel.max_offset().y, px(0.)),
        ));
    }
}

impl Workspace {
    pub(in crate::ui) fn change_dialog_key(
        &mut self,
        key: &Keystroke,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let code = key.key.as_str();
        if code == "escape" {
            self.act(Act::Dismiss, w, cx);
            return true;
        }
        let Some(form) = self.change_draft.as_ref().filter(|f| f.matches(self)) else {
            return false;
        };
        let mods = key.modifiers;
        if mods.control || mods.platform || mods.alt {
            return false;
        }
        if code == "tab" {
            let stops = form.stops(self, cx);
            let current = if form.body.read(cx).focus_handle(cx).is_focused(w) {
                &Stop::Body
            } else if form.pull && self.query.read(cx).focus_handle(cx).is_focused(w) {
                &Stop::Title
            } else {
                &form.cursor
            };
            let index = stops.iter().position(|item| item == current);
            let next = match index {
                Some(i) if mods.shift => (i + stops.len() - 1) % stops.len(),
                Some(i) => (i + 1) % stops.len(),
                None if mods.shift => stops.len() - 1,
                None => 0,
            };
            let target = stops[next].clone();
            form.reveal(&target, self);
            match &target {
                Stop::Title => {
                    self.query.update(cx, |s, cx| s.focus(w, cx));
                }
                Stop::Body => {
                    form.body.update(cx, |s, cx| s.focus(w, cx));
                }
                _ => {
                    form.controls.focus(w, cx);
                }
            }
            if let Some(form) = &mut self.change_draft {
                form.cursor = target;
            }
            cx.notify();
            return true;
        }
        if !form.controls.is_focused(w) {
            return false;
        }
        if form.cursor == Stop::Panel {
            let handled = Self::dialog_scroll_key(&form.panel, code, mods.shift);
            if handled {
                cx.notify();
            }
            return handled;
        }
        if !matches!(code, "space" | "enter") {
            return false;
        }
        let stop = form.cursor.clone();
        // A refresh may have removed the file or disabled an action.
        if form.stops(self, cx).contains(&stop) {
            self.change_control(stop, w, cx);
        }
        true
    }

    pub(super) fn change_control(&mut self, stop: Stop, w: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = &mut self.change_draft else {
            return;
        };
        form.cursor = stop.clone();
        form.controls.focus(w, cx);
        match stop {
            Stop::Cancel if self.state.cancel_git && form.submitting.is_some() => {
                let serial = form.submitting.unwrap();
                form.error = Some("Cancelling…".into());
                self.request(Request::CancelGit(serial));
            }
            Stop::Cancel | Stop::Close => self.act(Act::Dismiss, w, cx),
            Stop::Retry => self.retry_change(),
            Stop::Edit if form.ready() => form.editing = !form.editing,
            Stop::File(path) => self.open_commit_file(path, cx),
            Stop::All | Stop::Include(_) if form.ready() && form.editing => {
                if let Stop::Include(path) = stop {
                    if !form.excluded.remove(&path) {
                        form.excluded.insert(path);
                    }
                } else if self
                    .status
                    .changes
                    .iter()
                    .all(|f| !form.excluded.contains(&f.path))
                {
                    form.excluded = self.status.changes.iter().map(|c| c.path.clone()).collect();
                } else {
                    form.excluded.clear();
                }
                form.error = None;
            }
            Stop::Alternative if form.pull => self.write_change(false, w, cx),
            Stop::Submit | Stop::Alternative => {
                self.submit_change(stop == Stop::Alternative, None, w, cx)
            }
            _ => {}
        }
        cx.notify();
    }
}
