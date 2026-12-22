//! The host being investigated owns the playbook. Prepare a fresh one
//! when switching machines, leaving any unrelated attachments behind.
use super::*;
use crate::ui::composer::reference::mention;

impl Workspace {
    pub(in crate::ui) fn start_triage(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.finish_quote(window, cx) || self.pending_queue_edits(window, cx) {
            return;
        }
        let before = self.draft_generation;
        self.prepare_triage_on(None, window, cx, move |ws, file, w, cx| {
            if ws.draft_generation != before {
                ws.toast = Some("Your draft changed. Open triage again when you're ready.".into());
                return;
            }
            let text = format!("Read {} and follow it. ", mention(&file));
            ws.open_link_draft(
                None,
                InitialDraft {
                    text,
                    playbook: Some(file),
                    ..Default::default()
                },
                w,
                cx,
            );
        });
    }

    pub(in crate::ui) fn prepare_triage_on(
        &mut self,
        host: Option<EntityId>,
        window: &mut Window,
        cx: &mut Context<Self>,
        ready: impl FnOnce(&mut Self, PathBuf, &mut Window, &mut Context<Self>) + 'static,
    ) {
        if self.attachment_transfers.triage_pending {
            return;
        }
        let target = match host {
            Some(id) => self.other_host(id, cx),
            None => Some(cx.entity()),
        };
        let Some(target) = target else {
            self.toast = Some("The selected machine is no longer connected.".into());
            return;
        };
        let owner = if host.is_some() {
            target.read(cx)
        } else {
            &*self
        };
        if !owner.can_upload_files()
            || owner.state.triage_version.is_none()
            || owner.state.scratch_workspace_root.is_none()
        {
            self.toast=Some("This machine cannot prepare a triage draft. Run g3code triage in a terminal on that machine.".into());
            return;
        }
        let selected = self.selected;
        let target = target.downgrade();
        self.attachment_transfers.triage_pending = true;
        const PREPARING: &str = "Starting triage…";
        self.toast = Some(PREPARING.into());
        cx.spawn_in(window,async move|weak,cx|{
            let prepared=request(&target,Request::PrepareTriage,cx).await;
            let _=weak.update_in(cx,|ws,w,cx|{
                ws.attachment_transfers.triage_pending=false;
                if ws.toast.as_deref()==Some(PREPARING){ws.toast=None;}
                cx.notify();
                if !ws.is_foreground(cx) || !ws.writable_host() || ws.settings.is_some() || ws.menu.is_some()
                    || selected!=ws.selected || ws.pending.is_some() || ws.has_pending_host_switch(cx)
                    || ws.attachment_transfers.previewing() || ws.link_checkout.is_some(){return;}
                match prepared{
                    Ok(api::Event::TriageReady(file)) if g3_server::triage::is_playbook(&file)=>ready(ws,file,w,cx),
                    Err(error)=>ws.toast=Some(format!("Could not prepare triage. {error} Run g3code triage in a terminal on that machine.")),
                    _=>ws.toast=Some("Could not verify the triage playbook. Run g3code triage in a terminal on that machine.".into()),
                }
            });
        }).detach();
    }

    pub(in crate::ui) fn triage_playbook(&self, thread: &Thread, cx: &App) -> Option<&PathBuf> {
        if !thread.unsent || thread.project.is_some() {
            return None;
        }
        self.attachments.get(&thread.id)?.iter().find(|path| {
            g3_server::triage::is_playbook(path)
                && self.composer.read(cx).value().contains(&mention(path))
        })
    }
}
