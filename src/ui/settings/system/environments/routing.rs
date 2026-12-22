//! Load balancing chooses a destination for a new, empty composer.
//! Only an explicit "Auto balance" choice can also move ordinary draft text.
//! Background retries never copy draft contents to another server.
use super::*;
use crate::ui::model_history::DraftRoute;

struct Destination {
    host: EntityId,
    project: Id,
    route: DraftRoute,
}

impl Workspace {
    fn eligible_machine(&self, project: Id, selection: &Selection) -> bool {
        if !self.writable_host()
            || self.device_sidebar.load_weight(&self.environment_key) == 0
            || self.state.client_scopes.as_ref().is_some_and(|scopes| {
                !scopes.contains(&Scope::Diagnostics)
                    || (self.new_workspace(Some(project)) == "New worktree"
                        && !scopes.contains(&Scope::Git))
            })
            || self
                .state
                .exhausted_until
                .get(&selection.provider)
                .is_some_and(|until| *until > now())
            || self.unavailable_model(selection)
        {
            return false;
        }
        self.picker_providers().iter().any(|p| {
            p.name == selection.provider && p.health.probe_exit.is_none()
                // ACP drivers have no account probe. For providers reporting
                // account status, wait for a successful check before routing.
                && (!matches!(p.driver_name(), "Codex" | "Claude" | "Pi") || p.ready)
                && (matches!(selection.model.as_str(), "" | "default")
                    || p.models.contains(&selection.model) || self.has_catalog_model(p, &selection.model))
        })
    }

    fn balanced_destination(
        &self,
        host: EntityId,
        project: Id,
        selected: Option<&Selection>,
        cx: &App,
    ) -> Option<Destination> {
        if !self.device_sidebar.load_balancing() {
            return None;
        }
        let mut hosts = self.search_hosts(cx);
        let source = *hosts
            .iter()
            .find(|owner| owner.host_id == host && owner.writable_host())?;
        let p = source.state.projects.iter().find(|p| p.id == project)?;
        let key = source.project_group_key(p)?;
        if key.0.is_empty() || source.project_archived(project) {
            return None;
        }
        let seed = selected
            .cloned()
            .unwrap_or_else(|| source.selection_for_new_thread(Some(project)));
        let mut destination = Destination {
            host,
            project,
            route: DraftRoute::Waiting,
        };
        let mut best = 0.;
        let mut shared = false;
        // Keep the primary machine on a tie, then use a deterministic order
        // independent of which conversation happens to be open.
        hosts.sort_by_cached_key(|owner| {
            (
                owner.client.remote,
                owner.desktop_host_name(cx),
                &owner.environment_key,
            )
        });
        for owner in hosts {
            let id = if owner.host_id == host {
                project
            } else {
                let Some(p) = owner.state.projects.iter().find(|p| {
                    owner.project_group_key(p) == Some(key) && !owner.project_archived(p.id)
                }) else {
                    continue;
                };
                shared = true;
                owner.project_group_id(p.id)
            };
            let Some(capacity) = owner.resources.free_capacity() else {
                continue;
            };
            if !owner.eligible_machine(id, &seed)
                || owner.pending.is_some()
                || owner.workflows.as_ref().is_some_and(|page| page.dirty(cx))
            {
                continue;
            }
            if owner.host_id != host {
                // The destination uses its own settings. A machine with a
                // different model, plan, permission or workspace is a manual
                // choice, even if that machine is faster.
                if owner.selection_for_new_thread(Some(id)) != seed
                    || source.new_workspace(Some(project)) != owner.new_workspace(Some(id))
                    || owner.driver_for(&seed.provider) != source.driver_for(&seed.provider)
                {
                    continue;
                }
                if let Some(existing) = owner.reusable_draft(Some(id), cx)
                    && (owner
                        .model_history
                        .draft_permission(existing)
                        .is_some_and(|p| p.permission != seed.permission)
                        || owner.selected == Some(existing) && owner.selection != seed
                        || owner
                            .state
                            .threads
                            .iter()
                            .any(|t| t.id == existing && t.has_checkout_selection()))
                {
                    continue;
                }
            }
            let score =
                capacity * f64::from(owner.device_sidebar.load_weight(&owner.environment_key));
            if score > best {
                destination = Destination {
                    host: owner.host_id,
                    project: id,
                    route: DraftRoute::Selected,
                };
                best = score;
            }
        }
        shared.then_some(destination)
    }

    pub(in crate::ui) fn start_project_draft(
        &mut self,
        host: EntityId,
        project: Option<Id>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (host, project, routing) = project
            .and_then(|p| self.balanced_destination(host, p, None, cx))
            .map_or((host, project, None), |target| {
                (target.host, Some(target.project), Some(target.route))
            });
        if host != self.host_id {
            self.switch_draft_route(host, Some(Act::HostProject(host, project)), routing, w, cx);
            return;
        }
        self.new_thread(project, w, cx);
        if let Some(id) = self.project_drafts.get(&project).copied()
            && (self.pending == Some(id) || self.selected == Some(id))
        {
            self.model_history.set_route(id, routing);
        }
    }

    fn reroute_blank(
        &mut self,
        target: Destination,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(thread) = self.current() else {
            return false;
        };
        if target.host == self.host_id {
            self.model_history.set_route(thread.id, Some(target.route));
            cx.notify();
            return false;
        }
        if !self.clean_draft(thread, cx)
            || thread.has_checkout_selection()
            || self.replies.contains_key(&thread.id)
            || self
                .attachments
                .get(&thread.id)
                .is_some_and(|a| !a.is_empty())
            || self
                .docs
                .get(&thread.id)
                .is_some_and(|doc| doc.dirty(cx) || doc.reviewing(cx))
        {
            return false;
        }
        self.switch_draft_route(
            target.host,
            Some(Act::HostProject(target.host, Some(target.project))),
            Some(target.route),
            w,
            cx,
        );
        true
    }

    pub(in crate::ui) fn set_draft_routing(
        &mut self,
        automatic: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(thread) = self
            .current()
            .filter(|t| t.unsent && !t.side_chat && !t.running)
        else {
            return;
        };
        let id = thread.id;
        if !automatic {
            self.model_history.set_route(id, None);
            return;
        }
        let Some(project) = thread.project.filter(|_| thread.group.is_none()) else {
            return;
        };
        if self.attachment_transfers.pending(id) {
            self.waiting_for_attachments(id, cx);
            return;
        }
        if self.attachments.get(&id).is_some_and(|a| !a.is_empty())
            || !thread.draft_files.is_empty()
        {
            self.toast=Some("Remove attachments before choosing automatic routing, then attach them on the selected machine.".into());
            return;
        }
        if !self
            .draft_hosts(cx)
            .iter()
            .any(|h| matches!(h.action, Act::BalanceDraft(true)))
        {
            return;
        }
        let Some(target) =
            self.balanced_destination(self.host_id, project, Some(&self.selection), cx)
        else {
            self.toast = Some("Auto balance unavailable. Choose a machine to continue.".into());
            return;
        };
        if target.host == self.host_id {
            self.model_history.set_route(id, Some(target.route));
            return;
        }
        // The normal host switch retires the original only after the new
        // machine has acknowledged the exact text. Local context, outstanding
        // work and checkout choices never follow a routing decision.
        let input = self.composer.read(cx);
        if thread.has_checkout_selection()
            || !thread.queue.is_empty()
            || !thread.tasks.is_empty()
            || thread.goal.is_some()
            || !thread.linked_pulls.is_empty()
            || self.replies.contains_key(&id)
            || !input.tokens().is_empty()
            || !api::message_links(input.value().as_ref()).is_empty()
            || self
                .docs
                .get(&id)
                .is_some_and(|doc| doc.dirty(cx) || doc.reviewing(cx))
            || self.consoles.iter().any(|c| c.thread == id)
        {
            self.toast =
                Some("Choose a machine manually to move a draft with local context.".into());
            return;
        }
        self.switch_draft_route(
            target.host,
            Some(Act::ChangeHost(target.host, Some(target.project))),
            Some(target.route),
            w,
            cx,
        );
    }

    pub(in crate::ui) fn retry_draft_routing(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // A new project can open before the first sample arrives. Retry only
        // while the original blank composer is still visible and untouched.
        if self.menu.is_some()
            || self.settings.is_some()
            || self.pending.is_some()
            || self.panel.is_some()
            || self.inbox.is_some()
            || self.workflows.is_some()
            || self.has_pending_host_switch(cx)
            || !w.is_window_active()
        {
            return false;
        }
        let Some(thread) = self.current().filter(|t| {
            t.unsent
                && !t.side_chat
                && t.group.is_none()
                && self.model_history.route(t.id) == Some(DraftRoute::Waiting)
                && self.clean_draft(t, cx)
                && !t.has_checkout_selection()
        }) else {
            return false;
        };
        let Some(project) = thread.project else {
            return false;
        };
        let Some(target) = self
            .balanced_destination(self.host_id, project, Some(&self.selection), cx)
            .filter(|target| target.route == DraftRoute::Selected)
        else {
            return false;
        };
        self.reroute_blank(target, w, cx)
    }

    pub(in crate::ui) fn routing_ready(&mut self, id: Id, cx: &mut Context<Self>) -> bool {
        if !self.device_sidebar.load_balancing() {
            return true;
        }
        let Some(thread) = self.current().filter(|t| t.unsent && t.id == id) else {
            return true;
        };
        let Some(project) = thread.project else {
            return true;
        };
        let Some(route) = self.model_history.route(id) else {
            return true;
        };
        if route == DraftRoute::Selected && self.eligible_machine(project, &self.selection) {
            return true;
        }
        if let Some(chosen) =
            self.balanced_destination(self.host_id, project, Some(&self.selection), cx)
            && chosen.route == DraftRoute::Selected
            && chosen.host == self.host_id
        {
            self.model_history.set_route(id, Some(DraftRoute::Selected));
            return true;
        }
        self.toast = Some(
            "Auto balance unavailable. Choose a machine in the composer before sending.".into(),
        );
        cx.notify();
        false
    }
}
