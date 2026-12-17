//! Feed only the current preview tab's rendered frames to a local encoder.
//! The sender exists only after Shift-click. Closing the tab or hiding the
//! panel drops the sender and finalizes the file without capturing the desktop.
use super::*;
use anyhow::{Context as _, Result, ensure};
use resvg::{tiny_skia, usvg};
use std::{
    os::unix::fs::DirBuilderExt,
    process::Stdio,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{io::AsyncWriteExt, process::Command, sync::watch};

#[derive(Clone)]
struct Frame {
    pixels: Arc<RenderImage>,
    point: Option<(f32, f32, Option<Instant>)>,
    key: Option<(&'static str, Instant)>,
}

pub(super) struct Session {
    id: Id,
    mouse: bool,
    keys: bool,
    pub(super) size: (u32, u32),
    tx: watch::Sender<Frame>,
}

impl Session {
    pub(super) fn refresh(&self, pixels: Arc<RenderImage>) {
        self.tx.send_modify(|frame| frame.pixels = pixels);
    }

    pub(super) fn mouse(&self, x: f32, y: f32, down: bool) {
        if self.mouse {
            self.tx.send_modify(|frame| {
                frame.point = Some((x, y, (!down).then(Instant::now)));
            });
        }
    }

    // Only predefined navigation labels can reach the recording. Printable
    // input, text fields, clipboard contents and raw key events never do.
    pub(super) fn navigation(&self, key: &str, primary: bool, alt: bool) {
        if !self.keys {
            return;
        }
        let label = match (key, primary, alt) {
            ("r", true, _) => "Reload",
            ("left", _, true) => "Back",
            ("right", _, true) => "Forward",
            ("left", _, _) => "Left",
            ("right", _, _) => "Right",
            ("up", _, _) => "Up",
            ("down", _, _) => "Down",
            ("pageup", _, _) => "Page Up",
            ("pagedown", _, _) => "Page Down",
            ("home", _, _) => "Home",
            ("end", _, _) => "End",
            ("tab", _, _) => "Tab",
            ("enter", _, _) => "Enter",
            ("escape", _, _) => "Esc",
            _ => return,
        };
        self.tx
            .send_modify(|frame| frame.key = Some((label, Instant::now())));
    }
}

impl Workspace {
    pub(in crate::ui) fn stop_hidden_recording(&mut self) {
        if self.panel != Some(Panel::Browser)
            || self.settings.is_some()
            || self.panel_state.owner.as_ref().map(|o| o.0) != self.selected
        {
            self.panel_state.browser.recording = None;
        }
    }

    pub(super) fn camera(&mut self, shift: bool, cx: &mut Context<Self>) {
        let browser = &mut self.panel_state.browser;
        if browser.recording.take().is_some() {
            cx.notify();
            return;
        }
        if browser.url.is_empty() || browser.error.is_some() {
            return;
        }
        if !shift {
            self.capture_panel(cx);
            return;
        }
        let Some(pixels) = browser.screen.image.clone() else {
            return;
        };
        let Some(base) = self.client.recovery_dir.parent() else {
            return;
        };
        let root = base.join("recordings");
        let id = Id::new_v4();
        let thread = self.selected;
        let size = browser.screen.size;
        let (tx, rx) = watch::channel(Frame {
            pixels,
            point: None,
            key: None,
        });
        let fps = if self.preference("recording-rate", "30 fps") == "60 fps" {
            60
        } else {
            30
        };
        self.panel_state.capture = None;
        self.panel_state.browser.recording = Some(Session {
            id,
            mouse: self.pref_on("recording-mouse", false),
            keys: self.pref_on("recording-navigation", false),
            size,
            tx,
        });
        let task = tokio::spawn(encode(root, rx, size, fps));
        cx.spawn(async move |weak, cx| {
            let result = task
                .await
                .context("Recording was interrupted.")
                .and_then(|r| r);
            let _ = weak.update(cx, |this, cx| {
                let recording = &mut this.panel_state.browser.recording;
                if recording.as_ref().is_some_and(|s| s.id == id) {
                    *recording = None;
                }
                match result {
                    Ok(path) if this.selected == thread && this.panel == Some(Panel::Browser) => {
                        this.panel_state.capture = Some(frame::Capture::recording(path));
                    }
                    Ok(path) => this.toast = Some(format!("Recording saved to {}", path.display())),
                    Err(error) => this.toast = Some(format!("Recording failed. {error}")),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

fn badge(label: &str) -> Option<image::RgbaImage> {
    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="114" height="38">
        <rect x="1" y="1" width="112" height="36" rx="9" fill="#141414" fill-opacity=".90" stroke="#888888"/>
        <text x="57" y="25" font-size="16" fill="white" text-anchor="middle">{label}</text></svg>"##
    );
    let mut opts = usvg::Options::default();
    opts.fontdb_mut()
        .load_font_data(include_bytes!("../../../../assets/Inter-600.ttf").to_vec());
    opts.font_resolver.select_font = Box::new(|_, db| db.faces().next().map(|face| face.id));
    let tree = usvg::Tree::from_str(&svg, &opts).ok()?;
    let mut layer = tiny_skia::Pixmap::new(114, 38)?;
    resvg::render(&tree, tiny_skia::Transform::default(), &mut layer.as_mut());
    image::RgbaImage::from_raw(114, 38, layer.take_demultiplied())
}

fn highlight(pixels: &mut image::RgbaImage, x: f32, y: f32) {
    let x = (x * pixels.width() as f32) as i32;
    let y = (y * pixels.height() as f32) as i32;
    for j in -14..=14 {
        for i in -14..=14 {
            let d = i * i + j * j;
            let Some(p) = pixels.get_pixel_mut_checked((x + i) as u32, (y + j) as u32) else {
                continue;
            };
            if (121..=196).contains(&d) {
                *p = image::Rgba([255, 132, 35, 255]);
            } else if d < 121 {
                for (v, target) in p.0.iter_mut().zip([255u16, 132, 35]) {
                    *v = ((u16::from(*v) * 2 + target) / 3) as u8;
                }
            }
        }
    }
}

async fn encode(
    root: PathBuf,
    rx: watch::Receiver<Frame>,
    (w, h): (u32, u32),
    fps: u32,
) -> Result<PathBuf> {
    ensure!(!root.is_symlink(), "Choose a private recordings folder.");
    std::fs::DirBuilder::new()
        .mode(0o700)
        .recursive(true)
        .create(&root)?;
    let file = tempfile::Builder::new()
        .prefix("preview-")
        .suffix(".mp4")
        .tempfile_in(&root)?;
    let mut child = Command::new("ffmpeg")
        .env_remove("G3_TOKEN")
        .env_remove("G3_READ_TOKEN")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-nostdin",
            "-use_wallclock_as_timestamps",
            "1",
            "-f",
            "rawvideo",
            "-pixel_format",
            "bgra",
            "-video_size",
            &format!("{w}x{h}"),
            "-framerate",
            &fps.to_string(),
            "-i",
            "pipe:0",
            "-an",
            "-vf",
            "pad=ceil(iw/2)*2:ceil(ih/2)*2",
            "-fps_mode",
            "vfr",
            "-c:v",
            "libx264",
            "-threads",
            "2",
            "-preset",
            "veryfast",
            "-pix_fmt",
            "yuv420p",
            "-movflags",
            "frag_keyframe+empty_moov",
            "-f",
            "mp4",
            "pipe:1",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::from(file.as_file().try_clone()?))
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .context("Install ffmpeg with H.264 support to record browser tabs.")?;
    let mut pipe = child.stdin.take().context("Cannot start recording.")?;
    let mut timer = tokio::time::interval(Duration::from_secs_f64(1. / f64::from(fps)));
    timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut overlay = None;
    loop {
        timer.tick().await;
        let frame = rx.borrow().clone();
        let bytes = frame.pixels.as_bytes(0).context("No preview frame.")?;
        ensure!(
            bytes.len() == (w * h * 4) as usize,
            "The preview size changed."
        );
        let point = frame
            .point
            .filter(|(_, _, up)| up.is_none_or(|at| at.elapsed() < Duration::from_millis(320)));
        let key = frame
            .key
            .filter(|(_, at)| at.elapsed() < Duration::from_millis(900))
            .map(|(label, _)| label);
        let annotated;
        let bytes = if point.is_some() || key.is_some() {
            let mut pixels = image::RgbaImage::from_raw(w, h, bytes.to_vec())
                .context("Incorrect frame size.")?;
            if let Some((x, y, _)) = point {
                highlight(&mut pixels, x, y);
            }
            if let Some(label) = key {
                if overlay.as_ref().map(|(text, _)| *text) != Some(label) {
                    overlay = badge(label).map(|image| (label, image));
                }
                if let Some((_, image)) = &overlay {
                    image::imageops::overlay(
                        &mut pixels,
                        image,
                        (i64::from(w) - 114) / 2,
                        i64::from(h) - 60,
                    );
                }
            }
            annotated = pixels.into_raw();
            annotated.as_slice()
        } else {
            bytes
        };
        tokio::time::timeout(Duration::from_secs(10), pipe.write_all(bytes))
            .await
            .context("The encoder stopped responding.")??;
        if rx.has_changed().is_err() {
            break;
        }
    }
    drop(pipe);
    let status = tokio::time::timeout(Duration::from_secs(15), child.wait())
        .await
        .context("The encoder did not finish.")??;
    ensure!(
        status.success() && file.as_file().metadata()?.len() > 0,
        "The encoder could not save this recording."
    );
    Ok(file.keep()?.1)
}
