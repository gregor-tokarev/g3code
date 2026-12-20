use super::*;
use std::cmp::Reverse;

type Choice = (&'static str, &'static str);
const SORTS: &[Choice] = &[
    ("Merge readiness", "list-checks"),
    ("Blocked on me", "user-lock"),
    ("Recently updated", "clock"),
    ("Newest shown", "calendar-arrow-down"),
    ("Oldest shown", "calendar-arrow-up"),
    ("Largest shown", "maximize-2"),
    ("Smallest shown", "minimize-2"),
];
const ISSUES: &[Choice] = &[
    ("State", "circle-dot"),
    ("Involvement", "users"),
    ("Projects", "folder-git-2"),
    ("Labels", "tag"),
    ("Assignee", "user"),
];
const PULLS: &[Choice] = &[
    ("State", PULL_REQUEST_ICON),
    ("Involvement", "layers"),
    ("Author", "user"),
    ("Labels", "tag"),
    ("Draft", "layers"),
    ("Review", "layers"),
    ("Checks", "layers"),
    ("Project", "layers"),
];
fn initial(field: &str, pulls: bool) -> &'static str {
    match field {
        "State" => "Open",
        "Involvement" if !pulls => "Everyone",
        "Author" | "Assignee" => "Anyone",
        "Labels" => "Any",
        "Project" | "Projects" => "All projects",
        _ => "All",
    }
}
fn has(item: &Value, field: &str, prop: &str, text: &str) -> bool {
    !text.is_empty()
        && item[field].as_array().into_iter().flatten().any(|v| {
            v[prop]
                .as_str()
                .is_some_and(|s| s.eq_ignore_ascii_case(text))
        })
}
pub(super) fn involved(item: &Value, role: &str) -> bool {
    let viewer = item["viewer"].as_str().unwrap_or_default();
    match role {
        "Authored" | "Opened by me" => !viewer.is_empty() && item["author"]["login"] == viewer,
        "Reviewing" => has(item, "reviewRequests", "login", viewer),
        "Assigned to me" => has(item, "assignees", "login", viewer),
        "Mentioning me" => item["mentioned"] == true,
        _ => true,
    }
}
pub(super) fn project_host(project: &Project) -> Option<String> {
    let target = project.repository.as_ref()?.prompt_link_target()?;
    if let Some(rest) = target.strip_prefix("https://") {
        rest.split('/').next().map(|h| h.to_ascii_lowercase())
    } else {
        Some("github.com".to_owned())
    }
}

fn row_host(item: &Value) -> Option<String> {
    let url = item["url"].as_str()?;
    url::Url::parse(url)
        .ok()?
        .host_str()
        .map(|h| h.to_ascii_lowercase())
}

pub(super) fn host_label(host: &str) -> String {
    match host.to_ascii_lowercase().as_str() {
        "github.com" => "GitHub".to_owned(),
        "gitlab.com" => "GitLab".to_owned(),
        "bitbucket.org" => "Bitbucket".to_owned(),
        _ => host.to_owned(),
    }
}

impl View {
    fn matches(&self, row: &Value, project: &str, query: &str) -> bool {
        if let Some(host) = &self.host
            && !row_host(row).is_some_and(|h| h.eq_ignore_ascii_case(host))
        {
            return false;
        }
        if !self
            .labels
            .iter()
            .all(|name| has(row, "labels", "name", name))
        {
            return false;
        }
        let state = row["state"].as_str().unwrap_or_default();
        if !self
            .filters
            .get("State")
            .map_or("Open", String::as_str)
            .eq_ignore_ascii_case(state)
            && self.filters.get("State").is_none_or(|s| s != "All")
        {
            return false;
        }
        if !self
            .filters
            .iter()
            .all(|(field, value)| match field.as_str() {
                "Involvement" => involved(row, value),
                "Author" => row["author"]["login"] == *value,
                "Labels" => has(row, "labels", "name", value),
                "Draft" => row["isDraft"] == (value == "Drafts only"),
                "Assignee" => has(row, "assignees", "login", value),
                "Project" | "Projects" => value == project,
                "Checks" => row["checks"] == *value,
                "Review" if value == "No reviews" => row["reviewDecision"]
                    .as_str()
                    .unwrap_or_default()
                    .is_empty(),
                "Review" => row["reviewDecision"] == value.to_uppercase().replace(' ', "_"),
                _ => true,
            })
        {
            return false;
        }
        query.split_whitespace().all(|term| {
            if let Some(label) = term.strip_prefix("label:") {
                return has(row, "labels", "name", label);
            }
            let author = row["author"]["login"]
                .as_str()
                .unwrap_or_default()
                .to_lowercase();
            if let Some(name) = term.strip_prefix("author:") {
                return author == name;
            }
            row["title"]
                .as_str()
                .unwrap_or_default()
                .to_lowercase()
                .contains(term)
                || author.contains(term)
                || row["number"]
                    .as_u64()
                    .is_some_and(|n| term.trim_start_matches('#').parse::<u64>() == Ok(n))
                || project.to_lowercase().contains(term)
        })
    }
    pub(super) fn visible<'a>(
        &self,
        page: &'a Inbox,
        projects: &[Project],
    ) -> Vec<&'a (Id, Value)> {
        let query = self.query.to_lowercase();
        let mut rows = page
            .rows
            .iter()
            .filter(|(id, item)| {
                if self.hidden_projects.contains(id) {
                    return false;
                }
                let name = projects
                    .iter()
                    .find(|p| p.id == *id)
                    .map_or("", |p| p.name.as_str());
                self.matches(item, name, &query)
            })
            .collect::<Vec<_>>();
        let size =
            |v: &Value| v["additions"].as_u64().unwrap_or(0) + v["deletions"].as_u64().unwrap_or(0);
        rows.sort_by_key(|(_, item)| Reverse(item["updatedAt"].as_str()));
        match self.sort.as_str() {
            "Largest shown" => rows.sort_by_key(|(_, v)| Reverse(size(v))),
            "Smallest shown" => rows.sort_by_key(|(_, v)| size(v)),
            "Newest" | "Newest shown" => {
                rows.sort_by_key(|(_, v)| Reverse(v["createdAt"].as_str()))
            }
            "Oldest shown" => rows.sort_by_key(|(_, v)| v["createdAt"].as_str()),
            "Blocked on me" => rows.sort_by_key(|(_, v)| !involved(v, "Reviewing")),
            "" | "Merge readiness" if page.pulls => rows.sort_by_key(|(_, v)| {
                (
                    v["isDraft"] == true,
                    v["mergeStateStatus"] != "CLEAN",
                    v["checks"] == "Failing",
                )
            }),
            _ => {}
        }
        rows
    }
}
impl Workspace {
    pub(super) fn has_issue_tracker(&self, page: &Inbox) -> bool {
        !page.rows.is_empty()
            || self
                .state
                .projects
                .iter()
                .any(|p| project_host(p).as_deref() == Some("github.com"))
            || (!self.state.projects.is_empty() && self.status.github.is_some())
    }

    pub(super) fn inbox_hosts(&self, page: &Inbox) -> Vec<String> {
        let mut hosts = BTreeSet::new();
        for project in &self.state.projects {
            if let Some(host) = project_host(project) {
                hosts.insert(host);
            }
        }
        for (_, item) in &page.rows {
            if let Some(host) = row_host(item) {
                hosts.insert(host);
            }
        }
        if let Some(selected) = &page.view.host {
            hosts.insert(selected.to_ascii_lowercase());
        }
        hosts.into_iter().collect()
    }

    pub(super) fn show_inbox_host(&self, page: &Inbox) -> bool {
        page.pulls && (self.inbox_hosts(page).len() >= 2 || page.view.host.is_some())
    }

    pub(super) fn popup_row(
        &self,
        id: impl Into<SharedString>,
        _cx: &Context<Self>,
    ) -> Stateful<Div> {
        row()
            .id(id.into())
            .w_full()
            .flex_none()
            .h(px(28.))
            .rounded(px(4.))
            .cursor_pointer()
            .px(px(6.))
            .gap(px(6.))
            .hover(|s| s.bg(self.over()))
    }
    fn popup_frame(&self, name: &'static str, width: f32) -> Stateful<Div> {
        col()
            .id(name)
            .absolute()
            .w(px(width))
            .p(px(4.))
            .rounded(px(8.))
            .shadow_lg()
            .bg(self.surface())
            .border_1()
            .border_color(self.inbox_border())
            .occlude()
    }
    fn filter_options(&self, page: &Inbox, key: &str) -> Vec<(String, &'static str)> {
        let fixed: &[Choice] = match key {
            "State" if page.pulls => &[
                ("All", "layers"),
                ("Open", PULL_REQUEST_ICON),
                ("Closed", "git-pull-request-closed"),
                ("Merged", "git-merge"),
            ],
            "State" => &[
                ("Open", "circle-dot"),
                ("Closed", "circle-check"),
                ("All", "layers"),
            ],
            "Involvement" if page.pulls => &[
                ("All", "layers"),
                ("Reviewing", "eye"),
                ("Authored", "pen-line"),
            ],
            "Involvement" => &[
                ("Everyone", "users"),
                ("Assigned to me", "user-check"),
                ("Opened by me", "pen-line"),
                ("Mentioning me", "at-sign"),
            ],
            "Checks" => &[
                ("All", "layers"),
                ("Passing", "circle-check"),
                ("Failing", "circle-x"),
            ],
            "Review" => &[
                ("All", "layers"),
                ("Approved", "circle-check"),
                ("Changes requested", "circle-x"),
                ("Review required", "circle-dashed"),
                ("No reviews", "circle-slash"),
            ],
            "Draft" => &[
                ("All", "layers"),
                ("Drafts only", "git-pull-request-draft"),
                ("Hide drafts", "eye-off"),
            ],
            _ => &[],
        };
        if !fixed.is_empty() {
            return fixed.iter().map(|&(v, i)| (v.to_owned(), i)).collect();
        }
        let mut dynamic = BTreeSet::new();
        if key == "Project" {
            dynamic.extend(self.state.projects.iter().map(|p| p.name.as_str()));
        } else {
            if key == "Labels" {
                dynamic.extend(page.view.labels.iter().map(String::as_str));
            }
            for (_, item) in &page.rows {
                if key == "Author" {
                    dynamic.extend(item["author"]["login"].as_str());
                    continue;
                }
                let (field, prop) = if key == "Labels" {
                    ("labels", "name")
                } else {
                    ("assignees", "login")
                };
                dynamic.extend(
                    item[field]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|v| v[prop].as_str()),
                );
            }
        }
        (key != "Labels")
            .then(|| (initial(key, page.pulls).to_owned(), "layers"))
            .into_iter()
            .chain(dynamic.into_iter().map(|s| {
                (
                    s.to_owned(),
                    if key == "Labels" {
                        "tag"
                    } else if key.starts_with("Project") {
                        "folder"
                    } else {
                        "user"
                    },
                )
            }))
            .collect()
    }
    pub(super) fn issue_projects(&self) -> Vec<Option<Id>> {
        let mut projects: Vec<_> = self
            .ordered_projects()
            .into_iter()
            .map(|p| Some(p.id))
            .collect();
        if self.state.threads.iter().any(|t| t.project.is_none()) || projects.is_empty() {
            projects.push(None);
        }
        projects
    }
    fn issue_project_filter(
        &self,
        mut popup: Stateful<Div>,
        page: &Inbox,
        query: &str,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let projects = self.issue_projects();
        let hidden = &page.view.hidden_projects;
        let all_visible = hidden.is_empty();
        let check = |on| {
            icon("check")
                .size(px(16.))
                .text_color(self.fg())
                .opacity(if on { 1. } else { 0. })
        };
        popup = popup
            .child(
                self.popup_row("all-issue-projects", cx)
                    .gap(px(8.))
                    .child(check(all_visible))
                    .child(icon("layers").size(px(14.)).text_color(self.fg()))
                    .child("Show all")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let hidden = if all_visible {
                            this.issue_projects()
                                .into_iter()
                                .map(Option::unwrap_or_default)
                                .collect()
                        } else {
                            BTreeSet::new()
                        };
                        if let Some(p) = &mut this.inbox {
                            p.view.hidden_projects = hidden;
                            p.selected = None;
                            cx.notify();
                        }
                    })),
            )
            .child(
                div()
                    .h(px(1.))
                    .my(px(4.))
                    .mx(px(8.))
                    .flex_none()
                    .bg(self.edge()),
            );
        let mut found = false;
        for project in projects {
            let name = self.project_name(project);
            if !name.to_lowercase().contains(query) {
                continue;
            }
            found = true;
            let id = project.unwrap_or_default();
            popup = popup.child(
                self.popup_row(format!("issue-project-{id}"), cx)
                    .gap(px(8.))
                    .child(check(!hidden.contains(&id)))
                    .child(self.project_badge(project))
                    .child(div().min_w_0().truncate().child(name))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(p) = &mut this.inbox {
                            if !p.view.hidden_projects.remove(&id) {
                                p.view.hidden_projects.insert(id);
                            }
                            p.selected = None;
                            cx.notify();
                        }
                    })),
            );
        }
        popup.when(!found, |s| {
            s.child(muted_label("No matching projects.").p(px(6.)))
        })
    }
    fn inbox_submenu(
        &self,
        page: &Inbox,
        key: &'static str,
        offset: f32,
        right: f32,
        w: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let search = matches!(key, "Author" | "Labels" | "Assignee")
            || (key == "Projects" && self.issue_projects().len() > 8);
        let options = self.filter_options(page, key);
        let width = if search {
            265.
        } else if key == "Review" {
            174.
        } else {
            160.
        };
        let available = unscale_px(w.viewport_size().width) - self.sidebar_space(w);
        let height = unscale_px(w.viewport_size().height);
        let at = if right < width + 4. {
            right + if page.pulls { 180. } else { 204. }
        } else {
            right - width + 4.
        };
        let mut result = self
            .popup_frame("submenu", width)
            .right(px(at.clamp(4., (available - width - 4.).max(4.))))
            .top(px(
                (113. + offset).min((height - 28. * options.len() as f32 - 60.).max(12.))
            ))
            .max_h(px(height - 32.))
            .overflow_y_scroll();
        let q = if search {
            page.lookup.read(cx).value().trim().to_lowercase()
        } else {
            String::new()
        };
        if search {
            result = result.child(
                row()
                    .h(px(38.))
                    .mx(px(8.))
                    .mb(px(5.))
                    .flex_none()
                    .border_b_1()
                    .border_color(rgb(0x3265f5))
                    .child(icon("search"))
                    .child(
                        div().min_w_0().flex_1().ml(px(-6.)).child(
                            Input::new(&page.lookup)
                                .w_full()
                                .bordered(false)
                                .appearance(false),
                        ),
                    ),
            );
        } else if key != "Projects" {
            result = result.child(
                muted_label(key)
                    .h(px(28.))
                    .px(px(8.))
                    .pt(px(5.))
                    .font_weight(weight()),
            );
        }
        if key == "Projects" {
            return self.issue_project_filter(result, page, &q, cx);
        }
        let mut count = 0;
        for (index, (name, glyph)) in options.into_iter().enumerate() {
            if (index > 0 || key == "Labels") && search && !name.to_lowercase().contains(&q) {
                continue;
            }
            count += 1;
            let active = page
                .view
                .filters
                .get(key)
                .map_or_else(|| initial(key, page.pulls) == name, |s| s == &name);
            if key == "Labels" {
                let checked = page.view.labels.contains(&name);
                let dot = page
                    .rows
                    .iter()
                    .flat_map(|(_, item)| item["labels"].as_array().into_iter().flatten())
                    .find(|l| l["name"] == name)
                    .and_then(|l| l["color"].as_str())
                    .and_then(|v| u32::from_str_radix(v.trim_start_matches('#'), 16).ok())
                    .map(rgb)
                    .unwrap_or_else(|| self.dim());
                result = result.child(
                    self.popup_row(format!("inbox-label-{index}"), cx)
                        .child(
                            icon("check")
                                .size(px(16.))
                                .text_color(self.fg())
                                .opacity(if checked { 1. } else { 0. }),
                        )
                        .child(div().rounded_full().flex_none().size(px(10.)).bg(dot))
                        .child(div().truncate().child(name.clone()))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(p) = &mut this.inbox {
                                if !p.view.labels.remove(&name) && p.view.labels.len() < 20 {
                                    p.view.labels.insert(name.clone());
                                }
                                p.selected = None;
                                cx.notify();
                            }
                        })),
                );
                continue;
            }
            result = result.child(
                self.popup_row(format!("option-{index}"), cx)
                    .child(icon(glyph).size(px(14.)).text_color(self.fg()))
                    .child(div().truncate().child(name.clone()))
                    .when(active, |s| {
                        s.bg(self.scheme_color(
                            "over",
                            if self.state.options.light {
                                self.over()
                            } else {
                                rgb(0x202020)
                            },
                        ))
                        .when(!search, |s| {
                            s.child(spacer())
                                .child(icon("check").size(px(14.)).text_color(self.fg()))
                        })
                    })
                    .on_click(cx.listener(move |this, _, w, cx| {
                        if let Some(p) = &mut this.inbox {
                            if name == initial(key, p.pulls) {
                                p.view.filters.remove(key);
                            } else {
                                p.view.filters.insert(key.to_owned(), name.clone());
                            }
                            p.submenu = None;
                            p.popup = None;
                            p.selected = None;
                            this.focus.focus(w, cx);
                            cx.notify();
                        }
                    })),
            );
        }
        if (count == 1 && key == "Author") || (count == 0 && key == "Labels") {
            result = result.child(
                div()
                    .px(px(8.))
                    .h(px(28.))
                    .pt(px(4.))
                    .text_color(self.dim())
                    .child(if key == "Author" {
                        "No authors found"
                    } else {
                        "No labels found"
                    }),
            );
        }
        result
    }
    pub(super) fn inbox_popup(
        &self,
        name: &'static str,
        page: &Inbox,
        w: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let host = if self.show_inbox_host(page) { 69. } else { 0. };
        let (width, mut right) = match name {
            "Filters" if page.pulls => (184., 179. + host),
            "Filters" => (208., 179.),
            "Views" => (176., 70.),
            "Sort" => (
                160.,
                184. + host
                    + if page.view.filter_count() > 0 {
                        27.
                    } else {
                        0.
                    },
            ),
            _ => (160., 70.),
        };
        let (avail, _, margin) = self.inbox_widths(page, w);
        right += margin - 30.;
        if avail < 500. {
            right = (avail - width - 6.).clamp(6., 56.);
        }
        let mut popup = self
            .popup_frame("list-options", width)
            .top(px(113.))
            .right(px(right))
            .max_h(w.viewport_size().height - px(122.))
            .overflow_y_scroll();
        let mut sub = None;
        if name == "Filters" {
            let mut y = 0.;
            for (index, &(key, glyph)) in
                (if page.pulls { PULLS } else { ISSUES }).iter().enumerate()
            {
                if (page.pulls && matches!(index, 2 | 7)) || (!page.pulls && index == 3) {
                    popup = popup.child(
                        div()
                            .h(px(1.))
                            .flex_none()
                            .mx(px(8.))
                            .my(px(4.))
                            .bg(self.edge()),
                    );
                    y += 9.;
                }
                let label = match key {
                    "Projects" if !page.view.hidden_projects.is_empty() => {
                        format!("{} hidden", page.view.hidden_projects.len())
                    }
                    "Labels" if page.view.labels.len() > 1 => {
                        format!("{} labels", page.view.labels.len())
                    }
                    "Labels" if !page.view.labels.is_empty() => {
                        page.view.labels.first().unwrap().clone()
                    }
                    _ => page
                        .view
                        .filters
                        .get(key)
                        .cloned()
                        .unwrap_or_else(|| initial(key, page.pulls).into()),
                };
                let searchable = matches!(key, "Labels" | "Author" | "Assignee")
                    || (key == "Projects" && self.issue_projects().len() > 8);
                let glyph = if matches!(key, "State" | "Involvement") {
                    self.filter_options(page, key)
                        .into_iter()
                        .find_map(|(name, icon)| (name == label).then_some(icon))
                        .unwrap_or(glyph)
                } else {
                    glyph
                };
                let active = page.submenu == Some(key);
                if active {
                    sub = Some(self.inbox_submenu(page, key, y, right, w, cx));
                }
                popup = popup.child(
                    self.popup_row(format!("facet-{index}"), cx)
                        .gap(px(5.))
                        .child(
                            row()
                                .flex_none()
                                .gap(px(6.))
                                .child(icon(glyph).size(px(14.)).text_color(self.dim()))
                                .child(key),
                        )
                        .child(
                            muted_label(label)
                                .flex_1()
                                .min_w_0()
                                .text_right()
                                .text_color(self.dim())
                                .truncate(),
                        )
                        .child(icon("chevron-right").size(px(16.)))
                        .when(active, |d| d.bg(self.over()))
                        .on_mouse_move(cx.listener(move |this, _, w, cx| {
                            if let Some(p) = &mut this.inbox
                                && p.submenu != Some(key)
                            {
                                p.submenu = Some(key);
                                if searchable {
                                    p.lookup.update(cx, |q, cx| {
                                        q.set_value("", w, cx);
                                        q.set_placeholder(
                                            match key {
                                                "Labels" => "Search labels",
                                                "Author" => "Search authors",
                                                "Projects" => "Search projects",
                                                _ => "Search people",
                                            },
                                            w,
                                            cx,
                                        );
                                        q.focus(w, cx);
                                    });
                                } else {
                                    this.focus.focus(w, cx);
                                }
                                cx.notify();
                            }
                        })),
                );
                y += 28.;
            }
        } else if name == "Views" {
            let prefix = format!("inbox.{}.", page.pulls);
            for (k, v) in &self.state.options.preferences {
                let Some(title) = k.strip_prefix(&prefix) else {
                    continue;
                };
                let Ok(mut view) = serde_json::from_str::<View>(v) else {
                    continue;
                };
                // Earlier saves stored a single label and one included project by name.
                if let Some(name) = view.filters.remove("Labels") {
                    view.labels.insert(name);
                }
                if let Some(name) = view.filters.remove("Projects") {
                    view.hidden_projects.extend(
                        self.state
                            .projects
                            .iter()
                            .filter(|p| p.name != name)
                            .map(|p| p.id),
                    );
                }
                let key = k.clone();
                popup = popup.child(
                    self.popup_row(key.clone(), cx)
                        .child(icon("bookmark").size(px(14.)))
                        .child(div().truncate().child(title.to_owned()))
                        .child(spacer())
                        .child(
                            row()
                                .id(format!("remove-{k}"))
                                .size(px(16.))
                                .child(icon("x").size(px(14.)))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.state.options.preferences.remove(&key);
                                    this.save_settings();
                                    cx.notify();
                                })),
                        )
                        .on_click(cx.listener(move |this, _, w, cx| {
                            if let Some(p) = &mut this.inbox {
                                p.popup = None;
                                p.view = view.clone();
                                p.selected = None;
                                p.input
                                    .update(cx, |q, cx| q.set_value(view.query.clone(), w, cx));
                                cx.notify();
                            }
                        })),
                );
            }
            popup = popup.child(
                self.popup_row("add-view", cx)
                    .child(icon("plus").size(px(14.)))
                    .child("Save current view…")
                    .on_click(cx.listener(|this, _, w, cx| {
                        if let Some(p) = &mut this.inbox {
                            p.popup = None;
                            p.saving = true;
                            p.name.update(cx, |q, cx| {
                                q.set_value("", w, cx);
                                q.focus(w, cx);
                            });
                            cx.notify();
                        }
                    })),
            );
        } else if name == "All" {
            let mut choices: Vec<(Option<String>, String)> = vec![(None, "All".to_owned())];
            for host in self.inbox_hosts(page) {
                let label = host_label(&host);
                choices.push((Some(host), label));
            }
            for (index, (value, label)) in choices.into_iter().enumerate() {
                let active = page.view.host.as_deref().map(str::to_ascii_lowercase)
                    == value.as_deref().map(str::to_ascii_lowercase);
                popup = popup.child(
                    self.popup_row(format!("host-{index}"), cx)
                        .child(icon("plug").size(px(14.)).text_color(self.fg()))
                        .child(div().min_w_0().truncate().child(label))
                        .when(active, |s| {
                            s.bg(self.over())
                                .child(spacer())
                                .child(icon("check").size(px(14.)).text_color(self.fg()))
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(p) = &mut this.inbox {
                                p.view.host = value.clone();
                                p.selected = None;
                                p.popup = None;
                                cx.notify();
                            }
                        })),
                );
            }
        } else {
            let options: &[Choice] = if page.pulls {
                SORTS
            } else {
                &[
                    ("Recently updated", "clock"),
                    ("Newest", "calendar-arrow-down"),
                ]
            };
            for (index, &(label, glyph)) in options.iter().enumerate() {
                let active = page.view.sort == label || index == 0 && page.view.sort.is_empty();
                popup = popup.child(
                    self.popup_row(format!("order-{index}"), cx)
                        .child(icon(glyph).size(px(14.)).text_color(self.fg()))
                        .child(label)
                        .when(active, |s| s.bg(self.over()))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(p) = &mut this.inbox {
                                if name == "Sort" {
                                    p.view.sort = label.to_owned();
                                }
                                p.popup = None;
                                cx.notify();
                            }
                        })),
                );
            }
        }
        div().absolute().inset_0().child(popup).children(sub)
    }
}
