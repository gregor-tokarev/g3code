//! Self-contained conversation documents and file previews. Each gets an ephemeral
//! profile and a sandboxed, opaque origin inside an offline browser. This is
//! deliberately separate from the user's browser tabs.
mod diagram;
pub use diagram::DiagramRenderer;

use crate::browser::{Pipe, Surface, Viewport, start};
use anyhow::{Context, Result, bail, ensure};
use futures_util::StreamExt;
use serde_json::{Value, json};
use std::time::Duration;
use tokio::{net::unix::OwnedReadHalf, process::Child};
use tokio_util::codec::{AnyDelimiterCodec, FramedRead};

pub struct Page {
    child: Child,
    _profile: tempfile::TempDir,
    pipe: Pipe,
    input: FramedRead<OwnedReadHalf, AnyDelimiterCodec>,
    height: u32,
    console: Vec<Value>,
}

/// A fully initialized, isolated file target, ready for the desktop browser
/// toolbar to take over its screencast. It never joins a normal tab profile.
pub struct FileTab {
    pub process: Child,
    pub profile: tempfile::TempDir,
    pub pipe: Pipe,
    pub input: FramedRead<OwnedReadHalf, AnyDelimiterCodec>,
    pub target: String,
}

pub enum Frame {
    Png(String, u64),
    Height(u32),
}

const SHELL: &str = r#"<!doctype html><html>
<meta charset="utf-8">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data: blob:; font-src data:; media-src data: blob:; frame-src about:; form-action 'none'; base-uri 'none'">
<style>body {margin:0;background:white} iframe {display:block;border:0;width:100%;height:100vh}</style>
<script>
window.pageHeight=0;
window.frameReady=new Promise(resolve=>{window.frameLoaded=resolve});
window.diagramReady=new Promise(resolve=>{window.diagramRendered=resolve});
window.addEventListener("message", event=>{
  if(event.source!==document.querySelector("iframe").contentWindow) return;
  const h=event.data;
  if(h?.type==="diagram") window.diagramRendered(h);
  if(Number.isInteger(h) && h!==window.pageHeight){
    window.pageHeight=h;
    console.debug("document-height", h);
  }
});
</script>
<iframe onload="window.frameLoaded()" sandbox="allow-scripts" referrerpolicy="no-referrer" srcdoc=""#;

const DEFAULTS: &str = r#"<!doctype html>
<meta charset="utf-8">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data: blob:; font-src data:; media-src data: blob:; form-action 'none'; base-uri 'none'">
<meta http-equiv="x-dns-prefetch-control" content="off">
<style>
:root {
 color-scheme: light; --background:#fff; --foreground:#111; --card:#fafafa;
 --muted:#f5f5f5; --muted-foreground:#737373; --border:#e5e5e5; --accent:#3165ef;
 --chart-2:#0d9488; --chart-3:#d97706; --chart-4:#9333ea; --chart-5:#e11d48; --chart-6:#65a30d;
 --font-sans:Inter,system-ui,sans-serif; --font-mono:"Liberation Mono",monospace;
 --accent-foreground:#fff; --chart-1:var(--accent); --radius:0.625rem;
 --primary:var(--accent); --primary-foreground:white; --ring:var(--accent);
 --secondary:var(--muted); --secondary-foreground:var(--foreground);
 --info:#3b82f6; --success:#10b981; --destructive:#ef4444; --warning:#f59e0b;
 --popover:var(--card); --card-foreground:var(--foreground); --popover-foreground:var(--foreground);
 --code-background:var(--muted); --code-foreground:var(--foreground);
}
@media(prefers-color-scheme:dark) {
 :root {
  color-scheme:dark; --background:#000; --foreground:#f5f5f5; --card:#101010;
  --muted:#1e1e1e; --muted-foreground:#aaa; --border:#292929; --accent:#4074ff;
  --chart-2:#2dd4bf; --chart-3:#fbbf24; --chart-4:#c084fc; --chart-5:#fb7185; --chart-6:#a3e635;
 }
}
*,*::before,*::after {box-sizing:border-box}
html {padding:8px;font:14px var(--font-sans);background:var(--background);color:var(--foreground)}
body {margin:0} button,input,select,textarea {font:inherit}
</style>
<script>
addEventListener('DOMContentLoaded',()=>{
 const report=()=>parent.postMessage(Math.ceil(document.documentElement.getBoundingClientRect().height),'*');
 new ResizeObserver(report).observe(document.documentElement); report();
});
</script>"#;

fn document(html: &str, file: bool) -> String {
    // Never interpolate author input into a script or a host page attribute
    // without escaping it. The entire supplied document is child-frame data.
    // Workspace documents supply their own doctype, margins, color scheme
    // and styles. Both modes inherit the outer frame's CSP and sandbox.
    let defaults = if file { "" } else { DEFAULTS };
    let src = (defaults.to_owned() + html)
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    format!(r#"{SHELL}{src}"></iframe></html>"#)
}

impl Page {
    pub async fn open(html: &str, view: Viewport) -> Result<Self> {
        ensure!(html.len() <= 512_000, "HTML document too large");
        Self::isolated(html, view, false, Surface::Document).await
    }

    pub async fn open_file(html: &str, view: Viewport) -> Result<Self> {
        ensure!(html.len() <= 2 * 1024 * 1024, "HTML file too large");
        let mut page = Self::isolated(html, view, true, Surface::Document).await?;
        page.await_paint().await?;
        Ok(page)
    }

    async fn await_paint(&mut self) -> Result<()> {
        // The outer about:blank frame can complete before srcdoc paints.
        // A static document may then have no further screencast updates.
        self.call("Runtime.evaluate", json!({
            "expression": "window.frameReady.then(()=>new Promise(done => requestAnimationFrame(() => requestAnimationFrame(() => done(true)))))",
            "awaitPromise": true
        })).await?;
        Ok(())
    }

    pub async fn file_tab(html: &str, view: Viewport) -> Result<FileTab> {
        let mut page = Self::open_file(html, view).await?;
        let info = page.call("Target.getTargetInfo", json!({})).await?;
        let target = info["targetInfo"]["targetId"]
            .as_str()
            .context("Missing file tab")?
            .to_owned();
        page.start_frames().await?;
        Ok(FileTab {
            process: page.child,
            profile: page._profile,
            pipe: page.pipe,
            input: page.input,
            target,
        })
    }

    async fn isolated(html: &str, view: Viewport, file: bool, surface: Surface) -> Result<Self> {
        ensure!(surface != Surface::Browser, "Expected an offline surface");
        let profile = tempfile::tempdir()?;
        let (child, stream) = start(profile.path(), view.dark == Some(true), true, surface)?;
        let (reader, out) = stream.into_split();
        let mut page = Self {
            child,
            _profile: profile,
            pipe: Pipe {
                out,
                id: 0,
                session: None,
            },
            input: FramedRead::new(
                reader,
                AnyDelimiterCodec::new_with_max_length(vec![0], vec![0], 24 * 1024 * 1024),
            ),
            height: view.height,
            console: Vec::new(),
        };
        let targets = page.call("Target.getTargets", json!({})).await?;
        let target = targets["targetInfos"]
            .as_array()
            .and_then(|items| {
                items
                    .iter()
                    .find(|v| v["type"] == "page" && v["url"] == "about:blank")
            })
            .context("No browser tab was created.")?;
        let attach = page
            .call(
                "Target.attachToTarget",
                json!({"targetId":target["targetId"],"flatten":true}),
            )
            .await?;
        page.pipe.session = Some(
            attach["sessionId"]
                .as_str()
                .context("Could not open a browser tab.")?
                .into(),
        );
        page.call("Page.enable", json!({})).await?;
        page.call("Network.enable", json!({})).await?;
        // Fail closed if this browser cannot enforce isolation.
        page.call("Network.setBlockedURLs", json!({"urls":["*"]}))
            .await?;
        page.call(
            "Network.emulateNetworkConditions",
            json!({"offline":true,"latency":0,"downloadThroughput":0,"uploadThroughput":0}),
        )
        .await?;
        page.call("Runtime.enable", json!({})).await?;
        page.resize(view).await?;
        page.set_content(html, file).await?;
        Ok(page)
    }

    async fn set_content(&mut self, html: &str, file: bool) -> Result<()> {
        let tree = self.call("Page.getFrameTree", json!({})).await?;
        self.call(
            "Page.setDocumentContent",
            json!({"frameId":tree["frameTree"]["frame"]["id"],"html":document(html,file)}),
        )
        .await?;
        Ok(())
    }

    fn log(&mut self, p: &Value) -> Option<u32> {
        let args = p["args"].as_array()?;
        if p["type"] == "debug" && args.first()?["value"] == "document-height" {
            let height = args.get(1)?["value"].as_u64()?.clamp(80, 20_000) as u32;
            if height != self.height {
                self.height = height;
                return Some(height);
            }
        } else if self.console.len() < 32 {
            let text = args
                .iter()
                .take(8)
                .filter_map(|item| {
                    item["value"]
                        .as_str()
                        .or_else(|| item["description"].as_str())
                })
                .collect::<Vec<_>>()
                .join(" ");
            self.console
                .push(json!({"level":p["type"],"text":text.chars().take(512).collect::<String>()}));
        }
        None
    }

    async fn packet(&mut self) -> Result<Value> {
        let bytes = self.input.next().await.context("HTML renderer closed.")??;
        Ok(serde_json::from_slice(&bytes)?)
    }

    async fn call(&mut self, method: &str, args: Value) -> Result<Value> {
        let id = self.pipe.send(method, args).await?;
        loop {
            let packet = self.packet().await?;
            if packet["id"] == id {
                if let Some(message) = packet["error"]["message"].as_str() {
                    bail!("HTML renderer could not run {method}: {message}")
                }
                return Ok(packet["result"].clone());
            }
            if packet["method"] == "Runtime.consoleAPICalled" {
                self.log(&packet["params"]);
            }
        }
    }

    pub async fn preview(&mut self, mut view: Viewport) -> Result<(u32, Vec<Value>, String)> {
        tokio::time::sleep(Duration::from_millis(250)).await;
        let _ = self.call("Page.getLayoutMetrics", json!({})).await?;
        view.height = self.height.min(2000);
        self.resize(view).await?;
        let mut capture = self
            .call(
                "Page.captureScreenshot",
                json!({"format":"png","fromSurface":true}),
            )
            .await?;
        let Value::String(image) = capture["data"].take() else {
            bail!("No HTML preview image.")
        };
        ensure!(
            image.len() <= 8 * 1024 * 1024,
            "HTML preview image too large"
        );
        Ok((self.height, std::mem::take(&mut self.console), image))
    }

    pub async fn start_frames(&mut self) -> Result<u32> {
        self.call(
            "Page.startScreencast",
            json!({"format":"png","maxWidth":2400,"maxHeight":2400}),
        )
        .await?;
        Ok(self.height)
    }

    pub async fn resize(&mut self, mut view: Viewport) -> Result<()> {
        view.width = view.width.clamp(32, 2400);
        view.height = view.height.clamp(32, 2400);
        self.pipe.viewport(view).await
    }

    pub async fn mouse(&mut self, args: Value) -> Result<()> {
        self.pipe.send("Input.dispatchMouseEvent", args).await?;
        Ok(())
    }

    pub async fn key(&mut self, args: Value) -> Result<()> {
        self.pipe.send("Input.dispatchKeyEvent", args).await?;
        Ok(())
    }

    pub async fn insert(&mut self, text: &str) -> Result<()> {
        self.pipe
            .send("Input.insertText", json!({"text":text}))
            .await?;
        Ok(())
    }

    // Keep frame() read-only. It may be cancelled while selecting a pending
    // input event, which must never split a command on the browser pipe.
    pub async fn acknowledge(&mut self, id: u64) -> Result<()> {
        self.pipe
            .send("Page.screencastFrameAck", json!({"sessionId":id}))
            .await?;
        Ok(())
    }

    pub async fn frame(&mut self) -> Result<Frame> {
        loop {
            let mut packet = self.packet().await?;
            match packet["method"].as_str() {
                Some("Runtime.consoleAPICalled") => {
                    if let Some(height) = self.log(&packet["params"]) {
                        return Ok(Frame::Height(height));
                    }
                }
                Some("Page.screencastFrame") => {
                    let id = packet["params"]["sessionId"]
                        .as_u64()
                        .context("Missing frame ID")?;
                    if let Value::String(data) = packet["params"]["data"].take() {
                        return Ok(Frame::Png(data, id));
                    }
                }
                _ => {}
            }
        }
    }

    pub async fn close(&mut self) {
        self.pipe.session = None;
        let _ = self.pipe.send("Browser.close", json!({})).await;
        let _ = tokio::time::timeout(Duration::from_secs(2), self.child.wait()).await;
    }
}
