use super::*;
use ::image::{
    AnimationDecoder as _, DynamicImage, ImageDecoder, ImageFormat as ImgFormat, ImageReader,
    Limits, codecs, imageops::FilterType, metadata::Orientation,
};
use kit::component::input::InlineTokenContext;
use std::{
    fs,
    io::{BufReader, Cursor, Write as _},
    path::Path,
};

const MAX_IMAGE_EDGE: u32 = 2000;
const MAX_IMAGE_BYTES: u64 = 10 * 1024 * 1024;
const MAX_DECODE_SOURCE_BYTES: u64 = 50 * 1024 * 1024;
const MAX_DECODE_PIXELS: u64 = 64_000_000;

fn image_format_for_extension(path: &Path) -> Option<ImgFormat> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "png" => Some(ImgFormat::Png),
        "jpg" | "jpeg" => Some(ImgFormat::Jpeg),
        "webp" => Some(ImgFormat::WebP),
        "gif" => Some(ImgFormat::Gif),
        _ => None,
    }
}

fn extension_for_format(format: ImgFormat) -> &'static str {
    match format {
        ImgFormat::Jpeg => "jpg",
        ImgFormat::WebP => "webp",
        ImgFormat::Gif => "gif",
        _ => "png",
    }
}

fn is_animated_gif(path: &Path) -> bool {
    let Ok(file) = fs::File::open(path) else {
        return false;
    };
    let Ok(decoder) = codecs::gif::GifDecoder::new(BufReader::new(file)) else {
        return false;
    };
    let mut frames = decoder.into_frames();
    frames.next().is_some() && frames.next().is_some()
}

fn encode_with_format(
    image: &DynamicImage,
    format: ImgFormat,
    jpeg_quality: u8,
) -> anyhow::Result<Vec<u8>> {
    let mut out = Vec::new();
    match format {
        ImgFormat::Jpeg => {
            let rgb = image.to_rgb8();
            let mut encoder = codecs::jpeg::JpegEncoder::new_with_quality(&mut out, jpeg_quality);
            encoder.encode_image(&rgb)?;
        }
        ImgFormat::Png => {
            image.write_to(&mut Cursor::new(&mut out), ImgFormat::Png)?;
        }
        ImgFormat::WebP => {
            image.write_to(&mut Cursor::new(&mut out), ImgFormat::WebP)?;
        }
        ImgFormat::Gif => {
            image.write_to(&mut Cursor::new(&mut out), ImgFormat::Gif)?;
        }
        _ => {
            image.write_to(&mut Cursor::new(&mut out), ImgFormat::Png)?;
        }
    }
    Ok(out)
}

fn encode_within_cap(
    mut image: DynamicImage,
    preferred: ImgFormat,
    keep_format: bool,
) -> anyhow::Result<(Vec<u8>, ImgFormat)> {
    let mut format = preferred;
    let qualities: &[u8] = if format == ImgFormat::Jpeg {
        &[88, 80, 72]
    } else {
        &[88]
    };
    for &q in qualities {
        let bytes = encode_with_format(&image, format, q)?;
        if bytes.len() as u64 <= MAX_IMAGE_BYTES {
            return Ok((bytes, format));
        }
    }
    if !keep_format && format != ImgFormat::Jpeg {
        format = ImgFormat::Jpeg;
        for &q in &[88, 80, 72] {
            let bytes = encode_with_format(&image, format, q)?;
            if bytes.len() as u64 <= MAX_IMAGE_BYTES {
                return Ok((bytes, format));
            }
        }
    }
    for scale in [0.75_f32, 0.55_f32] {
        let next_w = ((image.width() as f32) * scale).round().max(1.) as u32;
        let next_h = ((image.height() as f32) * scale).round().max(1.) as u32;
        image = image.resize(next_w, next_h, FilterType::Lanczos3);
        let bytes = encode_with_format(&image, format, 72)?;
        if bytes.len() as u64 <= MAX_IMAGE_BYTES {
            return Ok((bytes, format));
        }
    }
    anyhow::bail!("Image still exceeds the 10 MB limit after resizing.")
}

// Never resize a file on a remote path. Prepare bytes explicitly selected
// on the desktop before they leave the machine.
pub(super) fn prepare_upload(
    name: String,
    bytes: Vec<u8>,
    resize: bool,
) -> anyhow::Result<(String, Vec<u8>)> {
    use anyhow::ensure;
    ensure!(
        bytes.len() as u64 <= MAX_DECODE_SOURCE_BYTES,
        "Image is too large to resize."
    );
    let format = ::image::guess_format(&bytes)?;
    ensure!(
        image_format_for_extension(Path::new(&name)) == Some(format),
        "Image data does not match the file extension."
    );
    let mut reader = ImageReader::with_format(Cursor::new(&bytes), format);
    reader.limits(decode_limits());
    let mut decoder = reader.into_decoder()?;
    let (w, h) = decoder.dimensions();
    let within_limit = bytes.len() as u64 <= MAX_IMAGE_BYTES;
    if !resize || w.max(h) <= MAX_IMAGE_EDGE && within_limit {
        ensure!(
            within_limit,
            "Image exceeds 10 MB. Enable Resize image attachments to scale it automatically."
        );
        drop(decoder);
        return Ok((name, bytes));
    }
    ensure!(
        u64::from(w) * u64::from(h) <= MAX_DECODE_PIXELS,
        "Image resolution is too large."
    );
    if format == ImgFormat::Gif {
        let mut gif = codecs::gif::GifDecoder::new(Cursor::new(&bytes))?;
        gif.set_limits(decode_limits())?;
        if gif.into_frames().nth(1).is_some() {
            ensure!(within_limit, "Animated GIF exceeds 10 MB.");
            drop(decoder);
            return Ok((name, bytes));
        }
    }
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    if image.width().max(image.height()) > MAX_IMAGE_EDGE {
        image = image.resize(MAX_IMAGE_EDGE, MAX_IMAGE_EDGE, FilterType::Lanczos3);
    }
    let (bytes, format) = encode_within_cap(image, format, false)?;
    let name = Path::new(&name).with_extension(extension_for_format(format));
    Ok((name.to_string_lossy().into_owned(), bytes))
}

fn decode_limits() -> Limits {
    let mut limits = Limits::default();
    limits.max_image_width = Some(16384);
    limits.max_image_height = Some(16384);
    limits.max_alloc = Some(256 * 1024 * 1024);
    limits
}

pub(super) fn preview_image(bytes: &[u8]) -> anyhow::Result<Image> {
    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    reader.limits(decode_limits());
    let mut decoder = reader.into_decoder()?;
    let (w, h) = decoder.dimensions();
    anyhow::ensure!(
        u64::from(w) * u64::from(h) <= MAX_DECODE_PIXELS,
        "Image resolution is too large."
    );
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    if image.width().max(image.height()) > MAX_IMAGE_EDGE {
        image = image.resize(MAX_IMAGE_EDGE, MAX_IMAGE_EDGE, FilterType::Triangle);
    }
    Ok(Image::from_bytes(
        ImageFormat::Png,
        encode_with_format(&image, ImgFormat::Png, 88)?,
    ))
}

fn ensure_attachments_dir(root: &Path) -> anyhow::Result<PathBuf> {
    let dir = root.join("attachments");
    let mut folder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        folder.mode(0o700);
    }
    folder.recursive(true).create(&dir)?;
    Ok(dir.canonicalize()?)
}

fn write_atomic(dir: &Path, target: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    let tmp = dir.join(format!(".resize-{}.tmp", Id::new_v4()));
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        opts.mode(0o600);
    }
    let result = (|| -> anyhow::Result<()> {
        let mut file = opts.open(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::rename(&tmp, target)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

pub(in crate::ui) struct ImageRemoval {
    owner: Id,
    path: PathBuf,
    focused: Option<bool>,
}

fn image_id(path: &Path) -> Option<Id> {
    path.file_stem()?.to_str()?.parse().ok()
}

fn link(path: &Path) -> Option<String> {
    let id = image_id(path)?;
    let name = format!("image.{}", path.extension()?.to_str()?);
    Some(format!("![{name}](g3-context://v1/image/image_{id})"))
}

fn token_id(token: &str) -> Option<Id> {
    token.strip_prefix("image:")?.parse().ok()
}

fn size_label(path: Option<&PathBuf>) -> Option<String> {
    let bytes = path?.metadata().ok()?.len();
    Some(if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{} KB", bytes.div_ceil(1024))
    } else {
        format!("{:.1} MB", bytes as f64 / 1048576.)
    })
}

impl Workspace {
    // Resolve only files already attached to this draft. The pasted text
    // alone must never cause a read or a new attachment.
    pub(in crate::ui) fn image_paths(&self, files: &[PathBuf]) -> HashMap<Id, PathBuf> {
        files
            .iter()
            .filter_map(|path| {
                let id = image_id(path)?;
                self.image_attachment(path).then(|| (id, path.clone()))
            })
            .collect()
    }

    pub(in crate::ui) fn image_token(
        token: &InlineTokenContext,
        images: &HashMap<Id, PathBuf>,
        cx: &App,
    ) -> Option<Div> {
        let id = token_id(token.token().id())?;
        let file = images.get(&id);
        let label = token.token().label().clone();
        let hint = size_label(file)
            .map(|size| format!("{label}\n{size}"))
            .unwrap_or_else(|| {
                "This context is no longer available. Remove it or attach it again.".into()
            });
        let chip = Self::inline_image(file, label, cx)
            .id(("inline-image", token.range().start))
            .h(px(17.))
            .max_w(token.available_width())
            .when(file.is_some(), |s| s.hover(|style| style.underline()))
            .when(token.is_selected(), |s| {
                s.relative().underline().child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(px(4.))
                        .border_2()
                        .border_color(rgb(0x1967f9)),
                )
            });
        Some(
            row()
                .h(token.line_height())
                .max_w(token.available_width())
                .child(chat::action_hint(chip, hint)),
        )
    }

    pub(in crate::ui) fn inline_image(path: Option<&PathBuf>, name: SharedString, cx: &App) -> Div {
        let dark = Theme::global(cx).is_dark();
        let mut chip =
            row()
                .min_w_0()
                .gap(px(3.))
                .text_color(rgb(if dark { 0x00bfff } else { 0x00609f }));
        if let Some(path) = path {
            chip = chip.cursor_pointer().child(
                img(path.clone())
                    .size(px(14.))
                    .rounded(px(3.))
                    .object_fit(ObjectFit::Cover),
            );
        } else {
            chip = chip
                .text_color(Theme::global(cx).foreground)
                .child(icon("circle-dashed").size(px(14.)));
        }
        chip.child(div().min_w_0().truncate().child(name))
            .when_some(size_label(path), |s, size| {
                s.child(div().ml(px(2.)).text_size(px(10.)).child(size))
            })
    }

    pub(in crate::ui) fn open_image_token(
        &mut self,
        owner: Id,
        token: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(id) = token_id(token) else {
            return false;
        };
        if let Some(path) = self
            .attachments
            .get(&owner)
            .and_then(|files| self.image_paths(files).remove(&id))
        {
            self.open_image(path, Some(owner), window, cx);
        }
        true
    }

    fn process_image_attachment(&self, path: &Path, in_place: bool) -> Result<PathBuf, String> {
        if !self.image_attachment(path) {
            return Ok(path.to_path_buf());
        }
        let Ok(meta) = fs::metadata(path) else {
            return Ok(path.to_path_buf());
        };
        let len = meta.len();
        if !self.pref_on("resize-image-attachments", true) {
            if len > MAX_IMAGE_BYTES {
                return Err(
                    "Image exceeds the 10 MB limit. Turn on \"Resize image attachments\" in Settings to scale it automatically."
                        .into(),
                );
            }
            return Ok(path.to_path_buf());
        }
        if len > MAX_DECODE_SOURCE_BYTES {
            return Err("Image is too large to resize (over 50 MB).".into());
        }
        let Ok(reader) = ImageReader::open(path) else {
            return Ok(path.to_path_buf());
        };
        let Ok(mut reader) = reader.with_guessed_format() else {
            return Ok(path.to_path_buf());
        };
        let Some(detected_format) = reader.format().or_else(|| image_format_for_extension(path))
        else {
            return Ok(path.to_path_buf());
        };
        reader.limits(decode_limits());
        let Ok(mut decoder) = reader.into_decoder() else {
            return Ok(path.to_path_buf());
        };
        let (w, h) = decoder.dimensions();
        if w.max(h) <= MAX_IMAGE_EDGE && len <= MAX_IMAGE_BYTES {
            return Ok(path.to_path_buf());
        }
        if detected_format == ImgFormat::Gif && is_animated_gif(path) {
            if len <= MAX_IMAGE_BYTES {
                return Ok(path.to_path_buf());
            }
            return Err("Animated GIF exceeds the 10 MB limit.".into());
        }
        if u64::from(w) * u64::from(h) > MAX_DECODE_PIXELS {
            return Err("Image resolution is too large to resize.".into());
        }
        let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
        let mut decoded = DynamicImage::from_decoder(decoder)
            .map_err(|e| format!("Could not decode image attachment: {e}"))?;
        decoded.apply_orientation(orientation);
        if decoded.width().max(decoded.height()) > MAX_IMAGE_EDGE {
            decoded = decoded.resize(MAX_IMAGE_EDGE, MAX_IMAGE_EDGE, FilterType::Lanczos3);
        }
        let Some(root) = self.client.recovery_dir.parent() else {
            return Ok(path.to_path_buf());
        };
        let dir = ensure_attachments_dir(root)
            .map_err(|e| format!("Could not prepare attachment directory: {e}"))?;
        let can_replace = in_place
            && path
                .parent()
                .and_then(|p| p.canonicalize().ok())
                .is_some_and(|p| p == dir);
        let target_format = if can_replace {
            image_format_for_extension(path).unwrap_or(detected_format)
        } else {
            detected_format
        };
        let (bytes, out_format) =
            encode_within_cap(decoded, target_format, can_replace).map_err(|e| e.to_string())?;
        if can_replace {
            write_atomic(&dir, path, &bytes)
                .map_err(|e| format!("Could not save resized image: {e}"))?;
            Ok(path.to_path_buf())
        } else {
            let out = dir.join(format!(
                "{}.{}",
                Id::new_v4(),
                extension_for_format(out_format)
            ));
            write_atomic(&dir, &out, &bytes)
                .map_err(|e| format!("Could not save resized image: {e}"))?;
            Ok(out)
        }
    }

    pub(in crate::ui) fn prepare_image_attachment(&self, path: PathBuf) -> Result<PathBuf, String> {
        self.process_image_attachment(&path, false)
    }

    pub(in crate::ui) fn prepare_image_attachments(
        &self,
        files: Vec<PathBuf>,
    ) -> Result<Vec<PathBuf>, String> {
        files
            .into_iter()
            .map(|path| self.prepare_image_attachment(path))
            .collect()
    }

    pub(super) fn insert_image_link(
        &mut self,
        owner: Id,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Err(error) = self.process_image_attachment(path, true) {
            self.toast = Some(error);
        }
        let Some(text) = link(path) else { return };
        let Some((_, _, input)) = self.reply_context(owner) else {
            return;
        };
        let input = input.clone();
        let body = input.read(cx).value();
        if body.trim().is_empty() {
            return;
        }
        let range = input.read(cx).selected_range();
        let mut updated = body.to_string();
        let space = if range.start > 0 && !body[..range.start].ends_with(char::is_whitespace) {
            " "
        } else {
            ""
        };
        let replacement = format!("{space}{text} ");
        let end = range.start + replacement.len();
        updated.replace_range(range, &replacement);
        self.update_image_draft(owner, input, updated, end, window, cx);
    }

    fn update_image_draft(
        &mut self,
        owner: Id,
        input: Entity<TextareaState>,
        body: String,
        cursor: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = self.reply_prompt(owner, &body);
        input.update(cx, |state, cx| {
            let content = self.draft_content(body);
            state.replace_all(content.text().clone(), window, cx);
            state.set_selected_range(cursor..cursor, cx);
            let _ = state.set_tokens(content, cx);
        });
        if input == self.composer {
            self.sync_composer_text_state(cx);
        }
        if self.queue.input(owner).is_none() {
            self.drafts.insert(owner, LocalDraft { text, saving: None });
        }
    }

    pub(in crate::ui) fn update_image_links(
        &mut self,
        owner: Id,
        old: &Path,
        new: Option<&Path>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = image_id(old) else { return };
        let Some((_, _, input)) = self.reply_context(owner) else {
            return;
        };
        let input = input.clone();
        let mut body = input.read(cx).value().to_string();
        let links: Vec<_> = api::message_links(&body)
            .into_iter()
            .filter(|(_, link)| matches!(link, MessageLink::Image(target, _) if *target == id))
            .map(|(range, _)| range)
            .collect();
        if links.is_empty() {
            return;
        }
        let replacement = new.and_then(link).unwrap_or_default();
        let mut cursor = body.len();
        for mut range in links.into_iter().rev() {
            if new.is_none() {
                if body[range.end..].starts_with(' ') {
                    range.end += 1;
                } else if body[..range.start].ends_with(' ') {
                    range.start -= 1;
                }
            }
            cursor = range.start + replacement.len();
            body.replace_range(range, &replacement);
        }
        if new.is_none() && cursor >= body.len() {
            body.truncate(body.trim_end().len());
            cursor = body.len();
        }
        self.update_image_draft(owner, input, body, cursor, window, cx);
    }

    pub(in crate::ui) fn detach_file(
        &mut self,
        owner: Id,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(draft) = self.answer_drafts.get(&owner) {
            if draft.sending.is_none() {
                if let Some(files) = self.attachments.get_mut(&owner) {
                    files.retain(|file| file != &path);
                }
                draft.input.update(cx, |input, cx| input.focus(window, cx));
                cx.notify();
            }
            return;
        }
        // Removing an existing queued attachment only edits the local copy.
        // Undo or Cancel can restore the saved attachment.
        if !self.queue.has_saved_attachment(owner, &path)
            && let Some(id) = image_id(&path)
            && let Some((_, _, input)) = self.reply_context(owner)
            && api::message_links(&input.read(cx).value())
                .into_iter()
                .any(|(_, link)| matches!(link, MessageLink::Image(target, _) if target == id))
        {
            self.removing_image = Some(ImageRemoval {
                owner,
                path,
                focused: None,
            });
            self.focus.focus(window, cx);
            cx.notify();
            return;
        }
        self.remove_attachment(owner, path, window, cx);
    }

    fn remove_attachment(
        &mut self,
        owner: Id,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(files) = self.attachments.get_mut(&owner)
            && let Some(index) = files.iter().position(|p| *p == path)
        {
            files.remove(index);
            self.update_image_links(owner, &path, None, window, cx);
            self.files_changed(owner, cx);
            // Removing the focused thumbnail must not collapse the phone
            // composer and hide the remaining attachments.
            if self
                .selected
                .is_some_and(|id| self.queue_owner(id) == owner)
            {
                self.focus_composer(window, cx);
            } else if self.selected != Some(owner) {
                self.focus_side(owner, window, cx);
            }
        }
        cx.notify();
    }

    fn finish_image_removal(&mut self, accept: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ImageRemoval { owner, path, .. }) = self.removing_image.take() else {
            return;
        };
        if accept {
            self.remove_attachment(owner, path, window, cx);
        }
        if !self.focus_side(owner, window, cx) {
            self.focus_composer(window, cx);
        }
        cx.notify();
    }

    pub(in crate::ui) fn remove_image_key(
        &mut self,
        k: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(removal) = self.removing_image.as_mut() else {
            return;
        };
        match k.key.as_str() {
            "escape" => self.finish_image_removal(false, window, cx),
            "tab" => {
                removal.focused = Some(!removal.focused.unwrap_or(false));
                cx.notify();
            }
            "left" | "right" => {
                removal.focused.get_or_insert(false);
                cx.notify();
            }
            "space" | "enter" => {
                let accept = removal.focused.unwrap_or(false);
                self.finish_image_removal(accept, window, cx);
            }
            _ => {}
        }
    }

    pub(in crate::ui) fn remove_image_dialog(&self, cx: &Context<Self>) -> Option<Div> {
        let removal = self.removing_image.as_ref()?;
        let name = format!("image.{}", removal.path.extension()?.to_str()?);
        let button = |accept: bool| {
            let label = if accept { "Confirm" } else { "Cancel" };
            row()
                .id(("remove-image", accept as usize))
                .aria_label(label)
                .cursor_pointer()
                .px(px(11.))
                .h(px(32.))
                .rounded(px(8.))
                .font_weight(weight())
                .border_1()
                .border_color(self.fg().opacity(0.14))
                .when(accept, |s| s.bg(rgb(0xff4149)).text_color(rgb(0xffffff)))
                .when(!accept, |s| s.bg(self.surface()))
                .when(removal.focused == Some(accept), |s| {
                    s.relative().child(
                        div()
                            .absolute()
                            .inset_0()
                            .rounded(px(7.))
                            .border_2()
                            .border_color(self.scheme_color("accent", rgb(0x346bf1))),
                    )
                })
                .hover(|s| s.opacity(0.84))
                .child(label)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.finish_image_removal(accept, window, cx)
                }))
        };
        Some(col().absolute().inset_0().occlude().items_center().justify_center()
            .bg(self.dialog_tint(false, 0x000000c0))
            .child(col().relative().w(px(512.)).max_w(relative(0.95)).rounded(px(16.)).border_1()
                .border_color(self.edge()).bg(self.bg()).overflow_hidden()
                .child(col().p(px(24.)).gap(px(8.))
                    .child(title(format!("Remove {name} from the message?")).text_size(px(20.)).line_height(px(28.)))
                    .child(div().text_color(self.dim()).child("It is referenced in your text; removing it also removes every reference.")))
                .child(row().justify_end().gap(px(8.)).py(px(16.)).px(px(24.)).bg(rgba(0x8888880b))
                    .border_t_1().border_color(self.edge()).child(button(false)).child(button(true)))))
    }
}
