// Only the running agent gets the tools, scoped to its current conversation.
// Paths, network requests, and opening an existing browser are not capabilities.
use super::*;
use crate::{browser::Viewport, html::Page};
use anyhow::ensure;
use std::time::Duration;

pub(super) fn tools() -> Value {
    let inline = json!({"type":"string","minLength":1,"maxLength":512_000,
        "description":"Complete self-contained HTML. Inline CSS and scripts are supported. No file access or network. Use transparent backgrounds and the theme variables --foreground, --background, --card, --border, --accent, --chart-1 to --chart-6 and --font-sans."});
    json!([
        {
            "type":"function","name":"html_preview",
            "description":"Check a self-contained HTML visual before showing it. Returns a PNG, contentHeight and console messages.",
            "inputSchema":{"type":"object","properties":{
                "html":inline, "width":{"type":"integer","minimum":240,"maximum":1600,"description":"Default 728 CSS pixels."},
                "appearance":{"type":"string","enum":["light","dark"]}
            },"required":["html"],"additionalProperties":false}
        },
        {
            "type":"function","name":"html_render",
            "description":"Show a finished interactive HTML visual in this thread. Use the contentHeight from html_preview. The layout follows the width of the chat. Leave an 8px gutter for selection and shadows.",
            "inputSchema":{"type":"object","properties":{
                "html":inline, "title":{"type":"string","minLength":1,"maxLength":200},
                "height":{"type":"integer","minimum":80,"maximum":2000}
            },"required":["html","title","height"],"additionalProperties":false}
        }
    ])
}

pub(super) async fn call(session: &Session, params: &Value) -> Value {
    match execute(session, params).await {
        Ok(content) => json!({"success":true, "contentItems":content}),
        Err(reason) => {
            json!({"success":false, "contentItems":[{"type":"inputText","text":reason.to_string()}]})
        }
    }
}

async fn execute(session: &Session, params: &Value) -> Result<Value> {
    ensure!(params["namespace"].is_null(), "Unknown tool namespace");
    let args = &params["arguments"];
    let html = args["html"]
        .as_str()
        .context("Provide the full HTML inline.")?;
    ensure!(
        !html.trim().is_empty() && html.len() <= 512_000,
        "Provide 1 to 512000 bytes of inline HTML."
    );
    ensure!(
        args.get("path").is_none(),
        "Only self-contained inline HTML is supported."
    );
    match s(&params["tool"]) {
        "html_preview" => {
            let width = args
                .get("width")
                .map_or(Some(728), Value::as_u64)
                .filter(|w| (240..=1600).contains(w))
                .context("Choose a width from 240 to 1600.")? as u32;
            let dark = args["appearance"] != "light";
            let view = Viewport {
                width,
                height: 80,
                dark: Some(dark),
            };
            let (size, console, image) = tokio::time::timeout(Duration::from_secs(15), async {
                let mut page = Page::open(html, view).await?;
                let capture = page.preview(view).await;
                page.close().await;
                capture
            })
            .await
            .context("HTML preview timed out.")??;
            let summary = json!({"width":width, "contentHeight":size, "capturedHeight":size.min(2000), "consoleMessages":console});
            Ok(
                json!([{"type":"inputText","text":summary.to_string()},{"type":"inputImage","imageUrl":format!("data:image/png;base64,{image}")}]),
            )
        }
        "html_render" => {
            let height = args["height"]
                .as_u64()
                .filter(|h| (80..=2000).contains(h))
                .context("Choose a height from 80 to 2000.")? as u32;
            let title = s(&args["title"]).trim();
            ensure!(
                !title.is_empty() && title.chars().count() <= 200,
                "Use a title of 1 to 200 characters."
            );
            session
                .emit(Update::Html(Box::new(HtmlRender {
                    title: title.into(),
                    height,
                    html: html.into(),
                })))
                .await?;
            Ok(json!([{"type":"inputText","text":"Shown in the conversation."}]))
        }
        _ => bail!("Unknown tool"),
    }
}
