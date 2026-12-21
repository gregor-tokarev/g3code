use super::*;

struct Inspector {
    browser: Browser,
    viewport: Viewport,
    refresh: Option<Task<()>>,
    focus: FocusHandle,
}

impl Render for Inspector {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let size = window.viewport_size();
        let view = Viewport {
            width: (f32::from(size.width) as u32).clamp(64, 3840),
            height: (f32::from(size.height) as u32).clamp(64, 3840),
            dark: self.viewport.dark,
        };
        if view != self.viewport
            && let Some(sender) = &self.browser.channel
            && sender.try_send(Action::View(view)).is_ok()
        {
            self.viewport = view;
            // Chrome can skip the first frame after a resize when nothing
            // else has changed. Request one still frame after resizing stops.
            self.refresh = Some(cx.spawn(async move |weak, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(180))
                    .await;
                let _ = weak.update(cx, |this, _| {
                    if this.viewport == view
                        && this.browser.screen.size != (view.width, view.height)
                        && let Some(sender) = &this.browser.channel
                    {
                        let _ = sender.try_send(Action::RefreshFrame);
                    }
                });
            }));
        }
        self.browser
            .screen
            .render()
            .track_focus(&self.focus)
            .size_full()
            .bg(if self.viewport.dark == Some(false) {
                rgb(0xffffff)
            } else {
                rgb(0x292929)
            })
            .text_color(if self.viewport.dark == Some(false) {
                rgb(0x292929)
            } else {
                rgb(0xeeeeee)
            })
            .when_some(self.browser.error.clone(), |s, msg| {
                s.child(div().p(px(18.)).child(msg))
            })
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, w, cx| {
                let k = &e.keystroke;
                if (k.modifiers.control || k.modifiers.platform) && k.key == "w" {
                    w.remove_window();
                } else {
                    this.browser.send_key(k, cx);
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &MouseDownEvent, w, cx| {
                    this.focus.focus(w, cx);
                    this.browser
                        .mouse("mousePressed", e.position, e.click_count, None)
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, e: &MouseUpEvent, _, _| {
                    this.browser
                        .mouse("mouseReleased", e.position, e.click_count, None)
                }),
            )
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, _| {
                this.browser.mouse("mouseMoved", e.position, 0, None)
            }))
            .on_scroll(cx.listener(|this, e: &ScrollEvent, _, cx| {
                this.browser.mouse(
                    "mouseWheel",
                    e.position,
                    0,
                    Some(e.delta.pixel_delta(px(30.))),
                );
                cx.stop_propagation();
            }))
    }
}

impl Workspace {
    pub(super) fn open_preview_tools(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .panel_state
            .browser
            .channel
            .as_ref()
            .is_none_or(|c| c.is_closed())
        {
            self.navigate_preview(String::new(), window, cx);
        }
        let Some(source) = self.panel_state.browser.channel.as_ref() else {
            return;
        };
        let viewport = Viewport {
            width: 800,
            height: 600,
            dark: Some(!self.state.options.light),
        };
        let (sender, input) = mpsc::channel(128);
        let (updates, output) = async_channel::bounded(4);
        if source
            .try_send(Action::Attach(host::Attach {
                viewport,
                device_scale: 1.0,
                input,
                updates,
                inspector: true,
            }))
            .is_err()
        {
            self.temporary_notice("Unable to connect to the browser tab.".into(), cx);
            return;
        }
        let tab = self.panel_state.browser_id;
        let generation = self.panel_state.browser.generation;
        let owner = cx.weak_entity();
        let url = &self.panel_state.browser.url;
        let title = format!(
            "Developer Tools - {}",
            if url.is_empty() { "about:blank" } else { url }
        );
        let bounds = Bounds::centered(None, size(px(800.), px(600.)), cx);
        cx.open_window(
            WindowOptions {
                titlebar: Some(TitlebarOptions {
                    title: Some(title.into()),
                    ..Default::default()
                }),
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            move |window, cx| {
                cx.new(|cx: &mut Context<Inspector>| {
                    if let Some(main) = owner.upgrade() {
                        cx.observe_in(&main, window, move |_, main, w, cx| {
                            if main
                                .read(cx)
                                .panel_state
                                .browser_tab(tab)
                                .is_none_or(|p| p.generation != generation)
                            {
                                w.remove_window();
                            }
                        })
                        .detach();
                        cx.observe_release_in(&main, window, |_, _, w, _| w.remove_window())
                            .detach();
                    }
                    cx.spawn_in(window, async move |weak, cx| {
                        while let Ok(update) = output.recv().await {
                            if weak
                                .update_in(cx, |this, w, cx| {
                                    match update {
                                        Update::Frame(image) => {
                                            let (width, height) = image.dimensions();
                                            // Mouse events use the coordinates of the
                                            // currently visible frame during resizing.
                                            this.browser.viewport = Some(Viewport {
                                                width,
                                                height,
                                                dark: this.viewport.dark,
                                            });
                                            this.browser.screen.present(image, w, cx)
                                        }
                                        Update::Failure(message) => {
                                            this.browser.error = Some(message)
                                        }
                                        _ => return,
                                    }
                                    cx.notify();
                                })
                                .is_err()
                            {
                                return;
                            }
                        }
                        let _ = weak.update_in(cx, |this, w, _| {
                            if this.browser.error.is_none() {
                                w.remove_window();
                            }
                        });
                    })
                    .detach();
                    let focus = cx.focus_handle();
                    focus.focus(window, cx);
                    Inspector {
                        browser: Browser {
                            channel: Some(sender),
                            viewport: Some(viewport),
                            ..Default::default()
                        },
                        viewport,
                        refresh: None,
                        focus,
                    }
                })
            },
        )
        .detach_and_log_err(cx);
    }
}
