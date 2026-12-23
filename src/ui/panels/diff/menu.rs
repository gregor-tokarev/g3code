use super::*;

#[derive(Default)]
pub(super) struct MenuState {
    pub(super) focus: Option<FocusHandle>,
    root: Option<usize>,
    child: Option<usize>,
    open: bool,
    scroll: ScrollHandle,
    prefix: String,
    typed: Option<std::time::Instant>,
}

const ROOT: [&str; 5] = ["Changes", "Uncommitted", "Latest turn", "Turn", "Commits"];

impl MenuState {
    fn highlight(&mut self, index: usize, open: bool) {
        self.root = Some(index);
        self.child = None;
        self.open = open;
        self.scroll.set_offset(Point::default());
    }
    fn matching(&mut self, key: &str, labels: &[&str], current: Option<usize>) -> Option<usize> {
        if self
            .typed
            .is_none_or(|last| last.elapsed().as_millis() > 600)
            || self.prefix == key
        {
            self.prefix.clear();
        }
        self.prefix.push_str(key);
        self.typed = Some(std::time::Instant::now());
        let start = current.map_or(0, |i| i + usize::from(self.prefix.len() == key.len()));
        (0..labels.len())
            .map(|offset| (start + offset) % labels.len())
            .find(|i| labels[*i].to_lowercase().starts_with(&self.prefix))
    }
}

impl Workspace {
    pub(super) fn toggle_diff_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.panel_state.toggle(Popup::Diff);
        let state = &mut self.panel_state.diff;
        state.menu = MenuState {
            focus: state.menu.focus.take(),
            ..Default::default()
        };
        if let Some(handle) = &state.menu.focus {
            handle.focus(window, cx);
        }
        if self.panel_state.popup.is_some() {
            state.commits = None;
            let request = state
                .remembered_base
                .clone()
                .map_or(WorkspaceAction::CommitList, WorkspaceAction::CommitsSince);
            self.workspace(request);
        }
        cx.notify();
    }

    fn choose_scope(&mut self, root: usize, child: Option<usize>, cx: &mut Context<Self>) {
        let turns = self.current().map_or(&[][..], |t| t.checkpoints.as_slice());
        let action = match (root, child) {
            (0, _) => Some(
                self.panel_state
                    .diff
                    .remembered_base
                    .clone()
                    .map_or(WorkspaceAction::Diff(None), |branch| {
                        WorkspaceAction::Compare(branch, false)
                    }),
            ),
            (1, _) => Some(WorkspaceAction::Uncommitted(false)),
            (2, _) => {
                self.open_turn_review();
                None
            }
            (3, Some(i)) if !turns.is_empty() => turns
                .iter()
                .rev()
                .nth(i)
                .map(|c| WorkspaceAction::TurnDiff(c.turn, false)),
            (_, Some(i)) => self
                .panel_state
                .diff
                .commits
                .as_ref()
                .and_then(|items| items.get(i))
                .map(|(hash, ..)| WorkspaceAction::ShowCommit(hash.clone())),
            _ => return,
        };
        self.panel_state.popup = None;
        if let Some(action) = action {
            self.follow_turn = false;
            self.shown_turn = None;
            self.workspace(action);
        }
        cx.notify();
    }

    pub(in crate::ui::panels) fn diff_menu_key(
        &mut self,
        k: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if k.modifiers.control || k.modifiers.platform || k.modifiers.alt {
            return false;
        }
        let key = k.key.as_str();
        if self.panel_state.popup.is_none() && self.diff_navigation_key(k, window, cx) {
            return true;
        }
        if self.panel_state.popup != Some(Popup::Diff) {
            if self.panel_state.popup.is_none()
                && self
                    .panel_state
                    .diff
                    .menu
                    .focus
                    .as_ref()
                    .is_some_and(|focus| focus.is_focused(window))
                && matches!(key, "enter" | "space" | "up" | "down")
            {
                self.toggle_diff_menu(window, cx);
                if key != "up" {
                    self.panel_state.diff.menu.root = Some(0);
                    return true;
                }
            } else {
                return false;
            }
        }
        let turns = self.current().map_or(&[][..], |t| t.checkpoints.as_slice());
        let has_turns = !turns.is_empty();
        let active = self
            .current()
            .is_some_and(|t| t.has_live_provider() || t.unsent);
        let turn_count = turns.len();
        let len = if has_turns { 5 } else { 4 };
        let commits = self.panel_state.diff.commits.as_deref().unwrap_or_default();
        let menu = &mut self.panel_state.diff.menu;
        let is_turn = has_turns && menu.root == Some(3);
        let nested = menu.child.is_some();
        let count = if is_turn { turn_count } else { commits.len() };
        let n = if nested { count } else { len };
        let current = if nested { menu.child } else { menu.root };
        let next = match key {
            "escape" | "left" if menu.open => {
                menu.open = false;
                menu.child = None;
                None
            }
            "escape" | "tab" => {
                self.panel_state.popup = None;
                cx.notify();
                return true;
            }
            "right" | "enter" | "space" if !nested && menu.root.is_some_and(|r| r >= 3) => {
                menu.open = true;
                menu.child = (count > 0).then_some(0);
                menu.scroll.set_offset(Point::default());
                None
            }
            "enter" | "space" => {
                if let Some(r) = menu.root {
                    let child = menu.child;
                    self.choose_scope(r, child, cx);
                }
                return true;
            }
            "home" if n > 0 => Some(0),
            "end" if n > 0 => Some(n - 1),
            "down" if n > 0 => Some(current.map_or(0, |i| (i + 1) % n)),
            "up" if n > 0 => Some((current.unwrap_or(0) + n - 1) % n),
            _ if key.chars().count() == 1 => {
                let labels = if !nested {
                    ROOT.iter()
                        .copied()
                        .map(|s| {
                            if s == "Latest turn" && active {
                                "Current turn"
                            } else {
                                s
                            }
                        })
                        .filter(|&v| v != "Turn" || has_turns)
                        .collect()
                } else if is_turn {
                    vec!["Turn"; count]
                } else {
                    commits
                        .iter()
                        .map(|(_, label, _)| label.as_str())
                        .collect::<Vec<_>>()
                };
                menu.matching(key, &labels, current)
            }
            _ => None,
        };
        if let Some(i) = next {
            if nested {
                menu.child = Some(i);
                menu.scroll.scroll_to_item(i);
            } else {
                menu.highlight(i, false);
            }
        }
        cx.notify();
        true
    }

    pub(in crate::ui::panels) fn diff_choices(
        &self,
        width: f32,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let mut menu = col().relative();
        let over = self.over();
        let selected = self.fg().opacity(0.08);
        let turns = self.current().map_or(&[][..], |t| t.checkpoints.as_slice());
        let state = &self.panel_state.diff.menu;
        let selection = self.diff_label(
            self.diff_source
                .as_ref()
                .unwrap_or(&WorkspaceAction::Diff(None)),
        );
        for (i, label) in ROOT
            .into_iter()
            .filter(|v| *v != "Turn" || !turns.is_empty())
            .enumerate()
        {
            let label = if i == 2
                && self
                    .current()
                    .is_some_and(|t| t.has_live_provider() || t.unsent)
            {
                "Current turn"
            } else {
                label
            };
            let sub = i >= 3;
            menu = menu.child(
                row()
                    .id(("diff-choice", i))
                    .h(px(28.))
                    .px(px(8.))
                    .rounded(px(4.))
                    .cursor_pointer()
                    .when(selection == label, |s| s.bg(selected))
                    .when(state.root == Some(i), |s| s.bg(over))
                    .child(label)
                    .child(spacer())
                    .when(sub, |s| {
                        s.child(icon("chevron-right").size(px(14.)).text_color(self.dim()))
                    })
                    .on_mouse_move(cx.listener(move |this, _, _, cx| {
                        let menu = &mut this.panel_state.diff.menu;
                        if menu.root != Some(i) || menu.open != sub {
                            menu.highlight(i, sub);
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if sub {
                            this.panel_state.diff.menu.highlight(i, true);
                            cx.notify();
                        } else {
                            this.choose_scope(i, None, cx);
                        }
                    })),
            );
        }
        let Some(root) = state.root.filter(|&i| i >= 3 && state.open) else {
            return menu;
        };
        let turn_menu = root == 3 && !turns.is_empty();
        let viewport = window.viewport_size();
        let w = (if turn_menu { 228_f32 } else { 384_f32 }).min(unscale_px(viewport.width) - 16.);
        // The panel sits against the right edge. A wide flyout often fits
        // only to the left, over the conversation, outside the panel clip.
        let left = if width - 171. < w && unscale_px(viewport.width) - width >= w {
            -w
        } else {
            150.
        };
        let mut rows = col()
            .id("diff-options")
            .occlude()
            .w(px(w))
            .max_h(px(320_f32.min(unscale_px(viewport.height) - 16.)))
            .overflow_y_scroll()
            .track_scroll(&state.scroll)
            .bg(self.surface())
            .p(px(4.))
            .rounded(px(8.))
            .border_1()
            .border_color(over)
            .shadow_lg();
        let entry = |i: usize| {
            row()
                .id(("diff-subitem", i))
                .cursor_pointer()
                .rounded(px(4.))
                .h(px(28.))
                .flex_none()
                .px(px(8.))
                .gap(px(12.))
                .when(state.child == Some(i), |s| s.bg(over))
                .on_mouse_move(cx.listener(move |this, _, _, cx| {
                    let menu = &mut this.panel_state.diff.menu;
                    if menu.child != Some(i) {
                        menu.child = Some(i);
                        cx.notify();
                    }
                }))
                .on_click(cx.listener(move |this, _, _, cx| this.choose_scope(root, Some(i), cx)))
        };
        let disabled = |msg| {
            row()
                .h(px(28.))
                .px(px(8.))
                .text_color(self.dim())
                .child(msg)
        };
        if turn_menu {
            for (i, checkpoint) in turns.iter().rev().enumerate() {
                let date = chrono::DateTime::from_timestamp(checkpoint.completed, 0)
                    .map(|t| {
                        t.with_timezone(&chrono::Local)
                            .format("%b %-d, %H:%M")
                            .to_string()
                    })
                    .unwrap_or_default();
                rows = rows.child(entry(i)
                    .when(matches!(&self.diff_source, Some(WorkspaceAction::TurnDiff(id,_)) if *id == checkpoint.turn) && state.child!=Some(i), |s|s.bg(selected))
                    .child(format!("Turn {}",checkpoint.number)).child(spacer()).child(muted_label(date)));
            }
        } else {
            match self.panel_state.diff.commits.as_deref() {
                None => rows = rows.child(disabled("Loading commits...")),
                Some([]) => rows = rows.child(disabled("No commits on this branch.")),
                Some(items) => {
                    for (i, (hash, title, age)) in items.iter().enumerate() {
                        let active = matches!(&self.diff_source, Some(WorkspaceAction::ShowCommit(commit)) if commit==hash);
                        let tooltip = title.clone();
                        rows = rows.child(
                            entry(i)
                                .when(active && state.child != Some(i), |s| s.bg(selected))
                                .child(div().flex_1().min_w_0().truncate().child(title.clone()))
                                .child(muted_label(age.clone()))
                                .child(
                                    muted_label(hash.chars().take(7).collect::<String>())
                                        .font_family(self.code_font().to_owned()),
                                )
                                .tooltip(move |w, cx| Tooltip::new(tooltip.clone()).build(w, cx)),
                        );
                    }
                }
            }
        }
        menu.child(
            deferred(
                div()
                    .absolute()
                    .left(px(left))
                    .top(px(root as f32 * 28. - 5.))
                    .child(
                        anchored()
                            .anchor(Anchor::TopLeft)
                            .snap_to_window_with_margin(px(8.))
                            .child(rows),
                    ),
            )
            .priority(4),
        )
    }
}
