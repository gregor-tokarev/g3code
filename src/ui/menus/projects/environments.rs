//! Device-local project and environment filters. A server can appear and
//! disappear while the menu is open. Store route keys, never live entity IDs,
//! addresses or pairing credentials, in the sidebar preferences.
use super::*;
use sha2::{Digest, Sha256};

#[derive(Clone, Copy)]
pub(in crate::ui) struct ScopeProject {
    pub host: Option<EntityId>,
    pub id: Id,
    pub key: Id,
}

impl ScopeProject {
    pub(super) fn settings(self) -> Act {
        self.host
            .map_or(Act::ProjectSettings(Some(self.id)), |host| {
                Act::HostProjectSettings(host, self.id)
            })
    }
}

#[derive(Default)]
pub(super) struct Filter {
    expanded: bool,
    cursor: Option<usize>,
    scroll: ScrollHandle,
}

struct Environment {
    key: String,
    label: String,
    local: bool,
    visible: bool,
    glyph: &'static str,
}

fn environment_label(selected: &[&Environment]) -> String {
    match selected {
        [] => "No environments".into(),
        [one] => one.label.clone(),
        many => format!("{} environments", many.len()),
    }
}

impl Workspace {
    pub(in crate::ui) fn sidebar_visible(&self) -> bool {
        self.device_sidebar.visible(&self.environment_key)
    }

    // A shared repository can be represented by different projects after a
    // host switch. Unrelated folders, even in copied databases, stay distinct.
    fn scope_identity(&self, p: &Project) -> Id {
        let mut digest = Sha256::new();
        if let Some((repo, path)) = self.project_group_key(p) {
            digest.update(b"repository\0");
            digest.update(repo.as_bytes());
            digest.update([0]);
            digest.update(path.as_bytes());
        } else {
            digest.update(self.environment_key.as_bytes());
            digest.update(p.id.as_bytes());
        }
        Id::from_bytes(digest.finalize()[..16].try_into().unwrap())
    }

    pub(in crate::ui) fn scope_key(&self, id: Id) -> Id {
        self.draft_picker.scope_keys.get(&id).copied().unwrap_or(id)
    }

    pub(in crate::ui) fn normalize_project_filters(&mut self) {
        let keys: HashMap<_, _> = self
            .state
            .projects
            .iter()
            .map(|p| (p.id, self.scope_identity(p)))
            .collect();
        let old = std::mem::replace(&mut self.draft_picker.scope_keys, keys);
        if self.project_filter.is_empty() || old.is_empty() {
            return;
        }
        let mut revised = Vec::new();
        for key in self.project_filter.iter().copied() {
            let mapped = old
                .iter()
                .filter(|(_, prev)| **prev == key)
                .filter_map(|(id, _)| self.draft_picker.scope_keys.get(id).copied())
                .collect::<Vec<_>>();
            if mapped.is_empty() {
                revised.push(key);
            } else {
                revised.extend(mapped);
            }
        }
        let mut seen = HashSet::new();
        revised.retain(|k| seen.insert(*k));
        if revised != self.project_filter {
            self.project_filter = revised;
            self.save_project_filter();
        }
    }

    pub(in crate::ui) fn in_owner_scope(&self, owner: &Workspace, project: Option<Id>) -> bool {
        owner.sidebar_visible()
            && (self.project_filter.is_empty()
                || self
                    .project_filter
                    .contains(&owner.scope_key(project.unwrap_or_default())))
    }

    pub(in crate::ui) fn visible_scope_projects(&self, cx: &App) -> Vec<ScopeProject> {
        self.sidebar_projects(&self.other_hosts(cx))
            .into_iter()
            .map(|(project, _, _)| project)
            .collect()
    }

    // Project folders and the filter must agree on order and on which copy
    // of a repository to use, independent of the foreground conversation.
    pub(in crate::ui) fn sidebar_projects<'a>(
        &'a self,
        peers: &[(EntityId, &'a Workspace)],
    ) -> Vec<(ScopeProject, &'a Workspace, bool)> {
        self.ordered_scope_projects(peers, true)
    }

    pub(super) fn ordered_scope_projects<'a>(
        &'a self,
        peers: &[(EntityId, &'a Workspace)],
        visible_only: bool,
    ) -> Vec<(ScopeProject, &'a Workspace, bool)> {
        let mut hosts = std::iter::once((None, self))
            .chain(peers.iter().map(|&(id, o)| (Some(id), o)))
            .filter(|(_, owner)| !visible_only || owner.sidebar_visible())
            .collect::<Vec<_>>();
        hosts.sort_by_key(|(_, owner)| (owner.client.remote, &owner.environment_key));
        let order = self.project_order();
        let mut slots = HashMap::new();
        let mut projects: Vec<(ScopeProject, &Workspace, bool)> = Vec::new();
        let mut activity = HashMap::<Id, i64>::new();
        for &(host, owner) in &hosts {
            if hosts.len() > 1 && order == "Last user message" {
                for t in owner
                    .state
                    .threads
                    .iter()
                    .filter(|t| !t.unsent && t.section != Section::Archived)
                {
                    let key = owner.scope_key(t.project.unwrap_or_default());
                    let last = activity.entry(key).or_default();
                    *last = (*last).max(t.latest_user_at.unwrap_or(t.updated));
                }
            }
            for id in owner.scope_project_ids() {
                let key = owner.scope_key(id);
                let pinned = owner.project_pinned(id);
                let entry = (ScopeProject { host, id, key }, owner, pinned);
                let slot = *slots.entry(key).or_insert(projects.len());
                if slot == projects.len() {
                    projects.push(entry);
                } else if pinned && !projects[slot].2 {
                    projects[slot] = entry;
                }
            }
        }
        if hosts.len() > 1 {
            let ranks = self.device_sidebar.manual_ranks();
            projects.sort_by_cached_key(|&(p, owner, pinned)| {
                let rank = if order == "Manual" {
                    ranks.get(&p.key).copied().unwrap_or(usize::MAX)
                } else {
                    0
                };
                let name = matches!(order, "Alphabetical" | "Last user message").then(|| {
                    owner
                        .group_label_on(p.id, hosts.iter().map(|(_, o)| *o))
                        .to_lowercase()
                });
                let time = if matches!(order, "Last user message" | "Created at" | "Manual") {
                    let created = owner
                        .state
                        .projects
                        .iter()
                        .find(|pr| pr.id == p.id)
                        .map_or_else(
                            || {
                                owner
                                    .preference("scratch-project.created", "")
                                    .parse::<i64>()
                                    .unwrap_or_default()
                            },
                            |pr| pr.updated,
                        );
                    if order == "Manual" {
                        created.saturating_neg()
                    } else if order == "Created at" {
                        created
                    } else {
                        activity.get(&p.key).copied().unwrap_or_else(|| {
                            created.max(
                                owner
                                    .preference(&format!("project.pin-updated.{}", p.id), "")
                                    .parse()
                                    .unwrap_or_default(),
                            )
                        })
                    }
                } else {
                    0
                };
                (!pinned, rank, std::cmp::Reverse(time), name)
            });
        }
        projects
    }

    fn scope_environments(&self, cx: &App) -> Vec<Environment> {
        let mut rows = std::iter::once(self)
            .chain(self.other_hosts(cx).into_iter().map(|(_, owner)| owner))
            .filter(|owner| !owner.client.chooser)
            .map(|owner| Environment {
                key: owner.environment_key.clone(),
                label: owner.desktop_host_name(cx),
                local: !owner.client.remote,
                visible: owner.sidebar_visible(),
                glyph: owner.machine_glyph(),
            })
            .collect::<Vec<_>>();
        rows.sort_by_cached_key(|e| (!e.local, e.label.to_lowercase(), e.key.clone()));
        if rows.len() == 1 && rows[0].visible {
            rows.clear();
        }
        rows
    }

    pub(super) fn environment_filter_label(&self, cx: &App) -> Option<String> {
        let rows = self.scope_environments(cx);
        if rows.iter().all(|e| e.visible) {
            return None;
        }
        Some(environment_label(
            &rows.iter().filter(|e| e.visible).collect::<Vec<_>>(),
        ))
    }

    pub(super) fn scope_badges(&self, cx: &App) -> HashMap<Id, (&'static str, String)> {
        let owners = self
            .search_hosts(cx)
            .into_iter()
            .filter(|o| o.sidebar_visible())
            .collect::<Vec<_>>();
        if owners
            .iter()
            .filter(|o| o.has_scratch_project() || !o.state.projects.is_empty())
            .count()
            < 2
        {
            return HashMap::new();
        }
        let mut local = HashSet::new();
        let mut remotes = HashMap::<Id, Vec<(String, &'static str)>>::new();
        for owner in owners {
            for id in owner.scope_project_ids() {
                let key = owner.scope_key(id);
                if owner.client.remote {
                    remotes
                        .entry(key)
                        .or_default()
                        .push((owner.desktop_host_name(cx), owner.machine_glyph()));
                } else {
                    local.insert(key);
                }
            }
        }
        remotes
            .into_iter()
            .map(|(key, mut hosts)| {
                hosts.sort();
                hosts.dedup_by(|a, b| a.0 == b.0);
                let prefix = if local.contains(&key) {
                    "Also on"
                } else {
                    "On"
                };
                let glyph = hosts[0].1;
                let names = hosts
                    .into_iter()
                    .map(|h| h.0)
                    .collect::<Vec<_>>()
                    .join(", ");
                (key, (glyph, format!("{prefix} {names}")))
            })
            .collect()
    }

    pub(in crate::ui) fn begin_project_scope(&mut self, cx: &App) {
        self.draft_picker.scope = self.visible_scope_projects(cx);
        self.draft_picker.environments = Filter {
            expanded: self.scope_environments(cx).iter().any(|e| !e.visible),
            ..Default::default()
        };
    }

    pub(in crate::ui) fn update_connected_projects(&mut self, cx: &App) {
        let saved = self
            .device_sidebar
            .filter()
            .unwrap_or_else(|| self.project_filter.clone());
        let open = self.menu == Some(Menu::FilterProjects);
        if !open && saved.is_empty() && self.project_filter.is_empty() {
            return;
        }
        let available = self.visible_scope_projects(cx);
        // A missing host should not leave the user trapped in an empty
        // sidebar. Retain the device selection so it can reconnect later.
        let mut next = saved;
        if self.sidebar_visible()
            || self
                .other_hosts(cx)
                .iter()
                .any(|(_, o)| o.sidebar_visible())
        {
            next.retain(|key| available.iter().any(|p| p.key == *key));
        }
        if self.project_filter != next {
            self.project_filter = next;
            self.settled_page = None;
            self.thread_selection.clear();
        }
        if open {
            self.draft_picker.scope = available;
            self.cursor = self.scope_cursor();
        }
    }

    pub(in crate::ui) fn show_all_environments(&mut self, cx: &mut Context<Self>) {
        self.set_environments(None, true, cx);
    }

    fn change_environments(&mut self, key: Option<&str>, cx: &mut Context<Self>) {
        let visible = self
            .scope_environments(cx)
            .iter()
            .any(|e| key.is_none_or(|k| k == e.key) && !e.visible);
        self.set_environments(key, visible, cx);
    }

    fn set_environments(&mut self, key: Option<&str>, visible: bool, cx: &mut Context<Self>) {
        let environments = self.scope_environments(cx);
        let keys = environments
            .iter()
            .filter(|e| key.is_none_or(|k| k == e.key))
            .map(|e| e.key.clone())
            .collect::<Vec<_>>();
        self.device_sidebar.set_visible(&keys, visible);
        self.draft_picker.scope = self.visible_scope_projects(cx);
        // Preserve selected projects while every machine is hidden.
        if environments
            .iter()
            .any(|e| self.device_sidebar.visible(&e.key))
        {
            self.project_filter
                .retain(|id| self.draft_picker.scope.iter().any(|p| p.key == *id));
        }
        self.save_project_filter();
        self.cursor = self.scope_cursor();
        self.thread_selection.clear();
        self.thread_hint.clear();
        self.area_focus.row_scroll.set_offset(Point::default());
        self.menu_scroll.set_offset(Point::default());
        self.refresh_thread_search(cx);
        cx.notify();
    }

    pub(super) fn environment_filter_key(
        &mut self,
        k: &Keystroke,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let current = self.draft_picker.environments.cursor;
        if current.is_none() && k.key != "tab" {
            return false;
        }
        let rows = self.scope_environments(cx);
        if rows.is_empty() {
            return false;
        }
        let last = if self.draft_picker.environments.expanded {
            rows.len() + 1
        } else {
            0
        };
        let cursor = match (k.key.as_str(), current) {
            ("tab", None) => Some(if k.modifiers.shift { last } else { 0 }),
            ("tab", Some(i)) if k.modifiers.shift => i.checked_sub(1),
            ("tab", Some(i)) => (i < last).then_some(i + 1),
            ("up", Some(i)) => Some(if i == 0 { last } else { i - 1 }),
            ("down", Some(i)) => Some((i + 1) % (last + 1)),
            ("home", Some(_)) => Some(0),
            ("end", Some(_)) => Some(last),
            ("enter" | "space", Some(0)) => {
                self.draft_picker.environments.expanded = !self.draft_picker.environments.expanded;
                Some(0)
            }
            ("enter" | "space", Some(i)) => {
                if i == 1 {
                    self.change_environments(None, cx);
                } else if let Some(e) = rows.get(i - 2) {
                    self.change_environments(Some(&e.key), cx);
                }
                Some(i.min(last))
            }
            ("escape", _) => return false,
            (_, Some(_)) => None,
            _ => return false,
        };
        self.draft_picker.environments.cursor = cursor;
        if let Some(i) = cursor {
            self.focus.focus(w, cx);
            if i > 0 {
                self.draft_picker.environments.scroll.scroll_to_item(i - 1);
            }
        } else {
            self.query.update(cx, |q, cx| q.focus(w, cx));
        }
        cx.notify();
        true
    }

    pub(super) fn environment_filter(
        &self,
        max_height: f32,
        narrow: bool,
        cx: &Context<Self>,
    ) -> Option<(Div, f32)> {
        let rows = self.scope_environments(cx);
        if rows.is_empty() {
            return None;
        }
        let state = &self.draft_picker.environments;
        let selected = rows.iter().filter(|e| e.visible).collect::<Vec<_>>();
        let all = selected.len() == rows.len();
        let label = if all {
            "All environments".into()
        } else {
            environment_label(&selected)
        };
        let h = if narrow { 32. } else { 28. };
        let list_height = if state.expanded {
            ((rows.len() + 1) as f32 * h)
                .min(224.)
                .min((max_height - h - 49.).max(0.))
        } else {
            0.
        };
        let hover = self.over();
        let entry = |index: usize| {
            row()
                .id(("sidebar-environment", index))
                .h(px(h))
                .w_full()
                .px(px(8.))
                .gap(px(8.))
                .rounded(px(4.))
                .cursor_pointer()
                .flex_none()
                .hover(move |s| s.bg(hover))
                .when(state.cursor == Some(index), |s| {
                    s.shadow(self.inset_focus_ring(2.))
                })
                .on_mouse_down(MouseButton::Left, |_, w, cx| {
                    w.prevent_default();
                    cx.stop_propagation();
                })
        };
        let mut body = col()
            .border_t_1()
            .border_color(self.edge())
            .flex_none()
            .p(px(4.))
            .child(
                entry(0)
                    .aria_label(label.clone())
                    .on_click(cx.listener(|this, _, w, cx| {
                        let state = &mut this.draft_picker.environments;
                        state.expanded = !state.expanded;
                        state.cursor = None;
                        this.query.update(cx, |q, cx| q.focus(w, cx));
                        cx.notify();
                    }))
                    .child(icon("server").size(px(16.)).text_color(self.dim()))
                    .child(div().flex_1().min_w_0().truncate().child(label))
                    .child(
                        icon(if state.expanded {
                            "chevron-up"
                        } else {
                            "chevron-down"
                        })
                        .size(px(14.))
                        .text_color(self.dim()),
                    ),
            );
        if state.expanded {
            let mut list = col()
                .id("environment-choices")
                .aria_label("Filter environments")
                .max_h(px(list_height))
                .overflow_y_scroll()
                .track_scroll(&state.scroll);
            for (i, e) in std::iter::once(None)
                .chain(rows.iter().map(Some))
                .enumerate()
            {
                let checked = e.map_or(all, |e| e.visible);
                let partial = e.is_none() && !all && !selected.is_empty();
                let label = e.map_or("All environments", |e| &e.label).to_string();
                let key = e.map(|e| e.key.clone());
                let accent = self.scheme_color("accent", rgb(0x346bf1));
                list = list.child(
                    entry(i + 1)
                        .aria_label(label.clone())
                        .on_click(cx.listener(move |this, _, w, cx| {
                            this.draft_picker.environments.cursor = None;
                            this.change_environments(key.as_deref(), cx);
                            this.query.update(cx, |q, cx| q.focus(w, cx));
                        }))
                        .child(
                            row()
                                .size(px(14.))
                                .flex_none()
                                .justify_center()
                                .rounded(px(4.))
                                .border_1()
                                .border_color(self.dim())
                                .when(checked, |s| {
                                    s.border_color(accent).bg(accent).child(
                                        icon("check").size(px(11.)).text_color(rgb(0xffffff)),
                                    )
                                })
                                .when(partial, |s| {
                                    s.bg(hover)
                                        .child(icon("minus").size(px(11.)).text_color(self.fg()))
                                }),
                        )
                        .when_some(e, |s, e| {
                            s.child(icon(e.glyph).size(px(14.)).text_color(self.dim()))
                        })
                        .child(div().flex_1().min_w_0().truncate().child(label))
                        .when(e.is_some_and(|e| e.local), |s| {
                            s.child(small().text_color(self.dim()).child("This machine"))
                        }),
                );
            }
            body = body.child(list);
        }
        Some((body, h + 9. + list_height))
    }
}

impl Workspace {
    pub(in crate::ui) fn refresh_sidebar_grouping(&mut self, cx: &mut Context<Self>) {
        // Preserve all selected copies of a repository when grouping changes,
        // even if those copies are represented by different server UUIDs.
        let mut replacements = HashMap::<Id, Vec<Id>>::new();
        let mut refresh = |owner: &mut Workspace| {
            owner
                .device_sidebar
                .apply(&owner.environment_key, &mut owner.state.options);
            let prior = std::mem::take(&mut owner.draft_picker.scope_keys);
            owner.normalize_project_filters();
            for (id, old) in prior {
                if let Some(&key) = owner.draft_picker.scope_keys.get(&id) {
                    replacements.entry(old).or_default().push(key);
                }
            }
        };
        refresh(self);
        let peers = self
            .other_hosts(cx)
            .into_iter()
            .filter_map(|(host, _)| self.other_host(host, cx))
            .collect::<Vec<_>>();
        for view in peers {
            view.update(cx, |owner, _| refresh(owner));
        }
        let mut seen = HashSet::new();
        let revised = self
            .project_filter
            .iter()
            .flat_map(|key| {
                replacements
                    .get(key)
                    .map_or(std::slice::from_ref(key), Vec::as_slice)
            })
            .copied()
            .filter(|key| seen.insert(*key))
            .collect::<Vec<_>>();
        if revised != self.project_filter {
            self.project_filter = revised;
            self.save_project_filter();
        }
        cx.notify();
    }
}
