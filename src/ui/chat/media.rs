use super::*;
use std::path::Path;
mod editor;
mod export;
mod ink;
mod viewer;
use viewer::{Target, Viewer};

fn focus_ring(radius: f32) -> Div {
    div()
        .absolute()
        .inset_0()
        .rounded(px(radius))
        .border_2()
        .border_color(rgb(0x3265f5))
}

pub(in crate::ui) struct MediaPreview {
    path: PathBuf,
    diagram: bool,
    owner: Option<Id>,
    return_focus: Option<FocusHandle>,
    gallery: Vec<PathBuf>,
    index: usize,
    width: f32,
    height: f32,
    ink: Option<ink::Ink>,
    viewer: Viewer,
    bounds: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
}

impl MediaPreview {
    pub(in crate::ui) fn set_diagram(&mut self) {
        self.diagram = true;
    }
    fn can_step(&self) -> bool {
        self.gallery.len() > 1
            && !self
                .ink
                .as_ref()
                .is_some_and(|ink| ink.saving || ink.can_undo() || !ink.marks.is_empty())
    }
}

impl Workspace {
    pub(in crate::ui) fn picture_path(path: &Path) -> bool {
        path.extension().and_then(|s| s.to_str()).is_some_and(|s| {
            matches!(
                s.to_ascii_lowercase().as_str(),
                "png" | "jpg" | "jpeg" | "webp" | "gif"
            )
        })
    }

    pub(in crate::ui) fn image_attachment(&self, path: &Path) -> bool {
        !self.client.remote && Self::picture_path(path) && !path.is_dir()
    }

    pub(super) fn image_chip(
        &self,
        id: String,
        path: PathBuf,
        owner: Option<Id>,
        size: f32,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let radius = px((size / 6.).min(8.));
        div()
            .id(id)
            .relative()
            .size(px(size))
            .flex_none()
            .cursor_pointer()
            .bg(self.bg())
            .rounded(radius)
            .when(owner.is_some(), |s| {
                s.focusable().tab_stop(true).aria_label("Preview image")
            })
            .child(
                img(path.clone())
                    .size_full()
                    .rounded(radius)
                    .object_fit(ObjectFit::Cover),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.open_image(path.clone(), owner, window, cx);
            }))
    }

    pub(in crate::ui) fn open_image(
        &mut self,
        path: PathBuf,
        owner: Option<Id>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match image::image_dimensions(&path) {
            Ok((width, height)) if width > 0 && height > 0 => {
                // Use only images attached to this draft, in thumbnail order.
                let gallery = owner
                    .and_then(|id| self.attachments.get(&id))
                    .into_iter()
                    .flatten()
                    .filter(|p| self.image_attachment(p))
                    .cloned()
                    .collect::<Vec<_>>();
                let index = gallery.iter().position(|p| *p == path).unwrap_or(0);
                self.media = Some(MediaPreview {
                    path,
                    diagram: false,
                    owner,
                    // Opening a draft image suspends focus on its thumbnail
                    // or inline reference, even if the gallery later moves.
                    return_focus: owner.and_then(|_| window.focused(cx)),
                    gallery,
                    index,
                    width: width as f32,
                    height: height as f32,
                    ink: None,
                    viewer: Viewer::default(),
                    bounds: Default::default(),
                });
                self.focus.focus(window, cx);
            }
            _ => self.toast = Some("Could not open this image.".into()),
        }
        cx.notify();
    }

    fn step_image(&mut self, next: bool, keyboard: bool, cx: &mut Context<Self>) {
        let Some(m) = &mut self.media else {
            return;
        };
        let count = m.gallery.len();
        if !m.can_step() {
            return;
        }
        let index = (m.index + if next { 1 } else { count - 1 }) % count;
        let path = &m.gallery[index];
        if let Ok((w, h)) = image::image_dimensions(path) {
            m.width = w as f32;
            m.height = h as f32;
            m.path = path.clone();
            m.index = index;
            let focus = match (keyboard, m.viewer.focus) {
                (true, Target::Tool(_) | Target::Color(_) | Target::Done | Target::Undo) => {
                    Target::Edit
                }
                (true, focus) => focus,
                (false, _) if next => Target::Next,
                (false, _) => Target::Previous,
            };
            m.ink = None;
            m.viewer = Viewer::default();
            m.viewer.focus = focus;
            m.viewer.keyboard = keyboard;
        } else {
            self.toast = Some("Could not open this image.".into());
        }
        cx.notify();
    }

    fn close_media(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(media) = self.media.take() else {
            return;
        };
        if let Some(handle) = media.return_focus.filter(|h| h.is_rendered(window)) {
            handle.focus(window, cx);
        } else if !media
            .owner
            .is_some_and(|id| self.focus_side(id, window, cx))
        {
            self.focus_composer(window, cx);
        }
        cx.notify();
    }

    pub(in crate::ui) fn media_overlay(
        &mut self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        self.media.as_mut()?.viewer.refit(window);
        let media = self.media.as_ref()?;
        let layout = media.layout(window);
        let width = unscale_px(window.viewport_size().width);
        let file = &media.path;
        let mut name = if media.diagram {
            "Mermaid diagram".to_owned()
        } else if self
            .client
            .recovery_dir
            .parent()
            .is_some_and(|root| file.starts_with(root.join("attachments")))
        {
            format!(
                "image.{}",
                file.extension().unwrap_or_default().to_string_lossy()
            )
        } else {
            file.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string()
        };
        if media.gallery.len() > 1 {
            name.push_str(&format!(" ({}/{})", media.index + 1, media.gallery.len()));
        }
        let frame = col()
            .id("image-frame")
            .relative()
            .occlude()
            .items_center()
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .relative()
                    .rounded(px(8.))
                    .w(px(layout.frame.x))
                    .h(px(layout.frame.y))
                    .bg(self.bg())
                    .shadow_lg()
                    .when(media.ink.is_none(), |s| {
                        s.child(self.image_viewport(media, &layout, cx))
                    })
                    .when_some(media.ink.as_ref(), |s, ink| {
                        s.child(img(file.clone()).size_full().rounded(px(8.)))
                            .child(self.overlay_ink(media, ink, layout.scale, width, cx))
                    }),
            )
            .when(media.viewer.focused(Target::Frame), |s| {
                s.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .bottom(px(-28.))
                        .rounded(px(6.))
                        .border_1()
                        .border_color(rgb(0x3265f5)),
                )
            })
            .child(
                row()
                    .absolute()
                    .top(relative(1.))
                    .mt(px(7.))
                    .h(px(20.))
                    .gap(px(6.))
                    .text_size(px(12.))
                    .text_color(rgb(0xc4c4c4))
                    .max_w(px((width * 0.92 - 80.).max(60.)))
                    .child(div().min_w_0().truncate().child(name))
                    .when(media.owner.is_some(), |s| {
                        s.child(action_hint(
                            row()
                                .id("edit-media")
                                .cursor_pointer()
                                .justify_center()
                                .size(px(20.))
                                .flex_none()
                                .rounded(px(4.))
                                .when(media.ink.is_some(), |s| s.bg(rgb(0x3265f5)))
                                .child(icon("pencil").size(px(12.)).text_color(rgb(0xd4d4d4)))
                                .when(media.viewer.focused(Target::Edit), |s| {
                                    s.child(focus_ring(4.))
                                })
                                .on_click(cx.listener(|this, _, w, cx| {
                                    this.edit_media(w, cx);
                                    cx.stop_propagation();
                                })),
                            if media.ink.is_some() {
                                "Cancel drawing"
                            } else {
                                "Draw on image"
                            },
                        ))
                    }),
            );
        let overlay = col()
            .id("image-lightbox")
            .absolute()
            .inset_0()
            .pt(px(24. + layout.toolbar_offset))
            .occlude()
            .bg(rgba(0x000000bf))
            .items_center()
            .justify_center()
            .on_click(cx.listener(|this, _, w, cx| {
                if this.media.as_ref().is_some_and(|m| m.ink.is_none()) {
                    this.close_media(w, cx);
                }
                cx.stop_propagation();
            }))
            .child(frame)
            .when(media.gallery.len() > 1, |s| {
                s.children([false, true].map(|next| {
                    let target = if next { Target::Next } else { Target::Previous };
                    let label = if next { "Next image" } else { "Previous image" };
                    let glyph = if next {
                        "chevron-right"
                    } else {
                        "chevron-left"
                    };
                    row()
                        .id(label)
                        .aria_label(label)
                        .absolute()
                        .when(width < 640., |s| s.bottom(px(25.)).size(px(36.)))
                        .when(width >= 640., |s| {
                            s.top(relative(0.5)).mt(px(10.)).size(px(32.))
                        })
                        .when(next, |s| s.right(px(width * 0.04)))
                        .when(!next, |s| s.left(px(width * 0.04)))
                        .rounded(px(8.))
                        .justify_center()
                        .occlude()
                        .when(media.can_step(), |s| {
                            s.cursor_pointer().hover(|s| s.bg(rgb(0x1c1c1c)))
                        })
                        .when(!media.can_step(), |s| s.opacity(0.45))
                        .when(media.viewer.focused(target), |s| {
                            s.border_2().border_color(rgb(0xffffff))
                        })
                        .child(icon(glyph).size(px(18.)).text_color(rgb(0xffffff)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.step_image(next, false, cx);
                        }))
                }))
            })
            .child(
                row()
                    .id("image-close")
                    .absolute()
                    .top(px(76.))
                    .right(px(width * 0.04))
                    .cursor_pointer()
                    .size(px(if width < 640. { 38. } else { 34. }))
                    .rounded(px(9.))
                    .bg(rgba(0x000000aa))
                    .border_1()
                    .border_color(rgba(0xffffff32))
                    .justify_center()
                    .child(icon("x").text_color(rgb(0xffffff)))
                    .when(media.viewer.focused(Target::Close), |s| {
                        s.border_2().border_color(rgb(0xffffff))
                    })
                    .hover(|s| s.bg(rgb(0x212121)))
                    .on_click(cx.listener(|this, _, w, cx| {
                        cx.stop_propagation();
                        if this.media.as_ref().is_some_and(|m| m.ink.is_some()) {
                            this.edit_media(w, cx);
                        } else {
                            this.close_media(w, cx);
                        }
                    })),
            )
            .when(cfg!(target_os = "linux"), |s| {
                s.child(
                    row()
                        .absolute()
                        .top(px(14.))
                        .right_0()
                        .occlude()
                        .child(self.controls(cx)),
                )
            });
        Some(overlay)
    }
}
