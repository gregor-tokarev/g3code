use super::*;

const APPEARANCES: [&str; 3] = ["System", "Light", "Dark"];
const ZOOM_STEPS: [u16; 17] = [
    25, 33, 50, 67, 75, 80, 90, 100, 110, 125, 150, 175, 200, 250, 300, 400, 500,
];
pub(super) const DEVICE_RESPONSIVE: &str = "Responsive";
pub(super) const DEVICE_PRESETS: &[(&str, u32, u32)] = &[
    ("Desktop", 1280, 800),
    ("iPad", 768, 1024),
    ("iPhone 15", 390, 844),
    ("Pixel 8", 412, 915),
    ("iPhone SE", 375, 667),
    ("iPhone 14 Pro Max", 430, 932),
    ("iPad Air", 820, 1180),
    ("iPad Pro", 1024, 1366),
    ("Surface Duo", 540, 720),
    ("Nest Hub", 1024, 600),
    ("Laptop", 1440, 900),
];

impl Workspace {
    pub(in crate::ui::panels) fn preview_choices_width(&self) -> f32 {
        if self.panel_state.browser.detached.is_some() {
            246.
        } else {
            234.
        }
    }
    pub(super) fn active_preview_zoom(&self) -> u16 {
        self.panel_state
            .browser
            .zoom
            .unwrap_or_else(|| (self.browser_zoom() * 100.).round() as u16)
    }
    pub(super) fn active_preview_size(&self) -> Option<(u32, u32)> {
        let b = &self.panel_state.browser;
        match b.device_toolbar {
            None => self
                .browser_viewport()
                .map(|size| b.device_size.unwrap_or(size)),
            Some(true) => Some(
                b.device_size
                    .or_else(|| self.browser_viewport())
                    .unwrap_or((1280, 800)),
            ),
            Some(false) => None,
        }
    }
    pub(super) fn active_device_preset(&self) -> &'static str {
        let b = &self.panel_state.browser;
        if let Some(name) = b.device_preset {
            return name;
        }
        if let Some(size) = self.active_preview_size()
            && let Some(&(name, _, _)) = DEVICE_PRESETS
                .iter()
                .find(|&&(_, w, h)| (w, h) == size || (h, w) == size)
        {
            return name;
        }
        DEVICE_RESPONSIVE
    }
    pub(super) fn select_device_preset(
        &mut self,
        label: &'static str,
        size: Option<(u32, u32)>,
        cx: &mut Context<Self>,
    ) {
        let fallback = self.active_preview_size().unwrap_or((1280, 800));
        let b = &mut self.panel_state.browser;
        b.device_preset = Some(label);
        b.device_size = Some(size.unwrap_or(fallback));
        b.device_toolbar = Some(true);
        b.device_menu_open = false;
        b.force_refresh = true;
        cx.notify();
    }
    pub(super) fn rotate_preview_device(&mut self, cx: &mut Context<Self>) {
        if let Some((w, h)) = self.active_preview_size() {
            let b = &mut self.panel_state.browser;
            b.device_size = Some((h, w));
            b.device_toolbar = Some(true);
            b.device_menu_open = false;
            b.force_refresh = true;
            cx.notify();
        }
    }
    pub(super) fn close_device_toolbar(&mut self, cx: &mut Context<Self>) {
        let b = &mut self.panel_state.browser;
        b.device_toolbar = Some(false);
        b.device_menu_open = false;
        b.force_refresh = true;
        cx.notify();
    }
    pub(super) fn active_preview_appearance(&self) -> &str {
        self.panel_state
            .browser
            .appearance
            .unwrap_or_else(|| self.browser_appearance())
    }
    pub(super) fn adjust_preview_zoom(&mut self, change: i8, cx: &mut Context<Self>) {
        let level = self.active_preview_zoom();
        let next = match change {
            0 => 100,
            1 => ZOOM_STEPS.into_iter().find(|v| *v > level).unwrap_or(500),
            _ => ZOOM_STEPS
                .into_iter()
                .rev()
                .find(|v| *v < level)
                .unwrap_or(25),
        };
        let tab = self.panel_state.browser_id;
        let b = &mut self.panel_state.browser;
        b.zoom = Some(next);
        b.force_refresh = true;
        if next == level
            && !b.url.is_empty()
            && b.error.is_none()
            && let Some(sender) = &b.channel
        {
            let _ = sender.try_send(Action::RefreshFrame);
        }
        b.zoom_hint = Some(cx.spawn(async move |weak, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(1250))
                .await;
            let _ = weak.update(cx, |this, cx| {
                if let Some(b) = this.panel_state.browser_tab_mut(tab) {
                    b.zoom_hint = None;
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }
    pub(super) fn reload_preview(
        &mut self,
        hard: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let b = &self.panel_state.browser;
        if b.file.is_some() {
            self.load_preview(b.url.clone(), b.file.clone(), window, cx);
        } else if b.error.is_some() {
            self.navigate_preview(b.url.clone(), window, cx);
        } else if !hard && b.loading {
            b.request("Page.stopLoading", json!({}));
        } else {
            b.request("Page.reload", json!({"ignoreCache":hard}));
        }
    }
    fn preview_option(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.panel_state.popup = None;
        match i {
            0 => self.reload_preview(true, window, cx),
            1 => self.open_preview_tools(window, cx),
            2 => self.detach_preview(cx),
            3 => {
                let show = self.active_preview_size().is_none();
                let b = &mut self.panel_state.browser;
                b.device_toolbar = Some(show);
                b.device_menu_open = false;
                b.force_refresh = true;
            }
            4 => {
                self.panel_state.popup = Some(Popup::Appearance);
                self.panel_state.browser.appearance_cursor = Some(0);
            }
            5 => self.panel_state.popup = Some(Popup::Preview),
            6 | 7 => {
                if self
                    .panel_state
                    .browser
                    .channel
                    .as_ref()
                    .is_none_or(|c| c.is_closed())
                {
                    self.navigate_preview(String::new(), window, cx);
                }
                self.panel_state.browser.request(
                    if i == 6 {
                        "Network.clearBrowserCookies"
                    } else {
                        "Network.clearBrowserCache"
                    },
                    json!({}),
                );
            }
            _ => {}
        }
        cx.notify();
    }

    pub(in crate::ui::panels) fn preview_menu_key(
        &mut self,
        k: &Keystroke,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let choosing = self.panel_state.popup == Some(Popup::Appearance);
        let b = &mut self.panel_state.browser;
        let cursor = if choosing {
            &mut b.appearance_cursor
        } else {
            &mut b.menu_cursor
        };
        let count = if choosing { 3 } else { 8 };
        match k.key.as_str() {
            "escape" | "left" if choosing => self.panel_state.popup = Some(Popup::Preview),
            "escape" => {
                self.panel_state.popup = None;
                if let Some(more) = &b.more_focus {
                    b.more_keyboard_focus = true;
                    more.focus(w, cx);
                }
            }
            "right" if !choosing && *cursor == Some(4) => self.preview_option(4, w, cx),
            "up" => *cursor = Some((cursor.unwrap_or(0) + count - 1) % count),
            "down" => *cursor = Some(cursor.map_or(0, |i| (i + 1) % count)),
            "home" => *cursor = Some(0),
            "end" => *cursor = Some(count - 1),
            "enter" | "space" => {
                if let Some(i) = *cursor {
                    if choosing {
                        b.appearance = Some(APPEARANCES[i]);
                        b.force_refresh = true;
                        self.panel_state.popup = None;
                    } else {
                        self.preview_option(i, w, cx);
                    }
                }
            }
            _ => return !k.modifiers.modified(),
        }
        cx.notify();
        true
    }

    fn preview_option_row(
        &self,
        index: usize,
        label: &'static str,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let active = self.panel_state.browser.menu_cursor == Some(index);
        row()
            .id(("preview-option", index))
            .h(px(28.))
            .px(px(8.))
            .rounded(px(4.))
            .cursor_pointer()
            .when(active, |s| s.bg(self.over()))
            .child(label)
            .when(index == 4, |s| {
                s.child(spacer()).child(icon("chevron-right").size(px(14.)))
            })
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                if *hovered {
                    this.panel_state.browser.menu_cursor = Some(index);
                    this.panel_state.browser.appearance_cursor = None;
                    this.panel_state.popup = Some(if index == 4 {
                        Popup::Appearance
                    } else {
                        Popup::Preview
                    });
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |this, _, w, cx| this.preview_option(index, w, cx)))
    }

    pub(in crate::ui::panels) fn appearance_choices(&self, cx: &Context<Self>) -> Div {
        let mut menu = col();
        for (i, label) in APPEARANCES.into_iter().enumerate() {
            menu = menu.child(
                row()
                    .id(("preview-appearance", i))
                    .h(px(28.))
                    .px(px(8.))
                    .rounded(px(4.))
                    .cursor_pointer()
                    .when(
                        self.active_preview_appearance() == label
                            || self.panel_state.browser.appearance_cursor == Some(i),
                        |s| s.bg(self.over()),
                    )
                    .on_hover(cx.listener(move |this, hover: &bool, _, cx| {
                        if *hover {
                            this.panel_state.browser.appearance_cursor = Some(i);
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.panel_state.browser.appearance = Some(label);
                        this.panel_state.browser.force_refresh = true;
                        this.panel_state.popup = None;
                        cx.notify();
                    }))
                    .child(label),
            );
        }
        menu
    }

    pub(in crate::ui::panels) fn preview_choices(&self, cx: &Context<Self>) -> Div {
        let b = &self.panel_state.browser;
        let name = b
            .chosen
            .as_ref()
            .map_or_else(|| self.browser_profile_name(), |(name, _)| name.clone());
        let zoom_button =
            |id: &'static str, icon_name: &'static str, label: &'static str, change: i8| {
                let over = self.over();
                row()
                    .id(id)
                    .aria_label(label)
                    .size(px(24.))
                    .flex_none()
                    .justify_center()
                    .rounded(px(7.))
                    .cursor_pointer()
                    .hover(move |s| s.bg(over))
                    .when(change != 0, |s| {
                        s.border_1()
                            .border_color(if self.state.options.light {
                                self.edge()
                            } else {
                                rgb(0x373737)
                            })
                            .bg(if self.state.options.light {
                                self.surface()
                            } else {
                                rgb(0x1d1d1d)
                            })
                    })
                    .child(icon(icon_name).size(px(14.)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.adjust_preview_zoom(change, cx);
                    }))
            };
        let separator = || div().h(px(1.)).mx(px(8.)).my(px(4.)).bg(self.over());
        col()
            .child(self.preview_option_row(0, "Hard reload", cx))
            .child(self.preview_option_row(1, "Open DevTools", cx))
            .child(self.preview_option_row(
                2,
                if b.detached.is_some() {
                    "Close separate preview window"
                } else {
                    "Open separate preview window"
                },
                cx,
            ))
            .child(self.preview_option_row(
                3,
                if self.active_preview_size().is_some() {
                    "Hide device toolbar"
                } else {
                    "Show device toolbar"
                },
                cx,
            ))
            .child(self.preview_option_row(4, "Appearance", cx))
            .child(separator())
            .child(
                self.preview_option_row(5, "Zoom", cx)
                    .h(px(32.))
                    .gap(px(4.))
                    .child(spacer())
                    .child(zoom_button("zoom-minus", "minus", "Zoom out", -1))
                    .child(
                        div()
                            .w(px(48.))
                            .text_center()
                            .text_size(px(12.))
                            .text_color(self.dim())
                            .child(format!("{}%", self.active_preview_zoom())),
                    )
                    .child(zoom_button("zoom-plus", "plus", "Zoom in", 1))
                    .child(zoom_button("zoom-reset", "rotate-ccw", "Reset zoom", 0)),
            )
            .child(separator())
            .child(
                row()
                    .h(px(28.))
                    .px(px(8.))
                    .text_color(self.dim())
                    .text_size(px(12.))
                    .child(div().truncate().child(format!("Profile: {name}"))),
            )
            .child(self.preview_option_row(6, "Clear cookies", cx))
            .child(self.preview_option_row(7, "Clear cache", cx))
    }
}
