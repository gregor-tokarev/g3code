//! Upload only files chosen on this desktop. A remote path typed in the
//! composer must never cause a local file read.
use super::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use std::{collections::VecDeque, io::Read, ops::Range};

const FOLD_BYTES: usize = 32 * 1024;
const ATTACHING: &str = "Attaching files…";

#[derive(Clone, PartialEq)]
struct Insertion {
    before: SharedString,
    range: Range<usize>,
}

impl Insertion {
    fn capture(input: &TextareaState) -> Self {
        Self {
            before: input.value(),
            range: input.selected_range(),
        }
    }

    fn fits(&self, text: &str) -> bool {
        fits_draft(&self.before, &self.range, text)
    }
}

enum Source {
    Paste(String),
    Picked(PathBuf),
    Clipboard(Image),
}

impl Source {
    fn buffered(&self) -> usize {
        match self {
            Self::Paste(text) => text.len(),
            Self::Clipboard(image) => image.bytes.len(),
            Self::Picked(_) => 0,
        }
    }
}

struct Pending {
    insertion: Insertion,
    source: Source,
}

#[derive(Default)]
pub(super) struct UploadQueue {
    queued: VecDeque<Pending>,
    current: Option<Progress>,
    bytes: usize,
    count: usize,
}

fn next_name(files: &[PathBuf]) -> Option<String> {
    (1..=100)
        .map(|n| {
            if n == 1 {
                "pasted-text.txt".to_owned()
            } else {
                format!("pasted-text-{n}.txt")
            }
        })
        .find(|name| {
            !files.iter().any(|file| {
                file.file_name()
                    .and_then(|s| s.to_str())
                    .is_some_and(|v| v.eq_ignore_ascii_case(name))
            })
        })
}

impl Workspace {
    pub(in crate::ui) fn can_upload_files(&self) -> bool {
        self.writable_host()
            && self.state.file_uploads
            && self
                .state
                .client_scopes
                .as_ref()
                .is_none_or(|s| s.contains(&Scope::Write))
    }

    fn upload_room(&self, owner: Id, count: usize, bytes: usize) -> bool {
        let queue = self.attachment_transfers.uploads.get(&owner);
        !self.attachment_transfers.importing.contains(&owner)
            && queue.map_or(0, |q| q.bytes) + bytes <= MAX_UPLOAD_BYTES
            && queue.map_or(0, |q| q.count)
                + count
                + self.attachments.get(&owner).map_or(0, Vec::len)
                <= self.file_limit_for(owner)
    }

    pub(in crate::ui::composer) fn fold_large_paste(
        weak: &WeakEntity<Self>,
        owner: Id,
        text: String,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let Some(workspace) = weak.upgrade() else {
            return false;
        };
        let ws = workspace.read(cx);
        if ws.answer_drafts.contains_key(&owner) {
            return false;
        }
        let Some((_, _, input)) = ws.reply_context(owner) else {
            return false;
        };
        let editor = input.read(cx);
        if text.is_empty()
            || !editor.focus_handle(cx).is_focused(window)
            || !editor.is_editable()
            || editor.is_composing()
            || editor.selections().len() != 1
        {
            return false;
        }
        let insertion = Insertion::capture(editor);
        if text.len() < FOLD_BYTES && insertion.fits(&text) {
            return false;
        }
        let target = Target {
            owner,
            thread: ws.queue.thread(owner).unwrap_or(owner),
            question: None,
            input: input.entity_id(),
        };
        let available =
            ws.can_upload_files() && ws.upload_room(owner, 1, text.len()) && target.active(ws, cx);
        if !available && insertion.fits(&text) {
            return false;
        }
        let weak = weak.clone();
        window.defer(cx, move |window,cx|{
            let _=weak.update(cx,|ws,cx|{
                if !available {
                    ws.toast=Some(if text.len()>MAX_UPLOAD_BYTES {
                        "Pasted text is too large to attach. Paste up to 50 MiB at a time."
                    } else {"Pasted text is too large for this message. Remove some text or an attachment and paste again."}.into());
                    cx.notify();
                } else if target.active(ws,cx) {
                    ws.enqueue_upload(target,Pending{insertion,source:Source::Paste(text)},window,cx);
                }
            });
        });
        true
    }

    pub(in crate::ui) fn attach_desktop_files(
        &mut self,
        owner: Id,
        files: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.upload_room(owner, files.len(), 0) {
            self.toast=Some("Wait for uploads to finish or remove an attachment. A prompt can have up to 100 files.".into());
            cx.notify();
            return;
        }
        for path in files {
            // Process local path references alongside the uploads. A fast
            // reference must not jump ahead of a slower file in a multi-pick.
            self.start_upload(owner, Source::Picked(path), window, cx);
        }
        cx.notify();
    }

    pub(in crate::ui::composer) fn attach_clipboard_image(
        &mut self,
        owner: Id,
        image: Image,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_upload(owner, Source::Clipboard(image), window, cx);
    }

    fn start_upload(
        &mut self,
        owner: Id,
        source: Source,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((_, _, input)) = self.reply_context(owner) else {
            return;
        };
        let target = Target {
            owner,
            thread: self.draft_thread(owner),
            question: self.answer_drafts.contains_key(&owner).then_some(owner),
            input: input.entity_id(),
        };
        if !target.active(self, cx)
            || !(self.can_upload_files()
                || !self.client.remote && matches!(source, Source::Picked(_)))
        {
            self.toast = Some(
                "This machine cannot receive uploads. Choose a file already on the server.".into(),
            );
            cx.notify();
            return;
        }
        let editor = input.read(cx);
        let insertion = Insertion::capture(editor);
        editor.focus_handle(cx).focus(window, cx);
        self.enqueue_upload(target, Pending { insertion, source }, window, cx);
    }

    fn enqueue_upload(
        &mut self,
        target: Target,
        item: Pending,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let owner = target.owner;
        if !self.upload_room(owner, 1, item.source.buffered()) {
            self.toast =
                Some("Wait for the current attachment or reduce the size of this paste.".into());
            cx.notify();
            return;
        }
        let queue = self.attachment_transfers.uploads.entry(owner).or_default();
        queue.count += 1;
        queue.bytes += item.source.buffered();
        queue.queued.push_back(item);
        if queue.count > 1 {
            return;
        }
        if self.toast.as_deref() == Some("Upload cancelled.") {
            self.toast = None;
        }
        let options = Options {
            local: !self.client.remote && target.question.is_none(),
            staging: self.can_upload_files(),
            resize: self.pref_on("resize-image-attachments", true),
            limit: self.direct_file_limit(),
        };
        cx.notify();
        cx.spawn_in(window,async move |view,cx|{
            // Serial uploads bound memory and preserve selection order across slow connections.
            while let Ok(Some((pending,name)))=view.update(cx,|ws,cx|{
                if !target.active(ws,cx) {return None;}
                let name=next_name(ws.attachments.get(&owner).map_or(&[],Vec::as_slice))?;
                Some((ws.attachment_transfers.uploads.get_mut(&owner)?.queued.pop_front()?,name))
            }) {
                let Pending{insertion,source}=pending;
                let buffered=source.buffered();
                let paste=matches!(source,Source::Paste(_));
                let prepared=match source {
                    Source::Paste(text)=>Ok(Prepared::Upload(name.clone(),Payload::Paste(std::sync::Arc::new(text)))),
                    other=>cx.background_executor().spawn(async move {prepare(other,options)}).await,
                };
                let mut fallback=None;
                let result=match prepared {
                    Ok(Prepared::Upload(name,mut data))=>{
                        if let Payload::Paste(text)=&data {fallback=Some(text.clone());}
                        let result=upload(&view,target,&name,&mut data,cx).await;
                        result.map(|path|Picked{path,folder:false,inline:true,local:false})
                    }
                    Ok(Prepared::InPlace(picked))=>Ok(picked),
                    Err(e)=>Err(e),
                };
                let _=view.update_in(cx,|ws,window,cx|{
                    if !target.active(ws,cx){return;}
                    let Some((_,_,input))=ws.reply_context(owner) else{return;};
                    let input=input.clone();
                    let editor=input.read(cx);
                    let unchanged=editor.is_editable() && !editor.is_composing()
                        && editor.focus_handle(cx).is_focused(window)
                        && editor.selections().len()==1 && Insertion::capture(editor)==insertion;
                    let cancelled=ws.attachment_transfers.uploads.get_mut(&owner)
                        .and_then(|q|q.current.take()).is_some_and(|upload|upload.cancelled);
                    if cancelled {
                        ws.temporary_notice("Upload cancelled.".into(),cx);
                    } else { match result {
                        Ok(Picked{path,folder,inline,local})=>{
                            // A late response must never replace newer edits or steal focus.
                            if local && inline {ws.remember_desktop_pick(&path,folder);}
                            let reference=ws.current().and_then(|t|path.strip_prefix(&t.cwd).ok())
                                .filter(|p|!p.as_os_str().is_empty()).unwrap_or(&path);
                            if inline && unchanged && target.question.is_none() {
                                let marker=super::super::reference::mention(reference);
                                if insertion.fits(&format!(" {marker} ")) {
                                    ws.insert_reference(owner,reference,folder,insertion.range.clone(),window,cx);
                                } else if paste && !insertion.range.is_empty(){
                                    input.update(cx,|field,cx|field.replace("",window,cx));
                                }
                            }
                            ws.add_file(owner,path,cx);
                            if local && inline {ws.remember_panels();}
                            if paste {
                                let shortcut=if cfg!(target_os="macos"){"⌘⇧V"}else{"Ctrl+Shift+V"};
                                ws.toast=Some(format!("Large paste attached as {name} · {} · Use {shortcut} to keep a large paste inline.",file_size(buffered)));
                            }
                        }
                        Err(e)=>{
                            if let Some(text)=fallback.filter(|text|unchanged && insertion.fits(text)){
                                input.update(cx,|field,cx|field.replace(text.as_str(),window,cx));
                                ws.toast=Some(format!("Pasted inline. Could not attach the file. {e}"));
                            } else {ws.toast=Some(format!("Could not attach the file. {e}"));}
                        }
                    }
                    }
                    if let Some(queue)=ws.attachment_transfers.uploads.get_mut(&owner){
                        queue.count-=1;
                        queue.bytes-=buffered;
                        if unchanged {
                            let after=Insertion::capture(input.read(cx));
                            for pending in queue.queued.iter_mut().take_while(|p|p.insertion==insertion){
                                pending.insertion=after.clone();
                            }
                        }
                    }
                    cx.notify();
                });
            }
            let _=view.update(cx,|ws,cx|{
                ws.attachment_transfers.uploads.remove(&owner);
                if ws.toast.as_deref()==Some(ATTACHING){ws.toast=None;}
                cx.notify();
            });
        }).detach();
    }
}

pub(super) fn file_size(size: usize) -> String {
    if size == 0 {
        "0 bytes".to_owned()
    } else if size >= 1024 * 1024 * 1024 {
        format!("{:.1} GB", size as f64 / 1073741824.)
    } else if size < 1024 * 1024 {
        format!("{} KB", size.div_ceil(1024))
    } else {
        format!("{:.1} MB", size as f64 / 1048576.)
    }
}

struct Progress {
    id: Id,
    name: String,
    bytes: usize,
    total: usize,
    cancelled: bool,
}

impl Workspace {
    fn direct_file_limit(&self) -> usize {
        let offer = self.state.direct_upload_bytes;
        // Both supported network transports connect directly to the server.
        // A missing capability on either side keeps the legacy limit.
        if offer > 0
            && matches!(
                self.client.endpoint,
                Some(crate::client::Endpoint::Direct(_) | crate::client::Endpoint::Ssh { .. })
            )
        {
            offer.min(MAX_DIRECT_FILE_BYTES)
        } else {
            MAX_UPLOAD_BYTES
        }
    }

    pub(in crate::ui) fn upload_progress(&self, owner: Id, cx: &Context<Self>) -> Option<Div> {
        let queue = self.attachment_transfers.uploads.get(&owner)?;
        let current = queue.current.as_ref()?;
        if current.total <= ATTACHMENT_CHUNK_BYTES {
            return None;
        }
        let id = current.id;
        let name = broadcast::label(current.name.clone(), cx);
        let progress = if current.cancelled {
            "Cancelling…".to_owned()
        } else {
            format!(
                "{}% of {}",
                (current.bytes as u64) * 100 / current.total as u64,
                file_size(current.total)
            )
        };
        Some(
            row()
                .gap(px(6.))
                .px(px(5.))
                .h(px(26.))
                .min_w_0()
                .flex_none()
                .text_size(px(12.))
                .text_color(self.dim())
                .child(icon("upload").size(px(14.)))
                .child(div().min_w_0().flex_1().truncate().child(name))
                .child(progress)
                .when(
                    !current.cancelled && current.bytes + ATTACHMENT_CHUNK_BYTES < current.total,
                    |s| {
                        s.child(
                            row()
                                .id(format!("cancel-upload-{id}"))
                                .size(px(22.))
                                .justify_center()
                                .tab_index(0)
                                .aria_label("Cancel upload")
                                .rounded(px(6.))
                                .cursor_pointer()
                                .on_mouse_down(MouseButton::Left, |_, window, _| {
                                    window.prevent_default()
                                })
                                .hover(|s| s.bg(self.over()))
                                .focus_visible(|s| s.shadow(self.inset_focus_ring(1.)))
                                .child(icon("x").size(px(13.)))
                                .tooltip(|window, cx| {
                                    kit::component::tooltip::Tooltip::new("Cancel upload")
                                        .build(window, cx)
                                })
                                .on_click(cx.listener(move |ws, _, _, cx| {
                                    if let Some(active) = ws
                                        .attachment_transfers
                                        .uploads
                                        .get_mut(&owner)
                                        .and_then(|q| q.current.as_mut())
                                        .filter(|p| p.id == id)
                                    {
                                        active.cancelled = true;
                                        cx.stop_propagation();
                                        cx.notify();
                                    }
                                })),
                        )
                    },
                ),
        )
    }
}

#[derive(Clone, Copy)]
struct Options {
    local: bool,
    staging: bool,
    resize: bool,
    limit: usize,
}

struct Picked {
    path: PathBuf,
    folder: bool,
    inline: bool,
    local: bool,
}

enum Prepared {
    InPlace(Picked),
    Upload(String, Payload),
}

enum Payload {
    Paste(std::sync::Arc<String>),
    Image(Vec<u8>),
    File(std::fs::File, std::fs::Metadata),
}

impl Payload {
    fn len(&self) -> usize {
        match self {
            Self::Paste(s) => s.len(),
            Self::Image(b) => b.len(),
            Self::File(_, meta) => meta.len() as usize,
        }
    }

    async fn chunk(&mut self, range: Range<usize>, cx: &mut AsyncApp) -> anyhow::Result<String> {
        match self {
            Self::Paste(text) => Ok(STANDARD.encode(&text.as_bytes()[range])),
            Self::Image(bytes) => Ok(STANDARD.encode(&bytes[range])),
            Self::File(input, meta) => {
                // The cloned handle shares the current offset. Only one read
                // runs at a time. Check length and mtime before committing.
                let mut input = input.try_clone()?;
                let expected = (meta.len(), meta.modified().ok());
                cx.background_executor()
                    .spawn(async move {
                        let mut bytes = vec![0; range.len()];
                        input.read_exact(&mut bytes)?;
                        let after = input.metadata()?;
                        ensure!(
                            (after.len(), after.modified().ok()) == expected,
                            "This file changed during upload. Attach it again."
                        );
                        Ok(STANDARD.encode(bytes))
                    })
                    .await
            }
        }
    }
}

fn prepare(source: Source, options: Options) -> anyhow::Result<Prepared> {
    let (name, bytes) = match source {
        Source::Picked(path) => {
            let entry = std::fs::symlink_metadata(&path)?;
            ensure!(
                path.is_absolute() && !entry.is_symlink(),
                "Choose an ordinary file or folder instead of a link."
            );
            let name = path
                .file_name()
                .and_then(|s| s.to_str())
                .context("Choose a file with a UTF-8 name.")?
                .to_owned();
            ensure!(entry.is_dir() || entry.is_file(), "Choose a regular file.");
            ensure!(
                entry.is_dir() || entry.len() > 0,
                "'{name}' is empty or could not be read."
            );
            let image = Workspace::picture_path(&path) && entry.is_file();
            if options.local
                && (entry.is_dir()
                    || image
                    || !options.staging
                    || entry.len() > MAX_UPLOAD_BYTES as u64)
            {
                return Ok(Prepared::InPlace(Picked {
                    path: path.canonicalize()?,
                    folder: entry.is_dir(),
                    inline: !image,
                    local: true,
                }));
            }
            ensure!(
                StagedFile::valid_name(&name),
                "Choose a file with an ordinary UTF-8 name."
            );
            ensure!(
                entry.is_file(),
                "Folders cannot be uploaded. Choose a folder on the server."
            );
            let mut opts = std::fs::File::options();
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::custom_flags(
                &mut opts,
                libc::O_NOFOLLOW | libc::O_NONBLOCK,
            );
            let mut file = opts.read(true).open(&path)?;
            let meta = file.metadata()?;
            let limit = if image {
                options.limit.min(MAX_UPLOAD_BYTES)
            } else {
                options.limit
            };
            ensure!(
                meta.is_file() && meta.len() > 0 && meta.len() <= limit as u64,
                "Choose a regular file up to {}.",
                file_size(limit)
            );
            if !image {
                return Ok(Prepared::Upload(name, Payload::File(file, meta)));
            }
            let mut data = vec![0; meta.len() as usize];
            file.read_exact(&mut data)?;
            let after = file.metadata()?;
            ensure!(
                meta.len() == after.len() && meta.modified().ok() == after.modified().ok(),
                "This file changed while reading it. Attach it again."
            );
            (name, data)
        }
        Source::Clipboard(image) => {
            let extension = match image.format {
                ImageFormat::Png => "png",
                ImageFormat::Jpeg => "jpg",
                ImageFormat::Gif => "gif",
                ImageFormat::Webp => "webp",
                _ => anyhow::bail!("Choose a PNG, JPEG, GIF or WebP image."),
            };
            (format!("image.{extension}"), image.bytes)
        }
        Source::Paste(_) => unreachable!(),
    };
    let (name, bytes) = super::super::image::prepare_upload(name, bytes, options.resize)?;
    Ok(Prepared::Upload(name, Payload::Image(bytes)))
}

async fn upload(
    view: &WeakEntity<Workspace>,
    target: Target,
    name: &str,
    data: &mut Payload,
    cx: &mut AsyncApp,
) -> anyhow::Result<PathBuf> {
    let upload = Id::new_v4();
    let total = data.len();
    let mut offset = 0;
    let result = async {
        loop {
            let end = (offset + ATTACHMENT_CHUNK_BYTES).min(total);
            let complete = end == total;
            view.update(cx, |ws, cx| -> anyhow::Result<()> {
                ensure!(
                    target.active(ws, cx) && ws.can_upload_files(),
                    "The draft is no longer open."
                );
                let queue = ws
                    .attachment_transfers
                    .uploads
                    .get_mut(&target.owner)
                    .context("Upload cancelled.")?;
                let progress = queue.current.get_or_insert_with(|| Progress {
                    id: upload,
                    name: name.to_owned(),
                    bytes: 0,
                    total,
                    cancelled: false,
                });
                ensure!(
                    progress.id == upload && !progress.cancelled,
                    "Upload cancelled."
                );
                progress.bytes = offset;
                if total > ATTACHMENT_CHUNK_BYTES {
                    if ws.toast.as_deref() == Some(ATTACHING) {
                        ws.toast = None;
                    }
                    cx.notify();
                }
                Ok(())
            })??;
            let base64 = data.chunk(offset..end, cx).await?;
            ensure!(
                view.update(cx, |ws, cx| target.active(ws, cx)
                    && ws
                        .attachment_transfers
                        .uploads
                        .get(&target.owner)
                        .and_then(|q| q.current.as_ref())
                        .is_some_and(|p| p.id == upload && !p.cancelled))?,
                "Upload cancelled."
            );
            let req = Request::StageAttachment(FileUpload {
                destination: target.thread,
                question: target.question,
                upload,
                name: name.to_owned(),
                offset,
                base64,
                complete,
            });
            match request(view, req, cx).await? {
                api::Event::Ok if !complete => offset = end,
                api::Event::AttachmentStaged(thread, path)
                    if complete
                        && thread == target.thread
                        && StagedFile::from_path(&path).is_some_and(|f| f.name == name) =>
                {
                    return Ok(path);
                }
                _ => anyhow::bail!("The destination did not confirm this attachment."),
            }
        }
    }
    .await;
    if result.is_err()
        && view
            .update(cx, |ws, _| ws.state.direct_upload_bytes > 0)
            .unwrap_or(false)
    {
        let _ = request(view, Request::CancelUpload(upload), cx).await;
    }
    result
}
