//! A shared prompt is a draft. A URL cannot send it, change permissions,
//! attach context, or select a checkout. Resolve only connected machines
//! and locally configured providers. Network operations require a choice.
use super::*;

mod parser;
mod repository;
pub(super) use parser::Link;
pub(super) use parser::{recognizes, shareable};

pub(super) fn thread_address(raw: &str) -> Option<ThreadReference> {
    // A link with a prompt belongs to the review flow. Pasting it in
    // the composer must neither open it nor silently discard its text.
    if raw.contains(['?', '#']) {
        return None;
    }
    let link = parser::parse(raw).ok()?;
    Some(ThreadReference {
        environment: link.environment,
        thread: link.thread?,
    })
}
#[cfg(target_os = "linux")]
pub(super) use parser::MAX_URL_BYTES;
pub(super) use repository::PullRequest;

#[derive(Default)]
pub(super) struct Details {
    removed: usize,
    provider: Option<String>,
    model: Option<String>,
}

pub(super) fn driver_name(driver: &str) -> &'static str {
    match driver {
        "Codex" => "codex",
        "Claude" => "claudeAgent",
        "OpenCode" => "opencode",
        "Cursor" => "cursor",
        "Kiro" => "kiro",
        "Pi" => "pi",
        "Grok" => "grok",
        "Muse" => "muse",
        "Antigravity" => "antigravity",
        _ => "acpRegistry",
    }
}

impl Link {
    fn draft(self) -> InitialDraft {
        InitialDraft {
            text: self.text,
            link: Some(self.details),
            ..Default::default()
        }
    }
}

impl Workspace {
    pub(super) fn open_shared_link(
        &mut self,
        raw: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.loaded && !self.client.chooser {
            self.startup_path = Some(raw.into());
            return;
        }
        let link = match parser::parse(raw) {
            Ok(link) => link,
            Err(reason) => {
                self.toast = Some(reason.into());
                cx.notify();
                return;
            }
        };
        if let Some(thread) = link.thread {
            let target = self
                .link_hosts(cx)
                .find(|ws| {
                    link.environment
                        .is_none_or(|id| ws.state.environment_id == id)
                        && ws.state.threads.iter().any(|t| {
                            t.id == thread
                                && !t.unsent
                                && !t.side_chat
                                && t.section != Section::Archived
                        })
                })
                .map(|ws| ws.host_id);
            if let Some(host) = target {
                self.open_linked_thread(host, thread, link, window, cx);
            } else if !link.text.is_empty()
                || !link
                    .environment
                    .is_some_and(|machine| self.open_reader(machine, thread, window, cx))
            {
                self.toast =
                    Some("This thread is not available on a connected G3 Code machine.".into());
            }
        } else if link.repository.is_some() {
            self.open_repository_link(link, window, cx);
        } else {
            self.scratch_link(link, window, cx);
        }
        cx.notify();
    }

    fn link_hosts<'a>(&'a self, cx: &'a App) -> impl Iterator<Item = &'a Workspace> {
        std::iter::once(self).chain(self.other_hosts(cx).into_iter().map(|(_, owner)| owner))
    }

    fn scratch_link(&mut self, mut link: Link, window: &mut Window, cx: &mut Context<Self>) {
        // Prefer the local desktop. On a remote-only desktop use the
        // foreground machine before trying another writable connection.
        let host = self
            .link_hosts(cx)
            .filter(|ws| ws.writable_host() && ws.state.scratch_workspace_root.is_some())
            .min_by_key(|ws| (ws.client.remote, ws.host_id != self.host_id))
            .map(|ws| ws.host_id);
        let Some(host) = host else {
            self.toast = Some(
                "None of your machines can start a thread without a project right now.".into(),
            );
            return;
        };
        if let Some(url) = link.pull.take() {
            if !link.text.is_empty() {
                link.text.push_str("\n\n");
            }
            link.text.push_str(&url);
        }
        self.route_link_draft(host, None, link.draft(), window, cx);
    }

    fn route_link_draft(
        &mut self,
        host: EntityId,
        project: Option<Id>,
        draft: InitialDraft,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if host == self.host_id {
            self.route_prompt_link(
                host,
                move |ws, w, cx| ws.open_link_draft(project, draft, w, cx),
                window,
                cx,
            );
        } else if self.pending.is_some()
            || self.has_pending_host_switch(cx)
            || self.link_checkout.is_some()
            || self
                .other_host(host, cx)
                .is_none_or(|view| view.read(cx).link_checkout.is_some())
        {
            self.toast =
                Some("Finish opening the current thread before opening another link.".into());
        } else {
            // Do not put the destination's hidden chat in window history
            // while waiting for its new draft to be created.
            self.switch_to_link_draft(host, project, draft, window, cx);
        }
    }

    fn route_prompt_link(
        &mut self,
        host: EntityId,
        open: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.pending.is_some()
            || self.has_pending_host_switch(cx)
            || self.link_checkout.is_some()
        {
            self.toast =
                Some("Finish opening the current thread before opening another link.".into());
            return;
        }
        if !self.finish_quote(window, cx) || self.pending_queue_edits(window, cx) {
            return;
        }
        if host == self.host_id {
            open(self, window, cx);
            return;
        }
        let Some(view) = self.other_host(host, cx) else {
            return;
        };
        let owner = view.read(cx);
        if owner.pending.is_some()
            || owner.link_checkout.is_some()
            || owner.workflows.as_ref().is_some_and(|page| page.dirty(cx))
        {
            self.toast = Some("The destination machine is busy. Try the link again.".into());
            return;
        }
        self.save_draft();
        self.remember_panels();
        self.activate_other(&view, window, cx);
        window.defer(cx, move |window, cx| {
            view.update(cx, |target, cx| {
                if target.is_foreground(cx) && target.writable_host() {
                    open(target, window, cx);
                    cx.notify();
                }
            })
        });
    }

    pub(super) fn open_link_draft(
        &mut self,
        project: Option<Id>,
        draft: InitialDraft,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.writable_host()
            || self.pending.is_some()
            || project.is_some_and(|p| {
                self.project_archived(p) || !self.state.projects.iter().any(|item| item.id == p)
            })
        {
            self.toast = Some("This machine cannot create the requested draft right now.".into());
            return;
        }
        if let Some(id) = self.reusable_draft(project, cx) {
            self.open_reusable_draft(project, id, Some(draft), false, window, cx);
        } else {
            self.settings = None;
            self.create_draft(project, None, Some(draft));
        }
    }

    fn open_linked_thread(
        &mut self,
        host: EntityId,
        id: Id,
        link: Link,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if host != self.host_id {
            let Some(view) = self.other_host(host, cx) else {
                return;
            };
            if self.pending.is_some()
                || self.has_pending_host_switch(cx)
                || self.link_checkout.is_some()
                || view.read(cx).link_checkout.is_some()
            {
                self.toast =
                    Some("Finish opening the current thread before opening another link.".into());
                return;
            }
            if view.read(cx).popouts.contains(id) {
                view.update(cx, |ws, cx| ws.popouts.open_prompt(id, link.draft(), cx));
                return;
            }
            // Select the thread before switching the window. Activating the
            // machine first would record its last chat as a spurious visit.
            self.switch_host(host, Some(Act::HostThread(host, id)), window, cx);
            if !link.text.is_empty() {
                window.defer(cx, move |window, cx| {
                    view.update(cx, |ws, cx| {
                        if ws.is_foreground(cx) && ws.selected == Some(id) {
                            ws.offer_linked_prompt(id, link.draft(), window, cx);
                        }
                    })
                });
            }
            return;
        }
        self.route_prompt_link(
            host,
            move |ws, window, cx| {
                if ws.popouts.contains(id) {
                    ws.popouts.open_prompt(id, link.draft(), cx);
                    return;
                }
                ws.act(Act::Open(id), window, cx);
                if ws.selected == Some(id) && !link.text.is_empty() {
                    ws.offer_linked_prompt(id, link.draft(), window, cx);
                }
            },
            window,
            cx,
        )
    }

    fn link_editable(&self, id: Id, cx: &App) -> bool {
        self.writable_host()
            && self.is_foreground(cx)
            && self.answer_for(id).is_none()
            && self.current().is_some_and(|t| {
                t.id == id && !t.conversation_locked() && t.section != Section::Archived
            })
            && !self.popouts.contains(id)
            && self.queue.editing(id).is_none()
            && !self.attachment_transfers.pending(id)
            && !self.submissions.values().any(|s| s.0 == id)
            && !self.rewinding.values().any(|thread| *thread == id)
            && !self.composer.read(cx).is_composing()
            && self.composer.read(cx).is_editable()
    }

    pub(super) fn offer_linked_prompt(
        &mut self,
        id: Id,
        draft: InitialDraft,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if draft.text.is_empty() {
            return;
        }
        if !self.link_editable(id, cx) {
            self.toast = Some("The composer is busy or read-only. Your draft was kept.".into());
            cx.notify();
            return;
        }
        let before = self.composer.read(cx).value();
        let files = self.attachments.get(&id).cloned().unwrap_or_default();
        let reply = self.replies.get(&id).map(|r| r.with_prompt(""));
        if (before.trim().is_empty() || before.as_ref() == draft.text)
            && files.is_empty()
            && reply.is_none()
        {
            self.apply_initial_draft(id, draft, window, cx);
            cx.notify();
            return;
        }
        let generation = self.draft_generation;
        let result=window.prompt(PromptLevel::Info,"Linked prompt ready",
            Some("This thread already has a draft. Replace it and its attachments with the linked prompt?"),
            &[PromptButton::cancel("Keep draft"), PromptButton::new("Replace draft")],cx);
        cx.spawn_in(window, async move |weak, cx| {
            if !matches!(result.await, Ok(1)) {
                return;
            }
            let _ = weak.update_in(cx, |ws, window, cx| {
                if ws.link_editable(id, cx)
                    && ws.draft_generation == generation
                    && ws.composer.read(cx).value() == before
                    && ws.attachments.get(&id).map_or(&[][..], Vec::as_slice) == files
                    && ws.replies.get(&id).map(|r| r.with_prompt("")) == reply
                {
                    ws.attachments.remove(&id);
                    ws.replies.remove(&id);
                    ws.apply_initial_draft(id, draft, window, cx);
                } else {
                    ws.toast = Some(
                        "The draft changed while the link was open. Your changes were kept.".into(),
                    );
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn link_model(&self, provider: &str, model: Option<&str>) -> Option<(Selection, bool)> {
        let driver = if provider.eq_ignore_ascii_case("claude") {
            "claudeAgent"
        } else {
            provider
        };
        let mut providers = self.picker_providers();
        providers.sort_by_key(|p| !p.ready);
        let mut fallback = None;
        for p in providers {
            if !driver_name(p.driver_name()).eq_ignore_ascii_case(driver) {
                continue;
            }
            let entries = self.catalog(p);
            let visible = || {
                entries
                    .iter()
                    .filter(|entry| !entry.hidden && Self::current_model(p, &entry.slug))
            };
            if let Some(slug) = model
                && let Some(entry) = visible()
                    .find(|e| e.slug.eq_ignore_ascii_case(slug))
                    .or_else(|| visible().find(|e| e.name.eq_ignore_ascii_case(slug)))
            {
                return Some((p.selection_for(&entry.slug, &self.selection), true));
            }
            if fallback.is_none()
                && let Some(default) = visible()
                    .find(|e| Some(e.slug.as_str()) == p.preferred_model())
                    .or_else(|| visible().next())
            {
                fallback = Some((
                    p.selection_for(&default.slug, &self.selection),
                    model.is_none(),
                ));
            }
        }
        fallback
    }

    pub(super) fn apply_link_details(&mut self, id: Id, details: Details, cx: &mut Context<Self>) {
        let mut notice = "Prompt added from a link. Read it before sending.".to_owned();
        if let Some(provider) = details.provider {
            if let Some((selection, exact)) = self.link_model(&provider, details.model.as_deref()) {
                // The choice belongs to this draft only. Opening a URL must not
                // change the model used by the next unrelated conversation.
                self.model_history.reseed(id, &selection, false);
                self.selection = selection;
                if !exact {
                    notice.push_str(
                        " The requested model is unavailable. Using the provider’s default.",
                    );
                }
            } else {
                notice
                    .push_str(" The requested provider is unavailable. Using your default model.");
            }
        }
        if details.removed > 0 {
            let suffix = if details.removed == 1 { "" } else { "s" };
            self.toast = Some(format!(
                "Removed {} hidden character{suffix}. This prompt may be malicious. {notice}",
                details.removed
            ));
        } else {
            self.temporary_notice(notice, cx);
        }
    }
}
