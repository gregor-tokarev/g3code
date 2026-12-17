use super::*;
use g3_server::html::DiagramRenderer;
use kit::component::scroll::Scrollbar;

pub(super) type Renderer = Arc<tokio::sync::Mutex<DiagramRenderer>>;
use std::{
    sync::{Arc, LazyLock},
    time::Duration,
};

pub(in crate::ui::panels) fn supported(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("mmd") || e.eq_ignore_ascii_case("mermaid"))
}

struct Drawing {
    _dir: tempfile::TempDir,
    path: PathBuf,
    width: f32,
    height: f32,
}

enum Status {
    Blocked,
    Loading,
    Ready(Arc<Drawing>),
    Error(String),
}

pub(super) struct Diagram {
    source: SharedString,
    width: u32,
    palette: String,
    id: Id,
    scroll: ScrollHandle,
    state: Status,
}

fn color(v: Rgba) -> String {
    let scale = |x: f32| (x * 255.).round() as u8;
    format!("#{:02x}{:02x}{:02x}", scale(v.r), scale(v.g), scale(v.b))
}

async fn render(
    renderer: Renderer,
    source: SharedString,
    dark: bool,
    palette: String,
    width: u32,
) -> anyhow::Result<Drawing> {
    let mut renderer = renderer.lock().await;
    let png = tokio::time::timeout(
        Duration::from_secs(14),
        renderer.render(&source, dark, &palette, width),
    )
    .await??;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("Mermaid diagram.png");
    std::fs::write(&path, png)?;
    let (w, h) = image::image_dimensions(&path)?;
    Ok(Drawing {
        _dir: dir,
        path,
        width: w as f32,
        height: h as f32,
    })
}

impl Workspace {
    pub(super) fn prefer_diagram(&mut self, enabled: bool) {
        self.panel_state.render_diagram = enabled;
        if let Some(dir) = self.client.recovery_dir.parent()
            && let Err(error) = std::fs::write(dir.join("render-mermaid"), enabled.to_string())
        {
            self.toast = Some(format!(
                "Could not save the diagram preview setting. {error}"
            ));
        }
    }

    fn diagram_palette(&self) -> String {
        let surface = if self.state.options.light {
            "#fafafa"
        } else {
            "#ffffff08"
        };
        let alternate = if self.state.options.light {
            "#f4f4f5"
        } else {
            "#ffffff0a"
        };
        let fg = color(self.fg());
        let dim = color(self.dim());
        let bg = color(self.bg());
        let accent = color(self.scheme_color("accent", rgb(0x4074ff)));
        format!(
            "--pele-bg:{bg};--pele-fg:{fg};--pele-muted:{dim};--pele-line:{dim};--pele-surface:{surface};--pele-surface-alt:{alternate};--pele-border:{fg}47;--pele-accent:{accent};--pele-critical:#ef4444;"
        )
    }

    pub(super) fn diagram_view(
        &mut self,
        source: SharedString,
        width: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        // Keep the same early rejection as the desktop viewer. A source
        // containing configuration or resource references is never parsed.
        static UNSAFE: LazyLock<regex::Regex> = LazyLock::new(|| {
            regex::Regex::new(r"(?im)%%\s*\{|^\s*---|</?[A-Za-z]|<[!?]|@\s*\{|\b(?:img|image)\s*:|url\s*\(|@import|(?:https?|data|blob|file):").unwrap()
        });
        let palette = self.diagram_palette();
        let dark = !self.state.options.light;
        let available = (width - 60.).round().clamp(32., 2400.) as u32;
        let files = &mut self.panel_state.files;
        let changed = files
            .diagram
            .as_ref()
            .is_none_or(|d| d.source != source || d.palette != palette);
        if changed || files.diagram.as_ref().is_some_and(|d| d.width != available) {
            let id = Id::new_v4();
            let mut diagram = if changed {
                Diagram {
                    source: source.clone(),
                    palette: palette.clone(),
                    width: available,
                    id,
                    scroll: ScrollHandle::new(),
                    state: Status::Loading,
                }
            } else {
                files.diagram.take().unwrap()
            };
            diagram.id = id;
            diagram.width = available;
            if UNSAFE.is_match(&source) {
                files.diagram_job = None;
                files.diagram_renderer = Default::default();
                diagram.state = Status::Blocked;
            } else {
                let source = source.clone();
                let renderer = files.diagram_renderer.clone();
                files.diagram_job = Some(cx.spawn(async move |weak, cx| {
                    // During a drag, display the previous image until its new
                    // layout is ready. Coalesce intermediate widths.
                    if !changed {
                        cx.background_executor()
                            .timer(Duration::from_millis(110))
                            .await;
                    }
                    let mut jobs = tokio::task::JoinSet::new();
                    jobs.spawn(render(renderer.clone(), source, dark, palette, available));
                    let Some(result) = jobs.join_next().await else {
                        return;
                    };
                    let result = result.map_err(anyhow::Error::from).and_then(|res| res);
                    let _ = weak.update(cx, |this, cx| {
                        let Some(display) = this
                            .panel_state
                            .files
                            .diagram
                            .as_mut()
                            .filter(|d| d.id == id)
                        else {
                            return;
                        };
                        display.state = match result {
                            Ok(drawing) => Status::Ready(Arc::new(drawing)),
                            Err(e) => Status::Error(e.to_string()),
                        };
                        cx.notify();
                    });
                    cx.background_executor().timer(Duration::from_secs(6)).await;
                    renderer.lock().await.close().await;
                }));
            }
            files.diagram = Some(diagram);
        }
        let diagram = self.panel_state.files.diagram.as_ref().unwrap();
        let view = col()
            .id("mermaid-preview")
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_y_scroll()
            .text_size(px(12.))
            .line_height(px(16.))
            .text_color(self.dim())
            .p(px(24.));
        let view = view.track_scroll(&diagram.scroll);
        let blocked = "This diagram contains resource URLs, markup, node metadata, or custom configuration. Show Mermaid source to inspect it safely.";
        let contents = match &diagram.state {
            Status::Blocked => view.child(blocked),
            Status::Loading => view.items_center().justify_center().child("Loading…"),
            Status::Error(message) => view
                .px(px(30.))
                .child(
                    div()
                        .text_color(rgb(0xff3333))
                        .child(format!("Unable to render diagram: {message}")),
                )
                .child(
                    div()
                        .mt(px(8.))
                        .text_color(self.fg())
                        .font_family("Liberation Mono")
                        .child(source),
                ),
            Status::Ready(image) => {
                let scale = (available as f32 / image.width).clamp(0.001, 1.);
                let image = image.clone();
                let scroll = diagram.scroll.clone();
                view.child(
                    row()
                        .id("expand-diagram")
                        .aria_label("Expand diagram")
                        .w_full()
                        .flex_none()
                        .justify_center()
                        .cursor_pointer()
                        .child(
                            img(image.path.clone())
                                .w(px(image.width * scale))
                                .h(px(image.height * scale)),
                        )
                        .on_scroll(move |e, window, cx| {
                            let delta = e.delta.pixel_delta(px(if cfg!(target_os = "linux") {
                                40.
                            } else {
                                20.
                            }));
                            let y =
                                (scroll.offset().y + delta.y).clamp(-scroll.max_offset().y, px(0.));
                            scroll.set_offset(point(px(0.), y));
                            cx.stop_propagation();
                            window.refresh();
                        })
                        .on_click(cx.listener(move |this, _, w, cx| {
                            this.open_image(image.path.clone(), None, w, cx);
                            if let Some(media) = &mut this.media {
                                media.set_diagram();
                            }
                        })),
                )
            }
        };
        col()
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(contents)
            .child(Scrollbar::vertical(&diagram.scroll))
    }
}
