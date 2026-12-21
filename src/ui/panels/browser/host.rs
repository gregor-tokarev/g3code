use anyhow::{Context, Result};
use async_channel::Sender;
use base64::{Engine, engine::general_purpose::STANDARD};
use futures_util::{StreamExt, stream::FuturesUnordered};
pub(super) use g3_server::browser::Viewport;
use g3_server::browser::{Pipe, Surface, start};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::{path::PathBuf, time::Duration};
use tokio::sync::mpsc;
use tokio_util::codec::{AnyDelimiterCodec, FramedRead};

pub(super) enum Action {
    View(Viewport),
    RefreshFrame,
    Request(&'static str, Value),
    Mute(bool),
    Find(String, i8),
    Attach(Attach),
}

async fn mute_media(pipe: &mut Pipe, muted: bool) -> Result<()> {
    // CDP doesn't expose Electron's WebContents.setAudioMuted. Preserve
    // the original mute state of each media element when muting the tab.
    let expression = if muted {
        r#"(() => {
            if (window.__g3MutedMedia) return;
            const changed = new WeakSet();
            const mute = (el) => {
                if (el instanceof HTMLMediaElement && !el.muted) {
                    changed.add(el);
                    el.muted = true;
                }
            };
            const play = e => mute(e.target);
            document.querySelectorAll('audio,video').forEach(mute);
            document.addEventListener('play', play, true);
            window.__g3MutedMedia = () => {
                document.removeEventListener('play', play, true);
                document.querySelectorAll('audio,video').forEach(el => {
                    if (changed.has(el)) el.muted = false;
                });
                delete window.__g3MutedMedia;
            };
        })()"#
    } else {
        "window.__g3MutedMedia?.()"
    };
    pipe.send("Runtime.evaluate", json!({"expression":expression}))
        .await?;
    Ok(())
}

pub(super) enum Update {
    Frame(image::RgbaImage),
    History(String, Option<i64>, Option<i64>),
    Loading(bool),
    Found(u32, u32),
    Failure(String),
}

// A profile can only be opened by one Chromium process at a time.
// Give every additional tab its own target and its own input and frame queues
// inside that process. A tab can outlive whichever tab opened it.
pub(super) struct Attach {
    pub viewport: Viewport,
    pub device_scale: f64,
    pub input: mpsc::Receiver<Action>,
    pub updates: Sender<Update>,
    pub inspector: bool,
}

struct Page {
    viewport: Viewport,
    device_scale: f64,
    updates: Sender<Update>,
    input: Option<mpsc::Receiver<Action>>,
    deadline: tokio::time::Instant,
    target: Option<String>,
    session: Option<String>,
    history: Option<u64>,
    muted: bool,
    find: Option<u64>,
    inspector: bool,
    resize: Option<u64>,
    tools_window: Option<u64>,
    still: Option<u64>,
}

impl From<Attach> for Page {
    fn from(request: Attach) -> Self {
        Self {
            viewport: request.viewport,
            device_scale: request.device_scale,
            updates: request.updates,
            input: Some(request.input),
            deadline: tokio::time::Instant::now() + Duration::from_secs(12),
            target: None,
            session: None,
            history: None,
            muted: false,
            find: None,
            inspector: request.inspector,
            resize: None,
            tools_window: None,
            still: None,
        }
    }
}

async fn next_command(
    id: u64,
    mut input: mpsc::Receiver<Action>,
) -> (u64, Option<Action>, mpsc::Receiver<Action>) {
    (id, input.recv().await, input)
}

impl Page {
    async fn frame(&self, data: &str) -> Result<()> {
        let bytes = STANDARD.decode(data)?;
        let mut pixels = image::load_from_memory(&bytes)?.into_rgba8();
        for rgba in pixels.pixels_mut() {
            rgba.0.swap(0, 2);
        }
        let _ = self.updates.send(Update::Frame(pixels)).await;
        Ok(())
    }

    async fn resize(&mut self, pipe: &mut Pipe, view: Viewport) -> Result<()> {
        self.viewport = view;
        self.still = None;
        if let Some(id) = self.tools_window {
            pipe.session = None;
            pipe.send(
                "Browser.setContentsSize",
                json!({"windowId":id,"width":view.width,"height":view.height}),
            )
            .await?;
            pipe.session = self.session.clone();
        }
        pipe.viewport(view).await
    }

    async fn handle(&mut self, pipe: &mut Pipe, packet: &Value) -> Result<()> {
        let id = packet["id"].as_u64();
        let result = &packet["result"];
        let p = &packet["params"];
        if id.is_some() && id == self.still {
            self.still = None;
            if let Some(data) = result["data"].as_str() {
                self.frame(data).await?;
            }
        } else if id.is_some() && id == self.find {
            let value = &result["result"]["value"];
            let active = value[0].as_u64().unwrap_or_default() as u32;
            let count = value[1].as_u64().unwrap_or_default() as u32;
            let _ = self.updates.send(Update::Found(active, count)).await;
        } else if id.is_some() && id == self.history {
            if let Some(index) = result["currentIndex"].as_u64() {
                let i = index as usize;
                let entries = &result["entries"];
                let url = entries[i]["url"].as_str().unwrap_or_default();
                if url.starts_with("http://") || url.starts_with("https://") {
                    let previous = i
                        .checked_sub(1)
                        .filter(|j| entries[*j]["url"] != "about:blank")
                        .and_then(|j| entries[j]["id"].as_i64());
                    let next = entries[i + 1]["id"].as_i64();
                    let _ = self
                        .updates
                        .send(Update::History(url.into(), previous, next))
                        .await;
                }
            }
        } else if let Some(reason) = result["errorText"].as_str() {
            if reason != "net::ERR_ABORTED" {
                let _ = self
                    .updates
                    .send(Update::Failure(format!(
                        "Could not load this page ({reason})"
                    )))
                    .await;
            }
        } else {
            match packet["method"].as_str() {
                Some("Page.screencastFrame") => {
                    if self.inspector {
                        self.inspector = false;
                        pipe.session = None;
                        self.resize = Some(
                            pipe.send(
                                "Browser.getWindowForTarget",
                                json!({"targetId":self.target}),
                            )
                            .await?,
                        );
                        pipe.session = self.session.clone();
                    }
                    if let Some(data) = p["data"].as_str() {
                        self.frame(data).await?;
                    }
                    pipe.send(
                        "Page.screencastFrameAck",
                        json!({"sessionId":p["sessionId"]}),
                    )
                    .await?;
                }
                Some("Page.frameStartedLoading") => {
                    let _ = self.updates.send(Update::Loading(true)).await;
                }
                Some(
                    "Page.frameStoppedLoading"
                    | "Page.navigatedWithinDocument"
                    | "Page.frameNavigated",
                ) => {
                    if packet["method"] == "Page.frameStoppedLoading" {
                        if self.muted {
                            mute_media(pipe, true).await?;
                        }
                        let _ = self.updates.send(Update::Loading(false)).await;
                    }
                    self.history = Some(pipe.send("Page.getNavigationHistory", json!({})).await?);
                }
                _ => {}
            }
        }
        Ok(())
    }
}

// Only initialize Chrome's defaults when creating a new private profile.
// A docked inspector otherwise shares the inspected page's framebuffer,
// leaving part of the GPUI Developer Tools window blank.
fn initialize_profile(profile: &std::path::Path) -> Result<()> {
    use std::io::Write;
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};

    if !profile.is_absolute()
        || profile.is_symlink()
        || profile.parent().is_some_and(|p| p.is_symlink())
    {
        anyhow::bail!("Choose a private browser profile.");
    }
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(profile)?;
    let default = profile.join("Default");
    match std::fs::DirBuilder::new().mode(0o700).create(&default) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => return Ok(()),
        Err(e) => return Err(e.into()),
    }
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(default.join("Preferences"))?;
    let settings = json!({"devtools":{"preferences":{"currentDockState":r#""undocked""#}}});
    file.write_all(settings.to_string().as_bytes())?;
    Ok(())
}

pub(super) async fn run(
    profile: PathBuf,
    incognito: bool,
    request: Attach,
    file: Option<std::sync::Arc<g3_server::protocol::HtmlRender>>,
) -> Result<()> {
    let mut pages: HashMap<u64, Page> = HashMap::new();
    let mut attaching = HashMap::<u64, u64>::new();
    let mut sessions = HashMap::<String, u64>::new();
    let mut commands = FuturesUnordered::new();
    let initial = request.viewport;
    let mut first_page = Page::from(request);
    let (mut child, _profile, mut pipe, mut incoming, first) = if let Some(document) = file {
        // Keep this target on the same offline pipe used by inline previews,
        // including when the user opens DevTools or resizes the panel.
        let tab = tokio::time::timeout(
            Duration::from_secs(12),
            g3_server::html::Page::file_tab(&document.html, initial),
        )
        .await??;
        let session = tab.pipe.session.clone().context("Missing file session")?;
        sessions.insert(session.clone(), u64::MAX);
        first_page.target = Some(tab.target);
        first_page.session = Some(session);
        commands.push(next_command(u64::MAX, first_page.input.take().unwrap()));
        let _ = first_page.updates.send(Update::Loading(false)).await;
        (
            tab.process,
            Some(tab.profile),
            tab.pipe,
            tab.input,
            u64::MAX,
        )
    } else {
        let temporary = incognito.then(tempfile::tempdir).transpose()?;
        let profile = temporary.as_ref().map_or(profile.as_path(), |d| d.path());
        initialize_profile(profile)?;
        let (child, reader, out) = start(
            profile,
            initial.dark == Some(true),
            incognito,
            Surface::Browser,
        )?;
        let incoming = FramedRead::new(
            reader,
            AnyDelimiterCodec::new_with_max_length(vec![0], vec![0], 24 * 1024 * 1024),
        );
        let mut pipe = Pipe {
            out,
            id: 0,
            session: None,
        };
        let first = pipe.send("Target.getTargets", json!({})).await?;
        (child, temporary, pipe, incoming, first)
    };
    pages.insert(first, first_page);
    while !pages.is_empty() {
        let pending = pages
            .iter()
            .filter(|(_, p)| p.input.is_some())
            .map(|(k, p)| (*k, p.deadline))
            .min_by_key(|(_, t)| *t);
        let (waiting, deadline) = pending.unwrap_or((0, tokio::time::Instant::now()));
        tokio::select! {
            _=tokio::time::sleep_until(deadline),if pending.is_some()=>{
                if let Some(page)=pages.remove(&waiting) {
                    let _=page.updates.send(Update::Failure("Browser startup timed out.".into())).await;
                }
            }
            Some((id,action,input))=commands.next(),if !commands.is_empty()=>{
                let Some(page)=pages.get_mut(&id) else {continue};
                pipe.session=page.session.clone();
                match action {
                    None=>{
                        let page=pages.remove(&id).unwrap();
                        if let Some(session)=page.session {sessions.remove(&session);}
                        pipe.session=None;
                        pipe.send("Target.closeTarget",json!({"targetId":page.target})).await?;
                        continue;
                    },
                    Some(Action::Attach(request)) => {
                        pipe.session=None;
                        let token=if request.inspector {
                            pipe.send("Target.openDevTools",json!({"targetId":page.target})).await?
                        } else {
                            pipe.send("Target.createTarget",json!({"url":"about:blank"})).await?
                        };
                        pages.insert(token,request.into());
                    },
                    Some(Action::Request(method,args))=>{pipe.send(method,args).await?;},
                    Some(Action::View(view))=>page.resize(&mut pipe,view).await?,
                    Some(Action::RefreshFrame)=>{
                        page.still=Some(pipe.send("Page.captureScreenshot",json!({"format":"png","fromSurface":true})).await?);
                    }
                    Some(Action::Mute(value))=> {
                        page.muted=value;
                        mute_media(&mut pipe,value).await?;
                    },
                    Some(Action::Find(text,step))=> {
                        let expression=super::find::search_expression(&text,step);
                        page.find=Some(pipe.send("Runtime.evaluate",json!({"expression":expression,"returnByValue":true})).await?);
                    }
                }
                commands.push(next_command(id,input));
            }
            bytes=incoming.next()=>{
                let packet:Value=serde_json::from_slice(&bytes.context("Browser closed. Check the profile is not already in use.")??)?;
                let id=packet["id"].as_u64().unwrap_or_default();
                let result=&packet["result"];
                if id!=0 && packet["sessionId"].is_null() && let Some(page)=pages.values_mut().find(|p|p.resize==Some(id)) {
                    page.resize=None;
                    page.tools_window=result["windowId"].as_u64();
                    pipe.session=page.session.clone();
                    page.resize(&mut pipe,page.viewport).await?;
                } else if let Some(page)=pages.get_mut(&id) {
                    let target=if id==first {
                        result["targetInfos"].as_array().and_then(|items|items.iter().find(|v|v["type"]=="page"&&v["url"]=="about:blank")).and_then(|p|p["targetId"].as_str())
                    } else {
                        result["targetId"].as_str()
                    };
                    let Some(target)=target else {
                        let reason=packet["error"]["message"].as_str().unwrap_or("Chromium did not create a target.");
                        let _=page.updates.send(Update::Failure(reason.into())).await;
                        pages.remove(&id);
                        continue;
                    };
                    page.target=Some(target.to_owned());
                    pipe.session=None;
                    attaching.insert(pipe.send("Target.attachToTarget",json!({"targetId":target,"flatten":true})).await?,id);
                } else if let Some(tab)=attaching.remove(&id) {
                    let Some(page)=pages.get_mut(&tab) else {continue};
                    let Some(session)=result["sessionId"].as_str() else {
                        let _=page.updates.send(Update::Failure("Could not attach to a browser tab.".into())).await;
                        pages.remove(&tab);
                        continue;
                    };
                    page.session=Some(session.to_owned());
                    pipe.session=page.session.clone();
                    sessions.insert(session.into(),tab);
                    pipe.send("Page.enable",json!({})).await?;
                    // Set the display scale before Chrome captures its first frame.
                    pipe.viewport_scaled(page.viewport, page.device_scale).await?;
                    let stream = if page.inspector {
                        json!({"format":"png","maxWidth":3840,"maxHeight":3840})
                    } else {
                        json!({"format":"jpeg","quality":90,"maxWidth":2560,"maxHeight":1920})
                    };
                    pipe.send("Page.startScreencast",stream).await?;
                    commands.push(next_command(tab,page.input.take().context("Browser tab already connected")?));
                } else if packet["method"]=="Target.detachedFromTarget" {
                    if let Some(id)=packet["params"]["sessionId"].as_str().and_then(|s|sessions.remove(s)) {
                        pages.remove(&id);
                    }
                } else if let Some(&id)=packet["sessionId"].as_str().and_then(|s|sessions.get(s))
                    && let Some(page)=pages.get_mut(&id)
                {
                    pipe.session=page.session.clone();
                    page.handle(&mut pipe,&packet).await?;
                }
            }
        }
    }
    pipe.session = None;
    let _ = pipe.send("Browser.close", json!({})).await;
    let _ = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
    Ok(())
}
