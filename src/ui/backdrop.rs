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
    fn clear(&mut self, window: &mut Window) {
        if let Some(old) = self.image.take()
            && Arc::strong_count(&old) == 1
        {
            let _ = window.drop_image(old);
        }
    }

    fn set_image(&mut self, image: Option<Arc<RenderImage>>, window: &mut Window) {
        if let Some(old) = std::mem::replace(&mut self.image, image)
            && Arc::strong_count(&old) == 1
        {
            let _ = window.drop_image(old);
        }
    }

    fn reset(&mut self, window: &mut Window) {
        self.open = false;
        self.clear(window);
    }

    fn change_palette(&mut self, old: (Rgba, Rgba), new: (Rgba, Rgba), window: &mut Window) {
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
            self.clear(window);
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
        self.set_image(Some(Arc::new(RenderImage::new([Frame::new(pixels)]))), window);
    }
}

#[cfg(target_os = "macos")]
struct CachedBackdrop {
    key: u64,
    radius_bits: u32,
    image: Arc<RenderImage>,
}

#[cfg(target_os = "macos")]
#[derive(Clone, Copy)]
enum BlurTarget {
    Layer(usize),
    Drawer,
    Picker { launcher: bool },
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
    #[cfg(target_os = "macos")]
    cached: Option<CachedBackdrop>,
    #[cfg(target_os = "macos")]
    blur_tasks: [Option<Task<()>>; 5],
    #[cfg(target_os = "macos")]
    generation: u64,
}

// Modal backdrops only need opaque BGR samples. Precompute horizontal
// spans once per capture and stream contiguous rows instead of fetching
// individual pixels through the generic thumbnail conversion. Keep its
// box boundaries and round each channel to the nearest integer.
#[cfg(any(target_os = "linux", target_os = "macos"))]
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
            #[cfg(target_os = "macos")]
            cached: None,
            #[cfg(target_os = "macos")]
            blur_tasks: Default::default(),
            #[cfg(target_os = "macos")]
            generation: 0,
        }
    }

    pub(in crate::ui) fn clear_all(&mut self, window: &mut Window) {
        #[cfg(target_os = "macos")]
        self.invalidate_cache(window);
        for layer in &mut self.layers {
            layer.reset(window);
        }
        self.picker.reset(window);
        self.launcher_background.reset(window);
        self.drawer.reset(window);
    }

    #[cfg(target_os = "macos")]
    fn invalidate_cache(&mut self, window: &mut Window) {
        self.generation = self.generation.wrapping_add(1);
        for task in &mut self.blur_tasks {
            *task = None;
        }
        self.clear_idle_cache(window);
    }

    #[cfg(target_os = "macos")]
    fn clear_idle_cache(&mut self, window: &mut Window) {
        if let Some(old) = self.cached.take()
            && Arc::strong_count(&old.image) == 1
        {
            let _ = window.drop_image(old.image);
        }
    }

    #[cfg(target_os = "macos")]
    fn store_cached(&mut self, key: u64, radius: f32, image: Arc<RenderImage>, window: &mut Window) {
        if let Some(old) = self.cached.replace(CachedBackdrop {
            key,
            radius_bits: radius.to_bits(),
            image,
        }) && Arc::strong_count(&old.image) == 1
        {
            let _ = window.drop_image(old.image);
        }
    }

    #[cfg(target_os = "macos")]
    fn cached_image(&self, key: u64, radius: f32) -> Option<Arc<RenderImage>> {
        self.cached
            .as_ref()
            .filter(|c| c.key == key && c.radius_bits == radius.to_bits())
            .map(|c| c.image.clone())
    }

    #[cfg(target_os = "macos")]
    fn capture_raw(window: &Window, scale: f32) -> Option<(image::RgbaImage, u32, u32)> {
        let size = window.viewport_size();
        let width = f32::from(size.width);
        let height = f32::from(size.height);
        if !(width >= 40. && height >= 40.)
            || width * height * window.scale_factor().powi(2) > 12_000_000.
        {
            return None;
        }
        let pixels = window.render_to_image().ok()?;
        let target_w = ((width / scale) as u32).max(1);
        let target_h = ((height / scale) as u32).max(1);
        Some((pixels, target_w, target_h))
    }

    #[cfg(target_os = "macos")]
    fn process_raw(pixels: &image::RgbaImage, target_w: u32, target_h: u32) -> image::RgbaImage {
        let mut small = downsample(pixels, target_w, target_h);
        for p in small.pixels_mut() {
            // Atlas textures are BGRA on macOS.
            p.0.swap(0, 2);
            p[3] = 255;
        }
        small
    }

    #[cfg(target_os = "linux")]
    fn sample(&self, window: &Window, radius: f32) -> Option<Arc<RenderImage>> {
        let small = self.sample_window(window, if radius == 1. { 3. } else { 4. })?;
        Some(Self::defocus(&small, radius))
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn defocus(pixels: &image::RgbaImage, radius: f32) -> Arc<RenderImage> {
        let frame = Frame::new(imageops::fast_blur(pixels, radius));
        Arc::new(RenderImage::new([frame]))
    }

    #[cfg(target_os = "linux")]
    fn sample_window(&self, window: &Window, scale: f32) -> Option<image::RgbaImage> {
        let size = window.viewport_size();
        let width = f32::from(size.width);
        let height = f32::from(size.height);
        if !(width >= 40. && height >= 40.)
            || width * height * window.scale_factor().powi(2) > 12_000_000.
        {
            return None;
        }
        let pixels = self.surface.as_ref()?.pixels().ok()?;
        // The blurred texture is cached only until dismissal. Downsampling
        // before filtering keeps its dimensions independent of Retina scale.
        // Three small box passes plus the resize give a little over four
        // logical pixels of blur at one third scale for ordinary dialogs.
        let mut small = downsample(&pixels, (width / scale) as u32, (height / scale) as u32);
        for p in small.pixels_mut() {
            // Atlas textures are BGRA. X11 already uses this byte order.
            p[3] = 255;
        }
        Some(small)
    }

    #[cfg(target_os = "linux")]
    pub(super) fn update(
        &mut self,
        window: &mut Window,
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
                self.layers[index].clear(window);
            } else if !self.layers[index].open {
                // A dialog can replace a context menu within a single frame.
                // The last presented frame still includes the dismissed menu.
                let next = if index == 0 && self.drawer.open && !drawer {
                    self.drawer.image.take()
                } else if index == 0 && self.launcher_background.image.is_some() {
                    self.launcher_background.image.take()
                } else if index == 0 && self.picker.open && !keep_completions {
                    self.picker.image.clone()
                } else {
                    self.sample(window, 1.)
                };
                self.layers[index].set_image(next, window);
            }
            self.layers[index].open = open;
        }
        // A drawer command may close the drawer and open a dialog in one
        // frame. Keep the workspace behind the drawer for that transition.
        if drawer != self.drawer.open {
            let next = if drawer {
                self.sample(window, 1.)
            } else {
                None
            };
            self.drawer.open = drawer;
            self.drawer.set_image(next, window);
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

    #[cfg(target_os = "macos")]
    fn can_reuse_backdrop_cache(&self) -> bool {
        self.panel.is_none()
            && self.console.is_none()
            && self.inbox.is_none()
            && self.workflows.is_none()
            && !self.has_floating_preview()
    }

    #[cfg(target_os = "macos")]
    fn backdrop_visual_key(&self, window: &Window) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        let vp = window.viewport_size();
        f32::from(vp.width).to_bits().hash(&mut h);
        f32::from(vp.height).to_bits().hash(&mut h);
        window.scale_factor().to_bits().hash(&mut h);
        scale::current().to_bits().hash(&mut h);
        self.state.options.light.hash(&mut h);
        self.bg().r.to_bits().hash(&mut h);
        self.bg().g.to_bits().hash(&mut h);
        self.bg().b.to_bits().hash(&mut h);
        let fg = self.base_fg();
        fg.r.to_bits().hash(&mut h);
        fg.g.to_bits().hash(&mut h);
        fg.b.to_bits().hash(&mut h);
        let accent = self.settings_accent();
        accent.r.to_bits().hash(&mut h);
        accent.g.to_bits().hash(&mut h);
        accent.b.to_bits().hash(&mut h);
        self.state.options.font_size.hash(&mut h);
        self.sidebar.hash(&mut h);
        self.sidebar_width.to_bits().hash(&mut h);
        self.sidebar_drawer.hash(&mut h);
        self.selected.hash(&mut h);
        self.finding_thread().hash(&mut h);
        self.thread_search.fingerprint(window).hash(&mut h);
        self.project_filter.hash(&mut h);
        self.folded.len().hash(&mut h);
        self.expanded.len().hash(&mut h);
        self.questions.len().hash(&mut h);
        self.attachments.len().hash(&mut h);
        self.toast.is_some().hash(&mut h);
        self.current().map(|t| t.queue.len()).hash(&mut h);
        self.messages.len().hash(&mut h);
        if let Some(last) = self.messages.last() {
            last.id.hash(&mut h);
            last.text.len().hash(&mut h);
        }
        (f32::from(self.timeline.offset().y).round() as i32).hash(&mut h);
        (f32::from(self.area_focus.row_scroll.offset().y).round() as i32).hash(&mut h);
        self.panel.hash(&mut h);
        self.panel_sheet(window).hash(&mut h);
        self.console.is_some().hash(&mut h);
        self.inbox.is_some().hash(&mut h);
        self.workflows.is_some().hash(&mut h);
        self.welcome.hash(&mut h);
        (f32::from(self.composer_bounds.get().size.height).round() as i32).hash(&mut h);
        self.composer_text_state.is_blank.hash(&mut h);
        self.composer_text_state.height_tier.hash(&mut h);
        if let Some(id) = self.selected
            && let Some(draft) = self.drafts.get(&id)
        {
            draft.text.hash(&mut h);
        }
        h.finish()
    }

    #[cfg(target_os = "macos")]
    fn schedule_macos_blur(
        &mut self,
        target: BlurTarget,
        cache_key: Option<u64>,
        scale: f32,
        radius: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((pixels, target_w, target_h)) = Backdrop::capture_raw(window, scale) else {
            return;
        };
        let generation = self.backdrop.generation;
        let task = cx.spawn_in(window, async move |this, cx| {
            let (primary, launcher_bg) = cx
                .background_executor()
                .spawn(async move {
                    let small = Backdrop::process_raw(&pixels, target_w, target_h);
                    let primary = Backdrop::defocus(&small, radius);
                    let launcher_bg = matches!(target, BlurTarget::Picker { launcher: true })
                        .then(|| Backdrop::defocus(&small, 1.));
                    (primary, launcher_bg)
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.backdrop.generation != generation {
                    if Arc::strong_count(&primary) == 1 {
                        let _ = window.drop_image(primary);
                    }
                    if let Some(bg) = launcher_bg
                        && Arc::strong_count(&bg) == 1
                    {
                        let _ = window.drop_image(bg);
                    }
                    return;
                }
                let still_open = match target {
                    BlurTarget::Layer(index) => this.backdrop.layers[index].open,
                    BlurTarget::Drawer => this.backdrop.drawer.open,
                    BlurTarget::Picker { .. } => this.backdrop.picker.open,
                };
                if !still_open {
                    if Arc::strong_count(&primary) == 1 {
                        let _ = window.drop_image(primary);
                    }
                    if let Some(bg) = launcher_bg
                        && Arc::strong_count(&bg) == 1
                    {
                        let _ = window.drop_image(bg);
                    }
                    return;
                }
                if let Some(key) = cache_key
                    && matches!(target, BlurTarget::Layer(0) | BlurTarget::Drawer)
                {
                    this.backdrop
                        .store_cached(key, radius, primary.clone(), window);
                }
                match target {
                    BlurTarget::Layer(index) => {
                        this.backdrop.layers[index].set_image(Some(primary), window);
                    }
                    BlurTarget::Drawer => {
                        this.backdrop.drawer.set_image(Some(primary), window);
                    }
                    BlurTarget::Picker { .. } => {
                        if let Some(bg) = launcher_bg {
                            this.backdrop
                                .launcher_background
                                .set_image(Some(bg), window);
                        }
                        this.backdrop.picker.set_image(Some(primary), window);
                    }
                }
                cx.notify();
            });
        });
        let slot_idx = match target {
            BlurTarget::Layer(index) => index.min(2),
            BlurTarget::Drawer => 3,
            BlurTarget::Picker { .. } => 4,
        };
        self.backdrop.blur_tasks[slot_idx] = Some(task);
    }

    pub(super) fn prepare_backdrop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let sheet = self.panel.is_some() && self.panel_sheet(window);
        if sheet != self.backdrop.panel_sheet {
            self.backdrop.panel_sheet = sheet;
            // A docked panel and a sheet have different contents behind
            // the dialog. Use the live tinted workspace until dismissal.
            self.backdrop.layers[0].clear(window);
            if self.completion.is_some() {
                self.backdrop.picker.clear(window);
            }
            #[cfg(target_os = "macos")]
            self.backdrop.invalidate_cache(window);
        }
        let palette = (self.bg(), self.base_fg());
        if let Some(old) = self.backdrop.palette.replace(palette)
            && old != palette
        {
            for layer in &mut self.backdrop.layers {
                layer.change_palette(old, palette, window);
            }
            self.backdrop.drawer.change_palette(old, palette, window);
            self.backdrop.picker.change_palette(old, palette, window);
            self.backdrop
                .launcher_background
                .change_palette(old, palette, window);
            #[cfg(target_os = "macos")]
            self.backdrop.invalidate_cache(window);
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
                    | Menu::ConfirmQuit { .. }
                    | Menu::ConfirmInstallUpdate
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
            self.backdrop.picker.reset(window);
        }
        let main = self.settings.is_some()
            || modal_menu
            || self.removing_image.is_some()
            || self.inbox.as_ref().is_some_and(|i| i.saving)
            || self
                .workflows
                .as_ref()
                .is_some_and(|page| page.confirming());
        let nested = self.action_dialog_open()
            || self.settings.is_some() && self.preferences.dialog_visible();
        let confirm = self.action_confirmation_open();
        let drawer = self.sidebar_drawer;
        let keep_completions = self.completion.is_some();

        #[cfg(target_os = "linux")]
        {
            let _ = cx;
            self.backdrop
                .update(window, main, nested, confirm, drawer, keep_completions);
        }
        #[cfg(target_os = "macos")]
        {
            let base_key = self
                .can_reuse_backdrop_cache()
                .then(|| self.backdrop_visual_key(window));
            if self
                .backdrop
                .cached
                .as_ref()
                .is_some_and(|c| Some(c.key) != base_key)
            {
                self.backdrop.clear_idle_cache(window);
            }
            for (index, open) in [main, nested, confirm].into_iter().enumerate() {
                if !open {
                    self.backdrop.layers[index].clear(window);
                } else if !self.backdrop.layers[index].open {
                    let reused = if index == 0 && self.backdrop.drawer.open && !drawer {
                        self.backdrop.drawer.image.take()
                    } else if index == 0 && self.backdrop.launcher_background.image.is_some() {
                        self.backdrop.launcher_background.image.take()
                    } else if index == 0 && self.backdrop.picker.open && !keep_completions {
                        self.backdrop
                            .picker
                            .image
                            .clone()
                            .or_else(|| base_key.and_then(|key| self.backdrop.cached_image(key, 1.)))
                    } else if index == 0
                        && let Some(key) = base_key
                    {
                        self.backdrop.cached_image(key, 1.)
                    } else {
                        None
                    };
                    self.backdrop.layers[index].open = true;
                    if let Some(image) = reused {
                        self.backdrop.layers[index].set_image(Some(image), window);
                    } else {
                        self.backdrop.layers[index].clear(window);
                        self.schedule_macos_blur(
                            BlurTarget::Layer(index),
                            (index == 0).then_some(base_key).flatten(),
                            3.,
                            1.,
                            window,
                            cx,
                        );
                    }
                    continue;
                }
                self.backdrop.layers[index].open = open;
            }
            if drawer != self.backdrop.drawer.open {
                self.backdrop.drawer.open = drawer;
                if drawer {
                    if let Some(key) = base_key
                        && let Some(image) = self.backdrop.cached_image(key, 1.)
                    {
                        self.backdrop.drawer.set_image(Some(image), window);
                    } else {
                        self.backdrop.drawer.clear(window);
                        self.schedule_macos_blur(
                            BlurTarget::Drawer,
                            base_key,
                            3.,
                            1.,
                            window,
                            cx,
                        );
                    }
                } else {
                    self.backdrop.drawer.clear(window);
                }
            }
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        {
            let _ = (main, nested, confirm, drawer, keep_completions, cx);
        }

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
            self.backdrop.launcher_background.reset(window);
            self.backdrop.picker.open = picker;
            if !picker {
                self.backdrop.picker.clear(window);
            } else {
                let launcher = self.surface_menu_open()
                    || matches!(self.menu, Some(Menu::Projects | Menu::FilterProjects));
                let radius = if launcher {
                    4.
                } else if matches!(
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
                };
                #[cfg(target_os = "linux")]
                {
                    let next_picker = if launcher {
                        let sampled = self.backdrop.sample_window(window, 3.);
                        sampled.map(|pixels| {
                            self.backdrop
                                .launcher_background
                                .set_image(Some(Backdrop::defocus(&pixels, 1.)), window);
                            Backdrop::defocus(&pixels, 4.)
                        })
                    } else {
                        self.backdrop.sample(window, radius)
                    };
                    self.backdrop.picker.set_image(next_picker, window);
                }
                #[cfg(target_os = "macos")]
                {
                    let scale = if launcher || radius == 1. { 3. } else { 4. };
                    self.backdrop.picker.clear(window);
                    self.schedule_macos_blur(
                        BlurTarget::Picker { launcher },
                        None,
                        scale,
                        radius,
                        window,
                        cx,
                    );
                }
                #[cfg(not(any(target_os = "linux", target_os = "macos")))]
                {
                    let _ = radius;
                }
            }
        }
    }
}
