use super::*;
use anyhow::{Result, bail, ensure};
use sha2::{Digest, Sha256};
use std::{fs, io::Write as _, path::Path};

/// Keep pasted images alongside local application data so drafts and queued
/// messages can still refer to them when reopened. Never store audio or images
/// in the project's working tree.
pub(in crate::ui) fn save_image(base: &Path, image: &Image) -> Result<PathBuf> {
    store_image(base, image, false)
}

fn store_image(base: &Path, image: &Image, from_clipboard: bool) -> Result<PathBuf> {
    let extension = match image.format {
        ImageFormat::Png => "png",
        ImageFormat::Jpeg => "jpg",
        ImageFormat::Gif => "gif",
        ImageFormat::Webp => "webp",
        _ => bail!("Paste an image in PNG, JPEG, GIF or WebP format."),
    };
    ensure!(
        image.bytes.len() <= 32 * 1024 * 1024,
        "Pasted images can be up to 32 MiB."
    );
    let dir = base.join("attachments");
    let mut folder = fs::DirBuilder::new();
    let mut file = fs::OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
        folder.mode(0o700);
        file.mode(0o600);
    }
    folder.recursive(true).create(&dir)?;
    let dir = dir.canonicalize()?;
    // A pasted image keeps its identity across stashes and restarts. Check its
    // contents before reusing an existing file and never overwrite a mismatch.
    let path = if from_clipboard {
        let mut key = [0; 16];
        key.copy_from_slice(&Sha256::digest(&image.bytes)[..16]);
        let id = uuid::Builder::from_custom_bytes(key).into_uuid();
        let path = dir.join(format!("{id}.{extension}"));
        if let Ok(metadata) = fs::symlink_metadata(&path) {
            if metadata.is_file()
                && metadata.len() == image.bytes.len() as u64
                && fs::read(&path)? == image.bytes
            {
                return Ok(path);
            }
            dir.join(format!("{}.{extension}", Id::new_v4()))
        } else {
            path
        }
    } else {
        dir.join(format!("{}.{extension}", Id::new_v4()))
    };
    let mut out = file.write(true).create_new(true).open(&path)?;
    if let Err(e) = out.write_all(&image.bytes) {
        let _ = fs::remove_file(&path);
        return Err(e.into());
    }
    Ok(path)
}

impl Workspace {
    pub(in crate::ui) fn paste_files(
        weak: &WeakEntity<Self>,
        owner: Id,
        item: &ClipboardItem,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        if !item.entries().iter().any(|entry| {
            matches!(
                entry,
                ClipboardEntry::ExternalPaths(_) | ClipboardEntry::Image(_)
            )
        }) {
            if let Some(text) = item.text()
                && Self::fold_large_paste(weak, owner, text, window, cx)
            {
                return true;
            }
            let Some(view) = weak.upgrade() else {
                return false;
            };
            let view = view.read(cx);
            let Some((_, _, input)) = view.reply_context(owner) else {
                return false;
            };
            return super::rich::paste(
                &input.clone(),
                item,
                super::thread::pasted(item, view, cx),
                view.pref_on("rich-text", true),
                window,
                cx,
            );
        }
        let item = item.clone();
        let weak = weak.clone();
        // Let the active textarea release its edit borrow before saving the draft.
        window.defer(cx, move |window, cx| {
            let _ = weak.update(cx, |this, cx| {
                this.paste_attachment(owner, item, window, cx)
            });
        });
        true
    }

    fn paste_attachment(
        &mut self,
        owner: Id,
        item: ClipboardItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(root) = self.client.recovery_dir.parent().map(Path::to_owned) else {
            return;
        };
        for entry in item.into_entries() {
            match entry {
                ClipboardEntry::ExternalPaths(files) => {
                    self.attach_desktop_files(owner, files.paths().to_owned(), window, cx);
                }
                ClipboardEntry::Image(image)
                    if self.client.remote || self.answer_drafts.contains_key(&owner) =>
                {
                    self.attach_clipboard_image(owner, image, window, cx);
                }
                ClipboardEntry::Image(image) => {
                    if self.attachments.get(&owner).is_some_and(|a| a.len() >= 100) {
                        self.toast = Some("Attach up to 100 files per prompt.".into());
                        break;
                    }
                    match store_image(&root, &image, true) {
                        Ok(path)
                            if self
                                .attachments
                                .get(&owner)
                                .is_some_and(|a| a.contains(&path)) =>
                        {
                            continue;
                        }
                        Ok(path) => {
                            self.insert_image_link(owner, &path, window, cx);
                            self.add_file(owner, path, cx);
                        }
                        Err(e) => self.toast = Some(format!("Could not paste image. {e}")),
                    }
                }
                _ => {}
            }
        }
        cx.notify();
    }
}
