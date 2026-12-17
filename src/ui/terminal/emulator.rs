use super::*;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Default)]
pub(super) enum Shape {
    #[default]
    Block,
    Underline,
    Bar,
}

#[derive(Default)]
pub(in crate::ui) struct Modes {
    pub(super) shape: Shape,
    pub(super) blinking: bool,
    pub(super) cleared: bool,
}

impl vt100::Callbacks for Modes {
    fn unhandled_csi(
        &mut self,
        screen: &mut vt100::Screen,
        first: Option<u8>,
        second: Option<u8>,
        params: &[&[u16]],
        command: char,
    ) {
        match (first, second, command) {
            // DECSCUSR selects shape and blink together.
            (Some(b' '), None, 'q') => {
                let value = params.first().and_then(|p| p.first()).copied().unwrap_or(0);
                self.shape = match value {
                    0..=2 => Shape::Block,
                    3 | 4 => Shape::Underline,
                    5 | 6 => Shape::Bar,
                    _ => return,
                };
                self.blinking = matches!(value, 0 | 1 | 3 | 5);
            }
            // DEC mode 12 changes only blinking.
            (Some(b'?'), None, 'h' | 'l') if params.iter().any(|&p| matches!(p, [12])) => {
                self.blinking = command == 'h';
            }
            // ED 3 erases saved lines. vt100 has no history reset, so replay
            // only the live screen, retaining the parser and its callbacks.
            (None, None, 'J') if matches!(params, &[&[3]]) && !screen.alternate_screen() => {
                self.cleared = true;
                screen.set_scrollback(usize::MAX);
                if screen.scrollback() > 0 {
                    screen.set_scrollback(0);
                    let (rows, cols) = screen.size();
                    let mut clean = vt100::Parser::new(rows, cols, SCROLLBACK_ROWS);
                    clean.process(&screen.state_formatted());
                    std::mem::swap(screen, clean.screen_mut());
                }
            }
            _ => {}
        }
    }
}

#[derive(Default)]
pub(super) struct Blink {
    active: Option<(Id, u64)>,
    next: Option<(Instant, Task<()>)>,
    pub hidden: bool,
}

impl Blink {
    // A terminal write restarts the visible phase. Wake just once, so closing
    // the drawer cannot keep the workspace repainting in the background.
    pub fn update(&mut self, active: Option<(Id, u64)>, cx: &Context<Workspace>) {
        let now = Instant::now();
        if self.active != active {
            self.active = active;
            self.next = None;
            self.hidden = false;
        } else if let Some((deadline, _)) = self.next.as_ref() {
            if now < *deadline {
                return;
            }
            self.hidden = !self.hidden;
        }
        let Some((id, _)) = active else { return };
        let pause = Duration::from_millis(500);
        let wake = cx.spawn(async move |weak, cx| {
            cx.background_executor().timer(pause).await;
            let _ = weak.update(cx, |this, cx| {
                if this.console == Some(id) {
                    cx.notify();
                }
            });
        });
        self.next = Some((now + pause, wake));
    }
}
