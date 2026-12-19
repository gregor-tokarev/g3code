use super::picker::Picker;
use super::*;
impl Workspace {
    pub(super) fn editor_layers(&self, w: &Window, cx: &Context<Self>) -> Vec<AnyElement> {
        let d = self.preferences.themes.draft.as_ref().unwrap();
        let dimension = w.viewport_size();
        let (vw, vh) = (unscale_px(dimension.width), unscale_px(dimension.height));
        let width = d
            .size
            .map_or(416., |s| s.0)
            .min((vw - if d.size.is_some() { 16. } else { 32. }).max(240.));
        let (form, form_h) = self.theme_form(d, width, w, cx);
        let height = if d.minimized {
            43.
        } else {
            d.size.map_or_else(
                || (form_h + 89.).min(672.).min((vh - 96.).max(180.)),
                |s| s.1.min((vh - 16.).max(160.)),
            )
        };
        let (x, y) = d.pos.unwrap_or((vw - width - 16., vh - height - 16.));
        let x = x.clamp(8., (vw - width - 8.).max(8.));
        let y = y.clamp(8., (vh - height - 8.).max(8.));
        let mut layers = Vec::new();
        let targets = self.preferences.themes.markers.clone();
        let selected = if d.inspecting {
            d.hovered.map(|(r, _)| r)
        } else {
            d.selected
        };
        let count = targets
            .borrow()
            .iter()
            .filter(|(role, _)| Some(*role) == selected)
            .count();
        if let Some(role) = selected {
            let blue = self.settings_accent();
            let targets = targets.clone();
            let inspecting = d.inspecting;
            let hovered = d.hovered;
            layers.push(
                canvas(
                    |_, _, _| (),
                    move |_, _, w, _| {
                        if !inspecting {
                            w.paint_quad(fill(
                                Bounds::new(Point::default(), dimension),
                                rgba(0x00000080),
                            ));
                        }
                        for (_, bounds) in targets.borrow().iter().filter(|(r, b)| {
                            *r == role && (!inspecting || hovered == Some((*r, *b)))
                        }) {
                            w.paint_quad(fill(
                                *bounds,
                                blue.opacity(if inspecting { 0.08 } else { 0.15 }),
                            ));
                            w.paint_quad(
                                outline(*bounds, blue, BorderStyle::Solid).border_widths(px(1.)),
                            );
                        }
                    },
                )
                .absolute()
                .inset_0()
                .into_any_element(),
            );
            if let Some((role, bounds)) = hovered.filter(|_| inspecting) {
                let label = fields().find(|(r, _)| *r == role).map_or(role, |(_, l)| l);
                layers.push(
                    div()
                        .absolute()
                        .left(bounds.origin.x)
                        .top((bounds.origin.y - px(28.)).max(px(0.)))
                        .bg(self.surface())
                        .px(px(8.))
                        .py(px(3.))
                        .rounded(px(6.))
                        .border_1()
                        .border_color(self.edge())
                        .text_size(px(12.))
                        .line_height(px(18.))
                        .child(label)
                        .into_any_element(),
                );
            }
        }
        if d.inspecting {
            layers.push(
                div()
                    .id("theme-inspector")
                    .absolute()
                    .inset_0()
                    .occlude()
                    .cursor(CursorStyle::Crosshair)
                    .on_mouse_move(cx.listener(move |s, e: &MouseMoveEvent, _, cx| {
                        if let Some(d) = &mut s.preferences.themes.draft {
                            let hit = targets
                                .borrow()
                                .iter()
                                .rev()
                                .find(|(_, r)| r.contains(&e.position))
                                .copied();
                            if d.hovered != hit {
                                d.hovered = hit;
                                cx.notify();
                            }
                        }
                    }))
                    .on_click(cx.listener(|s, _, w, cx| {
                        cx.stop_propagation();
                        if let Some(d) = &mut s.preferences.themes.draft {
                            d.inspecting = false;
                            d.selected = d.hovered.take().map(|(role, _)| role);
                            d.from_inspector = true;
                            if d.selected
                                .is_some_and(|r| !matches!(r, "canvas" | "accent"))
                            {
                                d.advanced = true;
                                d.sync(w, cx);
                            }
                        }
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        let start = move |resize| {
            cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                if let Some(d) = &mut s.preferences.themes.draft {
                    d.drag = Some((resize, e.position, [x, y, width, height]));
                    cx.stop_propagation();
                }
            })
        };
        let title = if d.old.is_some() {
            "Edit theme"
        } else {
            "Create theme"
        };
        let detail = if d.inspecting {
            "Select an element · Esc to cancel".into()
        } else if let Some(role) = d.selected {
            let label = fields().find(|(r, _)| *r == role).map_or(role, |(_, l)| l);
            format!(
                "{label} · {count} {}",
                if count == 1 { "use" } else { "uses" }
            )
        } else {
            "Select a color below".into()
        };
        let inspecting = d.inspecting;
        let header = row()
            .h(px(41.))
            .px(px(12.))
            .gap(px(4.))
            .flex_none()
            .border_b_1()
            .border_color(self.edge())
            .child(
                row()
                    .h_full()
                    .flex_1()
                    .min_w_0()
                    .gap(px(8.))
                    .cursor(CursorStyle::OpenHand)
                    .on_mouse_down(MouseButton::Left, start(false))
                    .child(div().flex_none().font_weight(weight()).child(title))
                    .when(!d.minimized, |s| {
                        s.child(
                            small()
                                .truncate()
                                .min_w_0()
                                .text_color(self.dim())
                                .child(detail),
                        )
                    }),
            )
            .child(
                self.editor_control("theme-inspect", cx, |d, _, _| {
                    d.inspecting = !d.inspecting;
                    d.selected = None;
                    d.hovered = None;
                })
                .h(px(24.))
                .px(px(7.))
                .gap(px(4.))
                .text_size(px(12.))
                .map(|s| {
                    self.theme_hint(
                        s,
                        "editor-hint-inspect",
                        if inspecting {
                            "Cancel and clear the selection"
                        } else {
                            "Pick a color from the app"
                        },
                        w,
                        cx,
                    )
                })
                .child(icon("mouse-pointer-2").size(px(14.)).text_color(self.dim()))
                .child(if inspecting { "Cancel" } else { "Inspect" }),
            )
            .child(
                self.editor_control("theme-minimize", cx, |d, _, _| d.minimized = !d.minimized)
                    .aria_label(if d.minimized {
                        "Expand the theme editor"
                    } else {
                        "Minimize the theme editor"
                    })
                    .size(px(24.))
                    .child(
                        icon(if d.minimized {
                            "chevron-up"
                        } else {
                            "chevron-down"
                        })
                        .size(px(13.))
                        .text_color(self.dim()),
                    ),
            )
            .child(
                self.settings_click("theme-close", cx, Self::dismiss_theme_layer)
                    .tab_index(0)
                    .aria_label("Close the theme editor")
                    .size(px(24.))
                    .child(icon("x").size(px(13.)).text_color(self.dim())),
            );
        let mut panel = col()
            .id("theme-editor")
            .absolute()
            .left(px(x))
            .top(px(y))
            .w(px(width))
            .h(px(height))
            .occlude()
            .overflow_hidden()
            .rounded(px(12.))
            .shadow_lg()
            .bg(self.glass(self.bg()))
            .text_color(self.fg())
            .border_1()
            .border_color(self.edge())
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(header);
        if !d.minimized {
            let library = self.saved_themes();
            let text = d.name.read(cx).value();
            let other = d.matches(&text, &library);
            let button = match (&d.old, other) {
                (Some(_), Some(t)) => format!("Merge into “{}”", t.name),
                (Some(_), None) => "Save changes".into(),
                (_, Some(_)) => {
                    format!("Add {} palette", if d.mode == 0 { "light" } else { "dark" })
                }
                _ => "Create theme".into(),
            };
            let disabled = text.trim().is_empty();
            let action = self.scheme_color("messageAction", self.settings_accent());
            let fg = if action.r * 0.21 + action.g * 0.72 + action.b * 0.07 > 0.63 {
                rgb(0x161616)
            } else {
                rgb(0xffffff)
            };
            let footer = row()
                .h(px(45.))
                .flex_none()
                .border_t_1()
                .border_color(self.edge())
                .px(px(12.))
                .justify_end()
                .gap(px(8.))
                .child(
                    self.settings_click("theme-cancel", cx, Self::dismiss_theme_layer)
                        .tab_index(0)
                        .px(px(10.))
                        .child("Cancel"),
                )
                .child(
                    self.settings_control("theme-save", cx, Self::submit_draft)
                        .bg(action)
                        .text_color(fg)
                        .when(disabled, |s| s.opacity(0.5).cursor_default())
                        .when(!disabled, |s| s.tab_index(0).hover(|s| s.opacity(0.9)))
                        .px(px(10.))
                        .h(px(28.))
                        .gap(px(4.))
                        .when(d.old.is_none(), |s| {
                            s.child(
                                icon(if other.is_some() {
                                    "plus"
                                } else {
                                    "paintbrush"
                                })
                                .size(px(14.))
                                .text_color(fg),
                            )
                        })
                        .child(button),
                );
            panel = panel
                .child(
                    div()
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .child(
                            col()
                                .id("theme-fields")
                                .size_full()
                                .overflow_y_scroll()
                                .track_scroll(&d.scroll)
                                .child(form),
                        )
                        .when(form_h > height - 88., |s| {
                            s.child(settings_scrollbar(&d.scroll))
                        }),
                )
                .child(footer)
                .child(
                    div()
                        .absolute()
                        .right_0()
                        .bottom_0()
                        .size(px(15.))
                        .cursor(CursorStyle::ResizeUpLeftDownRight)
                        .on_mouse_down(MouseButton::Left, start(true))
                        .child(
                            canvas(
                                |_, _, _| (),
                                |b, _, w, _| {
                                    let corner = b.bottom_right() - point(px(4.), px(4.));
                                    let mut path = PathBuilder::stroke(px(1.));
                                    for n in [4., 8.] {
                                        path.move_to(corner - point(px(n), px(0.)));
                                        path.line_to(corner - point(px(0.), px(n)));
                                    }
                                    if let Ok(path) = path.build() {
                                        w.paint_path(path, rgba(0x999999aa));
                                    }
                                },
                            )
                            .absolute()
                            .inset_0(),
                        ),
                );
        }
        layers.push(panel.into_any_element());
        if d.drag.is_some() {
            layers.push(
                div()
                    .absolute()
                    .inset_0()
                    .occlude()
                    .on_mouse_move(cx.listener(move |s, e: &MouseMoveEvent, _, cx| {
                        if let Some(d) = &mut s.preferences.themes.draft
                            && let Some((resize, start, [x, y, width, height])) = d.drag
                        {
                            if e.dragging() {
                                let dx = unscale_px(e.position.x - start.x);
                                let dy = unscale_px(e.position.y - start.y);
                                if resize {
                                    d.pos = Some((x, y));
                                    d.size = Some((
                                        (width + dx).clamp(280., (vw - x - 8.).max(280.)),
                                        (height + dy).clamp(220., (vh - y - 8.).max(220.)),
                                    ));
                                } else {
                                    d.pos = Some((x + dx, y + dy));
                                }
                            } else {
                                d.drag = None;
                            }
                            cx.notify();
                        }
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|s, _, _, cx| {
                            if let Some(d) = &mut s.preferences.themes.draft {
                                d.drag = None;
                            }
                            cx.notify();
                        }),
                    )
                    .into_any_element(),
            );
        }
        if let Some(p) = &d.picker {
            layers.extend(self.theme_picker_layers(p, w, cx));
        }
        layers
    }
}

pub(super) struct Draft {
    old: Option<Saved>,
    name: Entity<InputState>,
    pub(super) filter: Entity<InputState>,
    colors: HashMap<&'static str, Entity<InputState>>,
    css: Entity<TextareaState>,
    pub(super) palettes: [Colors; 2],
    pub(super) mode: usize,
    advanced: bool,
    should_regenerate_guided: bool,
    expanded: bool,
    minimized: bool,
    pub(super) inspecting: bool,
    pub(super) from_inspector: bool,
    pub(super) selected: Option<&'static str>,
    error: Option<String>,
    pub(super) picker: Option<Picker>,
    scroll: ScrollHandle,
    pos: Option<(f32, f32)>,
    size: Option<(f32, f32)>,
    drag: Option<(bool, Point<Pixels>, [f32; 4])>,
    hovered: Option<Marker>,
}
impl Draft {
    pub(super) fn change(&mut self, role: &'static str, value: u32) {
        let c = &mut self.palettes[self.mode];
        if c.get(role) == Some(&value) {
            return;
        }
        c.insert(role.into(), value);
        if self.advanced {
            self.should_regenerate_guided = true;
        } else if matches!(role, "canvas" | "accent") {
            *c = derived(self.mode, c["canvas"], c["accent"]);
        }
        self.error = None;
    }
    pub(super) fn sync(&self, w: &mut Window, cx: &mut Context<Workspace>) {
        for (&r, i) in &self.colors {
            if let Some(value) = self.palettes[self.mode].get(r) {
                let text = format!("#{value:06x}");
                if i.read(cx).value().as_ref() != text {
                    i.update(cx, |i, cx| i.set_value(text, w, cx));
                }
            }
        }
    }
    fn change_mode(&mut self, mode: usize, w: &mut Window, cx: &mut Context<Workspace>) {
        self.mode = mode;
        self.picker = None;
        self.selected = None;
        self.sync(w, cx);
        Theme::change(
            if mode == 0 {
                ThemeMode::Light
            } else {
                ThemeMode::Dark
            },
            Some(w),
            cx,
        );
    }
    fn lock(&self, mode: usize, other: Option<&Saved>) -> Option<String> {
        let label = if mode == 0 { "light" } else { "dark" };
        if let Some(old) = &self.old
            && old.palettes[mode].is_none()
        {
            return Some(format!(
                "“{}” has no {label} palette. Create a theme with the same name to add one.",
                old.name
            ));
        }
        if let Some(other) = other
            && other.palettes[mode].is_some()
        {
            return Some(format!("“{}” already has a {label} palette.", other.name));
        }
        None
    }
    fn matches<'a>(&self, name: &str, themes: &'a [Saved]) -> Option<&'a Saved> {
        let id = slug(name);
        themes.iter().find(|t| {
            self.old.as_ref().is_none_or(|v| v.id != t.id)
                && !name.trim().is_empty()
                && (t.id == id || t.name.eq_ignore_ascii_case(name.trim()))
        })
    }
    fn saved(&self, library: &[Saved], cx: &App) -> Result<Saved, String> {
        let name = self.name.read(cx).value().trim().to_owned();
        let other = self.matches(&name, library);
        let id = other
            .or(self.old.as_ref())
            .map_or_else(|| slug(&name), |t| t.id.clone());
        validate_name(&name, &id)?;
        let css = self.css.read(cx).value().to_string();
        if css.encode_utf16().count() > 100_000 {
            return Err("Theme CSS must be text of 100000 characters or fewer.".into());
        }
        let mut palettes = other.map(|t| t.palettes.clone()).unwrap_or_default();
        for (mode, slot) in palettes.iter_mut().enumerate() {
            if self
                .old
                .as_ref()
                .map_or(mode == self.mode, |old| old.palettes[mode].is_some())
            {
                if let Some(target) = other
                    && slot.is_some()
                {
                    let modes = if target.single().is_none() {
                        "light and dark palettes"
                    } else if mode == 0 {
                        "a light palette"
                    } else {
                        "a dark palette"
                    };
                    return Err(format!(
                        "“{}” already has {modes}. Pick another name.",
                        target.name
                    ));
                }
                *slot = Some(self.palettes[mode].clone());
            }
        }
        if let Some(target) = other
            && !target.css.trim().is_empty()
            && !css.trim().is_empty()
            && target.css != css
        {
            return Err(format!(
                "“{}” has different custom CSS. Use the same CSS or pick another name.",
                target.name
            ));
        }
        Ok(Saved {
            collection: self
                .old
                .as_ref()
                .or(other)
                .and_then(|t| t.collection.clone()),
            orbs: Default::default(),
            id,
            name: other.map_or(name, |t| t.name.clone()),
            palettes,
            css: if css.trim().is_empty() {
                other.map(|t| t.css.clone()).unwrap_or_default()
            } else {
                css
            },
            managed: !self.advanced && other.is_none_or(|t| t.managed),
            syntax: self.old.as_ref().or(other).and_then(|t| t.syntax.clone()),
        })
    }
}
impl Workspace {
    pub(in crate::ui) fn new_theme(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let key = self.theme_for_mode(self.state.options.light).to_owned();
        self.open_theme(&key, false, false, w, cx);
    }
    pub(in crate::ui::settings) fn open_theme(
        &mut self,
        key: &str,
        duplicate: bool,
        editing: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let library = self.saved_themes();
        let saved = key
            .strip_prefix("user:")
            .and_then(|id| library.iter().find(|t| t.id == id));
        let index = THEMES.iter().position(|&n| n == key).unwrap_or_default();
        let label = saved.map_or(key, |t| t.name.as_str());
        let seed = if editing {
            label.to_owned()
        } else if duplicate {
            format!("{label} copy")
        } else {
            String::new()
        };
        let mode = usize::from(
            !saved
                .and_then(Saved::single)
                .unwrap_or(self.state.options.light),
        );
        let palettes: [Colors; 2] = std::array::from_fn(|m| {
            saved
                .and_then(|t| t.colors(m == 0))
                .cloned()
                .unwrap_or_else(|| builtin(index, m))
        });
        let css = saved.map(|t| t.css.clone()).unwrap_or_default();
        let expanded = !css.trim().is_empty();
        let name = cx.new(|cx| {
            InputState::new(w, cx)
                .placeholder(if editing {
                    "Theme name"
                } else {
                    "e.g. Rosewood"
                })
                .default_value(seed)
        });
        let filter = cx.new(|cx| InputState::new(w, cx).placeholder("Filter colors"));
        let css = cx.new(|cx| {
            TextareaState::new(w, cx)
                .submit_on_enter(false)
                .default_value(css)
        });
        cx.subscribe_in(&name, w, |s, input, e: &InputEvent, w, cx| {
            if matches!(e, InputEvent::Change) {
                let library = s.saved_themes();
                if let Some(d) = &mut s.preferences.themes.draft
                    && d.name == *input
                {
                    d.error = None;
                    if d.old.is_none()
                        && let Some(other) = d.matches(&input.read(cx).value(), &library)
                        && let Some(only) = other.single()
                        && only == (d.mode == 0)
                    {
                        d.change_mode(usize::from(only), w, cx);
                    }
                }
            }
            cx.notify();
        })
        .detach();
        cx.subscribe(&filter, |_, _, _: &InputEvent, cx| cx.notify())
            .detach();
        cx.subscribe(&css, |_, _, _: &InputEvent, cx| cx.notify())
            .detach();
        let mut colors = HashMap::new();
        for (role, _) in fields() {
            let value = palettes[mode].get(role).copied().unwrap_or_default();
            let field = cx.new(|cx| InputState::new(w, cx).default_value(format!("#{value:06x}")));
            cx.subscribe_in(&field, w, move |s, input, e: &InputEvent, w, cx| {
                let Some(d) = s
                    .preferences
                    .themes
                    .draft
                    .as_mut()
                    .filter(|d| d.colors.get(role) == Some(input))
                else {
                    return;
                };
                let value = input.read(cx).value();
                if matches!(e, InputEvent::Focus) {
                    d.from_inspector = false;
                    d.selected = Some(role);
                }
                if matches!(e, InputEvent::Change)
                    && let Some(color) = parse_css(&value)
                {
                    d.change(role, color);
                }
                if matches!(e, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                    let normalized = format!("#{:06x}", d.palettes[d.mode][role]);
                    if normalized != value.as_ref() {
                        input.update(cx, |i, cx| i.set_value(normalized, w, cx));
                    }
                }
                cx.notify();
            })
            .detach();
            colors.insert(role, field);
        }
        self.hint = None;
        self.preferences.themes.trigger = w.focused(cx);
        self.preferences.themes.notice = None;
        let advanced = saved.map_or(index != 0, |t| !t.managed);
        self.preferences.themes.draft = Some(Draft {
            old: saved.filter(|_| editing).cloned(),
            name: name.clone(),
            filter,
            css,
            colors,
            mode,
            palettes,
            expanded,
            advanced,
            should_regenerate_guided: advanced,
            minimized: false,
            inspecting: false,
            from_inspector: false,
            selected: None,
            scroll: Default::default(),
            error: None,
            picker: None,
            pos: None,
            size: None,
            drag: None,
            hovered: None,
        });
        Theme::change(
            if mode == 0 {
                ThemeMode::Light
            } else {
                ThemeMode::Dark
            },
            Some(w),
            cx,
        );
        name.update(cx, |i, cx| i.focus(w, cx));
        cx.notify();
    }
    fn submit_draft(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let library = self.saved_themes();
        let Some(d) = &mut self.preferences.themes.draft else {
            return;
        };
        let raw_name = d.name.read(cx).value().trim().to_owned();
        if raw_name.is_empty() {
            return;
        }
        let merged = d.matches(&raw_name, &library).is_some();
        let edited_mode = d.mode;
        let created = d.old.is_none();
        match d.saved(&library, cx) {
            Err(e) => {
                d.error = Some(e);
                d.scroll.set_offset(Point::default());
            }
            Ok(theme) => {
                let retired = d
                    .old
                    .as_ref()
                    .filter(|t| t.id != theme.id)
                    .map(|t| t.id.clone());
                let activate = created || retired.is_some() || merged;
                self.dismiss_theme_layer(w, cx);
                let key = format!("user:{}", theme.id);
                let was_active =
                    self.theme_for_mode(true) == key || self.theme_for_mode(false) == key;
                self.save_theme(theme.clone(), activate, retired.as_deref());
                if activate
                    && let Some(only) = theme.single()
                    && only != self.state.options.light
                {
                    self.apply_setting("scheme", if only { "Light" } else { "Dark" }, w, cx);
                }
                let (title, detail) = if merged {
                    let appearance = if edited_mode == 0 { "light" } else { "dark" };
                    (
                        format!("{} updated", theme.name),
                        format!("Its {appearance} palette was added."),
                    )
                } else if !created {
                    (
                        format!("{} saved", theme.name),
                        if was_active {
                            "Your changes are now active.".to_owned()
                        } else {
                            "Your changes are saved.".to_owned()
                        },
                    )
                } else {
                    (
                        format!("{} created", theme.name),
                        match theme.single() {
                            Some(true) => "It’s now your light theme.",
                            Some(false) => "It’s now your dark theme.",
                            None => "It’s now active.",
                        }
                        .to_owned(),
                    )
                };
                if self.settings.is_none() {
                    self.temporary_notice(format!("{title} — {detail}"), cx);
                } else {
                    self.preferences.themes.notice =
                        Some((title, detail, std::time::Instant::now()));
                    cx.spawn(async move |weak, cx| {
                        cx.background_executor()
                            .timer(std::time::Duration::from_secs(5))
                            .await;
                        let _ = weak.update(cx, |_, cx| cx.notify());
                    })
                    .detach();
                }
            }
        }
    }
    fn editor_control(
        &self,
        id: impl Into<SharedString>,
        cx: &Context<Self>,
        run: impl Fn(&mut Draft, &mut Window, &mut Context<Self>) + 'static,
    ) -> Stateful<Div> {
        self.settings_click(id, cx, move |s, w, cx| {
            if let Some(d) = &mut s.preferences.themes.draft {
                run(d, w, cx);
            }
        })
        .tab_index(0)
        .focus_visible(|s| s.shadow(self.inset_focus_ring(1.)))
    }
    fn field_row(
        &self,
        d: &Draft,
        role: &'static str,
        label: &'static str,
        w: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let selected = d.selected == Some(role);
        let color = rgb(d.palettes[d.mode].get(role).copied().unwrap_or_default());
        let field = &d.colors[role];
        let focus = field.read(cx).focus_handle(cx).is_focused(w);
        row()
            .id(format!("theme-row-{role}"))
            .gap(px(8.))
            .px(px(7.))
            .h(px(44.))
            .flex_none()
            .rounded(px(8.))
            .border_1()
            .border_color(if selected {
                self.settings_accent()
            } else {
                rgba(0)
            })
            .when(selected, |s| s.bg(self.surface().opacity(0.7)))
            .child(
                self.editor_control(format!("theme-select-{role}"), cx, move |d, _, _| {
                    d.selected = (d.selected != Some(role)).then_some(role);
                })
                .justify_start()
                .font_weight(FontWeight::NORMAL)
                .flex_1()
                .min_w_0()
                .text_color(self.dim())
                .child(div().truncate().child(label)),
            )
            .child(
                self.settings_control(format!("theme-swatch-{role}"), cx, move |s, w, cx| {
                    s.open_theme_picker(role, label, w, cx)
                })
                .tab_index(0)
                .aria_label(format!("Choose {label} color"))
                .map(|s| {
                    self.theme_hint(
                        s,
                        format!("editor-hint-swatch-{role}"),
                        format!("Choose {label} color"),
                        w,
                        cx,
                    )
                })
                .focus_visible(|s| s.shadow(self.inset_focus_ring(1.)))
                .size(px(24.))
                .rounded_full()
                .bg(color)
                .border_1()
                .border_color(self.fg().opacity(0.18))
                .shadow_sm(),
            )
            .child(
                row()
                    .h(px(30.))
                    .w(px(112.))
                    .rounded(px(6.))
                    .bg(self.surface())
                    .border_1()
                    .border_color(if focus {
                        self.settings_accent()
                    } else {
                        self.edge()
                    })
                    .px(px(8.))
                    .child(
                        self.editable_input(field, cx)
                            .aria_label(label)
                            .appearance(false)
                            .bordered(false)
                            .px_0()
                            .flex_1()
                            .font_family("Liberation Mono")
                            .text_size(px(12.)),
                    ),
            )
    }
    fn theme_form(&self, d: &Draft, width: f32, w: &Window, cx: &Context<Self>) -> (Div, f32) {
        let library = self.saved_themes();
        let other = d.matches(&d.name.read(cx).value(), &library);
        let column = (width - 32.) / 3.;
        let label = |name: &'static str| {
            div()
                .w(px(column))
                .flex_none()
                .font_weight(weight())
                .child(name)
        };
        let mut form = col()
            .p(px(12.))
            .pr(px(6.))
            .gap(px(12.))
            .flex_none()
            .child(
                row()
                    .gap(px(12.))
                    .h(px(28.))
                    .child(label("Theme name"))
                    .child(self.theme_input(&d.name, w, cx)),
            )
            .when_some(d.error.clone(), |s, t| {
                s.child(div().text_color(rgb(0xef4444)).child(t))
            })
            .child(
                row()
                    .gap(px(12.))
                    .h(px(28.))
                    .child(label("Appearance"))
                    .child(
                        row()
                            .bg(self.over())
                            .rounded(px(8.))
                            .p(px(2.))
                            .gap(px(2.))
                            .children(["Light", "Dark"].into_iter().enumerate().map(
                                |(idx, text)| {
                                    let locked = d.lock(idx, other);
                                    let disabled = locked.is_some();
                                    self.editor_control(
                                        format!("theme-mode-{idx}"),
                                        cx,
                                        move |d, w, cx| {
                                            if !disabled && d.mode != idx {
                                                d.change_mode(idx, w, cx);
                                            }
                                        },
                                    )
                                    .h(px(24.))
                                    .px(px(12.))
                                    .aria_label(text)
                                    .aria_selected(d.mode == idx)
                                    .when(d.mode == idx, |s| s.bg(self.surface()).shadow_sm())
                                    .when(d.mode != idx, |s| s.text_color(self.dim()))
                                    .when_some(locked, |s, reason| {
                                        self.theme_hint(
                                            s.cursor_default().opacity(0.65),
                                            format!("editor-hint-lock-{idx}"),
                                            reason,
                                            w,
                                            cx,
                                        )
                                    })
                                    .child(text)
                                },
                            )),
                    ),
            );
        let mut height = 24. + 80. + if d.error.is_some() { 52. } else { 0. };
        height += if d.advanced { 28. } else { 52. };
        form = form.child(
            row()
                .items_start()
                .gap(px(12.))
                .child(col().w(px(column)).flex_none().child(label("Colors")).when(
                    !d.advanced,
                    |s| {
                        s.child(
                            small()
                                .w_full()
                                .line_height(px(16.))
                                .text_color(self.dim())
                                .child("Two colors, rest derived"),
                        )
                    },
                ))
                .when(d.advanced, |s| s.child(self.theme_input(&d.filter, w, cx)))
                .when(!d.advanced, |s| s.child(spacer()))
                .child(
                    self.editor_control("theme-advanced", cx, |d, w, cx| {
                        d.advanced = !d.advanced;
                        d.selected = None;
                        if !d.advanced && d.should_regenerate_guided {
                            let both = d.old.as_ref().is_some_and(|t| t.single().is_none());
                            if both {
                                for mode in 0..2 {
                                    let c = &d.palettes[mode];
                                    d.palettes[mode] = derived(mode, c["canvas"], c["accent"]);
                                }
                            } else {
                                let c = &d.palettes[d.mode];
                                d.palettes[d.mode] = derived(d.mode, c["canvas"], c["accent"]);
                            }
                            d.should_regenerate_guided = false;
                        }
                        d.sync(w, cx);
                    })
                    .aria_label("Use advanced theme colors")
                    .gap(px(8.))
                    .child("Advanced")
                    .child(
                        self.toggle_track(d.advanced).when(d.advanced, |s| {
                            s.bg(self.scheme_color("messageAction", self.settings_accent()))
                        }),
                    ),
                ),
        );
        if d.advanced {
            let query = d.filter.read(cx).value().trim().to_lowercase();
            let mut groups = col().gap(px(20.));
            let mut count = 0;
            for &(title, roles) in GROUPS {
                let rows = roles
                    .iter()
                    .copied()
                    .filter(|(key, name)| format!("{name} {key}").to_lowercase().contains(&query))
                    .collect::<Vec<_>>();
                if rows.is_empty() {
                    continue;
                }
                height += if count == 0 { 12. } else { 20. } + 28. + 48. * rows.len() as f32 - 4.;
                count += 1;
                groups = groups.child(
                    col()
                        .gap(px(8.))
                        .child(div().font_weight(weight()).child(title))
                        .child(
                            col().gap(px(4.)).children(
                                rows.into_iter()
                                    .map(|(r, l)| self.field_row(d, r, l, w, cx)),
                            ),
                        ),
                );
            }
            if count == 0 {
                height += 28.;
                groups = groups.child(small().text_color(self.dim()).child("No matches."));
            }
            form = form.child(groups);
        } else {
            height += 104.;
            form = form.child(
                col()
                    .gap(px(4.))
                    .child(self.field_row(d, "canvas", "Background", w, cx))
                    .child(self.field_row(d, "accent", "Accent", w, cx)),
            );
        }
        height += 36.;
        form = form.child(
            self.editor_control("theme-custom-css", cx, |d, _, _| d.expanded = !d.expanded)
                .h(px(24.))
                .text_size(px(12.))
                .justify_start()
                .px(px(6.))
                .child(
                    icon(if d.expanded {
                        "chevron-down"
                    } else {
                        "chevron-right"
                    })
                    .size(px(12.)),
                )
                .child("Custom CSS"),
        );
        if d.expanded {
            height += 336.;
            let value = d.css.read(cx).value();
            let (line, col_num) = (
                value.split('\n').count(),
                value.rsplit('\n').next().unwrap_or("").chars().count() + 1,
            );
            form=form.child(small().w_full().line_height(px(16.)).text_color(self.dim())
            .child("Saved with this theme and included when you export it. Web and desktop only. Rules that load remote files are ignored."))
            .child(col().h(px(236.)).rounded(px(8.)).overflow_hidden().bg(self.surface()).border_1().border_color(self.edge())
                .child(Textarea::new(&d.css).aria_label("Custom CSS").appearance(false).bordered(false)
                    .flex_1().w_full().font_family("Liberation Mono").text_size(px(12.)))
                .child(row().px(px(12.)).h(px(26.)).border_t_1().border_color(self.edge())
                    .text_size(px(12.)).child("CSS").child(spacer()).child(format!("Ln {line}, Col {col_num}"))));
        }
        (form, height)
    }
}
