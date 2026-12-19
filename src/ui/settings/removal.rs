use super::*;
use g3_server::transport::pairing::Scope;

#[derive(Default)]
pub(super) struct Removal {
    plans: Vec<api::ProjectRemoval>,
    checkout: bool,
    name: String,
    pending: Option<(u64, Id)>,
    removed_projects: Vec<Id>,
    removed_threads: Vec<Id>,
    remaining_member: Option<Id>,
    last_member: bool,
    scroll: ScrollHandle,
    confirm: bool,
    show_focus: bool,
    trigger: Option<(Id, &'static str, FocusHandle)>,
}

impl Workspace {
    pub(super) fn remove_section(&self, id: Id, cx: &Context<Self>) -> Div {
        let ids = self.settings_checkout_ids(id);
        let (title, caption, detail) = if self.project_members(id).len() > ids.len() {
            ("Remove checkout", "Remove checkout", "Deletes the selected machine's checkout entries and their threads. Other machines and files on disk are not touched.".to_owned())
        } else if ids.len() > 1 {
            (
                "Remove this project everywhere",
                "Remove all entries",
                format!(
                    "Deletes all {} checkout entries and their threads on every machine. Files on disk are not touched.",
                    ids.len()
                ),
            )
        } else {
            (
                "Remove project",
                "Remove project",
                "Deletes the project entry and its threads. Files on disk are not touched."
                    .to_owned(),
            )
        };
        self.section(
            "Danger",
            vec![self.settings_row(title, detail, self.removal_button(id, ids, caption, cx))],
        )
        .mt(px(-8.))
    }

    pub(super) fn remove_checkout_button(&self, id: Id, cx: &Context<Self>) -> Stateful<Div> {
        self.removal_button(id, vec![id], "Remove", cx)
    }

    fn removal_button(
        &self,
        id: Id,
        ids: Vec<Id>,
        caption: &'static str,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let allowed = self.preferences.removal.pending.is_none()
            && !self.disconnected
            && self
                .state
                .client_scopes
                .as_ref()
                .is_none_or(|s| s.contains(&Scope::Operate) && s.contains(&Scope::Settings));
        let trigger = self
            .preferences
            .removal
            .trigger
            .as_ref()
            .filter(|(key, label, _)| *key == id && *label == caption)
            .map_or_else(|| cx.focus_handle(), |(_, _, handle)| handle.clone());
        let from = trigger.clone();
        self.settings_button(format!("remove-{id}-{caption}"), cx, move |this, w, cx| {
            if !allowed {
                return;
            }
            let Some(plans) = ids
                .iter()
                .map(|key| this.state.project_removal(*key))
                .collect::<Option<Vec<_>>>()
            else {
                return;
            };
            if plans.is_empty() {
                return;
            }
            let mut remaining = this
                .project_members(id)
                .into_iter()
                .filter(|key| !ids.contains(key));
            let remaining_member = remaining.next();
            let checkout = remaining_member.is_some();
            let name = if plans.len() == 1 {
                plans[0].name.clone()
            } else {
                this.group_label(id).to_owned()
            };
            this.preferences.removal = Removal {
                plans,
                name,
                checkout,
                remaining_member,
                last_member: checkout && remaining.next().is_none(),
                show_focus: w.last_input_was_keyboard(),
                trigger: Some((id, caption, from.clone())),
                ..Default::default()
            };
            this.preferences.dialog = Some(Dialog::RemoveProject(id));
            this.focus.focus(w, cx);
        })
        .track_focus(&trigger)
        .tab_index(0)
        .focus_visible(|s| s.border_color(self.settings_accent()))
        .when(!allowed, |s| s.opacity(0.5).cursor_default())
        .when(caption != "Remove", |s| {
            s.text_color(rgb(0xff6467))
                .child(icon("trash-2").size(px(14.)).text_color(rgb(0xff6467)))
        })
        .child(caption)
    }

    fn finish_removal(&mut self, confirmed: bool, window: &mut Window, cx: &mut Context<Self>) {
        let removal = &mut self.preferences.removal;
        self.preferences.dialog = None;
        if let Some((_, _, trigger)) = &removal.trigger {
            trigger.focus(window, cx);
        }
        cx.notify();
        let plans = std::mem::take(&mut removal.plans);
        if !confirmed || plans.is_empty() || removal.pending.is_some() {
            return;
        }
        let id = self.preferences.scope.unwrap_or(plans[0].id);
        if plans
            .iter()
            .any(|plan| self.state.project_removal(plan.id).as_ref() != Some(plan))
        {
            self.toast =
                Some("The project changed. Review it before confirming removal again.".into());
            return;
        }
        if plans.iter().flat_map(|p| p.threads.keys()).any(|k| {
            self.drafts.contains_key(k)
                || self.submissions.values().any(|s| s.0 == *k)
                || self.rewinding.values().any(|pending| pending == k)
                || self
                    .docs
                    .get(k)
                    .is_some_and(|doc| doc.dirty(cx) || doc.reviewing(cx))
        }) {
            self.toast = Some(
                "Save pending edits and finish ongoing requests before removing this project."
                    .into(),
            );
            return;
        }
        let removed_projects: Vec<Id> = plans.iter().map(|p| p.id).collect();
        let removed_threads: Vec<Id> = plans
            .iter()
            .flat_map(|p| p.threads.keys().copied())
            .collect();
        match self.client.send(Request::RemoveProjectAndThreads(plans)) {
            Ok(serial) => {
                removal.pending = Some((serial, id));
                removal.removed_projects = removed_projects;
                removal.removed_threads = removed_threads;
            }
            Err(e) => self.toast = Some(e.to_string()),
        }
    }

    pub(in crate::ui) fn project_removal_response(
        &mut self,
        serial: Option<u64>,
        event: &api::Event,
    ) {
        let Some((pending, id)) = self.preferences.removal.pending else {
            return;
        };
        if serial == Some(pending) || matches!(event, api::Event::Disconnected(_)) {
            self.preferences.removal.pending = None;
            let removed_projects = std::mem::take(&mut self.preferences.removal.removed_projects);
            let removed_threads = std::mem::take(&mut self.preferences.removal.removed_threads);
            if matches!(event, api::Event::Ok) {
                let remaining = self
                    .preferences
                    .removal
                    .remaining_member
                    .take()
                    .filter(|id| {
                        !removed_projects.contains(id)
                            && self.state.projects.iter().any(|p| p.id == *id)
                    });
                if self.preferences.scope == Some(id) {
                    let offset = self.preferences.scroll.offset();
                    self.select_scope(remaining);
                    if let Some(next) = remaining {
                        self.preferences.scroll.set_offset(offset);
                        let removal = &mut self.preferences.removal;
                        if removal.last_member
                            && let Some((id, caption, _)) = &mut removal.trigger
                        {
                            *id = next;
                            *caption = "Remove project";
                        }
                    }
                }
                let active_removed = self.selected.is_none()
                    || self
                        .selected
                        .is_some_and(|t| removed_threads.contains(&t))
                    || self
                        .current()
                        .and_then(|t| t.project)
                        .is_some_and(|p| removed_projects.contains(&p));
                if active_removed && self.pending.is_none() {
                    let next_project = remaining
                        .filter(|id| !self.project_archived(*id))
                        .or_else(|| {
                            self.home_project()
                                .filter(|id| !removed_projects.contains(id))
                        })
                        .or_else(|| {
                            self.ordered_projects()
                                .into_iter()
                                .find(|p| {
                                    !removed_projects.contains(&p.id)
                                        && !self.project_archived(p.id)
                                })
                                .map(|p| p.id)
                        });
                    if let Some(project) = next_project {
                        self.new_thread_in(Some(project), None);
                    }
                }
            }
        }
    }

    pub(super) fn removal_key(
        &mut self,
        key: &str,
        primary: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let state = &mut self.preferences.removal;
        match key {
            "escape" => self.finish_removal(false, w, cx),
            "tab" => {
                state.confirm = !state.confirm;
                state.show_focus = true;
            }
            "space" | "enter" if !primary => {
                let confirm = state.confirm;
                self.finish_removal(confirm, w, cx);
            }
            "up" | "down" => {
                let delta = if key == "up" { px(40.) } else { px(-40.) };
                state.scroll.set_offset(point(
                    px(0.),
                    (state.scroll.offset().y + delta).clamp(-state.scroll.max_offset().y, px(0.)),
                ));
            }
            _ => return false,
        }
        cx.notify();
        true
    }

    pub(super) fn project_removal_dialog(&self, w: &Window, cx: &Context<Self>) -> Stateful<Div> {
        let compact = w.viewport_size().width < px(640.);
        let removal = &self.preferences.removal;
        let name = &removal.name;
        let target = if removal.checkout {
            "checkout"
        } else {
            "project"
        };
        let count: usize = removal.plans.iter().map(|p| p.listed).sum();
        let ending = match count {
            0 => String::new(),
            1 => " and delete its 1 thread".to_string(),
            _ => format!(" and delete its {count} threads"),
        };
        let heading = format!("Remove {target} \"{name}\"{ending}?");
        let mut lines = if let [plan] = removal.plans.as_slice() {
            vec![
                format!("Path: {}", plan.path.display()),
                format!("Environment: {}", self.machine()),
            ]
        } else {
            vec![format!(
                "This removes {} grouped project entries.",
                removal.plans.len()
            )]
        };
        lines.push(if count == 0 {
            "Any archived threads are deleted from G3 Code. Provider sessions are kept."
        } else {
            "Those threads and any archived threads are deleted from G3 Code. Provider sessions are kept."
        }.into());
        if removal.plans.iter().any(|p| p.drafts != 0) {
            lines.push(
                "Unsent drafts and their attachments are removed from the conversation list."
                    .into(),
            );
        }
        lines.push(
            if removal.checkout {
                "Other entries in this grouped project are unaffected."
            } else {
                "This removes only the project entries, not the files on disk."
            }
            .into(),
        );
        lines.push("This action cannot be undone.".into());
        let explanation = col()
            .id("project-removal-text")
            .track_scroll(&removal.scroll)
            .min_h_0()
            .overflow_y_scroll()
            .w_full()
            .text_color(self.dim())
            .text_size(px(14.))
            .line_height(px(20.))
            .children(
                lines
                    .into_iter()
                    .map(|line| div().flex_none().w_full().child(line)),
            );
        let button = |confirm: bool| {
            let caption = if confirm { "Confirm" } else { "Cancel" };
            self.settings_button(caption, cx, move |this, w, cx| {
                this.finish_removal(confirm, w, cx)
            })
            .h(px(32.))
            .px(px(10.5))
            .when(compact, |s| s.w_full().h(px(36.)).text_size(px(16.)))
            .when(confirm, |s| {
                s.bg(rgb(0xff424a))
                    .border_color(rgb(0xff5960))
                    .text_color(rgb(0xffffff))
            })
            .when(removal.confirm == confirm && removal.show_focus, |s| {
                s.relative().child(
                    div()
                        .absolute()
                        .inset(px(1.))
                        .rounded(px(6.))
                        .border_2()
                        .border_color(self.settings_accent()),
                )
            })
            .child(caption)
        };
        let footer = if compact {
            col().child(button(true)).child(button(false))
        } else {
            row().justify_end().child(button(false)).child(button(true))
        }
        .gap(px(8.))
        .px(px(24.))
        .py(px(16.))
        .flex_none()
        .border_t_1()
        .border_color(self.settings_line())
        .bg(if self.state.options.light {
            self.surface()
        } else {
            self.scheme_color("surface", rgb(0x080808))
        });
        let dialog = col()
            .id("remove-project-sheet")
            .w_full()
            .min_h_0()
            .when(compact, |s| {
                s.text_center()
                    .border_t_1()
                    .max_h(w.viewport_size().height - px(48.))
            })
            .when(!compact, |s| {
                s.w(px(512.))
                    .border_1()
                    .rounded(px(16.))
                    .max_h(w.viewport_size().height - px(32.))
            })
            .overflow_hidden()
            .occlude()
            .border_color(self.settings_line())
            .bg(self.bg())
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                col()
                    .min_h_0()
                    .p(px(24.))
                    .when(compact, |s| s.pb(px(16.)))
                    .gap(px(if compact { 8. } else { 9. }))
                    .child(
                        title(heading)
                            .text_size(px(20.))
                            .line_height(px(28.))
                            .flex_none(),
                    )
                    .child(
                        col()
                            .relative()
                            .min_h_0()
                            .child(explanation)
                            .child(settings_scrollbar(&removal.scroll)),
                    ),
            )
            .child(footer);
        col()
            .id("project-removal")
            .absolute()
            .inset_0()
            .occlude()
            .items_center()
            .justify_center()
            .when(compact, |s| s.justify_end())
            .bg(self.dialog_tint(true, 0x000000b0))
            .on_click(cx.listener(|this, _, w, cx| {
                cx.stop_propagation();
                this.finish_removal(false, w, cx)
            }))
            .child(dialog)
    }
}
