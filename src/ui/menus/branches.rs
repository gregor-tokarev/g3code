use super::*;

/// The platform context menu sits above the branch picker. It must not reset
/// the filter, change checkouts, or redirect focus to the message composer.
pub(in crate::ui) struct BranchCopy {
    at: Point<Pixels>,
    label: &'static str,
    value: String,
    selected: bool,
}

impl Workspace {
    pub(in crate::ui) fn branch_items(&self, raw: &str) -> Vec<Item> {
        use unicode_normalization::UnicodeNormalization;
        let Some(t) = self.current() else {
            return Vec::new();
        };
        let name = raw.split_ascii_whitespace().collect::<Vec<_>>().join("-");
        let fold = |s: &str| s.to_lowercase().replace('ς', "σ");
        let filter = fold(&name);
        let normalized = filter.nfd().collect::<String>();
        let root = self
            .state
            .projects
            .iter()
            .find(|p| Some(p.id) == t.project)
            .map(|p| &p.path);
        let refs = self
            .branches
            .iter()
            .filter(|b| {
                if filter.is_empty() {
                    return true;
                }
                let folded = fold(&b.name);
                folded.contains(&filter) || folded.nfd().collect::<String>().contains(&normalized)
            })
            .collect::<Vec<_>>();
        let mut items = Vec::with_capacity(refs.len() + 1);
        for b in refs {
            let current = b.name == self.status.branch;
            let hint = if current {
                "current"
            } else if b.checkout.is_some() && b.checkout.as_ref() != root {
                "worktree"
            } else if b.remote.is_some() {
                "remote"
            } else if b.is_default {
                "default"
            } else {
                ""
            };
            let action = if let Some(plan) = self.draft_worktree_plan(t) {
                let selected = WorktreePlan {
                    start_ref: Some(b.name.clone()),
                    start_remote: b.remote.clone(),
                    from_remote: plan.from_remote,
                };
                Act::Request(Request::Edit(t.id, Edit::PlanWorktree(Some(selected))))
            } else if current {
                Act::Dismiss
            } else if b.remote.is_some() {
                Act::Work(WorkspaceAction::SwitchRemote(b.name.clone()))
            } else if b.checkout.is_some() && t.unsent {
                Act::Work(WorkspaceAction::UseCheckout(b.name.clone()))
            } else {
                Act::Work(WorkspaceAction::Switch(b.name.clone()))
            };
            items.push(Item {
                icon: "git-branch",
                title: b.name.clone(),
                hint: hint.into(),
                action,
            });
        }
        if self.draft_worktree_plan(t).is_none()
            && !name.is_empty()
            && !self.branches.iter().any(|b| b.name == name)
        {
            items.push(Item {
                icon: "plus",
                title: format!("Create new ref \"{name}\""),
                hint: String::new(),
                action: Act::Work(WorkspaceAction::Branch(name)),
            });
        }
        items
    }

    pub(in crate::ui) fn default_worktree_base(&self) -> Option<&LocalRef> {
        self.branches.iter().find(|b| b.is_default)
    }

    pub(in crate::ui) fn draft_branch<'a>(&'a self, t: &'a api::Thread) -> &'a str {
        if let Some(plan) = self.draft_worktree_plan(t) {
            if let Some(start) = plan.start_ref.as_deref() {
                return start;
            }
            let linked = self
                .state
                .projects
                .iter()
                .any(|p| Some(p.id) == t.project && p.path != t.cwd);
            if !linked && let Some(default) = self.default_worktree_base() {
                return &default.name;
            }
        }
        &self.status.branch
    }

    pub(in crate::ui) fn draft_branch_label(&self, t: &api::Thread) -> String {
        let name = self.draft_branch(t);
        if name.starts_with("HEAD ") {
            return "Select ref".into();
        }
        let Some(plan) = self.draft_worktree_plan(t) else {
            return name.into();
        };
        let has_remote = plan.start_remote.is_some()
            || (plan.start_ref.is_none()
                && !self
                    .state
                    .projects
                    .iter()
                    .any(|p| Some(p.id) == t.project && p.path != t.cwd)
                && self
                    .default_worktree_base()
                    .is_some_and(|b| b.remote.is_some()));
        if plan.from_remote && !has_remote {
            format!("From {name} (remote)")
        } else {
            format!("From {name}")
        }
    }

    pub(in crate::ui) fn start_ref_toggle(
        &self,
        remote: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let toggle = row()
            .id("start-ref-toggle")
            .aria_label("Start worktree from remote")
            .track_focus(&self.area_focus.navigation["start-ref-toggle"])
            .flex_none()
            .h(px(34.))
            .px(px(12.))
            .gap(px(6.))
            .border_t_1()
            .border_color(self.edge())
            .cursor_pointer()
            .text_size(px(12.))
            .text_color(self.dim())
            .child(icon("refresh-cw").size(px(12.)))
            .child("Start from remote")
            .child(spacer())
            .child(
                row()
                    .w(px(26.))
                    .h(px(16.))
                    .p(px(2.))
                    .rounded_full()
                    .when(
                        self.area_focus.keyboard_hint == Some("start-ref-toggle"),
                        |s| s.border_1().border_color(self.settings_accent()).p(px(1.)),
                    )
                    .when(remote, |s| s.justify_end())
                    .bg(if remote {
                        self.settings_accent()
                    } else {
                        self.fg().opacity(0.125)
                    })
                    .child(
                        div()
                            .size(px(12.))
                            .bg(if remote { self.bg() } else { self.dim() })
                            .rounded_full(),
                    ),
            )
            .on_mouse_down(MouseButton::Left, |_, window, _| {
                window.prevent_default();
            })
            .on_click(cx.listener(|this, _, window, cx| {
                cx.stop_propagation();
                this.toggle_start_from_remote();
                if this
                    .hint
                    .as_ref()
                    .is_some_and(|h| h.trigger == "start-ref-toggle")
                {
                    this.hint = None;
                }
                if this.area_focus.keyboard_hint == Some("start-ref-toggle") {
                    this.area_focus.keyboard_hint = None;
                    this.area_focus.dismissed_hint = Some("start-ref-toggle");
                }
                if this.menu == Some(Menu::Branches) {
                    this.query.update(cx, |q, cx| q.focus(window, cx));
                } else if this.area_focus.navigation["start-ref-toggle"].is_focused(window) {
                    window.focus_prev(cx);
                }
                cx.notify();
            }));
        self.with_hint(toggle, "start-ref-toggle",
                        "Uses the latest commit of the base branch’s tracked remote branch, even if its name differs. Otherwise uses the same-named branch on origin. Uses your local branch if that remote branch is missing.".into(),
                        true,cx)
    }

    pub(in crate::ui) fn with_branch_copy(
        &self,
        row: Stateful<Div>,
        name: String,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        if name.starts_with("HEAD ") {
            return row;
        }
        self.with_ref_copy(row, "Copy branch name", name, cx)
    }

    pub(in crate::ui) fn with_ref_copy(
        &self,
        row: Stateful<Div>,
        label: &'static str,
        value: String,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        row.on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                window.prevent_default();
                this.hint = None;
                if this.menu == Some(Menu::Branches) {
                    this.cursor = usize::MAX;
                    this.menu_navigated = false;
                }
                this.branch_copy = Some(BranchCopy {
                    at: e.position,
                    label,
                    value: value.clone(),
                    selected: false,
                });
                cx.notify();
            }),
        )
    }

    fn finish_branch_copy(&mut self, accept: bool, cx: &mut Context<Self>) {
        if let Some(copy) = self.branch_copy.take()
            && accept
        {
            cx.write_to_clipboard(ClipboardItem::new_string(copy.value));
        }
        cx.notify();
    }

    pub(in crate::ui) fn branch_copy_key(&mut self, k: &Keystroke, cx: &mut Context<Self>) -> bool {
        let Some(copy) = &mut self.branch_copy else {
            return false;
        };
        match k.key.as_str() {
            "escape" | "tab" => self.finish_branch_copy(false, cx),
            "up" | "down" | "home" | "end" => {
                copy.selected = true;
                cx.notify();
            }
            "enter" | "space" if copy.selected => self.finish_branch_copy(true, cx),
            "c" if !k.modifiers.modified() => self.finish_branch_copy(true, cx),
            _ => {}
        }
        true
    }

    pub(in crate::ui) fn branch_copy_view(
        &self,
        copy: &BranchCopy,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let light = self.state.options.light;
        let bg = rgb(if light { 0xfafafa } else { 0x1d1d1d });
        let hover = rgb(if light { 0xdddddd } else { 0x3d3d3d });
        let size = window.viewport_size();
        let width = px(if copy.label == "Copy full path" {
            133.
        } else {
            166.
        });
        let left = copy.at.x.min(size.width - width).max(px(0.));
        let top = if copy.at.y + px(40.) > size.height {
            copy.at.y - px(40.)
        } else {
            copy.at.y
        };
        div()
            .id("branch-copy-overlay")
            .absolute()
            .inset_0()
            .occlude()
            .on_click(cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                this.finish_branch_copy(false, cx);
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.finish_branch_copy(false, cx);
                }),
            )
            .child(
                col()
                    .absolute()
                    .left(left)
                    .top(top)
                    .w(width)
                    .py(px(4.))
                    .bg(bg)
                    .occlude()
                    .child(
                        row()
                            .id("copy-branch-name")
                            .w_full()
                            .h(px(32.))
                            .pl(px(20.))
                            .text_size(px(14.))
                            .font_family(super::context::MENU_FACE)
                            .font_weight(FontWeight::NORMAL)
                            .text_color(rgb(if light { 0x3d3d3d } else { 0xffffff }))
                            .when(copy.selected, |s| s.bg(hover))
                            .hover(move |s| s.bg(hover))
                            .on_click(cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.finish_branch_copy(true, cx);
                            }))
                            .child(copy.label),
                    ),
            )
    }

    pub(in crate::ui) fn toggle_start_from_remote(&mut self) {
        if let Some(id) = self
            .current()
            .filter(|t| t.planned_worktree.is_none())
            .map(|t| t.id)
            && let Some(choices) = self.multiple_models.get_mut(&id)
        {
            choices.plan.from_remote = !choices.plan.from_remote;
            self.parked_worktrees.insert(id, choices.plan.clone());
            return;
        }
        if let Some(t) = self.current().filter(|t| t.unsent)
            && let Some(mut plan) = t.planned_worktree.clone()
        {
            plan.from_remote = !plan.from_remote;
            self.request(Request::Edit(t.id, Edit::PlanWorktree(Some(plan))));
        }
    }

    pub(super) fn branch_picker_key(
        &mut self,
        k: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(t) = self.current().filter(|t| t.unsent) else {
            return false;
        };
        let nav = &self.area_focus.navigation;
        let toggle = &nav["start-ref-toggle"];
        let on_toggle = toggle.is_focused(window);
        let on_trigger = nav["branch"].is_focused(window);
        match k.key.as_str() {
            "tab" if !k.modifiers.control && !k.modifiers.platform && !k.modifiers.alt => {
                if k.modifiers.shift && on_trigger {
                    self.act(Act::Dismiss, window, cx);
                    if self.has_multiple_models() {
                        self.area_focus.rest_model.focus(window, cx);
                    } else {
                        self.area_focus.navigation["workspace"].focus(window, cx);
                    }
                } else if on_trigger || k.modifiers.shift && on_toggle {
                    self.query.update(cx, |q, cx| q.focus(window, cx));
                } else if k.modifiers.shift {
                    nav["branch"].focus(window, cx);
                } else if self.draft_worktree_plan(t).is_some() && !on_toggle {
                    toggle.focus(window, cx);
                } else {
                    self.act(Act::Dismiss, window, cx);
                    self.area_focus.rest_permission.focus(window, cx);
                }
            }
            "enter" | "space" if on_toggle => self.toggle_start_from_remote(),
            "enter" | "space" if on_trigger => self.act(Act::Dismiss, window, cx),
            "up" | "down" | "home" | "end" if on_toggle => {}
            "down" | "up" if !self.menu_navigated && self.query.read(cx).value().is_empty() => {
                self.cursor = usize::MAX;
                self.move_menu_selection(k.key == "up", cx);
            }
            _ => return false,
        }
        cx.notify();
        true
    }
}
