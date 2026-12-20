use super::*;
use ink::{COLORS, Ink, Tool};

const TOOLS: [(Tool, &str, &str); 4] = [
    (Tool::Draw, "pencil", "Draw"),
    (Tool::Arrow, "arrow-up-right", "Arrow"),
    (Tool::Text, "type", "Text"),
    (Tool::Erase, "eraser", "Erase"),
];

impl MediaPreview {
    fn size(&self) -> Point<f32> {
        point(self.width, self.height)
    }
    pub(super) fn scale(&self, window: &Window) -> f32 {
        self.layout(window).scale
    }
    fn source_position(&self, p: Point<Pixels>, window: &Window) -> Point<f32> {
        let delta = p - self.bounds.get().origin;
        let scale = self.scale(window);
        point(
            (unscale_px(delta.x) / scale).clamp(0., self.width),
            (unscale_px(delta.y) / scale).clamp(0., self.height),
        )
    }
    fn finish(&mut self, window: &Window, cx: &App) {
        let (s, d) = (self.scale(window), self.size());
        if let Some(ink) = &mut self.ink {
            ink.finish(s, d, cx);
        }
    }
    fn set_tool(&mut self, tool: Tool, window: &Window, cx: &App) {
        self.finish(window, cx);
        if let Some(ink) = &mut self.ink {
            ink.tool = tool;
        }
    }
}

impl Workspace {
    pub(super) fn edit_media(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(m) = &mut self.media
            && m.owner.is_some()
        {
            if m.ink.as_ref().is_some_and(|ink| ink.saving) {
                return;
            }
            if m.ink.take().is_some() {
                m.viewer.focus = Target::Edit;
            } else {
                m.ink = Some(Ink::default());
                m.viewer.focus = Target::Done;
                m.viewer.keyboard = true;
            }
            self.focus.focus(window, cx);
        }
        cx.notify();
    }

    fn save_annotation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(m) = &mut self.media else {
            return;
        };
        m.finish(window, cx);
        let (Some(owner), Some(ink)) = (m.owner, m.ink.as_mut()) else {
            return;
        };
        if ink.saving {
            return;
        }
        if ink.marks.is_empty() {
            m.ink = None;
            m.viewer.focus = Target::Edit;
            self.focus.focus(window, cx);
            cx.notify();
            return;
        }
        let Some(root) = self.client.recovery_dir.parent().map(Path::to_path_buf) else {
            return;
        };
        let size = (m.width as u32, m.height as u32);
        let marks = ink.marks.clone();
        let original = m.path.clone();
        let source = original.clone();
        ink.saving = true;
        cx.spawn_in(window, async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { ink::flatten(&source, size, marks, &root) })
                .await;
            let _ = view.update_in(cx, move |this, window, cx| {
                let current = this
                    .media
                    .as_mut()
                    .filter(|m| m.owner == Some(owner) && m.path == original);
                match result {
                    Ok(path) => {
                        if let Some(file) = this
                            .attachments
                            .get_mut(&owner)
                            .and_then(|files| files.iter_mut().find(|file| **file == original))
                        {
                            *file = path.clone();
                            if let Some(m) = current {
                                m.path = path.clone();
                                if let Some(current) = m.gallery.get_mut(m.index) {
                                    *current = path.clone();
                                }
                                m.ink = None;
                                m.viewer = Viewer::default();
                                m.viewer.focus = Target::Edit;
                            }
                            this.update_image_links(owner, &original, Some(&path), window, cx);
                            this.files_changed(owner, cx);
                        }
                    }
                    Err(error) => {
                        if let Some(m) = current
                            && let Some(ink) = &mut m.ink
                        {
                            ink.saving = false;
                        }
                        this.toast = Some(format!("Cannot save annotation. {error}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(in crate::ui) fn media_key(
        &mut self,
        k: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(m) = &mut self.media else {
            return;
        };
        let key = k.key.as_str();
        let mods = &k.modifiers;
        let plain = !mods.control && !mods.platform && !mods.alt;
        let activate = plain && matches!(key, "enter" | "space");
        let focus = m.viewer.focus;
        m.viewer.keyboard = true;
        if m.ink.as_ref().is_some_and(|ink| ink.saving) {
            // Keep the dialog modal until its attachment has been replaced.
        } else if m.ink.as_ref().is_some_and(|ink| ink.typing.is_some()) {
            match key {
                "escape" => m.ink.as_mut().unwrap().typing = None,
                "enter" | "tab" => m.finish(window, cx),
                _ => return,
            }
            m.viewer.focus = Target::Done;
            self.focus.focus(window, cx);
        } else if key == "tab" {
            let gallery = m.can_step();
            let mut stops = vec![Target::Close];
            if gallery {
                stops.push(Target::Previous);
            }
            stops.extend([Target::Frame, Target::Image]);
            if let Some(ink) = &m.ink {
                stops.push(match focus {
                    Target::Tool(_) => focus,
                    _ => Target::Tool(ink.tool),
                });
                stops.extend((0..COLORS.len()).map(Target::Color));
                if ink.can_undo() {
                    stops.push(Target::Undo);
                }
                stops.push(Target::Done);
            }
            if m.owner.is_some() {
                stops.push(Target::Edit);
            }
            if gallery {
                stops.push(Target::Next);
            }
            let i = stops.iter().position(|&stop| stop == focus).unwrap_or(0);
            let step = if mods.shift { stops.len() - 1 } else { 1 };
            m.viewer.focus = stops[(i + step) % stops.len()];
        } else if key == "escape" || activate && focus == Target::Close {
            if m.ink.is_some() {
                self.edit_media(window, cx);
            } else {
                self.close_media(window, cx);
            }
        } else if activate && focus == Target::Edit {
            self.edit_media(window, cx);
        } else if m.can_step()
            && plain
            && ((activate && matches!(focus, Target::Previous | Target::Next))
                || (matches!(key, "left" | "right") && !matches!(focus, Target::Tool(_))))
        {
            self.step_image(
                key == "right" || activate && focus == Target::Next,
                true,
                cx,
            );
        } else if let Some(ink) = &mut m.ink {
            let undo = if cfg!(target_os = "macos") {
                mods.platform && !mods.control
            } else {
                mods.control && !mods.platform
            };
            if key == "z" && undo && !mods.shift && !mods.alt || activate && focus == Target::Undo {
                ink.undo();
            } else if activate && let Target::Color(index) = focus {
                ink.set_color(index);
            } else if activate && let Target::Tool(tool) = focus {
                ink.stop();
                ink.tool = tool;
            } else if let Target::Tool(tool) = focus
                && matches!(key, "left" | "right" | "down" | "up")
            {
                let i = TOOLS
                    .iter()
                    .position(|(candidate, _, _)| *candidate == tool)
                    .unwrap_or(0);
                let step = if matches!(key, "left" | "up") {
                    TOOLS.len() - 1
                } else {
                    1
                };
                m.viewer.focus = Target::Tool(TOOLS[(i + step) % TOOLS.len()].0);
            } else if plain && !mods.shift {
                match key {
                    "enter" => self.save_annotation(window, cx),
                    "space" if focus == Target::Done => self.save_annotation(window, cx),
                    "d" => {
                        ink.stop();
                        ink.tool = Tool::Draw;
                    }
                    "a" => {
                        ink.stop();
                        ink.tool = Tool::Arrow;
                    }
                    "t" => {
                        ink.stop();
                        ink.tool = Tool::Text;
                    }
                    "e" => {
                        ink.stop();
                        ink.tool = Tool::Erase;
                    }
                    _ => (),
                }
            }
        } else if plain {
            m.viewer_key(key, window);
        }
        cx.stop_propagation();
        window.prevent_default();
        cx.notify();
    }

    fn annotation_toolbar(
        &self,
        ink: &Ink,
        viewer: &Viewer,
        width: f32,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let height = px(if width < 640. { 32. } else { 28. });
        let mut bar = row()
            .id("ink-tools")
            .occlude()
            .whitespace_nowrap()
            .flex_wrap()
            .justify_center()
            .gap(px(4.))
            .when(width < 540., |s| s.w(px(width - 112.)))
            .p(px(4.))
            .rounded(px(8.))
            .border_1()
            .border_color(self.edge())
            .bg(self.surface())
            .font_weight(weight())
            .on_click(|_, _, cx| cx.stop_propagation());
        let mut tools = row().flex_none();
        for (tool, glyph, label) in TOOLS {
            let active = ink.tool == tool;
            let show_label =
                width >= 1024. || width >= 640. && matches!(tool, Tool::Draw | Tool::Erase);
            tools = tools.child(
                row()
                    .id(label)
                    .relative()
                    .aria_label(label)
                    .justify_center()
                    .when(!show_label, |s| {
                        s.w(px(if width < 640. { 34. } else { 30. }))
                    })
                    .cursor_pointer()
                    .h(height)
                    .px(px(5.))
                    .gap(px(6.))
                    .rounded(px(7.))
                    .when(active, |s| s.bg(rgba(0x8888882a)))
                    .hover(|s| s.bg(rgba(0x88888832)))
                    .child(icon(glyph).text_color(self.fg()))
                    .when(show_label, |s| s.child(label))
                    .when(viewer.focused(Target::Tool(tool)), |s| {
                        s.child(focus_ring(7.))
                    })
                    .on_click(cx.listener(move |this, _, w, cx| {
                        if let Some(m) = &mut this.media {
                            m.set_tool(tool, w, cx);
                            m.viewer.focus = Target::Tool(tool);
                            m.viewer.keyboard = false;
                        }
                        this.focus.focus(w, cx);
                        cx.notify();
                        cx.stop_propagation();
                    })),
            );
        }
        bar = bar.child(tools);
        let mut colors = row().px(px(4.)).h(height).flex_none();
        for (i, color) in COLORS.iter().copied().enumerate() {
            colors = colors.child(
                row()
                    .id(format!("ink-{i}"))
                    .relative()
                    .when(viewer.focused(Target::Color(i)), |s| {
                        s.child(focus_ring(7.))
                    })
                    .cursor_pointer()
                    .justify_center()
                    .size(px(28.))
                    .rounded(px(7.))
                    .when(i == ink.swatch, |s| s.bg(self.over()))
                    .hover(|s| s.bg(rgba(0x88888833)))
                    .child(
                        div()
                            .size(px(16.))
                            .border_1()
                            .border_color(rgba(0xffffff33))
                            .rounded_full()
                            .bg(rgb(color)),
                    )
                    .on_click(cx.listener(move |this, _, w, cx| {
                        if let Some(m) = &mut this.media
                            && let Some(ink) = &mut m.ink
                        {
                            m.viewer.focus = Target::Color(i);
                            m.viewer.keyboard = false;
                            ink.set_color(i);
                            if let Some((_, field)) = &ink.typing {
                                field.update(cx, |s, cx| s.focus(w, cx));
                            }
                        }
                        cx.notify();
                        cx.stop_propagation();
                    })),
            );
        }
        bar.child(colors)
            .child(
                row()
                    .id("ink-undo")
                    .relative()
                    .flex_none()
                    .justify_center()
                    .when(width < 640., |s| s.w(px(38.)))
                    .when(viewer.focused(Target::Undo), |s| s.child(focus_ring(7.)))
                    .cursor_pointer()
                    .h(height)
                    .px(px(8.))
                    .gap(px(5.))
                    .when(!ink.can_undo(), |s| s.opacity(0.55))
                    .rounded(px(7.))
                    .hover(|s| s.bg(rgba(0x88888824)))
                    .child(icon("undo-2"))
                    .aria_label("Undo")
                    .when(width >= 640., |s| s.child("Undo"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(ink) = this.media.as_mut().and_then(|m| m.ink.as_mut()) {
                            ink.undo();
                        }
                        cx.notify();
                        cx.stop_propagation();
                    })),
            )
            .child(
                row()
                    .id("ink-save")
                    .cursor_pointer()
                    .h(height)
                    .relative()
                    .flex_none()
                    .justify_center()
                    .when(width < 640., |s| s.min_w(px(60.)))
                    .px(px(10.))
                    .when(viewer.focused(Target::Done), |s| {
                        s.border_1().border_color(rgb(0x10295a))
                    })
                    .rounded(px(8.))
                    .bg(self.scheme_color("accent", rgb(0x346bf1)))
                    .text_color(rgb(0xffffff))
                    .child(if ink.saving { "Saving…" } else { "Done" })
                    .on_click(cx.listener(|this, _, w, cx| {
                        this.save_annotation(w, cx);
                        cx.stop_propagation();
                    })),
            )
    }

    pub(super) fn overlay_ink(
        &self,
        media: &MediaPreview,
        ink: &Ink,
        scale: f32,
        width: f32,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let mut layer = div()
            .id("ink-layer")
            .absolute()
            .inset_0()
            .cursor(match ink.tool {
                Tool::Text => CursorStyle::IBeam,
                Tool::Erase => CursorStyle::PointingHand,
                _ => CursorStyle::Crosshair,
            })
            .child(capture_bounds(&media.bounds))
            .child(ink.paint(scale, media.size(), cx))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &MouseDownEvent, window, cx| {
                    if let Some(m) = &mut this.media {
                        let (p, s) = (m.source_position(e.position, window), m.scale(window));
                        m.finish(window, cx);
                        m.viewer.focus = Target::Done;
                        m.viewer.keyboard = false;
                        if let Some(ink) = &mut m.ink {
                            ink.start(p, s, window, cx);
                        }
                    }
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, window, cx| {
                if let Some(m) = &mut this.media {
                    let p = m.source_position(e.position, window);
                    if let Some(ink) = &mut m.ink {
                        if !e.dragging() {
                            ink.stop();
                        } else if ink.drag(p) {
                            cx.notify();
                        }
                    }
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, e: &MouseUpEvent, w, cx| {
                    if let Some(m) = &mut this.media {
                        let p = m.source_position(e.position, w);
                        if let Some(ink) = &mut m.ink {
                            ink.drag(p);
                            ink.stop();
                            cx.notify();
                        }
                    }
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if let Some(ink) = this.media.as_mut().and_then(|m| m.ink.as_mut()) {
                        ink.stop();
                        cx.notify();
                    }
                }),
            )
            .child(
                row()
                    .absolute()
                    .bottom(relative(1.))
                    .mb(px(8.))
                    .left_0()
                    .w_full()
                    .justify_center()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        self.annotation_toolbar(ink, &media.viewer, width, cx)
                            .flex_none(),
                    ),
            );
        if let Some((pt, input)) = &ink.typing {
            let x = (pt.x * scale).min((media.width * scale - 192.).max(0.));
            layer = layer.child(
                row()
                    .id("ink-label")
                    .absolute()
                    .left(px(x))
                    .top(px(if pt.y > media.height / 2. {
                        (pt.y * scale - 36.).max(0.)
                    } else {
                        pt.y * scale + 28.
                    }))
                    .occlude()
                    .w(px(192.))
                    .h(px(30.))
                    .border_1()
                    .border_color(rgb(0x346bf1))
                    .bg(self.over())
                    .rounded(px(6.))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        Input::new(input)
                            .appearance(false)
                            .bordered(false)
                            .w_full()
                            .text_size(px(12.)),
                    ),
            );
        }
        layer
    }
}
