use super::*;

pub(super) struct Form {
    project: Id,
    input: Entity<InputState>,
    folder: String,
    entries: Vec<String>,
    pending: Option<u64>,
    listing: Option<u64>,
    error: Option<String>,
    scroll: ScrollHandle,
}

fn parent(path: &str) -> String {
    let mut result = path.trim_end_matches('/').to_owned();
    result.truncate(result.rfind('/').map_or(0, |i| i + 1));
    result
}

impl Workspace {
    pub(super) fn repositories_section(&self, id: Id, cx: &Context<Self>) -> Div {
        let mut rows = Vec::new();
        for member in self.settings_checkout_ids(id) {
            let Some(project) = self.settings_project(member) else {
                continue;
            };
            let full = project.folders.len() >= 128;
            let add = self
                .settings_button(format!("add-folder-{member}"), cx, move |this, win, cx| {
                    if !full {
                        this.add_tracked_folder(member, win, cx);
                    }
                })
                .h(px(24.))
                .px(px(7.))
                .gap(px(4.))
                .text_size(px(12.))
                .when_some(
                    self.preferences
                        .tracked_trigger
                        .as_ref()
                        .filter(|(id, _)| *id == member),
                    |s, (_, focus)| {
                        s.track_focus(focus)
                            .focus_visible(|s| s.border_color(self.settings_accent()))
                    },
                )
                .when(full, |s| s.opacity(0.5).cursor_default())
                .when(!full, |s| s.tab_index(0))
                .child(icon("plus").size(px(14.)).text_color(self.fg()))
                .child("Add folder");
            rows.push(self.settings_row(
                self.machine().to_owned(),
                project.path.display().to_string(),
                add,
            ));
            if project.folders.is_empty() {
                rows.push(div().px(self.settings_inset()).py(px(8.)).text_color(self.dim())
                    .when(self.preferences.phone,|s|s.text_size(px(16.)).line_height(px(24.)))
                    .child("Repositories inside this folder are part of the project as soon as they are there. Add a folder to bring in one from somewhere else."));
            }
            for (i, folder) in project.folders.into_iter().enumerate() {
                let label = folder
                    .path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_string();
                let original = folder.path.to_string_lossy().to_string();
                let display = folder
                    .path
                    .strip_prefix(&project.path)
                    .unwrap_or(&folder.path)
                    .display()
                    .to_string();
                let badge = if folder.missing {
                    "Missing"
                } else if folder.git {
                    "Git repository"
                } else {
                    "Folder"
                };
                let chip = small()
                    .px(px(5.))
                    .h(px(17.))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(self.edge())
                    .text_size(px(10.))
                    .line_height(px(15.))
                    .when(folder.missing, |s| s.text_color(rgb(0xfbbf24)))
                    .child(badge);
                let content = col()
                    .min_w_0()
                    .flex_1()
                    .gap(px(4.))
                    .child(
                        row()
                            .gap(px(8.))
                            .child(div().truncate().font_weight(weight()).child(label.clone()))
                            .child(chip),
                    )
                    .child(
                        small()
                            .font_family(self.code_font().to_owned())
                            .truncate()
                            .text_color(self.dim())
                            .child(display),
                    );
                let row =
                    self.setting_layout()
                        .py(px(8.))
                        .child(content)
                        .when(!folder.discovered, |s| {
                            s.child(
                                self.settings_click(
                                    format!("untrack-{member}-{i}"),
                                    cx,
                                    move |this, _, _| {
                                        this.request(Request::TrackFolder {
                                            project: member,
                                            path: original.clone(),
                                            add: false,
                                        });
                                    },
                                )
                                .aria_label(format!("Remove {label} from the project"))
                                .h(px(24.))
                                .text_size(px(12.))
                                .px(px(8.))
                                .tab_index(0)
                                .child("Remove"),
                            )
                        });
                rows.push(row);
            }
        }
        self.section("Repositories", rows).mt(px(-8.))
    }

    fn add_tracked_folder(&mut self, project: Id, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.settings_project(project) else {
            return;
        };
        let initial = parent(&p.path.to_string_lossy());
        self.preferences.tracked_trigger = Some((project, cx.focus_handle()));
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("/path/to/repository"));
        input.update(cx, |field, cx| {
            field.set_value(initial, window, cx);
            field.set_scroll_offset(point(px(-1_000_000.), px(0.)), cx);
            field.focus(window, cx);
        });
        cx.subscribe(&input, |this, field, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change)
                && this
                    .preferences
                    .tracked
                    .as_ref()
                    .is_some_and(|f| f.input == field)
            {
                this.lookup_tracked(cx);
            }
        })
        .detach();
        self.preferences.dialog = Some(Dialog::Tracked);
        self.preferences.tracked = Some(Form {
            project,
            input: input.clone(),
            folder: String::new(),
            entries: vec![],
            listing: None,
            pending: None,
            error: None,
            scroll: Default::default(),
        });
        self.lookup_tracked(cx);
    }

    fn lookup_tracked(&mut self, cx: &mut Context<Self>) {
        let Some(f) = &mut self.preferences.tracked else {
            return;
        };
        f.error = None;
        f.scroll.set_offset(Point::default());
        let query = f.input.read(cx).value();
        let dir = &query[..query.rfind('/').map_or(0, |i| i + 1)];
        if dir != f.folder {
            f.folder = dir.to_string();
            f.entries.clear();
            f.listing = None;
            if dir.starts_with('/') || dir.starts_with("~/") {
                match self.client.send(Request::BrowseFolders(dir.to_string())) {
                    Ok(serial) => f.listing = Some(serial),
                    Err(err) => f.error = Some(err.to_string()),
                }
            }
        }
        cx.notify();
    }

    fn save_tracked(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let Some(f) = &mut self.preferences.tracked else {
            return;
        };
        if f.pending.is_some() {
            return;
        }
        let path = f.input.read(cx).value().trim().to_owned();
        if !(path.starts_with('/') || path.starts_with("~/"))
            || path.trim_end_matches('/').is_empty()
        {
            return;
        }
        let req = Request::TrackFolder {
            project: f.project,
            path,
            add: true,
        };
        match self.client.send(req) {
            Ok(serial) => f.pending = Some(serial),
            Err(e) => f.error = Some(e.to_string()),
        }
        cx.notify();
    }

    fn cancel_tracked(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.preferences.tracked = None;
        self.preferences.dialog = None;
        if let Some((_, button)) = &self.preferences.tracked_trigger {
            button.focus(w, cx);
        } else {
            self.focus.focus(w, cx);
        }
        cx.notify();
    }

    pub(super) fn tracked_key(
        &mut self,
        key: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match key {
            "escape" => self.cancel_tracked(w, cx),
            "enter"
                if self
                    .preferences
                    .tracked
                    .as_ref()
                    .is_some_and(|f| f.input.read(cx).focus_handle(cx).is_focused(w)) =>
            {
                self.save_tracked(w, cx)
            }
            _ => return false,
        }
        true
    }

    pub(in crate::ui) fn tracked_response(
        &mut self,
        serial: Option<u64>,
        event: &api::Event,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if matches!(event, api::Event::Disconnected(_))
            && let Some(form) = &mut self.preferences.tracked
        {
            form.listing = None;
            if form.pending.take().is_some() {
                form.error =
                    Some("Connection lost. Check the list before adding the folder again.".into());
            }
            return false;
        }
        let (Some(f), Some(serial)) = (&mut self.preferences.tracked, serial) else {
            return false;
        };
        if f.listing == Some(serial) {
            f.listing = None;
            match event {
                api::Event::Folders(entries) => f.entries = entries.clone().unwrap_or_default(),
                api::Event::Error(e) => f.error = Some(e.clone()),
                _ => (),
            }
        } else if f.pending == Some(serial) {
            f.pending = None;
            if let api::Event::Error(e) = event {
                self.tracked_folder_failure(e.clone(), cx);
            } else if self.preferences.dialog == Some(Dialog::Tracked) {
                self.cancel_tracked(w, cx);
            }
        } else {
            return false;
        }
        cx.notify();
        true
    }

    pub(super) fn tracked_dialog(&self, w: &Window, cx: &Context<Self>) -> Stateful<Div> {
        let Some(f) = self.preferences.tracked.as_ref() else {
            return div().id("tracked-closed");
        };
        let phone = self.preferences.phone;
        let query = f.input.read(cx).value();
        let leaf = query.rsplit('/').next().unwrap_or("").to_lowercase();
        let enabled = f.pending.is_none()
            && (query.starts_with('/') || query.starts_with("~/"))
            && !query.trim_end_matches('/').is_empty();
        let mut paths = Vec::new();
        if f.folder != "/" && f.folder != "~/" && !f.folder.is_empty() {
            paths.push(("..".to_string(), parent(&f.folder)));
        }
        paths.extend(
            f.entries
                .iter()
                .filter(|s| {
                    s.to_lowercase().contains(&leaf)
                        && (!s.starts_with('.') || leaf.starts_with('.'))
                })
                .map(|name| (name.clone(), format!("{}{name}/", f.folder))),
        );
        let mut listing = col().min_h(px(176.)).mx(px(-8.)).pt(px(16.));
        let hidden = paths.len().saturating_sub(100);
        for (i, (name, dest)) in paths.into_iter().take(100).enumerate() {
            let button = self
                .settings_click(format!("tracked-folder-{i}"), cx, move |this, w, cx| {
                    if let Some(form) = &this.preferences.tracked {
                        form.input.update(cx, |field, cx| {
                            field.set_value(dest.clone(), w, cx);
                        });
                        this.lookup_tracked(cx);
                    }
                })
                .tab_index(0)
                .justify_start()
                .px(px(8.))
                .h(px(32.))
                .gap(px(8.))
                .font_weight(FontWeight::NORMAL)
                .focus_visible(|s| s.border_1().border_color(self.settings_accent()))
                .child(icon("folder").text_color(self.dim()))
                .child(div().truncate().child(name));
            listing = listing.child(button);
        }
        if let Some(error) = &f.error {
            listing = listing.child(div().px(px(8.)).text_color(self.dim()).child(error.clone()));
        } else if f.listing.is_some() {
            listing = listing.child(
                div()
                    .px(px(8.))
                    .text_color(self.dim())
                    .child("Loading folders…"),
            );
        } else if hidden > 0 {
            listing = listing.child(
                small()
                    .px(px(8.))
                    .text_color(self.dim())
                    .child(format!("{hidden} more. Keep typing to narrow the list.")),
            );
        }
        let active = f.input.read(cx).focus_handle(cx).is_focused(w);
        let input = row()
            .h(px(if phone { 36. } else { 32. }))
            .min_w_0()
            .rounded(px(8.))
            .bg(self.surface().opacity(0.5))
            .border_1()
            .border_color(if active {
                self.settings_accent()
            } else {
                self.edge()
            })
            .when(active, |s| {
                s.shadow(vec![BoxShadow {
                    color: self.settings_accent().opacity(0.24).into(),
                    offset: Point::default(),
                    blur_radius: px(0.),
                    spread_radius: px(4.),
                    inset: true,
                }])
            })
            .font_family(self.code_font().to_owned())
            .font_weight(FontWeight::NORMAL)
            .child(
                Input::new(&f.input)
                    .aria_label("Folder path")
                    .appearance(false)
                    .bordered(false)
                    .w_full()
                    .text_size(px(if phone { 16. } else { 14. })),
            );
        let header = col()
            .gap(px(8.))
            .child(title("Add folder").text_size(px(20.)).line_height(px(28.)))
            .child(
                div()
                    .pr(px(18.))
                    .text_color(self.dim())
                    .child("Track a repository or folder anywhere on this project's machine."),
            )
            .child(
                div()
                    .mt(px(4.))
                    .font_weight(weight())
                    .line_height(px(16.))
                    .when(phone, |s| s.text_size(px(16.)).line_height(px(20.)))
                    .child("Folder path"),
            )
            .child(input);
        let body = col()
            .id("tracked-body")
            .min_h_0()
            .px(px(24.))
            .py(px(24.))
            .overflow_y_scroll()
            .track_scroll(&f.scroll)
            .child(header.flex_none())
            .child(listing.flex_none());
        let cancel = self
            .settings_button("tracked-cancel", cx, Self::cancel_tracked)
            .tab_index(0)
            .px(px(12.))
            .h(px(32.))
            .when(phone, |s| s.w_full().h(px(36.)))
            .child("Cancel");
        let save = self
            .settings_control("tracked-save", cx, Self::save_tracked)
            .when(enabled, |s| s.tab_index(0))
            .when(!enabled, |s| s.opacity(0.5).cursor_default())
            .px(px(12.))
            .h(px(32.))
            .when(phone, |s| s.w_full().h(px(36.)))
            .bg(self.settings_accent())
            .text_color(rgb(0xffffff))
            .child("Add folder");
        let footer = (if phone {
            col().child(save).child(cancel)
        } else {
            row().justify_end().child(cancel).child(save)
        })
        .px(px(24.))
        .py(px(16.))
        .gap(px(8.))
        .border_t_1()
        .border_color(self.settings_line())
        .flex_none()
        .bg(self.surface().opacity(0.5));
        let width = if phone {
            unscale_px(w.viewport_size().width)
        } else {
            512.
        };
        let panel = col()
            .id("tracked-panel")
            .relative()
            .w(px(width))
            .max_h_full()
            .rounded(px(16.))
            .overflow_hidden()
            .border_1()
            .border_color(self.settings_line())
            .bg(self.bg())
            .when(phone, |s| s.rounded_none().border_0().border_t_1())
            .text_size(px(14.))
            .line_height(px(20.))
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(body)
            .child(
                self.settings_click("tracked-close", cx, Self::cancel_tracked)
                    .aria_label("Close")
                    .absolute()
                    .top(px(12.))
                    .right(px(12.))
                    .size(px(24.))
                    .child(icon("x")),
            )
            .child(footer);
        col()
            .id("tracked-overlay")
            .absolute()
            .inset_0()
            .items_center()
            .justify_center()
            .p(px(16.))
            .when(phone, |s| s.p_0().pt(px(48.)).justify_end())
            .occlude()
            .bg(self.dialog_tint(true, 0x000000b0))
            .on_click(cx.listener(|this, _, w, cx| {
                cx.stop_propagation();
                this.cancel_tracked(w, cx);
            }))
            .child(panel)
    }
}
