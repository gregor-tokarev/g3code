use super::*;
use crate::ui::textarea::TextareaSize;

pub(super) struct Import {
    pub(super) focus: provider_form::DialogFocus,
    cancel: FocusHandle,
    install: FocusHandle,
    choose: FocusHandle,
    pub(super) json: Entity<TextareaState>,
    pub(super) search: Entity<InputState>,
    pub(super) community: community::Community,
    size: TextareaSize,
    pub(super) file: Option<String>,
    pub(super) error: Option<String>,
    conflicts: Vec<Saved>,
}

impl Import {
    pub(super) fn key(&self, key: &str, w: &mut Window, cx: &mut Context<Workspace>) -> bool {
        let modifiers = w.modifiers();
        if modifiers.control || modifiers.platform || modifiers.alt {
            return false;
        }
        if key == "tab" {
            self.focus.advance(modifiers.shift, w, cx);
            if self.search.read(cx).focus_handle(cx).is_focused(w) {
                self.focus.scroll.set_offset(Point::default());
            } else if self.cancel.is_focused(w) || self.install.is_focused(w) {
                self.focus.scroll.scroll_to_bottom();
            }
        } else if !self.focus.scroll_key(key, w) {
            return false;
        }
        cx.notify();
        true
    }
}

const EXAMPLE: &str = "{\n  \"version\": 1,\n  \"name\": \"Rosewood\",\n  \"appearance\": \"light\",\n  \"colors\": { ... }\n}";

fn copy_name(file: &str) -> String {
    let base = file.rsplit_once('.').map_or(file, |(base, _)| base).trim();
    let name = if base.contains(char::is_whitespace) || !base.contains(['-', '_', '.']) {
        base.to_owned()
    } else {
        base.split(['-', '_', '.'])
            .filter_map(|word| {
                let mut chars = word.chars();
                Some(format!(
                    "{}{}",
                    chars.next()?.to_uppercase(),
                    chars.as_str()
                ))
            })
            .collect::<Vec<_>>()
            .join(" ")
    };
    name.chars()
        .take(48)
        .collect::<String>()
        .trim_end()
        .to_owned()
}

impl Workspace {
    pub(in crate::ui::settings) fn add_theme_dialog(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let search = cx.new(|cx| InputState::new(w, cx).placeholder("Search themes..."));
        let json = cx.new(|cx| {
            TextareaState::new(w, cx)
                .submit_on_enter(false)
                .placeholder(EXAMPLE)
        });
        cx.subscribe(&search, |s, field, e: &InputEvent, cx| {
            if s.preferences
                .themes
                .import
                .as_ref()
                .is_some_and(|f| f.search == field)
                && matches!(e, InputEvent::Change | InputEvent::PressEnter { .. })
            {
                s.community_search(matches!(e, InputEvent::PressEnter { .. }), cx);
            }
            cx.notify();
        })
        .detach();
        cx.subscribe(&json, |s, _, e: &InputEvent, cx| {
            if matches!(e, InputEvent::Change)
                && let Some(f) = s.preferences.themes.import.as_mut()
            {
                f.error = None;
            }
            cx.notify();
        })
        .detach();
        self.preferences.themes.trigger = w.focused(cx);
        search.update(cx, |s, cx| s.focus(w, cx));
        self.preferences.themes.import = Some(Import {
            focus: provider_form::DialogFocus::new(cx),
            cancel: cx.focus_handle().tab_stop(true),
            install: cx.focus_handle().tab_stop(true),
            choose: cx.focus_handle().tab_stop(true),
            json,
            community: Default::default(),
            search,
            file: None,
            error: None,
            conflicts: vec![],
            size: TextareaSize::new(178.),
        });
        self.preferences.themes.notice = None;
        cx.notify();
    }

    pub(super) fn import_themes(
        &mut self,
        themes: Vec<Saved>,
        mut errors: Vec<String>,
        copy: Option<bool>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let activate = copy.is_none() && themes.len() == 1 && errors.is_empty();
        let preferred = self
            .preferences
            .themes
            .import
            .as_ref()
            .filter(|_| themes.len() == 1)
            .and_then(|f| f.file.as_deref())
            .map(copy_name);
        let mut conflicts = vec![];
        let mut added = vec![];
        for mut theme in themes {
            let library = self.saved_themes();
            let taken = |id: &str| library.iter().any(|s| s.id == id);
            if taken(&theme.id) {
                match copy {
                    None => {
                        conflicts.push(theme);
                        continue;
                    }
                    Some(true) => {
                        let numbered = (1..100).map(|n| {
                            let suffix = format!(" ({n})");
                            let name = theme
                                .name
                                .chars()
                                .take(48 - suffix.len())
                                .collect::<String>();
                            format!("{}{suffix}", name.trim_end())
                        });
                        let unique = preferred
                            .iter()
                            .filter(|n| {
                                !n.eq_ignore_ascii_case(&theme.name)
                                    && validate_name(n, &slug(n)).is_ok()
                            })
                            .cloned()
                            .chain(numbered)
                            .find(|s| !taken(&slug(s)));
                        let Some(name) = unique else {
                            errors.push(format!("Too many copies of “{}”.", theme.name));
                            continue;
                        };
                        theme.id = slug(&name);
                        theme.name = name;
                    }
                    Some(false) => {}
                }
            }
            self.save_theme(theme.clone(), activate, None);
            added.push(theme);
        }
        self.import_notice(&added, activate, copy == Some(false), cx);
        if conflicts.is_empty() && errors.is_empty() {
            self.dismiss_theme_layer(w, cx);
        } else if let Some(f) = &mut self.preferences.themes.import {
            f.conflicts = conflicts;
            f.error = (!errors.is_empty()).then(|| errors.join("\n"));
        }
        cx.notify();
    }

    pub(super) fn import_notice(
        &mut self,
        added: &[Saved],
        activate: bool,
        updated: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(first) = added.first() {
            let verb = if updated { "updated" } else { "added" };
            let title = if added.len() > 1 {
                format!("{} themes {verb}", added.len())
            } else {
                format!("{} {verb}", first.name)
            };
            let detail = if activate {
                match first.single() {
                    Some(true) => "It’s now your light theme.",
                    Some(false) => "It’s now your dark theme.",
                    None => "It’s now active.",
                }
                .to_owned()
            } else {
                added
                    .iter()
                    .map(|t| t.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            self.preferences.themes.notice = Some((title, detail, std::time::Instant::now()));
            cx.spawn(async move |weak, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(5))
                    .await;
                let _ = weak.update(cx, |_, cx| cx.notify());
            })
            .detach();
        }
    }

    fn import_source(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(f) = &mut self.preferences.themes.import else {
            return;
        };
        let src = f.json.read(cx).value();
        if src.trim().is_empty() {
            return;
        }
        match files::parse(&src) {
            Ok(theme) => self.import_themes(vec![theme], vec![], None, w, cx),
            Err(msg) => f.error = Some(msg),
        }
        cx.notify();
    }

    pub(super) fn theme_import_dialog(&self, w: &Window, cx: &Context<Self>) -> AnyElement {
        let form = self.preferences.themes.import.as_ref().unwrap();
        let phone = self.preferences.phone;
        let width =
            (unscale_px(w.viewport_size().width) - if phone { 0. } else { 32. }).clamp(230., 768.);
        let max_height =
            (unscale_px(w.viewport_size().height) - if phone { 0. } else { 32. }).max(164.);
        let narrow = width < 510.;
        let has_query = !form.search.read(cx).value().trim().is_empty();
        let query_focus = form.search.read(cx).focus_handle(cx).is_focused(w);
        let search = row()
            .h(px(if phone { 40. } else { 36. }))
            .w_full()
            .px(px(10.))
            .rounded(px(8.))
            .border_1()
            .border_color(if query_focus {
                self.settings_accent()
            } else {
                self.edge()
            })
            .bg(self.surface())
            .when(query_focus, |s| s.shadow(self.inset_focus_ring(0.)))
            .gap(px(4.))
            .child(
                icon(if form.community.loading() {
                    "loader-circle"
                } else {
                    "search"
                })
                .size(px(16.))
                .text_color(self.dim()),
            )
            .child(
                self.editable_input(&form.search, cx)
                    .appearance(false)
                    .bordered(false)
                    .when(phone, |s| s.text_size(px(16.)))
                    .flex_1()
                    .px_0(),
            )
            .when(has_query, |s| {
                s.child(
                    self.settings_click("clear-theme-search", cx, |s, w, cx| {
                        if let Some(f) = &s.preferences.themes.import {
                            f.search.update(cx, |i, cx| {
                                i.set_value("", w, cx);
                                i.focus(w, cx);
                            });
                            s.community_search(false, cx);
                        }
                    })
                    .tab_index(0)
                    .focus_visible(|s| s.shadow(self.inset_focus_ring(1.)))
                    .size(px(20.))
                    .child(icon("x").size(px(14.))),
                )
            });
        let popular = row()
            .flex_wrap()
            .gap(px(6.))
            .child(small().text_color(self.dim()).child("Popular"))
            .children(
                ["Dracula", "Catppuccin", "Nord", "Tokyo Night"].map(|text| {
                    let id = format!("theme-search-{text}").into();
                    let handle = self.preferences.discovery.control(&id, cx);
                    let button = self
                        .settings_click(id, cx, move |s, w, cx| {
                            if let Some(f) = &s.preferences.themes.import {
                                f.search.update(cx, |i, cx| {
                                    i.set_value(text, w, cx);
                                    i.focus(w, cx);
                                });
                                s.community_search(false, cx);
                            }
                        })
                        .track_focus(&handle)
                        .tab_index(0)
                        .focus_visible(|s| s.shadow(self.inset_focus_ring(1.)))
                        .px(px(8.))
                        .h(px(if phone { 28. } else { 24. }))
                        .text_size(px(if phone { 14. } else { 12. }))
                        .child(text);
                    form.focus.reveal(div().child(button), handle)
                }),
            );
        let rule = || div().flex_1().h(px(1.)).bg(self.edge());
        let notify = |text: String| {
            div()
                .flex_none()
                .p(px(12.))
                .rounded(px(10.))
                .border_1()
                .border_color(rgba(0xef444458))
                .bg(rgba(0xef44441d))
                .text_color(rgb(0xef5555))
                .child(text)
        };
        let header = row()
            .relative()
            .flex_none()
            .h(px(68.))
            .pt(px(8.))
            .px(px(24.))
            .child(
                div()
                    .text_size(px(20.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Add a theme"),
            )
            .child(
                self.settings_click("theme-import-close", cx, Self::dismiss_theme_layer)
                    .tab_index(0)
                    .focus_visible(|s| s.shadow(self.inset_focus_ring(1.)))
                    .aria_label("Close")
                    .absolute()
                    .right(px(8.))
                    .top(px(8.))
                    .size(px(36.))
                    .text_color(self.dim())
                    .child(icon("x").size(px(16.))),
            );
        let label = |text: &'static str| {
            div()
                .text_size(px(14.))
                .line_height(px(20.))
                .font_weight(weight())
                .child(text)
        };
        let mut body = col()
            .gap(px(16.))
            .w_full()
            .flex_none()
            .child(
                col()
                    .gap(px(12.))
                    .child(
                        col().child(label("Search community themes")).child(
                            small()
                                .text_color(self.dim())
                                .child("Find open-source themes from Open VSX."),
                        ),
                    )
                    .child(search)
                    .child(self.community_results(form, popular, phone, cx)),
            )
            .child(
                row()
                    .gap(px(12.))
                    .child(rule())
                    .child(
                        small()
                            .text_size(px(11.))
                            .text_color(self.dim())
                            .child("OR IMPORT A FILE"),
                    )
                    .child(rule()),
            );
        let cancel = self
            .settings_click("theme-import-cancel", cx, Self::dismiss_theme_layer)
            .track_focus(&form.cancel)
            .tab_index(0)
            .focus_visible(|s| s.shadow(self.inset_focus_ring(1.)))
            .when(phone, |s| s.w_full())
            .px(px(10.))
            .h(px(32.))
            .child("Cancel");
        if !form.conflicts.is_empty() {
            let install = |copy: bool| {
                self.settings_button(
                    if copy { "keep-theme" } else { "update-theme" },
                    cx,
                    move |s, w, cx| {
                        let Some(f) = &mut s.preferences.themes.import else {
                            return;
                        };
                        let themes = std::mem::take(&mut f.conflicts);
                        let errors = f.error.take().into_iter().collect();
                        s.import_themes(themes, errors, Some(copy), w, cx);
                    },
                )
                .tab_index(0)
                .focus_visible(|s| s.shadow(self.inset_focus_ring(1.)))
                .h(px(28.))
                .when(!copy, |s| {
                    s.bg(self.scheme_color("messageAction", self.settings_accent()))
                        .text_color(self.scheme_color("messageActionForeground", rgb(0xffffff)))
                })
                .child(if copy { "Keep both" } else { "Update existing" })
            };
            body = body
                .child(
                    col()
                        .p(px(12.))
                        .gap(px(4.))
                        .bg(self.surface())
                        .rounded(px(12.))
                        .border_1()
                        .border_color(self.edge())
                        .child(div().font_weight(weight()).child("Already installed"))
                        .child(
                            small().text_color(self.dim()).child(
                                form.conflicts
                                    .iter()
                                    .map(|t| t.name.as_str())
                                    .collect::<Vec<_>>()
                                    .join(", "),
                            ),
                        ),
                )
                .child(
                    row()
                        .flex_wrap()
                        .gap(px(8.))
                        .child(install(false))
                        .child(install(true))
                        .child(
                            self.settings_click("theme-conflict-back", cx, |s, _, _| {
                                if let Some(f) = &mut s.preferences.themes.import {
                                    f.conflicts.clear();
                                }
                            })
                            .tab_index(0)
                            .focus_visible(|s| s.shadow(self.inset_focus_ring(1.)))
                            .px(px(10.))
                            .child("Back"),
                        )
                        .child(cancel),
                );
        } else {
            let json = form.json.read(cx).focus_handle(cx);
            let json_focus = json.is_focused(w);
            let disabled = form.json.read(cx).value().trim().is_empty();
            let choose = self
                .settings_button("choose-theme-files", cx, Self::choose_theme_files)
                .track_focus(&form.choose)
                .tab_index(0)
                .focus_visible(|s| s.shadow(self.inset_focus_ring(1.)))
                .h(px(if phone { 32. } else { 28. }))
                .px(px(8.))
                .child(icon("download").size(px(if phone { 16. } else { 14. })))
                .child("Choose files");
            let files = row()
                .p(px(12.))
                .gap(px(8.))
                .when(narrow, |s| s.flex_col().items_start().gap(px(12.)))
                .rounded(px(12.))
                .border_1()
                .border_dashed()
                .border_color(self.edge())
                .child(
                    col()
                        .min_w_0()
                        .when(!narrow, |s| s.flex_1())
                        .child(label("Theme file"))
                        .child(small().truncate().text_color(self.dim()).child(
                            form.file.clone().unwrap_or_else(|| {
                                "Drop G3 Code or VS Code .json files".to_owned()
                            }),
                        )),
                )
                .child(form.focus.reveal(div().child(choose), form.choose.clone()));
            let text = div()
                .relative()
                .h(px(form.size.height()))
                .p(px(3.))
                .rounded(px(12.))
                .border_1()
                .bg(self.bg())
                .when(json_focus, |s| s.shadow(self.inset_focus_ring(0.)))
                .border_color(if json_focus {
                    self.settings_accent()
                } else {
                    self.edge()
                })
                // Reveal the first line when tabbing into a tall editor.
                .child(div().absolute().top_0().h(px(36.)))
                .child(
                    Textarea::new(&form.json)
                        .aria_label("Theme JSON")
                        .appearance(false)
                        .bordered(false)
                        .w_full()
                        .h_full()
                        .font_family("Liberation Mono")
                        .text_size(px(12.))
                        .line_height(px(20.)),
                )
                .child(form.size.handle("resize-theme-json", cx));
            body = body
                .child(files)
                .child(
                    col()
                        .gap(px(8.))
                        .child(label("Theme JSON"))
                        .child(form.focus.reveal(text, json)),
                )
                .child(
                    row()
                        .gap(px(8.))
                        .justify_end()
                        .when(phone, |s| s.flex_col_reverse())
                        .child(cancel)
                        .child(
                            self.settings_control("install-theme", cx, Self::import_source)
                                .h(px(if phone { 36. } else { 32. }))
                                .when(phone, |s| s.w_full())
                                .px(px(12.))
                                .bg(self.scheme_color("messageAction", self.settings_accent()))
                                .text_color(
                                    self.scheme_color("messageActionForeground", rgb(0xffffff)),
                                )
                                .when(!disabled, |s| {
                                    s.track_focus(&form.install)
                                        .tab_index(0)
                                        .focus_visible(|s| s.shadow(self.inset_focus_ring(1.)))
                                        .hover(|s| s.opacity(0.9))
                                })
                                .when(disabled, |s| s.opacity(0.65).cursor_default())
                                .child(icon("plus").size(px(16.)))
                                .child("Add theme"),
                        ),
                );
        }
        let panel = col()
            .w(px(width))
            .max_h(px(max_height))
            .when(!phone, |s| s.rounded(px(16.)).border_1())
            .when(phone, |s| {
                s.h(px(max_height))
                    .pt(px(48.))
                    .text_size(px(16.))
                    .line_height(px(22.))
            })
            .border_color(self.edge())
            .shadow_lg()
            .overflow_hidden()
            .bg(self.glass(self.bg()))
            .on_drop(cx.listener(|s, paths: &ExternalPaths, w, cx| {
                cx.stop_propagation();
                s.read_theme_files(paths.paths().to_vec(), w, cx);
            }))
            .child(header)
            .child(
                col()
                    .relative()
                    .min_h_0()
                    .overflow_hidden()
                    .child(
                        col()
                            .id("theme-import-scroll")
                            .track_scroll(&form.focus.scroll)
                            .track_focus(&form.focus.viewport)
                            .tab_index(0)
                            .focus_visible(|s| s.shadow(self.inset_focus_ring(1.)))
                            .overflow_y_scroll()
                            .px(px(24.))
                            .pb(px(24.))
                            .pt(px(4.))
                            .child(body.when_some(form.error.clone(), |s, e| s.child(notify(e)))),
                    )
                    .child(scroll_fade(form.focus.scroll.clone(), self.bg()))
                    .child(settings_scrollbar(&form.focus.scroll)),
            );
        self.theme_modal(panel, cx)
    }
}
