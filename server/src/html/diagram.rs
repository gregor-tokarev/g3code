//! Render a standalone Mermaid document in an ephemeral offline target.
//! The source is data. Only the pinned renderer and sanitizer are executable.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};

const PELE: &str = include_str!("../../../assets/diagram/pele.global.js");
const PURIFY: &str = include_str!("../../../assets/diagram/purify.min.js");
const RENDER: &str = include_str!("../../../assets/diagram/render.js");

/// Owned by one Files panel. Only sanitized diagrams can access this page.
/// Each change gets a fresh, opaque frame. Reuse the process across resizes.
#[derive(Default)]
pub struct DiagramRenderer {
    page: Option<Page>,
}

impl DiagramRenderer {
    pub async fn close(&mut self) {
        if let Some(mut page) = self.page.take() {
            page.close().await;
        }
    }

    pub async fn render(
        &mut self,
        source: &str,
        dark: bool,
        colors: &str,
        width: u32,
    ) -> Result<Vec<u8>> {
        ensure!(source.len() <= 512_000, "Diagram source is too large");
        ensure!(
            colors
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "#-:; ".contains(c)),
            "Invalid diagram palette"
        );
        let font = STANDARD.encode(include_bytes!("../../../assets/Inter-400.ttf"));
        let data = STANDARD.encode(source.trim().as_bytes());
        let html = format!(
            r#"<!doctype html><meta charset="utf-8">
        <style>@font-face {{font-family:Inter;src:url(data:font/ttf;base64,{font})}}
        :root{{{colors}}}
        body{{margin:0;overflow:hidden;background:var(--pele-bg);font:16px Inter,sans-serif}}
        #chart{{display:flex;width:100%}} *{{animation:none!important}}</style>
        <div id="chart" data-source="{data}"></div>
        <script>{PELE}
        </script><script>{PURIFY}
        </script><script>{RENDER}</script>"#
        );
        let view = Viewport {
            width: width.clamp(32, 2400),
            height: 2400,
            dark: Some(dark),
        };
        let mut page = if let Some(mut page) = self.page.take() {
            page.resize(view).await?;
            page.set_content(&html, true).await?;
            page.await_paint().await?;
            page
        } else {
            let mut page = Page::isolated(&html, view, true, Surface::Diagram).await?;
            page.await_paint().await?;
            page
        };
        let result = capture(&mut page).await;
        self.page = Some(page);
        result
    }
}

async fn capture(page: &mut Page) -> Result<Vec<u8>> {
    let metrics = page
        .call(
            "Runtime.evaluate",
            json!({
                "returnByValue":true,
                "awaitPromise":true,
                "expression":"window.diagramReady"
            }),
        )
        .await?;
    let size = &metrics["result"]["value"];
    if let Some(error) = size["error"].as_str() {
        bail!("{}", error.chars().take(300).collect::<String>())
    }
    let width = size["width"].as_u64().unwrap_or(0);
    let height = size["height"].as_u64().unwrap_or(0);
    ensure!(
        (1..=2400).contains(&width) && (1..=2400).contains(&height),
        "Invalid diagram size ({width} × {height})"
    );
    let image = page
        .call(
            "Page.captureScreenshot",
            json!({"format":"png","fromSurface":true,
        "clip":{"x":0,"y":0,"width":width,"height":height,"scale":1}}),
        )
        .await?;
    Ok(STANDARD.decode(
        image["data"]
            .as_str()
            .context("Could not capture diagram")?,
    )?)
}
