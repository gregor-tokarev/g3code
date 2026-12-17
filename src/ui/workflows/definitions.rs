use super::*;
use kit::component::input::GutterStyle;

const TEMPLATE: &str = r#"const { workflow, step, agent, ask, stop } = T3;

workflow(
  "my-workflow",
  { version: 1, payload: Schema.Struct({}) },
  Effect.fn(function* () {
    // yield* agent("first", { project: "/path/to/project", brief: "What to do." });
  }),
);
"#;

impl Workspace {
    pub(super) fn workflow_create(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = &mut self.workflows else {
            return;
        };
        let mut file = page.name.read(cx).value().trim().to_owned();
        if file.is_empty() {
            return;
        }
        if ![".ts", ".mts", ".js", ".mjs"]
            .iter()
            .any(|ext| file.ends_with(ext))
        {
            file.push_str(".ts");
        }
        page.creating = false;
        page.name.update(cx, |q, cx| q.set_value("", w, cx));
        self.focus.focus(w, cx);
        if page.data.files.iter().any(|f| f.file == file) {
            self.workflow_send(Command::Read(file));
        } else {
            self.workflow_edit(file, None, w, cx);
        }
    }
    pub(super) fn workflow_edit(
        &mut self,
        file: String,
        source: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(page) = &mut self.workflows else {
            return;
        };
        let value = source.as_deref().unwrap_or(TEMPLATE).to_owned();
        let revision = page
            .data
            .files
            .iter()
            .find(|f| f.file == file)
            .map(|f| f.revision.clone())
            .unwrap_or_default();
        let input = cx.new(|cx| {
            EditorState::new(window, cx)
                .language(if file.ends_with("js") { "js" } else { "ts" })
                .scroll_beyond_last_line(Some(0))
                .folding(false)
                .indent_guides(false)
                .active_line_only_when_focused(true)
                .soft_wrap(false)
                .default_value(value)
        });
        cx.subscribe(&input, |_, _, _: &InputEvent, cx| cx.notify())
            .detach();
        page.draft = Some(Draft {
            file,
            input,
            baseline: source,
            revision,
            stale: None,
            saved: false,
        });
        self.focus.focus(window, cx);
    }
    pub(super) fn workflow_save(&mut self, cx: &mut Context<Self>) {
        if let Some(page) = &self.workflows
            && !page.saving()
            && !page.read_only
            && let Some(d) = page.draft.as_ref().filter(|draft| draft.dirty(cx))
        {
            self.workflow_send(Command::Save {
                file: d.file.clone(),
                source: d.input.read(cx).value().to_string(),
                previous: d.stale.clone().or_else(|| d.baseline.clone()),
            });
        }
    }

    pub(super) fn definitions_header(&self, header: Div, page: &Page, cx: &Context<Self>) -> Div {
        let header = header
            .child(div().mx(px(4.)).text_color(self.dim()).child("/"))
            .child(
                self.workflow_button("wf-list", cx, |this, w, cx| {
                    this.workflow_route(true, w, cx)
                })
                .text_color(if page.draft.is_some() {
                    self.dim()
                } else {
                    self.fg()
                })
                .child("Definitions"),
            );
        let Some(d) = &page.draft else {
            return header.child(drag_region(cx));
        };
        let checking = page.data.files.iter().find(|f| f.file == d.file);
        let dirty = d.dirty(cx);
        let status = if self.disconnected {
            "Not connected"
        } else if page.saving() {
            "Checking…"
        } else if dirty {
            "Unsaved changes"
        } else if d.saved
            && page.error.is_none()
            && checking.is_some_and(|f| f.error.is_none() && !f.names.is_empty())
        {
            "Saved and running"
        } else {
            ""
        };
        let can_save = dirty && !self.disconnected && !page.saving() && !page.read_only;
        header
            .child(div().mx(px(4.)).text_color(self.dim()).child("/"))
            .child(
                div()
                    .mx(px(8.))
                    .font_family(self.code_font().to_owned())
                    .text_ellipsis()
                    .overflow_hidden()
                    .child(d.file.clone()),
            )
            .child(drag_region(cx))
            .child(small().text_color(self.dim()).child(status))
            .when(!page.read_only && d.baseline.is_some(), |h| {
                h.child(
                    self.workflow_button("wf-file-delete", cx, |this, _, _| {
                        if let Some(p) = &mut this.workflows
                            && !p.saving()
                        {
                            p.confirm = Some(Confirm::Delete);
                        }
                    })
                    .mx(px(6.))
                    .child("Delete"),
                )
            })
            .when(!page.read_only, |h| {
                h.child(
                    self.workflow_button("wf-file-save", cx, move |this, _, cx| {
                        if can_save {
                            this.workflow_save(cx);
                        }
                    })
                    .ml(px(8.))
                    .bg(rgb(0x3265f5))
                    .text_color(rgb(0xffffff))
                    .px(px(11.))
                    .when(!can_save, |s| s.opacity(0.55))
                    .child("Save"),
                )
            })
    }

    pub(super) fn workflow_definitions(&self, page: &Page, w: &Window, cx: &Context<Self>) -> Div {
        if let Some(d) = &page.draft {
            let mut panel = col().flex_1().min_h_0().overflow_hidden();
            if let Some(changed) = &d.stale {
                let file = d.file.clone();
                let changed = changed.clone();
                panel=panel.child(row().px(px(16.)).py(px(8.)).gap(px(12.))
                    .child("The file changed on disk while you were editing. Saving replaces that change.")
                    .child(self.workflow_button("wf-reload",cx,move|this,w,cx|this.workflow_edit(file.clone(),Some(changed.clone()),w,cx))
                        .border_1().border_color(self.workflow_border()).child("Reload")));
            }
            if let Some(error) = page
                .data
                .files
                .iter()
                .find(|f| f.file == d.file)
                .and_then(|f| f.error.as_ref())
            {
                panel=panel.child(col().px(px(16.)).py(px(8.)).border_b_1().border_color(self.edge())
                    .child(small().font_weight(weight()).text_color(rgb(0xff5252)).child("The file on disk does not load. The last version that did keeps running."))
                    .child(small().text_color(self.dim()).child(error.clone())));
            }
            let height = 16. + 20. * (d.input.read(cx).value().matches('\n').count() + 1) as f32;
            return panel.child(
                div()
                    .min_h_0()
                    .h(px(height))
                    .bg(self.surface())
                    .pl(px(2.))
                    .child(
                        Editor::new(&d.input)
                            .readonly(page.read_only)
                            .bg(self.surface())
                            .appearance(false)
                            .bordered(false)
                            .gutter_style(
                                GutterStyle::default()
                                    .with_gap(px(16.))
                                    .with_line_number_font_size(px(13.)),
                            )
                            .font_family(self.code_font().to_owned())
                            .text_size(px(13.))
                            .line_height(px(20.))
                            .size_full(),
                    ),
            );
        }
        let prefix = "Every file in ";
        let path = format!(
            "{prefix}{} defines workflows. A change to one is picked up without a restart.",
            page.data.path
        );
        let style = HighlightStyle {
            color: Some(self.fg().into()),
            ..Default::default()
        };
        let note_text = StyledText::new(path)
            .with_highlights([(prefix.len()..prefix.len() + page.data.path.len(), style)]);
        let mut note = row().items_start().gap(px(16.)).child(
            small()
                .flex_1()
                .min_w_0()
                .text_color(self.dim())
                .child(note_text),
        );
        if !page.read_only {
            if page.creating {
                note = note.child(
                    row()
                        .gap(px(6.))
                        .child(
                            row()
                                .w(px(224.))
                                .h(px(28.))
                                .bg(self.surface())
                                .border_1()
                                .border_color(
                                    if page.name.read(cx).focus_handle(cx).is_focused(w) {
                                        rgb(0x3265f5)
                                    } else {
                                        self.workflow_border()
                                    },
                                )
                                .rounded(px(8.))
                                .child(
                                    Input::new(&page.name)
                                        .appearance(false)
                                        .bordered(false)
                                        .aria_label("File name")
                                        .w_full()
                                        .h(px(26.)),
                                ),
                        )
                        .child(
                            self.workflow_button("wf-create", cx, |this, w, cx| {
                                this.workflow_create(w, cx)
                            })
                            .bg(self.surface())
                            .border_1()
                            .border_color(self.workflow_border())
                            .child("Create"),
                        ),
                );
            } else {
                note = note.child(
                    self.workflow_button("wf-new-file", cx, |this, w, cx| {
                        if let Some(p) = &mut this.workflows {
                            p.creating = true;
                            p.name.update(cx, |input, cx| {
                                input.set_value("", w, cx);
                                input.focus(w, cx);
                            });
                        }
                    })
                    .bg(self.surface())
                    .border_1()
                    .border_color(self.workflow_border())
                    .child(icon("plus"))
                    .child("New file"),
                );
            }
        }
        let mut list = col()
            .w_full()
            .max_w(px(768.))
            .px(px(24.))
            .py(px(24.))
            .gap(px(12.))
            .child(note);
        if page.data.files.is_empty() {
            list=list.child(div().border_1().border_dashed().border_color(self.edge()).rounded(px(9.)).p(px(24.)).text_center().text_color(self.dim())
                .child("No workflows yet. Make the first file here, or ask an agent to write one in that folder."));
        } else {
            let mut group = col()
                .rounded(px(10.))
                .overflow_hidden()
                .border_1()
                .border_color(self.edge());
            for (idx, file) in page.data.files.iter().enumerate() {
                let path = file.file.clone();
                let subtitle = file.error.clone().unwrap_or_else(|| file.names.join(", "));
                group = group.child(
                    self.workflow_button(format!("wf-entry-{idx}"), cx, move |this, _, _| {
                        this.workflow_send(Command::Read(path.clone()))
                    })
                    .w_full()
                    .justify_start()
                    .rounded_none()
                    .gap(px(12.))
                    .px(px(12.))
                    .h(px(56.))
                    .when(idx > 0, |d| d.border_t_1().border_color(self.edge()))
                    .child(icon("file-code-corner"))
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .font_family(self.code_font().to_owned())
                                    .child(file.file.clone()),
                            )
                            .child(
                                small()
                                    .text_color(if file.error.is_some() {
                                        rgb(0xff5a5a)
                                    } else {
                                        self.dim()
                                    })
                                    .text_ellipsis()
                                    .overflow_hidden()
                                    .child(subtitle),
                            ),
                    ),
                );
            }
            list = list.child(group);
        }
        col().flex_1().min_h_0().items_center().child(
            col()
                .id("wf-definitions")
                .w_full()
                .items_center()
                .overflow_y_scroll()
                .child(list),
        )
    }
}
