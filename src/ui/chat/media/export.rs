//! Desktop image menu actions use the local image already attached or displayed.
use super::*;
use anyhow::{Result, ensure};
use image::ImageDecoder;
use std::io::{Cursor, Read};

fn read_image(
    path: PathBuf,
    root: PathBuf,
    destination: Option<PathBuf>,
    thumbnail: bool,
) -> Result<Option<Image>> {
    let file = path.canonicalize()?;
    ensure!(
        file.starts_with(root.canonicalize()?) && file.is_file(),
        "Image is outside the attachment or project folder"
    );
    const LIMIT: u64 = 32 * 1024 * 1024;
    let mut bytes = Vec::new();
    std::fs::File::open(file)?
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= LIMIT, "Image exceeds 32 MiB");
    let format = image::guess_format(&bytes)?;
    ensure!(
        matches!(
            format,
            image::ImageFormat::Png
                | image::ImageFormat::Jpeg
                | image::ImageFormat::Gif
                | image::ImageFormat::WebP
        ),
        "Unsupported image format"
    );
    if let Some(destination) = destination {
        Workspace::save_download(&destination, bytes.as_slice())?;
        return Ok(None);
    }
    // X11 clients request image/png regardless of the original format.
    if thumbnail || format != image::ImageFormat::Png {
        let mut reader = image::ImageReader::with_format(Cursor::new(bytes), format);
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(8192);
        limits.max_image_height = Some(8192);
        limits.max_alloc = Some(256 * 1024 * 1024);
        reader.limits(limits);
        let mut decoder = reader.into_decoder()?;
        let (w, h) = decoder.dimensions();
        ensure!(
            u64::from(w) * u64::from(h) <= 32_000_000,
            "Image is too large to copy"
        );
        let orientation = decoder.orientation()?;
        let mut image = image::DynamicImage::from_decoder(decoder)?;
        image.apply_orientation(orientation);
        if thumbnail {
            let edge = w.min(h).min(256);
            image = image.resize_to_fill(edge, edge, image::imageops::FilterType::Triangle);
        }
        let mut png = Cursor::new(Vec::new());
        image.write_to(&mut png, image::ImageFormat::Png)?;
        bytes = png.into_inner();
    }
    Ok(Some(Image::from_bytes(ImageFormat::Png, bytes)))
}

impl Workspace {
    // Use only for paths accepted by the desktop Save dialog, which asks
    // before replacing a file. Stage the contents beside the destination so
    // a failed read or write leaves the original intact.
    pub(in crate::ui) fn save_download(
        destination: &Path,
        mut input: impl Read,
    ) -> std::io::Result<()> {
        let parent = destination
            .parent()
            .ok_or_else(|| std::io::Error::other("Missing destination folder"))?;
        let mut output = tempfile::NamedTempFile::new_in(parent)?;
        std::io::copy(&mut input, &mut output)?;
        output.persist(destination)?;
        Ok(())
    }

    pub(in crate::ui) fn export_chat_image(
        &mut self,
        path: PathBuf,
        save: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let thumbnail = self.media.is_none();
        let current = self.media.as_ref().map_or_else(
            || self.attachments.values().any(|files| files.contains(&path)),
            |m| m.path == path,
        );
        if self.client.remote || !current {
            return;
        }
        let Some(thread) = self.current() else {
            return;
        };
        let attachments = self
            .client
            .recovery_dir
            .parent()
            .map(|p| p.join("attachments"));
        let (root, name) = if let Some(root) = attachments.filter(|root| path.starts_with(root)) {
            (
                root,
                format!(
                    "image.{}",
                    path.extension().unwrap_or_default().to_string_lossy()
                ),
            )
        } else {
            (
                thread.cwd.clone(),
                path.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
            )
        };
        let picker = save.then(|| {
            let home = std::env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_default();
            cx.prompt_for_new_path(&home, Some(&name))
        });
        cx.spawn_in(window, async move |weak, cx| {
            let destination = match picker {
                Some(picker) => match picker.await {
                    Ok(Ok(Some(path))) => Some(path),
                    Ok(Ok(None)) => return,
                    _ => {
                        let _ = weak.update(cx, |this, cx| {
                            this.toast = Some("File picker unavailable".into());
                            cx.notify();
                        });
                        return;
                    }
                },
                None => None,
            };
            let result = cx
                .background_executor()
                .spawn(async move { read_image(path, root, destination, thumbnail) })
                .await;
            let _ = weak.update(cx, |this, cx| {
                let result = result.and_then(|image| {
                    if let Some(image) = image {
                        let item = ClipboardItem::new_image(&image);
                        #[cfg(target_os = "linux")]
                        reply::table::publish_png(&item)?;
                        #[cfg(not(target_os = "linux"))]
                        cx.write_to_clipboard(item);
                    }
                    Ok(())
                });
                if let Err(error) = result {
                    this.toast = Some(format!("Cannot export image. {error}"));
                    cx.notify();
                }
            });
        })
        .detach();
    }
}
