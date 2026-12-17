use super::*;
use crate::updater::{self, State};
use std::time::Duration;

pub(super) struct Updates {
    base: PathBuf,
    pub track: String,
    pub state: State,
    prepared: Option<updater::Prepared>,
    generation: u64,
    manual: bool,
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
            manual: false,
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
            return;
        }
        updates.track = value.into();
        updates.generation += 1;
        updates.state = State::Idle;
        updates.prepared = None;
        Self::check(false, cx);
    }

    fn show(state: State, toast: bool, cx: &mut App) {
        let updates = cx.global_mut::<Self>();
        updates.state = state;
        let notice = toast.then(|| match &updates.state {
            State::Available(m) => {
                format!("G3 Code {} is available. Open Settings → About.", m.version)
            }
            State::Error(_) => "Update failed. See Settings → About.".to_owned(),
            state => state.status(),
        });
        settings::Desktop::foreground(cx).update(cx, |view, cx| {
            if let Some(message) = notice {
                view.temporary_notice(message, cx);
            }
            cx.notify();
        });
    }

    pub fn check(manual: bool, cx: &mut App) {
        let updates = cx.global_mut::<Self>();
        if !manual && updates.track == "Manual" {
            return;
        }
        if matches!(
            updates.state,
            State::Checking | State::Downloading { .. } | State::Verifying(_) | State::Ready(_)
        ) {
            updates.manual |= manual;
            return;
        }
        updates.manual = manual;
        let nightly = updates.track == "Nightly";
        let generation = updates.generation;
        updates.state = State::Checking;
        let task = tokio::spawn(updater::check(nightly));
        cx.spawn(async move |cx| {
            let result = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            cx.update(|cx| {
                let updates = cx.global::<Self>();
                if generation != updates.generation {
                    return;
                }
                let state = result.unwrap_or_else(|e| State::Error(format!("{e:#}")));
                let toast = updates.manual || matches!(state, State::Available(_));
                Self::show(state, toast, cx);
            });
        })
        .detach();
    }

    fn download(manifest: updater::Manifest, cx: &mut App) {
        let updates = cx.global_mut::<Self>();
        let generation = updates.generation;
        let version = manifest.version.clone();
        updates.state = State::Downloading {
            version: version.clone(),
            downloaded: 0,
            total: None,
        };
        let (tx, rx) = async_channel::bounded(4);
        let task = tokio::spawn(updater::download(manifest, tx));
        cx.spawn(async move |cx| {
            while let Ok(state) = rx.recv().await {
                if cx.read_global::<Self, _>(|u, _| u.generation) != generation {
                    task.abort();
                    return;
                }
                cx.update(|cx| Self::show(state, false, cx));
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
                    Err(e) => State::Error(format!("{e:#}")),
                };
                Self::show(state, true, cx);
            });
        })
        .detach();
    }
}

impl Workspace {
    pub(super) fn check_updates(&mut self, cx: &mut Context<Self>) {
        Updates::check(true, cx);
        self.temporary_notice(cx.global::<Updates>().state.status(), cx);
        cx.notify();
    }

    pub(super) fn apply_app_update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match &cx.global::<Updates>().state {
            State::Available(m) if updater::install_path().is_none() => cx.open_url(&m.url),
            State::Available(m) => Updates::download(m.clone(), cx),
            State::Ready(_) => {
                if self.closing.is_none() {
                    let ready = self.prepare_quit(true, window, cx);
                    self.finish_quit(ready, true, window, cx);
                }
            }
            State::Downloading { .. } | State::Verifying(_) | State::Checking => {}
            _ => self.check_updates(cx),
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
            if let Some(staged) = updates.prepared.take() {
                match staged.install(&updates.base) {
                    Ok(()) => window.remove_window(),
                    Err(e) => {
                        updates.state = State::Error(e.to_string());
                        cx.notify();
                    }
                }
            }
        }
    }
}
