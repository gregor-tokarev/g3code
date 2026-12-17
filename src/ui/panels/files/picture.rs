//! A read-only Files preview. The composer keeps its own attachment viewer.
use super::*;
use anyhow::ensure;
use image::ImageDecoder;
use kit::component::scroll::{Scrollbar, ScrollbarMode};
use std::{io::Read, path::Component, sync::Arc};

pub(super) struct Picture {
    pub(super) path: PathBuf,
    loading: Option<Task<()>>,
    frame: Option<Entity<Arc<RenderImage>>>,
    scroll: ScrollHandle,
    zoom: Option<f32>,
}

impl Picture {
    pub(super) fn loaded(&self) -> bool {
        self.frame.is_some()
    }
}

fn decode(root: PathBuf, path: &Path, direct: bool) -> anyhow::Result<Arc<RenderImage>> {
    const MAX_BYTES: u64 = 32 * 1024 * 1024;
    ensure!(
        path.components().all(|p| matches!(p, Component::Normal(_))),
        "Choose a workspace image"
    );
    let source = root.join(path);
    let root = root.canonicalize()?;
    let file = source.canonicalize()?;
    ensure!(!direct || file == source, "File moved");
    ensure!(
        file.starts_with(&root) && file.is_file(),
        "Choose a file inside this project"
    );
    let mut bytes = Vec::new();
    std::fs::File::open(file)?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= MAX_BYTES, "This image exceeds 32 MiB");
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits);
    let mut decoder = reader.into_decoder()?;
    let (w, h) = decoder.dimensions();
    ensure!(
        u64::from(w) * u64::from(h) <= 32_000_000,
        "This image is too large to preview"
    );
    let orientation = decoder.orientation()?;
    let mut image = image::DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    let mut pixels = image.into_rgba8();
    for pixel in pixels.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Ok(Arc::new(RenderImage::new([image::Frame::new(pixels)])))
}

impl Workspace {
    // Both callers check for an unsaved document before changing the selection.
    pub(in crate::ui::panels) fn open_file_picture(
        &mut self,
        id: Id,
        path: PathBuf,
        temporary: bool,
        restoring: bool,
    ) {
        let Some(thread) = self.current().filter(|t| t.id == id) else {
            return;
        };
        let cwd = thread.cwd.clone();
        let first = self.displayed_file_path().is_none();
        self.docs.remove(&id);
        let state = &mut self.panel_state;
        state.set_owner((id, cwd));
        state.navigation.loaded(Panel::Document);
        state.reveal_file(&path, false, temporary);
        state.files.picture = Some(Picture {
            path,
            loading: None,
            frame: None,
            scroll: ScrollHandle::new(),
            zoom: None,
        });
        state.files.show_search = first && !restoring && !state.files.hidden;
        state.last = None;
        self.panel = Some(Panel::Document);
        if self.files.is_empty() {
            self.workspace(WorkspaceAction::Files(String::new()));
        }
    }

    pub(super) fn picture_view(
        &mut self,
        width: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let view = col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .text_size(px(12.))
            .line_height(px(16.))
            .text_color(self.dim());
        let panel_height = self.panel_content_height(window);
        let Some((id, root)) = self.panel_state.owner.clone() else {
            return view;
        };
        let Some(picture) = &mut self.panel_state.files.picture else {
            return view;
        };
        let Some(frame) = &picture.frame else {
            if picture.loading.is_none() {
                let path = picture.path.clone();
                let selected = self.panel_state.files.local_documents.get(&path);
                let direct = selected.is_some();
                let root = if let Some(selected) = selected {
                    selected.clone()
                } else if path.is_absolute() {
                    self.state
                        .projects
                        .iter()
                        .filter(|p| path.starts_with(&p.path))
                        .max_by_key(|p| p.path.components().count())
                        .map_or(root, |p| p.path.clone())
                } else {
                    root
                };
                picture.loading = Some(cx.spawn(async move |weak, cx| {
                    let source = path.strip_prefix(&root).unwrap_or(&path).to_owned();
                    let result = cx
                        .background_executor()
                        .spawn(async move { decode(root, &source, direct) })
                        .await;
                    let _ = weak.update(cx, |this, cx| {
                        let files = &mut this.panel_state.files;
                        let Some(picture) = &mut files.picture else {
                            return;
                        };
                        if this.selected != Some(id) || picture.path != path {
                            return;
                        }
                        match result {
                            Ok(frame) => {
                                picture.frame = Some(cx.new(|cx| {
                                    cx.on_release(|image: &mut Arc<RenderImage>, cx| {
                                        cx.drop_image(image.clone(), None);
                                    })
                                    .detach();
                                    frame
                                }));
                                // A new tab can make the strip overflow for the first time.
                                // Reveal it again once its bounds are available.
                                if this.panel == Some(Panel::Document) {
                                    this.panel_state.last = None;
                                }
                            }
                            Err(error) => {
                                files.picture = None;
                                files.unavailable =
                                    Some((path, format!("Cannot preview this image. {error}")));
                            }
                        }
                        cx.notify();
                    });
                }));
            }
            return view.items_center().justify_center().child("Loading image…");
        };
        let frame = frame.read(cx).clone();
        let size = frame.size(0);
        let (w, h) = (size.width.0 as f32, size.height.0 as f32);
        let label = format!("{} × {}", size.width.0, size.height.0);
        let tight = panel_height < 160.;
        let stacked = !tight && width < 204. + 7. * label.chars().count() as f32;
        let show_label = !tight || width >= 204. + 7. * label.chars().count() as f32;
        let toolbar = if stacked {
            61.
        } else if tight {
            28.
        } else {
            40.
        };
        let height = (panel_height - 40. - toolbar).max(0.);
        let pad = if height < 40. {
            2.
        } else if height < 96. {
            8.
        } else {
            32.
        };
        let fit = ((width - pad).max(1.) / w)
            .min((height - pad).max(1.) / h)
            .clamp(0.0001, 1.);
        let scale = picture.zoom.unwrap_or(fit);
        let fitted = picture.zoom.is_none();
        let scroll = picture.scroll.clone();
        // The horizontal scrollbar occupies a separate lane in the Files view.
        let lane = if w * scale + pad > width + 0.5 {
            15.
        } else {
            0.
        };
        let dim = self.dim();
        let over = self.over();
        let step_out = (scale / 1.25).max(0.05);
        let step_in = (scale * 1.25).clamp(0.05, 8.);
        let button = |trigger: &'static str,
                      glyph: &'static str,
                      tip: &'static str,
                      enabled: bool,
                      selected: bool,
                      zoom: Option<f32>| {
            let control = row()
                .id(trigger)
                .aria_label(tip)
                .size(px(28.))
                .flex_none()
                .rounded(px(7.))
                .justify_center()
                .when(selected, |s| s.bg(self.surface()))
                .child(icon(glyph).size(px(14.)).text_color(dim));
            if !enabled {
                return control.opacity(0.5);
            }
            self.with_hint(
                control
                    .track_focus(&self.area_focus.navigation[trigger])
                    .focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
                    .cursor_pointer()
                    .hover(move |s| s.bg(over))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(picture) = &mut this.panel_state.files.picture {
                            picture.zoom = zoom;
                            if zoom.is_none() {
                                picture.scroll.set_offset(Point::default());
                            }
                            cx.notify();
                        }
                    })),
                trigger,
                tip.into(),
                true,
                cx,
            )
        };
        let controls = row()
            .gap(px(4.))
            .flex_none()
            .child(button(
                "picture-zoom-out",
                "minus",
                "Zoom out",
                step_out < scale,
                false,
                Some(step_out),
            ))
            .child(
                div()
                    .w(px(40.))
                    .text_center()
                    .child(format!("{}%", (scale * 100.).round() as u32)),
            )
            .child(button(
                "picture-zoom-in",
                "plus",
                "Zoom in",
                step_in > scale,
                false,
                Some(step_in),
            ))
            .child(button(
                "picture-fit",
                "scan",
                "Fit image",
                true,
                fitted,
                None,
            ))
            .child(button(
                "picture-actual",
                "maximize",
                "Actual image size",
                true,
                !fitted && scale == 1.,
                Some(1.),
            ));
        let bar = if stacked {
            col().gap(px(4.)).justify_center()
        } else {
            row().justify_between()
        };
        view.child(
            bar.flex_none()
                .h(px(toolbar))
                .px(px(12.))
                .border_b_1()
                .border_color(self.edge().opacity(0.6))
                .when(show_label, |s| s.child(label))
                .child(controls),
        )
        .child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .child(
                    div()
                        .id("picture-scroll")
                        .size_full()
                        .track_scroll(&scroll)
                        .overflow_scroll()
                        .child(
                            row()
                                .min_w_full()
                                .min_h_full()
                                .w(px(w * scale + pad))
                                .h(px(h * scale + pad + lane))
                                .pb(px(lane))
                                .justify_center()
                                .child(img(frame).w(px(w * scale)).h(px(h * scale)).flex_none()),
                        ),
                )
                .children(
                    [
                        (Scrollbar::horizontal(&scroll), 15.),
                        (Scrollbar::vertical(&scroll), 6.),
                    ]
                    .map(|(bar, size)| {
                        bar.mode(ScrollbarMode::Always).styles(|s| {
                            s.track(|s| s.width(px(size)).bg(transparent_black()))
                                .thumb(|s| {
                                    s.width(px(size))
                                        .radius(px(3.))
                                        .inset(px(0.))
                                        .bg(rgba(0x99999999))
                                })
                        })
                    }),
                ),
        )
    }
}
