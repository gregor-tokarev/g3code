use super::*;

pub(in crate::ui::settings) fn grouped(library: &[Saved]) -> Vec<Vec<&Saved>> {
    let mut groups = Vec::new();
    let mut indices = HashMap::<&str, usize>::new();
    for theme in library {
        if let Some((collection, _)) = &theme.collection {
            if let Some(&i) = indices.get(collection.as_str()) {
                let group: &mut Vec<&Saved> = &mut groups[i];
                group.push(theme);
                continue;
            }
            indices.insert(collection, groups.len());
        }
        groups.push(vec![theme]);
    }
    groups
}

impl Workspace {
    pub(in crate::ui::settings) fn selected_variant<'a>(
        &self,
        themes: &[&'a Saved],
    ) -> Option<&'a Saved> {
        let selected = themes
            .first()?
            .collection
            .as_ref()
            .and_then(|(id, _)| self.preferences.themes.variant.get(id));
        themes
            .iter()
            .copied()
            .find(|t| Some(&t.id) == selected)
            .or_else(|| {
                themes.iter().copied().find(|t| {
                    [true, false].iter().any(|&light| {
                        self.theme_for_mode(light).strip_prefix("user:") == Some(&t.id)
                    })
                })
            })
            .or_else(|| themes.first().copied())
    }
    pub(in crate::ui::settings) fn variant_strip(
        &self,
        items: &[&Saved],
        w: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let words = items
            .iter()
            .map(|t| t.name.split_whitespace().collect::<Vec<_>>())
            .collect::<Vec<_>>();
        let prefix = (0..words[0].len().saturating_sub(1))
            .take_while(|&i| {
                words.iter().all(|v| {
                    v.get(i)
                        .is_some_and(|s| s.eq_ignore_ascii_case(words[0][i]))
                })
            })
            .count();
        let names = items
            .iter()
            .zip(words)
            .map(|(t, parts)| {
                if parts.len() > prefix {
                    parts[prefix..].join(" ")
                } else {
                    t.name.clone()
                }
            })
            .collect::<Vec<_>>();
        let mut groups = row().h(px(68.)).gap(px(8.));
        for light in [true, false] {
            let options = items
                .iter()
                .zip(&names)
                .filter_map(|(&t, label)| Some((t, label, appearance::saved_orb(t, light)?)))
                .collect::<Vec<_>>();
            let mut group = col()
                .w(px(96.))
                .flex_none()
                .relative()
                .items_center()
                .h(px(68.));
            if !options.is_empty() {
                let mode = if light { "light" } else { "dark" };
                let title = if light { "Light" } else { "Dark" };
                let current = self.theme_for_mode(light).strip_prefix("user:");
                let active = options
                    .iter()
                    .position(|(t, _, _)| current == Some(t.id.as_str()));
                let (theme, label, orb) = &options[active.unwrap_or(0)];
                let collection = theme.collection.as_ref().unwrap().0.clone();
                let trigger = format!("variant-group-{collection}-{mode}");
                let option_id = |id: &str| format!("variant-{id}-{mode}");
                let keyboard = w.last_input_was_keyboard()
                    && (self
                        .preferences
                        .discovery
                        .control(&trigger.clone().into(), cx)
                        .is_focused(w)
                        || options.iter().any(|(t, _, _)| {
                            self.preferences
                                .discovery
                                .control(&option_id(&t.id).into(), cx)
                                .is_focused(w)
                        }));
                let select = |id: String| {
                    let collection = collection.clone();
                    move |s: &mut Self, _: &mut Window, _: &mut Context<Self>| {
                        s.preferences
                            .themes
                            .variant
                            .insert(collection.clone(), id.clone());
                        s.apply_theme_mode(&format!("user:{id}"), light);
                    }
                };
                let text = format!("{title}: {label}");
                let button = self
                    .settings_control(trigger.clone(), cx, select(theme.id.clone()))
                    .map(|s| self.theme_hint(s, trigger, text.clone(), w, cx))
                    .tab_index(0)
                    .aria_label(text)
                    .aria_selected(active.is_some())
                    .relative()
                    .size(px(56.))
                    .rounded_full()
                    .focus_visible(|s| s.shadow(self.inset_focus_ring(3.)))
                    .when(active.is_some(), |s| {
                        s.border_2().border_color(self.settings_accent())
                    })
                    .child(img(orb.clone()).size(px(52.)))
                    .when(active.is_some(), |s| {
                        s.child(
                            row()
                                .absolute()
                                .right(px(-2.))
                                .bottom(px(-2.))
                                .size(px(16.))
                                .rounded_full()
                                .justify_center()
                                .bg(self.bg())
                                .border_1()
                                .border_color(self.edge())
                                .child(icon(if light { "sun" } else { "moon" }).size(px(10.))),
                        )
                    });
                group = group.child(button).child(
                    row()
                        .max_w(px(96.))
                        .h(px(14.))
                        .gap(px(4.))
                        .text_size(px(11.))
                        .line_height(px(14.))
                        .child(div().truncate().child((*label).clone()))
                        .when(options.len() > 1, |s| {
                            s.child(
                                div()
                                    .px(px(4.))
                                    .rounded_full()
                                    .text_size(px(10.))
                                    .bg(self.surface())
                                    .child(format!("+{}", options.len() - 1)),
                            )
                        }),
                );
                if options.len() > 1 {
                    for (i, (theme, name, orb)) in options.iter().enumerate() {
                        let id = option_id(&theme.id);
                        let text = format!("Use {name} for {mode} mode");
                        let offset = i as f32 / (options.len() - 1) as f32 - 0.5;
                        group = group.child(
                            self.settings_control(id.clone(), cx, select(theme.id.clone()))
                                .map(|s| self.theme_hint(s, id, text.clone(), w, cx))
                                .tab_index(0)
                                .aria_label(text)
                                .aria_selected(active == Some(i))
                                .absolute()
                                .top(px(offset.abs() * 10. - 4.))
                                .left(px(34. + offset * 68.))
                                .size(px(28.))
                                .rounded_full()
                                .bg(self.bg())
                                .border_1()
                                .border_color(if active == Some(i) {
                                    self.settings_accent()
                                } else {
                                    self.edge()
                                })
                                .when(!keyboard, |s| {
                                    s.opacity(0.)
                                        .group_hover("theme-variants", |s| s.opacity(1.))
                                })
                                .child(img(orb.clone()).size(px(22.))),
                        );
                    }
                }
            }
            groups = groups.child(group.group("theme-variants"));
        }
        groups
    }
    pub(super) fn collection_removal(
        &self,
        selected: &Saved,
        items: &[&Saved],
        w: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let title = &selected.collection.as_ref().unwrap().1;
        let selected_ids = &self.preferences.themes.removing;
        let disabled = selected_ids.is_empty();
        let columns = if self.preferences.phone { 1 } else { 2 };
        let mut choices = col()
            .id("theme-variant-removals")
            .overflow_y_scroll()
            .max_h(px(288.))
            .gap(px(8.))
            .px(px(24.))
            .pb(px(24.));
        for pair in items.chunks(columns) {
            let mut line = row().gap(px(8.)).flex_none();
            for t in pair {
                let id = t.id.clone();
                let check = selected_ids.contains(&id);
                let samples = [true, false]
                    .into_iter()
                    .filter_map(|light| appearance::saved_orb(t, light))
                    .map(|orb| img(orb).size(px(40.)));
                line = line.child(
                    self.settings_control(format!("theme-remove-{id}"), cx, move |s, _, _| {
                        let ids = &mut s.preferences.themes.removing;
                        if !ids.remove(&id) {
                            ids.insert(id.clone());
                        }
                    })
                    .tab_index(0)
                    .aria_selected(check)
                    .relative()
                    .flex_1()
                    .flex_col()
                    .h(px(112.))
                    .gap(px(8.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(if check {
                        self.settings_accent()
                    } else {
                        self.edge()
                    })
                    .bg(if check {
                        self.over().opacity(0.45)
                    } else {
                        self.surface().opacity(0.25)
                    })
                    .child(row().gap(px(5.)).h(px(48.)).children(samples))
                    .child(div().truncate().child(t.name.clone()))
                    .child(
                        row()
                            .absolute()
                            .top(px(8.))
                            .right(px(8.))
                            .size(px(16.))
                            .rounded(px(4.))
                            .border_1()
                            .border_color(self.edge())
                            .justify_center()
                            .when(check, |s| {
                                s.bg(self.settings_accent())
                                    .child(icon("check").size(px(13.)))
                            }),
                    ),
                );
            }
            if pair.len() < columns {
                line = line.child(spacer());
            }
            choices = choices.child(line);
        }
        let panel=col().w(px((unscale_px(w.viewport_size().width)-32.).clamp(240.,512.))).rounded(px(16.)).overflow_hidden().border_1()
            .border_color(self.edge()).bg(self.bg()).shadow_lg()
            .child(col().p(px(24.)).gap(px(8.)).child(div().text_size(px(20.)).line_height(px(28.)).font_weight(FontWeight::SEMIBOLD)
                .child(format!("Remove themes from “{title}”?"))).child(div().text_color(self.dim()).child("Select the variants you want to remove. You can restore them by importing the extension again.")))
            .child(choices)
            .child(row().p(px(16.)).pr(px(24.)).gap(px(8.)).justify_end().bg(self.surface())
                .child(self.settings_button("theme-remove-cancel",cx,Self::dismiss_theme_layer).tab_index(0).h(px(32.)).px(px(12.)).child("Cancel"))
                .child(self.settings_click("theme-remove-confirm",cx,|s,w,cx|{
                    if !s.preferences.themes.removing.is_empty(){s.remove_saved(w,cx);}
                }).h(px(32.)).px(px(12.)).when(disabled,|s|s.opacity(0.5).cursor_default()).when(!disabled,|s|s.tab_index(0))
                    .bg(self.scheme_color("error",rgb(0xb0124e))).text_color(rgb(0xffffff)).child(if disabled {"Remove selected".to_string()}else{format!("Remove selected ({})",selected_ids.len())})));
        self.theme_modal(panel, cx)
    }
}
