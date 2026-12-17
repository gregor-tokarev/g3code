use super::*;

impl Workspace {
    pub(super) fn select_pr_commit(
        &mut self,
        inbox: bool,
        sha: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(p) = self.preview_mut(inbox) else {
            return;
        };
        p.controls.commit = sha;
        p.controls.popup = None;
        p.tab = "Code";
        p.diff = None;
        p.diff_pending = None;
        self.load_pull_diff(inbox);
        cx.notify();
    }

    pub(super) fn pr_code(&self, p: &PullPreview, inbox: bool, cx: &Context<Self>) -> Div {
        let mut body = col().flex_1().min_h_0().min_w_0();
        let label = p
            .controls
            .commit
            .as_ref()
            .map(|sha| sha.chars().take(7).collect::<String>())
            .unwrap_or_else(|| "All commits".into());
        let mut toolbar = row()
            .h(px(40.))
            .flex_none()
            .px(px(16.))
            .gap(px(8.))
            .border_b_1()
            .border_color(self.pr_line())
            .text_size(px(12.))
            .text_color(self.dim())
            .child(
                self.pr_button("pr-commit-select", "Choose a commit")
                    .font_weight(weight())
                    .px(px(8.))
                    .text_color(self.fg())
                    .bg(self.fg().opacity(0.018))
                    .child(label)
                    .child(icon("chevron-down").size(px(12.)).text_color(self.dim()))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_pr_popup(inbox, Some(Popup::Commits), cx)
                    })),
            );
        let Some(diff) = &p.diff else {
            let msg = p.diff_error.as_deref().unwrap_or("Loading changes…");
            return body.child(toolbar).child(
                small()
                    .p(px(16.))
                    .text_color(self.dim())
                    .child(msg.to_owned()),
            );
        };
        let state = diff.read(cx);
        let files = state.files();
        let viewed = files
            .iter()
            .filter(|f| p.controls.viewed.contains(f.path().as_str()))
            .count();
        let all = files.iter().all(|f| state.is_file_collapsed(f.path()));
        let split = state.mode() == DiffMode::Split;
        let total = files.len();
        toolbar = toolbar
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .child(format!("{total} files  ·  {viewed} / {total} viewed")),
            )
            .child(spacer());
        for (key, glyph, tip) in [
            (
                "mode",
                "settings-2",
                if split {
                    "Stacked diff"
                } else {
                    "Side by side diff"
                },
            ),
            (
                "collapse",
                if all {
                    "chevrons-up-down"
                } else {
                    "chevrons-down-up"
                },
                if all { "Expand all" } else { "Collapse all" },
            ),
            ("tree", "folder-tree", "Toggle file tree"),
        ] {
            let d = diff.clone();
            toolbar = toolbar.child(
                self.pr_button(key, tip)
                    .w(px(24.))
                    .child(icon(glyph).size(px(14.)).text_color(self.dim()))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        match key {
                            "mode" => d.update(cx, |s, cx| {
                                s.set_mode(
                                    if split {
                                        DiffMode::Unified
                                    } else {
                                        DiffMode::Split
                                    },
                                    cx,
                                )
                            }),
                            "collapse" => d.update(cx, |s, cx| s.set_all_files_collapsed(!all, cx)),
                            _ => {
                                if let Some(p) = this.preview_mut(inbox) {
                                    p.controls.tree ^= true;
                                }
                            }
                        }
                        cx.notify();
                    })),
            );
        }
        body = body.child(toolbar);
        let mut content = row().flex_1().min_h_0().items_stretch();
        let over = self.over();
        if p.controls.tree {
            let mut tree = col()
                .id("pr-tree")
                .w(relative(0.34))
                .min_w(px(96.))
                .max_w(px(240.))
                .overflow_y_scroll()
                .border_r_1()
                .border_color(self.edge())
                .text_size(px(12.))
                .p(px(5.));
            for (i, file) in files.iter().enumerate() {
                let path = file.path().clone();
                let d = diff.clone();
                let (folder, name) = path.rsplit_once('/').unwrap_or(("", path.as_str()));
                tree = tree.child(
                    col()
                        .id(("pr-tree-file", i))
                        .py(px(4.))
                        .px(px(5.))
                        .rounded(px(6.))
                        .cursor_pointer()
                        .hover(move |s| s.bg(over))
                        .child(div().truncate().child(name.to_owned()))
                        .child(
                            div()
                                .text_color(self.dim())
                                .truncate()
                                .text_size(px(10.))
                                .child(folder.to_owned()),
                        )
                        .on_click(cx.listener(move |_, _, _, cx| {
                            d.update(cx, |s, cx| {
                                s.set_file_collapsed(&path, false, cx);
                                s.scroll_to_file(&path, cx);
                            })
                        })),
                );
            }
            content = content.child(tree);
        }
        let entity = diff.clone();
        let ws = cx.weak_entity();
        let face = self
            .preference(
                "interface-font",
                if cfg!(target_os = "macos") {
                    ".SystemUIFont"
                } else {
                    "Inter Variable"
                },
            )
            .to_owned();
        let fg = self.fg();
        let dim = self.dim();
        let edge = self.edge();
        let bg = self.bg();
        let green = self.pr_green();
        let red = self.pr_red();
        let viewed = p.controls.viewed.clone();
        let url = p.url.clone();
        let headers = files
            .iter()
            .filter(|f| state.is_file_collapsed(f.path()))
            .map(|f| f.path().clone())
            .collect::<HashSet<_>>();
        let header = move |file: &DiffFile| {
            let path = file.path().clone();
            let collapsed = headers.contains(&path);
            let seen = viewed.contains(path.as_str());
            let d = entity.clone();
            let toggle = path.clone();
            let owner = ws.clone();
            let url = url.clone();
            let check = row()
                .id(SharedString::from(format!("reviewed-{path}")))
                .h(px(24.))
                .gap(px(6.))
                .flex_none()
                .rounded(px(5.))
                .px(px(4.))
                .cursor_pointer()
                .text_size(px(11.))
                .text_color(dim)
                .hover(move |s| s.bg(over))
                .child(
                    row()
                        .size(px(16.))
                        .rounded(px(4.))
                        .border_1()
                        .border_color(if seen { rgb(0x2563eb) } else { edge })
                        .justify_center()
                        .bg(bg)
                        .when(seen, |s| {
                            s.bg(rgb(0x2563eb))
                                .child(icon("check").size(px(12.)).text_color(rgb(0xffffff)))
                        }),
                )
                .child("Viewed")
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    let _ = owner.update(cx, |this, cx| {
                        if let Some(p) = this.preview_mut(inbox).filter(|p| p.url == url) {
                            if seen {
                                p.controls.viewed.remove(toggle.as_str());
                            } else {
                                p.controls.viewed.insert(toggle.to_string());
                            }
                            d.update(cx, |s, cx| s.set_file_collapsed(&toggle, !seen, cx));
                            cx.notify();
                        }
                    });
                });
            let d = entity.clone();
            row()
                .id(SharedString::from(format!("pr-file-{path}")))
                .font_family(face.clone())
                .flex_none()
                .w_full()
                .h(px(32.))
                .pl(px(if all { 12. } else { 4. }))
                .pr(px(24.))
                .gap(px(8.))
                .text_size(px(12.))
                .line_height(px(16.))
                .text_color(fg)
                .bg(bg)
                .cursor_pointer()
                .hover(move |s| s.bg(over))
                .when(all, |s| {
                    s.child(
                        icon(if collapsed {
                            "chevron-right"
                        } else {
                            "chevron-down"
                        })
                        .size(px(14.))
                        .text_color(dim)
                        .mr(px(6.)),
                    )
                })
                .child(panels::diff::status_icon(file))
                .child(div().flex_1().min_w_0().truncate().child(path.clone()))
                .child(
                    row()
                        .gap(px(4.))
                        .font_family("monospace")
                        .text_size(px(10.))
                        .flex_none()
                        .child(
                            div()
                                .text_color(green)
                                .child(format!("+{}", file.additions())),
                        )
                        .child(
                            div()
                                .text_color(red)
                                .child(format!("-{}", file.deletions())),
                        ),
                )
                .child(check)
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    d.update(cx, |s, cx| s.set_file_collapsed(&path, !collapsed, cx));
                })
        };
        if all {
            let list = col()
                .id("pr-collapsed-files")
                .flex_1()
                .min_h_0()
                .min_w_0()
                .overflow_y_scroll()
                .children(files.iter().map(header));
            return body.child(content.child(list));
        }
        let view = Diff::new(diff)
            .flex_1()
            .min_w_0()
            .min_h_0()
            .h_full()
            .bg(bg)
            .border_0()
            .text_color(fg)
            .text_size(px(self.code_size()))
            .line_height(px(self.code_line_height()))
            .syntax_highlight(true)
            .soft_wrap(true)
            .render_header(move |file, _, _| header(file));
        body.child(content.child(view))
    }
}
