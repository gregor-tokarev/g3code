//! Output-only attachment playback. Opening a preview inspects the media
//! without opening an audio device. The worker owns the device only while
//! this preview owns its control channel.
use super::*;
use kit::component::slider::{Slider, SliderEvent, SliderState};
use rodio::{Decoder, Player, Source as _};
use std::{io::Cursor, sync::mpsc, time::Duration};

pub(super) fn supports(ext: &str) -> bool {
    matches!(
        ext,
        "wav" | "wave" | "mp3" | "m4a" | "aac" | "flac" | "ogg" | "oga"
    )
}

fn decoder(data: Bytes) -> anyhow::Result<Decoder<Cursor<Bytes>>> {
    let size = data.as_ref().len() as u64;
    Decoder::builder()
        .with_data(Cursor::new(data))
        .with_byte_len(size)
        .build()
        .context("Unable to decode this audio file.")
}

pub(super) fn duration(data: Bytes) -> anyhow::Result<Option<Duration>> {
    Ok(decoder(data)?.total_duration().filter(|d| !d.is_zero()))
}

pub(super) struct Playback {
    duration: Option<Duration>,
    position: Duration,
    playing: bool,
    muted: bool,
    gain: f32,
    time: Entity<SliderState>,
    volume: Entity<SliderState>,
    dragging: bool,
    commands: Option<mpsc::Sender<Command>>,
    stream: u64,
    generation: u64,
    error: Option<String>,
}
enum Control {
    Toggle,
    Mute,
    Seek(f32),
    Volume(f32),
}

struct Command {
    generation: u64,
    playing: bool,
    seek: Option<Duration>,
    volume: f32,
}

struct Tick {
    generation: u64,
    elapsed: Duration,
    ended: bool,
}

// CoreAudio can hang inside open_stream, before the first frame. Bound the
// wait and allow at most one blocked open. The device thread never holds
// attachment bytes and never sends audio to an alternate output device.
fn open_device() -> anyhow::Result<rodio::MixerDeviceSink> {
    static OPENING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let (send, recv) = mpsc::sync_channel(0);
    std::thread::Builder::new()
        .name("audio-output".into())
        .spawn(move || {
            let result = (|| {
                let _guard = OPENING.try_lock().map_err(|_| {
                    anyhow::anyhow!(
                        "Still waiting for the default audio output. Check the device and retry."
                    )
                })?;
                let mut sink = rodio::DeviceSinkBuilder::from_default_device()
                    .and_then(|d| d.open_stream())
                    .context("The default audio output is unavailable.")?;
                sink.log_on_drop(false);
                Ok(sink)
            })();
            let _ = send.send(result);
        })?;
    recv.recv_timeout(Duration::from_secs(4))
        .context("Audio output did not respond. Check the device and press Play to retry.")?
}

fn play(
    data: Bytes,
    commands: mpsc::Receiver<Command>,
    events: &async_channel::Sender<anyhow::Result<Tick>>,
) -> anyhow::Result<()> {
    let sink = open_device()?;
    let mut player = Player::connect_new(sink.mixer());
    let mut offset = Duration::ZERO;
    let mut generation = 0;
    let mut playing = false;
    let mut progress = (Duration::ZERO, std::time::Instant::now());
    loop {
        let next = if playing {
            commands.recv_timeout(Duration::from_millis(100))
        } else {
            commands
                .recv()
                .map_err(|_| mpsc::RecvTimeoutError::Disconnected)
        };
        match next {
            Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                let ended = player.empty();
                let elapsed = offset.saturating_add(player.get_pos());
                if progress.0 != elapsed {
                    progress = (elapsed, std::time::Instant::now());
                } else if !ended && progress.1.elapsed() >= Duration::from_secs(4) {
                    anyhow::bail!(
                        "Audio output stopped responding. Check the output device and press Play to retry."
                    );
                }
                let tick = Tick {
                    generation,
                    elapsed,
                    ended,
                };
                if events.try_send(Ok(tick)).is_err() {
                    return Ok(());
                }
                if ended {
                    playing = false;
                }
            }
            Ok(mut cmd) => {
                // A close, pause or new seek may have arrived while the
                // device was opening. Never start a discarded preview.
                loop {
                    match commands.try_recv() {
                        Ok(newer) => {
                            cmd = Command {
                                seek: newer.seek.or(cmd.seek),
                                ..newer
                            }
                        }
                        Err(mpsc::TryRecvError::Empty) => break,
                        Err(mpsc::TryRecvError::Disconnected) => return Ok(()),
                    }
                }
                generation = cmd.generation;
                if !playing || cmd.seek.is_some() {
                    progress.1 = std::time::Instant::now();
                }
                playing = cmd.playing;
                if let Some(pos) = cmd.seek {
                    // Seek the decoder directly. Waiting on Player::try_seek
                    // while the output device is paused can block indefinitely.
                    player.stop();
                    player = Player::connect_new(sink.mixer());
                    player.pause();
                    let mut source = decoder(data.clone())?;
                    if !pos.is_zero() {
                        source
                            .try_seek(pos)
                            .context("Unable to seek in this file.")?;
                    }
                    offset = pos;
                    player.append(source);
                }
                player.set_volume(cmd.volume);
                if playing {
                    player.play();
                } else {
                    player.pause();
                }
            }
        }
    }
}

impl Playback {
    pub(super) fn new(
        duration: Option<Duration>,
        w: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Self {
        let time = cx.new(|_| {
            SliderState::new()
                .min(0.)
                .max(1.)
                .step(0.01)
                .default_value(0.)
        });
        let volume = cx.new(|_| {
            SliderState::new()
                .min(0.)
                .max(1.)
                .step(0.01)
                .default_value(1.)
        });
        cx.subscribe_in(&time, w, |ws, field, event: &SliderEvent, w, cx| {
            let Some(p) = ws.attachment_audio().filter(|p| p.time == *field) else {
                return;
            };
            match event {
                SliderEvent::Change(_) => p.dragging = true,
                SliderEvent::Release(value) => {
                    p.dragging = false;
                    ws.audio_control(Control::Seek(value.start()), w, cx);
                }
            }
        })
        .detach();
        cx.subscribe_in(&volume, w, |ws, field, event: &SliderEvent, w, cx| {
            if ws.attachment_audio().is_some_and(|p| p.volume == *field)
                && let SliderEvent::Change(value) = event
            {
                ws.audio_control(Control::Volume(value.start()), w, cx);
            }
        })
        .detach();
        Self {
            duration,
            position: Duration::ZERO,
            playing: false,
            muted: false,
            gain: 1.,
            time,
            volume,
            dragging: false,
            commands: None,
            stream: 0,
            generation: 0,
            error: None,
        }
    }

    fn sync_time(&self, w: &mut Window, cx: &mut App) {
        if !self.dragging
            && let Some(total) = self.duration
        {
            let value = (self.position.as_secs_f32() / total.as_secs_f32()).clamp(0., 1.);
            self.time.update(cx, |s, cx| s.set_value(value, w, cx));
        }
    }

    fn start(
        &mut self,
        data: Bytes,
        w: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> anyhow::Result<()> {
        let (commands, rx) = mpsc::channel();
        let (tx, events) = async_channel::unbounded();
        std::thread::Builder::new()
            .name("attachment-audio".into())
            .spawn(move || {
                if let Err(e) = play(data, rx, &tx) {
                    let _ = tx.try_send(Err(e));
                }
            })?;
        self.commands = Some(commands);
        self.stream += 1;
        let stream = self.stream;
        let key = self.time.entity_id();
        cx.spawn_in(w, async move |ws, cx| {
            while let Ok(event) = events.recv().await {
                if !ws
                    .update_in(cx, |ws, w, cx| {
                        let Some(p) = ws.attachment_audio().filter(|p| {
                            p.time.entity_id() == key && p.stream == stream && p.commands.is_some()
                        }) else {
                            return false;
                        };
                        match event {
                            Ok(tick) if tick.generation != p.generation => return true,
                            Ok(tick) => {
                                p.position = if tick.ended {
                                    p.duration.unwrap_or(tick.elapsed)
                                } else {
                                    tick.elapsed
                                };
                                if tick.ended {
                                    p.playing = false;
                                    p.commands = None;
                                }
                                p.sync_time(w, cx);
                            }
                            Err(error) => {
                                p.error = Some(error.to_string());
                                p.commands = None;
                                p.playing = false;
                            }
                        }
                        cx.notify();
                        true
                    })
                    .unwrap_or(false)
                {
                    break;
                }
            }
        })
        .detach();
        Ok(())
    }
}

fn clock(d: Duration) -> String {
    let s = d.as_secs();
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s % 3600 / 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

impl Workspace {
    fn attachment_audio(&mut self) -> Option<&mut Playback> {
        match &mut self
            .attachment_transfers
            .preview
            .as_mut()?
            .content
            .as_mut()?
            .body
        {
            Body::Audio(p) => Some(p),
            _ => None,
        }
    }

    fn audio_control(&mut self, control: Control, w: &mut Window, cx: &mut Context<Self>) {
        let Some(Content {
            body: Body::Audio(p),
            bytes,
            ..
        }) = self
            .attachment_transfers
            .preview
            .as_mut()
            .and_then(|p| p.content.as_mut())
        else {
            return;
        };
        let mut seek = None;
        match control {
            Control::Toggle => {
                p.playing = !p.playing;
                if p.playing && p.duration.is_some_and(|d| p.position >= d) {
                    p.position = Duration::ZERO;
                    seek = Some(p.position);
                    p.sync_time(w, cx);
                }
            }
            Control::Mute => {
                if p.gain == 0. {
                    p.gain = 1.;
                    p.muted = false;
                } else {
                    p.muted = !p.muted;
                }
            }
            Control::Volume(level) => {
                p.gain = level.clamp(0., 1.);
                p.muted = false;
            }
            Control::Seek(ratio) => {
                let Some(total) = p.duration else {
                    return;
                };
                if ratio >= 1. {
                    p.commands = None;
                    p.playing = false;
                    p.generation += 1;
                    p.position = total;
                } else {
                    p.position = total.mul_f32(ratio.clamp(0., 1.));
                }
                p.sync_time(w, cx);
                seek = Some(p.position);
            }
        }
        if matches!(control, Control::Volume(_) | Control::Mute) {
            let level = if p.muted { 0. } else { p.gain };
            p.volume.update(cx, |s, cx| s.set_value(level, w, cx));
        }
        p.error = None;
        if p.commands.is_none() && p.playing {
            if let Err(e) = p.start(Bytes(bytes.clone()), w, cx) {
                p.error = Some(e.to_string());
                p.playing = false;
            }
            seek = Some(p.position);
        }
        if let Some(tx) = &p.commands {
            p.generation += 1;
            let cmd = Command {
                generation: p.generation,
                playing: p.playing,
                seek,
                volume: if p.muted { 0. } else { p.gain },
            };
            if tx.send(cmd).is_err() {
                p.commands = None;
                p.playing = false;
                p.error = Some("Audio output stopped.".into());
            }
        }
        cx.notify();
    }

    pub(super) fn audio_key(
        &mut self,
        key: &Keystroke,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.attachment_audio().is_none() || key.modifiers.platform || key.modifiers.control {
            return false;
        }
        let control = match key.key.as_str() {
            "space" if self.focus.is_focused(w) => Control::Toggle,
            "m" => Control::Mute,
            _ => return false,
        };
        self.audio_control(control, w, cx);
        true
    }

    pub(super) fn render_audio(
        &self,
        audio: &Playback,
        width: Pixels,
        cx: &Context<Self>,
    ) -> AnyElement {
        let button = |name: &'static str, label: &'static str, mute: bool| {
            row()
                .id(label)
                .aria_label(label)
                .cursor_pointer()
                .size(px(30.))
                .rounded_full()
                .focusable()
                .tab_stop(true)
                .focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
                .justify_center()
                .hover(|s| s.bg(self.fg().opacity(0.1)))
                .tooltip(move |w, cx| Tooltip::new(label).build(w, cx))
                .child(icon(name).size(px(16.)).text_color(self.fg()))
                .on_click(cx.listener(move |ws, _, w, cx| {
                    ws.audio_control(if mute { Control::Mute } else { Control::Toggle }, w, cx)
                }))
        };
        let total = audio.duration.map(clock).unwrap_or_else(|| "--:--".into());
        let muted = audio.muted || audio.gain == 0.;
        let bar = row()
            .w((width - px(24.)).min(px(580.)))
            .h(px(52.))
            .bg(self.fg().opacity(0.13))
            .rounded_full()
            .px(px(11.))
            .gap(px(10.))
            .child(if audio.playing {
                button("pause", "Pause", false)
            } else {
                button("play", "Play", false)
            })
            .child(
                div()
                    .text_size(px(12.))
                    .child(format!("{} / {total}", clock(audio.position))),
            )
            .child(
                div().flex_1().min_w_0().child(
                    Slider::new(&audio.time)
                        .disabled(audio.duration.is_none())
                        .accessibility_label("Audio time scrubber")
                        .tab_stop(true),
                ),
            )
            .child(if muted {
                button("volume-x", "Unmute", true)
            } else {
                button("volume-2", "Mute", true)
            })
            .when(width > px(410.), |s| {
                s.child(
                    div().w(px(78.)).child(
                        Slider::new(&audio.volume)
                            .accessibility_label("Volume")
                            .tab_stop(true),
                    ),
                )
            });
        col()
            .size_full()
            .items_center()
            .justify_center()
            .gap(px(16.))
            .child(bar)
            .when_some(audio.error.clone(), |s, e| {
                s.child(div().text_color(self.dim()).child(e))
            })
            .into_any_element()
    }
}
