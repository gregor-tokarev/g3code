use super::*;

pub(super) fn keycap(text: impl Into<SharedString>) -> Div {
    row()
        .justify_center()
        .min_w(px(20.))
        .h(px(20.))
        .px(px(4.))
        .rounded(px(4.))
        .text_size(px(12.))
        .font_weight(weight())
        .bg(rgba(0x88888825))
        .child(text.into())
}

pub(super) fn shortcut_caps(key: &str) -> Div {
    row().flex_none().gap(px(4.)).children(
        settings::shortcut_parts(key)
            .into_iter()
            .map(|part| keycap(part.to_owned())),
    )
}

fn inline_hint(item: &Item) -> Option<&str> {
    match item.action {
        Act::Triage
        | Act::CopyReference
        | Act::PinProject(_)
        | Act::HostOpen(_)
        | Act::ProjectSettings(_)
        | Act::Setting(..) => Some(item.hint.strip_prefix("Settings · ").unwrap_or(&item.hint)),
        _ => None,
    }
    .filter(|value| !value.is_empty())
}

// Keep the distinguishing end of a long ref visible. The flexible head
// takes the ellipsis while the tail stays aligned with its last segment.
pub(in crate::ui) fn branch_label(name: String) -> Div {
    use unicode_segmentation::UnicodeSegmentation;
    let parts: Vec<_> = name.grapheme_indices(true).collect();
    let n = parts.len();
    let tail = name
        .rsplit_once('/')
        .map(|(_, last)| last.graphemes(true).count())
        .filter(|len| (1..=16).contains(len))
        .unwrap_or(10);
    if n <= tail + 4 {
        return div().min_w_0().flex_1().truncate().child(name);
    }
    let cut = n - tail;
    let boundary = |idx: &usize| matches!(parts[idx - 1].1, "-" | "_" | "." | "/");
    let idx = (cut..=n - 4)
        .chain((n.saturating_sub(16).max(5)..cut).rev())
        .find(boundary)
        .unwrap_or(cut);
    let (head, end) = name.split_at(parts[idx].0);
    row()
        .min_w_0()
        .flex_1()
        .overflow_hidden()
        .child(
            div()
                .min_w_0()
                .flex_shrink(1.)
                .truncate()
                .child(head.to_owned()),
        )
        .child(div().flex_none().child(end.to_owned()))
}

impl Workspace {
    fn group_chooser(&self, window: &Window, cx: &Context<Self>) -> Stateful<Div> {
        let accent = self.scheme_color("accent", rgb(0x346bf1));
        let (submit, action) = self.group_submit(cx);
        let mut body = col()
            .id("group-choices")
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.menu_scroll)
            .px(px(24.))
            .pb(px(24.));
        for (i, item) in self.items(cx).into_iter().enumerate() {
            let Act::Group(GroupAction::Apply(Some(group))) = &item.action else {
                continue;
            };
            let mark = self.group_icon(group.icon.as_ref(), 16.);
            body = body.child(
                self.button_base(format!("group-choice-{i}"), item.action, cx)
                    .h(px(36.))
                    .justify_start()
                    .gap(px(8.))
                    .font_weight(FontWeight::NORMAL)
                    .when(self.menu_navigated && self.cursor == i, |r| {
                        r.bg(self.over())
                    })
                    .hover(|r| r.bg(self.over()))
                    .child(mark)
                    .child(div().min_w_0().truncate().child(item.title)),
            );
        }
        let submit_button = match action {
            Some(action) => self
                .button_base("group-submit", action, cx)
                .hover(|s| s.opacity(0.84)),
            None => row()
                .id("group-submit")
                .justify_center()
                .cursor_default()
                .opacity(0.5),
        };
        col()
            .id("group-chooser")
            .relative()
            .w(px(448.))
            .max_w(relative(0.95))
            .max_h(relative(0.9))
            .rounded(px(16.))
            .border_1()
            .border_color(self.edge())
            .bg(self.bg())
            .overflow_hidden()
            .text_size(px(14.))
            .line_height(px(20.))
            .text_color(self.fg())
            .shadow_xl()
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                col()
                    .p(px(24.))
                    .pb(px(12.))
                    .gap(px(16.))
                    .flex_none()
                    .child(
                        row()
                            .gap(px(8.))
                            .font_weight(weight())
                            .text_size(px(20.))
                            .line_height(px(28.))
                            .child(icon("list-tree").size(px(16.)))
                            .child("Add to group"),
                    )
                    .child(
                        row()
                            .w_full()
                            .h(px(32.))
                            .rounded(px(8.))
                            .border_1()
                            .border_color(
                                if self.query.read(cx).focus_handle(cx).is_focused(window) {
                                    accent
                                } else {
                                    self.edge()
                                },
                            )
                            .bg(self.surface())
                            .child(
                                Input::new(&self.query)
                                    .appearance(false)
                                    .bordered(false)
                                    .w_full(),
                            ),
                    ),
            )
            .child(body)
            .child(
                row()
                    .flex_none()
                    .border_t_1()
                    .border_color(self.edge())
                    .bg(rgba(0x8888880b))
                    .gap(px(8.))
                    .py(px(16.))
                    .px(px(24.))
                    .justify_end()
                    .child(
                        self.button_base("group-cancel", Act::Dismiss, cx)
                            .h(px(32.))
                            .px(px(11.))
                            .border_1()
                            .border_color(self.fg().opacity(0.14))
                            .bg(self.surface())
                            .hover(|s| s.bg(self.over()))
                            .child("Cancel"),
                    )
                    .child(
                        submit_button
                            .h(px(32.))
                            .px(px(12.))
                            .rounded(px(8.))
                            .bg(accent)
                            .text_color(rgb(0xffffff))
                            .font_weight(weight())
                            .child(submit),
                    ),
            )
            .child(
                self.tool("x", Act::Dismiss, cx)
                    .absolute()
                    .right(px(10.))
                    .top(px(10.))
                    .aria_label("Close"),
            )
    }

    pub(in crate::ui) fn menu_view(
        &self,
        menu: Menu,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        if menu.asks_confirmation() {
            return self.confirmation_view(menu, cx);
        }
        if menu == Menu::Mcp {
            return self.mcp_dialog(window, cx);
        }
        if menu == Menu::DeviceSetup {
            return self.device_setup_dialog(window, cx);
        }
        if menu == Menu::Group(GroupMenu::Edit) {
            return self.project_icon_dialog(window, cx);
        }
        let mut overlay = col()
            .id("menu-overlay")
            .absolute()
            .inset_0()
            .occlude()
            .on_click(cx.listener(|this, _, w, cx| this.act(Act::Dismiss, w, cx)));
        let size = window.viewport_size();
        let w = unscale_px(size.width);
        let h = unscale_px(size.height);
        let backdrop = self.dialog_tint(false, 0x000000ca);
        if menu == Menu::Group(GroupMenu::Choose) {
            return overlay
                .bg(backdrop)
                .items_center()
                .justify_center()
                .child(self.group_chooser(window, cx));
        }
        if let Some(branch) = self.default_ref_warning() {
            return overlay
                .bg(backdrop)
                .when(w >= 640., |s| s.p(px(12.)))
                .justify_center()
                .items_center()
                .child(self.default_ref_view(branch, window, cx));
        }
        if let Menu::Transfer(_) = menu {
            return overlay
                .bg(backdrop)
                .items_center()
                .justify_center()
                .child(self.transfer_dialog(window, cx));
        }
        if let Menu::Move(id) = menu {
            return overlay
                .bg(backdrop)
                .items_center()
                .justify_center()
                .child(self.move_thread_dialog(id, window, cx));
        }
        if matches!(menu, Menu::Field(Field::Wake(_))) {
            return overlay
                .bg(backdrop)
                .items_center()
                .justify_center()
                .child(self.custom_snooze_dialog(window, cx));
        }
        let (results_menu, items) = match menu {
            Menu::Contents => (menu, Vec::new()),
            Menu::AddProject | Menu::ProjectHosts | Menu::PaletteThread(..) => {
                self.submenu_results(menu, cx)
            }
            _ => (menu, self.items(cx)),
        };
        let menu = if menu == Menu::NewThread
            && items
                .first()
                .is_some_and(|item| item.icon != "project-target")
        {
            Menu::Palette
        } else {
            menu
        };
        if matches!(menu, Menu::DraftHost | Menu::DraftWorkspace) {
            let host = menu == Menu::DraftHost;
            let b = if host {
                self.host_bounds.get()
            } else {
                self.workspace_bounds.get()
            };
            let selected = self.draft_selection(menu, cx);
            let height = px(38.
                + items.len() as f32 * 29.
                + if !host && items.iter().any(|item| !item.hint.is_empty()) {
                    17.
                } else {
                    0.
                });
            let width = if host {
                let longest = items
                    .iter()
                    .map(|item| item.title.chars().count())
                    .max()
                    .unwrap_or_default();
                px((64. + longest as f32 * 7.).clamp(164., 320.)).min(size.width - px(32.))
            } else if items.len() > 2 {
                px(336.).min(size.width - px(32.))
            } else {
                px(160.)
            };
            // The compact workspace control opens upward, including when
            // the window is wide but a docked panel narrows the composer.
            let compact = !host && self.composer_bounds.get().size.width < px(576.);
            let above = b.top() - height - px(4.);
            let below = b.bottom() + px(4.);
            let top = if (compact && above >= px(6.)) || below + height > size.height - px(6.) {
                above
            } else {
                below
            };
            let mut panel = col()
                .id("draft-workspace-picker")
                .absolute()
                .top(top.max(px(6.)))
                .left(
                    b.left()
                        .max(px(6.))
                        .min((size.width - width - px(6.)).max(px(6.))),
                )
                .w(width)
                .p(px(4.))
                .rounded(px(8.))
                .bg(self.dropdown_glass(self.surface()))
                .shadow_lg()
                .occlude()
                .border_1()
                .border_color(self.fg().opacity(0.12))
                .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                .on_click(|_, _, cx| cx.stop_propagation())
                .child(
                    row()
                        .h(px(28.))
                        .px(px(8.))
                        .text_size(px(12.))
                        .text_color(self.dim())
                        .child(if host { "Run on" } else { "Workspace" }),
                );
            for (idx, item) in items.into_iter().enumerate() {
                panel = panel.child(
                    self.button(format!("workspace-option-{idx}"), item.action, cx)
                        .h(px(if item.hint.is_empty() { 29. } else { 46. }))
                        .px(px(8.))
                        .justify_start()
                        .gap(px(6.))
                        .rounded(px(4.))
                        .font_weight(FontWeight::NORMAL)
                        .when(selected == idx, |s| s.bg(self.fg().opacity(0.08)))
                        .when(
                            self.menu_navigated && self.cursor == idx && selected != idx,
                            |s| s.bg(self.over()),
                        )
                        .on_mouse_move(cx.listener(move |this, _, _, cx| {
                            if this.cursor != idx || !this.menu_navigated {
                                this.cursor = idx;
                                this.menu_navigated = true;
                                cx.notify();
                            }
                        }))
                        .child(
                            icon(item.icon)
                                .size(px(12.))
                                .text_color(self.dim().opacity(0.8))
                                .when(!item.hint.is_empty(), |s| s.mb(px(17.))),
                        )
                        .child(
                            col()
                                .flex_1()
                                .min_w_0()
                                .child(div().truncate().child(item.title))
                                .when(!item.hint.is_empty(), |s| {
                                    s.child(
                                        small()
                                            .min_w_0()
                                            .truncate()
                                            .text_color(self.dim())
                                            .child(item.hint),
                                    )
                                }),
                        ),
                );
            }
            return overlay
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|this, _, w, cx| this.act(Act::Dismiss, w, cx)),
                )
                .child(panel);
        }
        if menu == Menu::Branches
            && let Some(t) = self.current()
            && t.unsent
            && self.branch_bounds.get().size.width > px(0.)
        {
            let selected = self.draft_branch(t);
            let filtering = !self.query.read(cx).value().is_empty();
            let b = self.branch_bounds.get();
            let width = 320f32.min(w - 16.);
            let list_height = if items.is_empty() {
                36.
            } else {
                items.len() as f32 * 28.
            };
            let height = (list_height
                + if self.draft_worktree_plan(t).is_some() {
                    102.
                } else {
                    68.
                })
            .min(if self.draft_worktree_plan(t).is_some() {
                302.
            } else {
                266.
            })
            .min(h - 16.);
            let left = (unscale_px(b.right()) - width).clamp(8., (w - width - 8.).max(8.));
            let mut refs = col()
                .id("worktree-refs")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&self.menu_scroll)
                .px(px(8.))
                .pt(px(if items.is_empty() { 6. } else { 13. }))
                .pb(px(11.))
                .when(items.is_empty(), |s| {
                    s.child(
                        row()
                            .h(px(28.))
                            .justify_center()
                            .text_size(px(14.))
                            .text_color(self.dim())
                            .child("No refs found."),
                    )
                });
            for (idx, item) in items.into_iter().enumerate() {
                let focused = self.cursor == idx && (self.menu_navigated || filtering);
                let is_selected = item.icon == "git-branch" && item.title == selected;
                let mut entry = self.button_base(format!("worktree-ref-{idx}"), item.action, cx);
                if item.icon == "git-branch" {
                    entry = self.with_branch_copy(entry, item.title.clone(), cx);
                }
                refs = refs.child(
                    entry
                        .font_weight(FontWeight::NORMAL)
                        .flex_none()
                        .h(px(28.))
                        .px(px(8.))
                        .justify_start()
                        .rounded(px(4.))
                        .when(!focused && is_selected, |s| s.bg(self.fg().opacity(0.065)))
                        .when(focused, |s| {
                            s.bg(if self.state.options.light {
                                self.over()
                            } else {
                                rgb(0x262626)
                            })
                        })
                        .on_mouse_move(cx.listener(move |this, _, _, cx| {
                            if this.cursor != idx || !this.menu_navigated {
                                this.menu_navigated = true;
                                this.cursor = idx;
                                cx.notify();
                            }
                        }))
                        .child(branch_label(item.title))
                        .child(
                            small()
                                .flex_none()
                                .text_size(px(11.))
                                .ml(px(4.))
                                .text_color(self.dim().opacity(0.45))
                                .child(item.hint),
                        ),
                );
            }
            let top = (b.top() - px(height + 4.)).max(px(8.));
            let background = self
                .backdrop
                .picker_region(
                    left,
                    unscale_px(top),
                    w,
                    h,
                    self.picker_tint(self.surface()),
                )
                .map(|layer| layer.rounded(px(8.)));
            let panel = col()
                .id("start-ref-picker")
                .absolute()
                .w(px(width))
                .h(px(height))
                .top(top)
                .left(px(left))
                .rounded(px(9.))
                .border_1()
                .border_color(self.fg().opacity(0.12))
                .shadow_lg()
                .bg(self.dropdown_glass(self.surface()))
                .children(background)
                .occlude()
                .on_click(|_, _, cx| cx.stop_propagation())
                .child(
                    row()
                        .mx(px(12.))
                        .flex_none()
                        .h(px(42.))
                        .pt(px(4.))
                        .border_b_1()
                        .border_color(if self.query.read(cx).focus_handle(cx).is_focused(window) {
                            self.scheme_color("accent", rgb(0x3265f5))
                        } else {
                            self.edge()
                        })
                        .child(
                            icon("search")
                                .size(px(14.))
                                .mr(px(-6.))
                                .text_color(self.dim().opacity(0.66)),
                        )
                        .child(
                            self.editable_input(&self.query, cx)
                                .aria_label("Search refs")
                                .appearance(false)
                                .bordered(false)
                                .flex_1(),
                        ),
                )
                .child(refs)
                .when_some(self.draft_worktree_plan(t), |s, plan| {
                    s.child(self.start_ref_toggle(plan.from_remote, cx))
                });
            return overlay.child(panel);
        }
        if menu == Menu::Attachments {
            let bounds = self
                .side_menu_bounds(menu)
                .unwrap_or_else(|| self.composer_bounds.get());
            let light = self.state.options.light;
            let phone = w < 640.;
            let row_height = if phone { 32. } else { 28. };
            let height = 10. + items.len() as f32 * row_height;
            let left = (unscale_px(bounds.left()) + 8.).clamp(5., w - 165.);
            let bottom = unscale_px(bounds.bottom());
            let below = bottom - 6.;
            let top = if below + height + 5. <= h {
                below
            } else {
                bottom - height - if phone { 46. } else { 42. }
            }
            .max(5.);
            let mut popup = col()
                .absolute()
                .left(px(left))
                .top(px(top))
                .w(px(160.))
                .p(px(4.))
                .border_1()
                .border_color(if light { self.edge() } else { rgb(0x292929) })
                .bg(if light {
                    self.bg()
                } else {
                    self.scheme_color("surface", rgb(0x101010))
                })
                .rounded(px(8.))
                .shadow_lg()
                .occlude()
                .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation());
            for (index, item) in items.into_iter().enumerate() {
                popup = popup.child(
                    self.button_base(format!("attach-{index}"), item.action, cx)
                        .justify_start()
                        .font_weight(FontWeight::NORMAL)
                        .h(px(row_height))
                        .text_size(px(if phone { 16. } else { 14. }))
                        .px(px(6.))
                        .gap(px(6.))
                        .rounded(px(4.))
                        .when(self.cursor == index, |s| s.bg(self.over()))
                        .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                            if !*hovered
                                && this.menu == Some(Menu::Attachments)
                                && this.cursor == index
                            {
                                this.cursor = usize::MAX;
                                cx.notify();
                            }
                        }))
                        .on_mouse_move(cx.listener(move |this, _, _, cx| {
                            if this.cursor != index {
                                this.cursor = index;
                                cx.notify();
                            }
                        }))
                        .child(icon(item.icon).size(px(if phone { 18. } else { 16. })))
                        .child(item.title),
                );
            }
            return overlay
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|this, _, w, cx| this.act(Act::Dismiss, w, cx)),
                )
                .child(popup);
        }
        if menu == Menu::Permissions || menu == Menu::Models || menu == Menu::Effort {
            // Settings pickers are non-modal. Their surface handles outside
            // mouse downs so the same click can navigate to another page.
            if self.non_modal_model_picker(menu) {
                return col()
                    .id("settings-model-overlay")
                    .absolute()
                    .inset_0()
                    // Outside clicks pass through, but the catalog is the
                    // only scrollable area until the picker closes.
                    .on_scroll(|_, _, cx| cx.stop_propagation())
                    .child(self.picker(menu, items, w, h, cx));
            }
            return overlay.child(self.picker(menu, items, w, h, cx));
        }
        if matches!(menu, Menu::Field(Field::CommitChanges | Field::Pr)) {
            return overlay
                .bg(backdrop)
                .when(w >= 640., |s| s.p(px(12.)).justify_center())
                .when(w < 640., |s| s.pt(px(48.)).justify_end())
                .items_center()
                .child(self.change_dialog(window, cx));
        }
        if menu == Menu::Field(Field::Worktree) {
            return overlay
                .bg(backdrop)
                .p(px(12.))
                .justify_center()
                .items_center()
                .child(self.worktree_dialog(cx));
        }
        if let Menu::Field(Field::LinkPull(id)) = menu {
            return overlay
                .bg(backdrop)
                .p(px(12.))
                .justify_center()
                .items_center()
                .child(self.link_dialog(id, cx));
        }
        if let Menu::Pull(_, _) = menu {
            let mut popup = col()
                .id("pull-menu")
                .absolute()
                .w(px(166.))
                .p(px(4.))
                .rounded(px(8.))
                .bg(self.dropdown_glass(self.surface()))
                .border_1()
                .border_color(self.over())
                .left(px(
                    unscale_px(self.menu_anchor.x).clamp(6., (w - 172.).max(6.))
                ))
                .top(px(
                    unscale_px(self.menu_anchor.y).clamp(6., (h - 102.).max(6.))
                ))
                .shadow_lg()
                .occlude()
                .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                .on_click(|_, _, cx| cx.stop_propagation());
            for (i, item) in items.into_iter().enumerate() {
                popup = popup.child(
                    self.button(format!("pull-{i}"), item.action, cx)
                        .justify_start()
                        .when(self.menu_navigated && self.cursor == i, |s| {
                            s.bg(self.over())
                        })
                        .font_weight(FontWeight::NORMAL)
                        .px(px(6.))
                        .gap(px(6.))
                        .child(icon(item.icon).size(px(14.)))
                        .child(item.title),
                );
            }
            return overlay
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|this, _, w, cx| this.act(Act::Dismiss, w, cx)),
                )
                .child(popup);
        }
        let sidebar = menu == Menu::FilterProjects;
        if matches!(
            menu,
            Menu::Thread(_)
                | Menu::HostThread(..)
                | Menu::Folder(_)
                | Menu::Group(GroupMenu::Heading)
                | Menu::Title(_)
                | Menu::Header(_)
                | Menu::CopyThread(_)
                | Menu::Snooze(_)
                | Menu::AutoSettle(_)
        ) {
            return overlay
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|this, _, w, cx| this.act(Act::Dismiss, w, cx)),
                )
                .child(self.thread_menu(menu, items, w, h, window, cx));
        }
        let pop = sidebar
            || matches!(
                menu,
                Menu::Projects | Menu::Branches | Menu::Git | Menu::Scripts
            );
        let project_form = matches!(
            menu,
            Menu::AddProject
                | Menu::ProjectHosts
                | Menu::Field(Field::Create | Field::Project | Field::Clone(_))
        );
        let new_project = menu == Menu::Field(Field::Create);
        let command = matches!(menu, Menu::Palette | Menu::PaletteThread(..));
        let mut result = col()
            .id("menu")
            .flex_none()
            .max_w_full()
            .overflow_hidden()
            .occlude()
            .bg(if pop {
                self.dropdown_glass(self.surface())
            } else if (project_form || command) && self.state.options.light {
                self.glass(self.surface())
            } else {
                self.glass(self.bg())
            })
            .on_click(|_, _, cx| cx.stop_propagation());
        {
            result = result
                .rounded(px(if pop { 8. } else { 16. }))
                .border_1()
                .border_color(if pop { self.over() } else { self.edge() })
                .shadow_xl()
                .when(project_form || command, |s| {
                    // GPUI takes the Gaussian sigma, half the CSS blur radius.
                    let light = self.state.options.light;
                    s.shadow(vec![BoxShadow {
                        color: rgba(if light { 0x000000a6 } else { 0x000000e6 }).into(),
                        offset: point(px(0.), px(24.)),
                        blur_radius: px(if light { 32. } else { 36. }),
                        spread_radius: px(if light { -24. } else { -20. }),
                        inset: false,
                    }])
                });
        }
        let sub = !self.back_menu.is_empty();
        let project_search = matches!(menu, Menu::Files | Menu::Contents);
        let no_target = project_search && self.current().is_none();
        let narrow = w < 640.;
        let titlebar = if cfg!(target_os = "linux") { 60. } else { 16. };
        // The file list shares the command dialog's outer height and
        // position, even when its own scroll area can grow taller.
        let max_modal = 420.;
        let (y, bottom) = if narrow {
            let inset = (h * 0.04).max(16.);
            (inset.max(titlebar), inset)
        } else {
            (
                (h * 0.25)
                    .min(h * 0.9 - max_modal)
                    .max(h * 0.1)
                    .max(titlebar),
                h * 0.1,
            )
        };
        let height = (h - y - bottom).clamp(0., max_modal);
        let mut max_list = if pop {
            if sidebar {
                (h - 94. - 47.).clamp(0., 329.)
            } else {
                (h * 0.75 - 92.).clamp(0., 329.)
            }
        } else {
            (height - 91.).max(0.)
        };
        if pop {
            let (left, top, width) = if menu == Menu::Projects {
                let (bounds, limit) = self.draft_picker.placement(
                    &items,
                    self.current().is_some_and(|t| t.project.is_none()),
                    &self.menu_scroll,
                );
                max_list = limit;
                (
                    unscale_px(bounds.left()),
                    unscale_px(bounds.top()),
                    unscale_px(bounds.size.width),
                )
            } else {
                let mut left = unscale_px(self.menu_anchor.x);
                let mut top = unscale_px(self.menu_anchor.y);
                let mut above = false;
                let width = if sidebar {
                    let rail_width = if self.sidebar_drawer {
                        w - 12.
                    } else {
                        self.sidebar_space(window)
                    };
                    // Align with the project filter, then shift the menu
                    // inside the window when the drawer is narrow.
                    left = rail_width - 64.;
                    top = 94.;
                    if !self.sidebar_visible() || !self.other_hosts(cx).is_empty() {
                        max_list = (h - top - 51.).max(0.);
                    }
                    288_f32.min((w - 8.).max(0.))
                } else {
                    let bounds = self.branch_bounds.get();
                    if bounds.size.width > px(0.) {
                        left = unscale_px(bounds.origin.x);
                        top = unscale_px(bounds.bottom()) + 4.;
                        above = top > h * 0.52;
                        if above {
                            top = unscale_px(bounds.top()) - 4.;
                        }
                    }
                    288.
                };
                let row_size = if narrow && sidebar { 36. } else { 32. };
                let height = (items.len().max(1) as f32 * row_size + 10.).min(max_list) + 43.;
                let inset = if sidebar { 4. } else { 8. };
                let left = left.clamp(inset, (w - width - inset).max(inset));
                let top = (if above { top - height } else { top })
                    .clamp(inset, (h - height - inset).max(inset));
                (left, top, width)
            };
            result = result.absolute().left(px(left)).w(px(width)).top(px(top));
            if sidebar || menu == Menu::Projects {
                let surface = if self.state.options.light {
                    self.surface()
                } else {
                    self.scheme_color("surface", rgb(0x121212))
                };
                let backdrop =
                    self.backdrop
                        .picker_region(left, top, w, h, self.picker_tint(surface));
                result = result
                    .border_color(if self.state.options.light {
                        self.edge()
                    } else {
                        self.scheme_color("edge", rgb(0x272727))
                    })
                    .when_some(backdrop, |s, d| s.child(d));
            }
        } else {
            overlay = overlay.bg(backdrop).items_center().pt(px(y));
            result = result.w(px((w - 32.).clamp(0., 576.))).max_h(px(height));
        }
        let confirm = matches!(
            menu,
            Menu::ConfirmQuit { .. }
                | Menu::ConfirmReload(_)
                | Menu::ConfirmPush
                | Menu::ConfirmScript(_)
        );
        {
            let create = matches!(
                menu,
                Menu::Field(Field::Create | Field::Project | Field::Clone(_))
            );
            let project_selection = cfg!(target_os = "linux")
                && (project_form
                    || matches!(
                        menu,
                        Menu::NewThread | Menu::Projects | Menu::FilterProjects
                    ));
            let project_input_height = px(if pop {
                26.
            } else if narrow {
                38.
            } else {
                34.
            });
            let folder_editor =
                project_selection && matches!(menu, Menu::AddProject | Menu::Field(Field::Project));
            let mut search = row()
                .relative()
                .when(
                    command || matches!(menu, Menu::AddProject | Menu::Field(Field::Project)),
                    |s| s.capture_action(cx.listener(Self::paste_folder_path)),
                )
                .flex_none()
                .gap(px(2.))
                .h(px(if pop {
                    42.
                } else if narrow {
                    52.
                } else {
                    48.
                }))
                .when(narrow && !pop, |r| r.gap(px(8.)))
                .when(sidebar || menu == Menu::Projects, |s| s.pt(px(5.)))
                .when(pop, |r| {
                    r.mx(px(12.)).border_b_1().border_color(
                        if menu == Menu::Projects
                            && !self.query.read(cx).focus_handle(cx).is_focused(window)
                        {
                            self.edge()
                        } else {
                            self.scheme_color("accent", rgb(0x3265f5))
                        },
                    )
                })
                .when(!pop, |r| {
                    // The input already has 10 px of internal padding. Keep
                    // 9 px to the panel edge, plus room for the action.
                    r.pl(px(16.)).pr(if create {
                        self.folder_input_inset(menu) - px(1.)
                    } else if command || project_form {
                        px(9.)
                    } else if menu == Menu::Contents {
                        px(10.)
                    } else {
                        px(16.)
                    })
                });
            if !confirm {
                if sub && !pop {
                    search = search.child(
                        row()
                            .id("back-command")
                            .aria_label("Back")
                            .when(menu == Menu::NewThread, |s| {
                                s.track_focus(&self.area_focus.navigation["project-back"])
                                    .focus_visible(|s| {
                                        s.rounded(px(3.)).shadow(self.inset_focus_ring(1.))
                                    })
                            })
                            .when_some(
                                self.folders.controls.as_ref().filter(|_| {
                                    project_form || matches!(menu, Menu::PaletteThread(..))
                                }),
                                |s, buttons| {
                                    s.track_focus(&buttons.back).focus_visible(|s| {
                                        s.rounded(px(5.)).shadow(self.project_focus_outline())
                                    })
                                },
                            )
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, w, cx| {
                                cx.stop_propagation();
                                this.pop_palette(menu, false, w, cx);
                            }))
                            .size(px(16.))
                            .p_0()
                            .child(
                                icon("arrow-left")
                                    .when(project_form, |s| s.text_color(self.fg().opacity(0.8))),
                            ),
                    );
                } else if menu == Menu::Field(Field::Project) {
                    search = search.child(icon("folder-plus").size(px(16.)));
                } else {
                    search = search.child(
                        icon("search")
                            .size(px(16.))
                            .when(project_search, |s| {
                                s.relative().left(px(if narrow { 3. } else { 2. }))
                            })
                            .text_color(self.dim())
                            .when(menu == Menu::Projects, |s| s.opacity(0.64))
                            .when(no_target, |s| s.opacity(0.5)),
                    );
                }
            }
            result = result.child(
                search
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .when(command || project_form, |s| {
                                // GPUI leaves 10 px after a scrolling caret. Keep
                                // the folder field's last pixel available for text.
                                s.flex()
                                    .mr(px(if folder_editor { 9. } else { 10. }))
                                    .overflow_hidden()
                            })
                            .when(project_selection, |s| {
                                s.relative().flex().items_center().h(project_input_height)
                            })
                            .ml(px(if sidebar || menu == Menu::Projects {
                                -7.
                            } else if narrow && (project_form || command || project_search) {
                                -5.
                            } else {
                                -3.
                            }))
                            .child({
                                let input = self
                                    .editable_input(&self.query, cx)
                                    .appearance(false)
                                    .bordered(false)
                                    .when(narrow && !pop, |i| i.text_size(px(16.)))
                                    // The editor's line box is also its mouse target.
                                    // Include the entire painted selection.
                                    .when(project_selection, |i| {
                                        i.line_height(project_input_height)
                                    })
                                    .w_full()
                                    .disabled(confirm || no_target);
                                if folder_editor {
                                    Self::folder_editor(input.pr_0(), narrow)
                                } else {
                                    input
                                        .when(command || project_form, |i| {
                                            i.flex_1().mr(px(-9.)).pr_0()
                                        })
                                        .into_any_element()
                                }
                            })
                            .when(project_selection, |s| {
                                s.child(self.project_text_selection(narrow && !pop))
                            }),
                    )
                    .when(create, |r| {
                        r.child(
                            div()
                                .absolute()
                                .right(px(10.))
                                .top(px(12.))
                                .child(self.folder_header(menu, narrow, window, cx)),
                        )
                    })
                    .when(menu == Menu::Contents && !no_target, |r| {
                        // Leave the title bar clear when the dialog is near the top.
                        r.child(self.search_controls(narrow, y > titlebar + 15., cx))
                    }),
            );
        }
        if menu == Menu::Contents {
            return overlay.child(
                result
                    .h(px(420.))
                    .child(self.content_search_results(cx))
                    .child(self.menu_footer(menu, false, narrow, cx)),
            );
        }
        if menu == Menu::Files && items.is_empty() {
            return overlay.child(
                result
                    .child(self.file_search_empty(cx))
                    .child(self.menu_footer(menu, false, narrow, cx)),
            );
        }
        if matches!(menu, Menu::Field(Field::Project | Field::Clone(_))) {
            return overlay.child(
                result
                    .child(self.folder_results(menu, max_list, cx))
                    .child(self.menu_footer(menu, sub, narrow, cx)),
            );
        }
        if matches!(
            menu,
            Menu::NewThread | Menu::Projects | Menu::FilterProjects
        ) {
            let result = result.child(self.project_picker_rows(menu, items, max_list, narrow, cx));
            return overlay
                .child(result.when(!pop, |r| r.child(self.menu_footer(menu, true, narrow, cx))));
        }
        let menu = if matches!(
            menu,
            Menu::AddProject | Menu::ProjectHosts | Menu::PaletteThread(..)
        ) {
            results_menu
        } else {
            menu
        };
        let project_choices = new_project || matches!(menu, Menu::AddProject | Menu::ProjectHosts);
        let command = matches!(menu, Menu::Palette | Menu::PaletteThread(..));
        let file_group = if menu == Menu::Files {
            self.project_name(self.current().and_then(|t| t.project))
        } else {
            String::new()
        };
        let query = self.query.read(cx).value();
        let query_empty = query.is_empty();
        let palette_window = menu == Menu::Palette && !pop && !new_project && !items.is_empty();
        let mut palette_total_h = 16.0_f32;
        let mut palette_heights: Vec<f32> = Vec::new();
        if palette_window {
            palette_heights.reserve(items.len());
            let mut prev_group = "";
            for item in &items {
                let group = if item.thread_suggestion()
                    || matches!(item.action, Act::Theme(_) | Act::Appearance(_))
                {
                    "Suggestions"
                } else if item.hint.starts_with("Settings ·") {
                    "Settings"
                } else if matches!(item.action, Act::OpenMatch(_) | Act::HostMatch(..)) {
                    "In messages"
                } else if item.icon == "palette-project" {
                    "Projects"
                } else if item.icon == "palette-new" {
                    "Suggestions"
                } else if matches!(item.action, Act::Open(_) | Act::HostThread(..)) {
                    if query_empty {
                        "Recent Threads"
                    } else {
                        "Threads"
                    }
                } else if matches!(item.action, Act::New(None))
                    && item.icon == "message-square-dashed"
                    && item.title.starts_with("New thread in ")
                {
                    "Suggestions"
                } else {
                    "Actions"
                };
                let mut h = 0.0_f32;
                if group != prev_group && !group.is_empty() {
                    if !prev_group.is_empty() {
                        h += 6.0;
                    }
                    h += 28.0;
                }
                prev_group = group;
                let owner = item.palette_owner(self, cx);
                let project_target = owner.and_then(|o| o.palette_project_id(item)).is_some();
                let has_conversation =
                    !project_target && owner.is_some_and(|o| item.palette_thread(o).is_some());
                let metadata = has_conversation && item.palette_metadata();
                let description = project_target
                    || has_conversation
                    || (item.icon.is_empty() && !item.hint.is_empty());
                h += if metadata {
                    50.0
                } else if description {
                    48.0
                } else {
                    32.0
                };
                palette_total_h += h;
                palette_heights.push(h);
            }
        }
        let palette_layout = palette_window.then_some((max_list, palette_total_h));
        let palette_overflow = palette_layout.map(|(max_h, total_h)| total_h > max_h + 1.0);
        let mut list = col()
            .id("menu-results")
            .max_h(px(max_list))
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.menu_scroll)
            .p(px(if pop { 4. } else { 8. }))
            .when(menu == Menu::Files && cfg!(target_os = "linux"), |s| {
                s.line_height(px(40.))
            })
            .when(project_choices || command, |s| {
                s.track_focus(&self.area_focus.navigation["project-results"])
                    .focus_visible(|s| s.rounded(px(5.)).shadow(self.project_focus_outline()))
                    // X11 sends three lines per notch. Match the folder
                    // browser's 120 px wheel step without scaling the labels.
                    .when(cfg!(target_os = "linux"), |s| s.line_height(px(40.)))
                    .when(
                        palette_overflow
                            .unwrap_or_else(|| self.menu_scroll.max_offset().y > px(1.)),
                        |s| s.pr(px(14.)),
                    )
            });
        if items.is_empty() {
            list = if matches!(
                menu,
                Menu::Palette | Menu::PaletteThread(..) | Menu::AddProject | Menu::ProjectHosts
            ) {
                list.child(
                    row()
                        .h(px(84.))
                        .line_height(px(20.))
                        .justify_center()
                        .text_color(self.dim())
                        .child(if query.starts_with('>') {
                            "No matching actions."
                        } else if menu == Menu::Palette
                            && let Some(status) = self.palette_search.status()
                        {
                            status
                        } else {
                            "No matching commands, projects, or threads."
                        }),
                )
            } else {
                list.child(
                    muted_label(if menu == Menu::Scripts {
                        "No project actions in g3.json"
                    } else {
                        "No results"
                    })
                    .p(px(12.)),
                )
            };
        }
        let cull_palette = palette_window && items.len() > 20;
        let max_scroll = (palette_total_h - max_list).max(0.0);
        let raw_scroll_y = unscale_px(-self.menu_scroll.offset().y);
        let scroll_y = if raw_scroll_y.is_nan() {
            0.0
        } else {
            raw_scroll_y.clamp(0.0, max_scroll)
        };
        let win_top = (scroll_y - 240.0).max(0.0);
        let win_bot = scroll_y + max_list + 240.0;
        let auto_highlight = matches!(
            menu,
            Menu::Palette
                | Menu::PaletteThread(..)
                | Menu::Themes
                | Menu::Appearance
                | Menu::AddProject
                | Menu::ProjectHosts
        );
        let active_cursor = if auto_highlight {
            if items
                .get(self.cursor)
                .is_some_and(|item| !self.disabled_result(&item.action))
            {
                Some(self.cursor)
            } else {
                items
                    .iter()
                    .position(|item| !self.disabled_result(&item.action))
            }
        } else {
            None
        };
        let file_query = (menu == Menu::Files).then(|| search::file_match_query(&query));
        let mut cursor_y = 8.0_f32;
        let mut last = "";
        for (i, item) in items.into_iter().enumerate() {
            if new_project && i == 0 {
                // The destination preview stays above the scrolling options.
                // It has no click action, even though Enter submits the form.
                result = result.child(
                    row()
                        .flex_none()
                        .h(px(56.))
                        .pt(px(8.))
                        .px(px(16.))
                        .gap(px(8.))
                        .child(icon(item.icon).text_color(self.dim()).mb(px(16.)))
                        .child(
                            col()
                                .min_w_0()
                                .flex_1()
                                .child(
                                    div()
                                        .truncate()
                                        .line_height(px(20.))
                                        .child(broadcast::label(item.title, cx)),
                                )
                                .child(
                                    small()
                                        .truncate()
                                        .line_height(px(16.))
                                        .text_color(self.dim().opacity(0.85))
                                        .child(broadcast::label(item.hint, cx)),
                                ),
                        ),
                );
                continue;
            }
            let group = match menu {
                Menu::Palette
                    if item.thread_suggestion()
                        || matches!(item.action, Act::Theme(_) | Act::Appearance(_)) =>
                {
                    "Suggestions"
                }
                Menu::Palette if item.hint.starts_with("Settings ·") => "Settings",
                Menu::Palette if matches!(item.action, Act::OpenMatch(_) | Act::HostMatch(..)) => {
                    "In messages"
                }
                Menu::Palette if item.icon == "palette-project" => "Projects",
                Menu::Palette if item.icon == "palette-new" => "Suggestions",
                Menu::Palette if matches!(item.action, Act::Open(_) | Act::HostThread(..)) => {
                    if query_empty {
                        "Recent Threads"
                    } else {
                        "Threads"
                    }
                }
                Menu::Palette
                    if matches!(item.action, Act::New(None))
                        && item.icon == "message-square-dashed"
                        && item.title.starts_with("New thread in ") =>
                {
                    "Suggestions"
                }
                Menu::Palette => "Actions",
                Menu::Files => &file_group,
                Menu::AddProject => "Sources",
                Menu::ProjectHosts => "Environments",
                Menu::Field(Field::Create) if matches!(item.action, Act::HostAdd(_)) => {
                    "Environments"
                }
                Menu::Themes => "Change theme",
                Menu::Appearance => "Change appearance",
                Menu::PaletteThread(_, submenu) => submenu.label(),
                Menu::Field(Field::Create) if matches!(item.action, Act::TogglePublish) => {
                    "Options"
                }
                _ => "",
            };
            if cull_palette {
                let row_h = palette_heights[i];
                let row_top = cursor_y;
                let row_bot = cursor_y + row_h;
                cursor_y = row_bot;
                let wraps = item.title == "Triage an issue";
                if i > 0
                    && Some(i) != active_cursor
                    && i != self.cursor
                    && !wraps
                    && (row_bot < win_top || row_top > win_bot)
                {
                    last = group;
                    list = list.child(div().w_full().flex_none().h(px(row_h)));
                    continue;
                }
            }
            let mut entry = col()
                .w_full()
                .flex_none()
                .when(project_choices || command || menu == Menu::Files, |s| {
                    s.line_height(px(20.))
                });
            if group != last && !group.is_empty() {
                if !last.is_empty() && menu == Menu::Palette {
                    entry = entry.mt(px(6.));
                }
                entry = entry.child(
                    row()
                        .h(px(28.))
                        .px(px(8.))
                        .text_size(px(12.))
                        .text_color(self.dim())
                        .font_weight(weight())
                        .child(group.to_owned()),
                );
            }
            last = group;
            let host = item.palette_host();
            let Some(owner) = item.palette_owner(self, cx) else {
                continue;
            };
            let project_target = owner.palette_project_id(&item);
            let conversation = if project_target.is_none() && command {
                item.palette_thread(owner)
            } else {
                None
            };
            let copy_reference = matches!(item.action, Act::CopyReference);
            // The inline project, location and provider metadata occupies an
            // 18px line. Match hints and message snippets have a 16px line.
            let metadata = conversation.is_some() && item.palette_metadata();
            let environment = match item.action {
                Act::HostAdd(id) => Some(id),
                _ => None,
            };
            let publish = matches!(item.action, Act::TogglePublish);
            let wrap_description = publish && item.hint.contains([' ', '-', '/']);
            let inline = if matches!(menu, Menu::AddProject | Menu::ProjectHosts)
                || new_project && !wrap_description
            {
                Some(item.hint.as_str())
            } else if command {
                inline_hint(&item)
            } else {
                None
            };
            let has_inline = inline.is_some();
            let project_binding = self.palette_project_binding(&item);
            let plain_suggestion = command && item.icon.is_empty();
            let swatches = match item.action {
                Act::Theme(name) => settings::THEMES.iter().position(|&theme| name == theme),
                _ => None,
            };
            let description = project_target.is_some()
                || conversation.is_some()
                || plain_suggestion && !item.hint.is_empty()
                || wrap_description;
            let project = project_choices;
            let setup = menu == Menu::AddProject
                && matches!(item.action, Act::Settings("Source control & issues"));
            let nested = matches!(
                item.action,
                Act::Menu(Menu::Appearance | Menu::Themes | Menu::PaletteThread(..))
            ) || (menu == Menu::Field(Field::Create)
                && matches!(item.action, Act::Menu(Menu::AddProject)))
                || item.hint == "›";
            let label = if let Some(thread) = conversation {
                owner.palette_conversation(thread, &item, &query, cx)
            } else if let Some(needle) = &file_query {
                self.file_result_label(&item.title, &item.hint, needle)
            } else {
                let displayed = broadcast::label(item.title.clone(), cx);
                let title: AnyElement = if menu == Menu::Palette
                    && project_target.is_none()
                    && item.icon == "square-pen"
                    && item.title.starts_with("New thread in ")
                {
                    let len = displayed.len();
                    StyledText::new(displayed)
                        .with_highlights([(
                            "New thread in ".len()..len,
                            HighlightStyle {
                                font_weight: Some(FontWeight::SEMIBOLD),
                                ..Default::default()
                            },
                        )])
                        .into_any_element()
                } else {
                    displayed.into_any_element()
                };
                let mut label = if let Some(text) = inline {
                    row()
                        .gap(px(6.))
                        .min_w_0()
                        .flex_shrink(1.)
                        .child(div().min_w_0().truncate().child(title))
                        .child(
                            small()
                                .max_w(px(227.))
                                .min_w_0()
                                .truncate()
                                .text_color(self.dim().opacity(0.72))
                                .child(broadcast::label(text.to_owned(), cx)),
                        )
                } else {
                    col()
                        .min_w_0()
                        .flex_shrink(1.)
                        .when(wrap_description, |s| s.flex_1())
                        .when(setup, |s| s.opacity(0.60))
                        .child(div().truncate().child(title))
                };
                if description {
                    label = label.child(
                        small()
                            .flex()
                            .flex_row()
                            .gap(px(4.))
                            .items_center()
                            .min_w_0()
                            .when(project_target.is_some() && owner.client.remote, |r| {
                                r.child(icon(owner.machine_glyph()).size(px(12.)).flex_none())
                            })
                            .when(wrap_description, |s| {
                                s.whitespace_normal().line_height(px(16.))
                            })
                            .when(!wrap_description, |s| s.truncate())
                            .text_color(if project || menu == Menu::Palette {
                                self.dim().opacity(0.72)
                            } else {
                                self.dim()
                            })
                            .child(
                                div()
                                    .min_w_0()
                                    .when(!wrap_description, |s| s.truncate())
                                    .child(broadcast::label(item.hint.clone(), cx)),
                            ),
                    );
                }
                label
            };
            let disabled = self.disabled_result(&item.action);
            let highlighted = !disabled
                && if auto_highlight {
                    Some(i) == active_cursor
                } else {
                    i == self.cursor
                        && (i != 0 || pop || menu == Menu::Files || self.menu_navigated)
                };
            let mut choice = if matches!(item.action, Act::Copy(_)) {
                let copy_title = item.title.clone();
                let copy_action = item.action.clone();
                row()
                    .id(format!("choice-{i}"))
                    .cursor_pointer()
                    .flex_none()
                    .whitespace_nowrap()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.activate_item(&copy_title, copy_action.clone(), window, cx);
                    }))
            } else {
                self.button_base(format!("choice-{i}"), item.action, cx)
            }
            .justify_start()
            .w_full()
            .when(command, |s| s.font_weight(FontWeight::NORMAL))
            .gap(px(8.))
            .font_weight(FontWeight::NORMAL)
            .px(px(8.))
            .h(px(if metadata {
                50.
            } else if description {
                48.
            } else if environment.is_some() {
                36.
            } else {
                32.
            }))
            .when(disabled && !setup, |s| s.cursor_default().opacity(0.5))
            .when(wrap_description, |s| s.h_auto().min_h(px(48.)).py(px(6.)))
            .rounded(px(if pop { 4. } else { 8. }))
            .when(highlighted, |s| {
                s.bg(if pop {
                    self.over()
                } else if project || command {
                    self.project_form_selection()
                } else if self.state.options.light {
                    self.surface()
                } else {
                    self.over().opacity(0.40)
                })
            })
            .on_mouse_move(cx.listener(move |this, _, _, cx| {
                if !disabled && (this.cursor != i || !this.menu_navigated) {
                    this.menu_navigated = true;
                    this.cursor = i;
                    cx.notify();
                }
            }));
            if plain_suggestion {
                choice = choice.pl(px(16.));
            } else if let Some(id) = project_target {
                choice = choice.child(owner.project_badge_at(Some(id), 16.).mb(px(16.)));
            } else {
                choice = choice.child(
                    row()
                        .relative()
                        .flex_none()
                        .size(px(16.))
                        .when(setup, |s| s.opacity(0.60))
                        .when(description && !wrap_description, |s| {
                            s.mb(px(if metadata { 18. } else { 16. }))
                        })
                        .when(wrap_description, |s| s.self_start().mt(px(2.)))
                        .when(menu == Menu::Files, |r| {
                            r.child(panels::file_icon(
                                std::path::Path::new(&item.hint),
                                16.,
                                !self.state.options.light,
                            ))
                        })
                        .when(menu != Menu::Files, |r| {
                            r.child(icon(item.icon).text_color(self.dim()))
                        }),
                );
            }
            choice = choice
                .child(label)
                .when(!wrap_description && menu != Menu::Files, |s| {
                    s.child(spacer())
                });
            if let Some(id) = project_target {
                if owner.can_pin_project()
                    && (highlighted || self.cursor == i || owner.project_pinned(id))
                {
                    choice = choice.child(
                        self.picker_pin_button(host, owner, id, cx)
                            .id(("palette-pin", i)),
                    );
                } else {
                    choice = choice.child(div().size(px(24.)).flex_none());
                }
                if let Some(key) = project_binding {
                    choice = choice.child(shortcut_caps(&key).text_color(self.dim()));
                }
            }
            if let Some(thread) = conversation {
                if owner.client.remote {
                    choice = choice.child(
                        icon(owner.machine_glyph())
                            .size(px(12.))
                            .flex_none()
                            .text_color(self.dim()),
                    );
                }
                choice = choice.child(
                    small()
                        .flex_none()
                        .min_w(px(48.))
                        .text_right()
                        .text_color(self.dim().opacity(0.72))
                        .child(self.relative_time(thread.activity_at())),
                );
            }
            if let Some(id) = environment {
                if new_project && id == self.host_id {
                    choice = choice.child(icon("check").size(px(16.)).text_color(self.dim()));
                }
                let other = self.other_host(id, cx);
                let owner = other.as_ref().map_or(self, |v| v.read(cx));
                let pinned = owner.desktop_pinned(cx);
                if owner.can_pin_machine(cx) && (highlighted || pinned) {
                    choice = choice.child(self.palette_pin_button(
                        format!("pin-project-host-{id:?}"),
                        &item.title,
                        pinned,
                        cx,
                        move |this, cx| this.toggle_project_host_pin(id, cx),
                    ));
                }
            }
            if setup {
                let setup_button = row()
                    .id("setup-project-source")
                    .aria_label("Setup Required")
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, window, cx| {
                        cx.stop_propagation();
                        this.act(Act::Settings("Source control & issues"), window, cx);
                    }))
                    .h(px(20.))
                    .rounded(px(4.))
                    .px(px(5.))
                    .text_size(px(11.))
                    .font_weight(weight())
                    .text_color(rgb(0xb48300))
                    .bg(rgba(0xc9870020))
                    .border_1()
                    .border_color(rgba(0xc9870055))
                    .child("Setup Required");
                choice = choice.cursor_default().child(self.with_hint(
                    setup_button,
                    "setup-project-source-hint",
                    "Open Settings → Source control & issues to configure GitHub.".into(),
                    false,
                    cx,
                ));
            }
            if publish {
                choice = choice.child(self.checkbox_mark(self.publishes(), false, narrow));
            }
            if !description
                && menu != Menu::Files
                && !has_inline
                && !item.hint.is_empty()
                && item.hint != "›"
                && !(command && item.hint == "Unassigned")
            {
                if command
                    && (item.hint.contains('+')
                        || matches!(item.hint.as_str(), "Esc" | "Enter" | "Tab")
                        || item
                            .hint
                            .strip_prefix('F')
                            .is_some_and(|s| s.parse::<u8>().is_ok()))
                {
                    choice = choice.child(shortcut_caps(&item.hint).text_color(self.dim()));
                } else {
                    choice = choice.child(
                        small()
                            .font_weight(if item.hint == "Current" {
                                FontWeight::NORMAL
                            } else {
                                weight()
                            })
                            .text_color(if item.hint == "Current" {
                                self.dim().opacity(0.72)
                            } else {
                                self.dim()
                            })
                            .max_w(px(210.))
                            .when(command, |s| s.flex_none())
                            .truncate()
                            .child(item.hint),
                    );
                }
            }
            if let Some(theme) = swatches {
                choice =
                    choice.child(row().gap(px(4.)).children(
                        [true, false].map(|light| {
                            img(settings::theme_orb(theme, light, true)).size(px(12.))
                        }),
                    ));
            }
            if copy_reference && !self.binding("chat.copy").is_empty() {
                choice =
                    choice.child(shortcut_caps(self.binding("chat.copy")).text_color(self.dim()));
            }
            if nested {
                choice = choice.child(icon("chevron-right").size(px(14.)));
            }
            list = list.child(
                entry.child(choice.when(disabled && !setup, |s| s.opacity(0.64).cursor_default())),
            );
        }
        if menu == Menu::Files {
            return overlay.child(
                result
                    .child(self.file_search_results(list, window, cx))
                    .child(self.menu_footer(menu, sub, narrow, cx)),
            );
        }
        result = result.child(self.menu_results_with_layout(
            list,
            matches!(
                menu,
                Menu::Palette
                    | Menu::PaletteThread(..)
                    | Menu::AddProject
                    | Menu::ProjectHosts
                    | Menu::Field(Field::Create)
            ),
            palette_layout,
            cx,
        ));
        if !pop {
            result = result.child(self.menu_footer(menu, sub, narrow, cx));
        }
        overlay.child(result)
    }

    pub(super) fn menu_results(&self, list: Stateful<Div>, fades: bool, cx: &Context<Self>) -> Div {
        self.menu_results_with_layout(list, fades, None, cx)
    }

    fn menu_results_with_layout(
        &self,
        list: Stateful<Div>,
        fades: bool,
        known_layout: Option<(f32, f32)>,
        cx: &Context<Self>,
    ) -> Div {
        self.scroll_results_with_layout(
            list.on_scroll(cx.listener(|_, _, _, cx| cx.notify())),
            &self.menu_scroll,
            fades,
            known_layout,
        )
    }

    pub(super) fn scroll_results(
        &self,
        list: impl IntoElement,
        handle: &ScrollHandle,
        fades: bool,
    ) -> Div {
        self.scroll_results_with_layout(list, handle, fades, None)
    }

    fn scroll_results_with_layout(
        &self,
        list: impl IntoElement,
        handle: &ScrollHandle,
        fades: bool,
        known_layout: Option<(f32, f32)>,
    ) -> Div {
        // Measure after layout. During render the scroll handle may still
        // describe the previous query, or be empty on the first frame.
        let scroll = handle.clone();
        let background = self.bg();
        let command = matches!(
            self.menu,
            Some(
                Menu::Palette
                    | Menu::PaletteThread(..)
                    | Menu::NewThread
                    | Menu::AddProject
                    | Menu::ProjectHosts
                    | Menu::Field(Field::Create | Field::Project)
            )
        );
        let (overflow, viewport, content) = if let Some((max_h, total_h)) = known_layout {
            let vp = px(max_h.min(total_h));
            let ct = px(total_h);
            (total_h > max_h + 1., vp, ct)
        } else {
            let vp = scroll.bounds().size.height;
            let end = scroll.max_offset().y;
            (end > px(1.), vp, vp + end)
        };
        let check_metrics = command && known_layout.is_none();
        div()
            .relative()
            .min_h_0()
            .when(command, |s| s.flex().flex_col())
            .child(list)
            .when(fades, |s| {
                s.child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, _, window, _| {
                            let y = -scroll.offset().y;
                            let end = scroll.max_offset().y;
                            if overflow != (end > px(1.))
                                || check_metrics
                                    && (viewport != scroll.bounds().size.height
                                        || content != viewport + end)
                            {
                                window.on_next_frame(|_, cx| {
                                    settings::Desktop::notify_foreground(cx);
                                });
                            }
                            let height = px(24.).min(bounds.size.height);
                            for (show, top, angle) in [
                                (y > px(1.), bounds.top(), 0.),
                                (y + px(1.) < end, bounds.bottom() - height, 180.),
                            ] {
                                if show {
                                    window.paint_quad(fill(
                                        Bounds::new(
                                            point(bounds.left(), top),
                                            size(bounds.size.width, height),
                                        ),
                                        linear_gradient(
                                            angle,
                                            linear_color_stop(background.opacity(0.), 0.),
                                            linear_color_stop(background, 1.),
                                        ),
                                    ));
                                }
                            }
                        },
                    )
                    .absolute()
                    .inset_0()
                    .right(px(8.)),
                )
            })
            .when(fades && overflow, |s| {
                let mut bar = settings::settings_scrollbar(handle);
                let light_picker = self.state.options.light
                    && matches!(
                        self.menu,
                        Some(
                            Menu::AddProject
                                | Menu::ProjectHosts
                                | Menu::Field(Field::Create | Field::Project)
                        )
                    );
                let mut minimum = px(17.);
                if command {
                    // The track is inset by 8 px at each end. Retain the
                    // actual scroll range and visible fraction on that track.
                    let track = (viewport - px(16.)).max(px(0.));
                    if content > px(0.) {
                        minimum = minimum.max(track * (viewport / content));
                    }
                    let scroll_end = if known_layout.is_some() {
                        (content - viewport).max(px(0.))
                    } else {
                        handle.max_offset().y
                    };
                    bar = bar.scroll_size(size(handle.bounds().size.width, track + scroll_end));
                }
                s.child(
                    div()
                        .absolute()
                        .top(px(8.))
                        .bottom(px(8.))
                        .right_0()
                        .w(px(6.))
                        .child(
                            bar.styles(|s| {
                                s.thumb(|t| {
                                    let thumb = t.min_length(minimum);
                                    if command && self.state.options.light {
                                        thumb.bg(rgba(0x8888884d))
                                    } else {
                                        thumb
                                    }
                                })
                                .thumb_hover(|t| t.min_length(minimum))
                                .thumb_active(|t| t.min_length(minimum))
                                .when(light_picker, |s| {
                                    s.thumb_hover(|t| t.bg(rgba(0x88888888)))
                                        .thumb_active(|t| t.bg(rgba(0x88888888)))
                                })
                            })
                            .viewport_from_layout(),
                        ),
                )
            })
            .when(!fades, |s| s.child(settings::settings_scrollbar(handle)))
    }

    fn menu_footer(&self, menu: Menu, sub: bool, narrow: bool, cx: &Context<Self>) -> Div {
        let folder = menu == Menu::Field(Field::Project);
        let chooser = folder && !self.client.remote;
        // Wrap shortcut groups as units so the key and its label stay together.
        let group = || row().gap(px(4.)).h(px(20.)).flex_none().whitespace_nowrap();
        let shortcut =
            |key, text: &'static str| group().child(keycap(key).text_color(self.fg())).child(text);
        let controls = row()
            .min_w_0()
            .flex_wrap()
            .gap_x(px(12.))
            .gap_y(px(6.))
            .child(
                group()
                    .child(keycap("↑"))
                    .child(keycap("↓"))
                    .child("Navigate"),
            )
            .when(!folder || self.folder_select_hint(), |r| {
                r.child(shortcut(
                    "Enter",
                    match menu {
                        Menu::Field(Field::Create) if self.cursor == 0 => "Create",
                        Menu::Field(Field::Create)
                            if matches!(
                                self.items(cx).get(self.cursor).map(|i| &i.action),
                                Some(Act::TogglePublish)
                            ) =>
                        {
                            "Toggle"
                        }
                        Menu::Field(Field::Clone(false)) => "Continue",
                        Menu::Field(Field::Clone(true)) => "Lookup",
                        Menu::Files | Menu::Contents => "Open file",
                        _ => "Select",
                    },
                ))
            })
            .when(sub, |r| r.child(shortcut("Backspace", "Back")))
            .child(shortcut(
                "Esc",
                if sub || matches!(menu, Menu::Files | Menu::Contents) {
                    "Back"
                } else {
                    "Close"
                },
            ));
        row()
            .when(narrow, |s| s.flex_col().items_start())
            .justify_between()
            .w_full()
            .px(px(16.))
            .py(px(10.))
            .gap(px(8.))
            .flex_none()
            .border_t_1()
            .border_color(self.edge())
            .bg(if self.state.options.light {
                if matches!(
                    menu,
                    Menu::Palette
                        | Menu::PaletteThread(..)
                        | Menu::AddProject
                        | Menu::ProjectHosts
                        | Menu::Field(Field::Create | Field::Project | Field::Clone(_))
                ) {
                    self.scheme_color("surface", rgba(0xe4e4e733))
                } else {
                    self.surface()
                }
            } else {
                rgb(0x070707)
            })
            .text_color(self.dim())
            .font_weight(weight())
            .when(folder, |r| {
                r.when_some(self.folders.footer_focus.as_ref(), |s, focus| {
                    s.track_focus(focus)
                })
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| {
                        this.focus_folder_footer(window, cx);
                    }),
                )
            })
            .child(controls)
            .when(chooser, |r| {
                r.child(
                    self.button_base("open-in-files", Act::Browse(true), cx)
                        .when_some(self.folders.controls.as_ref(), |s, buttons| {
                            s.track_focus(&buttons.chooser)
                                .focus_visible(|s| s.shadow(self.inset_focus_ring(2.)))
                        })
                        .hover(|s| s.text_color(self.fg()).bg(self.fg().opacity(0.035)))
                        .h(px(if narrow { 18. } else { 24. }))
                        .text_size(px(12.))
                        .child(if cfg!(target_os = "macos") {
                            "Open in Finder"
                        } else {
                            "Open in Files"
                        }),
                )
            })
    }
}
