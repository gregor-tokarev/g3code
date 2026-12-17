use super::*;
use registry::{Extension, SORTS};
use std::sync::Arc;

#[derive(Default)]
pub(super) struct Community {
    request: Option<Arc<()>>,
    results: Vec<Extension>,
    icons: Vec<Option<Arc<Image>>>,
    sort: usize,
    menu: bool,
    searched: bool,
    pending: Option<usize>,
    installing: Option<usize>,
    error: Option<String>,
}
impl Community {
    fn active(&self, token: &std::sync::Weak<()>) -> bool {
        self.request
            .as_ref()
            .is_some_and(|r| Arc::downgrade(r).ptr_eq(token))
    }
    pub(super) fn cancel(&mut self) -> bool {
        if self.pending.take().is_some() {
            return true;
        }
        std::mem::take(&mut self.menu)
    }
    pub(super) fn loading(&self) -> bool {
        self.request.is_some() && self.installing.is_none()
    }
}

impl Workspace {
    pub(super) fn community_search(&mut self, immediate: bool, cx: &mut Context<Self>) {
        let Some(f) = self.preferences.themes.import.as_mut() else {
            return;
        };
        let state = &mut f.community;
        if state.installing.is_some() {
            return;
        }
        let sort = state.sort;
        let query = f.search.read(cx).value().trim().to_owned();
        if !immediate || query.is_empty() {
            *state = Community {
                sort,
                ..Community::default()
            };
        }
        state.menu = false;
        state.error = None;
        if query.is_empty() {
            cx.notify();
            return;
        }
        let request = Arc::new(());
        let weak_request = Arc::downgrade(&request);
        state.request = Some(request);
        cx.spawn(async move |weak, cx| {
            if !immediate {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(350))
                    .await;
            }
            if weak_request.strong_count() == 0 {
                return;
            }
            let token = weak_request.clone();
            let response = cx
                .background_executor()
                .spawn(async move { registry::search(&query, sort, token) })
                .await;
            let _ = weak.update(cx, |s, cx| {
                let Some(f) = s.preferences.themes.import.as_mut() else {
                    return;
                };
                let state = &mut f.community;
                if !state.active(&weak_request) {
                    return;
                }
                state.request = None;
                match response {
                    Ok(mut extensions) => {
                        state.icons = extensions
                            .iter_mut()
                            .map(|ext| {
                                ext.icon.take().map(|bytes| {
                                    let format = if bytes.starts_with(b"\x89PNG") {
                                        ImageFormat::Png
                                    } else {
                                        ImageFormat::Jpeg
                                    };
                                    Arc::new(Image::from_bytes(format, bytes))
                                })
                            })
                            .collect();
                        state.results = extensions;
                        state.searched = true;
                    }
                    Err(e) => state.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    fn install_extension(
        &mut self,
        index: usize,
        confirmed: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let library = self.saved_themes();
        let Some(f) = self.preferences.themes.import.as_mut() else {
            return;
        };
        let state = &mut f.community;
        if state.request.is_some() {
            return;
        }
        let Some(ext) = state.results.get(index).cloned() else {
            return;
        };
        let collection = ext.collection.clone();
        let installed = library.iter().any(|t| t.in_collection(&collection));
        if installed && !confirmed {
            state.pending = Some(index);
            cx.notify();
            return;
        }
        state.pending = None;
        state.error = None;
        state.installing = Some(index);
        let request = Arc::new(());
        let weak_request = Arc::downgrade(&request);
        state.request = Some(request);
        cx.spawn_in(w, async move |weak, cx| {
            let token = weak_request.clone();
            let response = cx
                .background_executor()
                .spawn(async move { registry::install(&ext, token) })
                .await;
            let _ = weak.update_in(cx, |s, w, cx| {
                let current = s.saved_themes();
                let Some(f) = s.preferences.themes.import.as_mut() else {
                    return;
                };
                let state = &mut f.community;
                if !state.active(&weak_request) {
                    return;
                }
                state.request = None;
                state.installing = None;
                cx.notify();
                let items = match response {
                    Ok(items) => items,
                    Err(e) => {
                        state.error = Some(e.to_string());
                        return;
                    }
                };
                if !Rc::ptr_eq(&library, &current)
                    || items.iter().any(|t| {
                        current
                            .iter()
                            .any(|v| v.id == t.id && !v.in_collection(&collection))
                    })
                {
                    state.error = Some("Your installed themes changed. Try again.".into());
                    return;
                }
                let mut next = current
                    .iter()
                    .filter(|t| !t.in_collection(&collection))
                    .cloned()
                    .collect::<Vec<_>>();
                next.extend_from_slice(&items);
                for key in ["theme-name", "theme-dark", "theme-light"] {
                    let prefs = &mut s.state.options.preferences;
                    if let Some(id) = prefs.get(key).and_then(|v| v.strip_prefix("user:"))
                        && current
                            .iter()
                            .any(|t| t.id == id && t.in_collection(&collection))
                        && !items.iter().any(|t| t.id == id)
                    {
                        prefs.insert(key.into(), "T3 Code".into());
                    }
                }
                s.write_theme_library(&next);
                s.save_device_theme();
                s.import_notice(&items, false, installed, cx);
                s.dismiss_theme_layer(w, cx);
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn community_results(
        &self,
        f: &Import,
        popular: Div,
        phone: bool,
        cx: &Context<Self>,
    ) -> Div {
        let state = &f.community;
        if state.loading() && !state.searched {
            return row()
                .h(px(80.))
                .justify_center()
                .gap(px(8.))
                .text_color(self.dim())
                .child(icon("loader-circle").size(px(16.)))
                .child("Searching themes...");
        }
        let mut content = col().gap(px(12.)).flex_none().child(
            row()
                .when(phone, |s| s.flex_col().items_start())
                .gap(px(8.))
                .w_full()
                .child(popular.when(!phone, |s| s.flex_1().min_w_0()))
                .when(!state.results.is_empty(), |s| {
                    s.child(
                        row()
                            .gap(px(8.))
                            .child(small().text_color(self.dim()).child("Sort"))
                            .child(
                                self.settings_button("theme-sort", cx, |s, _, _| {
                                    if let Some(f) = s.preferences.themes.import.as_mut() {
                                        f.community.menu = !f.community.menu;
                                    }
                                })
                                .tab_index(0)
                                .w(px(160.))
                                .text_size(px(12.))
                                .aria_label("Sort themes")
                                .child(SORTS[state.sort].0)
                                .child(spacer())
                                .child(icon("chevron-down").size(px(14.)))
                                .when(state.menu, |s| {
                                    s.child(
                                        deferred(
                                            col()
                                                .id("theme-sort-options")
                                                .occlude()
                                                .absolute()
                                                .top(px(32.))
                                                .right_0()
                                                .w(px(184.))
                                                .p(px(4.))
                                                .rounded(px(10.))
                                                .bg(self.surface())
                                                .border_1()
                                                .border_color(self.edge())
                                                .shadow_lg()
                                                .on_mouse_down_out(cx.listener(|s, _, _, cx| {
                                                    if let Some(f) =
                                                        s.preferences.themes.import.as_mut()
                                                    {
                                                        f.community.menu = false;
                                                    }
                                                    cx.notify();
                                                }))
                                                .children(SORTS.iter().enumerate().map(
                                                    |(idx, (label, _))| {
                                                        self.settings_click(
                                                            format!("theme-sort-{idx}"),
                                                            cx,
                                                            move |s, _, cx| {
                                                                if let Some(f) = s
                                                                    .preferences
                                                                    .themes
                                                                    .import
                                                                    .as_mut()
                                                                {
                                                                    f.community.sort = idx;
                                                                }
                                                                s.community_search(true, cx);
                                                            },
                                                        )
                                                        .tab_index(0)
                                                        .px(px(8.))
                                                        .justify_start()
                                                        .child(*label)
                                                    },
                                                )),
                                        )
                                        .priority(5),
                                    )
                                }),
                            ),
                    )
                }),
        );
        if let Some(error) = &state.error {
            content = content.child(
                div()
                    .rounded(px(10.))
                    .p(px(12.))
                    .bg(rgba(0xef44441d))
                    .text_color(rgb(0xef5555))
                    .child(error.clone()),
            );
        }
        if !state.searched {
            return content;
        }
        if state.results.is_empty() {
            return content.child(
                col()
                    .h(px(160.))
                    .items_center()
                    .justify_center()
                    .gap(px(4.))
                    .rounded(px(14.))
                    .border_1()
                    .border_color(self.edge())
                    .child(
                        div()
                            .font_weight(weight())
                            .child("No supported open-source themes found"),
                    )
                    .child(
                        small()
                            .text_color(self.dim())
                            .child("Try a broader search."),
                    ),
            );
        }
        let library = self.saved_themes();
        let columns = if phone { 1 } else { 2 };
        let mut grid = col().gap(px(8.)).flex_none();
        for start in (0..state.results.len()).step_by(columns) {
            let mut line = row().gap(px(8.));
            for i in start..start + columns {
                let Some(item) = state.results.get(i) else {
                    line = line.child(spacer().px(px(13.)));
                    continue;
                };
                let update = library.iter().any(|t| t.in_collection(&item.collection));
                let installing = state.installing == Some(i);
                let label = match (update, installing) {
                    (true, true) => "Updating...",
                    (true, false) => "Update",
                    (false, true) => "Installing...",
                    _ => "Install",
                };
                let downloads = item.downloads;
                let count = if downloads >= 1_000_000 {
                    format!("{:.1}M", downloads as f64 / 1e6)
                } else if downloads >= 1000 {
                    format!("{:.1}K", downloads as f64 / 1e3)
                } else {
                    downloads.to_string()
                };
                line = line.child(
                    col()
                        .flex_1()
                        .min_w_0()
                        .h(px(146.))
                        .p(px(12.))
                        .gap(px(12.))
                        .rounded(px(12.))
                        .bg(self.surface().opacity(0.6))
                        .border_1()
                        .border_color(self.edge().opacity(0.7))
                        .child(
                            row()
                                .gap(px(12.))
                                .child(
                                    row()
                                        .size(px(40.))
                                        .justify_center()
                                        .rounded(px(9.))
                                        .overflow_hidden()
                                        .bg(self.surface())
                                        .child(if let Some(icon) = &state.icons[i] {
                                            img(icon.clone()).size_full().into_any_element()
                                        } else {
                                            icon("palette").size(px(20.)).into_any_element()
                                        }),
                                )
                                .child(
                                    col()
                                        .flex_1()
                                        .min_w_0()
                                        .child(
                                            div()
                                                .truncate()
                                                .font_weight(weight())
                                                .child(item.name.clone()),
                                        )
                                        .child(small().truncate().text_color(self.dim()).child(
                                            format!("{} · {count} downloads", item.publisher),
                                        )),
                                ),
                        )
                        .child(
                            small()
                                .text_color(self.dim())
                                .line_height(px(16.))
                                .line_clamp(2)
                                .h(px(32.))
                                .overflow_hidden()
                                .child(if item.description.is_empty() {
                                    "A community color theme for your editor.".into()
                                } else {
                                    item.description.clone()
                                }),
                        )
                        .child(
                            row()
                                .when_some(item.source.clone(), |s, url| {
                                    s.child(
                                        self.settings_click(
                                            format!("theme-source-{i}"),
                                            cx,
                                            move |_, _, cx| cx.open_url(&url),
                                        )
                                        .aria_label(format!("View source for {}", item.name))
                                        .tab_index(0)
                                        .size(px(22.))
                                        .child(icon("external-link").size(px(14.))),
                                    )
                                })
                                .child(spacer())
                                .child(
                                    self.settings_button(
                                        format!("theme-install-{i}"),
                                        cx,
                                        move |s, w, cx| s.install_extension(i, false, w, cx),
                                    )
                                    .tab_index(0)
                                    .h(px(24.))
                                    .text_size(px(12.))
                                    .aria_label(format!("{label} {}", item.name))
                                    .when(state.installing.is_some(), |s| s.opacity(0.6))
                                    .child(
                                        icon(if installing {
                                            "loader-circle"
                                        } else if update {
                                            "refresh-cw"
                                        } else {
                                            "package-plus"
                                        })
                                        .size(px(14.)),
                                    )
                                    .child(label),
                                ),
                        ),
                );
            }
            grid = grid.child(line);
        }
        content.child(grid)
    }
    pub(super) fn community_update(&self, f: &Import, cx: &Context<Self>) -> Option<AnyElement> {
        let index = f.community.pending?;
        let theme = f.community.results.get(index)?;
        let panel=col().w(px(512.)).max_w(relative(0.96)).rounded(px(16.)).overflow_hidden().border_1().border_color(self.edge()).bg(self.bg())
            .child(col().p(px(24.)).gap(px(8.)).child(div().font_weight(FontWeight::SEMIBOLD).text_size(px(20.)).child(format!("Update “{}”?",theme.name)))
                .child(div().text_color(self.dim()).child("This replaces its installed variants, including any local edits. Variants no longer in the extension will be removed.")))
            .child(row().justify_end().gap(px(8.)).p(px(16.)).bg(self.surface()).child(self.settings_button("theme-update-cancel",cx,|s,_,_|{
                if let Some(f)=s.preferences.themes.import.as_mut(){f.community.pending=None;}
            }).tab_index(0).child("Cancel")).child(self.settings_button("theme-update",cx,move|s,w,cx|s.install_extension(index,true,w,cx))
                .tab_index(0).bg(self.settings_accent()).child("Update theme")));
        Some(self.theme_modal(panel, cx))
    }
}
