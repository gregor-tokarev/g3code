use super::*;
use std::{
    cell::Cell,
    fs,
    io::{self, Write},
    rc::Rc,
    time::{Duration, Instant},
};

const REPOSITORY: &str = "https://github.com/gregor-tokarev/g3code";
const THRESHOLD: u8 = 6;
const IDLE: Duration = Duration::from_secs(30);

enum Phase {
    Counting,
    Waiting(Rc<Cell<Instant>>),
    Showing,
    Dismissed,
}

pub(super) struct Prompt {
    directory: PathBuf,
    phase: Phase,
    drag: Option<Point<Pixels>>,
}

impl Prompt {
    pub(super) fn new(client: &Client) -> Self {
        let directory = client.recovery_dir.parent().unwrap_or(&client.recovery_dir);
        Self {
            directory: directory.to_owned(),
            phase: Phase::Counting,
            drag: None,
        }
    }

    fn dismissal(&self) -> PathBuf {
        self.directory.join("github-star-prompt-dismissed")
    }

    // Keep counts local to the desktop profile. A separate dismissal marker
    // means a late count from another window can never undo a dismissal.
    fn count_send(&self) -> io::Result<u8> {
        let path = self.directory.join("github-star-prompt-count");
        let count = match fs::read_to_string(&path) {
            Ok(s) => s.trim().parse::<u8>().map_err(io::Error::other)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => 0,
            Err(e) => return Err(e),
        };
        if count < THRESHOLD {
            let mut file = tempfile::NamedTempFile::new_in(&self.directory)?;
            writeln!(file, "{}", count + 1)?;
            file.persist(&path)?;
        }
        Ok(count.saturating_add(1))
    }

    pub(super) fn sent(&mut self) {
        if !matches!(self.phase, Phase::Counting) {
            return;
        }
        if self.dismissal().try_exists().unwrap_or(true) {
            self.phase = Phase::Dismissed;
        } else if self.count_send().is_ok_and(|n| n >= THRESHOLD) {
            self.phase = Phase::Waiting(Rc::new(Cell::new(Instant::now())));
        }
    }

    pub(super) fn activity(&self) {
        if let Phase::Waiting(last) = &self.phase {
            last.set(Instant::now());
        }
    }

    pub(super) fn visible(&self) -> bool {
        matches!(self.phase, Phase::Showing)
    }

    pub(super) fn dismiss(&mut self) {
        self.phase = Phase::Dismissed;
        self.drag = None;
        if let Err(e) = fs::File::create_new(self.dismissal())
            && e.kind() != io::ErrorKind::AlreadyExists
        {
            eprintln!("Could not remember dismissal of the GitHub prompt: {e}");
        }
    }
}

impl Workspace {
    pub(super) fn check_github_prompt(&mut self, window: &Window, cx: &mut Context<Self>) {
        match &self.github_prompt.phase {
            Phase::Counting | Phase::Dismissed => return,
            Phase::Waiting(last) => {
                if !window.is_window_active() || !window.is_visible() {
                    self.github_prompt.activity();
                    return;
                }
                if self.disconnected || !self.loaded || last.get().elapsed() < IDLE {
                    return;
                }
            }
            Phase::Showing => {}
        }
        if self.github_prompt.dismissal().try_exists().unwrap_or(true) {
            self.github_prompt.phase = Phase::Dismissed;
            cx.notify();
        } else if !self.github_prompt.visible() {
            self.github_prompt.phase = Phase::Showing;
            cx.notify();
        }
    }

    pub(super) fn github_prompt_layer(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        match &self.github_prompt.phase {
            Phase::Counting | Phase::Dismissed => return None,
            Phase::Waiting(last) => {
                // Observe wheel and pointer activity in capture, including
                // controls that consume these events before they bubble.
                let down = last.clone();
                let scroll = last.clone();
                return Some(
                    canvas(
                        |_, _, _| (),
                        move |_, _, window, _| {
                            window.on_mouse_event(move |_: &MouseDownEvent, phase, _, _| {
                                if phase == DispatchPhase::Capture {
                                    down.set(Instant::now());
                                }
                            });
                            window.on_mouse_event(move |_: &ScrollEvent, phase, _, _| {
                                if phase == DispatchPhase::Capture {
                                    scroll.set(Instant::now());
                                }
                            });
                        },
                    )
                    .absolute()
                    .inset_0()
                    .into_any_element(),
                );
            }
            Phase::Showing => {}
        }

        let width = window.viewport_size().width;
        let inset = px(if width < px(640.) { 16. } else { 32. });
        let button = |id: &'static str, label: &'static str, open: bool| {
            row()
                .id(id)
                .focusable()
                .tab_stop(true)
                .aria_label(label)
                .cursor_pointer()
                .rounded(px(8.))
                .justify_center()
                .focus_visible(|s| s.shadow(self.inset_focus_ring(1.)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    if this.github_prompt.visible() {
                        this.github_prompt.dismiss();
                        if open {
                            // The user decides whether to star in the browser.
                            cx.open_url(REPOSITORY);
                        }
                        cx.notify();
                    }
                }))
        };
        let action = |id, label: &'static str, open| {
            button(id, label, open)
                .h(px(28.))
                .px(px(8.))
                .font_weight(weight())
                .when(open, |s| {
                    s.bg(self.scheme_color("accent", rgb(0x346bf1)))
                        .text_color(rgb(0xffffff))
                        .hover(|s| s.bg(self.scheme_color("accent", rgb(0x346bf1)).opacity(0.9)))
                })
                .when(!open, |s| s.hover(|s| s.bg(self.over().opacity(0.75))))
                .child(label)
        };
        Some(
            col()
                .id("github-star-prompt")
                .absolute()
                .top(px(52.) + inset)
                .right(inset)
                .w((width - inset * 2.).min(px(360.)).max(px(0.)))
                .rounded(px(8.))
                .bg(self.surface())
                .border_1()
                .border_color(self.fg().opacity(0.1))
                .shadow_xl()
                .occlude()
                .text_color(self.fg())
                .text_size(px(14.))
                .line_height(px(20.))
                .px(px(14.))
                .py(px(10.))
                .gap(px(2.))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, e: &MouseDownEvent, _, _| {
                        this.github_prompt.drag = Some(e.position);
                    }),
                )
                .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| {
                    if e.pressed_button != Some(MouseButton::Left) {
                        this.github_prompt.drag = None;
                    } else if let Some(from) = this.github_prompt.drag
                        && (e.position.x - from.x > px(48.) || from.y - e.position.y > px(48.))
                    {
                        this.github_prompt.dismiss();
                        cx.notify();
                    }
                }))
                .child(
                    row()
                        .font_weight(weight())
                        .gap(px(8.))
                        .child(icon("star").text_color(rgb(if self.state.options.light {
                            0x994d00
                        } else {
                            0xffbf00
                        })))
                        .child("Enjoying G3 Code?"),
                )
                .child(
                    div()
                        .text_color(self.dim())
                        .child("Give us a star on GitHub to let us know!"),
                )
                .child(
                    row()
                        .justify_end()
                        .gap(px(6.))
                        .mt(px(6.))
                        .child(action("dismiss-star-prompt", "Dismiss", false))
                        .child(action("open-star-repository", "Star on GitHub", true)),
                )
                .child(
                    button("close-star-prompt", "Dismiss notification", false)
                        .absolute()
                        .group("close-star-prompt")
                        .right(px(-6.))
                        .top(px(-6.))
                        .size(px(24.))
                        .rounded_full()
                        .bg(self.surface())
                        .border_1()
                        .border_color(self.edge())
                        .child(
                            icon("x")
                                .size(px(12.))
                                .text_color(self.dim())
                                .group_hover("close-star-prompt", |s| s.text_color(self.fg())),
                        ),
                )
                .into_any_element(),
        )
    }
}
