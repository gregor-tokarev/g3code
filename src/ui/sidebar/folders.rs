//! Project folders have their own order and pagination. Keep the displayed list
//! and keyboard traversal on the same page, including a selected older thread.
use super::*;

const PREVIEW: usize = 6;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(in crate::ui) struct Folder {
    pub host: Option<EntityId>,
    pub project: Option<Id>,
    pub scope: Id,
}

impl Folder {
    pub fn id(self) -> Id {
        self.project.unwrap_or_default()
    }

    fn key(self) -> String {
        format!(
            "folder-all-{}-{}",
            self.host.map_or(0, |id| id.as_u64()),
            self.id()
        )
    }

    pub(super) fn expanded(self, ws: &Workspace) -> bool {
        ws.device_sidebar.project_expanded(self.scope)
    }

    pub(in crate::ui) fn start(self, owner: &Workspace) -> Act {
        let project = owner
            .current()
            .and_then(|t| t.project)
            .filter(|id| Some(owner.project_group_id(*id)) == self.project)
            .or(self.project);
        self.host
            .map_or(Act::New(project), |host| Act::HostProject(host, project))
    }
}

pub(super) struct ProjectFolder<'a> {
    pub key: Folder,
    pub owner: &'a Workspace,
    pub pinned: bool,
    pub shown: Vec<Card<'a>>,
    hidden: Vec<Card<'a>>,
    show_less: bool,
}

impl ProjectFolder<'_> {
    fn hidden_status(&self) -> Option<Rgba> {
        self.hidden
            .iter()
            .filter_map(|card| {
                let owner = card.owner;
                let thread = card.thread;
                if owner.questions.contains_key(&thread.id) {
                    Some(0)
                } else if thread.last_error == Some(true) && !thread.has_live_provider() {
                    Some(1)
                } else if thread.has_live_provider() || owner.setting_up.contains_key(&thread.id) {
                    Some(2)
                } else if owner.thread_unread(thread) {
                    Some(3)
                } else {
                    None
                }
            })
            .min()
            .map(|index| rgb([0xffb900, 0xfb414a, 0x51a2ff, 0x05bf72][index]))
    }
}

impl Workspace {
    pub(in crate::ui) fn folder_menu_items(
        &self,
        key: Folder,
        cx: &App,
        mut add: impl FnMut(&'static str, &str, &str, Act),
    ) {
        let host = key.host.and_then(|host| self.other_host(host, cx));
        if key.host.is_some() && host.is_none() {
            return;
        }
        let owner = host.as_ref().map_or(self, |view| view.read(cx));
        let path = if let Some(id) = key.project {
            owner
                .state
                .projects
                .iter()
                .find(|p| p.id == id)
                .map(|p| &p.path)
        } else {
            owner.state.scratch_workspace_root.as_ref()
        };
        add("", "New thread", "", key.start(owner));
        if let Some(path) = path {
            add(
                "",
                "Copy path",
                "",
                Act::Copy(path.to_string_lossy().into_owned()),
            );
        }
        if owner.can_pin_project() {
            let pinned = owner.project_pinned(key.id());
            add(
                if pinned { "pin-off" } else { "pin" },
                if pinned {
                    "Unpin project"
                } else {
                    "Pin project"
                },
                "",
                Act::PinProject(key.id()),
            );
        }
        add(
            "settings",
            "Project settings",
            "",
            Act::ProjectSettings(Some(key.id())),
        );
    }

    pub(super) fn project_folders<'a>(
        &'a self,
        threads: &[Card<'a>],
        others: &[(EntityId, &'a Workspace)],
    ) -> Vec<ProjectFolder<'a>> {
        let mut folders = Vec::<ProjectFolder>::new();
        let mut by_key = HashMap::<Id, usize>::new();
        let mut add = |host, owner: &'a Workspace, id: Id, card: Option<Card<'a>>| {
            let scope = owner.scope_key(id);
            let key = Folder {
                host,
                project: (!id.is_nil()).then_some(id),
                scope,
            };
            let slot = *by_key.entry(scope).or_insert_with(|| {
                folders.push(ProjectFolder {
                    key,
                    owner,
                    pinned: false,
                    shown: vec![],
                    hidden: vec![],
                    show_less: false,
                });
                folders.len() - 1
            });
            let folder = &mut folders[slot];
            if let Some(card) = card {
                folder.shown.push(card);
            } else if owner.project_pinned(id) && !folder.pinned {
                folder.pinned = true;
                folder.key = key;
                folder.owner = owner;
            }
        };
        for (project, owner, _) in self.sidebar_projects(others) {
            if self.project_filter.is_empty() || self.project_filter.contains(&project.key) {
                add(project.host, owner, project.id, None);
            }
        }
        for &card in threads {
            let id = card
                .owner
                .project_group_id(card.thread.project.unwrap_or_default());
            add(card.host, card.owner, id, Some(card));
        }
        folders.retain(|f| !f.shown.is_empty() || !self.project_filter.is_empty() || f.pinned);
        for folder in &mut folders {
            let expanded = folder.key.expanded(self);
            let limit = if expanded { PREVIEW } else { 0 };
            if folder.shown.len() <= limit {
                continue;
            }
            if expanded && self.folded.contains(&folder.key.key()) {
                folder.show_less = folder.shown[limit..].iter().any(|c| !c.selected());
            } else {
                for card in folder.shown.split_off(limit) {
                    if card.selected() {
                        folder.shown.push(card);
                    } else {
                        folder.hidden.push(card);
                    }
                }
            }
        }
        folders
    }

    pub(super) fn toggle_folder_preview(&mut self, folder: Folder, cx: &mut Context<Self>) {
        let key = folder.key();
        if !self.folded.remove(&key) {
            self.folded.insert(key);
        }
        cx.notify();
    }

    pub(super) fn project_folder_heading(
        &self,
        folder: &ProjectFolder<'_>,
        ctx: &SidebarRenderCtx<'_>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let key = folder.key;
        let expanded = key.expanded(self);
        let id = key.id();
        let name = broadcast::label(
            folder
                .owner
                .group_label_on(
                    id,
                    self.search_hosts(cx)
                        .into_iter()
                        .filter(|o| o.sidebar_visible()),
                )
                .to_owned(),
            cx,
        );
        let element = format!("folder-{}-{id}", folder.owner.host_id.as_u64());
        let hint = format!("New thread in {name}");
        let hover = ctx.hover;
        let dropping = self
            .dragging_thread()
            .is_some_and(|d| d.folder_target() == Some(key));
        let accent = self.scheme_color("accent", rgb(0x346bf1));
        let active = self.menu == Some(Menu::Folder(key));
        row()
            .id(element.clone())
            .group("folder-heading")
            .relative()
            .w_full()
            .h(px(32.))
            .flex_none()
            .px(px(10.))
            .gap(px(10.))
            .rounded(px(6.))
            .text_color(ctx.fg.opacity(0.9))
            .cursor_pointer()
            .when(self.project_order() == "Manual", |s| s.cursor_grab())
            .hover(move |s| s.bg(hover))
            .focus_visible(|s| s.shadow(self.inset_focus_ring(0.)))
            .when(active || dropping, |s| s.bg(hover))
            .when(dropping, |s| s.border_1().border_color(accent.opacity(0.7)))
            .aria_label(name.clone())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event, _, cx| this.press_folder(key, event, cx)),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.toggle_project_folder(key, cx);
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.act(Act::Menu(Menu::Folder(key)), window, cx);
                }),
            )
            .on_mouse_up(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .child(folder.owner.project_badge_at(key.project, 16.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_weight(weight())
                    .child(name),
            )
            .when(folder.pinned, |s| {
                s.child(icon("pin").size(px(12.)).text_color(ctx.dim))
            })
            .when_some(folder.hidden_status(), |s, color| {
                s.child(div().size(px(6.)).rounded_full().bg(color))
            })
            .when(!expanded && !folder.hidden.is_empty(), |s| {
                s.child(
                    div()
                        .text_size(px(12.))
                        .text_color(ctx.dim)
                        .group_hover("folder-heading", |s| s.invisible())
                        .child(folder.hidden.len().to_string()),
                )
            })
            .child(
                icon(if expanded {
                    "chevron-down"
                } else {
                    "chevron-right"
                })
                .size(px(12.))
                .text_color(ctx.dim),
            )
            .child(
                self.with_hint(
                    self.button(format!("new-{element}"), key.start(folder.owner), cx)
                        .h(px(22.))
                        .w(px(22.))
                        .px_0()
                        .text_color(ctx.dim)
                        .opacity(0.)
                        .group_hover("folder-heading", |s| s.opacity(1.))
                        .focus_visible(|s| s.opacity(1.))
                        .aria_label(hint.clone())
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(icon("plus").size(px(14.))),
                    format!("hint-{element}"),
                    hint,
                    true,
                    cx,
                )
                .absolute()
                .right(px(24.))
                .top(px(5.)),
            )
    }

    pub(super) fn folder_more(
        &self,
        folder: &ProjectFolder<'_>,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let key = folder.key;
        if !key.expanded(self) || (folder.hidden.is_empty() && !folder.show_less) {
            return None;
        }
        let count = folder.hidden.len();
        let hover = self.sidebar_hover();
        Some(
            row()
                .id(format!("more-{}", key.key()))
                .cursor_pointer()
                .flex_none()
                .w_full()
                .h(px(32.))
                .gap(px(10.))
                .rounded(px(6.))
                .px(px(10.))
                .text_color(self.dim())
                .text_size(px(13.))
                .hover(move |s| s.bg(hover))
                .focus_visible(|s| s.shadow(self.inset_focus_ring(0.)))
                .on_click(cx.listener(move |this, _, _, cx| this.toggle_folder_preview(key, cx)))
                .child(
                    icon(if folder.show_less {
                        "chevron-up"
                    } else {
                        "chevron-down"
                    })
                    .size(px(16.)),
                )
                .child(if folder.show_less {
                    "Show less".to_string()
                } else {
                    format!("Show {count} more")
                }),
        )
    }
}
