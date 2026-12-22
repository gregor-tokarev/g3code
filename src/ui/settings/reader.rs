use super::*;
use kit::component::live_region::LiveRegion;
use unicode_segmentation::UnicodeSegmentation;

const STATUS: &str = "Status only";
const EVERYTHING: &str = "Everything";

#[derive(Default)]
pub(super) struct Reader {
    thread: Option<Id>,
    turn: Option<Id>,
    question: Option<Id>,
    level: &'static str,
    tail: Option<Id>,
    step: Option<Id>,
    status: SharedString,
    detail: SharedString,
    quiet_until: i64,
}

fn active_status(thread: &api::Thread, question: Option<&Question>) -> Option<&'static str> {
    match question {
        Some(q) if q.is_approval() => Some("Needs approval"),
        Some(_) => Some("Needs your input"),
        None if thread.running => Some("Working"),
        None => None,
    }
}

fn outcome(message: Option<&Message>) -> &'static str {
    match message {
        Some(m) if matches!(m.role, api::Role::Error) => "Failed",
        Some(m) if matches!(m.role, api::Role::Notice) && m.text == "Turn interrupted" => "Stopped",
        _ => "Done",
    }
}

fn spoken(text: &str, limit: usize) -> String {
    let mut value = String::new();
    let mut remaining = limit;
    for grapheme in text.graphemes(true) {
        let count = grapheme.chars().count();
        if count > remaining {
            value.push('…');
            break;
        }
        remaining -= count;
        if !matches!(grapheme, "`" | "*") {
            value.push_str(grapheme);
        }
    }
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl Reader {
    // A thread change and a level change both set a new baseline. Neither should
    // replay history or read out the in-progress token stream.
    fn update(
        &mut self,
        thread: Id,
        turn: Option<Id>,
        question: Option<&Question>,
        level: &'static str,
        messages: &[Message],
    ) {
        let tail = messages.last().map(|m| m.id);
        let question_id = question.map(|q| q.id);
        let now = chrono::Utc::now().timestamp_millis();
        if self.thread != Some(thread) {
            *self = Self {
                thread: Some(thread),
                turn,
                question: question_id,
                level,
                tail,
                step: tail,
                ..Default::default()
            };
            return;
        }
        let next_status = match question {
            Some(q) if question_id != self.question => Some(if q.is_approval() {
                "Needs approval"
            } else {
                "Needs your input"
            }),
            None if turn != self.turn && turn.is_some() => Some("Working"),
            None if turn.is_none() && self.turn.is_some() => Some(outcome(messages.last())),
            _ => None,
        };
        let mut read = Vec::new();
        if self.level != level {
            self.step = tail;
            self.detail = SharedString::default();
        } else if level != STATUS && self.tail != tail {
            // The final message stays in the transcript. Read a message only
            // after the agent has moved on to another step in the same turn.
            if let Some(index) = self
                .tail
                .and_then(|id| messages.iter().rposition(|m| m.id == id))
            {
                for pair in messages[index..].windows(2) {
                    if matches!(pair[0].role, api::Role::Assistant)
                        && matches!(
                            pair[1].role,
                            api::Role::Activity | api::Role::Plan | api::Role::Assistant
                        )
                    {
                        let text = spoken(&pair[0].text, 2000);
                        if !text.is_empty() {
                            read.push(text);
                        }
                    }
                }
            }
        }
        if !read.is_empty() {
            if let Some(status) = next_status {
                read.push(status.into());
            }
            let text = read.join(" ");
            self.quiet_until = now + (text.chars().count() as i64 * 50).clamp(2000, 15000);
            self.detail = text.into();
        } else if let Some(status) = next_status {
            self.status = status.into();
            self.quiet_until = self.quiet_until.max(now + 2000);
        } else if level == EVERYTHING
            && self.step != tail
            && turn.is_some()
            && question.is_none()
            && now >= self.quiet_until
            && let Some(step) = messages
                .last()
                .filter(|m| matches!(m.role, api::Role::Activity))
        {
            self.step = tail;
            let summary = step.text.lines().next().unwrap_or_default();
            self.detail = if summary.starts_with("Reasoning") {
                "Thinking".into()
            } else {
                spoken(summary, 120).into()
            };
            self.quiet_until = now + 2000;
        } else if self.question != question_id {
            self.status = SharedString::default();
        }
        self.tail = tail;
        self.turn = turn;
        self.question = question_id;
        self.level = level;
    }
}

impl Workspace {
    pub(in crate::ui) fn desktop_title(&self) -> String {
        let Some(t) = self.current() else {
            return "G3 Code".to_string();
        };
        let project = self.project_name(t.project);
        let thread = Self::chat_title(t).trim();
        if self.popout.is_some() && !thread.is_empty() {
            return thread.to_owned();
        }
        if !self.pref_on("reader-title", false) {
            return if thread.is_empty() {
                "G3 Code".into()
            } else {
                format!("{project} / {thread}")
            };
        }
        let name = if thread.is_empty() {
            "G3 Code".into()
        } else {
            format!("{thread} - {project}")
        };
        if let Some(status) = active_status(t, self.questions.get(&t.id)) {
            format!("{status}: {name}")
        } else {
            name
        }
    }

    pub(in crate::ui) fn announce_thread(&mut self, root: Stateful<Div>) -> Stateful<Div> {
        if let Some((id, turn)) = self.current().map(|t| (t.id, t.active_turn)) {
            let level = match self.preference("reader-announcements", STATUS) {
                EVERYTHING => EVERYTHING,
                "Status and messages" => "Status and messages",
                _ => STATUS,
            };
            self.preferences.reader.update(
                id,
                turn,
                self.questions.get(&id),
                level,
                &self.messages,
            );
        } else if self.preferences.reader.thread.is_some() {
            self.preferences.reader = Reader::default();
        }
        let reader = &self.preferences.reader;
        root.child(
            LiveRegion::new("thread-status", reader.status.clone())
                .absolute()
                .size_0()
                .overflow_hidden(),
        )
        .child(
            LiveRegion::new("thread-detail", reader.detail.clone())
                .absolute()
                .size_0()
                .overflow_hidden(),
        )
    }
}
