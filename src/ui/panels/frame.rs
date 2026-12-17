use super::*;
use std::{cell::Cell, rc::Rc, sync::Arc};

#[derive(Default)]
pub(super) struct Screen {
    pub bounds: Rc<Cell<Bounds<Pixels>>>,
    pub image: Option<Arc<RenderImage>>,
    pub size: (u32, u32),
}

impl Screen {
    pub fn present<T: 'static>(
        &mut self,
        pixels: image::RgbaImage,
        window: &mut Window,
        cx: &mut Context<T>,
    ) {
        self.size = pixels.dimensions();
        if let Some(old) = self
            .image
            .replace(Arc::new(RenderImage::new([image::Frame::new(pixels)])))
        {
            cx.drop_image(old, Some(window));
        }
    }
    pub fn position(&self, point: Point<Pixels>, size: (u32, u32)) -> Option<(f32, f32)> {
        let b = self.bounds.get();
        let (w, h) = (f32::from(b.size.width), f32::from(b.size.height));
        let scale = (w / size.0 as f32).min(h / size.1 as f32);
        if !scale.is_finite() || scale <= 0. {
            return None;
        }
        let x = (f32::from(point.x - b.origin.x) - w * 0.5) / scale + size.0 as f32 * 0.5;
        let y = (f32::from(point.y - b.origin.y) - h * 0.5) / scale + size.1 as f32 * 0.5;
        (x >= 0. && x < size.0 as f32 && y >= 0. && y < size.1 as f32).then_some((x, y))
    }
    pub fn render(&self) -> Div {
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .child(chat::capture_bounds(&self.bounds))
            .when_some(self.image.clone(), |s, frame| {
                s.child(
                    img(frame)
                        .absolute()
                        .inset_0()
                        .size_full()
                        .object_fit(ObjectFit::Contain),
                )
            })
    }
    pub(super) fn region(&self, start: Point<Pixels>, end: Point<Pixels>) -> Option<Bounds<u32>> {
        let (x, y) = self.position(start, self.size)?;
        let (u, v) = self.position(end, self.size)?;
        let padding = if (x - u).abs().max((y - v).abs()) < 4. {
            12.
        } else {
            2.
        };
        let left = (x.min(u) - padding) as u32;
        let top = (y.min(v) - padding) as u32;
        let right = ((x.max(u) + padding) as u32).min(self.size.0);
        let bottom = ((y.max(v) + padding) as u32).min(self.size.1);
        Some(Bounds {
            origin: point(left, top),
            size: size(right - left, bottom - top),
        })
    }

    fn screenshot(&self, mark: Option<Bounds<u32>>) -> Option<Image> {
        let mut pixels = image::RgbaImage::from_raw(
            self.size.0,
            self.size.1,
            self.image.as_ref()?.as_bytes(0)?.to_vec(),
        )?;
        for pixel in pixels.pixels_mut() {
            pixel.0.swap(0, 2);
        }
        if let Some(bounds) = mark {
            let width = bounds.size.width;
            let height = bounds.size.height;
            for y in 0..height {
                for x in 0..width {
                    if x < 2 || y < 2 || x + 2 >= width || y + 2 >= height {
                        pixels.put_pixel(
                            bounds.origin.x + x,
                            bounds.origin.y + y,
                            image::Rgba([255, 66, 74, 255]),
                        );
                    }
                }
            }
        }
        let mut output = std::io::Cursor::new(Vec::new());
        pixels.write_to(&mut output, image::ImageFormat::Png).ok()?;
        Some(Image::from_bytes(ImageFormat::Png, output.into_inner()))
    }
}

pub(super) struct Capture {
    path: PathBuf,
    copied: bool,
}

impl Capture {
    pub(super) fn recording(path: PathBuf) -> Self {
        Self {
            path,
            copied: false,
        }
    }
}

impl Workspace {
    pub(super) fn capture_panel(&mut self, cx: &mut Context<Self>) {
        self.capture_marked_panel(None, cx);
    }
    pub(super) fn capture_marked_panel(
        &mut self,
        mark: Option<Bounds<u32>>,
        cx: &mut Context<Self>,
    ) {
        let screen = if self.panel == Some(Panel::Device) {
            &self.panel_state.devices.screen
        } else {
            &self.panel_state.browser.screen
        };
        let Some(image) = screen.screenshot(mark) else {
            return;
        };
        let Some(root) = self.client.recovery_dir.parent() else {
            return;
        };
        match composer::save_image(root, &image) {
            Ok(path) => {
                self.panel_state.capture = Some(Capture {
                    path,
                    copied: false,
                })
            }
            Err(error) => self.toast = Some(format!("Unable to capture screenshot. {error}")),
        }
        cx.notify();
    }
    pub(super) fn capture_notice(&self, cx: &Context<Self>) -> Option<Div> {
        let capture = self.panel_state.capture.as_ref()?;
        let path = capture.path.clone();
        let over = self.over();
        let button = |id: &'static str, label: &'static str| {
            row()
                .id(id)
                .px(px(9.))
                .h(px(28.))
                .rounded(px(6.))
                .border_1()
                .border_color(self.edge())
                .cursor_pointer()
                .hover(move |s| s.bg(over))
                .child(label)
        };
        let actions = row()
            .gap(px(6.))
            .flex_wrap()
            .gap_y(px(5.))
            .child(
                button("shot-add", "Attach to chat")
                    .bg(rgb(0x376ff2))
                    .text_color(rgb(0xffffff))
                    .on_click(cx.listener(|this, _, w, cx| {
                        if this.client.remote {
                            this.toast =
                                Some("Attachments require a file on the remote machine.".into());
                        } else if let (Some(id), Some(capture)) =
                            (this.selected, this.panel_state.capture.take())
                        {
                            this.add_file(id, capture.path, cx);
                            this.focus_composer(w, cx);
                        }
                        cx.notify();
                    })),
            )
            .child(
                button(
                    "shot-copy",
                    if capture.copied {
                        "Copied!"
                    } else {
                        "Copy path"
                    },
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(saved) = &mut this.panel_state.capture {
                        cx.write_to_clipboard(ClipboardItem::new_string(
                            saved.path.to_string_lossy().to_string(),
                        ));
                        saved.copied = true;
                        cx.notify();
                    }
                })),
            )
            .child(
                button(
                    "shot-reveal",
                    if cfg!(target_os = "macos") {
                        "Show in Finder"
                    } else {
                        "Show in folder"
                    },
                )
                .on_click(move |_, _, cx| cx.reveal_path(&path)),
            );
        Some(
            col()
                .absolute()
                .bottom(px(18.))
                .right(px(18.))
                .occlude()
                .max_w(px(326.))
                .p(px(12.))
                .rounded(px(10.))
                .shadow_lg()
                .gap(px(10.))
                .bg(self.surface())
                .border_1()
                .border_color(self.edge())
                .text_size(px(12.))
                .child(
                    row()
                        .gap(px(8.))
                        .child(icon("circle-check").size(px(16.)))
                        .child(div().text_size(px(14.)).font_weight(weight()).child(
                            if capture.path.extension().is_some_and(|ext| ext == "mp4") {
                                "Recording saved"
                            } else {
                                "Screenshot saved"
                            },
                        ))
                        .child(spacer())
                        .child(
                            row()
                                .id("dismiss-shot")
                                .size(px(18.))
                                .cursor_pointer()
                                .child(icon("x").size(px(15.)))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.panel_state.capture = None;
                                    cx.notify();
                                })),
                        ),
                )
                .child(actions),
        )
    }
}
