use super::*;
use crate::updater::{self, State};
use std::f32::consts::{FRAC_PI_2, TAU};
use std::time::{Duration, Instant};

const CHECK_BADGE_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="3" stroke-linecap="round" stroke-linejoin="round"><path d="M20 6 9 17l-5-5"/></svg>"#;

#[derive(Clone, Copy, PartialEq, Eq)]
enum PillAction {
    None,
    Download,
    Install,
}

#[derive(Clone, Copy)]
enum PillIcon {
    Idle,
    Checking,
    Available,
    Downloading(f32),
    Downloaded,
}

pub(super) struct Updates {
    base: PathBuf,
    pub track: String,
    pub state: State,
    prepared: Option<updater::Prepared>,
    generation: u64,
    pub revision: u64,
    spin_key: u64,
    spin_started: Option<Instant>,
    spin_latched: bool,
}

impl Global for Updates {}

impl Updates {
    pub fn start(base: PathBuf, cx: &mut App) {
        let track = std::fs::read_to_string(base.join("update-track"))
            .ok()
            .filter(|s| matches!(s.as_str(), "Stable" | "Nightly" | "Manual"))
            .unwrap_or_else(|| "Stable".into());
        cx.set_global(Self {
            base,
            track,
            state: State::Idle,
            prepared: None,
            generation: 0,
            revision: 0,
            spin_key: 0,
            spin_started: None,
            spin_latched: false,
        });
        cx.spawn(async move |cx| {
            loop {
                cx.update(|cx| Self::check(false, cx));
                cx.background_executor()
                    .timer(Duration::from_secs(6 * 3600))
                    .await;
            }
        })
        .detach();
    }

    pub fn set_track(value: &str, cx: &mut App) {
        let updates = cx.global_mut::<Self>();
        if updates.track == value {
            return;
        }
        let save = || -> anyhow::Result<()> {
            use std::io::Write;
            let mut file = tempfile::NamedTempFile::new_in(&updates.base)?;
            file.write_all(value.as_bytes())?;
            file.persist(updates.base.join("update-track"))?;
            Ok(())
        };
        if let Err(e) = save() {
            updates.state = State::Error(format!("Cannot save update track. {e}"));
            updates.bump();
            Self::notify(cx);
            return;
        }
        updates.track = value.into();
        updates.generation += 1;
        updates.state = State::Idle;
        updates.prepared = None;
        updates.spin_latched = false;
        updates.spin_started = None;
        updates.bump();
        Self::notify(cx);
        Self::check(false, cx);
    }

    fn bump(&mut self) {
        self.revision = self.revision.wrapping_add(1);
    }

    fn notify(cx: &mut App) {
        cx.defer(|cx| settings::Desktop::notify_foreground(cx));
    }

    pub fn show_check_icon(&self, reduce_motion: bool) -> bool {
        matches!(self.state, State::Checking) || (self.spin_latched && !reduce_motion)
    }

    fn pill_action(&self) -> PillAction {
        match &self.state {
            State::Ready(_) | State::InstallFailed { .. } => PillAction::Install,
            State::Available(_) | State::DownloadFailed { .. } => PillAction::Download,
            _ => PillAction::None,
        }
    }

    pub fn settings_tooltip(&self) -> String {
        match &self.state {
            State::Available(m) => format!("Update {} ready to download", m.version),
            State::DownloadFailed { manifest, .. } => {
                format!("Download failed for {}. Click to retry.", manifest.version)
            }
            State::Downloading {
                downloaded, total, ..
            } => match total.filter(|n| *n > 0) {
                Some(n) => format!("Downloading update ({}%)", downloaded * 100 / n),
                None => "Downloading update".into(),
            },
            State::Verifying(_) => "Verifying update…".into(),
            State::Ready(v) => format!("Update {v} downloaded. Click to restart and install."),
            State::InstallFailed { version, .. } => {
                format!("Install failed for {version}. Click to retry.")
            }
            State::Checking => "Checking for updates…".into(),
            State::Error(message) => message.clone(),
            State::UpToDate => "Up to date".into(),
            State::Idle => "Check for updates".into(),
        }
    }

    fn show(state: State, cx: &mut App) {
        let updates = cx.global_mut::<Self>();
        updates.state = state;
        updates.bump();
        Self::notify(cx);
    }

    pub fn check(manual: bool, cx: &mut App) {
        let reduce_motion = cx.reduce_motion();
        let updates = cx.global_mut::<Self>();
        if !manual && updates.track == "Manual" {
            return;
        }
        if matches!(
            updates.state,
            State::Checking
                | State::Downloading { .. }
                | State::Verifying(_)
                | State::Ready(_)
                | State::InstallFailed { .. }
        ) {
            return;
        }
        let nightly = updates.track == "Nightly";
        let generation = updates.generation;
        updates.state = State::Checking;
        if reduce_motion {
            updates.spin_latched = false;
            updates.spin_started = None;
        } else {
            updates.spin_latched = true;
            updates.spin_started = Some(Instant::now());
            updates.spin_key = updates.spin_key.wrapping_add(1);
        }
        updates.bump();
        Self::notify(cx);
        let task = tokio::spawn(updater::check(nightly));
        cx.spawn(async move |cx| {
            let result = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            cx.update(|cx| {
                let reduce_motion = cx.reduce_motion();
                let updates = cx.global_mut::<Self>();
                if generation != updates.generation {
                    return;
                }
                updates.state = result.unwrap_or_else(|e| State::Error(format!("{e:#}")));
                let unlatch = if updates.spin_latched && !reduce_motion {
                    let elapsed = updates
                        .spin_started
                        .map_or(0, |t| t.elapsed().as_millis() as u64);
                    let remaining = 1000 - (elapsed % 1000);
                    Some((updates.spin_key, Duration::from_millis(remaining)))
                } else {
                    updates.spin_latched = false;
                    updates.spin_started = None;
                    None
                };
                updates.bump();
                Self::notify(cx);
                if let Some((key, delay)) = unlatch {
                    cx.spawn(async move |cx| {
                        cx.background_executor().timer(delay).await;
                        cx.update(|cx| {
                            let updates = cx.global_mut::<Self>();
                            if updates.spin_key == key && !matches!(updates.state, State::Checking)
                            {
                                updates.spin_latched = false;
                                updates.spin_started = None;
                                updates.bump();
                                Self::notify(cx);
                            }
                        });
                    })
                    .detach();
                }
            });
        })
        .detach();
    }

    fn download(manifest: updater::Manifest, cx: &mut App) {
        let updates = cx.global_mut::<Self>();
        let generation = updates.generation;
        let version = manifest.version.clone();
        updates.spin_latched = false;
        updates.spin_started = None;
        updates.state = State::Downloading {
            version: version.clone(),
            downloaded: 0,
            total: None,
        };
        updates.bump();
        Self::notify(cx);
        let (tx, rx) = async_channel::bounded(4);
        let retry_manifest = manifest.clone();
        let task = tokio::spawn(updater::download(manifest, tx));
        cx.spawn(async move |cx| {
            while let Ok(state) = rx.recv().await {
                if cx.read_global::<Self, _>(|u, _| u.generation) != generation {
                    task.abort();
                    return;
                }
                cx.update(|cx| Self::show(state, cx));
            }
            let result = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            cx.update(|cx| {
                let updates = cx.global_mut::<Self>();
                if generation != updates.generation {
                    return;
                }
                let state = match result {
                    Ok(staged) => {
                        updates.prepared = Some(staged);
                        State::Ready(version)
                    }
                    Err(e) => State::DownloadFailed {
                        manifest: retry_manifest,
                        message: format!("{e:#}"),
                    },
                };
                Self::show(state, cx);
            });
        })
        .detach();
    }
}

fn download_progress_ring(percent: f32, color: Rgba) -> impl IntoElement {
    let clamped = percent.clamp(0.0, 100.0);
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let side = f32::from(bounds.size.width).min(f32::from(bounds.size.height));
            let scale = side / 32.0;
            let radius = 14.0 * scale;
            let stroke_width = 1.5 * scale;
            let center = bounds.center();
            let ring_point = |angle: f32| {
                point(
                    center.x + raw_px(radius * angle.cos()),
                    center.y + raw_px(radius * angle.sin()),
                )
            };
            let style = || {
                PathStyle::Stroke(StrokeOptions {
                    line_width: stroke_width,
                    line_cap: LineCap::Round,
                    line_join: LineJoin::Round,
                    ..Default::default()
                })
            };

            let mut track = PathBuilder::stroke(raw_px(stroke_width)).with_style(style());
            let segments = 64usize;
            for i in 0..=segments {
                let angle = -FRAC_PI_2 + (i as f32 / segments as f32) * TAU;
                let p = ring_point(angle);
                if i == 0 {
                    track.move_to(p);
                } else {
                    track.line_to(p);
                }
            }
            if let Ok(path) = track.build() {
                window.paint_path(path, color.opacity(0.22));
            }

            if clamped > 0.0 {
                let sweep = (clamped / 100.0) * TAU;
                let arc_segments = ((sweep / TAU) * 64.0).ceil().max(2.0) as usize;
                let mut arc = PathBuilder::stroke(raw_px(stroke_width)).with_style(style());
                for i in 0..=arc_segments {
                    let angle = -FRAC_PI_2 + (i as f32 / arc_segments as f32) * sweep;
                    let p = ring_point(angle);
                    if i == 0 {
                        arc.move_to(p);
                    } else {
                        arc.line_to(p);
                    }
                }
                if let Ok(path) = arc.build() {
                    window.paint_path(path, color);
                }
            }
        },
    )
    .absolute()
    .inset_0()
}

impl Workspace {
    pub(super) fn sidebar_control_surface(&self) -> Rgba {
        self.scheme_color(
            "outline-fill",
            rgb(if self.state.options.light {
                0xf4f4f5
            } else {
                0x0a0a0a
            }),
        )
    }

    pub(super) fn sidebar_update_pill(&self, cx: &Context<Self>) -> Stateful<Div> {
        let updates = cx.global::<Updates>();
        let reduce_motion = cx.reduce_motion();
        let action = updates.pill_action();
        let is_downloading = updates.state.is_downloading();
        let show_check_icon = updates.show_check_icon(reduce_motion);
        let show_update_details = action != PillAction::None || is_downloading;
        let show_update_icon_state = show_update_details && !show_check_icon;
        let disabled = show_check_icon || is_downloading;
        let icon_status = if show_check_icon {
            PillIcon::Checking
        } else if action == PillAction::Install {
            PillIcon::Downloaded
        } else if is_downloading {
            PillIcon::Downloading(updates.state.download_percent().unwrap_or(0.0))
        } else if action == PillAction::Download {
            PillIcon::Available
        } else {
            PillIcon::Idle
        };

        let tooltip = if show_check_icon {
            "Checking for updates…".to_owned()
        } else if show_update_details {
            updates.settings_tooltip()
        } else {
            "Check for updates".to_owned()
        };

        let surface = self.sidebar_control_surface();
        let hover = self.sidebar_hover();
        let fg = self.fg();
        let bg = self.bg();
        let spin_key = updates.spin_key;

        let glyph = match icon_status {
            PillIcon::Available => div()
                .relative()
                .flex()
                .items_center()
                .justify_center()
                .size(px(16.))
                .child(icon("download").size(px(16.)).text_color(fg))
                .child(
                    div()
                        .absolute()
                        .top(px(-4.))
                        .right(px(-4.))
                        .size(px(10.))
                        .rounded_full()
                        .bg(surface)
                        .group_hover("refresh-cw", move |s| s.bg(hover))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(div().size(px(6.)).rounded_full().bg(fg)),
                )
                .into_any_element(),
            PillIcon::Downloading(percent) => div()
                .relative()
                .flex()
                .items_center()
                .justify_center()
                .size(px(32.))
                .child(download_progress_ring(percent, fg))
                .child(icon("download").size(px(16.)).text_color(fg))
                .into_any_element(),
            PillIcon::Downloaded => div()
                .relative()
                .flex()
                .items_center()
                .justify_center()
                .size(px(16.))
                .child(icon("rotate-cw").size(px(16.)).text_color(fg))
                .child(
                    div()
                        .absolute()
                        .right(px(-6.))
                        .bottom(px(-6.))
                        .size(px(14.))
                        .rounded_full()
                        .bg(bg)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .size(px(10.))
                                .rounded_full()
                                .bg(fg)
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(svg().data(CHECK_BADGE_SVG).size(px(8.)).text_color(bg)),
                        ),
                )
                .into_any_element(),
            PillIcon::Checking if !reduce_motion => icon("refresh-cw")
                .size(px(16.))
                .with_animation(
                    ("update-check-spin", spin_key),
                    Animation::new(Duration::from_secs(1)).repeat(),
                    |glyph, phase| {
                        glyph.with_transformation(Transformation::rotate(radians(phase * TAU)))
                    },
                )
                .into_any_element(),
            PillIcon::Checking | PillIcon::Idle => icon("refresh-cw")
                .size(px(16.))
                .when(!disabled, |s| {
                    s.group_hover("refresh-cw", move |s| s.text_color(fg))
                })
                .into_any_element(),
        };

        let mut button = row()
            .id("refresh-cw")
            .flex_none()
            .size(px(32.))
            .rounded_full()
            .justify_center()
            .items_center()
            .p_0()
            .group("refresh-cw")
            .when_some(self.area_focus.navigation.get("refresh-cw"), |s, focus| {
                s.track_focus(focus)
                    .tab_index(0)
                    .focus_visible(|s| s.shadow(self.inset_focus_ring(1.)))
            })
            .when(!disabled, |s| {
                s.cursor_pointer().on_click(cx.listener(|this, _, window, cx| {
                    cx.stop_propagation();
                    this.activate(Act::UpdateAction, window, cx);
                }))
            })
            .when(disabled, |s| s.cursor_default())
            .when(show_update_icon_state, |s| {
                s.bg(surface)
                    .text_color(fg)
                    .when(!disabled, |s| s.hover(move |s| s.bg(hover)))
            })
            .when(!show_update_icon_state, |s| {
                s.text_color(self.dim())
                    .when(!disabled, |s| {
                        s.hover(move |s| s.bg(hover).text_color(fg))
                    })
                    .when(disabled, |s| s.opacity(0.60))
            })
            .child(glyph);

        button = button.aria_label(tooltip.clone());
        self.with_hint(button, "refresh-cw", tooltip, true, cx)
    }

    pub(super) fn check_updates(&mut self, cx: &mut Context<Self>) {
        Updates::check(true, cx);
        cx.notify();
    }

    pub(super) fn apply_app_update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let updates = cx.global::<Updates>();
        if updates.show_check_icon(cx.reduce_motion()) {
            return;
        }
        match &updates.state {
            State::Available(m) | State::DownloadFailed { manifest: m, .. }
                if updater::install_path().is_none() =>
            {
                cx.open_url(&m.url)
            }
            State::Available(m) | State::DownloadFailed { manifest: m, .. } => {
                Updates::download(m.clone(), cx)
            }
            State::Ready(_) | State::InstallFailed { .. } => {
                if self.closing.is_none() {
                    self.show_menu(Menu::ConfirmInstallUpdate, window, cx);
                }
            }
            State::Downloading { .. } | State::Verifying(_) | State::Checking => {}
            State::Idle | State::UpToDate | State::Error(_) => self.check_updates(cx),
        }
        cx.notify();
    }

    pub(super) fn install_app_update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(
            cx.global::<Updates>().state,
            State::Ready(_) | State::InstallFailed { .. }
        ) && self.closing.is_none()
        {
            let ready = self.prepare_quit(true, window, cx);
            self.finish_quit(ready, true, window, cx);
        }
        cx.notify();
    }

    // A draft save can complete asynchronously, or a user can cancel the
    // quit prompt. Launch the installer only once closing is committed.
    pub(super) fn finish_quit(
        &mut self,
        ready: bool,
        restart: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !ready {
            if let Some(pending) = &mut self.closing {
                pending.restart = restart;
            }
        } else if !restart {
            window.remove_window();
        } else {
            let updates = cx.global_mut::<Updates>();
            if let Some(mut staged) = updates.prepared.take() {
                let version = updates.state.version().unwrap_or_default().to_owned();
                match staged.install(&updates.base) {
                    Ok(()) => window.remove_window(),
                    Err(e) => {
                        updates.prepared = Some(staged);
                        updates.state = State::InstallFailed {
                            version,
                            message: e.to_string(),
                        };
                        updates.bump();
                        cx.notify();
                    }
                }
            }
        }
    }
}
