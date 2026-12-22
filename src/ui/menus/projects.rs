use super::*;
use std::{cell::Cell, rc::Rc};
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};
mod environments;
pub(in crate::ui) use environments::ScopeProject;

#[derive(Default)]
pub(in crate::ui) struct DraftProjectPicker {
    anchor: Rc<Cell<(Bounds<Pixels>, Size<Pixels>)>>,
    above: Cell<bool>,
    hovered: Option<usize>,
    list_hovered: bool,
    hide_bar: Option<Task<()>>,
    // Preserve number shortcuts while a project is being pinned. Project IDs
    // are scoped to a server, including when two servers share a database copy.
    other_projects: Vec<(EntityId, Vec<Option<Id>>)>,
    picker_order: HashMap<Id, usize>,
    palette_numbers: Vec<(Option<EntityId>, Id)>,
    scope: Vec<ScopeProject>,
    scope_keys: HashMap<Id, Id>,
    environments: environments::Filter,
}

struct PickerGroup<'a> {
    owner: &'a Workspace,
    host: Option<EntityId>,
    project: Option<&'a Project>,
    local: bool,
    remotes: Vec<(String, &'static str)>,
    terms: String,
}

impl DraftProjectPicker {
    pub(in crate::ui) fn track(&self, open: bool) -> impl IntoElement + use<> {
        let anchor = self.anchor.clone();
        canvas(
            move |bounds, window, _| {
                let next = (bounds, window.viewport_size());
                if anchor.replace(next) != next && open {
                    window.request_animation_frame();
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
    }

    pub(super) fn placement(
        &self,
        items: &[Item],
        scratch: bool,
        scroll: &ScrollHandle,
    ) -> (Bounds<Pixels>, f32) {
        // Read the trigger and viewport from the same layout. During a resize
        // the window can be one frame ahead of the painted project button.
        let (anchor, viewport) = self.anchor.get();
        let w = unscale_px(viewport.width);
        let h = unscale_px(viewport.height);
        let width = unscale_px(anchor.size.width)
            .max(288.)
            .min((w - 16.).max(0.));
        let left = (unscale_px(anchor.center().x) - width / 2.)
            .round()
            .clamp(3., (w - width - 3.).max(3.));
        let gap = if scratch { 2. } else { 4. };
        let upper = unscale_px(anchor.top()) - gap - 3.;
        let lower = h - unscale_px(anchor.bottom()) - gap - 3.;
        // The empty message and Add project are four pixels shorter.
        // The list has five pixels of padding above and four below.
        let rows = items.len().max(1) as f32 * if w < 640. { 36. } else { 32. };
        let short = items.is_empty() || items.last().is_some_and(|i| i.icon == "folder-plus");
        let natural = rows + if short { 5. } else { 9. };
        let visible = unscale_px(scroll.bounds().size.height);
        let content = visible + unscale_px(scroll.max_offset().y);
        // Keep the side while the displayed rows fit. When the results grow,
        // use the new height, including the search input and both borders.
        let needed = 44.
            + if visible > 0. && natural <= content + 1. {
                natural.min(visible)
            } else {
                natural.min(324.)
            };
        let mut above = self.above.get();
        if needed > if above { upper } else { lower } {
            // A single rounded pixel of extra space does not flip the popup.
            above = upper > lower + 1.;
            self.above.set(above);
        }
        let room = if above { upper } else { lower };
        let max_list = (room - 44.).clamp(0., 324.);
        let height = natural.min(max_list) + 44.;
        let top = if above {
            upper + 3. - height
        } else {
            h - lower - 3.
        };
        (
            Bounds::new(point(px(left), px(top)), size(px(width), px(height))),
            max_list,
        )
    }
}

pub(super) fn search_text(text: &str) -> String {
    text.nfkd()
        .filter(|c| !is_combining_mark(*c))
        .flat_map(char::to_lowercase)
        .collect()
}

// Avoid returning every project when a query happens to match the account name.
pub(super) fn search_path(path: &str) -> String {
    let path = path.replace('\\', "/");
    let path = path
        .split_once(':')
        .filter(|(drive, _)| drive.len() == 1)
        .map_or(path.as_str(), |(_, path)| path);
    let parts = path.trim_matches('/').split('/').collect::<Vec<_>>();
    match parts.as_slice() {
        ["home" | "Users" | "users", _, rest @ ..]
        | ["var", "home", _, rest @ ..]
        | ["mnt", _, "Users" | "users", _, rest @ ..]
        | ["root", rest @ ..] => rest.join("/"),
        _ => path.to_owned(),
    }
}

fn display_parent(path: &std::path::Path) -> String {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(path);
    let raw = parent.to_string_lossy().replace('\\', "/");
    if let Some(home) = std::env::var_os("HOME") {
        let home = PathBuf::from(home).to_string_lossy().replace('\\', "/");
        let home = home.trim_end_matches('/');
        if !home.is_empty() {
            if raw == home {
                return "~".into();
            }
            if let Some(rest) = raw.strip_prefix(home)
                && rest.starts_with('/')
            {
                return format!("~{rest}");
            }
        }
    }
    raw
}

fn compact_parent_path(path: &std::path::Path, peers: &[&std::path::Path]) -> String {
    let full = display_parent(path);
    if full.chars().count() <= 32 {
        return full;
    }
    let segments: Vec<&str> = full.split('/').filter(|s| !s.is_empty()).collect();
    if segments.len() <= 1 {
        return full;
    }
    let peer_segments: Vec<Vec<String>> = peers
        .iter()
        .filter(|&&peer| peer != path)
        .map(|peer| {
            display_parent(peer)
                .split('/')
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned)
                .collect()
        })
        .collect();
    for take in 1..segments.len() {
        let suffix = &segments[segments.len() - take..];
        let unique = peer_segments.iter().all(|other| {
            other.len() < take
                || other[other.len() - take..]
                    .iter()
                    .map(String::as_str)
                    .ne(suffix.iter().copied())
        });
        if unique {
            return format!("…/{}", suffix.join("/"));
        }
    }
    full
}

fn row_target(item: &Item) -> Option<Id> {
    match &item.action {
        Act::New(id) | Act::HostProject(_, id) | Act::Request(Request::Edit(_, Edit::Move(id))) => {
            *id
        }
        Act::Filter(Some(p)) => Some(p.id),
        _ => None,
    }
}

fn row_host(item: &Item) -> Option<EntityId> {
    match item.action {
        Act::HostProject(host, _) => Some(host),
        Act::Filter(Some(p)) => p.host,
        _ => None,
    }
}

impl Workspace {
    pub(in crate::ui) fn has_scratch_project(&self) -> bool {
        self.state.scratch_workspace_root.is_some()
            && (self.pref_on("scratch-project", false)
                || self.state.threads.iter().any(|t| t.project.is_none()))
    }

    pub(in crate::ui) fn in_project_scope(&self, project: Option<Id>) -> bool {
        self.in_owner_scope(self, project)
    }

    pub(in crate::ui) fn scope_trigger(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        // The popup takes the mouse events but leaves the toolbar visible.
        let width = if self.sidebar_drawer {
            unscale_px(window.viewport_size().width) - 12.
        } else {
            self.sidebar_space(window)
        };
        let under_pointer = Bounds::new(point(px(width - 65.), px(62.)), size(px(28.), px(28.)))
            .contains(&window.mouse_position());
        let hot = under_pointer && (self.menu == Some(Menu::FilterProjects) || self.menu.is_none());
        let fill = self.scheme_color(
            "over",
            if self.state.options.light {
                self.bg()
            } else {
                self.fg().opacity(0.08)
            },
        );
        let trigger_button = |id: &'static str| {
            row()
                .id(id)
                .cursor_pointer()
                .justify_center()
                .flex_none()
                .size(px(28.))
                .rounded(px(7.))
                .p_0()
                .font_weight(weight())
                .whitespace_nowrap()
                .when(hot, |s| s.bg(fill))
                .hover(|s| s.bg(fill))
                .capture_any_mouse_down(cx.listener(
                    move |this, event: &MouseDownEvent, window, cx| {
                        if event.button != MouseButton::Left {
                            return;
                        }
                        cx.stop_propagation();
                        window.prevent_default();
                        if this.menu != Some(Menu::FilterProjects) {
                            this.activate(Act::Menu(Menu::FilterProjects), window, cx);
                        }
                    },
                ))
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    if this.menu != Some(Menu::FilterProjects) {
                        this.activate(Act::Menu(Menu::FilterProjects), window, cx);
                    }
                }))
        };
        let selected = if self.project_filter.is_empty() {
            Vec::new()
        } else {
            let mut projects = self.visible_scope_projects(cx);
            projects.retain(|p| self.project_filter.contains(&p.key));
            projects
        };
        let others = self.other_hosts(cx);
        let owner = |p: &ScopeProject| {
            p.host
                .and_then(|id| {
                    others
                        .iter()
                        .find(|(h, _)| *h == id)
                        .map(|(_, owner)| *owner)
                })
                .unwrap_or(self)
        };
        let mut label = self.localized("Projects").to_owned();
        if !selected.is_empty() {
            label.push_str(": ");
            label.push_str(
                &selected
                    .iter()
                    .map(|p| owner(p).group_label(p.id))
                    .collect::<Vec<_>>()
                    .join(", "),
            );
        }
        let filter = self.environment_filter_label(cx);
        if let Some(environment) = &filter {
            label.push_str(" · ");
            label.push_str(environment);
        }
        let key = if self.project_filter.is_empty() {
            "folder"
        } else {
            "scope-folder"
        };
        let button = trigger_button(key)
            .aria_label(label.clone())
            .relative()
            .group(key)
            .gap_0()
            .when(selected.is_empty(), |s| {
                s.child(
                    icon("list-filter")
                        .text_color(if hot { self.fg() } else { self.dim() })
                        .group_hover(key, |s| s.text_color(self.fg())),
                )
            })
            .children(selected.iter().take(2).enumerate().map(|(i, p)| {
                owner(p)
                    .project_badge_at(Some(p.id), if selected.len() == 1 { 16. } else { 14. })
                    .when(i == 1, |s| s.ml(px(-4.)))
            }))
            .when(filter.is_some(), |s| {
                s.child(
                    div()
                        .absolute()
                        .top(px(2.))
                        .right(px(2.))
                        .size(px(10.))
                        .rounded_full()
                        .border_2()
                        .border_color(self.bg())
                        .bg(self.scheme_color("warning", rgb(0xffb900))),
                )
            });
        self.with_hint(button, key, label, false, cx)
    }

    pub(in crate::ui) fn save_project_filter(&mut self) {
        if let Err(e) = self.device_sidebar.save_filter(&self.project_filter) {
            self.toast = Some(format!("Could not remember sidebar filters. {e}"));
        }
        self.settled_page = None;
    }

    pub(in crate::ui) fn reconcile_project_scope(&mut self) {
        self.normalize_project_filters();
        if !self.loaded {
            // Older clients kept a list of the local server's project UUIDs.
            self.project_filter = self.device_sidebar.filter().unwrap_or_else(|| {
                let projects = self.scope_project_ids();
                self.state
                    .options
                    .preferences
                    .get("sidebar.project-filter")
                    .and_then(|raw| serde_json::from_str::<Vec<Id>>(raw).ok())
                    .unwrap_or_default()
                    .into_iter()
                    .map(|id| self.project_group_id(id))
                    .filter(|id| projects.contains(id))
                    .map(|id| self.scope_key(id))
                    .collect()
            });
        }
    }

    pub(in crate::ui) fn scope_project_ids(&self) -> Vec<Id> {
        let projects = self.active_projects();
        let scratch = Id::nil();
        if !self.has_scratch_project() || self.project_archived(scratch) {
            return projects.into_iter().map(|p| p.id).collect();
        }
        let order = self.project_order();
        let ranks = (order == "Manual").then(|| self.device_sidebar.manual_ranks());
        let mut latest = HashMap::new();
        let mut created = self
            .preference("scratch-project.created", "")
            .parse::<i64>()
            .ok();
        for thread in &self.state.threads {
            if thread.project.is_none() && created.is_none() {
                created = Some(thread.updated);
            }
            if !thread.unsent && thread.section != Section::Archived {
                let time = latest
                    .entry(thread.project.unwrap_or_default())
                    .or_insert(0);
                *time = (*time).max(thread.latest_user_at.unwrap_or(thread.updated));
            }
        }
        let activity = |id: Id, root: i64| {
            latest.get(&id).copied().unwrap_or_else(|| {
                let pin = self.preference(&format!("project.pin-updated.{id}"), "");
                root.max(pin.parse::<i64>().unwrap_or_default())
            })
        };
        let created = created.unwrap_or_default();
        let pinned = self.project_pinned(scratch);
        let position = projects
            .iter()
            .position(|p| {
                let other_pinned = self.project_pinned(p.id);
                if pinned != other_pinned {
                    return pinned;
                }
                match order {
                    "Alphabetical" => "no project" < p.name.to_lowercase().as_str(),
                    "Manual" => {
                        let ranks = ranks.as_ref().unwrap();
                        match (ranks.get(&scratch), ranks.get(&self.scope_key(p.id))) {
                            (Some(a), Some(b)) => a < b,
                            (Some(_), None) => true,
                            (None, Some(_)) => false,
                            (None, None) => created < p.updated,
                        }
                    }
                    "Created at" => created >= p.updated,
                    _ => activity(scratch, created) >= activity(p.id, p.updated),
                }
            })
            .unwrap_or(projects.len());
        let mut ids = projects.into_iter().map(|p| p.id).collect::<Vec<_>>();
        ids.insert(position, scratch);
        ids
    }

    pub(in crate::ui) fn scope_cursor(&self) -> usize {
        match self.project_filter.as_slice() {
            [] => 1,
            [id] => self
                .draft_picker
                .scope
                .iter()
                .position(|p| p.key == *id)
                .map_or(1, |i| i + 2),
            _ => usize::MAX,
        }
    }

    pub(in crate::ui) fn toggle_project_scope(
        &mut self,
        id: Id,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(index) = self.project_filter.iter().position(|p| *p == id) {
            self.project_filter.remove(index);
        } else {
            self.project_filter.push(id);
        }
        self.save_project_filter();
        self.query.update(cx, |q, cx| q.focus(window, cx));
        cx.notify();
    }

    pub(super) fn project_scope_items(&self, query: &str, cx: &App) -> Vec<Item> {
        let q = search_text(query.trim());
        let mut items = Vec::new();
        if q.is_empty() {
            items.push(Item {
                icon: "folder-plus",
                title: "Add project".into(),
                hint: String::new(),
                action: Act::Menu(Menu::AddProject),
            });
            items.push(Item {
                icon: "folder",
                title: "All projects".into(),
                hint: String::new(),
                action: Act::Filter(None),
            });
        }
        let others = self.other_hosts(cx);
        let mut rows = Vec::new();
        for &project in &self.draft_picker.scope {
            let id = project.id;
            let owner = if let Some(host) = project.host {
                let Some(&(_, owner)) = others.iter().find(|(h, _)| *h == host) else {
                    continue;
                };
                owner
            } else {
                self
            };
            if !owner.sidebar_visible() {
                continue;
            }
            let (name, terms) = if id.is_nil() {
                (owner.scratch_project_name(), "without project none".into())
            } else if owner.state.projects.iter().any(|p| p.id == id) {
                let mut terms = String::new();
                if !q.is_empty() {
                    for member in owner.project_members(id) {
                        if let Some(p) = owner.state.projects.iter().find(|p| p.id == member) {
                            terms.push_str(&format!(
                                "{} {} ",
                                p.name,
                                search_path(&p.path.to_string_lossy())
                            ));
                        }
                    }
                }
                (owner.group_label(id), terms)
            } else {
                continue;
            };
            let name_key = search_text(name);
            let score = if q.is_empty() || name_key == q {
                0
            } else if name_key.starts_with(&q) {
                1
            } else if name_key.contains(&q) {
                2
            } else if search_text(&terms).contains(&q) {
                3
            } else {
                continue;
            };
            rows.push((
                score,
                Item {
                    icon: "project-target",
                    title: name.to_owned(),
                    hint: String::new(),
                    action: Act::Filter(Some(project)),
                },
            ));
        }
        if !q.is_empty() {
            rows.sort_by_key(|(score, _)| *score);
        }
        items.extend(rows.into_iter().map(|(_, item)| item));
        items
    }

    pub(in crate::ui) fn project_archived(&self, id: Id) -> bool {
        self.project_members(id)
            .iter()
            .all(|id| self.pref_on(&format!("project.archived.{id}"), false))
    }
    pub(in crate::ui) fn active_projects(&self) -> Vec<&Project> {
        let mut projects = self.ordered_projects();
        projects.retain(|p| self.project_group_id(p.id) == p.id && !self.project_archived(p.id));
        projects.sort_by_key(|p| !self.project_pinned(p.id));
        projects
    }
    pub(in crate::ui) fn project_pinned(&self, id: Id) -> bool {
        self.project_members(id)
            .iter()
            .any(|id| self.pref_on(&format!("project.pinned.{id}"), false))
    }

    pub(in crate::ui) fn toggle_project_pin(&mut self, id: Id) {
        let pinned = self.project_pinned(id);
        for id in self.project_members(id) {
            let key = format!("project.pinned.{id}");
            if pinned {
                self.state.options.preferences.remove(&key);
            } else {
                self.state.options.preferences.insert(key, "true".into());
            }
            self.state
                .options
                .preferences
                .insert(format!("project.pin-updated.{id}"), now().to_string());
        }
        self.save_settings();
    }

    pub(super) fn start_project_picker(&mut self, menu: Menu, cx: &App) {
        self.draft_picker.above.set(false);
        self.draft_picker.hovered = None;
        self.draft_picker.list_hovered = false;
        self.draft_picker.hide_bar = None;
        // Capture order when opening. Pin changes affect the next opening, never
        // the number shortcut currently printed beside another project.
        let preferred = self.current().map(|t| t.project);
        let current_group = preferred.flatten().map(|id| self.project_group_id(id));
        let mut ids = self
            .active_projects()
            .into_iter()
            .map(|p| {
                if Some(p.id) == current_group {
                    preferred.flatten()
                } else {
                    Some(p.id)
                }
            })
            .collect::<Vec<_>>();
        ids.sort_by_key(|&id| {
            (
                Some(id) != preferred,
                !id.is_some_and(|id| self.project_pinned(id)),
            )
        });
        if menu == Menu::NewThread && self.state.scratch_workspace_root.is_some() {
            let at = if preferred == Some(None) {
                0
            } else {
                ids.iter()
                    .take_while(|&&id| {
                        Some(id) == preferred || id.is_some_and(|id| self.project_pinned(id))
                    })
                    .count()
            };
            ids.insert(at, None);
        }
        self.picker_projects = ids;
        self.draft_picker.other_projects.clear();
        self.draft_picker.picker_order.clear();
        if matches!(menu, Menu::Projects | Menu::NewThread | Menu::Palette) {
            let others = self.other_hosts(cx);
            if !others.is_empty() {
                let current_key =
                    preferred.map(|project| self.scope_key(project.unwrap_or_default()));
                let mut order = self.ordered_scope_projects(&others, false);
                order.sort_by_key(|(p, _, pinned)| {
                    (current_key != Some(p.key), !pinned, !p.id.is_nil())
                });
                // "No project" can be offered before the first scratch thread
                // exists. In that case it has no project-filter row yet.
                let at = order
                    .iter()
                    .take_while(|(p, _, pinned)| current_key == Some(p.key) || *pinned)
                    .count();
                let mut keys: Vec<_> = order.into_iter().map(|(p, _, _)| p.key).collect();
                if self.picker_projects.contains(&None) && !keys.contains(&Id::nil()) {
                    keys.insert(
                        if current_key == Some(Id::nil()) {
                            0
                        } else {
                            at
                        },
                        Id::nil(),
                    );
                }
                self.draft_picker.picker_order = keys
                    .into_iter()
                    .enumerate()
                    .map(|(i, key)| (key, i))
                    .collect();
            }
            for (host, owner) in others {
                let ids = owner
                    .active_projects()
                    .into_iter()
                    .map(|p| Some(p.id))
                    .collect();
                self.draft_picker.other_projects.push((host, ids));
            }
        }
        if menu == Menu::Palette {
            self.draft_picker.palette_numbers = self
                .picker_groups(false, cx)
                .into_iter()
                .filter_map(|group| Some((group.host, group.project?.id)))
                .take(9)
                .collect();
        }
        self.cursor = if menu == Menu::Projects {
            self.draft_picker_cursor("")
        } else {
            usize::MAX
        };
    }

    pub(in crate::ui) fn draft_picker_cursor(&self, query: &str) -> usize {
        // The compact picker highlights the current project or the first
        // filtered match. A scratch draft has no project row of its own.
        if !query.trim().is_empty()
            || self
                .current()
                .and_then(|t| t.project)
                .is_some_and(|id| self.picker_projects.first() == Some(&Some(id)))
        {
            0
        } else {
            usize::MAX
        }
    }

    // Prefer the active checkout for each logical repository. A folder name
    // alone never makes a project on another machine equivalent.
    fn picker_groups<'a>(&'a self, search: bool, cx: &'a App) -> Vec<PickerGroup<'a>> {
        let mut groups = Vec::<PickerGroup>::new();
        let mut repository = HashMap::new();
        let connected = self.other_hosts(cx);
        let others = self
            .draft_picker
            .other_projects
            .iter()
            .filter_map(|(host, ids)| {
                let (_, owner) = connected.iter().find(|(id, _)| id == host)?;
                Some((Some(*host), *owner, ids))
            });
        for (host, owner, ids) in std::iter::once((None, self, &self.picker_projects)).chain(others)
        {
            let by_id = owner
                .state
                .projects
                .iter()
                .map(|p| (p.id, p))
                .collect::<HashMap<_, _>>();
            let remote = (owner.client.remote && !connected.is_empty())
                .then(|| (owner.desktop_host_name(cx), owner.machine_glyph()));
            for &id in ids {
                let project = if let Some(id) = id {
                    let Some(&project) = by_id.get(&id) else {
                        continue;
                    };
                    if owner.project_archived(id) {
                        continue;
                    }
                    Some(project)
                } else {
                    None
                };
                let slot = match project.and_then(|p| owner.project_group_key(p)) {
                    Some(key) => *repository.entry(key).or_insert(groups.len()),
                    None => groups.len(),
                };
                if slot == groups.len() {
                    groups.push(PickerGroup {
                        owner,
                        host,
                        project,
                        local: false,
                        remotes: vec![],
                        terms: String::new(),
                    });
                }
                let group = &mut groups[slot];
                group.local |= !owner.client.remote;
                if search && let Some(project) = project {
                    for member in owner.project_members(project.id) {
                        if let Some(p) = by_id.get(&member) {
                            group.terms.push_str(&format!(
                                "{} {} ",
                                p.name,
                                search_path(&p.path.to_string_lossy())
                            ));
                        }
                    }
                }
                if let Some(remote) = &remote
                    && project.is_some()
                {
                    group.remotes.push(remote.clone());
                }
            }
        }
        if !self.draft_picker.picker_order.is_empty() {
            groups.sort_by_key(|group| {
                let key = group
                    .owner
                    .scope_key(group.project.map(|p| p.id).unwrap_or_default());
                self.draft_picker
                    .picker_order
                    .get(&key)
                    .copied()
                    .unwrap_or(usize::MAX)
            });
        }
        groups
    }

    pub(super) fn project_picker_items(&self, menu: Menu, query: &str, cx: &App) -> Vec<Item> {
        let compact = menu == Menu::Projects;
        let current = self.current();
        let q = search_text(query.trim());
        let mut rows = Vec::new();
        let owners = self.search_hosts(cx);
        for PickerGroup {
            owner,
            host,
            project,
            local,
            mut remotes,
            terms,
        } in self.picker_groups(!q.is_empty(), cx)
        {
            let id = project.map(|p| p.id);
            let mut glyph = "project-target";
            let (name, hint, terms) = if let Some(project) = project {
                let path = project.path.to_string_lossy();
                remotes.sort_unstable();
                remotes.dedup();
                let names = remotes
                    .iter()
                    .map(|(name, _)| name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ");
                // The subtitle identifies the actual target, even when the
                // repository also exists on several other machines.
                let location = if owner.client.remote {
                    owner.desktop_host_name(cx)
                } else {
                    "Local".into()
                };
                let terms = if terms.is_empty() {
                    terms
                } else {
                    format!("{location} {names} {terms}")
                };
                let hint = if compact && let Some((_, icon)) = remotes.first() {
                    glyph = icon;
                    format!("{} {names}", if local { "Also on" } else { "On" })
                } else {
                    format!("{location} · {path}")
                };
                (
                    owner
                        .group_label_on(project.id, owners.iter().copied())
                        .to_owned(),
                    hint,
                    terms,
                )
            } else {
                (
                    self.scratch_project_name().into(),
                    String::new(),
                    "without project none".into(),
                )
            };
            let name_key = search_text(&name);
            let score = if q.is_empty() || name_key == q {
                0
            } else if name_key.starts_with(&q) {
                1
            } else if name_key.contains(&q) {
                2
            } else if search_text(&terms).contains(&q) {
                3
            } else {
                continue;
            };
            let action = if let Some(host) = host {
                Act::HostProject(host, id)
            } else if compact
                && let Some(t) = current.filter(|t| t.unsent)
                && t.project != id
            {
                Act::Request(Request::Edit(t.id, Edit::Move(id)))
            } else {
                Act::New(id)
            };
            rows.push((
                score,
                Item {
                    icon: glyph,
                    title: name,
                    hint,
                    action,
                },
            ));
        }
        if !compact || !q.is_empty() {
            rows.sort_by_key(|(score, _)| *score);
        }
        let mut items = rows.into_iter().map(|(_, row)| row).collect::<Vec<_>>();
        if compact && q.is_empty() {
            items.push(Item {
                icon: "folder-plus",
                title: "Add project".into(),
                hint: String::new(),
                action: Act::Menu(Menu::AddProject),
            });
        }
        items
    }

    pub(in crate::ui) fn jump_binding(&self, n: usize) -> String {
        if n > 9 {
            return String::new();
        }
        self.state
            .options
            .keybindings
            .get(&format!("thread.jump.{n}"))
            .cloned()
            .unwrap_or_else(|| format!("Mod+{n}"))
    }

    pub(super) fn palette_project_binding(&self, item: &Item) -> Option<String> {
        if item.icon != "palette-new" {
            return None;
        }
        let target = (row_host(item), row_target(item)?);
        let index = self
            .draft_picker
            .palette_numbers
            .iter()
            .position(|p| *p == target)?;
        let binding = self.jump_binding(index + 1);
        (!binding.is_empty()).then_some(binding)
    }

    pub(in crate::ui) fn draft_project_key(
        &mut self,
        k: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(t) = self
            .current()
            .filter(|t| t.unsent && !t.running && !self.setting_up.contains_key(&t.id))
        else {
            return false;
        };
        let nav = &self.area_focus.navigation;
        let trigger = &nav["pick-project"];
        let scratch = &nav["without-project"];
        let can_move = t.project.is_some() && self.state.scratch_workspace_root.is_some();
        if k.key == "tab" {
            // The project breadcrumb is rendered before the window tools,
            // but comes after them in the workspace's keyboard order.
            let breadcrumb = &nav["project"];
            if breadcrumb.is_rendered(window)
                && trigger.is_rendered(window)
                && !(self.panel.is_some() && self.panel_sheet(window))
            {
                let mut order = self.header_tab_order(window);
                order.push(trigger);
                order.retain(|h| h.is_rendered(window));
                if k.modifiers.shift {
                    order.reverse();
                }
                if let Some(pair) = order.windows(2).find(|p| p[0].is_focused(window)) {
                    pair[1].focus(window, cx);
                    return true;
                }
            }
            if k.modifiers.shift && self.composer.read(cx).focus_handle(cx).is_focused(window) {
                // Let the rendered attachment controls take their normal Tab
                // positions between the project selector and the textarea.
                if self.area_focus.attachments.is_rendered(window) {
                    return false;
                }
                if can_move { scratch } else { trigger }.focus(window, cx);
            } else if scratch.is_focused(window) && k.modifiers.shift {
                trigger.focus(window, cx);
            } else if trigger.is_focused(window) && !k.modifiers.shift && can_move {
                scratch.focus(window, cx);
            } else if (scratch.is_focused(window) || trigger.is_focused(window))
                && !k.modifiers.shift
                && !self.area_focus.attachments.is_rendered(window)
            {
                self.focus_composer(window, cx);
            } else {
                return false;
            }
        } else if trigger.is_focused(window) {
            self.act(Act::Menu(Menu::Projects), window, cx);
        } else if can_move && scratch.is_focused(window) {
            self.act(
                Act::Request(Request::Edit(t.id, Edit::Move(None))),
                window,
                cx,
            );
            self.area_focus.navigation["pick-project"].focus(window, cx);
        } else {
            return false;
        }
        true
    }

    fn project_focus_key(
        &mut self,
        k: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if k.modifiers.control || k.modifiers.alt || k.modifiers.platform {
            return false;
        }
        let nav = &self.area_focus.navigation;
        let input = self.query.read(cx).focus_handle(cx);
        match self.menu {
            Some(Menu::Projects) => {
                let trigger = &nav["pick-project"];
                let on_trigger = trigger.is_focused(window);
                if k.key == "escape" || on_trigger && matches!(k.key.as_str(), "enter" | "space") {
                    self.act(Act::Dismiss, window, cx);
                    self.area_focus.navigation["pick-project"].focus(window, cx);
                } else if k.key != "tab" {
                    return false;
                } else if k.modifiers.shift && !on_trigger {
                    trigger.focus(window, cx);
                } else if !k.modifiers.shift && on_trigger {
                    input.focus(window, cx);
                } else {
                    self.act(Act::Dismiss, window, cx);
                    if k.modifiers.shift {
                        self.area_focus.navigation["pick-project"].focus(window, cx);
                        window.focus_prev(cx);
                    } else if self.state.scratch_workspace_root.is_some()
                        && self.current().is_some_and(|t| t.project.is_some())
                    {
                        self.area_focus.navigation["without-project"].focus(window, cx);
                    }
                }
            }
            Some(Menu::NewThread) => {
                let back = &nav["project-back"];
                let list = &nav["project-results"];
                if k.key == "tab" {
                    if back.is_focused(window) || k.modifiers.shift && list.is_focused(window) {
                        self.query.update(cx, |q, cx| {
                            q.focus(window, cx);
                            q.select_all(window, cx);
                        });
                    } else if !k.modifiers.shift
                        && input.is_focused(window)
                        && self.menu_scroll.max_offset().y > px(1.)
                    {
                        list.focus(window, cx);
                    } else {
                        back.focus(window, cx);
                    }
                } else if back.is_focused(window) {
                    match k.key.as_str() {
                        "space" | "enter" => self.pop_palette(Menu::NewThread, true, window, cx),
                        "up" | "down" => return true,
                        _ => return false,
                    }
                } else if list.is_focused(window) && k.key == "down" && self.cursor == usize::MAX {
                    // In the list, Down advances from the implicit first
                    // match. In the search field it reveals that match.
                    self.cursor = 0;
                    self.move_menu_selection(false, cx);
                } else {
                    return false;
                }
            }
            _ => return false,
        }
        cx.notify();
        true
    }

    pub(in crate::ui) fn project_picker_key(
        &mut self,
        k: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.menu == Some(Menu::FilterProjects) && self.environment_filter_key(k, window, cx) {
            return true;
        }
        if self.menu != Some(Menu::FilterProjects) && self.query_menu_key(&k.key, window, cx) {
            return true;
        }
        if self.project_focus_key(k, window, cx) {
            return true;
        }
        if self.menu == Some(Menu::Projects)
            && !k.modifiers.modified()
            && matches!(k.key.as_str(), "up" | "down" | "home" | "end")
            && self.menu_scroll.max_offset().y > px(0.)
        {
            self.show_project_scrollbar(cx);
        }
        if matches!(self.menu, Some(Menu::Projects | Menu::FilterProjects))
            && !k.modifiers.modified()
            && matches!(k.key.as_str(), "home" | "end")
        {
            // The combobox moves both the selection and the input caret.
            self.cursor = usize::MAX;
            self.move_menu_selection(k.key == "end", cx);
            cx.notify();
            return !self.query.read(cx).focus_handle(cx).is_focused(window);
        }
        let key = shortcuts::chord(k);
        let pin = self
            .state
            .options
            .keybindings
            .get("thread.pin")
            .map_or("Mod+Shift+P", String::as_str);
        let items = self.items(cx);
        if self.menu == Some(Menu::FilterProjects) {
            if k.key == "escape" {
                self.act(Act::Dismiss, window, cx);
                self.focus_project_trigger(window, cx);
                return true;
            }
            let Some(Act::Filter(Some(project))) = items.get(self.cursor).map(|i| &i.action) else {
                return false;
            };
            let mods = k.modifiers;
            if key == pin {
                self.toggle_picker_pin(project.host, project.id, cx);
                cx.notify();
                return true;
            }
            if mods.control || mods.platform || mods.alt {
                return false;
            }
            if mods.shift && k.key == "enter" {
                self.toggle_project_scope(project.key, window, cx);
                return true;
            }
            if matches!(k.key.as_str(), "menu" | "contextmenu") || (mods.shift && k.key == "f10") {
                self.act(project.settings(), window, cx);
                return true;
            }
            return false;
        }
        if self.menu == Some(Menu::Projects) && self.cursor == usize::MAX {
            return key == pin || k.key == "enter";
        }
        let selected = if self.cursor == usize::MAX {
            0
        } else {
            self.cursor
        };
        if key == pin
            && let Some(item) = items.get(selected)
            && let Some(id) = row_target(item)
        {
            self.toggle_picker_pin(row_host(item), id, cx);
            cx.notify();
            return true;
        }
        if k.key == "enter" && self.cursor == usize::MAX {
            if let Some(row) = items.first() {
                self.activate(row.action.clone(), window, cx);
            }
            return true;
        }
        if self.menu != Some(Menu::NewThread) {
            return false;
        }
        let number = (1..=9).find(|&n| self.jump_binding(n) == key);
        if let Some(n) = number {
            if let Some(row) = items
                .iter()
                .filter(|row| row_target(row).is_some())
                .nth(n - 1)
            {
                self.activate(row.action.clone(), window, cx);
            }
            return true;
        }
        if key == self.binding("chat.newWithoutProject")
            && let Some(row) = items
                .iter()
                .find(|row| matches!(row.action, Act::New(None)))
        {
            self.activate(row.action.clone(), window, cx);
            return true;
        }
        false
    }

    pub(in crate::ui) fn can_pin_project(&self) -> bool {
        self.state
            .client_scopes
            .as_ref()
            .is_none_or(|scopes| scopes.contains(&g3_server::transport::pairing::Scope::Settings))
    }

    pub(in crate::ui) fn toggle_picker_pin(
        &mut self,
        host: Option<EntityId>,
        id: Id,
        cx: &mut Context<Self>,
    ) {
        if let Some(host) = host {
            if let Some(owner) = self.other_host(host, cx) {
                owner.update(cx, |other, cx| {
                    if other.can_pin_project() && other.state.projects.iter().any(|p| p.id == id) {
                        other.toggle_project_pin(id);
                        cx.notify();
                    }
                });
            }
        } else if self.can_pin_project() {
            self.toggle_project_pin(id);
        }
    }

    pub(super) fn picker_pin_button(
        &self,
        host: Option<EntityId>,
        owner: &Self,
        id: Id,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let pinned = owner.project_pinned(id);
        let name = owner.project_name(Some(id));
        self.palette_pin_button(
            format!("pin-project-{host:?}-{id}"),
            &name,
            pinned,
            cx,
            move |this, cx| this.toggle_picker_pin(host, id, cx),
        )
    }

    pub(super) fn palette_pin_button(
        &self,
        key: String,
        name: &str,
        pinned: bool,
        cx: &Context<Self>,
        toggle: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> Stateful<Div> {
        let action = format!("{} {name}", if pinned { "Unpin" } else { "Pin" });
        let binding = self
            .state
            .options
            .keybindings
            .get("thread.pin")
            .map_or("Mod+Shift+P", String::as_str);
        let tip = if binding.is_empty() {
            action.clone()
        } else {
            format!("{action} ({})", shortcuts::label(binding))
        };
        const FILLED_PIN_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24"><path d="M12 17v5" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/><path d="M9 10.76a2 2 0 0 1-1.11 1.79l-1.78.9A2 2 0 0 0 5 15.24V16a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1v-.76a2 2 0 0 0-1.11-1.79l-1.78-.9A2 2 0 0 1 15 10.76V7a1 1 0 0 1 1-1 2 2 0 0 0 0-4H8a2 2 0 0 0 0 4 1 1 0 0 1 1 1z" fill="currentColor" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/></svg>"#;
        row()
            .id(key)
            .group("project-pin")
            .relative()
            .size(px(24.))
            .flex_none()
            .justify_center()
            .rounded(px(6.))
            .aria_label(action)
            .tooltip(move |w, cx| kit::component::tooltip::Tooltip::new(tip.clone()).build(w, cx))
            .cursor_pointer()
            .hover(|s| s.bg(self.over()))
            .when(pinned, |r| {
                r.child(
                    svg()
                        .data(FILLED_PIN_SVG)
                        .size(px(14.))
                        .flex_none()
                        .text_color(self.scheme_color("accent", rgb(0x3265f5)))
                        .group_hover("project-pin", |s| s.opacity(0.)),
                )
                .child(
                    icon("pin-off")
                        .size(px(14.))
                        .absolute()
                        .text_color(self.fg())
                        .opacity(0.)
                        .group_hover("project-pin", |s| s.opacity(1.)),
                )
            })
            .when(!pinned, |r| {
                r.child(
                    icon("pin")
                        .size(px(14.))
                        .text_color(self.dim().opacity(0.65))
                        .group_hover("project-pin", |s| s.text_color(self.fg())),
                )
            })
            .on_click(cx.listener(move |this, _, w, cx| {
                cx.stop_propagation();
                toggle(this, cx);
                this.query.update(cx, |q, cx| q.focus(w, cx));
                cx.notify();
            }))
    }

    fn show_project_scrollbar(&mut self, cx: &mut Context<Self>) {
        self.draft_picker.hide_bar = Some(cx.spawn(async move |weak, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(420))
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.draft_picker.hide_bar = None;
                cx.notify();
            });
        }));
    }

    pub(super) fn project_picker_rows(
        &self,
        menu: Menu,
        items: Vec<Item>,
        max_height: f32,
        narrow: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let scope = menu == Menu::FilterProjects;
        let compact = scope || menu == Menu::Projects;
        let environments = scope
            .then(|| self.environment_filter(max_height, narrow, cx))
            .flatten();
        let badges = if scope {
            self.scope_badges(cx)
        } else {
            HashMap::new()
        };
        let max_height = (max_height - environments.as_ref().map_or(0., |(_, h)| *h)).max(0.);
        let mut list = col()
            .id("project-results")
            .max_h(px(max_height))
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.menu_scroll)
            .when(!compact, |s| {
                s.track_focus(&self.area_focus.navigation["project-results"])
                    .focus_visible(|s| s.rounded(px(5.)).shadow(self.project_focus_outline()))
            })
            .p(px(if compact { 4. } else { 8. }))
            .when(!compact && self.menu_scroll.max_offset().y > px(1.), |s| {
                s.pr(px(14.))
            })
            .when(compact, |d| d.pt(px(5.)));
        if items.is_empty() {
            list = list.child(
                row()
                    .h(px(if compact && narrow {
                        32.
                    } else if compact {
                        28.
                    } else {
                        84.
                    }))
                    .when(compact && narrow, |s| s.text_size(px(16.)))
                    .justify_center()
                    .text_color(self.dim())
                    .child("No matching projects."),
            );
        }
        let mut number = 0;
        let others = self.other_hosts(cx);
        // Count duplicate project names across the whole picker so colliding
        // basenames (e.g. a/dup vs b/dup) stay disambiguated even when filtered.
        let mut duplicate_peers: HashMap<String, Vec<(Option<EntityId>, &std::path::Path)>> =
            HashMap::new();
        if scope {
            for target in &self.draft_picker.scope {
                let id = target.id;
                let owner = if let Some(host) = target.host {
                    let Some(&(_, owner)) = others.iter().find(|(h, _)| *h == host) else {
                        continue;
                    };
                    owner
                } else {
                    self
                };
                if id.is_nil() {
                    continue;
                }
                if let Some(p) = owner.state.projects.iter().find(|p| p.id == id) {
                    duplicate_peers
                        .entry(search_text(owner.group_label(id)))
                        .or_default()
                        .push((target.host, p.path.as_path()));
                }
            }
        } else if menu == Menu::Projects {
            for group in self.picker_groups(false, cx) {
                if let Some(p) = group.project {
                    duplicate_peers
                        .entry(search_text(group.owner.group_label(p.id)))
                        .or_default()
                        .push((group.host, p.path.as_path()));
                }
            }
        }
        for (i, item) in items.into_iter().enumerate() {
            let id = row_target(&item);
            let host = row_host(&item);
            let scope_target = if let Act::Filter(target) = &item.action {
                *target
            } else {
                None
            };
            let owner = if let Some(host) = host {
                let Some((_, owner)) = others.iter().find(|(id, _)| *id == host) else {
                    continue;
                };
                *owner
            } else {
                self
            };
            let compact_subtitle = if compact
                && let Some(id) = id
                && !id.is_nil()
                && let Some(project) = owner.state.projects.iter().find(|p| p.id == id)
                && let Some(peers) = duplicate_peers.get(&search_text(&item.title))
                && peers.len() > 1
            {
                let peer_paths = peers.iter().map(|(_, p)| *p).collect::<Vec<_>>();
                let mut sub = compact_parent_path(project.path.as_path(), &peer_paths);
                let same_path_other_host = peers
                    .iter()
                    .any(|(peer_host, peer_path)| *peer_host != host && *peer_path == project.path);
                if same_path_other_host {
                    let location = if owner.client.remote {
                        owner.desktop_host_name(cx)
                    } else {
                        "Local".into()
                    };
                    sub = format!("{location} · {sub}");
                }
                Some(sub)
            } else {
                None
            };
            let detail = !compact && id.is_some();
            let focused = if !compact && self.cursor == usize::MAX {
                i == 0
            } else {
                self.cursor == i
            };
            let mut entry = col().flex_none().w_full();
            if !compact && i == 0 {
                entry = entry.child(
                    row()
                        .h(px(28.))
                        .px(px(8.))
                        .text_size(px(12.))
                        .text_color(self.dim())
                        .font_weight(weight())
                        .child("Projects"),
                );
            }
            let mut row = self
                .button_base(format!("choose-project-{i}"), item.action, cx)
                .justify_start()
                .w_full()
                .font_weight(FontWeight::NORMAL)
                .gap(px(8.))
                .px(px(8.))
                .h(px(if detail {
                    48.
                } else if !scope && item.icon == "folder-plus" {
                    if narrow { 32. } else { 28. }
                } else if compact && narrow {
                    36.
                } else {
                    32.
                }))
                .when(
                    (menu == Menu::Projects && id.is_some())
                        || (scope && compact_subtitle.is_some()),
                    |s| {
                        s.h_auto()
                            .min_h(px(if narrow { 36. } else { 32. }))
                            .py(px(4.))
                    },
                )
                .rounded(px(if compact { 4. } else { 8. }))
                .when(
                    menu == Menu::Projects
                        && !focused
                        && host.is_none()
                        && id.is_some()
                        && id == self.current().and_then(|t| t.project),
                    |s| s.bg(self.fg().opacity(0.06)),
                )
                .when(
                    self.cursor == i
                        || (menu == Menu::Projects && self.draft_picker.hovered == Some(i)),
                    |s| {
                        s.bg(if compact {
                            if self.state.options.light {
                                self.scheme_color("over", rgb(0xeaeaea))
                            } else {
                                self.scheme_color("over", rgb(0x242424))
                            }
                        } else if self.state.options.light {
                            self.scheme_color("over", rgb(0xf4f4f5))
                        } else {
                            rgb(0x0a0a0a)
                        })
                    },
                )
                .when(menu == Menu::Projects, |r| {
                    // Moving the keyboard highlight leaves the stationary
                    // pointer's hover fill in place, but moves the pin button.
                    r.hover_listener_mode(HoverListenerMode::InputModalityIndependent)
                        .on_hover(cx.listener(move |this, inside: &bool, _, cx| {
                            if *inside {
                                this.draft_picker.hovered = Some(i);
                            } else if this.draft_picker.hovered == Some(i) {
                                this.draft_picker.hovered = None;
                            }
                            // Leaving a hovered project clears the highlight.
                            // Keep a selection made with the arrow keys.
                            if !*inside && this.cursor == i && !this.menu_navigated {
                                this.cursor = usize::MAX;
                            }
                            cx.notify();
                        }))
                })
                .on_mouse_move(cx.listener(move |this, _, _, cx| {
                    if menu == Menu::Projects {
                        this.menu_navigated = false;
                    }
                    if this.cursor != i {
                        this.cursor = i;
                        cx.notify();
                    }
                }));
            if item.icon == "folder-plus" {
                row = row.child(icon("folder-plus").text_color(self.dim()));
            } else if scope {
                let selected = scope_target.map_or_else(
                    || self.project_filter.is_empty() || self.draft_picker.scope.is_empty(),
                    |p| self.project_filter.contains(&p.key),
                );
                row = row.child(
                    div()
                        .size(px(16.))
                        .relative()
                        .flex_none()
                        .when_some(id, |r, id| r.child(owner.project_badge_at(Some(id), 16.)))
                        .when(id.is_none(), |r| {
                            r.child(icon("folder").text_color(self.dim()))
                        })
                        .when(selected, |r| {
                            r.child(
                                super::row()
                                    .absolute()
                                    .bottom(px(-6.))
                                    .right(px(-6.))
                                    .rounded_full()
                                    .size(px(16.))
                                    .border_2()
                                    .border_color(self.surface())
                                    .bg(self.scheme_color("accent", rgb(0x3265f5)))
                                    .justify_center()
                                    .child(icon("check").size(px(9.)).text_color(rgb(0xffffff))),
                            )
                        }),
                );
            } else {
                row = row.child(
                    owner
                        .project_badge(id)
                        .size(px(16.))
                        .when(
                            id.is_some_and(|id| {
                                owner
                                    .state
                                    .projects
                                    .iter()
                                    .any(|p| p.id == id && p.badge.is_none())
                            }),
                            |r| r.text_size(px(8.)),
                        )
                        .when(detail, |r| r.mb(px(16.))),
                );
            }
            let title = item.title;
            let name = col()
                .flex_1()
                .min_w_0()
                .when(scope && focused && id.is_some(), |s| s.ml(px(8.)))
                .child(
                    super::row()
                        .min_w_0()
                        .gap(px(8.))
                        .child(
                            div()
                                .min_w_0()
                                .line_height(px(20.))
                                .when(menu == Menu::Projects, |s| {
                                    s.whitespace_normal()
                                        .line_clamp(2)
                                        .text_ellipsis()
                                        .max_h(px(40.))
                                })
                                .when(menu != Menu::Projects, |s| s.truncate())
                                .child(title.clone()),
                        )
                        .when_some(
                            scope_target.and_then(|p| badges.get(&p.key)),
                            |r, (glyph, hint)| {
                                let key = format!("scope-machine-{i}");
                                let badge = div()
                                    .id(key.clone())
                                    .aria_label(hint.clone())
                                    .flex_none()
                                    .child(icon(glyph).size(px(14.)).text_color(self.dim()));
                                r.child(self.with_hint(badge, key, hint.clone(), true, cx))
                            },
                        ),
                )
                .when(detail, |s| {
                    let current = host.is_none() && self.current().is_some_and(|t| t.project == id);
                    s.child(
                        super::row()
                            .min_w_0()
                            .gap(px(4.))
                            .text_size(px(12.))
                            .line_height(px(16.))
                            .text_color(self.dim().opacity(0.72))
                            .when(current, |r| r.child(div().flex_none().child("Current ·")))
                            .when(owner.client.remote, |r| {
                                r.child(icon(owner.machine_glyph()).size(px(12.)).flex_none())
                            })
                            .child(div().truncate().child(item.hint.clone())),
                    )
                })
                .when_some(compact_subtitle.clone(), |s, subtitle| {
                    s.child(
                        div()
                            .text_size(px(12.))
                            .line_height(px(16.))
                            .text_color(self.dim().opacity(0.72))
                            .truncate()
                            .child(subtitle),
                    )
                });
            row = if menu == Menu::Projects {
                let trigger = format!("draft-project-label-{i}");
                let label_tip = compact_subtitle
                    .as_ref()
                    .map_or_else(|| title.clone(), |sub| format!("{title} · {sub}"));
                row.child(
                    self.with_hint(name.id(trigger.clone()), trigger, label_tip, true, cx)
                        .hover_listener_mode(HoverListenerMode::InputModalityIndependent),
                )
            } else {
                row.child(name)
            };
            if let Some(id) = id {
                if let Some(project) = scope_target {
                    row = row.on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, _, w, cx| {
                            cx.stop_propagation();
                            this.act(project.settings(), w, cx);
                        }),
                    );
                    if focused {
                        let tip = format!("Project settings for {}", owner.project_name(Some(id)));
                        row = row.gap(px(0.)).child(
                            self.button(format!("scope-settings-{id}"), project.settings(), cx)
                                .aria_label(tip.clone())
                                .size(px(24.))
                                .p_0()
                                .rounded(px(6.))
                                .tooltip(move |w, cx| {
                                    kit::component::tooltip::Tooltip::new(tip.clone()).build(w, cx)
                                })
                                .child(icon("settings").size(px(14.)).text_color(self.dim())),
                        );
                    }
                }
                row = if owner.can_pin_project() && (focused || owner.project_pinned(id)) {
                    row.child(self.picker_pin_button(host, owner, id, cx))
                } else {
                    row.child(div().size(px(24.)).flex_none())
                };
                if menu == Menu::Projects && item.icon != "project-target" {
                    let trigger = format!("draft-project-host-{i}");
                    let badge = div()
                        .id(trigger.clone())
                        .aria_label(item.hint.clone())
                        .flex_none()
                        .child(icon(item.icon).size(px(14.)).text_color(self.dim()));
                    row = row.child(self.with_hint(badge, trigger, item.hint, true, cx));
                }
            }
            if !compact {
                let binding = if id.is_some() {
                    number += 1;
                    self.jump_binding(number)
                } else {
                    self.binding("chat.newWithoutProject").to_owned()
                };
                if !binding.is_empty() {
                    row = row.child(layout::shortcut_caps(&binding).text_color(self.dim()));
                }
            }
            list = list.child(entry.child(row));
        }
        if let Some((footer, _)) = environments {
            return col()
                .min_h_0()
                .child(self.menu_results(list, false, cx))
                .child(footer)
                .into_any_element();
        }
        if menu != Menu::Projects {
            return self.menu_results(list, !compact, cx).into_any_element();
        }
        let bar = self.draft_picker.list_hovered || self.draft_picker.hide_bar.is_some();
        div()
            .relative()
            .min_h_0()
            .child(list.on_scroll(cx.listener(|_, _, _, cx| cx.notify())))
            .child(settings::scroll_fade(
                self.menu_scroll.clone(),
                self.surface(),
            ))
            .when(bar, |s| {
                s.child(
                    div()
                        .absolute()
                        .top(px(5.))
                        .bottom_0()
                        .right(px(1.))
                        .w(px(6.))
                        .child(
                            settings::settings_scrollbar(&self.menu_scroll).viewport_from_layout(),
                        ),
                )
            })
            .id("draft-project-list")
            .hover_listener_mode(HoverListenerMode::InputModalityIndependent)
            .on_hover(cx.listener(|this, inside: &bool, _, cx| {
                this.draft_picker.list_hovered = *inside;
                if !*inside {
                    this.show_project_scrollbar(cx);
                }
                cx.notify();
            }))
            .into_any_element()
    }
}
