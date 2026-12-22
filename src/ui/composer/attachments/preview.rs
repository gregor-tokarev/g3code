//! A read-only preview for files staged by the composer. These aren't
//! project files, so never route them through a workspace editor or autosave.
use super::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use kit::component::tooltip::Tooltip;
use std::{cell::RefCell, io::Write, path::Path, sync::Arc};

mod archive;
mod audio;

const MIB: usize = 1024 * 1024;
const MAX_BINARY_PREVIEW: usize = 50 * MIB;
const AUTO_DOWNLOAD: usize = 10 * MIB;

/// Seekable in-memory data shared with the background decoder and Save.
#[derive(Clone)]
struct Bytes(Arc<Vec<u8>>);
impl AsRef<[u8]> for Bytes {
    fn as_ref(&self) -> &[u8] {
        self.0.as_slice()
    }
}

pub(super) struct Preview {
    owner: Option<Id>,
    path: PathBuf,
    file: StagedFile,
    load: Id,
    wrap: bool,
    rendered: bool,
    content: Option<Content>,
}

#[derive(Clone, Copy, PartialEq)]
struct Stamp {
    size: usize,
    modified: Option<std::time::SystemTime>,
}

pub(super) struct Download {
    written: usize,
    cancel: bool,
}

struct Content {
    stamp: Stamp,
    bytes: Arc<Vec<u8>>,
    body: Body,
}

enum Body {
    Text(Box<Source>),
    Picture(Arc<Image>),
    Archive(Box<archive::Browser>),
    Audio(Box<audio::Playback>),
    LoadAnyway,
    Notice(String),
    Binary,
}

enum Prepared {
    Picture(Image),
    Archive(archive::Index),
    Audio(Option<std::time::Duration>),
    LoadAnyway,
    Notice(String),
    Other,
}

struct Source {
    text: SharedString,
    editor: Entity<EditorState>,
    formatted: Option<Formatted>,
}

enum Formatted {
    Table(RefCell<panels::TablePreview>),
    Markdown(ScrollHandle),
}

impl Source {
    fn new(
        name: &str,
        text: &str,
        complete: bool,
        wrap: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        let path = Path::new(name);
        let text: SharedString = text.to_owned().into();
        let lang = path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("text")
            .to_ascii_lowercase();
        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .language(lang)
                .searchable(false)
                .scroll_beyond_last_line(Some(0))
                .indent_guides(false)
                .folding(false)
                .active_line_only_when_focused(true)
                .wrapping_indent(kit::component::input::WrappingIndent::None)
                .soft_wrap(wrap)
                .default_value(text.clone())
        });
        let marks = panels::supplement(path, &text, cx);
        editor.update(cx, |state, cx| {
            state.create_decorations_collection(marks, cx);
        });
        // Never render a partial record or interpret an incomplete Markdown link.
        let formatted = if complete && panels::table_supported(path) {
            let view = panels::TablePreview::new(path, text.clone(), cx.focus_handle(), window);
            Some(Formatted::Table(RefCell::new(view)))
        } else if complete && panels::markdown_supported(path) {
            Some(Formatted::Markdown(ScrollHandle::new()))
        } else {
            None
        };
        Self {
            text,
            editor,
            formatted,
        }
    }
}

impl Workspace {
    fn attachment_editor(&self, source: &Source, width: Pixels, height: Pixels) -> AnyElement {
        Editor::new(&source.editor)
            .readonly(true)
            .appearance(false)
            .bordered(false)
            .font_family(self.code_font().to_owned())
            .text_size(px(self.code_size()))
            .line_height(px(self.code_line_height()))
            .bg(self.surface())
            .gutter_style(kit::component::input::GutterStyle::default().with_gap(px(18.)))
            .ml(px(12.))
            .w(width - px(14.))
            .h(height)
            .into_any_element()
    }

    pub(in crate::ui) fn preview_staged_file(
        &mut self,
        owner: Option<Id>,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(file) = StagedFile::from_path(path).filter(|_| self.state.file_uploads) else {
            return false;
        };
        let load = Id::new_v4();
        self.attachment_transfers.preview = Some(Preview {
            owner,
            load,
            file: file.clone(),
            path: path.to_owned(),
            wrap: self.pref_on("word-wrap", true),
            rendered: true,
            content: None,
        });
        self.focus.focus(window, cx);
        self.prepare_attachment(load, file, false, window, cx);
        true
    }

    fn prepare_attachment(
        &mut self,
        load: Id,
        file: StagedFile,
        force: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ask = self.client.remote && !force;
        cx.notify();
        cx.spawn_in(window, async move |ws, cx| {
            let result = load_preview(&ws, load, &file, ask, cx).await;
            let _ = ws.update_in(cx, |ws, window, cx| {
                let Some(current) = ws
                    .attachment_transfers
                    .preview
                    .as_mut()
                    .filter(|p| p.load == load)
                else {
                    return;
                };
                match result {
                    Ok((stamp, bytes, prepared)) => {
                        let size = stamp.size;
                        let body = match prepared {
                            Prepared::Picture(image) => Body::Picture(Arc::new(image)),
                            Prepared::Archive(index) => {
                                Body::Archive(Box::new(archive::Browser::new(index)))
                            }
                            Prepared::Audio(duration) => {
                                Body::Audio(Box::new(audio::Playback::new(duration, window, cx)))
                            }
                            Prepared::LoadAnyway => Body::LoadAnyway,
                            Prepared::Notice(message) => Body::Notice(message),
                            Prepared::Other => {
                                if let Some(text) = text_prefix(&bytes, size) {
                                    let source = Source::new(
                                        &file.name,
                                        text,
                                        bytes.len() == size,
                                        current.wrap,
                                        window,
                                        cx,
                                    );
                                    if let Some(Formatted::Table(t)) = &source.formatted {
                                        t.borrow().focus(window, cx);
                                    }
                                    Body::Text(Box::new(source))
                                } else {
                                    Body::Binary
                                }
                            }
                        };
                        current.content = Some(Content { stamp, bytes, body });
                    }
                    Err(e) => {
                        ws.close_attachment_preview(window, cx);
                        ws.toast = Some(format!("Could not open the attachment. {e}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(in crate::ui) fn attachment_shortcut(
        &mut self,
        key: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if key.key == "escape" {
            self.close_attachment_preview(window, cx);
            return true;
        }
        if self.archive_key(key, window, cx) || self.audio_key(key, window, cx) {
            return true;
        }
        if let Some(preview) = &self.attachment_transfers.preview
            && preview.rendered
            && let Some(Content {
                body: Body::Text(source),
                ..
            }) = &preview.content
            && let Some(Formatted::Table(t)) = &source.formatted
        {
            return t.borrow().shortcut(key, window, cx);
        }
        false
    }

    pub(in crate::ui) fn close_attachment_preview(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(preview) = self.attachment_transfers.preview.take() else {
            return;
        };
        if let Some((_, _, input)) = preview.owner.and_then(|owner| self.reply_context(owner)) {
            input.read(cx).focus_handle(cx).focus(window, cx);
        } else {
            self.focus.focus(window, cx);
        }
        cx.notify();
    }

    fn remove_staged_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Preview {
            owner: Some(owner),
            path,
            ..
        }) = self.attachment_transfers.preview.take()
        else {
            return;
        };
        let Some((_, _, input)) = self.reply_context(owner) else {
            return;
        };
        if !self
            .attachments
            .get(&owner)
            .is_some_and(|f| f.contains(&path))
        {
            return;
        }
        let input = input.clone();
        let token = format!("file:{}", path.display());
        let field = input.read(cx);
        let mut text = field.value().to_string();
        let mut cursor = text.len();
        for span in field
            .tokens()
            .iter()
            .rev()
            .filter(|s| s.token().id() == token.as_str())
        {
            let mut range = span.range();
            if text[range.end..].starts_with(' ') {
                range.end += 1;
            } else if text[..range.start].ends_with(' ') {
                range.start -= 1;
            }
            cursor = range.start;
            text.replace_range(range, "");
        }
        if text != field.value().as_ref() {
            input.update(cx, |state, cx| {
                state.replace_all(text, window, cx);
                state.set_selected_range(cursor..cursor, cx);
            });
        }
        self.detach_file(owner, path, window, cx);
        cx.notify();
    }

    fn save_staged_file(
        &mut self,
        file: StagedFile,
        stamp: Stamp,
        prefix: Arc<Vec<u8>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        let dialog = cx.prompt_for_new_path(&home, Some(&file.name));
        self.attachment_transfers.downloads.insert(
            file.id,
            Download {
                written: 0,
                cancel: false,
            },
        );
        cx.spawn_in(window, async move |ws, cx| {
            let result = async {
                let Some(path) = dialog.await.context("The file picker is unavailable.")?? else {
                    return Ok(());
                };
                let parent = path
                    .parent()
                    .context("Missing destination folder.")?
                    .to_owned();
                let mut offset = prefix.len();
                let mut output = cx
                    .background_executor()
                    .spawn(async move {
                        let mut output = tempfile::NamedTempFile::new_in(parent)?;
                        output.write_all(&prefix)?;
                        anyhow::Ok(output)
                    })
                    .await?;
                loop {
                    let cancelled = ws.update(cx, |ws, cx| {
                        let Some(task) = ws.attachment_transfers.downloads.get_mut(&file.id) else {
                            return true;
                        };
                        task.written = offset;
                        cx.notify();
                        task.cancel
                    })?;
                    if cancelled {
                        return Ok(());
                    }
                    if offset == stamp.size {
                        break;
                    }
                    let (actual, part) = read_chunk(&ws, &file, offset, cx).await?;
                    ensure!(actual == stamp, "The attachment changed while reading it.");
                    offset += part.len();
                    output = cx
                        .background_executor()
                        .spawn(async move {
                            output.write_all(&part)?;
                            anyhow::Ok(output)
                        })
                        .await?;
                }
                // Only replace the chosen destination after a complete transfer.
                cx.background_executor()
                    .spawn(async move { output.persist(path).map(|_| ()) })
                    .await?;
                anyhow::Ok(())
            }
            .await;
            let _ = ws.update(cx, |ws, cx| {
                ws.attachment_transfers.downloads.remove(&file.id);
                if let Err(e) = result {
                    ws.toast = Some(format!("Could not save this file. {e}"));
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(in crate::ui) fn attachment_dialog(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let preview = self.attachment_transfers.preview.as_ref()?;
        let viewport = window.viewport_size();
        let width = (viewport.width * 0.82)
            .max(px(520.))
            .min(viewport.width - px(24.));
        let height = (viewport.height * 0.85)
            .max(px(250.))
            .min(viewport.height - px(24.));
        let wrap = preview.wrap;
        let action = |glyph: &'static str, label: &'static str| {
            row()
                .id(format!("attachment-preview-{glyph}"))
                .aria_label(label)
                .focusable()
                .tab_stop(true)
                .cursor_pointer()
                .size(px(28.))
                .justify_center()
                .rounded(px(6.))
                .when(wrap && glyph == "text-wrap", |s| {
                    s.bg(self.fg().opacity(0.08))
                })
                .focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
                .hover(|s| s.bg(self.fg().opacity(0.13)))
                .child(icon(glyph).size(px(14.)))
                .tooltip(move |window, cx| Tooltip::new(label).build(window, cx))
                .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                .on_click(cx.listener(move |ws, _, window, cx| {
                    cx.stop_propagation();
                    let Some(p) = ws.attachment_transfers.preview.as_mut() else {
                        return;
                    };
                    match glyph {
                        "x" => ws.close_attachment_preview(window, cx),
                        "trash-2" => ws.remove_staged_file(window, cx),
                        "text-wrap" => {
                            p.wrap = !p.wrap;
                            if let Some(Content {
                                body: Body::Text(source),
                                ..
                            }) = &p.content
                            {
                                source
                                    .editor
                                    .update(cx, |ed, cx| ed.set_soft_wrap(p.wrap, window, cx));
                            }
                        }
                        "code-xml" | "table-2" | "eye" => {
                            p.rendered = !p.rendered;
                            if let Some(Content {
                                body: Body::Text(source),
                                ..
                            }) = &p.content
                            {
                                if !p.rendered {
                                    source.editor.update(cx, |ed, cx| ed.focus(window, cx));
                                } else if let Some(Formatted::Table(t)) = &source.formatted {
                                    t.borrow().focus(window, cx);
                                } else {
                                    ws.focus.focus(window, cx);
                                }
                            }
                        }
                        "copy" => {
                            if let Some(content) = &p.content {
                                match &content.body {
                                    Body::Text(source) => cx.write_to_clipboard(
                                        ClipboardItem::new_string(source.text.to_string()),
                                    ),
                                    Body::Picture(image) => {
                                        cx.write_to_clipboard(ClipboardItem::new_image(image))
                                    }
                                    _ => return,
                                }
                                ws.toast = Some("Copied".into());
                            }
                        }
                        "download" => {
                            if let Some(content) = &p.content {
                                let (file, stamp, bytes) =
                                    (p.file.clone(), content.stamp, content.bytes.clone());
                                ws.save_staged_file(file, stamp, bytes, window, cx);
                            }
                        }
                        "circle-stop" => {
                            if let Some(task) =
                                ws.attachment_transfers.downloads.get_mut(&p.file.id)
                            {
                                task.cancel = true;
                            }
                        }
                        _ => {}
                    }
                    cx.notify();
                }))
        };
        let mut header = row()
            .w_full()
            .h(px(40.))
            .flex_shrink_0()
            .px(px(12.))
            .gap(px(6.))
            .border_b_1()
            .border_color(self.edge())
            .text_size(px(12.))
            .when(width > px(450.), |s| {
                s.child(
                    div()
                        .text_color(self.dim())
                        .child(if preview.owner.is_some() {
                            "Draft"
                        } else {
                            "Attachment"
                        }),
                )
                .child(icon("chevron-right").size(px(12.)).text_color(self.dim()))
            })
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .child(broadcast::label(preview.file.name.clone(), cx)),
            );
        let body = if let Some(content) = &preview.content {
            let truncated =
                content.stamp.size > content.bytes.len() && matches!(content.body, Body::Text(..));
            let saving = self.attachment_transfers.downloads.get(&preview.file.id);
            let size = upload::file_size(content.stamp.size);
            header = header.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(self.dim())
                    .child(if let Some(task) = saving {
                        if task.cancel {
                            "Cancelling…".into()
                        } else {
                            format!(
                                "{size} · Saving {}%",
                                (task.written as u64) * 100 / content.stamp.size.max(1) as u64
                            )
                        }
                    } else if truncated {
                        format!("{size} · Previewing the first 1 MB")
                    } else {
                        size
                    }),
            );
            if let Body::Text(source) = &content.body {
                if !preview.rendered || source.formatted.is_none() {
                    header = header.child(action(
                        "text-wrap",
                        if wrap {
                            "Disable word wrap"
                        } else {
                            "Enable word wrap"
                        },
                    ));
                }
                if let Some(view) = &source.formatted {
                    header = header.child(if preview.rendered {
                        action("code-xml", "Show source")
                    } else if matches!(view, Formatted::Table(_)) {
                        action("table-2", "Show table")
                    } else {
                        action("eye", "Show preview")
                    });
                }
            }
            header = header
                .when(
                    matches!(content.body, Body::Picture(_) | Body::Text(_)),
                    |s| {
                        s.child(action(
                            "copy",
                            if truncated {
                                "Copy preview"
                            } else {
                                "Copy contents"
                            },
                        ))
                    },
                )
                .child(if saving.is_some() {
                    action("circle-stop", "Cancel download")
                } else {
                    action("download", "Save file")
                });
            match &content.body {
                Body::Archive(browser) => {
                    self.render_archive(browser, width, height, preview.load, cx)
                }
                Body::Audio(audio) => self.render_audio(audio, width, cx),
                Body::LoadAnyway => col()
                    .size_full()
                    .items_center()
                    .justify_center()
                    .gap(px(12.))
                    .child("Previewing this attachment downloads the whole file.")
                    .child(
                        row()
                            .id("preview-load-anyway")
                            .cursor_pointer()
                            .focusable()
                            .tab_stop(true)
                            .rounded(px(7.))
                            .px(px(14.))
                            .py(px(7.))
                            .bg(self.fg().opacity(0.1))
                            .hover(|s| s.bg(self.fg().opacity(0.16)))
                            .child("Load anyway")
                            .on_click(cx.listener(|ws, _, window, cx| {
                                let Some(p) = &mut ws.attachment_transfers.preview else {
                                    return;
                                };
                                p.content = None;
                                let (load, file) = (p.load, p.file.clone());
                                ws.prepare_attachment(load, file, true, window, cx);
                            })),
                    )
                    .into_any_element(),
                Body::Notice(message) => col()
                    .size_full()
                    .items_center()
                    .justify_center()
                    .p(px(18.))
                    .text_color(self.dim())
                    .child(message.clone())
                    .into_any_element(),
                Body::Text(source) => {
                    match source.formatted.as_ref().filter(|_| preview.rendered) {
                        Some(Formatted::Table(t)) => self
                            .render_table(
                                &mut t.borrow_mut(),
                                unscale_px(width - px(2.)),
                                window,
                                cx,
                            )
                            .into_any_element(),
                        Some(Formatted::Markdown(scroll)) => div()
                            .id("attachment-markdown")
                            .track_scroll(scroll)
                            .overflow_y_scroll()
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .p(px(24.))
                            .cursor_text()
                            .whitespace_normal()
                            .text_size(px(14.))
                            .line_height(px(22.))
                            .child(panels::read_only_markdown(
                                format!("file-preview-{}", preview.file.id),
                                self.screen_label(source.text.clone()),
                            ))
                            .into_any_element(),
                        None => self.attachment_editor(source, width, height - px(42.)),
                    }
                }
                Body::Picture(image) => img(image.clone())
                    .object_fit(ObjectFit::Contain)
                    .w(width - px(2.))
                    .h(height - px(42.))
                    .into_any_element(),
                Body::Binary => col()
                    .size_full()
                    .items_center()
                    .justify_center()
                    .gap(px(10.))
                    .child(icon("file").size(px(34.)))
                    .child("No preview for this file")
                    .child(
                        div()
                            .text_color(self.dim())
                            .child("This file contains binary data."),
                    )
                    .into_any_element(),
            }
        } else {
            header = header.child(div().flex_1());
            row()
                .size_full()
                .justify_center()
                .child("Loading…")
                .into_any_element()
        };
        let header = header
            .when(preview.owner.is_some(), |s| {
                s.child(action("trash-2", "Remove from draft"))
            })
            .child(action("x", "Close"));
        Some(
            col()
                .absolute()
                .inset_0()
                .occlude()
                .items_center()
                .justify_center()
                .bg(self.dialog_tint(false, 0x000000b0))
                .child(
                    col()
                        .id("file-attachment-preview")
                        .w(width)
                        .h(height)
                        .rounded(px(14.))
                        .overflow_hidden()
                        .border_1()
                        .border_color(self.edge())
                        .bg(self.bg())
                        .on_mouse_down_out(
                            cx.listener(|ws, _, window, cx| {
                                ws.close_attachment_preview(window, cx)
                            }),
                        )
                        .child(header)
                        .child(body),
                ),
        )
    }
}

fn text_prefix(bytes: &[u8], size: usize) -> Option<&str> {
    if bytes.contains(&0) {
        return None;
    }
    match std::str::from_utf8(bytes) {
        Ok(text) => Some(text),
        Err(e) if bytes.len() < size && e.error_len().is_none() => {
            std::str::from_utf8(&bytes[..e.valid_up_to()]).ok()
        }
        _ => None,
    }
}

async fn load_preview(
    view: &WeakEntity<Workspace>,
    load: Id,
    file: &StagedFile,
    ask: bool,
    cx: &mut AsyncApp,
) -> anyhow::Result<(Stamp, Arc<Vec<u8>>, Prepared)> {
    let (stamp, mut data) = read_chunk(view, file, 0, cx).await?;
    let path = Path::new(&file.name);
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let picture = Workspace::picture_path(path);
    let archive = matches!(ext.as_str(), "zip" | "jar");
    let sound = audio::supports(&ext);
    if !picture && !archive && !sound {
        return Ok((stamp, Arc::new(data), Prepared::Other));
    }
    if stamp.size
        > if picture {
            10 * MIB
        } else {
            MAX_BINARY_PREVIEW
        }
    {
        return Ok((
            stamp,
            Arc::new(data),
            Prepared::Notice(
                "This file is too large to preview. Save it to open it locally.".into(),
            ),
        ));
    }
    if ask && stamp.size > AUTO_DOWNLOAD {
        return Ok((stamp, Arc::new(data), Prepared::LoadAnyway));
    }
    while data.len() < stamp.size {
        ensure!(
            view.update(cx, |ws, _| ws
                .attachment_transfers
                .preview
                .as_ref()
                .is_some_and(|p| p.load == load))?,
            "Preview closed."
        );
        let (actual, part) = read_chunk(view, file, data.len(), cx).await?;
        ensure!(actual == stamp, "The attachment changed while reading it.");
        data.extend_from_slice(&part);
    }
    let data = Arc::new(data);
    let source = Bytes(data.clone());
    let prepared = cx
        .background_executor()
        .spawn(async move {
            let result = if archive {
                archive::Index::new(source).map(Prepared::Archive)
            } else if sound {
                audio::duration(source).map(Prepared::Audio)
            } else {
                super::super::image::preview_image(source.as_ref()).map(Prepared::Picture)
            };
            result.unwrap_or_else(|e| Prepared::Notice(e.to_string()))
        })
        .await;
    Ok((stamp, data, prepared))
}

async fn read_chunk(
    view: &WeakEntity<Workspace>,
    file: &StagedFile,
    offset: usize,
    cx: &mut AsyncApp,
) -> anyhow::Result<(Stamp, Vec<u8>)> {
    let api::Event::AttachmentChunk {
        size,
        base64,
        modified,
    } = request(view, Request::ReadAttachment(file.clone(), offset), cx).await?
    else {
        anyhow::bail!("This attachment could not be read.");
    };
    ensure!(
        size <= MAX_DIRECT_FILE_BYTES
            && offset <= size
            && base64.len() <= ATTACHMENT_CHUNK_BYTES.div_ceil(3) * 4,
        "Invalid attachment size."
    );
    let bytes = cx
        .background_executor()
        .spawn(async move { STANDARD.decode(base64) })
        .await?;
    ensure!(
        bytes.len() == (size - offset).min(ATTACHMENT_CHUNK_BYTES),
        "Incomplete attachment."
    );
    Ok((Stamp { size, modified }, bytes))
}
