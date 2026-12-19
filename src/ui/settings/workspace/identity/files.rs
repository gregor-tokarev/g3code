use super::*;
use resvg::{tiny_skia, usvg};
use std::path::Path;
use std::process::{Command, Stdio};

fn icon_root(state: &Snapshot, id: Id) -> Option<PathBuf> {
    if id.is_nil() {
        return state.scratch_workspace_root.clone();
    }
    state
        .projects
        .iter()
        .find(|project| project.id == id)
        .map(|p| p.path.clone())
}

#[derive(Default)]
pub(super) struct Files {
    paths: Vec<PathBuf>,
    previews: HashMap<PathBuf, Arc<Image>>,
    revision: u64,
    pub(super) cursor: usize,
    status: Option<String>,
    busy: bool,
}

fn list(root: &Path) -> Vec<PathBuf> {
    let mut folders = vec![PathBuf::new()];
    let mut files = Vec::new();
    let mut remaining = 100_000usize;
    'folders: while let Some(dir) = folders.pop() {
        let Ok(entries) = std::fs::read_dir(root.join(&dir)) else {
            continue;
        };
        for entry in entries.flatten() {
            if remaining == 0 || files.len() >= 4096 {
                break 'folders;
            }
            remaining -= 1;
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let path = dir.join(entry.file_name());
            if kind.is_dir()
                && !matches!(
                    entry.file_name().to_str(),
                    Some(".git" | "node_modules" | "target" | "dist" | "build" | ".cache")
                )
            {
                folders.push(path);
            } else if kind.is_file()
                && path
                    .extension()
                    .and_then(|s| s.to_str())
                    .is_some_and(|ext| {
                        matches!(
                            ext.to_ascii_lowercase().as_str(),
                            "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "ico" | "avif"
                        )
                    })
            {
                files.push(path);
            }
        }
    }
    files.sort();
    files
}

fn raster_limits() -> image::Limits {
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(128 * 1024 * 1024);
    limits
}

fn decode_raster_bytes(bytes: &[u8]) -> anyhow::Result<image::DynamicImage> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format()?;
    reader.limits(raster_limits());
    Ok(reader.decode()?)
}

fn fit_thumbnail(image: image::DynamicImage, upscale: bool) -> image::RgbaImage {
    let scaled = if upscale {
        image
            .resize(64, 64, image::imageops::FilterType::Lanczos3)
            .into_rgba8()
    } else {
        image.thumbnail(64, 64).into_rgba8()
    };
    let mut pixels = image::RgbaImage::new(64, 64);
    image::imageops::overlay(
        &mut pixels,
        &scaled,
        i64::from((64 - scaled.width()) / 2),
        i64::from((64 - scaled.height()) / 2),
    );
    pixels
}

fn is_svg_bytes(bytes: &[u8]) -> bool {
    let head = &bytes[..bytes.len().min(512)];
    let Ok(text) = std::str::from_utf8(head) else {
        return false;
    };
    let trimmed = text.trim_start_matches('\u{feff}').trim_start();
    trimmed.starts_with("<svg")
        || (trimmed.starts_with("<?xml")
            && std::str::from_utf8(&bytes[..bytes.len().min(4096)])
                .is_ok_and(|prefix| prefix.contains("<svg")))
}

fn decode_svg(bytes: &[u8]) -> anyhow::Result<image::RgbaImage> {
    let mut opts = usvg::Options::default();
    opts.fontdb_mut()
        .load_font_data(include_bytes!("../../../../../assets/Inter-600.ttf").to_vec());
    opts.font_resolver.select_font = Box::new(|_, db| db.faces().next().map(|face| face.id));
    let tree = usvg::Tree::from_data(bytes, &opts)?;
    let size = tree.size();
    let (w, h) = (size.width(), size.height());
    anyhow::ensure!(
        w.is_finite() && h.is_finite() && w > 0. && h > 0.,
        "SVG has empty dimensions."
    );
    let scale = (64. / w).min(64. / h);
    let tx = (64. - w * scale) / 2.;
    let ty = (64. - h * scale) / 2.;
    let mut pixmap = tiny_skia::Pixmap::new(64, 64)
        .ok_or_else(|| anyhow::anyhow!("Cannot allocate SVG surface."))?;
    let transform = tiny_skia::Transform {
        sx: scale,
        kx: 0.,
        ky: 0.,
        sy: scale,
        tx,
        ty,
    };
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    image::RgbaImage::from_raw(64, 64, pixmap.take_demultiplied())
        .ok_or_else(|| anyhow::anyhow!("Invalid SVG pixel buffer."))
}

fn decode_ico_dib(slice: &[u8]) -> anyhow::Result<image::DynamicImage> {
    anyhow::ensure!(slice.len() >= 40, "Truncated ICO bitmap header.");
    let header_size = u32::from_le_bytes(slice[0..4].try_into().unwrap()) as usize;
    anyhow::ensure!(
        header_size >= 40 && header_size <= slice.len(),
        "Invalid ICO bitmap header."
    );
    let raw_w = i32::from_le_bytes(slice[4..8].try_into().unwrap());
    let raw_h = i32::from_le_bytes(slice[8..12].try_into().unwrap());
    let bpp = u16::from_le_bytes(slice[14..16].try_into().unwrap());
    let compression = u32::from_le_bytes(slice[16..20].try_into().unwrap());
    let clr_used = u32::from_le_bytes(slice[32..36].try_into().unwrap()) as usize;
    anyhow::ensure!(compression == 0, "Unsupported ICO compression.");
    anyhow::ensure!(raw_w > 0 && raw_w <= 1024, "Invalid ICO width.");
    let top_down = raw_h < 0;
    let h = raw_h.unsigned_abs() / 2;
    anyhow::ensure!(h > 0 && h <= 1024, "Invalid ICO height.");
    let w = raw_w as u32;
    anyhow::ensure!(
        matches!(bpp, 1 | 4 | 8 | 24 | 32),
        "Unsupported ICO bit depth."
    );
    let palette_count = if bpp <= 8 {
        if clr_used > 0 {
            clr_used.min(256)
        } else {
            1usize << bpp
        }
    } else {
        0
    };
    let palette_bytes = palette_count
        .checked_mul(4)
        .ok_or_else(|| anyhow::anyhow!("Invalid ICO palette."))?;
    let xor_offset = header_size
        .checked_add(palette_bytes)
        .ok_or_else(|| anyhow::anyhow!("Invalid ICO offset."))?;
    let xor_stride = ((w as usize) * usize::from(bpp)).div_ceil(32) * 4;
    let xor_bytes = xor_stride
        .checked_mul(h as usize)
        .ok_or_else(|| anyhow::anyhow!("Invalid ICO pixel size."))?;
    let and_offset = xor_offset
        .checked_add(xor_bytes)
        .ok_or_else(|| anyhow::anyhow!("Invalid ICO pixel bounds."))?;
    anyhow::ensure!(and_offset <= slice.len(), "Truncated ICO pixel data.");
    let and_stride = (w as usize).div_ceil(32) * 4;
    let has_and = and_stride
        .checked_mul(h as usize)
        .and_then(|n| and_offset.checked_add(n))
        .is_some_and(|end| end <= slice.len());
    let and_transparent = |x: u32, row_idx: usize| -> bool {
        if !has_and {
            return false;
        }
        let byte = slice[and_offset + row_idx * and_stride + (x as usize) / 8];
        (byte & (0x80 >> (x % 8))) != 0
    };
    let palette = &slice[header_size..xor_offset];
    let palette_color = |idx: usize| -> [u8; 3] {
        let off = idx * 4;
        if off + 3 <= palette.len() {
            [palette[off + 2], palette[off + 1], palette[off]]
        } else {
            [0, 0, 0]
        }
    };
    let mut rgba = image::RgbaImage::new(w, h);
    let mut any_alpha = false;
    for y in 0..h {
        let row_idx = if top_down {
            y as usize
        } else {
            (h - 1 - y) as usize
        };
        let row = &slice[xor_offset + row_idx * xor_stride..][..xor_stride];
        for x in 0..w {
            let pixel = match bpp {
                32 => {
                    let o = (x as usize) * 4;
                    let a = row[o + 3];
                    any_alpha |= a != 0;
                    [row[o + 2], row[o + 1], row[o], a]
                }
                24 => {
                    let o = (x as usize) * 3;
                    let a = if and_transparent(x, row_idx) { 0 } else { 255 };
                    [row[o + 2], row[o + 1], row[o], a]
                }
                8 => {
                    let [r, g, b] = palette_color(usize::from(row[x as usize]));
                    let a = if and_transparent(x, row_idx) { 0 } else { 255 };
                    [r, g, b, a]
                }
                4 => {
                    let byte = row[(x as usize) / 2];
                    let idx = if x % 2 == 0 { byte >> 4 } else { byte & 0x0f };
                    let [r, g, b] = palette_color(usize::from(idx));
                    let a = if and_transparent(x, row_idx) { 0 } else { 255 };
                    [r, g, b, a]
                }
                1 => {
                    let byte = row[(x as usize) / 8];
                    let idx = usize::from((byte & (0x80 >> (x % 8))) != 0);
                    let [r, g, b] = palette_color(idx);
                    let a = if and_transparent(x, row_idx) { 0 } else { 255 };
                    [r, g, b, a]
                }
                _ => unreachable!(),
            };
            rgba.put_pixel(x, y, image::Rgba(pixel));
        }
    }
    if bpp == 32 && !any_alpha && has_and {
        for y in 0..h {
            let row_idx = if top_down {
                y as usize
            } else {
                (h - 1 - y) as usize
            };
            for x in 0..w {
                rgba.get_pixel_mut(x, y).0[3] = if and_transparent(x, row_idx) { 0 } else { 255 };
            }
        }
    }
    Ok(image::DynamicImage::ImageRgba8(rgba))
}

fn decode_ico(bytes: &[u8]) -> anyhow::Result<image::DynamicImage> {
    anyhow::ensure!(bytes.len() >= 6, "Invalid ICO header.");
    let reserved = u16::from_le_bytes([bytes[0], bytes[1]]);
    let kind = u16::from_le_bytes([bytes[2], bytes[3]]);
    let count = usize::from(u16::from_le_bytes([bytes[4], bytes[5]]));
    anyhow::ensure!(
        reserved == 0 && matches!(kind, 1 | 2) && count > 0,
        "Not a valid ICO file."
    );
    let table_end = 6usize
        .checked_add(count * 16)
        .ok_or_else(|| anyhow::anyhow!("Invalid ICO table."))?;
    anyhow::ensure!(table_end <= bytes.len(), "Truncated ICO directory.");
    let mut entries = Vec::with_capacity(count);
    for i in 0..count {
        let entry = &bytes[6 + i * 16..6 + (i + 1) * 16];
        let w = if entry[0] == 0 {
            256u32
        } else {
            u32::from(entry[0])
        };
        let h = if entry[1] == 0 {
            256u32
        } else {
            u32::from(entry[1])
        };
        let bpp = u16::from_le_bytes([entry[6], entry[7]]);
        let size = u32::from_le_bytes(entry[8..12].try_into().unwrap()) as usize;
        let offset = u32::from_le_bytes(entry[12..16].try_into().unwrap()) as usize;
        if size > 0 && offset.checked_add(size).is_some_and(|end| end <= bytes.len()) {
            entries.push((w.max(h), bpp, offset, size));
        }
    }
    anyhow::ensure!(!entries.is_empty(), "ICO contains no readable images.");
    entries.sort_by(|a, b| {
        let rank = |(dim, bpp, _, _): &(u32, u16, usize, usize)| {
            if *dim >= 64 {
                (0u8, *dim, std::cmp::Reverse(*bpp))
            } else {
                (1u8, 64 - *dim, std::cmp::Reverse(*bpp))
            }
        };
        rank(a).cmp(&rank(b))
    });
    for (_, _, offset, size) in entries {
        let slice = &bytes[offset..offset + size];
        let decoded = if slice.starts_with(b"\x89PNG\r\n\x1a\n") {
            let mut reader =
                image::ImageReader::with_format(std::io::Cursor::new(slice), image::ImageFormat::Png);
            reader.limits(raster_limits());
            reader.decode().map_err(anyhow::Error::from)
        } else {
            decode_ico_dib(slice)
        };
        if let Ok(image) = decoded {
            return Ok(image);
        }
    }
    anyhow::bail!("Could not decode any image in ICO file.")
}

fn decode_avif(path: &Path, bytes: &[u8]) -> anyhow::Result<image::DynamicImage> {
    if let Ok(image) = decode_raster_bytes(bytes) {
        return Ok(image);
    }
    let clean_cmd = |program: &str| {
        let mut cmd = Command::new(program);
        cmd.stdin(Stdio::null())
            .stderr(Stdio::null())
            .env_remove("G3_TOKEN")
            .env_remove("G3_READ_TOKEN");
        cmd
    };
    if let Ok(out) = clean_cmd("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(path)
        .args(["-frames:v", "1", "-f", "image2pipe", "-vcodec", "png", "-"])
        .output()
        && out.status.success()
        && !out.stdout.is_empty()
        && out.stdout.len() <= 16 * 1024 * 1024
        && let Ok(image) = decode_raster_bytes(&out.stdout)
    {
        return Ok(image);
    }
    if let Ok(tmp) = tempfile::Builder::new().suffix(".png").tempfile() {
        let tmp_path = tmp.path();
        if let Ok(status) = clean_cmd("avifdec").arg(path).arg(tmp_path).status()
            && status.success()
            && let Ok(png) = std::fs::read(tmp_path)
            && png.len() <= 16 * 1024 * 1024
            && let Ok(image) = decode_raster_bytes(&png)
        {
            return Ok(image);
        }
        #[cfg(target_os = "macos")]
        if let Ok(status) = clean_cmd("sips")
            .args(["-s", "format", "png"])
            .arg(path)
            .arg("--out")
            .arg(tmp_path)
            .status()
            && status.success()
            && let Ok(png) = std::fs::read(tmp_path)
            && png.len() <= 16 * 1024 * 1024
            && let Ok(image) = decode_raster_bytes(&png)
        {
            return Ok(image);
        }
    }
    for program in ["magick", "convert"] {
        let mut input = path.as_os_str().to_os_string();
        input.push("[0]");
        if let Ok(out) = clean_cmd(program).arg(input).arg("png:-").output()
            && out.status.success()
            && !out.stdout.is_empty()
            && out.stdout.len() <= 16 * 1024 * 1024
            && let Ok(image) = decode_raster_bytes(&out.stdout)
        {
            return Ok(image);
        }
    }
    anyhow::bail!("AVIF decoding requires ffmpeg, avifdec, or ImageMagick.")
}

// Store the selected thumbnail. Never interpret another machine's settings as
// a local file path, or read arbitrary checkout files while drawing the sidebar.
fn thumbnail(root: Option<PathBuf>, path: PathBuf) -> anyhow::Result<Mark> {
    let label = if root.is_some() {
        path.to_string_lossy().into_owned()
    } else {
        path.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    };
    let path = if let Some(root) = root {
        let path = root.join(&path).canonicalize()?;
        anyhow::ensure!(
            path.starts_with(root.canonicalize()?),
            "Image is outside the project."
        );
        path
    } else {
        path
    };
    let meta = path.metadata()?;
    anyhow::ensure!(
        meta.is_file() && meta.len() <= 16 * 1024 * 1024,
        "Choose an image up to 16 MiB."
    );
    let bytes = std::fs::read(&path)?;
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let is_svg = ext == "svg" || is_svg_bytes(&bytes);
    let is_ico = ext == "ico"
        || (bytes.len() >= 6 && bytes[0..4] == [0, 0, 1, 0]);
    let is_avif = ext == "avif"
        || (bytes.len() >= 12
            && &bytes[4..8] == b"ftyp"
            && matches!(&bytes[8..12], b"avif" | b"avis"));
    let pixels = if is_svg {
        decode_svg(&bytes)?
    } else if is_ico {
        fit_thumbnail(decode_ico(&bytes)?, true)
    } else if is_avif {
        fit_thumbnail(decode_avif(&path, &bytes)?, false)
    } else {
        fit_thumbnail(decode_raster_bytes(&bytes)?, false)
    };
    let mut output = std::io::Cursor::new(Vec::new());
    pixels.write_to(&mut output, image::ImageFormat::Png)?;
    Ok(Mark::Image {
        label,
        png: STANDARD.encode(output.into_inner()),
    })
}

impl IconPicker {
    fn matches(&self, cx: &App) -> Vec<&PathBuf> {
        let query = self.search.read(cx).value().trim().to_lowercase();
        self.files
            .paths
            .iter()
            .filter(|path| {
                query.is_empty() || path.to_string_lossy().to_lowercase().contains(&query)
            })
            .take(60)
            .collect()
    }
}
impl Workspace {
    pub(super) fn load_project_icons(&mut self, id: Id, cx: &mut Context<Self>) {
        let Some(p) = self.preferences.project_icon.as_mut() else {
            return;
        };
        if self.client.remote {
            p.files.status = Some("Choose an icon file on the local machine.".into());
            return;
        }
        let Some(root) = icon_root(&self.state, id) else {
            return;
        };
        let field = p.search.clone();
        p.files.status = Some("Searching…".into());
        let scan = cx.background_spawn(async move { list(&root) });
        cx.spawn(async move |weak, cx| {
            let paths = scan.await;
            let _ = weak.update(cx, |this, cx| {
                if let Some(active) = &mut this.preferences.project_icon
                    && active.search == field
                    && !active.files.busy
                {
                    active.files.paths = paths;
                    active.files.status = None;
                    this.refresh_icon_previews(cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }
    pub(super) fn refresh_icon_previews(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self
            .preferences
            .project_icon
            .as_mut()
            .filter(|p| p.mode == Mode::File)
        else {
            return;
        };
        if self.client.remote || p.files.paths.is_empty() {
            return;
        }
        let Some(root) = icon_root(&self.state, p.id) else {
            return;
        };
        p.files.revision += 1;
        let revision = p.files.revision;
        let field = p.search.clone();
        let paths: Vec<_> = p
            .matches(cx)
            .into_iter()
            .take(6)
            .filter(|path| !p.files.previews.contains_key(*path))
            .cloned()
            .collect();
        if paths.is_empty() {
            return;
        }
        cx.spawn(async move |weak, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(100))
                .await;
            let stale = |this: &Workspace| {
                this.preferences
                    .project_icon
                    .as_ref()
                    .is_none_or(|p| p.files.revision != revision || p.search != field)
            };
            if weak.update(cx, |this, _| stale(this)).unwrap_or(true) {
                return;
            }
            let results = cx
                .background_spawn(async move {
                    paths
                        .into_iter()
                        .filter_map(|path| {
                            let Mark::Image { png, .. } =
                                thumbnail(Some(root.clone()), path.clone()).ok()?
                            else {
                                return None;
                            };
                            let data = STANDARD.decode(png).ok()?;
                            Some((path, Arc::new(Image::from_bytes(ImageFormat::Png, data))))
                        })
                        .collect::<Vec<_>>()
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                if !stale(this)
                    && let Some(active) = &mut this.preferences.project_icon
                {
                    if active.files.previews.len() > 60 {
                        active.files.previews.clear();
                    }
                    active.files.previews.extend(results);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn pick_file(&mut self, path: Option<PathBuf>, win: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.preferences.project_icon.as_mut() else {
            return;
        };
        if p.files.busy {
            return;
        }
        let Some(project) = icon_root(&self.state, p.id) else {
            return;
        };
        let field = p.search.clone();
        let root = path.is_some().then_some(project);
        let prompt = path.is_none().then(|| {
            cx.prompt_for_paths(PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: Some("Choose icon".into()),
            })
        });
        p.files.busy = true;
        cx.spawn_in(win, async move |weak, cx| {
            let selected = if let Some(prompt) = prompt {
                match prompt.await {
                    Ok(Ok(paths)) => Ok(paths.and_then(|v| v.into_iter().next())),
                    _ => Err(anyhow::anyhow!("System file picker unavailable.")),
                }
            } else {
                Ok(path)
            };
            let result = cx
                .background_spawn(
                    async move { selected?.map(|path| thumbnail(root, path)).transpose() },
                )
                .await;
            let _ = weak.update_in(cx, |this, w, cx| {
                if this.preferences.dialog != Some(Dialog::ProjectIcon) {
                    return;
                }
                let Some(active) = this
                    .preferences
                    .project_icon
                    .as_mut()
                    .filter(|p| p.search == field)
                else {
                    return;
                };
                active.files.busy = false;
                match result {
                    Ok(Some(mark)) => this.commit_mark(mark, w, cx),
                    Ok(None) => {}
                    Err(e) => active.files.status = Some(format!("Could not use image. {e}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn project_file_key(
        &mut self,
        key: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(p) = self.preferences.project_icon.as_mut() else {
            return false;
        };
        let files = p.matches(cx);
        let n = files.len();
        if n == 0 {
            return false;
        }
        match key {
            "down" | "up" => {
                p.files.cursor = (p.files.cursor + if key == "down" { 1 } else { n - 1 }) % n;
                p.scroll.scroll_to_item(p.files.cursor + 1);
                cx.notify();
            }
            "enter" => {
                if let Some(path) = files.get(p.files.cursor).copied().cloned() {
                    self.pick_file(Some(path), w, cx);
                }
            }
            _ => return false,
        }
        true
    }

    pub(super) fn project_file_dialog(
        &self,
        p: &IconPicker,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let entries = p.matches(cx);
        let mut list = col()
            .id("project-icon-images")
            .w_full()
            .min_h(px(104.))
            .max_h(px(320.))
            .overflow_y_scroll()
            .track_scroll(&p.scroll)
            .p(px(5.));
        if entries.is_empty() || p.files.status.is_some() {
            list = list.child(
                row()
                    .justify_center()
                    .flex_none()
                    .text_color(self.dim())
                    .h(px(64.))
                    .child(p.files.status.clone().unwrap_or_else(|| {
                        if p.search.read(cx).value().is_empty() {
                            "No image files found.".into()
                        } else {
                            "No matching image files.".into()
                        }
                    })),
            );
        }
        if !entries.is_empty() {
            list = list.child(
                small()
                    .h(px(24.))
                    .flex_none()
                    .px(px(10.))
                    .text_color(self.dim())
                    .child(self.project_name(Some(p.id))),
            );
        }
        for (i, path) in entries.into_iter().enumerate() {
            let selected = path.clone();
            let name = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            list = list.child(
                self.settings_click(format!("image-file-{i}"), cx, move |this, w, cx| {
                    this.pick_file(Some(selected.clone()), w, cx)
                })
                .justify_start()
                .h(px(52.))
                .px(px(10.))
                .gap(px(10.))
                .when(i == p.files.cursor, |s| s.bg(self.over()))
                .child(if let Some(image) = p.files.previews.get(path) {
                    div()
                        .size(px(32.))
                        .child(img(image.clone()).size(px(32.)).rounded(px(4.)))
                } else {
                    row().size(px(32.)).justify_center().child(icon("image"))
                })
                .child(
                    col()
                        .flex_1()
                        .min_w_0()
                        .child(div().truncate().child(name))
                        .child(
                            small()
                                .truncate()
                                .text_color(self.dim())
                                .child(path.display().to_string()),
                        ),
                ),
            );
        }
        self.project_icon_overlay(cx)
            .pt(window.viewport_size().height * 0.25)
            .child(
                col()
                    .id("project-icon-file-picker")
                    .w(px(576.))
                    .max_w_full()
                    .max_h_full()
                    .bg(self.bg())
                    .rounded(px(16.))
                    .border_1()
                    .border_color(self.settings_line())
                    .overflow_hidden()
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(
                        row()
                            .flex_none()
                            .h(px(48.))
                            .px(px(16.))
                            .child(icon("search"))
                            .child(
                                Input::new(&p.search)
                                    .appearance(false)
                                    .bordered(false)
                                    .flex_1(),
                            ),
                    )
                    .child(list)
                    .child(
                        row()
                            .h(px(44.))
                            .flex_none()
                            .border_t_1()
                            .border_color(self.settings_line())
                            .text_color(self.dim())
                            .text_size(px(12.))
                            .px(px(16.))
                            .child(
                                div()
                                    .truncate()
                                    .child("↑ ↓  Navigate     ↵  Select icon     Esc  Close"),
                            )
                            .child(spacer())
                            .child(
                                self.settings_click("external-project-icon", cx, |this, w, cx| {
                                    this.pick_file(None, w, cx)
                                })
                                .tab_index(0)
                                .child(
                                    if cfg!(target_os = "macos") {
                                        "Open in Finder"
                                    } else {
                                        "Open in Files"
                                    },
                                ),
                            ),
                    ),
            )
    }
}
