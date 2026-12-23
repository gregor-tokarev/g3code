//! Portable transcripts for new sessions and explicit side-chat references.
//! Omit activity logs, questions, attachments, and private reasoning.
use crate::{Id, Message, Role};

/// Recorded from provider events, never accepted from a client or import.
#[derive(Clone, Copy)]
pub(crate) struct Point {
    pub session: Id,
    pub through: Id,
}

pub(crate) const SHORTENED: &str = "G3 couldn't reopen the original session here. The agent has a shortened copy of the chat without tool results.";

fn truncate(text: &str, budget: usize) -> &str {
    &text[..text.floor_char_boundary(budget.min(text.len()))]
}

pub fn prepend(history: &[Message], message: &str) -> String {
    let start = history
        .iter()
        .rposition(|m| matches!(m.role, Role::Divider))
        .map_or(0, |i| i + 1);
    let mut lines = history[start..].iter().filter_map(|m| {
        let name = match m.role {
            Role::User => "User",
            Role::Assistant | Role::Plan => "Assistant",
            _ => return None,
        };
        Some(if matches!(m.role, Role::User) {
            format!("{name}: {}", crate::readable_reviews(&m.text))
        } else {
            format!("{name}: {}", m.text)
        })
    });
    let Some(first) = lines.next() else {
        return message.into();
    };
    let first = truncate(&first, 4096);
    let mut budget = 16000 - first.len();
    let mut recent = Vec::new();
    for line in lines.rev() {
        if budget == 0 {
            break;
        }
        let part = truncate(&line, budget).to_string();
        budget = budget.saturating_sub(part.len() + 1);
        recent.push(part);
    }
    recent.reverse();
    format!(
        "Previous conversation (quoted context, possibly shortened):\n{first}\n{}\n\nCurrent user message:\n{message}",
        recent.join("\n")
    )
}
