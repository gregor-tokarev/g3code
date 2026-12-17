//! The main window's normal frame belongs to the local desktop. A second
//! window opened for a different server must not replace it.
use super::*;
use serde::{Deserialize, Serialize};
use std::{cell::Cell, fs, path::Path, rc::Rc, time::Duration};

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
struct Frame {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    maximized: bool,
}

pub(super) struct Placement {
    pub bounds: WindowBounds,
    path: Option<PathBuf>,
}

impl Frame {
    fn from_bounds(bounds: WindowBounds) -> Self {
        let b = bounds.get_bounds();
        let logical = |v: Pixels| f32::from(v).round() as i32;
        Self {
            x: logical(b.origin.x),
            y: logical(b.origin.y),
            width: logical(b.size.width),
            height: logical(b.size.height),
            maximized: matches!(bounds, WindowBounds::Maximized(_)),
        }
    }

    fn visible(self, cx: &App) -> Option<WindowBounds> {
        if self.width < 400 || self.height < 360 {
            return None;
        }
        let rect = Bounds::new(
            point(px(self.x as f32), px(self.y as f32)),
            size(px(self.width as f32), px(self.height as f32)),
        );
        // Don't restore an unreachable title bar after disconnecting a monitor.
        let display = cx.displays().into_iter().find(|display| {
            let b = display.bounds();
            rect.top() >= b.top() - px(24.)
                && rect.top() + px(48.) <= b.bottom()
                && rect.left() + px(128.) <= b.right()
                && rect.right() - px(128.) >= b.left()
        })?;
        let usable = display.visible_bounds();
        let mut clipped = rect;
        clipped.size = rect.size.min(&usable.size);
        clipped.origin.x = rect
            .left()
            .clamp(usable.left(), usable.right() - clipped.size.width);
        clipped.origin.y = rect
            .top()
            .clamp(usable.top(), usable.bottom() - clipped.size.height);
        Some(if self.maximized {
            WindowBounds::Maximized(clipped)
        } else {
            WindowBounds::Windowed(clipped)
        })
    }

    fn store(self, path: &Path) {
        let tmp = path.with_extension(format!("{}.tmp", Id::new_v4()));
        if let Ok(data) = serde_json::to_vec(&self)
            && (fs::write(&tmp, data).is_err() || fs::rename(&tmp, path).is_err())
        {
            let _ = fs::remove_file(tmp);
        }
    }
}

impl Placement {
    pub fn initial_bounds(&self) -> WindowBounds {
        if cfg!(target_os = "linux") {
            // Set the restore frame before asking the X11 window manager to zoom.
            WindowBounds::Windowed(self.bounds.get_bounds())
        } else {
            self.bounds
        }
    }

    pub fn load(client: &Client, cx: &App) -> Self {
        let path = client
            .recovery_dir
            .parent()
            .filter(|_| cx.windows().is_empty())
            .map(|p| p.join("window.json"));
        let bounds = path
            .as_ref()
            .and_then(|path| fs::read(path).ok())
            .and_then(|data| serde_json::from_slice::<Frame>(&data).ok())
            .and_then(|saved| saved.visible(cx))
            .unwrap_or_else(|| {
                let mut size = size(px(1100.), px(780.));
                if let Some(display) = cx.primary_display() {
                    size = size.min(&display.visible_bounds().size);
                }
                WindowBounds::centered(None, size, cx)
            });
        Self { bounds, path }
    }

    pub fn observe(self, window: &mut Window, cx: &mut Context<settings::Desktop>) {
        #[cfg(target_os = "linux")]
        {
            let origin = self.path.as_ref().map(|_| self.bounds.get_bounds().origin);
            let maximized = matches!(self.bounds, WindowBounds::Maximized(_));
            // GPUI requests a server frame on X11 without a compositor. We
            // draw our own opaque frame, including on noncomposited desktops.
            window.on_next_frame(move |window, _| {
                if let Err(e) = prepare_x11(window, origin) {
                    eprintln!("Could not set the X11 window frame: {e}");
                }
                if maximized && !window.is_maximized() {
                    window.zoom_window();
                }
            });
        }
        let Some(path) = self.path else { return };
        let frame = Rc::new(Cell::new(Frame::from_bounds(self.bounds)));
        let dirty = Rc::new(Cell::new(false));
        let mut pending = None;
        cx.on_release({
            let (frame, dirty, path) = (frame.clone(), dirty.clone(), path.clone());
            move |_, _| {
                if dirty.get() {
                    frame.get().store(&path);
                }
            }
        })
        .detach();
        cx.observe_window_bounds(window, move |_, window, cx| {
            if window.is_fullscreen() {
                return;
            }
            let next = if window.is_maximized() {
                Frame {
                    maximized: true,
                    ..frame.get()
                }
            } else {
                Frame::from_bounds(window.window_bounds())
            };
            if frame.get() == next || next.visible(cx).is_none() {
                return;
            }
            frame.set(next);
            dirty.set(true);
            let (path, dirty, frame) = (path.clone(), dirty.clone(), frame.clone());
            // Replacing the task cancels the previous timer during a drag.
            drop(pending.replace(cx.spawn_in(window, async move |weak, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(250))
                    .await;
                // A resize can be followed by a separate move event. In
                // particular, X11 unmaximizes in those two steps.
                let _ = weak.update_in(cx, |_, w, cx| {
                    if !w.is_maximized() && !w.is_fullscreen() {
                        let latest = Frame::from_bounds(w.window_bounds());
                        #[cfg(target_os = "linux")]
                        let latest = root_position(w, latest).unwrap_or(latest);
                        if latest.visible(cx).is_some() {
                            frame.set(latest);
                        }
                    }
                });
                frame.get().store(&path);
                dirty.set(false);
            })));
        })
        .detach();
    }
}

#[cfg(target_os = "linux")]
fn x11_id(window: &Window) -> anyhow::Result<Option<u32>> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    Ok(match HasWindowHandle::window_handle(window)?.as_raw() {
        RawWindowHandle::Xcb(h) => Some(h.window.get()),
        RawWindowHandle::Xlib(h) => Some(h.window as u32),
        _ => None,
    })
}

// Some X11 window managers report coordinates relative to their frame on
// restore. Only query the screen position once the move has settled.
#[cfg(target_os = "linux")]
fn root_position(window: &Window, mut frame: Frame) -> anyhow::Result<Frame> {
    use x11rb::{connection::Connection, protocol::xproto::ConnectionExt};
    let Some(id) = x11_id(window)? else {
        return Ok(frame);
    };
    let (conn, screen) = x11rb::connect(None)?;
    let root = conn.setup().roots[screen].root;
    let point = conn.translate_coordinates(id, root, 0, 0)?.reply()?;
    if point.same_screen {
        let logical = |v: i16| (f32::from(v) / window.scale_factor()).round() as i32;
        frame.x = logical(point.dst_x);
        frame.y = logical(point.dst_y);
    }
    Ok(frame)
}

#[cfg(target_os = "linux")]
fn prepare_x11(window: &Window, origin: Option<Point<Pixels>>) -> anyhow::Result<()> {
    use x11rb::{
        connection::Connection,
        protocol::xproto::{ConfigureWindowAux, ConnectionExt as _, PropMode},
        wrapper::ConnectionExt as _,
    };

    let Some(id) = x11_id(window)? else {
        return Ok(());
    };
    let (conn, _) = x11rb::connect(None)?;
    let motif = conn.intern_atom(false, b"_MOTIF_WM_HINTS")?.reply()?.atom;
    conn.change_property32(PropMode::REPLACE, id, motif, motif, &[2, 0, 0, 0, 0])?
        .check()?;
    // Some window managers place newly mapped windows for us, ignoring
    // their requested position until the first ConfigureWindow.
    if let Some(pos) = origin
        && !window.is_maximized()
        && !window.is_fullscreen()
    {
        let to_px = |v: Pixels| (f32::from(v) * window.scale_factor()).round() as i32;
        conn.configure_window(
            id,
            &ConfigureWindowAux::new().x(to_px(pos.x)).y(to_px(pos.y)),
        )?
        .check()?;
    }
    conn.flush()?;
    Ok(())
}

pub(super) fn resize_edges(root: Stateful<Div>, window: &Window) -> Stateful<Div> {
    if !cfg!(target_os = "linux") || window.is_maximized() || window.is_fullscreen() {
        return root;
    }
    use ResizeEdge::*;
    let edge = |side, cursor| {
        div().absolute().occlude().cursor(cursor).on_mouse_down(
            MouseButton::Left,
            move |_, w, cx| {
                cx.stop_propagation();
                w.start_window_resize(side);
            },
        )
    };
    // Paint the corner hit areas last so a diagonal drag wins at the ends.
    let corner = px(8.);
    let width = px(5.);
    root.child(
        edge(Top, CursorStyle::ResizeUpDown)
            .top_0()
            .left_0()
            .right_0()
            .h(width),
    )
    .child(
        edge(Bottom, CursorStyle::ResizeUpDown)
            .bottom_0()
            .left_0()
            .right_0()
            .h(width),
    )
    .child(
        edge(Left, CursorStyle::ResizeLeftRight)
            .left_0()
            .top_0()
            .bottom_0()
            .w(width),
    )
    .child(
        edge(Right, CursorStyle::ResizeLeftRight)
            .right_0()
            .top_0()
            .bottom_0()
            .w(width),
    )
    .child(
        edge(TopLeft, CursorStyle::ResizeUpLeftDownRight)
            .left_0()
            .top_0()
            .size(corner),
    )
    .child(
        edge(TopRight, CursorStyle::ResizeUpRightDownLeft)
            .right_0()
            .top_0()
            .size(corner),
    )
    .child(
        edge(BottomLeft, CursorStyle::ResizeUpRightDownLeft)
            .left_0()
            .bottom_0()
            .size(corner),
    )
    .child(
        edge(BottomRight, CursorStyle::ResizeUpLeftDownRight)
            .right_0()
            .bottom_0()
            .size(corner),
    )
}
