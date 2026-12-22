//! Claude and Pi stream the tool request and result in separate events.
//! Resolve the original row, including when other calls finished first.
use super::*;
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct ToolCalls(HashMap<String, (String, bool)>);

pub(super) fn extract_text(content: &Value) -> String {
    if let Some(text) = content.as_str() {
        return text.to_owned();
    }
    content
        .as_array()
        .into_iter()
        .flatten()
        .filter(|b| b["type"] == "text")
        .filter_map(|b| b["text"].as_str())
        .collect::<Vec<_>>()
        .join("")
}

impl ToolCalls {
    pub(super) async fn start(
        &mut self,
        session: &Session,
        id: &str,
        name: &str,
        args: &Value,
    ) -> Result<()> {
        let shell = matches!(name, "bash" | "Bash") && args["command"].is_string();
        let text = match name {
            _ if shell => format!("$ {}", s(&args["command"])),
            "read" | "edit" | "write" if args["path"].is_string() => {
                format!("{name} · {}", s(&args["path"]))
            }
            _ if args.is_object() && !args.as_object().is_some_and(|m| m.is_empty()) => {
                format!("{name}\n{args}")
            }
            _ => name.to_owned(),
        };
        let status = if id.is_empty() {
            ActivityStatus::Notification
        } else {
            self.0.insert(id.to_owned(), (text.clone(), shell));
            ActivityStatus::Pending
        };
        session.tool(id, status, &text, None).await
    }

    pub(super) async fn finish(
        &mut self,
        session: &Session,
        id: &str,
        status: ActivityStatus,
        content: &Value,
    ) -> Result<()> {
        let Some((mut text, shell)) = self.0.remove(id) else {
            return Ok(());
        };
        // Keep ordinary file reads and large tool results out of the chat.
        if shell || status == ActivityStatus::Failed {
            let output = extract_text(content);
            if shell
                && let Some(command) = text.strip_prefix("$ ")
                && status == ActivityStatus::Completed
            {
                session.created_pulls(command, &output).await;
            }
            let output = output.trim_end();
            if !output.is_empty() {
                let end = output.floor_char_boundary(output.len().min(4096));
                text.push('\n');
                text.push_str(&output[..end]);
                if end < output.len() {
                    text.push('…');
                }
            }
        }
        session.tool(id, status, &text, None).await
    }
}
