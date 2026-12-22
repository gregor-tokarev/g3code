use super::*;

pub(in crate::ui) struct PullRequest {
    serial: u64,
    origin: Option<Id>,
    generation: u64,
    project: Id,
    url: String,
    draft: InitialDraft,
    checking_out: bool,
}

impl Workspace {
    pub(super) fn open_repository_link(
        &mut self,
        link: Link,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(repo) = link.repository.as_deref() else {
            return;
        };
        if let Some(pull) = link.pull.as_ref() {
            let existing = self
                .link_hosts(cx)
                .flat_map(|ws| ws.state.threads.iter().map(move |t| (ws.host_id, t)))
                .filter(|(_, t)| {
                    !t.side_chat
                        && t.section != Section::Archived
                        && t.linked_pulls
                            .iter()
                            .any(|p| p.url.eq_ignore_ascii_case(pull))
                })
                .max_by_key(|(_, t)| t.updated)
                .map(|(host, t)| (host, t.id));
            if let Some((host, id)) = existing {
                self.open_linked_thread(host, id, link, window, cx);
                return;
            }
        }
        let project = self
            .link_hosts(cx)
            .filter(|ws| ws.writable_host())
            .flat_map(|ws| ws.state.projects.iter().map(move |p| (ws, p)))
            .filter(|(ws, p)| {
                !ws.project_archived(p.id)
                    && p.repository
                        .as_ref()
                        .and_then(ProjectRepository::prompt_link_target)
                        .is_some_and(|path| path.eq_ignore_ascii_case(repo))
            })
            .max_by_key(|(ws, p)| {
                let last = ws
                    .state
                    .threads
                    .iter()
                    .filter(|t| t.project == Some(p.id) && t.section != Section::Archived)
                    .map(|t| t.updated)
                    .max()
                    .unwrap_or(0);
                (last.max(p.updated), ws.host_id == self.host_id)
            })
            .map(|(ws, p)| (ws.host_id, p.id));
        if let Some((host, id)) = project {
            if link.pull.is_none() {
                self.route_link_draft(host, Some(id), link.draft(), window, cx);
            } else {
                self.route_prompt_link(
                    host,
                    move |ws, w, cx| ws.link_in_project(id, link, w, cx),
                    window,
                    cx,
                );
            }
            return;
        }
        let result = window.prompt(
            PromptLevel::Info,
            "This repository is not open",
            Some(&format!(
                "Clone {repo} on this machine, or review the linked prompt without a project?"
            )),
            &["Cancel", "Use without project", "Clone…"],
            cx,
        );
        cx.spawn_in(window, async move |weak, cx| {
            let Ok(choice) = result.await else {
                return;
            };
            let _ = weak.update_in(cx, |ws, w, cx| {
                if !ws.is_foreground(cx) {
                    return;
                }
                match choice {
                    1 => ws.scratch_link(link, w, cx),
                    2 if ws.writable_host() => {
                        let url = parser::clone_url(link.repository.as_deref().unwrap());
                        ws.clone_destination(url, false, w, cx);
                        if matches!(ws.menu, Some(Menu::Field(Field::Project))) {
                            ws.folders.shared_link = Some(link);
                        }
                    }
                    _ => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(in crate::ui) fn link_in_project(
        &mut self,
        project: Id,
        link: Link,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(url) = link.pull.clone() else {
            self.open_link_draft(Some(project), link.draft(), window, cx);
            return;
        };
        let github =
            self.state.client_scopes.is_none() && LinkedPull::reference(&url, None).is_ok();
        let message = if github {
            format!(
                "Check out {url} in a new worktree? Review the pull request’s code before running it."
            )
        } else {
            format!(
                "G3 Code cannot check out {url} automatically. Open the prompt with the pull request URL in this project?"
            )
        };
        let choices = if github {
            &["Cancel", "Open as text", "Check out"][..]
        } else {
            &["Cancel", "Open as text"][..]
        };
        let origin = self.selected;
        let generation = self.draft_generation;
        let result = window.prompt(
            PromptLevel::Warning,
            "Open linked pull request",
            Some(&message),
            choices,
            cx,
        );
        cx.spawn_in(window, async move |weak, cx| {
            let Ok(choice) = result.await else {
                return;
            };
            let _ = weak.update_in(cx, |ws, w, cx| {
                if !ws.is_foreground(cx)
                    || !ws.writable_host()
                    || ws.selected != origin
                    || ws.draft_generation != generation
                    || ws.pending.is_some()
                    || ws.after_new.is_some()
                    || ws.project_archived(project)
                    || !ws.state.projects.iter().any(|p| p.id == project)
                    || ws.link_checkout.is_some()
                {
                    return;
                }
                let mut draft = link.draft();
                if choice == 1 {
                    if !draft.text.is_empty() {
                        draft.text.push_str("\n\n");
                    }
                    draft.text.push_str(&url);
                    ws.open_link_draft(Some(project), draft, w, cx);
                } else if github && choice == 2 {
                    match ws.client.send(Request::PullDetail(url.clone())) {
                        Ok(serial) => {
                            ws.link_checkout = Some(PullRequest {
                                serial,
                                origin,
                                generation,
                                project,
                                url,
                                draft,
                                checking_out: false,
                            })
                        }
                        Err(e) => ws.toast = Some(e.to_string()),
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(in crate::ui) fn linked_checkout_reply(
        &mut self,
        serial: u64,
        event: &api::Event,
        cx: &App,
    ) -> bool {
        let Some(mut request) = self.link_checkout.take_if(|r| r.serial == serial) else {
            return false;
        };
        let current = self.selected == request.origin
            && self.draft_generation == request.generation
            && self.pending.is_none()
            && self.after_new.is_none()
            && self.is_foreground(cx)
            && !self.has_pending_host_switch(cx)
            && self.menu.is_none()
            && self.settings.is_none()
            && self.workflows.is_none()
            && self.inbox.is_none()
            && self.writable_host()
            && self.state.projects.iter().any(|p| p.id == request.project)
            && !self.project_archived(request.project);
        match event {
            api::Event::PullDetail(data)
                if !request.checking_out
                    && self.writable_host()
                    && data["url"]
                        .as_str()
                        .is_some_and(|url| url.eq_ignore_ascii_case(&request.url)) =>
            {
                if !current {
                    self.toast = Some(
                        "You changed drafts. Reopen the link to check out this pull request."
                            .into(),
                    );
                    return true;
                }
                let Some(head) = data["headRefOid"].as_str().filter(|s| !s.is_empty()) else {
                    self.toast = Some("Unable to identify the pull request’s head commit.".into());
                    return true;
                };
                let selection = self.selection_for_new_thread(Some(request.project));
                match self.client.send(Request::CheckoutPull {
                    project: request.project,
                    url: request.url.clone(),
                    head: head.to_owned(),
                    separate: true,
                    selection,
                }) {
                    Ok(key) => {
                        request.serial = key;
                        request.checking_out = true;
                        self.link_checkout = Some(request);
                    }
                    Err(e) => self.toast = Some(e.to_string()),
                }
                true
            }
            api::Event::Thread(thread)
                if request.checking_out
                    && thread.project == Some(request.project)
                    && thread.unsent
                    && thread
                        .linked_pulls
                        .iter()
                        .any(|p| p.url.eq_ignore_ascii_case(&request.url)) =>
            {
                // A checkout can take long enough to switch chats. Let its
                // normal update land, but never divert a newer navigation
                // or place the linked prompt into an edited draft.
                if !current
                    || !thread.draft.is_empty()
                    || !thread.draft_files.is_empty()
                    || self.drafts.contains_key(&thread.id)
                    || self
                        .state
                        .threads
                        .iter()
                        .any(|t| t.id == thread.id && t.revision > thread.revision)
                {
                    self.toast=Some("Pull request checked out separately. Reopen the link to review its prompt.".into());
                    return false;
                }
                self.project_drafts.insert(thread.project, thread.id);
                self.pending = Some(thread.id);
                if !request.draft.text.is_empty() {
                    self.after_new = Some((thread.id, request.draft));
                }
                false
            }
            api::Event::Error(reason) => {
                self.toast = Some(format!("Could not open the linked pull request. {reason}"));
                true
            }
            _ => {
                self.toast = Some("Could not verify the linked pull request.".into());
                true
            }
        }
    }
}
