use super::*;

#[derive(Default)]
pub(super) struct Mini {
    open: bool,
    position: Option<Point<Pixels>>,
    drag: Option<Point<Pixels>>,
}

pub(super) struct PreviewWindow {
    owner: WeakEntity<Workspace>,
    tab: Id,
    screen: frame::Screen,
}

impl Render for PreviewWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(owner) = self.owner.upgrade()
            && let Some(tab) = owner.read(cx).panel_state.browser_tab(self.tab)
        {
            self.screen.image = tab.screen.image.clone();
            self.screen.size = tab.screen.size;
        }
        let mut page = self.screen.render().size_full().bg(rgb(0x111111));
        for (kind, down) in [("mousePressed", true), ("mouseReleased", false)] {
            let listener = cx.listener(move |this, point:&Point<Pixels>, _, cx| {
                let Some((x,y)) = this.screen.position(*point,this.screen.size) else { return };
                let _ = this.owner.update(cx, |owner,_| {
                    if let Some(tab) = owner.panel_state.browser_tab(this.tab) {
                        tab.request("Input.dispatchMouseEvent", json!({"type":kind,"x":x,"y":y,"button":"left","buttons":u8::from(down),"clickCount":1}));
                    }
                });
            });
            page = if down {
                page.on_mouse_down(MouseButton::Left, move |e, w, cx| {
                    listener(&e.position, w, cx)
                })
            } else {
                page.on_mouse_up(MouseButton::Left, move |e, w, cx| {
                    listener(&e.position, w, cx)
                })
            };
        }
        page
    }
}

impl Workspace {
    pub(super) fn detach_preview(&mut self, cx: &mut Context<Self>) {
        if let Some(detached) = self.panel_state.browser.detached.take() {
            let _ = detached.update(cx, |_, window, _| window.remove_window());
            return;
        }
        let tab = self.panel_state.browser_id;
        self.panel_state.browser.floating = None;
        let owner = cx.weak_entity();
        let (w, h) = self.panel_state.browser.screen.size;
        let ratio = if w == 0 || h == 0 {
            1.6_f32
        } else {
            w as f32 / h as f32
        };
        let width = (480. * 320. * ratio).sqrt().max(240.).max(160. * ratio);
        let bounds = Bounds::centered(
            None,
            size(px(width.round()), px((width / ratio).round())),
            cx,
        );
        let title = url::Url::parse(&self.panel_state.browser.url)
            .ok()
            .and_then(|url| url.host_str().map(str::to_owned))
            .unwrap_or_else(|| "about:blank".into());
        let task = cx.open_window(
            WindowOptions {
                titlebar: Some(TitlebarOptions {
                    title: Some(format!("Preview · {title}").into()),
                    ..Default::default()
                }),
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(240.), px(160.))),
                kind: WindowKind::Floating,
                ..Default::default()
            },
            move |window, cx| {
                cx.new(|cx| {
                    if let Some(main) = owner.upgrade() {
                        cx.observe_in(&main, window, move |_, main, w, cx| {
                            if main.read(cx).panel_state.browser_tab(tab).is_none() {
                                w.remove_window();
                            } else {
                                cx.notify();
                            }
                        })
                        .detach();
                        cx.observe_release_in(&main, window, |_, _, w, _| w.remove_window())
                            .detach();
                    }
                    PreviewWindow {
                        owner,
                        tab,
                        screen: Default::default(),
                    }
                })
            },
        );
        cx.spawn(async move |weak, cx| {
            let result = task.await;
            let _ = weak.update(cx, |this, cx| {
                match result {
                    Ok(handle) => {
                        let Some(browser) = this.panel_state.browser_tab_mut(tab) else {
                            let _ = handle.update(cx, |_, window, _| window.remove_window());
                            return;
                        };
                        browser.detached = Some(handle);
                        if let Ok(view) = handle.entity(cx) {
                            cx.observe_release(&view, move |this, _, cx| {
                                if let Some(browser) = this.panel_state.browser_tab_mut(tab)
                                    && browser.detached == Some(handle)
                                {
                                    browser.detached = None;
                                    cx.notify();
                                }
                            })
                            .detach();
                        }
                    }
                    Err(error) => this.toast = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn float_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.panel_state.browser.error.is_none() {
            self.panel_state.browser.floating = Some(Mini::default());
            self.hide_panel(window, cx);
        }
    }
    pub(in crate::ui::panels) fn drag_preview(
        &mut self,
        point: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        if let Some(mini) = self.panel_state.browser.floating.as_mut()
            && let Some(delta) = mini.drag
        {
            mini.position = Some(point - delta);
            cx.notify();
        }
    }
    pub(in crate::ui::panels) fn end_preview_drag(&mut self) {
        if let Some(mini) = self.panel_state.browser.floating.as_mut() {
            mini.drag = None;
        }
    }
    #[cfg(target_os = "macos")]
    pub(in crate::ui) fn has_floating_preview(&self) -> bool {
        self.panel_state.browser.floating.is_some()
            && self.panel != Some(Panel::Browser)
            && self.panel_state.owner.as_ref().map(|v| v.0) == self.selected
    }
    pub(in crate::ui) fn floating_preview(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let b = &self.panel_state.browser;
        let mini = b.floating.as_ref()?;
        if self.panel == Some(Panel::Browser)
            || self.panel_state.owner.as_ref().map(|v| v.0) != self.selected
        {
            return None;
        }
        let screen = window.viewport_size();
        let width = (screen.width - px(24.)).min(px(320.)).max(px(1.));
        let height = width * 0.625;
        let max_x = (screen.width - width - px(12.)).max(px(12.));
        let max_y = (screen.height - height - px(12.)).max(px(12.));
        let mut origin = mini
            .position
            .unwrap_or_else(|| point(max_x, max_y - px(140.)));
        origin.x = origin.x.clamp(px(12.), max_x);
        origin.y = origin.y.clamp(px(12.), max_y);
        let mut controls = row()
            .id("mini-preview-controls")
            .absolute()
            .top(px(8.))
            .right(px(8.))
            .cursor_grab()
            .on_hover(cx.listener(|this, hover: &bool, _, cx| {
                if let Some(mini) = &mut this.panel_state.browser.floating {
                    mini.open = *hover;
                    cx.notify();
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &MouseDownEvent, _, _| {
                    if let Some(mini) = &mut this.panel_state.browser.floating {
                        mini.drag = Some(e.position - origin);
                    }
                }),
            );
        if mini.open || mini.drag.is_some() {
            controls = controls
                .h(px(32.))
                .gap(px(2.))
                .px(px(2.))
                .rounded(px(8.))
                .border_1()
                .border_color(self.over())
                .bg(self.surface())
                .shadow_lg();
            for (i, (name, label)) in [
                ("panel-right", "Open in right panel"),
                ("picture-in-picture-2", "Pop into separate window"),
                ("x", "Close floating preview"),
            ]
            .into_iter()
            .enumerate()
            {
                let over = self.over();
                let button = row()
                    .id(("preview-overlay", i))
                    .aria_label(label)
                    .cursor_pointer()
                    .rounded(px(5.))
                    .size(px(24.))
                    .justify_center()
                    .hover(move |s| s.bg(over))
                    .child(icon(name).size(px(14.)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.panel_state.browser.floating = None;
                        match i {
                            0 => this.open_panel(Panel::Browser),
                            1 => this.detach_preview(cx),
                            _ => {}
                        }
                        cx.notify();
                    }));
                controls = controls.child(self.with_hint(
                    button,
                    format!("mini-preview-{i}"),
                    label.into(),
                    true,
                    cx,
                ));
            }
        } else {
            controls = controls
                .size(px(12.))
                .justify_center()
                .child(div().size(px(8.)).rounded_full().bg(rgb(0x555555)));
        }
        Some(
            div()
                .absolute()
                .occlude()
                .left(origin.x)
                .top(origin.y)
                .w(width)
                .h(height)
                .rounded(px(12.))
                .overflow_hidden()
                .border_1()
                .border_color(self.over())
                .bg(if self.state.options.light {
                    self.over()
                } else {
                    rgb(0x121212)
                })
                .when_some(b.screen.image.clone(), |s, image| {
                    s.child(
                        img(image)
                            .absolute()
                            .size_full()
                            .object_fit(ObjectFit::Contain),
                    )
                })
                .child(controls),
        )
    }
}
