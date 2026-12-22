//! Back and Forward belong to the desktop window. A thread ID only has
//! meaning in the environment where it was opened.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Visit {
    host: EntityId,
    thread: Option<Id>,
}

#[derive(Default)]
pub(super) struct History {
    back: Vec<Visit>,
    forward: Vec<Visit>,
    // A switch can be vetoed by an unfinished edit or a busy destination.
    // Consume the entry only when the window actually changes machines.
    pending: Option<(bool, usize)>,
}

impl History {
    pub(super) fn clear_forward(&mut self) {
        self.forward.clear();
    }
    pub(super) fn has_forward(&self) -> bool {
        !self.forward.is_empty()
    }

    fn push(stack: &mut Vec<Visit>, visit: Visit) {
        if stack.last() == Some(&visit) {
            return;
        }
        if stack.len() >= 512 {
            stack.remove(0);
        }
        stack.push(visit);
    }
    fn record(&mut self, from: Option<Visit>) {
        if let Some((back, index)) = self.pending.take() {
            let (stack, reverse) = if back {
                (&mut self.back, &mut self.forward)
            } else {
                (&mut self.forward, &mut self.back)
            };
            stack.truncate(index);
            if let Some(visit) = from {
                Self::push(reverse, visit);
            }
        } else {
            self.clear_forward();
            if let Some(visit) = from {
                Self::push(&mut self.back, visit);
            }
        }
    }
}

impl Workspace {
    fn current_visit(&self) -> Option<Visit> {
        (self.selected.is_some() || self.state.projects.is_empty()).then_some(Visit {
            host: self.host_id,
            thread: self.selected,
        })
    }

    pub(super) fn remember_visit(&mut self, closing: bool) {
        let from = if closing { None } else { self.current_visit() };
        self.navigation.record(from);
    }

    pub(super) fn take_window_history(&mut self) -> History {
        self.remember_visit(false);
        std::mem::take(&mut self.navigation)
    }

    fn history_target(&self, back: bool, cx: &App) -> Option<(usize, Visit)> {
        let history = if back {
            &self.navigation.back
        } else {
            &self.navigation.forward
        };
        let current = self.current_visit();
        history
            .iter()
            .copied()
            .enumerate()
            .rev()
            .find(|(_, target)| {
                if Some(*target) == current {
                    return false;
                }
                let remote = target.host != self.host_id;
                let owner = if remote {
                    let Some(view) = self.other_host(target.host, cx) else {
                        return false;
                    };
                    view.read(cx)
                } else {
                    self
                };
                match target.thread {
                    Some(id) => {
                        !owner.popouts.contains(id)
                            && owner
                                .state
                                .threads
                                .iter()
                                .any(|t| t.id == id && (!remote || t.section != Section::Archived))
                    }
                    None => !remote && owner.state.projects.is_empty(),
                }
            })
    }

    pub(super) fn has_reachable_history(&self, back: bool, cx: &App) -> bool {
        self.reader_history(back) || self.history_target(back, cx).is_some()
    }

    pub(super) fn navigate_history(
        &mut self,
        back: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((index, to)) = self.history_target(back, cx) else {
            return;
        };
        if to.host != self.host_id {
            let Some(id) = to.thread else {
                return;
            };
            self.navigation.pending = Some((back, index));
            self.switch_host(to.host, Some(Act::HostThread(to.host, id)), window, cx);
            self.navigation.pending = None;
            return;
        }
        let from = self.current_visit();
        if let Some(id) = to.thread {
            self.select(id, false, window, cx);
            if self.selected == Some(id)
                && let Some(saved) = self.model_history.draft_permission(id)
            {
                self.selection.permission = saved.permission.clone();
            }
        } else {
            self.open_home(false, window, cx);
        }
        if self.selected == to.thread {
            self.navigation.pending = Some((back, index));
            self.navigation.record(from);
        }
    }
}
