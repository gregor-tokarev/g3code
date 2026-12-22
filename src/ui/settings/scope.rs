use super::*;
use std::{cell::Cell, rc::Rc};
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};
mod hosts;
use hosts::MachineChoice;

fn fold(value: &str) -> String {
    value
        .nfd()
        .filter(|c| !is_combining_mark(*c))
        .flat_map(char::to_lowercase)
        .collect()
}

#[derive(Default)]
pub(super) struct ProjectMenu {
    pub(super) search: Option<Entity<InputState>>,
    pub(super) trigger: std::cell::OnceCell<FocusHandle>,
    pub(super) results: std::cell::OnceCell<FocusHandle>,
    pub(super) details: HashMap<Id, String>,
    pub(super) projects: HashMap<Id, menus::ScopeProject>,
    pub(super) machines: Vec<MachineChoice>,
    placement: Rc<Cell<Placement>>,
}

#[derive(Clone, Copy, Default, PartialEq)]
struct Placement {
    room: f32,
    left: f32,
    right: f32,
}

impl Placement {
    fn measure(trigger: Bounds<Pixels>, w: &Window) -> Self {
        // The measuring canvas is inside the button's one pixel border.
        let trigger = trigger.inset(px(-1.));
        let viewport = w.viewport_size();
        Self {
            room: unscale_px(trigger.top().max(viewport.height - trigger.bottom())),
            left: unscale_px(trigger.right()),
            right: unscale_px(viewport.width - trigger.left()),
        }
    }
}

impl ProjectMenu {
    pub(super) fn place(&self, trigger: Bounds<Pixels>, w: &Window) {
        self.placement.set(Placement::measure(trigger, w));
    }

    pub(super) fn track_trigger(&self) -> impl IntoElement + use<> {
        let saved = self.placement.clone();
        canvas(
            move |bounds, w, _| {
                let current = Placement::measure(bounds, w);
                if saved.replace(current) != current {
                    w.request_animation_frame();
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
    }

    pub(super) fn align_start(&self, width: f32) -> bool {
        let placement = self.placement.get();
        placement.right >= width + 4. || placement.left < width + 4.
    }

    pub(super) fn list_height(&self) -> f32 {
        // A four pixel trigger gap and three pixels outside the frame.
        (self.placement.get().room - 7.).max(48.)
    }

    pub(super) fn results_height(&self) -> f32 {
        // The searchable version also includes an input, padding and a divider.
        (self.placement.get().room - 61.).clamp(43., 317.)
    }

    pub(super) fn searchable(count: usize) -> bool {
        count > 7
    }

    // Keep the active row out of the faded ends. Count detail lines here
    // because the initial selection needs a scroll offset before first paint.
    pub(super) fn reveal(
        &self,
        scroll: &ScrollHandle,
        ids: &[Option<Id>],
        index: usize,
        phone: bool,
    ) {
        let height = |id: &Option<Id>| {
            let base = if phone { 32. } else { 28. };
            if id.is_some_and(|id| self.details.contains_key(&id)) {
                base + 16.
            } else {
                base
            }
        };
        let Some(row) = ids.get(index) else { return };
        let top = ids[..index].iter().map(height).sum::<f32>();
        let room = (self.results_height() - height(row)).max(0.);
        let margin = (room * 0.5).min(20.);
        let y = unscale_px(scroll.offset().y).clamp(margin - top, room - margin - top);
        scroll.set_offset(point(px(0.), px(y.min(0.))));
    }

    /// When Tab reaches a scrollable result list, the keys scroll its
    /// viewport. Only the search field uses arrows to move the selection.
    pub(super) fn scroll_list(&self, key: &str, scroll: &ScrollHandle, w: &Window) -> bool {
        if !self.results.get().is_some_and(|list| list.is_focused(w)) {
            return false;
        }
        let offset = scroll.offset();
        let page = scroll.bounds().size.height * 0.875;
        let bottom = -scroll.max_offset().y;
        let y = match key {
            "up" => offset.y + px(40.),
            "down" => offset.y - px(40.),
            "home" => px(0.),
            "end" => bottom,
            "pageup" => offset.y + page,
            "pagedown" | "space" => offset.y - page,
            "enter" => return true,
            _ => return false,
        };
        scroll.set_offset(point(offset.x, y.clamp(bottom, px(0.))));
        true
    }
}

impl Workspace {
    pub(in crate::ui) fn scratch_project_name(&self) -> &str {
        self.preference("project.scratch-name", "No project")
    }

    pub(super) fn settings_project(&self, id: Id) -> Option<Project> {
        if id.is_nil() && self.has_scratch_project() {
            return Some(Project {
                id,
                name: self.scratch_project_name().to_owned(),
                path: self
                    .state
                    .scratch_workspace_root
                    .clone()
                    .unwrap_or_default(),
                updated: self
                    .preference("scratch-project.created", "0")
                    .parse()
                    .unwrap_or_default(),
                badge: None,
                repository: None,
                folders: Vec::new(),
                file_defaults: Default::default(),
            });
        }
        self.state
            .projects
            .iter()
            .find(|p| p.id == id)
            .map(|p| Project {
                name: self.group_label(p.id).to_owned(),
                ..p.clone()
            })
    }

    pub(super) fn settings_project_label<'a>(&'a self, id: Id, cx: &'a App) -> &'a str {
        self.group_label_on(
            id,
            std::iter::once(self).chain(self.other_hosts(cx).into_iter().map(|(_, w)| w)),
        )
    }

    pub(super) fn open_project_scope(
        &mut self,
        trigger: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let projects = self.settings_projects(cx);
        let mut counts = HashMap::new();
        for (_, _, label) in &projects {
            *counts.entry(*label).or_insert(0usize) += 1;
        }
        let mut details = HashMap::new();
        let mut targets = HashMap::new();
        let mut options = vec!["All projects".to_owned()];
        let mut ids = vec![None];
        let mut entries = vec![(None, options[0].clone(), fold(&options[0]))];
        let peers = self.other_hosts(cx);
        let multiple_hosts = !peers.is_empty();
        for (target, owner, label) in projects {
            let id = target.id;
            let key = target.key;
            let Some(project) = owner.settings_project(id) else {
                continue;
            };
            let path = project.path.to_string_lossy();
            let machine = owner.desktop_host_name(cx);
            let archived = owner.project_archived(id);
            let mut parts = Vec::new();
            if target.host.is_some() && !owner.can_edit_machine() {
                parts.push("Read only".into());
            }
            if archived {
                parts.push("Archived".to_owned());
            }
            if counts[label] > 1 || target.host.is_some() {
                parts.push(machine.clone());
            }
            if (multiple_hosts || counts[label] > 1) && !path.is_empty() {
                parts.push(path.to_string());
            }
            if !parts.is_empty() {
                details.insert(key, parts.join(" · "));
            }
            let mut query = format!(
                "{label} {machine} {path} {id} {}",
                if archived { "Archived" } else { "" }
            );
            if !self.preferences.this_machine && !self.machine_only_page() {
                for &(_, peer) in &peers {
                    if peer.host_id != owner.host_id
                        && let Some(pid) = peer.project_for_scope(key)
                        && let Some(p) = peer.settings_project(pid)
                    {
                        query.push_str(&format!(
                            " {} {} {pid}",
                            peer.desktop_host_name(cx),
                            p.path.display()
                        ));
                    }
                }
            }
            let query = fold(&query);
            options.push(label.to_owned());
            ids.push(Some(key));
            targets.insert(key, target);
            entries.push((Some(key), label.to_owned(), query));
        }
        self.preferences.project_menu.projects = targets;
        let index = ids
            .iter()
            .position(|id| *id == self.project_scope_key())
            .unwrap_or_default();
        let searchable = ProjectMenu::searchable(ids.len());
        self.preferences.project_menu.place(trigger, window);
        self.preferences.project_menu.details = details;
        self.preferences.scope_ids = ids;
        self.preferences.picker = Some(Picker {
            key: "scope",
            options,
            index,
            typing: None,
        });
        self.preferences.project_menu.search = None;
        if !searchable {
            return;
        }
        self.preferences.project_menu.reveal(
            &self.preferences.scope_scroll,
            &self.preferences.scope_ids,
            index,
            self.preferences.phone,
        );
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Search projects"));
        cx.subscribe(&input, move |this, field, event: &InputEvent, cx| {
            if !matches!(event, InputEvent::Change)
                || this.preferences.project_menu.search.as_ref() != Some(&field)
            {
                return;
            }
            let Some(picker) = this
                .preferences
                .picker
                .as_mut()
                .filter(|p| p.key == "scope")
            else {
                return;
            };
            let query = fold(field.read(cx).value().trim());
            let prefs = &mut this.preferences.scope_ids;
            prefs.clear();
            picker.options.clear();
            for (id, name, search) in &entries {
                if search.contains(&query) {
                    prefs.push(*id);
                    picker.options.push(name.clone());
                }
            }
            picker.index = if query.is_empty() { index } else { 0 };
            this.preferences.scope_navigating = true;
            this.preferences.scope_scroll.set_offset(Point::default());
            this.preferences.project_menu.reveal(
                &this.preferences.scope_scroll,
                prefs,
                picker.index,
                this.preferences.phone,
            );
            cx.notify();
        })
        .detach();
        self.preferences.scope_navigating = true;
        self.preferences.project_menu.search = Some(input.clone());
        input.update(cx, |s, cx| s.focus(window, cx));
    }

    pub(super) fn restore_scope_focus(&mut self, win: &mut Window, cx: &mut Context<Self>) {
        if self.preferences.project_menu.search.take().is_some()
            && let Some(handle) = self.preferences.project_menu.trigger.get()
        {
            handle.focus(win, cx);
        }
    }

    /// Tab stops on the results only when there is something to scroll.
    pub(super) fn project_scope_tab(
        &mut self,
        reverse: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let menu = &self.preferences.project_menu;
        let (Some(trigger), Some(input), Some(list)) =
            (menu.trigger.get(), menu.search.as_ref(), menu.results.get())
        else {
            return false;
        };
        let field = input.read(cx).focus_handle(cx);
        if field.is_focused(w) && reverse {
            trigger.focus(w, cx)
        } else if field.is_focused(w) && self.preferences.scope_scroll.max_offset().y > px(0.) {
            list.focus(w, cx)
        } else if (trigger.is_focused(w) && !reverse) || (list.is_focused(w) && reverse) {
            field.focus(w, cx);
        } else {
            self.preferences.picker = None;
            self.restore_scope_focus(w, cx);
            cx.notify();
            return false;
        }
        cx.notify();
        true
    }

    pub(super) fn project_scope_results(
        &self,
        field: &Entity<InputState>,
        list: Stateful<Div>,
        empty: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let phone = self.preferences.phone;
        let focus = field.read(cx).focus_handle(cx);
        let accent = self.settings_accent();
        let edge = self.edge();
        col()
            .id("scope-finder")
            .w(px(320.))
            .rounded(px(8.))
            .border_1()
            .border_color(if self.state.options.light {
                self.edge()
            } else {
                self.edge_contrast(rgb(0x252525))
            })
            .bg(self.surface())
            .shadow_lg()
            .occlude()
            .text_color(self.fg())
            .p(px(4.))
            .child(
                row()
                    .relative()
                    .flex_none()
                    .h(px(38.))
                    .mx(px(8.))
                    .mb(px(5.))
                    .gap(px(4.))
                    .child(
                        canvas(
                            |_, _, _| (),
                            move |bounds, _, window, _| {
                                window.paint_quad(fill(
                                    bounds,
                                    if focus.is_focused(window) {
                                        accent
                                    } else {
                                        edge
                                    },
                                ));
                            },
                        )
                        .absolute()
                        .bottom_0()
                        .w_full()
                        .h(px(1.)),
                    )
                    .child(
                        icon("search")
                            .size(px(16.))
                            .text_color(self.dim().opacity(0.65)),
                    )
                    .child(
                        Input::new(field)
                            .appearance(false)
                            .bordered(false)
                            .flex_1()
                            .aria_label("Search projects")
                            .text_size(px(14.)),
                    ),
            )
            .when(empty, |s| {
                s.child(
                    div()
                        .h(px(28.))
                        .line_height(px(28.))
                        .text_center()
                        .when(phone, |s| s.text_size(px(16.)))
                        .text_color(self.dim())
                        .child("No matches found."),
                )
            })
            .child(
                div()
                    .relative()
                    .w_full()
                    .child(
                        list.rounded(px(0.))
                            .bg(self.surface())
                            .track_focus(
                                self.preferences
                                    .project_menu
                                    .results
                                    .get_or_init(|| cx.focus_handle()),
                            )
                            .focus_visible(|s| {
                                s.shadow(vec![BoxShadow {
                                    color: accent.into(),
                                    spread_radius: px(2.),
                                    offset: Point::default(),
                                    blur_radius: px(0.),
                                    inset: false,
                                }])
                            }),
                    )
                    .child(navigation::scroll_fade(
                        self.preferences.scope_scroll.clone(),
                        self.surface(),
                    ))
                    .child(
                        settings_scrollbar(&self.preferences.scope_scroll)
                            .mode(gpui_kit::component::scroll::ScrollbarMode::Hover),
                    ),
            )
    }
}
