//! Expand a local skill at the original caret only. Reads go through the
//! workspace or provider's normal file checks on the machine that owns it.
use super::*;
use std::ops::Range;

#[derive(Default)]
pub(in crate::ui::composer) struct Expansions {
    // Keep timed-out serials until the late file response arrives so it
    // cannot fall through to the file editor and replace a document.
    reads: HashMap<u64, Option<Read>>,
}

struct Read {
    owner: Id,
    thread: Id,
    cwd: PathBuf,
    provider: String,
    path: PathBuf,
    input: EntityId,
    text: SharedString,
    range: Range<usize>,
    _timer: Task<()>,
}

impl Expansions {
    pub(in crate::ui::composer) fn pending(&self, owner: Id) -> bool {
        self.reads
            .values()
            .flatten()
            .any(|read| read.owner == owner)
    }
}

fn instructions(content: &str) -> Option<String> {
    let text = content
        .trim_start_matches('\u{feff}')
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    let mut lines = text.split_inclusive('\n');
    let mut body = text.as_str();
    if let Some(header) = lines.next()
        && header.trim_end() == "---"
    {
        let mut offset = header.len();
        for line in lines {
            offset += line.len();
            if matches!(line.trim_end(), "---" | "...") {
                body = &text[offset..];
                break;
            }
        }
    }
    let body = body.trim();
    // File contents alone cannot make another conversation readable.
    (!body.is_empty()).then(|| format!("{}\n", thread::unbound(body)))
}

impl Workspace {
    pub(in crate::ui::composer) fn expand_skill(
        &mut self,
        owner: Id,
        name: &str,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.waiting_for_attachments(owner, cx) {
            return;
        }
        let thread = self.queue.thread(owner).unwrap_or(owner);
        let Some((_, _, input)) = self.reply_context(owner) else {
            return;
        };
        let Some(chat) = self.state.threads.iter().find(|t| t.id == thread) else {
            return;
        };
        let Some(path) = self
            .skills_for(Some(owner))
            .iter()
            .find(|skill| skill.name == name)
            .and_then(|skill| skill.instructions.clone())
        else {
            return;
        };
        if input.read(cx).selections().len() != 1 || chat.conversation_locked() {
            return;
        }
        let provider = self.skill_provider(owner).to_owned();
        let action = if path.is_absolute() {
            WorkspaceAction::ProviderSkills {
                provider: provider.clone(),
                instructions: Some(path.clone()),
            }
        } else {
            WorkspaceAction::Read(path.clone())
        };
        let input = input.clone();
        let cwd = chat.cwd.clone();
        let serial = match self.client.send(Request::Workspace(thread, action)) {
            Ok(serial) => serial,
            Err(err) => {
                self.toast = Some(err.to_string());
                return;
            }
        };
        let timer = cx.spawn(async move |view, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(15))
                .await;
            let _ = view.update(cx, |ws, cx| {
                if let Some(read) = ws
                    .attachment_transfers
                    .skills
                    .reads
                    .get_mut(&serial)
                    .and_then(Option::take)
                    && ws.skill_target(&read, cx).is_some()
                {
                    ws.temporary_notice("Skill instructions took too long to load.".into(), cx);
                }
                cx.notify();
            });
        });
        self.attachment_transfers.skills.reads.insert(
            serial,
            Some(Read {
                owner,
                thread,
                cwd,
                provider,
                path,
                input: input.entity_id(),
                text: input.read(cx).value(),
                range,
                _timer: timer,
            }),
        );
        input.update(cx, |s, cx| s.focus(window, cx));
        cx.notify();
    }

    fn skill_target(&self, read: &Read, cx: &App) -> Option<Entity<TextareaState>> {
        if !self.is_foreground(cx)
            || self.disconnected
            || self.settings.is_some()
            || self.welcome
            || self.menu.is_some()
            || self.inbox.is_some()
            || self.workflows.is_some()
            || (self.selected != Some(read.thread) && self.panel != Some(Panel::Side(read.thread)))
            || self.queue_owner(read.thread) != read.owner
            || self.skill_provider(read.owner) != read.provider
            || !self.state.threads.iter().any(|t| {
                t.id == read.thread
                    && t.cwd == read.cwd
                    && !t.conversation_locked()
                    && t.section != Section::Archived
            })
        {
            return None;
        }
        let (_, _, editor) = self.reply_context(read.owner)?;
        let input = editor.read(cx);
        (editor.entity_id() == read.input
            && input.value() == read.text
            && input.selections().len() == 1
            && input.selected_range() == (read.range.end..read.range.end))
            .then(|| editor.clone())
    }

    pub(in crate::ui) fn receive_skill_text(
        &mut self,
        serial: Option<u64>,
        event: &api::Event,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(pending) = serial.and_then(|s| self.attachment_transfers.skills.reads.remove(&s))
        else {
            return false;
        };
        let Some(read) = pending else {
            return true;
        };
        if self.toast.as_deref() == Some("Loading skill instructions…") {
            self.toast = None;
        }
        let Some(editor) = self.skill_target(&read, cx) else {
            return true;
        };
        let inserted = match event {
            api::Event::Workspace(id, WorkspaceResult::File(path, body, _))
                if *id == read.thread && path.ends_with(&read.path) =>
            {
                instructions(body)
            }
            _ => None,
        };
        let Some(inserted) = inserted else {
            if editor.read(cx).focus_handle(cx).is_focused(window) {
                self.suggest_for(read.owner, true, cx);
            }
            self.temporary_notice(
                "Couldn’t insert skill instructions. Choose a complete, readable local skill file."
                    .into(),
                cx,
            );
            return true;
        };
        if !fits_draft(&read.text, &read.range, &inserted) {
            self.temporary_notice(
                "Adding this skill would exceed the 120,000 character limit.".into(),
                cx,
            );
            return true;
        }
        let mut text = read.text.to_string();
        let caret = read.range.start + inserted.len();
        text.replace_range(read.range, &inserted);
        self.completion = None;
        editor.update(cx, |s, cx| {
            s.replace_all(text.clone(), window, cx);
            s.set_selected_range(caret..caret, cx);
            let _ = s.set_tokens(self.draft_content_for(Some(read.owner), text, None), cx);
        });
        if editor == self.composer {
            self.sync_composer_text_state(cx);
        }
        true
    }
}
