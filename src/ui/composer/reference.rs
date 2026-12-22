use super::*;
use kit::component::input::{InlineToken, InlineTokenContext, InputContent};
use std::{ops::Range, path::Path};

fn normalize_query(query: &str) -> &str {
    let mut text = query.trim();
    // Strip leading '@', '/', and relative directory prefixes ('./', '../')
    // while keeping leading dots on dotfiles searchable.
    loop {
        text = text.trim_start_matches(['@', '/']);
        if matches!(text, "." | "..") {
            return "";
        }
        if let Some(s) = text.strip_prefix("./").or_else(|| text.strip_prefix("../")) {
            text = s;
        } else {
            return text;
        }
    }
}

pub(super) fn matching_paths<'a>(
    paths: &'a [(PathBuf, bool)],
    query: &str,
) -> Vec<&'a (PathBuf, bool)> {
    use neo_frizbee::{Config, Matcher, Scoring};
    let query = normalize_query(query).to_lowercase();
    let query = query.as_str();
    if query.is_empty() {
        let mut files = paths.iter().collect::<Vec<_>>();
        files.sort_by_cached_key(|(path, folder)| {
            let hidden = path.to_string_lossy().starts_with('.');
            let image = matches!(
                path.extension().and_then(|s| s.to_str()),
                Some("png" | "jpg" | "jpeg" | "gif" | "webp")
            );
            (*folder, hidden, image, path.components().count())
        });
        return files;
    }
    // Keep short queries strict so a 1-3 character prefix doesn't match unrelated files.
    let char_count = query.chars().count();
    let cfg = Config {
        max_typos: Some(if char_count <= 3 {
            0
        } else {
            (char_count / 4).clamp(1, 4) as u16
        }),
        scoring: Scoring {
            capitalization_bonus: 0,
            matching_case_bonus: 0,
            ..Default::default()
        },
        ..Default::default()
    };
    let names = paths
        .iter()
        .map(|(path, _)| path.to_string_lossy().to_lowercase())
        .collect::<Vec<_>>();
    let mut found = Matcher::new(query, &cfg).match_list(&names);
    let has_slash = query.contains('/');
    let specific = char_count >= 2 && !has_slash;
    found.sort_by_cached_key(|m| {
        let i = m.index as usize;
        let folder = paths[i].1;
        let full = &names[i];
        let contiguous = full.contains(query);
        let name = Path::new(full)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        let trimmed = name.trim_start_matches('.');
        let exact_path = full == query;
        let exact_name = specific && (name == query || trimmed == query);
        let exact_stem = specific
            && !folder
            && Path::new(trimmed).file_stem().and_then(|s| s.to_str()) == Some(query);
        let name_prefix = !has_slash && (name.starts_with(query) || trimmed.starts_with(query));
        let name_contains = !has_slash && name.contains(query);
        let tier = if exact_path || exact_name {
            0u8
        } else if exact_stem {
            1
        } else if name_prefix && !folder {
            2
        } else if name_prefix && folder {
            3
        } else if name_contains && !folder {
            4
        } else if contiguous && !folder {
            5
        } else if contiguous && folder {
            6
        } else if !folder {
            7
        } else {
            8
        };
        (
            tier,
            folder && (exact_path || exact_name),
            std::cmp::Reverse(m.score),
            paths[i].0.components().count(),
            full.len(),
        )
    });
    found
        .into_iter()
        .map(|m| &paths[m.index as usize])
        .collect()
}

pub(in crate::ui) use api::file_mention as mention;

fn token(path: &Path, folder: bool, text: String) -> InlineToken {
    let kind = if folder { "folder" } else { "file" };
    InlineToken::new(format!("{kind}:{}", path.display()), text).with_label(
        path.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
    )
}

fn target(id: &str) -> Option<(&Path, bool)> {
    let (kind, path) = id.split_once(':')?;
    matches!(kind, "file" | "folder").then_some((Path::new(path), kind == "folder"))
}

// Another explorer can insert an absolute reference even when the same
// attachment is accessible relative to the current checkout.
pub(in crate::ui) fn attached_paths<'a>(
    root: &Path,
    files: &'a [PathBuf],
) -> impl Iterator<Item = (&'a PathBuf, &'a Path)> {
    files.iter().flat_map(move |full| {
        full.strip_prefix(root)
            .ok()
            .filter(|p| !p.as_os_str().is_empty())
            .into_iter()
            .chain(std::iter::once(full.as_path()))
            .map(move |path| (full, path))
    })
}

pub(super) fn padded(token: &InlineToken) -> bool {
    token.id().starts_with("file-group:")
        || target(token.id()).is_some() && token.text().trim() != token.text().as_ref()
}

// Internal drags carry project-relative paths and the original checkout.
// Never treat a drop in a different checkout as a local file attachment.
#[derive(Clone)]
pub(in crate::ui) struct TreeDrag {
    pub(in crate::ui) source: std::rc::Rc<(Id, PathBuf)>,
    pub(in crate::ui) paths: std::rc::Rc<[(PathBuf, bool)]>,
    pub(in crate::ui) shift: Point<Pixels>,
    pub(in crate::ui) depth: usize,
    pub(in crate::ui) open: bool,
    pub(in crate::ui) width: Pixels,
    pub(in crate::ui) dark: bool,
}

impl Render for TreeDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let (path, folder) = &self.paths[0];
        let dark = self.dark;
        row()
            .relative()
            .left(self.shift.x)
            .top(self.shift.y)
            .h(px(24.))
            .w(self.width)
            .pl(px(5.4 + 18.75 * self.depth as f32))
            .pr(px(5.4))
            .gap(px(4.8))
            .rounded(px(6.))
            .border_1()
            .border_color(rgb(if dark { 0x009fff } else { 0x0075ad }))
            .bg(rgb(if dark { 0x1e2e38 } else { 0xd0dce2 }))
            .text_color(rgb(if dark { 0xffffff } else { 0x141414 }))
            .text_size(px(12.))
            .children((0..self.depth).map(|level| {
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(px(12. + 19. * level as f32))
                    .w(px(1.))
                    .bg(rgba(0xa1a1a124))
            }))
            .child(if *folder {
                row()
                    .w(px(16.))
                    .justify_center()
                    .child(
                        icon(if self.open {
                            "chevron-down"
                        } else {
                            "chevron-right"
                        })
                        .size(px(19.))
                        .text_color(rgb(if dark {
                            0xa1a1a1
                        } else {
                            0x626262
                        })),
                    )
                    .into_any_element()
            } else {
                panels::drag_file_icon(path, 16., dark).into_any_element()
            })
            .child(
                div().flex_1().truncate().child(
                    path.file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                ),
            )
            .when(self.paths.len() > 1, |s| {
                s.child(format!("+{}", self.paths.len() - 1))
            })
    }
}

// Remember which attachments appeared inline in this editor. A clipboard
// link alone can never attach a file. A token restored by Undo can, since
// we created it from an explicit selection or a saved attachment.
#[derive(Default)]
pub(super) struct References {
    owner: Option<Id>,
    linked: HashSet<PathBuf>,
}

impl References {
    pub(super) fn update(
        &mut self,
        view: &mut Workspace,
        owner: Id,
        input: &TextareaState,
        mut content: InputContent,
        cx: &App,
    ) -> InputContent {
        if self.owner != Some(owner) {
            self.linked.clear();
            self.owner = Some(owner);
        }
        let thread = view.queue.thread(owner).unwrap_or(owner);
        let Some(thread) = view.state.threads.iter().find(|t| t.id == thread) else {
            return content;
        };
        let root = &thread.cwd;
        let mut linked = HashSet::new();
        let mut changed = false;
        for span in input.tokens() {
            // A multiple-file drop is one edit for Ctrl+Z. Split the temporary
            // group into editable chips on first insertion and on redo.
            if let Some(group) = span.token().id().strip_prefix("file-group:")
                && let Ok(paths) = serde_json::from_str::<Vec<(PathBuf, bool)>>(group)
            {
                let text = span.token().text();
                let mut start = span.range().start + text.len() - text.trim_start().len();
                let files = view.attachments.entry(owner).or_default();
                for (path, folder) in paths {
                    let marker = mention(&path);
                    let end = start + marker.len();
                    let full = root.join(&path);
                    if !files.contains(&full) && files.len() < 100 {
                        files.push(full.clone());
                        changed = true;
                    }
                    if let Ok(next) = content
                        .clone()
                        .with_token(start..end, token(&path, folder, marker))
                    {
                        content = next;
                        linked.insert(full);
                    }
                    start = end + 1;
                }
                continue;
            }
            let Some((path, folder)) = target(span.token().id()) else {
                continue;
            };
            let full = root.join(path);
            let files = view.attachments.entry(owner).or_default();
            if !files.contains(&full) && files.len() < 100 {
                files.push(full.clone());
                changed = true;
            }
            linked.insert(full);
            // Undo restores the whole insertion, including its delimiter.
            // Only the Markdown link itself is atomic when editing.
            if padded(span.token()) {
                let text = span.token().text();
                let start = span.range().start + text.len() - text.trim_start().len();
                let marker = text.trim();
                if let Ok(next) = content.clone().with_token(
                    start..start + marker.len(),
                    token(path, folder, marker.to_owned()),
                ) {
                    content = next;
                }
            }
        }
        let text = content.text().clone();
        if text.contains("](")
            && let Some(files) = view.attachments.get(&owner)
        {
            // Resolve only paths already attached to this draft.
            for (full, path) in attached_paths(root, files) {
                let marker = mention(path);
                for (start, _) in text.match_indices(&marker) {
                    if content.tokens().len() >= 128 {
                        break;
                    }
                    let range = start..start + marker.len();
                    if content
                        .tokens()
                        .iter()
                        .any(|s| s.range() == range && target(s.token().id()).is_some())
                    {
                        continue;
                    }
                    let folder = view
                        .mention_paths
                        .iter()
                        .find(|(p, _)| path == p)
                        .map_or_else(
                            || !view.client.remote && full.is_dir(),
                            |(_, folder)| *folder,
                        );
                    if let Ok(next) = content
                        .clone()
                        .with_token(range, token(path, folder, marker.clone()))
                    {
                        linked.insert(full.clone());
                        content = next;
                    }
                }
            }
        }
        if self.linked != linked {
            let files = view.attachments.entry(owner).or_default();
            let before = files.len();
            files.retain(|p| !self.linked.contains(p) || linked.contains(p));
            changed |= files.len() != before;
            self.linked = linked;
        }
        if changed {
            view.files_changed(owner, cx);
        }
        content
    }

    pub(super) fn active(&self) -> bool {
        !self.linked.is_empty()
    }
}

impl Workspace {
    /// Sharing and previewing a prompt should show the same labels as
    /// the composer. Relative file markers are chips only if attached.
    pub(in crate::ui) fn prompt_chip_labels(
        &self,
        thread: &Thread,
        files: &[PathBuf],
        text: &str,
    ) -> String {
        let mut label = api::prompt_label(text);
        if label.contains("model:") {
            let input =
                self.mention_tokens(kit::component::input::InputContent::new(label.clone()));
            for span in input.tokens().iter().rev() {
                label.replace_range(span.range(), span.token().label());
            }
        }
        if label.contains("](") {
            for (_, path) in
                attached_paths(&thread.cwd, files).filter(|(_, path)| path.is_relative())
            {
                if let Some(name) = path.file_name() {
                    let marker = mention(path);
                    if label.contains(&marker) {
                        label = label.replace(&marker, &name.to_string_lossy());
                    }
                }
            }
        }
        label
    }

    pub(in crate::ui) fn drop_tree_references(
        &mut self,
        drag: &TreeDrag,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (id, root) = drag.source.as_ref();
        if self.current().is_none_or(|t| t.id != *id || t.cwd != *root) {
            return;
        }
        for (path, folder) in drag.paths.iter().take(100) {
            self.remember_tree_entry(path, *folder);
        }
        let owner = self.queue_owner(*id);
        let input = self.queue_input().clone();
        let value = input.read(cx).value();
        let end = value.len();
        if let [(path, folder)] = &*drag.paths {
            self.insert_reference(owner, path, *folder, end..end, window, cx);
            return;
        }
        let mut files = self.attachments.get(&owner).cloned().unwrap_or_default();
        let mut text = String::new();
        if !value.is_empty() && !value.ends_with(char::is_whitespace) {
            text.push(' ');
        }
        for (path, _) in drag.paths.iter() {
            let full = root.join(path);
            if !files.contains(&full) {
                if files.len() >= 100 {
                    self.toast = Some("Attach up to 100 files per prompt.".into());
                    return;
                }
                files.push(full);
            }
            text.push_str(&mention(path));
            text.push(' ');
        }
        let Ok(paths) = serde_json::to_string(&*drag.paths) else {
            return;
        };
        let group = InlineToken::new(format!("file-group:{paths}"), text);
        let added = input.update(cx, |state, cx| {
            if state
                .replace_range_with_token(end..end, group, window, cx)
                .is_err()
            {
                return false;
            }
            state.focus(window, cx);
            true
        });
        if added {
            self.attachments.insert(owner, files);
            self.files_changed(owner, cx);
        } else {
            self.toast = Some("The composer is busy. Try again once it is ready.".into());
        }
    }

    pub(in crate::ui) fn insert_reference(
        &mut self,
        owner: Id,
        path: &Path,
        folder: bool,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((_, _, input)) = self.reply_context(owner) else {
            return;
        };
        let input = input.clone();
        let thread_id = self.queue.thread(owner).unwrap_or(owner);
        let Some(thread) = self.state.threads.iter().find(|t| t.id == thread_id) else {
            return;
        };
        let full = thread.cwd.join(path);
        if self
            .attachments
            .get(&owner)
            .is_some_and(|files| files.len() >= 100 && !files.contains(&full))
        {
            self.toast = Some("Attach up to 100 files per prompt.".into());
            return;
        }
        let added = input.update(cx, |state, cx| {
            let text = state.value();
            if text.get(range.clone()).is_none() {
                return false;
            }
            let mut marker = mention(path);
            if range.start > 0 && !text[..range.start].ends_with(char::is_whitespace) {
                marker.insert(0, ' ');
            }
            if !text[range.end..].starts_with(char::is_whitespace) {
                marker.push(' ');
            }
            if state
                .replace_range_with_token(range, token(path, folder, marker), window, cx)
                .is_err()
            {
                return false;
            }
            state.focus(window, cx);
            true
        });
        if added {
            self.add_file(owner, full, cx);
        }
    }

    pub(in crate::ui) fn visible_attachments<'a>(
        &self,
        id: Id,
        files: &'a [PathBuf],
        cx: &App,
    ) -> std::borrow::Cow<'a, [PathBuf]> {
        if files.is_empty() {
            return files.into();
        }
        let Some((_, _, input)) = self.reply_context(id) else {
            return files.into();
        };
        let Some(thread) = self.current() else {
            return files.into();
        };
        let mut visible = std::borrow::Cow::Borrowed(files);
        for span in input.read(cx).tokens() {
            if let Some((path, _)) = target(span.token().id()) {
                let full = thread.cwd.join(path);
                visible.to_mut().retain(|p| p != &full);
            }
        }
        visible
    }

    pub(in crate::ui) fn open_reference(
        &mut self,
        owner: Id,
        event: &kit::component::input::InlineTokenClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let id = event.token().id();
        if id.starts_with("model:") {
            self.model_preview = Some((event.token().clone(), event.bounds()));
            cx.notify();
            return true;
        }
        if let Some(project) = id
            .strip_prefix("project:")
            .and_then(|s| s.parse::<Id>().ok())
        {
            if let Some(project) = self.state.projects.iter().find(|p| p.id == project) {
                let path = project.path.clone();
                if self.current().is_some_and(|t| t.cwd == path) {
                    self.open_panel(Panel::Files);
                } else {
                    self.browse_reference_folder(path);
                }
                cx.notify();
            }
            return true;
        }
        if id.starts_with("unbound-thread:") || id.starts_with("machine:") {
            return true;
        }
        if let Some(thread) = super::thread::token_reference(id) {
            self.open_thread_reference(thread, window, cx);
            return true;
        }
        let Some((path, folder)) = target(id) else {
            return false;
        };
        // Opening an inline attachment should not leave the next keystroke
        // poised to delete it, including when it opens in a separate panel.
        let caret = self.attachment_transfers.preview_caret.take();
        if let Some((_, _, input)) = self.reply_context(owner) {
            let end = event.range().end;
            let cursor = caret
                .filter(|(id, _)| *id == owner && matches!(event.click(), ClickEvent::Mouse(_)))
                .map(|(_, cursor)| cursor)
                .filter(|&i| input.read(cx).value().is_char_boundary(i))
                .unwrap_or(end);
            input.update(cx, |state, cx| state.set_selected_range(cursor..cursor, cx));
        }
        self.open_attachment_path(owner, path, folder, window, cx);
        true
    }
}

// Measure the visible label and icon, rather than the serialized path.
pub(in crate::ui) fn compact(input: &TextareaState) -> SharedString {
    let text = input.value();
    let mut short = String::new();
    let mut last = 0;
    for span in input.tokens() {
        if target(span.token().id()).is_some()
            || span.token().id().starts_with("thread:")
            || span.token().id().starts_with("machine:")
            || span.token().id().starts_with("unbound-thread:")
            || span.token().id().starts_with("model:")
            || span.token().id().starts_with("project:")
        {
            short.push_str(&text[last..span.range().start]);
            short.push_str("\u{2003} ");
            short.push_str(span.token().label());
            last = span.range().end;
        }
    }
    if last == 0 {
        return text;
    }
    short.push_str(&text[last..]);
    short.into()
}

pub(in crate::ui) fn badge(token: &InlineToken, cx: &App) -> Option<Div> {
    if let Some(driver) = token.id().strip_prefix("model:") {
        return Some(
            row()
                .h(px(18.))
                .min_w_0()
                .gap(px(3.))
                .font_weight(weight())
                .child(
                    provider_icon(driver)
                        .size(px(14.))
                        .when(driver == "Codex", |s| {
                            s.text_color(Theme::global(cx).foreground)
                        }),
                )
                .child(div().min_w_0().truncate().child(token.label().clone())),
        );
    }
    let (path, folder) = if token.id().starts_with("project:") {
        (Path::new(""), true)
    } else {
        target(token.id())?
    };
    let dark = Theme::global(cx).is_dark();
    let staged = StagedFile::from_path(path).is_some();
    Some(
        row()
            .min_w_0()
            .h(px(18.))
            .gap(px(3.))
            .text_color(rgb(if dark { 0x0d9ab4 } else { 0x006579 }))
            .when(staged, |s| {
                s.text_color(Theme::global(cx).foreground)
                    .child(icon("paperclip").size(px(14.)))
            })
            .when(folder, |s| {
                s.child(icon("folder").size(px(14.)).text_color(rgb(0x999999)))
            })
            .when(!folder && !staged, |s| {
                s.child(panels::file_icon(path, 14., dark))
            })
            .child(div().min_w_0().truncate().child(token.label().clone())),
    )
}

pub(in crate::ui) fn chip(
    token: &InlineTokenContext,
    root: Option<&Path>,
    workspace: &WeakEntity<Workspace>,
    owner: Id,
    cx: &App,
) -> Option<Div> {
    if token.token().id().starts_with("model:") || token.token().id().starts_with("project:") {
        let badge = badge(token.token(), cx)?
            .id(("mention", token.range().start))
            .max_w(token.available_width())
            .cursor_pointer()
            .hover(|s| s.underline())
            .when(token.is_selected(), |s| {
                s.relative().underline().child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(px(5.))
                        .border_2()
                        .border_color(rgb(0x346bf1)),
                )
            });
        let badge = if token.token().id().starts_with("project:") {
            let marker = token.token().text();
            let path = marker
                .rsplit_once("](")
                .and_then(|(_, s)| s.strip_suffix(')'))
                .unwrap_or(marker);
            let hint = percent_encoding::percent_decode_str(path)
                .decode_utf8_lossy()
                .into_owned();
            chat::action_hint(badge, hint)
        } else {
            badge
        };
        return Some(row().h(token.line_height()).child(badge));
    }
    let (path, folder) = target(token.token().id())?;
    let staged = StagedFile::from_path(path);
    let hint = staged
        .as_ref()
        .map_or_else(|| path.display().to_string(), |f| f.name.clone());
    let file = root.filter(|_| !folder).map(|dir| dir.join(path));
    let badge = badge(token.token(), cx)?
        .id(("inline-reference", token.range().start))
        .map(|s| {
            let workspace = workspace.clone();
            s.capture_any_mouse_down(move |_, _, cx| {
                let _ = workspace.update(cx, |ws, cx| {
                    ws.attachment_transfers.preview_caret = ws
                        .reply_context(owner)
                        .map(|(_, _, input)| (owner, input.read(cx).cursor()));
                });
            })
        })
        .max_w(token.available_width())
        .cursor_pointer()
        .hover(|s| s.underline())
        .when(token.is_selected(), |s| {
            s.relative()
                .underline()
                .rounded(px(5.))
                .bg(rgba(0x0036aa46))
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(px(5.))
                        .border_2()
                        .border_color(rgb(0x346bf1)),
                )
                .when(Theme::global(cx).is_dark() && staged.is_none(), |s| {
                    s.text_color(rgb(0x0985b8))
                })
        });
    let tip = chat::deferred_hint(badge, move || {
        // Only stat the chosen path on hover. A long prompt can contain
        // many references and gets laid out on every keystroke.
        if let Some(meta) = file.as_ref().and_then(|p| p.metadata().ok()) {
            format!("{hint} · {} KB", meta.len().div_ceil(1024).max(1)).into()
        } else {
            hint.clone().into()
        }
    });
    Some(
        row()
            .h(token.line_height())
            .max_w(token.available_width())
            .child(tip),
    )
}
