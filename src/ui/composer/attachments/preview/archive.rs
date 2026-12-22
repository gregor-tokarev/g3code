//! Read a ZIP directory in memory. A row is an index into that exact
//! archive, never a filesystem path. Only the selected member is decoded.
use super::*;
use anyhow::{Result, bail};
use std::io::{Cursor, Read};

const ENTRY_LIMIT: usize = 2048;
const MEMBER_LIMIT: u64 = 10 * MIB as u64;
type Zip = zip::ZipArchive<Cursor<Bytes>>;

struct Entry {
    path: String,
    index: Option<usize>,
    size: usize,
    date: String,
}

pub(super) struct Index {
    zip: Zip,
    entries: Vec<Entry>,
}

// Preflight the directory before asking the ZIP reader to allocate a
// record per member. Split archives and ZIP64 are outside preview limits.
fn directory_size(bytes: &[u8]) -> Result<usize> {
    let end = bytes
        .len()
        .checked_sub(22)
        .context("Incomplete ZIP file.")?;
    let offset = (end.saturating_sub(u16::MAX as usize)..=end)
        .rev()
        .find(|&i| {
            bytes[i..].starts_with(b"PK\x05\x06")
                && u16::from_le_bytes([bytes[i + 20], bytes[i + 21]]) as usize == end - i
        })
        .context("Invalid ZIP directory.")?;
    let record = &bytes[offset..];
    ensure!(
        record[4..8] == [0; 4] && record[8..10] == record[10..12],
        "Split ZIP archives cannot be previewed."
    );
    let count = u16::from_le_bytes([record[10], record[11]]) as usize;
    ensure!(
        count <= ENTRY_LIMIT,
        "This archive has more than 2,048 entries."
    );
    Ok(count)
}

impl Index {
    pub(super) fn new(data: Bytes) -> Result<Self> {
        let count = directory_size(data.as_ref())?;
        let limit = MAX_BINARY_PREVIEW.min(data.as_ref().len().saturating_mul(200));
        let mut zip = Zip::new(Cursor::new(data)).context("This ZIP file cannot be read.")?;
        ensure!(
            zip.len() == count && !zip.has_duplicate_names() && !zip.has_overlapping_entries()?,
            "This archive contains duplicate or overlapping entries."
        );
        ensure!(
            zip.decompressed_size().is_some_and(|n| n <= limit as u128),
            "This archive expands beyond the preview limit."
        );
        let mut entries = Vec::with_capacity(count);
        for i in 0..count {
            let file = zip.by_index_data(i)?;
            ensure!(
                !file.encrypted(),
                "Save the archive to open encrypted files in a compatible application."
            );
            let raw = file.name()?;
            let path = raw.strip_suffix('/').unwrap_or(&raw);
            ensure!(
                path.len() <= 1024
                    && !path.contains(['\\', ':'])
                    && !path.chars().any(|c| c.is_control()
                        || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
                    && !path.split('/').any(|p| matches!(p, "" | "." | "..")),
                "The archive contains an invalid name."
            );
            if file.is_symlink() {
                continue;
            }
            let date = file.last_modified().map_or_else(String::new, |d| {
                format!("{}/{}/{}", d.month(), d.day(), d.year())
            });
            entries.push(Entry {
                path: path.to_owned(),
                index: (!file.is_dir()).then_some(i),
                size: usize::try_from(file.size())?,
                date,
            });
        }
        Ok(Self { zip, entries })
    }

    fn children(&self, folder: &str) -> Vec<Entry> {
        let mut rows = Vec::new();
        let mut folders = std::collections::BTreeMap::<&str, Entry>::new();
        for entry in &self.entries {
            let Some(local) = entry.path.strip_prefix(folder).filter(|s| !s.is_empty()) else {
                continue;
            };
            if entry.index.is_none() || local.contains('/') {
                let part = local.split('/').next().unwrap_or_default();
                let directory = folders.entry(part).or_insert_with(|| Entry {
                    path: format!("{folder}{part}/"),
                    index: None,
                    size: 0,
                    date: String::new(),
                });
                directory.size += entry.size;
                if entry.index.is_none() && local == part {
                    directory.date.clone_from(&entry.date);
                }
            } else {
                rows.push(Entry {
                    path: entry.path.clone(),
                    index: entry.index,
                    size: entry.size,
                    date: entry.date.clone(),
                });
            }
        }
        rows.extend(folders.into_values());
        rows.sort_by_cached_key(|r| (r.index.is_some(), r.path.to_lowercase()));
        rows
    }
}

enum Decoded {
    Text(String, bool),
    Image(Image),
}

fn decode(mut zip: Zip, index: usize, path: &str) -> Result<Decoded> {
    let file = zip.by_index(index).context("Unsupported ZIP entry.")?;
    let size = file.size();
    ensure!(
        size <= MEMBER_LIMIT,
        "Archive entries larger than 10 MB cannot be previewed."
    );
    let mut data = Vec::with_capacity(size as usize);
    file.take(size + 1)
        .read_to_end(&mut data)
        .context("Damaged archive entry.")?;
    ensure!(data.len() == size as usize, "Damaged archive entry.");
    if Workspace::picture_path(Path::new(path)) {
        return super::super::super::image::preview_image(&data)
            .map(Decoded::Image)
            .context("Unable to display this image.");
    }
    let bytes = &data[..data.len().min(MIB)];
    let Some(text) = text_prefix(bytes, data.len()) else {
        bail!("Only UTF-8 text and images can be opened inside an archive.");
    };
    Ok(Decoded::Text(text.to_owned(), bytes.len() < data.len()))
}

pub(super) struct Browser {
    index: Index,
    folder: String,
    rows: Vec<Entry>,
    cursor: Option<usize>,
    scroll: ScrollHandle,
    selected: Option<Member>,
}

struct Member {
    key: Id,
    path: String,
    view: Option<Result<DecodedView, String>>,
}
enum DecodedView {
    Image(Arc<Image>),
    Source(Box<Source>, bool),
}

impl Browser {
    pub(super) fn new(index: Index) -> Self {
        let rows = index.children("");
        Self {
            index,
            folder: String::new(),
            rows,
            cursor: None,
            scroll: ScrollHandle::new(),
            selected: None,
        }
    }

    fn go(&mut self, folder: String) {
        self.rows = self.index.children(&folder);
        self.folder = folder;
        self.cursor = None;
        self.scroll = ScrollHandle::new();
    }
    fn up(&mut self) {
        if self.selected.take().is_some() {
            return;
        }
        if self.folder.is_empty() {
            return;
        }
        let prior = self.folder.clone();
        self.go(prior
            .trim_end_matches('/')
            .rsplit_once('/')
            .map_or_else(String::new, |(p, _)| format!("{p}/")));
        self.cursor = self.rows.iter().position(|r| r.path == prior);
        if let Some(i) = self.cursor {
            self.scroll.scroll_to_item(i);
        }
    }
}

impl Workspace {
    fn archive_browser(&mut self) -> Option<&mut Browser> {
        let p = self.attachment_transfers.preview.as_mut()?;
        match &mut p.content.as_mut()?.body {
            Body::Archive(browser) => Some(browser),
            _ => None,
        }
    }

    fn open_archive_row(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(browser) = self.archive_browser() else {
            return;
        };
        let Some(entry) = browser.rows.get(row) else {
            return;
        };
        let path = entry.path.clone();
        let Some(index) = entry.index else {
            browser.go(path);
            cx.notify();
            return;
        };
        let key = Id::new_v4();
        browser.cursor = Some(row);
        browser.selected = Some(Member {
            key,
            path: path.clone(),
            view: None,
        });
        let zip = browser.index.zip.clone();
        cx.notify();
        cx.spawn_in(window, async move |ws, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { decode(zip, index, &path) })
                .await;
            let _ = ws.update_in(cx, |ws, window, cx| {
                let Some(p) = ws.attachment_transfers.preview.as_mut() else {
                    return;
                };
                let Some(Content {
                    body: Body::Archive(browser),
                    ..
                }) = p.content.as_mut()
                else {
                    return;
                };
                let Some(member) = browser.selected.as_mut().filter(|s| s.key == key) else {
                    return;
                };
                member.view = Some(
                    result
                        .map(|item| match item {
                            Decoded::Image(image) => DecodedView::Image(Arc::new(image)),
                            Decoded::Text(text, truncated) => DecodedView::Source(
                                Box::new(Source::new(
                                    &member.path,
                                    &text,
                                    false,
                                    p.wrap,
                                    window,
                                    cx,
                                )),
                                truncated,
                            ),
                        })
                        .map_err(|e| e.to_string()),
                );
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn archive_key(
        &mut self,
        key: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(browser) = self.archive_browser() else {
            return false;
        };
        match key.key.as_str() {
            "backspace" | "left" if browser.selected.is_some() || !browser.folder.is_empty() => {
                browser.up();
                self.focus.focus(window, cx);
            }
            "down" | "up" if !browser.rows.is_empty() && browser.selected.is_none() => {
                let last = browser.rows.len() - 1;
                let next = match (browser.cursor, key.key.as_str()) {
                    (Some(i), "up") => i.saturating_sub(1),
                    (None, "up") => last,
                    (Some(i), _) => (i + 1).min(last),
                    (None, _) => 0,
                };
                browser.cursor = Some(next);
                browser.scroll.scroll_to_item(next);
            }
            "enter" | "right" if browser.selected.is_none() => {
                let Some(i) = browser.cursor else {
                    return false;
                };
                self.open_archive_row(i, window, cx);
            }
            _ => return false,
        }
        cx.notify();
        true
    }

    pub(super) fn render_archive(
        &self,
        browser: &Browser,
        width: Pixels,
        height: Pixels,
        load: Id,
        cx: &Context<Self>,
    ) -> AnyElement {
        let back = browser.selected.is_some() || !browser.folder.is_empty();
        let label = if browser.selected.is_some() {
            "Back to archive"
        } else {
            "Parent folder"
        };
        let heading = browser
            .selected
            .as_ref()
            .map(|s| s.path.clone())
            .unwrap_or_else(|| {
                if browser.folder.is_empty() {
                    "Archive contents".into()
                } else {
                    browser.folder.clone()
                }
            });
        let count = browser.index.entries.len();
        let bar = row()
            .flex_shrink_0()
            .w_full()
            .h(px(38.))
            .px(px(12.))
            .gap(px(9.))
            .border_b_1()
            .border_color(self.edge())
            .child(
                row()
                    .id("parent-folder")
                    .aria_label(label)
                    .size(px(26.))
                    .justify_center()
                    .rounded(px(5.))
                    .when(back, |s| {
                        s.cursor_pointer()
                            .focusable()
                            .tab_stop(true)
                            .hover(|s| s.bg(self.fg().opacity(0.1)))
                            .tooltip(move |w, cx| Tooltip::new(label).build(w, cx))
                            .on_click(cx.listener(|ws, _, w, cx| {
                                if let Some(b) = ws.archive_browser() {
                                    b.up();
                                    ws.focus.focus(w, cx);
                                    cx.notify();
                                }
                            }))
                    })
                    .when(!back, |s| s.opacity(0.35))
                    .child(icon("chevron-left").size(px(14.))),
            )
            .child(
                div()
                    .flex_1()
                    .truncate()
                    .child(broadcast::label(heading, cx)),
            )
            .child(div().text_color(self.dim()).child(if count == 1 {
                "1 entry".into()
            } else {
                format!("{count} entries")
            }));
        let centered = |message: String| {
            row()
                .size_full()
                .justify_center()
                .text_color(self.dim())
                .child(message)
                .into_any_element()
        };
        let body = if let Some(member) = &browser.selected {
            match &member.view {
                None => centered("Loading…".into()),
                Some(Err(reason)) => centered(reason.clone()),
                Some(Ok(DecodedView::Image(image))) => img(image.clone())
                    .object_fit(ObjectFit::Contain)
                    .w(width - px(2.))
                    .h(height - px(80.))
                    .into_any_element(),
                Some(Ok(DecodedView::Source(source, truncated))) => col()
                    .size_full()
                    .when(*truncated, |s| {
                        s.child(
                            div()
                                .h(px(24.))
                                .px(px(12.))
                                .text_color(self.dim())
                                .child("Preview limited to the first 1 MB."),
                        )
                    })
                    .child(self.attachment_editor(
                        source,
                        width,
                        height - px(if *truncated { 104. } else { 80. }),
                    ))
                    .into_any_element(),
            }
        } else if browser.rows.is_empty() {
            centered("This folder is empty.".into())
        } else {
            let columns = |size: String, date: String| {
                row()
                    .flex_shrink_0()
                    .text_color(self.dim())
                    .child(div().w(px(85.)).text_right().child(size))
                    .when(width > px(435.), |s| {
                        s.child(div().w(px(113.)).text_right().child(date))
                    })
            };
            let header = row()
                .flex_shrink_0()
                .w_full()
                .px(px(16.))
                .h(px(31.))
                .text_color(self.dim())
                .child(div().flex_1().child("Name"))
                .child(columns("Size".into(), "Modified".into()));
            let list = col()
                .id(format!("archive-rows-{load}"))
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&browser.scroll)
                .children(browser.rows.iter().enumerate().map(|(i, r)| {
                    let name = broadcast::label(
                        r.path[browser.folder.len()..].trim_end_matches('/').into(),
                        cx,
                    );
                    row()
                        .id(("archive-item", i))
                        .w_full()
                        .flex_shrink_0()
                        .px(px(16.))
                        .h(px(33.))
                        .gap(px(8.))
                        .cursor_pointer()
                        .aria_label(name.clone())
                        .focusable()
                        .tab_stop(true)
                        .border_b_1()
                        .border_color(self.edge().opacity(0.55))
                        .when(browser.cursor == Some(i), |s| s.bg(self.fg().opacity(0.08)))
                        .hover(|s| s.bg(self.fg().opacity(0.1)))
                        .focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
                        .child(
                            icon(if r.index.is_some() { "file" } else { "folder" })
                                .size(px(14.))
                                .text_color(self.dim()),
                        )
                        .child(div().flex_1().truncate().child(name))
                        .child(columns(upload::file_size(r.size), r.date.clone()))
                        .on_click(cx.listener(move |ws, _, w, cx| ws.open_archive_row(i, w, cx)))
                }));
            col()
                .flex_1()
                .min_h_0()
                .w_full()
                .child(header)
                .child(list)
                .into_any_element()
        };
        col()
            .flex_1()
            .min_h_0()
            .w_full()
            .text_size(px(12.))
            .child(bar)
            .child(body)
            .into_any_element()
    }
}
