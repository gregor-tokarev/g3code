//! The main window owns alerts across all connected hosts. Pop-outs see
//! the same server events but never issue a second notification.
use super::*;
use std::time::Duration;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Completed,
    Approval,
    Input,
    Limit,
    Failed,
}

impl Kind {
    fn for_event(thread: &Thread, question: Option<&Question>) -> Option<Self> {
        if let Some(q) = question {
            return Some(if q.is_approval() {
                Self::Approval
            } else {
                Self::Input
            });
        }
        if thread.has_completed_run == Some(false) {
            // Stopped, interrupted, or rewound.
            return None;
        }
        if thread.limit_resume.is_some() {
            return Some(Self::Limit);
        }
        if thread.last_error == Some(true) {
            return Some(Self::Failed);
        }
        // Don't announce an intermediate queued turn or a subagent whose
        // result will be delivered to the parent conversation.
        (thread.queue.is_empty() && thread.delegation.is_none()).then_some(Self::Completed)
    }

    fn title(self) -> &'static str {
        match self {
            Self::Completed => "Thread completed",
            Self::Approval => "Approval needed",
            Self::Input => "Input needed",
            Self::Limit => "Usage limit reached",
            Self::Failed => "Thread failed",
        }
    }

    fn glyph(self) -> Svg {
        let (name, color) = match self {
            Self::Completed => ("circle-check", 0x00b981),
            Self::Approval => ("shield-question-mark", 0xd08700),
            Self::Limit => ("circle-alert", 0xd08700),
            Self::Failed => ("circle-alert", 0xef4444),
            Self::Input => ("message-circle-question-mark", 0x2687fe),
        };
        icon(name).text_color(rgb(color))
    }
}

#[derive(Default)]
struct Alerts(Vec<Alert>);
impl Global for Alerts {}

struct Alert {
    token: Id,
    host: EntityId,
    thread: Id,
    kind: Kind,
    _timer: Task<()>,
}

fn dismiss(token: Id, cx: &mut App) {
    cx.default_global::<Alerts>().0.retain(|a| a.token != token);
    settings::Desktop::notify_foreground(cx);
}

impl Workspace {
    pub(super) fn notification_mode(&self) -> &str {
        self.preference(
            "notifications",
            if self.state.options.system_notifications {
                "Notifications only"
            } else {
                "Off"
            },
        )
    }

    fn watching(&self, owner: &Self, id: Id) -> bool {
        self.host_id == owner.host_id
            && (self.selected == Some(id) || self.panel == Some(Panel::Side(id)))
            && !owner.popouts.contains(id)
    }

    pub(super) fn notification(
        &self,
        id: Id,
        question: Option<&Question>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.popout.is_some() {
            return;
        }
        let Some(thread) = self.state.threads.iter().find(|t| t.id == id) else {
            return;
        };
        if matches!(thread.section, Section::Archived | Section::Snoozed) {
            return;
        }
        let Some(kind) = Kind::for_event(thread, question) else {
            return;
        };
        let view = settings::Desktop::foreground(cx);
        let active = if self.is_foreground(cx) {
            self
        } else {
            view.read(cx)
        };
        if !active.in_owner_scope(self, thread.project) {
            return;
        }
        let quiet =
            kind == Kind::Completed && active.pref_on("notifications-only-when-needed", false);
        let mode = if quiet {
            "Off"
        } else {
            active.notification_mode()
        };
        let sound = matches!(
            mode,
            "Sound only" | "Notifications with sound" | "Notifications and sound"
        );
        let focused = window.is_window_active();
        let watching_popout = self.popouts.focused(id, cx);
        let notify = !focused && !watching_popout && !matches!(mode, "Off" | "Sound only");
        let toast = focused
            && !watching_popout
            && active.state.options.in_app_notifications
            && !active.watching(self, id);
        if toast {
            let token = Id::new_v4();
            let timer = cx.spawn(async move |_, cx| {
                cx.background_executor().timer(Duration::from_secs(8)).await;
                cx.update(|cx| dismiss(token, cx));
            });
            let items = &mut cx.default_global::<Alerts>().0;
            items.retain(|a| (a.host, a.thread) != (self.host_id, id));
            if items.len() == 3 {
                items.remove(0);
            }
            items.push(Alert {
                token,
                host: self.host_id,
                thread: id,
                kind,
                _timer: timer,
            });
            self.refresh_foreground(cx);
        }
        if sound || notify {
            system_alert(sound, notify, self.tr(kind.title()).to_string());
        }
    }

    pub(super) fn thread_alerts(&self, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        if self.popout.is_some() {
            return None;
        }
        let entries = &cx.try_global::<Alerts>()?.0;
        if entries.is_empty() {
            return None;
        }
        let mut stale = Vec::new();
        let mut stack = col()
            .absolute()
            .top(px(84.))
            .right(px(32.))
            .gap(px(8.))
            .w(px(
                (unscale_px(window.viewport_size().width) - 48.).clamp(160., 360.)
            ));
        for entry in entries {
            let Alert {
                token,
                host,
                thread,
                kind,
                ..
            } = *entry;
            let owner = if host == self.host_id {
                Some(self)
            } else {
                self.other_host(host, cx).map(|view| view.read(cx))
            };
            let Some(item) = owner.and_then(|owner| {
                owner.state.threads.iter().find(|t| {
                    t.id == thread
                        && !matches!(t.section, Section::Archived | Section::Snoozed)
                        && self.state.options.in_app_notifications
                        && self.in_owner_scope(owner, t.project)
                        && !self.watching(owner, thread)
                        && !owner.popouts.focused(thread, cx)
                })
            }) else {
                stale.push(token);
                continue;
            };
            stack = stack.child(
                row()
                    .relative()
                    .occlude()
                    .w_full()
                    .p(px(14.))
                    .gap(px(10.))
                    .rounded(px(10.))
                    .bg(self.surface())
                    .border_1()
                    .border_color(self.edge())
                    .shadow_lg()
                    .child(
                        col()
                            .min_w_0()
                            .flex_1()
                            .gap(px(3.))
                            .child(
                                row().gap(px(7.)).child(kind.glyph()).child(
                                    div()
                                        .font_weight(weight())
                                        .truncate()
                                        .child(self.tr(kind.title())),
                                ),
                            )
                            .child(
                                small()
                                    .text_color(self.dim())
                                    .truncate()
                                    .child(broadcast::label(item.title.clone(), cx)),
                            ),
                    )
                    .child(
                        row()
                            .id(format!("open-alert-{token}"))
                            .flex_none()
                            .cursor_pointer()
                            .px(px(8.))
                            .h(px(24.))
                            .text_size(px(12.))
                            .font_weight(weight())
                            .rounded(px(8.))
                            .bg(self.scheme_color("accent", rgb(0x3265f5)))
                            .text_color(rgb(0xffffff))
                            .hover(|s| s.bg(rgb(0x4779ff)))
                            .child(self.tr("Open thread"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                dismiss(token, cx);
                                if this.host_id == host {
                                    this.act(Act::Open(thread), window, cx);
                                } else if let Some(view) = this.other_host(host, cx)
                                    && view.read(cx).popouts.contains(thread)
                                {
                                    view.update(cx, |other, cx| other.popouts.reveal(thread, cx));
                                } else {
                                    this.act(Act::HostThread(host, thread), window, cx);
                                }
                            })),
                    )
                    .child(
                        row()
                            .id(format!("dismiss-alert-{token}"))
                            .aria_label(self.tr("Dismiss"))
                            .cursor_pointer()
                            .absolute()
                            .top(px(-6.))
                            .right(px(-6.))
                            .size(px(22.))
                            .justify_center()
                            .bg(self.over())
                            .rounded_full()
                            .child(icon("x").size(px(13.)))
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.stop_propagation();
                                dismiss(token, cx);
                            })),
                    ),
            );
        }
        let any = stale.len() != entries.len();
        if !stale.is_empty() {
            cx.global_mut::<Alerts>()
                .0
                .retain(|a| !stale.contains(&a.token));
        }
        any.then_some(stack)
    }
}

// Use the event label alone on the lock screen. A thread name can include
// project paths, prompt text or other private details.
fn system_alert(sound: bool, notify: bool, body: String) {
    std::thread::spawn(move || {
        if sound {
            #[cfg(target_os = "linux")]
            let _ = std::process::Command::new("canberra-gtk-play")
                .args(["-i", "message-new-instant"])
                .status()
                .or_else(|_| {
                    std::process::Command::new("paplay")
                        .arg("/usr/share/sounds/freedesktop/stereo/message-new-instant.oga")
                        .status()
                });
            #[cfg(target_os = "macos")]
            let _ = std::process::Command::new("afplay")
                .arg("/System/Library/Sounds/Glass.aiff")
                .status();
        }
        if !notify {
            return;
        }
        #[cfg(target_os = "linux")]
        let mut cmd = {
            let mut c = std::process::Command::new("notify-send");
            c.args(["--app-name=G3 Code", "G3 Code", &body]);
            c
        };
        #[cfg(target_os = "macos")]
        let mut cmd = {
            let mut c = std::process::Command::new("osascript");
            c.args([
                "-e",
                "on run argv",
                "-e",
                r#"display notification (item 1 of argv) with title "G3 Code""#,
                "-e",
                "end run",
                &body,
            ]);
            c
        };
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        let _ = cmd
            .env_remove("G3_TOKEN")
            .env_remove("G3_READ_TOKEN")
            .status();
    });
}
