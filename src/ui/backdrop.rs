//! Keep a low-resolution, defocused copy of this window while a modal blocks
//! the content below it. Never read the desktop, other windows or clipboard.
use super::*;
use image::{Frame, imageops};
use std::sync::Arc;

#[cfg(target_os = "linux")]
mod x11 {
    use super::*;
    use image::RgbaImage;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use x11rb::{
        connection::Connection,
        protocol::{
            composite::{ConnectionExt as _, Redirect},
            xproto::{ConnectionExt as _, ImageFormat, ImageOrder},
        },
        rust_connection::RustConnection,
    };

    pub(super) struct Surface {
        conn: RustConnection,
        id: u32,
    }

    impl Surface {
        pub(super) fn new(window: &Window) -> anyhow::Result<Self> {
            let id = match HasWindowHandle::window_handle(window)?.as_raw() {
                RawWindowHandle::Xcb(h) => h.window.get(),
                RawWindowHandle::Xlib(h) => h.window as u32,
                _ => anyhow::bail!("Not X11"),
            };
            let (conn, _) = x11rb::connect(None)?;
            conn.composite_query_version(0, 4)?.reply()?;
            anyhow::ensure!(conn.setup().image_byte_order == ImageOrder::LSB_FIRST);
            // Automatic redirection also works without a compositing WM. A
            // named pixmap always belongs to our own window, even when covered.
            conn.composite_redirect_window(id, Redirect::AUTOMATIC)?
                .check()?;
            Ok(Self { conn, id })
        }

        pub(super) fn pixels(&self) -> anyhow::Result<RgbaImage> {
            let c = &self.conn;
            let pixmap = c.generate_id()?;
            let name = c.composite_name_window_pixmap(self.id, pixmap)?;
            let geom = c.get_geometry(pixmap)?;
            name.check()?;
            let read = (|| {
                let g = geom.reply()?;
                anyhow::ensure!(matches!(g.depth, 24 | 32));
                let (w, h) = (u32::from(g.width), u32::from(g.height));
                anyhow::ensure!(w * h <= 12_000_000);
                let reply = c
                    .get_image(
                        ImageFormat::Z_PIXMAP,
                        pixmap,
                        0,
                        0,
                        g.width,
                        g.height,
                        u32::MAX,
                    )?
                    .reply()?;
                RgbaImage::from_raw(w, h, reply.data)
                    .ok_or_else(|| anyhow::anyhow!("Unexpected X11 pixel format"))
            })();
            c.free_pixmap(pixmap)?;
            c.flush()?;
            read
        }
    }
}

#[derive(Default)]
struct Layer {
    open: bool,
    image: Option<Arc<RenderImage>>,
}

impl Layer {
    fn change_palette(&mut self, old: (Rgba, Rgba), new: (Rgba, Rgba)) {
        let Some(source) = &self.image else { return };
        let Some(bytes) = source.as_bytes(0) else {
            return;
        };
        let size = source.size(0);
        let Some(mut pixels) =
            image::RgbaImage::from_raw(size.width.0 as u32, size.height.0 as u32, bytes.to_vec())
        else {
            return;
        };
        // Only a blurred background remains. Transfer its contrast to the new
        // theme without taking a second capture that includes the dialog.
        let luminance = |c: Rgba| 0.299 * c.r + 0.587 * c.g + 0.114 * c.b;
        let base = luminance(old.0);
        let range = luminance(old.1) - base;
        if range.abs() < 0.05 {
            self.image = None;
            return;
        }
        let (bg, fg) = new;
        let colors: [[u8; 4]; 256] = std::array::from_fn(|i| {
            let t = ((i as f32 / 255. - base) / range).clamp(0., 1.);
            let mix = |a: f32, b: f32| ((a + (b - a) * t) * 255.).round() as u8;
            [mix(bg.b, fg.b), mix(bg.g, fg.g), mix(bg.r, fg.r), 255]
        });
        for pixel in pixels.pixels_mut() {
            let [b, g, r, _] = pixel.0.map(usize::from);
            pixel.0 = colors[(77 * r + 150 * g + 29 * b + 128) >> 8];
        }
        self.image = Some(Arc::new(RenderImage::new([Frame::new(pixels)])));
    }
}

pub(super) struct Backdrop {
    #[cfg(target_os = "linux")]
    surface: Option<x11::Surface>,
    palette: Option<(Rgba, Rgba)>,
    panel_sheet: bool,
    layers: [Layer; 3],
    picker: Layer,
    launcher_background: Layer,
    drawer: Layer,
}

// Modal backdrops only need opaque BGR samples. Precompute horizontal
// spans once per capture and stream contiguous rows instead of fetching
// individual pixels through the generic thumbnail conversion. Keep its
// box boundaries and round each channel to the nearest integer.
fn downsample(pixels: &image::RgbaImage, width: u32, height: u32) -> image::RgbaImage {
    let (source_w, source_h) = pixels.dimensions();
    if source_w < width || source_h < height {
        // An X11 resize can race the readback of the previous frame.
        return imageops::thumbnail(pixels, width, height);
    }
    let ranges = |input: u32, output: u32| {
        let ratio = input as f32 / output as f32;
        (0..output).map(move |i| {
            let start = i as f32 * ratio;
            let lo = (start.ceil() as u32).min(input - 1);
            let hi = ((start + ratio).ceil() as u32).clamp(lo + 1, input);
            lo as usize..hi as usize
        })
    };
    let spans = ranges(source_w, width).collect::<Vec<_>>();
    let mut result = image::RgbaImage::new(width, height);
    let stride = source_w as usize * 4;
    let data = pixels.as_raw();
    for (output, ys) in result.rows_mut().zip(ranges(source_h, height)) {
        let rows = &data[ys.start * stride..ys.end * stride];
        for (pixel, xs) in output.zip(&spans) {
            let n = (xs.len() * ys.len()) as u32;
            let mut channels = [n / 2; 3];
            for row in rows.chunks_exact(stride) {
                for rgb in row[xs.start * 4..xs.end * 4].as_chunks::<4>().0 {
                    for (sum, byte) in channels.iter_mut().zip(rgb) {
                        *sum += u32::from(*byte);
                    }
                }
            }
            let [b, g, r] = channels.map(|v| (v / n) as u8);
            pixel.0 = [b, g, r, 255];
        }
    }
    result
}

impl Backdrop {
    pub(super) fn new(_window: &Window) -> Self {
        Self {
            #[cfg(target_os = "linux")]
            surface: x11::Surface::new(_window).ok(),
            palette: None,
            panel_sheet: false,
            layers: Default::default(),
            picker: Layer::default(),
            launcher_background: Layer::default(),
            drawer: Layer::default(),
        }
    }

    fn sample(&self, window: &Window, radius: f32) -> Option<Arc<RenderImage>> {
        let small = self.sample_window(window, if radius == 1. { 3. } else { 4. })?;
        Some(Self::defocus(&small, radius))
    }

    fn defocus(pixels: &image::RgbaImage, radius: f32) -> Arc<RenderImage> {
        let frame = Frame::new(imageops::fast_blur(pixels, radius));
        Arc::new(RenderImage::new([frame]))
    }

    fn sample_window(&self, window: &Window, scale: f32) -> Option<image::RgbaImage> {
        let size = window.viewport_size();
        let width = f32::from(size.width);
        let height = f32::from(size.height);
        if !(width >= 40. && height >= 40.)
            || width * height * window.scale_factor().powi(2) > 12_000_000.
        {
            return None;
        }
        #[cfg(target_os = "linux")]
        let pixels = self.surface.as_ref()?.pixels().ok()?;
        #[cfg(target_os = "macos")]
        let pixels = window.render_to_image().ok()?;
        // The blurred texture is cached only until dismissal. Downsampling
        // before filtering keeps its dimensions independent of Retina scale.
        // Three small box passes plus the resize give a little over four
        // logical pixels of blur at one third scale for ordinary dialogs.
        let mut small = downsample(&pixels, (width / scale) as u32, (height / scale) as u32);
        for p in small.pixels_mut() {
            // Atlas textures are BGRA. X11 already uses this byte order.
            #[cfg(target_os = "macos")]
            p.0.swap(0, 2);
            p[3] = 255;
        }
        Some(small)
    }

    pub(super) fn update(
        &mut self,
        window: &Window,
        main: bool,
        nested: bool,
        confirm: bool,
        drawer: bool,
        keep_completions: bool,
    ) {
        // Resampling while the dialog is visible would include the dialog
        // itself in the backing.
        for (index, open) in [main, nested, confirm].into_iter().enumerate() {
            if !open {
                self.layers[index].image = None;
            } else if !self.layers[index].open {
                // A dialog can replace a context menu within a single frame.
                // The last presented frame still includes the dismissed menu.
                self.layers[index].image = if index == 0 && self.drawer.open && !drawer {
                    self.drawer.image.take()
                } else if index == 0 && self.launcher_background.image.is_some() {
                    self.launcher_background.image.take()
                } else if index == 0 && self.picker.open && !keep_completions {
                    self.picker.image.clone()
                } else {
                    self.sample(window, 1.)
                };
            }
            self.layers[index].open = open;
        }
        // A drawer command may close the drawer and open a dialog in one
        // frame. Keep the workspace behind the drawer for that transition.
        if drawer != self.drawer.open {
            self.drawer = Layer {
                open: drawer,
                image: if drawer {
                    self.sample(window, 1.)
                } else {
                    None
                },
            };
        }
    }

    // Clip the blurred window to the picker. Its surrounding composer, panels and
    // title bar remain live, including when the menu is docked above its trigger.
    pub(super) fn picker_region(
        &self,
        left: f32,
        top: f32,
        width: f32,
        height: f32,
        tint: Rgba,
    ) -> Option<Div> {
        let image = self.picker.image.clone()?;
        Some(
            div()
                .absolute()
                .inset_0()
                .overflow_hidden()
                .rounded(px(7.))
                .child(
                    img(image)
                        .absolute()
                        .left(px(-left))
                        .top(px(-top))
                        .w(px(width))
                        .h(px(height))
                        .object_fit(ObjectFit::Fill),
                )
                .child(div().absolute().inset_0().bg(tint)),
        )
    }

    // GPUI resolves the final position of an attached menu during layout.
    // Paint the slice directly there so it stays put when the list scrolls.
    pub(super) fn menu_background(&self) -> Option<impl IntoElement + use<>> {
        let image = self.picker.image.clone()?;
        Some(
            canvas(
                |_, _, _| (),
                move |bounds, _, window, _| {
                    let viewport = Bounds::new(Point::default(), window.viewport_size());
                    let _ =
                        window.paint_image(bounds, viewport, Corners::all(px(8.)), image, 0, false);
                },
            )
            .absolute()
            .inset_0(),
        )
    }

    pub(super) fn layer(&self, nested: bool) -> Option<impl IntoElement> {
        self.render_layer(usize::from(nested))
    }

    pub(super) fn confirmation(&self) -> Option<impl IntoElement> {
        self.render_layer(2)
    }

    fn render_layer(&self, layer: usize) -> Option<impl IntoElement> {
        let image = self.layers[layer].image.clone()?;
        Some(
            img(image)
                .absolute()
                .inset_0()
                .size_full()
                .object_fit(ObjectFit::Fill),
        )
    }
}

impl Workspace {
    pub(super) fn dialog_tint(&self, nested: bool, fallback: u32) -> Rgba {
        if self.backdrop.layers[usize::from(nested)].image.is_some() {
            self.bg()
                .alpha(if self.state.options.light { 0.60 } else { 0.64 })
        } else if self.state.options.light {
            self.bg().alpha(0.85)
        } else {
            rgba(fallback)
        }
    }

    pub(super) fn prepare_backdrop(&mut self, window: &Window) {
        let sheet = self.panel.is_some() && self.panel_sheet(window);
        if sheet != self.backdrop.panel_sheet {
            self.backdrop.panel_sheet = sheet;
            // A docked panel and a sheet have different contents behind
            // the dialog. Use the live tinted workspace until dismissal.
            self.backdrop.layers[0].image = None;
            if self.completion.is_some() {
                self.backdrop.picker.image = None;
            }
        }
        let palette = (self.bg(), self.base_fg());
        if let Some(old) = self.backdrop.palette.replace(palette)
            && old != palette
        {
            for layer in &mut self.backdrop.layers {
                layer.change_palette(old, palette);
            }
            self.backdrop.drawer.change_palette(old, palette);
            self.backdrop.picker.change_palette(old, palette);
            self.backdrop
                .launcher_background
                .change_palette(old, palette);
        }
        let modal_menu = matches!(
            self.menu,
            Some(
                Menu::Palette
                    | Menu::Mcp
                    | Menu::DeviceSetup
                    | Menu::NewThread
                    | Menu::AddProject
                    | Menu::Themes
                    | Menu::Appearance
                    | Menu::PaletteThread(..)
                    | Menu::Field(_)
                    | Menu::Files
                    | Menu::Contents
                    | Menu::ConfirmDelete(_)
                    | Menu::ConfirmOrganize(..)
                    | Menu::ConfirmTerminal(_)
                    | Menu::ConfirmQuit
                    | Menu::ConfirmReload(_)
                    | Menu::ConfirmRewind(..)
                    | Menu::ConfirmPush
                    | Menu::ConfirmScript(_)
                    | Menu::Move(_)
            )
        );
        // A default-ref prompt keeps the floating details card behind it.
        // Its picker image was taken before the card was drawn. Read the
        // visible card now instead of reusing that older image.
        if self.default_ref_warning().is_some() && self.floating_details(window) {
            self.backdrop.picker = Layer::default();
        }
        self.backdrop.update(
            window,
            self.settings.is_some()
                || modal_menu
                || self.removing_image.is_some()
                || self.inbox.as_ref().is_some_and(|i| i.saving)
                || self
                    .workflows
                    .as_ref()
                    .is_some_and(|page| page.confirming()),
            self.action_dialog_open()
                || self.settings.is_some() && self.preferences.dialog_visible(),
            self.action_confirmation_open(),
            self.sidebar_drawer,
            self.completion.is_some(),
        );
        // Keep the original window behind a popover until a replacement
        // dialog has had a chance to reuse it (for example Snooze → Custom).
        let settings_menu = self.settings.is_some() && self.preferences.glass_menu_open();
        // A command list stays mounted beneath a second menu. Preserve
        // its clean background while the dialog samples the visible list.
        let picker = self.completion.is_some()
            || !modal_menu
                && !self.finding_thread()
                && (settings_menu
                    || self.menu.is_some()
                    || self.surface_menu_open()
                    || self.thread_hint.visible()
                    || self.floating_details(window)
                    || self.skill_preview.is_some()
                    || self.model_preview.is_some()
                    || self.thread_search.history_open());
        if self.backdrop.picker.open != picker {
            self.backdrop.launcher_background = Layer::default();
            self.backdrop.picker = Layer {
                open: picker,
                image: if picker
                    && (self.surface_menu_open()
                        || matches!(self.menu, Some(Menu::Projects | Menu::FilterProjects)))
                {
                    // Device setup and Add project can replace a menu on the next frame.
                    // Derive both blur strengths from the same clean workspace.
                    self.backdrop.sample_window(window, 3.).map(|pixels| {
                        self.backdrop.launcher_background.image =
                            Some(Backdrop::defocus(&pixels, 1.));
                        Backdrop::defocus(&pixels, 4.)
                    })
                } else if picker {
                    self.backdrop.sample(
                        window,
                        if matches!(
                            self.menu,
                            Some(
                                Menu::Models
                                    | Menu::Permissions
                                    | Menu::Projects
                                    | Menu::FilterProjects
                                    | Menu::Branches
                                    | Menu::DraftWorkspace
                                    | Menu::DraftHost
                            )
                        ) || self.floating_details(window)
                            || self.completion.is_some()
                            || self.skill_preview.is_some()
                            || self.model_preview.is_some()
                            || settings_menu
                        {
                            3.
                        } else {
                            1.
                        },
                    )
                } else {
                    None
                },
            };
        }
    }
}
