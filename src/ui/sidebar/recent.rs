//! The switcher freezes the visit order for the duration of a Control hold.
//! Keep visits in the window. Search ranking also counts background activity.
use super::*;
use std::time::{Duration, Instant};

#[derive(Default)]
pub(in crate::ui) struct RecentThreads {
    visits: HashMap<Id, Instant>,
    open: Option<Switcher>,
}

struct Switcher {
    entries: Vec<Entry>,
    cursor: usize,
    scroll: ScrollHandle,
    delay: Option<Task<()>>,
}

struct Entry {
    row: Row,
    title: String,
    project: String,
    provider: String,
}

impl RecentThreads {
    pub(in crate::ui) fn visit(&mut self, id: Id) {
        self.visits.insert(id, Instant::now());
    }

    pub(in crate::ui) fn cancel(&mut self) -> bool {
        self.open.take().is_some()
    }

    pub(in crate::ui) fn cancel_pending(&mut self) {
        self.open.take_if(|s| s.delay.is_some());
    }
}

impl Workspace {
    pub(in crate::ui) fn open_recent_threads(
        &mut self,
        backwards: bool,
        hold: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let hosts = self.other_hosts(cx);
        let mut candidates = Vec::new();
        for (host, owner) in std::iter::once((None, &*self))
            .chain(hosts.iter().map(|&(host, owner)| (Some(host), owner)))
        {
            if !owner.sidebar_visible() {
                continue;
            }
            for thread in &owner.state.threads {
                if thread.unsent || thread.section == Section::Archived {
                    continue;
                }
                let visited = owner.recent_threads.visits.get(&thread.id).copied();
                candidates.push((
                    visited,
                    owner.thread_search.usage.recent_use(thread),
                    Card {
                        host,
                        owner,
                        thread,
                    },
                ));
            }
        }
        let hidden = moved_copies(candidates.iter().map(|(_, _, c)| (c.owner, c.thread)));
        candidates.retain(|(_, _, c)| !hidden.contains(&(c.owner.host_id, c.thread.id)));
        candidates.sort_by_key(|(visit, use_time, _)| std::cmp::Reverse((*visit, *use_time)));
        let visited = candidates.iter().take_while(|c| c.0.is_some()).count();
        candidates.truncate(visited.max(10));
        let Some(first) = candidates.first() else {
            return;
        };
        let cursor = if self.selected.map(Row::Thread) != Some(first.2.row()) {
            0
        } else if candidates.len() == 1 {
            return;
        } else if !backwards {
            1
        } else if visited >= 2 {
            visited - 1
        } else {
            candidates.len() - 1
        };
        if !hold {
            if let Some(action) = candidates[cursor].2.row().open() {
                self.act(action, window, cx);
            }
            return;
        }
        let entries = candidates
            .into_iter()
            .map(|(_, _, card)| {
                let mut project = card.owner.project_name_str(card.thread.project).to_owned();
                if !hosts.is_empty() {
                    project.push_str(" · ");
                    project.push_str(&card.owner.desktop_host_name(cx));
                }
                Entry {
                    row: card.row(),
                    title: card.thread.title.clone(),
                    provider: card.thread.selection.provider.clone(),
                    project,
                }
            })
            .collect();
        let delay = cx.spawn(async move |weak, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(200))
                .await;
            let _ = weak.update(cx, |this, cx| {
                if let Some(switcher) = &mut this.recent_threads.open {
                    switcher.delay = None;
                    switcher.scroll.scroll_to_item(switcher.cursor);
                    cx.notify();
                }
            });
        });
        self.recent_threads.open = Some(Switcher {
            entries,
            cursor,
            scroll: ScrollHandle::new(),
            delay: Some(delay),
        });
    }

    pub(in crate::ui) fn recent_thread_key(
        &mut self,
        k: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.recent_threads.open.is_none() {
            return false;
        }
        if k.key == "escape" {
            self.recent_threads.cancel();
        } else if !k.modifiers.control || k.key == "enter" {
            self.commit_recent_thread(window, cx);
        } else {
            let backwards = match self.bound_command(&shortcuts::chord(k), window, cx) {
                Some("thread.recent.next") => false,
                Some("thread.recent.previous") => true,
                _ if k.key == "tab" => k.modifiers.shift,
                _ => return true,
            };
            let switcher = self.recent_threads.open.as_mut().unwrap();
            switcher.delay = None;
            let count = switcher.entries.len();
            switcher.cursor = (switcher.cursor + if backwards { count - 1 } else { 1 }) % count;
            switcher.scroll.scroll_to_item(switcher.cursor);
        }
        cx.notify();
        true
    }

    pub(in crate::ui) fn commit_recent_thread(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(switcher) = self.recent_threads.open.take() else {
            return;
        };
        cx.notify();
        let row = switcher.entries[switcher.cursor].row;
        let eligible = |owner: &Workspace, id| {
            owner
                .state
                .threads
                .iter()
                .any(|t| t.id == id && !t.unsent && t.section != Section::Archived)
        };
        let valid = match row {
            Row::Thread(id) => Some(id) != self.selected && eligible(self, id),
            Row::Host(host, id) => self
                .other_host(host, cx)
                .is_some_and(|owner| eligible(owner.read(cx), id)),
            _ => false,
        };
        if valid && let Some(action) = row.open() {
            self.act(action, window, cx);
        }
    }

    pub(in crate::ui) fn recent_thread_overlay(&self, cx: &Context<Self>) -> Option<Div> {
        let s = self
            .recent_threads
            .open
            .as_ref()
            .filter(|s| s.delay.is_none())?;
        let hover = self.over();
        let mut list = col()
            .id("recent-threads")
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&s.scroll);
        for (index, entry) in s.entries.iter().enumerate() {
            list = list.child(
                row()
                    .id(("recent-thread", index))
                    .flex_none()
                    .h(px(38.))
                    .px(px(10.))
                    .gap(px(10.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .when(index == s.cursor, |r| r.bg(hover))
                    .hover(move |r| r.bg(hover))
                    .child(provider_icon(&entry.provider))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(broadcast::label(entry.title.clone(), cx)),
                    )
                    .child(
                        div()
                            .max_w(relative(0.4))
                            .truncate()
                            .text_color(self.dim())
                            .text_size(px(12.))
                            .child(broadcast::label(entry.project.clone(), cx)),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(s) = &mut this.recent_threads.open
                            && index < s.entries.len()
                        {
                            s.cursor = index;
                            this.commit_recent_thread(window, cx);
                        }
                    })),
            );
        }
        let popup = col()
            .w(px(540.))
            .max_w(relative(0.93))
            .max_h(relative(0.77))
            .p(px(8.))
            .bg(self.surface())
            .border_1()
            .border_color(self.edge())
            .rounded(px(14.))
            .shadow_lg()
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .child(
                div()
                    .flex_none()
                    .p(px(10.))
                    .text_color(self.dim())
                    .text_size(px(12.))
                    .child(self.tr("Recent threads")),
            )
            .child(list)
            .child(
                row()
                    .flex_none()
                    .mt(px(6.))
                    .border_t_1()
                    .border_color(self.edge())
                    .px(px(10.))
                    .pt(px(8.))
                    .justify_between()
                    .text_color(self.dim())
                    .text_size(px(12.))
                    .child(self.tr("Release Ctrl to open"))
                    .child(self.tr("Esc to cancel")),
            );
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .flex()
                .justify_center()
                .pt(relative(0.12))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.recent_threads.cancel();
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .child(popup),
        )
    }
}
