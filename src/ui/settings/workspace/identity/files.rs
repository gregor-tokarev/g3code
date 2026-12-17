use super::*;
use std::path::Path;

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
                            "png" | "jpg" | "jpeg" | "gif" | "webp"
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
    let mut reader = image::ImageReader::open(&path)?.with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode()?.thumbnail(64, 64).into_rgba8();
    let mut pixels = image::RgbaImage::new(64, 64);
    image::imageops::overlay(
        &mut pixels,
        &image,
        i64::from((64 - image.width()) / 2),
        i64::from((64 - image.height()) / 2),
    );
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
