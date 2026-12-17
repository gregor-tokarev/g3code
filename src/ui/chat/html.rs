use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use g3_server::{
    browser::Viewport,
    html::{Frame, Page},
};
use gpui_kit as gpui;
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};
use tokio::sync::mpsc;

pub(in crate::ui) struct Expanded {
    id: Id,
    document: Arc<HtmlRender>,
    zoom: f32,
}

enum Input {
    Resize(Viewport),
    Mouse(Value),
    Key(Value),
    Paste(String),
}

enum Update {
    Image(image::RgbaImage),
    Height(u32),
    Failed(String),
}

async fn stream(
    page: &mut Page,
    mut input: mpsc::Receiver<Input>,
    output: &async_channel::Sender<Update>,
) -> anyhow::Result<()> {
    let initial = page.start_frames().await?;
    output.send(Update::Height(initial)).await?;
    loop {
        tokio::select! {
            _=output.closed()=>return Ok(()),
            action=input.recv()=>match action {
                None=>return Ok(()),
                Some(Input::Resize(view))=>page.resize(view).await?,
                Some(Input::Mouse(args))=>page.mouse(args).await?,
                Some(Input::Key(args))=>page.key(args).await?,
                Some(Input::Paste(text))=>page.insert(&text).await?,
            },
            frame=page.frame()=>match frame?{
                Frame::Height(height)=>output.send(Update::Height(height)).await?,
                Frame::Png(data,id)=>{
                    let bytes=STANDARD.decode(data)?;
                    let mut pixels=image::load_from_memory_with_format(&bytes,image::ImageFormat::Png)?.into_rgba8();
                    for rgba in pixels.pixels_mut(){rgba.0.swap(0,2);}
                    output.send(Update::Image(pixels)).await?;
                    page.acknowledge(id).await?;
                }
            }
        }
    }
}

async fn run(
    document: Arc<HtmlRender>,
    file: bool,
    view: Viewport,
    input: mpsc::Receiver<Input>,
    output: &async_channel::Sender<Update>,
) -> anyhow::Result<()> {
    let mut page = tokio::time::timeout(Duration::from_secs(12), async {
        if file {
            Page::open_file(&document.html, view).await
        } else {
            Page::open(&document.html, view).await
        }
    })
    .await??;
    let result = stream(&mut page, input, output).await;
    page.close().await;
    result
}

struct Live {
    bounds: Bounds<Pixels>,
    focus: FocusHandle,
    image: Option<Arc<RenderImage>>,
    error: Option<String>,
    view: Option<Viewport>,
    height: u32,
    channel: Option<mpsc::Sender<Input>>,
    generation: u64,
    pressed: bool,
}

impl Live {
    fn send(&self, event: Input) {
        if let Some(channel) = &self.channel {
            let _ = channel.try_send(event);
        }
    }

    fn mouse(&mut self, kind: &str, p: Point<Pixels>, count: usize, delta: Option<Point<Pixels>>) {
        let Some(view) = self.view else { return };
        let x = f32::from(p.x - self.bounds.origin.x) / f32::from(self.bounds.size.width)
            * view.width as f32;
        let y = f32::from(p.y - self.bounds.origin.y) / f32::from(self.bounds.size.height)
            * view.height as f32;
        if kind == "mousePressed" {
            self.pressed = true;
        }
        if kind == "mouseReleased" {
            self.pressed = false;
        }
        let mut args = json!({"type":kind,"x":x,"y":y,"buttons":u8::from(self.pressed)});
        if count != 0 {
            args["button"] = json!("left");
            args["clickCount"] = json!(count);
        }
        if let Some(delta) = delta {
            args["deltaX"] = json!(-f32::from(delta.x));
            args["deltaY"] = json!(-f32::from(delta.y));
        }
        self.send(Input::Mouse(args));
    }

    fn key(&self, k: &Keystroke) {
        let (name, code, text) = match k.key.as_str() {
            "tab" => ("Tab", 9, None),
            "backspace" => ("Backspace", 8, None),
            "delete" => ("Delete", 46, None),
            "home" => ("Home", 36, None),
            "end" => ("End", 35, None),
            "pageup" => ("PageUp", 33, None),
            "pagedown" => ("PageDown", 34, None),
            "left" => ("ArrowLeft", 37, None),
            "right" => ("ArrowRight", 39, None),
            "up" => ("ArrowUp", 38, None),
            "down" => ("ArrowDown", 40, None),
            "enter" => ("Enter", 13, Some("\r")),
            "space" => (" ", 32, Some(" ")),
            key => (
                key,
                0,
                k.key_char.as_deref().or((key.len() == 1).then_some(key)),
            ),
        };
        let mut args = json!({"key":name,"windowsVirtualKeyCode":code,"modifiers":if k.modifiers.shift{8}else{0}});
        if let Some(text) = text {
            args["text"] = json!(text);
        }
        args["type"] = json!(if text.is_some() {
            "keyDown"
        } else {
            "rawKeyDown"
        });
        self.send(Input::Key(args.clone()));
        args.as_object_mut().unwrap().remove("text");
        args["type"] = json!("keyUp");
        self.send(Input::Key(args));
    }

    fn sync(
        &mut self,
        bounds: Bounds<Pixels>,
        doc: &DocumentView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.bounds = bounds;
        let active = window.content_mask().bounds.intersects(&bounds) && bounds.size.width > px(0.);
        if !active {
            // Stop offscreen pages, including scripts, timers and animations.
            if self.channel.take().is_some() {
                self.generation += 1;
                self.view = None;
                self.pressed = false;
            }
            return;
        }
        let width = if doc.file {
            f32::from(bounds.size.width)
        } else {
            unscale_px(bounds.size.width)
        };
        let view = Viewport {
            width: ((width / doc.zoom).round() as u32).clamp(32, 2400),
            height: if doc.file {
                (f32::from(bounds.size.height).round() as u32).clamp(32, 2400)
            } else {
                self.height.clamp(80, 2400)
            },
            dark: Some(doc.dark),
        };
        if self.view == Some(view) || self.error.is_some() {
            return;
        }
        if let Some(channel) = &self.channel {
            if channel.try_send(Input::Resize(view)).is_ok() {
                self.view = Some(view);
            }
            return;
        }
        self.view = Some(view);
        let generation = self.generation;
        let (events, rx) = mpsc::channel(128);
        let (tx, updates) = async_channel::bounded(2);
        self.channel = Some(events);
        let document = doc.document.clone();
        let file = doc.file;
        tokio::spawn(async move {
            if let Err(e) = run(document, file, view, rx, &tx).await {
                let _ = tx.send(Update::Failed(e.to_string())).await;
            }
        });
        cx.spawn_in(window, async move |weak, cx| {
            while let Ok(msg) = updates.recv().await {
                if !weak
                    .update_in(cx, |this, window, cx| {
                        if this.generation != generation {
                            return false;
                        }
                        match msg {
                            Update::Height(_) if file => return true,
                            Update::Height(height) => this.height = height,
                            Update::Image(pixels) => {
                                if let Some(prev) =
                                    this.image.replace(Arc::new(RenderImage::new([
                                        image::Frame::new(pixels),
                                    ])))
                                {
                                    cx.drop_image(prev, Some(window));
                                }
                            }
                            Update::Failed(msg) => this.error = Some(msg),
                        }
                        cx.notify();
                        true
                    })
                    .unwrap_or(false)
                {
                    break;
                }
            }
        })
        .detach();
    }
}

pub(in crate::ui) fn file_view(id: Id, document: Arc<HtmlRender>, dark: bool) -> impl IntoElement {
    DocumentView {
        id,
        document,
        zoom: 1.,
        dark,
        file: true,
    }
}

#[derive(gpui::IntoElement)]
struct DocumentView {
    file: bool,
    id: Id,
    document: Arc<HtmlRender>,
    zoom: f32,
    dark: bool,
}

impl RenderOnce for DocumentView {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(format!("html-page-{}", self.id), cx, |_, cx| Live {
            focus: cx.focus_handle(),
            image: None,
            bounds: Default::default(),
            view: None,
            height: self.document.height.clamp(80, 2000),
            channel: None,
            generation: 0,
            pressed: false,
            error: None,
        });
        let page = state.read(cx);
        let focus = page.focus.clone();
        let down = state.clone();
        let up = state.clone();
        let movement = state.clone();
        let key = state.clone();
        let wheel = state.clone();
        let height = page.height;
        let file = self.file;
        let title = self.document.title.clone();
        row()
            .id(format!("html-surface-{}", self.id))
            .aria_label(title.clone())
            .w_full()
            .map(|s| {
                if file {
                    s.flex_1().min_w_0().min_h_0().h_full()
                } else {
                    s.h(px(height.min(2400) as f32 * self.zoom)).flex_none()
                }
            })
            .track_focus(&focus)
            .relative()
            .overflow_hidden()
            .justify_center()
            .when_some(page.image.clone(), |s, pixels| {
                s.child(img(pixels).size_full().object_fit(ObjectFit::Fill))
            })
            .when_some(page.error.clone(), |s, reason| {
                s.child(
                    muted_label(format!("Unable to load {title}"))
                        .id("load-failure")
                        .tooltip(move |w, cx| Tooltip::new(reason.clone()).build(w, cx)),
                )
            })
            .child(
                canvas(
                    move |bounds, window, cx| {
                        state.update(cx, |page, cx| page.sync(bounds, &self, window, cx));
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .on_mouse_down(MouseButton::Left, move |e, w, cx| {
                focus.focus(w, cx);
                down.update(cx, |page, _| {
                    page.mouse("mousePressed", e.position, e.click_count, None)
                });
                cx.stop_propagation();
            })
            .on_mouse_up(MouseButton::Left, move |e, _, cx| {
                up.update(cx, |page, _| {
                    page.mouse("mouseReleased", e.position, e.click_count, None)
                })
            })
            .on_mouse_move(move |e, _, cx| {
                movement.update(cx, |page, _| page.mouse("mouseMoved", e.position, 0, None))
            })
            .when(file || height > 2400, |s| {
                s.on_scroll(move |e, _, cx| {
                    wheel.update(cx, |page, _| {
                        page.mouse(
                            "mouseWheel",
                            e.position,
                            0,
                            Some(e.delta.pixel_delta(px(if file { 40. } else { 30. }))),
                        )
                    });
                    cx.stop_propagation();
                })
            })
            .on_key_down(move |e, w, cx| {
                let k = &e.keystroke;
                if file && (k.modifiers.control || k.modifiers.platform) && k.key == "v" {
                    if let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) {
                        key.read(cx).send(Input::Paste(text));
                    }
                    cx.stop_propagation();
                    w.prevent_default();
                } else if k.key != "escape"
                    && !k.modifiers.platform
                    && !k.modifiers.control
                    && !k.modifiers.alt
                {
                    key.read(cx).key(k);
                    cx.stop_propagation();
                    w.prevent_default();
                }
            })
    }
}

impl Workspace {
    pub(super) fn html_row(
        &self,
        id: Id,
        page: &Arc<HtmlRender>,
        width: f32,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let doc = page.clone();
        col()
            .id(format!("html-row-{id}"))
            .group("html-row")
            .relative()
            .w_full()
            .min_w_0()
            .flex_none()
            .when(width < f32::MAX, |s| s.max_w(px(width)))
            .my(px(8.))
            .child(DocumentView {
                file: false,
                id,
                document: page.clone(),
                zoom: 1.,
                dark: !self.state.options.light,
            })
            .child(
                row()
                    .id("expand-html")
                    .aria_label("Open full screen")
                    .absolute()
                    .right(px(8.))
                    .top(px(8.))
                    .size(px(24.))
                    .cursor_pointer()
                    .rounded(px(6.))
                    .bg(self.dropdown_glass(self.surface()))
                    .border_1()
                    .border_color(self.edge())
                    .invisible()
                    .group_hover("html-row", |s| s.visible())
                    .justify_center()
                    .child(icon("maximize-2").size(px(14.)).text_color(self.fg()))
                    .tooltip(|w, cx| Tooltip::new("Open full screen").build(w, cx))
                    .on_click(cx.listener(move |this, _, w, cx| {
                        this.html_expanded = Some(Expanded {
                            id,
                            document: doc.clone(),
                            zoom: 1.,
                        });
                        this.focus.focus(w, cx);
                        cx.notify();
                    })),
            )
    }

    pub(in crate::ui) fn close_html(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.html_expanded = None;
        self.focus_composer(window, cx);
        cx.notify();
    }

    pub(in crate::ui) fn html_overlay(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let page = self.html_expanded.as_ref()?;
        let size = window.viewport_size();
        let zoom = page.zoom;
        let button = |name: &'static str, label: &'static str| {
            row()
                .id(name)
                .aria_label(label)
                .cursor_pointer()
                .rounded(px(6.))
                .size(px(28.))
                .justify_center()
                .hover(|s| s.bg(rgba(0xffffff1a)))
                .tooltip(move |w, cx| Tooltip::new(label).build(w, cx))
                .on_click(cx.listener(move |this, _, w, cx| {
                    cx.stop_propagation();
                    if name == "x" {
                        this.close_html(w, cx);
                        return;
                    }
                    if let Some(doc) = &mut this.html_expanded {
                        doc.zoom = match name {
                            "minus" => (zoom - 0.25).max(0.5),
                            "plus" => (zoom + 0.25).min(2.),
                            _ => 1.,
                        };
                    }
                    cx.notify();
                }))
        };
        let overlay = col()
            .id("html-overlay")
            .absolute()
            .inset_0()
            .occlude()
            .items_center()
            .justify_center()
            .bg(rgba(0x000000bf))
            .text_color(rgb(0xeeeeee))
            .on_click(cx.listener(|this, _, w, cx| this.close_html(w, cx)))
            .child(
                col()
                    .id("html-card")
                    .relative()
                    .w(px((unscale_px(size.width) * 0.92).min(1176.)))
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(
                        button("x", "Close")
                            .absolute()
                            .top(px(-40.))
                            .right_0()
                            .child(icon("x").size(px(16.))),
                    )
                    .child(
                        col()
                            .id("html-dialog")
                            .max_h(px(unscale_px(size.height) - 160.))
                            .overflow_y_scroll()
                            .rounded(px(8.))
                            .p(px(16.))
                            .bg(self.bg())
                            .border_1()
                            .border_color(self.edge())
                            .shadow_lg()
                            .child(DocumentView {
                                file: false,
                                id: page.id,
                                document: page.document.clone(),
                                zoom,
                                dark: !self.state.options.light,
                            }),
                    )
                    .child(
                        row()
                            .absolute()
                            .top(relative(1.))
                            .w_full()
                            .mt(px(8.))
                            .justify_center()
                            .gap(px(4.))
                            .text_size(px(12.))
                            .child(
                                div()
                                    .truncate()
                                    .mr(px(8.))
                                    .child(page.document.title.clone()),
                            )
                            .child(button("minus", "Zoom out").child(icon("minus").size(px(14.))))
                            .child(
                                button("zoom", "Reset zoom")
                                    .w(px(52.))
                                    .child(format!("{:.0}%", zoom * 100.)),
                            )
                            .child(button("plus", "Zoom in").child(icon("plus").size(px(14.)))),
                    ),
            );
        Some(overlay)
    }
}
