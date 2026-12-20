use super::*;
use serde_json::Value;
mod filters;
use kit::component::tooltip::Tooltip;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default, serde::Serialize, serde::Deserialize, Clone)]
struct View {
    sort: String,
    query: String,
    filters: BTreeMap<String, String>,
    #[serde(default)]
    hidden_projects: BTreeSet<Id>,
    #[serde(default)]
    labels: BTreeSet<String>,
    #[serde(default)]
    host: Option<String>,
}
impl View {
    fn filter_count(&self) -> usize {
        self.filters.len()
            + usize::from(!self.hidden_projects.is_empty())
            + usize::from(!self.labels.is_empty())
    }
}
pub(super) struct PullTarget {
    input: Entity<InputState>,
    url: String,
    cursor: usize,
    scroll: ScrollHandle,
}

pub(super) struct Inbox {
    pub(super) target: Option<PullTarget>,
    pub pending: HashSet<u64>,
    pub rows: Vec<(Id, Value)>,
    pub error: Option<String>,
    pulls: bool,
    input: Entity<InputState>,
    name: Entity<InputState>,
    view: View,
    popup: Option<&'static str>,
    submenu: Option<&'static str>,
    lookup: Entity<InputState>,
    pub(super) saving: bool,
    pub(super) selected: Option<String>,
    pub(super) preview: Option<linked::PullPreview>,
}

impl Inbox {
    pub(super) fn selected_link(&self, projects: &[api::Project]) -> Option<(bool, &str)> {
        let url = self.selected.as_deref().filter(|url| !url.is_empty())?;
        self.view
            .visible(self, projects)
            .iter()
            .any(|(_, item)| item["url"] == url)
            .then_some((self.pulls, url))
    }
}

impl Workspace {
    pub(super) fn open_inbox(&mut self, pulls: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.save_draft();
        let input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(if pulls {
                "Search pull requests, or label:bug"
            } else {
                "Search issues"
            })
        });
        let name = cx.new(|cx| {
            InputState::new(window, cx).placeholder(if pulls {
                "PRs Requesting My Review"
            } else {
                "Issues Assigned to Me"
            })
        });
        let lookup = cx.new(|cx| InputState::new(window, cx));
        cx.observe(&lookup, |_, _, cx| cx.notify()).detach();
        cx.observe(&name, |_, _, cx| cx.notify()).detach();
        cx.subscribe(&input, |this, field, event: &InputEvent, cx| {
            if let Some(inbox) = &mut this.inbox
                && matches!(event, InputEvent::Change)
            {
                inbox.view.query = field.read(cx).value().to_string();
                cx.notify();
            }
        })
        .detach();
        if pulls {
            input.update(cx, |q, cx| q.focus(window, cx));
        } else {
            self.focus.focus(window, cx);
        }
        self.inbox = Some(Inbox {
            target: None,
            pulls,
            input,
            name,
            pending: Default::default(),
            rows: Vec::new(),
            error: None,
            view: Default::default(),
            lookup,
            submenu: None,
            popup: None,
            saving: false,
            selected: None,
            preview: None,
        });
        self.refresh_inbox();
    }
    fn refresh_inbox(&mut self) {
        if let Some(inbox) = &mut self.inbox {
            // A second refresh would discard responses already received from
            // other projects while the slowest checkout is still loading.
            if !inbox.pending.is_empty() {
                return;
            }
            inbox.rows.clear();
            inbox.error = None;
            for p in &self.state.projects {
                match self.client.send(Request::Inbox {
                    project: p.id,
                    pull_requests: inbox.pulls,
                }) {
                    Ok(serial) => {
                        inbox.pending.insert(serial);
                    }
                    Err(e) => inbox.error = Some(e.to_string()),
                }
            }
        }
    }
    pub(super) fn inbox_key(
        &mut self,
        key: &str,
        primary: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some(page) = &mut self.inbox {
            if page.target.is_some() {
                return false;
            }
            match key {
                "escape" if page.saving => {
                    page.saving = false;
                    self.focus.focus(w, cx);
                }
                "escape" if page.submenu.take().is_some() || page.popup.take().is_some() => {
                    self.focus.focus(w, cx);
                }
                "escape" if page.selected.take().is_some() => {
                    page.preview = None;
                }
                "escape" => self.act(Act::InboxBack, w, cx),
                "[" if primary => self.act(Act::InboxBack, w, cx),
                "f" if primary => page.input.update(cx, |q, cx| q.focus(w, cx)),
                "r" if primary => self.refresh_inbox(),
                "enter" if page.saving => self.save_view(cx),
                _ => return false,
            }
            cx.notify();
        }
        true
    }
    fn save_view(&mut self, cx: &mut Context<Self>) {
        if let Some(i) = &mut self.inbox {
            let name = i.name.read(cx).value().trim().to_owned();
            if name.is_empty() {
                return;
            }
            self.state.options.preferences.insert(
                format!("inbox.{}.{name}", i.pulls),
                serde_json::to_string(&i.view).unwrap_or_default(),
            );
            i.saving = false;
            i.popup = None;
            self.save_settings();
            cx.notify();
        }
    }
    fn inbox_button(
        &self,
        name: &'static str,
        glyph: &'static str,
        width: f32,
        page: &Inbox,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let active = page.popup == Some(name);
        let count = page.view.filter_count();
        let filtered = name == "Filters" && count > 0;
        let refreshing = name == "Refresh" && !page.pending.is_empty();
        let refresh_label = if page.pulls {
            "Refresh pull requests"
        } else {
            "Refresh issues"
        };
        let host_selected = name == "All" && page.view.host.is_some();
        row()
            .id(if width > 100. && name == "Refresh" {
                "check-again"
            } else {
                name
            })
            .h(px(32.))
            .when(host_selected, |s| {
                s.min_w(px(width)).max_w(px(160.)).px(px(10.))
            })
            .when(!host_selected, |s| {
                s.w(px(width + if filtered { 27. } else { 0. }))
            })
            .flex_none()
            .justify_center()
            .gap(px(6.))
            .rounded(px(8.))
            .border_1()
            .border_color(self.inbox_border())
            .bg(self.inbox_surface())
            .font_weight(weight())
            .when(refreshing, |s| s.cursor_default().opacity(0.5))
            .when(!refreshing, |s| {
                s.cursor_pointer().hover(|s| s.bg(self.over()))
            })
            .when(name == "All", |s| s.aria_label("Filter by host"))
            .child(icon(glyph).text_color(self.dim()))
            .when(name != "Refresh", |d| {
                if name == "All" {
                    let label = page
                        .view
                        .host
                        .as_deref()
                        .map(filters::host_label)
                        .unwrap_or_else(|| "All".to_owned());
                    d.child(div().min_w_0().truncate().child(label))
                } else {
                    d.child(name)
                }
            })
            .when(name == "Views", |d| {
                d.child(icon("chevron-down").size(px(12.)))
            })
            .when(filtered, |d| {
                d.child(
                    muted_label(count.to_string())
                        .rounded_full()
                        .bg(self.over())
                        .px(px(6.)),
                )
            })
            .on_click(cx.listener(move |this, _, w, cx| {
                cx.stop_propagation();
                if !refreshing && let Some(p) = &mut this.inbox {
                    p.popup = (!active && name != "Refresh").then_some(name);
                    p.submenu = None;
                    this.focus.focus(w, cx);
                    if name == "Refresh" {
                        this.refresh_inbox();
                    }
                    cx.notify();
                }
            }))
            .when(name == "Refresh", |d| {
                d.aria_label(refresh_label)
                    .tooltip(move |w, cx| Tooltip::new(refresh_label).build(w, cx))
            })
    }
    fn inbox_surface(&self) -> Rgba {
        if self.state.options.light {
            self.bg()
        } else {
            self.scheme_color("surface", rgb(0x0a0a0a))
        }
    }
    fn inbox_border(&self) -> Rgba {
        if self.state.options.light {
            self.edge()
        } else {
            rgb(0x292929)
        }
    }

    fn inbox_empty(&self, i: &Inbox, cx: &Context<Self>) -> Div {
        let no_projects = self.state.projects.is_empty();
        let every_hidden = !i.pulls
            && !i.view.hidden_projects.is_empty()
            && self
                .issue_projects()
                .iter()
                .all(|id| i.view.hidden_projects.contains(&id.unwrap_or_default()));
        let mut body = col()
            .flex_1()
            .items_center()
            .justify_center()
            .pb(px(if i.pulls { 30. } else { 32. }))
            .gap(px(4.));
        if !every_hidden && !i.pending.is_empty() {
            return body.child(muted_label("Checking projects…"));
        }
        if i.pulls {
            body = body.child(
                svg()
                    .data(include_bytes!("../../assets/pull-requests-empty.svg").as_slice())
                    .w(px(128.))
                    .h(px(80.))
                    .mb(px(20.))
                    .text_color(rgb(0x626262)),
            );
        } else {
            let (card, edge) = if self.state.options.light {
                (self.surface(), self.inbox_border())
            } else {
                (
                    self.scheme_color("surface", rgb(0x111111)),
                    self.scheme_color("edge", rgb(0x242424)),
                )
            };
            // GPUI tints an SVG as a single mask. Split the card and stroke so
            // both layers follow the selected theme.
            let sheet = |angle: f32| {
                let layer = |mask: &'static [u8], color: Rgba| {
                    svg()
                        .data(mask)
                        .absolute()
                        .size(px(30.24))
                        .text_color(color)
                        .with_transformation(Transformation::rotate(radians(angle.to_radians())))
                };
                div().absolute().size(px(30.24)).top(px(2.5))
                    .child(layer(br#"<svg viewBox="0 0 36 36" xmlns="http://www.w3.org/2000/svg"><rect width="36" height="36" rx="6"/></svg>"#, card))
                    .child(layer(br#"<svg viewBox="0 0 36 36" xmlns="http://www.w3.org/2000/svg"><rect x="0.5" y="0.5" width="35" height="35" rx="5.5" fill="none" stroke="black"/></svg>"#, edge))
            };
            let stack = row()
                .relative()
                .justify_center()
                .w(px(52.))
                .h(px(36.))
                .mb(px(44.))
                .child(sheet(-10.).left(px(3.6)))
                .child(sheet(10.).right(px(3.6)))
                .child(
                    row()
                        .relative()
                        .size(px(36.))
                        .border_1()
                        .border_color(edge)
                        .bg(card)
                        .rounded(px(6.))
                        .justify_center()
                        .child(icon("circle-dot").size(px(18.)).text_color(self.fg())),
                );
            body = body.child(stack);
        }
        if every_hidden {
            return body
                .child(
                    title("Every project is hidden")
                        .text_size(px(20.))
                        .line_height(px(28.)),
                )
                .child(
                    row()
                        .id("show-all-issue-projects")
                        .mt(px(20.))
                        .px(px(12.))
                        .h(px(32.))
                        .border_1()
                        .border_color(self.inbox_border())
                        .bg(self.inbox_surface())
                        .rounded(px(8.))
                        .font_weight(weight())
                        .cursor_pointer()
                        .hover(|s| s.bg(self.over()))
                        .child("Show all projects")
                        .on_click(cx.listener(|this, _, w, cx| {
                            if let Some(i) = &mut this.inbox {
                                i.view.hidden_projects.clear();
                                i.selected = None;
                            }
                            this.focus.focus(w, cx);
                            cx.notify();
                        })),
                );
        }
        let has_tracker = !i.pulls && self.has_issue_tracker(i);
        let trimmed_query = i.view.query.trim();
        let has_query = !trimmed_query.is_empty();
        let has_filters = i.view.filter_count() > 0 || i.view.host.is_some();
        let (heading, copy): (String, &'static str) = if i.pulls && no_projects {
            (
                "No projects in this workspace".into(),
                "Add a project, and the pull requests\nfrom its repository appear here.",
            )
        } else if !i.pulls && no_projects {
            (
                "No trackers to read".into(),
                "Add a project whose remote is on a supported tracker.",
            )
        } else if i.error.is_some() {
            (
                "Couldn’t read this repository".into(),
                "Check your GitHub CLI sign-in and try again.",
            )
        } else if has_query {
            let display_query = if trimmed_query.chars().count() > 48 {
                format!("{}…", trimmed_query.chars().take(48).collect::<String>())
            } else {
                trimmed_query.to_owned()
            };
            (
                format!("Nothing matches “{display_query}”"),
                if i.pulls {
                    "The hosts were searched for it. Try fewer words, or search by number, author or branch."
                } else {
                    "Try fewer words, or search by number, author or label."
                },
            )
        } else if has_filters {
            (
                "Nothing under these filters".into(),
                "Widen the state, involvement or project filter to see more.",
            )
        } else if !i.pulls && !has_tracker {
            (
                "No trackers to read".into(),
                "Add a project whose remote is on a supported tracker.",
            )
        } else if i.pulls {
            (
                "No pull requests".into(),
                "Pull requests from every project in this workspace appear here.",
            )
        } else {
            (
                "No issues".into(),
                "Issues from every project in this workspace appear here.",
            )
        };
        body = body
            .child(title(heading).text_size(px(20.)).line_height(px(28.)))
            .child(div().text_center().text_color(self.dim()).child(copy));
        if no_projects && i.pulls {
            body = body.child(
                self.primary("inbox-add", Act::Menu(Menu::AddProject), cx)
                    .mt(px(20.))
                    .px(px(8.))
                    .child(icon("plus").size(px(14.)).text_color(rgb(0xffffff)))
                    .child("Add project"),
            );
        } else if !no_projects {
            let show_refresh = i.pulls || has_tracker || i.error.is_some();
            if has_query || show_refresh {
                let mut actions = row().mt(px(20.)).gap(px(8.)).justify_center();
                if has_query {
                    actions = actions.child(
                        row()
                            .id("clear-inbox-search")
                            .h(px(32.))
                            .px(px(12.))
                            .gap(px(6.))
                            .border_1()
                            .border_color(self.inbox_border())
                            .bg(self.inbox_surface())
                            .rounded(px(8.))
                            .font_weight(weight())
                            .cursor_pointer()
                            .hover(|s| s.bg(self.over()))
                            .child(icon("search").size(px(14.)).text_color(self.dim()))
                            .child("Clear search")
                            .on_click(cx.listener(|this, _, w, cx| {
                                if let Some(i) = &mut this.inbox {
                                    i.view.query.clear();
                                    i.selected = None;
                                    i.input.update(cx, |q, cx| {
                                        q.set_value("", w, cx);
                                        q.focus(w, cx);
                                    });
                                }
                                cx.notify();
                            })),
                    );
                }
                if show_refresh {
                    actions = actions.child(
                        self.inbox_button("Refresh", "refresh-cw", 132., i, cx)
                            .child("Check again"),
                    );
                }
                body = body.child(actions);
            }
        }
        body
    }

    fn inbox_results(&self, page: &Inbox, margin: f32, cx: &Context<Self>) -> Div {
        let rows = page.view.visible(page, &self.state.projects);
        if rows.is_empty() {
            return self.inbox_empty(page, cx);
        }
        let mut list = col()
            .id("inbox-results")
            .flex_1()
            .min_w_0()
            .overflow_y_scroll();
        if page.pulls {
            let mut index = 0usize;
            let mut seen = HashSet::new();
            for (name, glyph) in [
                ("Authored", "pen-line"),
                ("Review requested", "eye"),
                ("Others", "users"),
            ] {
                let group = rows
                    .iter()
                    .copied()
                    .filter(|(_, v)| {
                        let group = if filters::involved(v, "Authored") {
                            "Authored"
                        } else if filters::involved(v, "Reviewing") {
                            "Review requested"
                        } else {
                            "Others"
                        };
                        group == name && seen.insert(v["url"].as_str().unwrap_or_default())
                    })
                    .collect::<Vec<_>>();
                if group.is_empty() {
                    continue;
                }
                list = list.child(
                    row()
                        .h(px(32.))
                        .flex_none()
                        .px(px(12.))
                        .gap(px(8.))
                        .text_color(self.dim())
                        .opacity(0.76)
                        .text_size(px(12.))
                        .font_weight(weight())
                        .child(icon(glyph).size(px(14.)).text_color(self.dim()))
                        .child(name)
                        .child(div().text_size(px(11.)).child(group.len().to_string()))
                        .child(div().flex_1().h(px(1.)).bg(self.edge())),
                );
                for (_, item) in group {
                    let url = item["url"].as_str().unwrap_or_default().to_owned();
                    let (repo, n) = LinkedPull::reference(&url, None).unwrap_or_default();
                    let (symbol, tint) = self.pr_status(item);
                    let author = item["author"]["login"].as_str().unwrap_or_default();
                    let updated = self.pr_time(item["updatedAt"].as_str().unwrap_or_default());
                    let hover = self.fg().opacity(0.035);
                    list = list.child(
                        row()
                            .id(("pull-result", index))
                            .min_w_0()
                            .h(px(56.))
                            .flex_none()
                            .items_start()
                            .px(px(12.))
                            .py(px(9.))
                            .gap(px(8.))
                            .rounded(px(8.))
                            .cursor_pointer()
                            .text_size(px(14.))
                            .hover(move |s| s.bg(hover))
                            .when(page.selected.as_ref() == Some(&url), |s| {
                                s.bg(self.fg().opacity(0.045))
                            })
                            .child(icon(symbol).size(px(16.)).mt(px(3.)).text_color(tint))
                            .child(
                                col()
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        row()
                                            .gap(px(5.))
                                            .h(px(22.))
                                            .child(
                                                div()
                                                    .flex_none()
                                                    .text_color(self.dim())
                                                    .child(format!("#{n}")),
                                            )
                                            .child(
                                                div().truncate().min_w_0().child(
                                                    item["title"]
                                                        .as_str()
                                                        .unwrap_or_default()
                                                        .to_owned(),
                                                ),
                                            ),
                                    )
                                    .child(
                                        row()
                                            .gap(px(5.))
                                            .text_size(px(11.))
                                            .text_color(self.dim())
                                            .child(self.pr_avatar(author, 14.))
                                            .child(div().truncate().child(author.to_owned()))
                                            .child(div().truncate().child(repo)),
                                    ),
                            )
                            .child(
                                col()
                                    .items_end()
                                    .flex_none()
                                    .text_size(px(11.))
                                    .child(
                                        row()
                                            .h(px(22.))
                                            .gap(px(4.))
                                            .font_family("monospace")
                                            .child(
                                                div()
                                                    .text_color(self.pr_green())
                                                    .child(format!("+{}", item["additions"])),
                                            )
                                            .child(
                                                div()
                                                    .text_color(self.pr_red())
                                                    .child(format!("-{}", item["deletions"])),
                                            ),
                                    )
                                    .child(div().text_color(self.dim()).child(updated)),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.inbox_select(Some(url.clone()), cx)
                            })),
                    );
                    index += 1;
                }
            }
            return col()
                .flex_1()
                .min_h_0()
                .pt(px(10.))
                .px(px(margin))
                .child(list);
        }
        let mut detail = None;
        for (index, (project, item)) in rows.into_iter().enumerate() {
            let url = item["url"].as_str().unwrap_or_default().to_owned();
            let selected = page.selected.as_ref() == Some(&url);
            let glyph = "circle-dot";
            let heading = item["title"].as_str().unwrap_or_default().to_owned();
            let label = format!(
                "{}  #{}  ·  {}",
                self.project_name(Some(*project)),
                item["number"],
                item["author"]["login"].as_str().unwrap_or_default()
            );
            if selected {
                let link = url.clone();
                let mut panel = col()
                    .w(px(310.))
                    .h_full()
                    .gap(px(14.))
                    .p(px(18.))
                    .border_l_1()
                    .border_color(self.edge())
                    .child(
                        row()
                            .child(muted_label(label.clone()))
                            .child(spacer())
                            .child(self.inbox_close(false, cx)),
                    )
                    .child(title(heading.clone()));
                for field in ["state", "reviewDecision", "checks", "updatedAt"] {
                    if let Some(value) = item[field].as_str().filter(|s| !s.is_empty()) {
                        panel = panel.child(muted_label(value.to_owned()));
                    }
                }
                if link.starts_with("https://github.com/") {
                    panel = panel.child(
                        self.popup_row("open-url", cx)
                            .child(icon("external-link"))
                            .child("Open on GitHub")
                            .on_click(cx.listener(move |_, _, _, cx| cx.open_url(&link))),
                    );
                }
                detail = Some(panel);
            }
            list = list.child(
                row()
                    .id(("inbox-entry", index))
                    .flex_none()
                    .h(px(62.))
                    .px(px(12.))
                    .gap(px(10.))
                    .cursor_pointer()
                    .rounded(px(8.))
                    .hover(|r| r.bg(self.surface()))
                    .when(selected, |r| r.bg(self.over()))
                    .child(icon(glyph).text_color(rgb(if item["state"] == "OPEN" {
                        0x37b679
                    } else {
                        0x9a76ef
                    })))
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .child(div().truncate().font_weight(weight()).child(heading))
                            .child(muted_label(label).truncate()),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(p) = &mut this.inbox {
                            p.selected = Some(url.clone());
                            cx.notify();
                        }
                    })),
            );
        }
        row()
            .items_stretch()
            .flex_1()
            .min_h_0()
            .px(px(30.))
            .pt(px(12.))
            .child(list)
            .children(detail)
    }
    pub(super) fn inbox_close(&self, dialog: bool, cx: &Context<Self>) -> Stateful<Div> {
        row()
            .id(if dialog { "close-view" } else { "close-item" })
            .size(px(20.))
            .justify_center()
            .cursor_pointer()
            .child(icon("x").size(px(14.)))
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(i) = &mut this.inbox {
                    if dialog {
                        i.saving = false;
                    } else {
                        i.selected = None;
                        i.preview = None;
                    }
                    cx.notify();
                }
            }))
    }
    fn inbox_select(&mut self, url: Option<String>, cx: &mut Context<Self>) {
        if let Some(i) = &mut self.inbox {
            i.selected = url.clone();
            if let Some(url) = url.filter(|_| i.pulls) {
                self.fetch_pull(&url, true);
            } else {
                i.preview = None;
            }
        }
        cx.notify();
    }

    fn inbox_widths(&self, i: &Inbox, w: &Window) -> (f32, f32, f32) {
        let total = unscale_px(w.viewport_size().width) - self.sidebar_space(w);
        let preview = i.pulls
            && i.preview
                .as_ref()
                .is_some_and(|p| i.selected.as_ref() == Some(&p.url));
        let right = if !preview {
            0.
        } else if total < 830. {
            total
        } else {
            (unscale_px(w.viewport_size().width) * 0.5)
                .min(total - 365.)
                .max(445.)
        };
        let left = total - right;
        let margin = if left < 500. {
            10.
        } else if i.pulls {
            ((left - 1104.) / 2.).max(30.)
        } else {
            30.
        };
        (left, right, margin)
    }

    pub(super) fn inbox_view(&self, i: &Inbox, w: &Window, cx: &Context<Self>) -> Div {
        let (left, right, margin) = self.inbox_widths(i, w);
        let narrow = left < 500.;
        let header = row()
            .h(scale::titlebar_height())
            .flex_none()
            .pl(
                if self.sidebar_space(w) == 0. && cfg!(target_os = "macos") {
                    scale::macos_inset(84.)
                } else {
                    px(20.)
                },
            )
            .when(self.sidebar_space(w) == 0., |d| {
                d.child(self.tool("panel-left-open", Act::Sidebar, cx).mr(px(6.)))
            })
            .child(div().font_weight(weight()).child(if i.pulls {
                "Pull requests"
            } else {
                "Issues"
            }))
            .child(drag_region(cx))
            .when(right == 0., |s| {
                s.child(
                    row()
                        .id("inbox-detail")
                        .size(px(28.))
                        .justify_center()
                        .child(icon("panel-right"))
                        .opacity(if i.rows.is_empty() { 0.72 } else { 1. })
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, _, cx| {
                            let url = this
                                .inbox
                                .as_ref()
                                .filter(|i| i.selected.is_none())
                                .and_then(|i| {
                                    i.view
                                        .visible(i, &this.state.projects)
                                        .first()
                                        .and_then(|(_, v)| v["url"].as_str().map(str::to_owned))
                                });
                            this.inbox_select(url, cx);
                        })),
                )
                .child(self.controls(cx))
            });
        let search = row()
            .flex_1()
            .min_w(px(70.))
            .h(px(34.))
            .rounded(px(8.))
            .bg(self.inbox_surface())
            .border_1()
            .border_color(if i.input.read(cx).focus_handle(cx).is_focused(w) {
                rgb(0x3265f5)
            } else {
                self.inbox_border()
            })
            .pl(px(9.))
            .child(icon("search").text_color(self.dim()))
            .child(
                div().min_w_0().flex_1().ml(px(-2.)).child(
                    Input::new(&i.input)
                        .appearance(false)
                        .bordered(false)
                        .w_full(),
                ),
            );
        let mut bar = row()
            .flex_none()
            .gap(px(8.))
            .mx(px(margin))
            .mt(px(24.))
            .child(search);
        let show_host = self.show_inbox_host(i);
        for (name, glyph, width) in [
            ("Sort", "arrow-down-up", 72.),
            ("Filters", "list-filter", 85.),
            ("Views", "bookmark", 101.),
            ("All", "plug", 61.),
            ("Refresh", "refresh-cw", 32.),
        ] {
            if name == "All" && !show_host {
                continue;
            }
            let button = self.inbox_button(name, glyph, width, i, cx);
            bar = bar.child(if narrow && name != "Refresh" {
                row()
                    .id(name)
                    .size(px(30.))
                    .rounded(px(7.))
                    .border_1()
                    .border_color(self.inbox_border())
                    .justify_center()
                    .child(icon(glyph))
                    .cursor_pointer()
                    .hover(|s| s.bg(self.over()))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(p) = &mut this.inbox {
                            p.popup = Some(name);
                            p.submenu = None;
                            cx.notify();
                        }
                    }))
                    .tooltip(move |w, cx| Tooltip::new(name).build(w, cx))
            } else {
                button
            });
        }
        let mut main = col()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(header)
            .child(bar);
        if let Some(error) = &i.error {
            main = main.child(muted_label(error.clone()).truncate().mx(px(30.)).mt(px(8.)));
        }
        main = main.child(self.inbox_results(i, margin, cx));
        if let Some(name) = i.popup {
            main = main
                .child(div().absolute().inset_0().occlude().on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        if let Some(p) = &mut this.inbox {
                            p.popup = None;
                            p.submenu = None;
                            cx.notify();
                        }
                    }),
                ))
                .child(self.inbox_popup(name, i, w, cx));
        }
        if right > 0.
            && let Some(p) = &i.preview
        {
            let (glyph, color) = p
                .data
                .as_ref()
                .map(|data| self.pr_status(data))
                .unwrap_or((PULL_REQUEST_ICON, self.dim()));
            let number = LinkedPull::reference(&p.url, None)
                .map(|(_, n)| n)
                .unwrap_or_default();
            let head = row()
                .h(scale::titlebar_height())
                .flex_none()
                .pl(
                    if left <= 0. && self.sidebar_space(w) == 0. && cfg!(target_os = "macos") {
                        scale::macos_inset(84.)
                    } else {
                        px(8.)
                    },
                )
                .child(
                    row()
                        .h(px(24.))
                        .gap(px(4.))
                        .px(px(8.))
                        .rounded(px(6.))
                        .bg(self.fg().opacity(0.035))
                        .child(icon(glyph).size(px(12.)).text_color(color))
                        .child(small().child(format!("#{number}"))),
                )
                .child(drag_region(cx))
                .child(self.inbox_close(false, cx).mr(px(9.)))
                .child(self.controls(cx));
            return row().size_full().when(left > 0., |s| s.child(main)).child(
                col()
                    .h_full()
                    .w(px(right))
                    .border_l_1()
                    .border_color(self.edge())
                    .child(head)
                    .child(self.pull_detail_view(p, true, cx)),
            );
        }
        main
    }
    pub(super) fn save_view_dialog(&self, i: &Inbox, cx: &Context<Self>) -> Option<Stateful<Div>> {
        if !i.saving {
            return None;
        }
        let disabled = i.name.read(cx).value().trim().is_empty();
        let button = |save: bool| {
            row()
                .id(if save { "save-view" } else { "cancel-view" })
                .h(px(32.))
                .px(px(11.))
                .border_1()
                .border_color(self.inbox_border())
                .rounded(px(8.))
                .font_weight(weight())
                .bg(if save { rgb(0x3265f5) } else { self.surface() })
                .text_color(if save { rgb(0xffffff) } else { self.fg() })
                .opacity(if save && disabled { 0.55 } else { 1. })
                .cursor_pointer()
                .child(if save { "Save" } else { "Cancel" })
                .on_click(cx.listener(move |this, _, _, cx| {
                    if save {
                        this.save_view(cx);
                    } else if let Some(p) = &mut this.inbox {
                        p.saving = false;
                        cx.notify();
                    }
                }))
        };
        let dialog = col()
            .relative()
            .w(px(512.))
            .max_w_full()
            .rounded(px(16.))
            .border_1()
            .border_color(self.edge())
            .overflow_hidden()
            .bg(self.bg())
            .child(
                col()
                    .p(px(24.))
                    .child(
                        row()
                            .child(
                                title(if i.pulls {
                                    "Save PR view"
                                } else {
                                    "Save issue view"
                                })
                                .text_size(px(20.))
                                .line_height(px(28.)),
                            )
                            .child(spacer()),
                    )
                    .child(
                        div()
                            .mt(px(8.))
                            .text_color(self.dim())
                            .child("Save your search, filters, and sort order on this device."),
                    )
                    .child(
                        div()
                            .mt(px(16.))
                            .mb(px(8.))
                            .line_height(px(16.))
                            .font_weight(weight())
                            .child("View name"),
                    )
                    .child(
                        row()
                            .h(px(32.))
                            .rounded(px(8.))
                            .border_1()
                            .border_color(rgb(0x3265f5))
                            .bg(self.inbox_surface())
                            .child(
                                row()
                                    .size_full()
                                    .min_w_0()
                                    .flex_1()
                                    .rounded(px(7.))
                                    .border(px(3.))
                                    .border_color(rgba(0x3265f545))
                                    .child(
                                        Input::new(&i.name)
                                            .aria_label("View name")
                                            .bordered(false)
                                            .appearance(false)
                                            .w_full(),
                                    ),
                            ),
                    ),
            )
            .child(
                row()
                    .h(px(65.))
                    .px(px(24.))
                    .justify_end()
                    .gap(px(8.))
                    .bg(self.inbox_surface())
                    .border_t_1()
                    .border_color(self.edge())
                    .child(button(false))
                    .child(button(true)),
            )
            .child(
                self.inbox_close(true, cx)
                    .absolute()
                    .right(px(14.))
                    .top(px(14.)),
            );
        Some(
            col()
                .id("save-dialog")
                .absolute()
                .inset_0()
                .items_center()
                .justify_center()
                .bg(self.dialog_tint(false, 0x000000ca))
                .occlude()
                .child(dialog),
        )
    }
}

impl Workspace {
    pub(super) fn open_pull_target(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(i) = &mut self.inbox else { return };
        let Some(url) = i.selected.clone() else {
            return;
        };
        let input = cx.new(|cx| InputState::new(w, cx).placeholder("Search threads or projects…"));
        cx.subscribe(&input, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change)
                && let Some(dst) = this.inbox.as_mut().and_then(|i| i.target.as_mut())
            {
                dst.cursor = 0;
                dst.scroll.scroll_to_top_of_item(0);
                cx.notify();
            }
        })
        .detach();
        input.update(cx, |q, cx| q.focus(w, cx));
        i.target = Some(PullTarget {
            input,
            url,
            cursor: 0,
            scroll: ScrollHandle::new(),
        });
        cx.notify();
    }

    fn pull_targets<'a>(&'a self, target: &PullTarget, cx: &App) -> Vec<&'a api::Thread> {
        let query = target.input.read(cx).value().trim().to_lowercase();
        self.state
            .threads
            .iter()
            .filter(|t| !t.unsent && !t.side_chat && t.section != Section::Archived)
            .filter(|t| {
                query.is_empty()
                    || t.title.to_lowercase().contains(&query)
                    || self.project_name(t.project).to_lowercase().contains(&query)
            })
            .collect()
    }

    fn choose_pull_target(&mut self, id: Option<Id>, w: &mut Window, cx: &mut Context<Self>) {
        let Some(i) = &mut self.inbox else { return };
        let Some(dst) = i.target.take() else { return };
        i.input.update(cx, |q, cx| q.focus(w, cx));
        if let Some(id) = id
            && self.state.threads.iter().any(|t| {
                t.id == id
                    && !t
                        .linked_pulls
                        .iter()
                        .any(|p| p.url.eq_ignore_ascii_case(&dst.url))
            })
        {
            self.request(Request::Workspace(id, WorkspaceAction::LinkPull(dst.url)));
        }
        cx.notify();
    }

    pub(super) fn pull_target_key(
        &mut self,
        k: &Keystroke,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(dst) = self.inbox.as_ref().and_then(|p| p.target.as_ref()) else {
            return false;
        };
        let threads = self.pull_targets(dst, cx);
        let n = threads.len();
        match k.key.as_str() {
            "escape" => self.choose_pull_target(None, w, cx),
            "enter" => {
                if let Some(t) = threads.get(dst.cursor) {
                    self.choose_pull_target(Some(t.id), w, cx)
                }
            }
            "up" | "down" if n > 0 => {
                let next = (dst.cursor + if k.key == "up" { n - 1 } else { 1 }) % n;
                if let Some(target) = self.inbox.as_mut().and_then(|p| p.target.as_mut()) {
                    target.cursor = next;
                    target.scroll.scroll_to_item(next);
                    cx.notify();
                }
            }
            _ => return false,
        }
        true
    }

    pub(super) fn pull_target_dialog(
        &self,
        i: &Inbox,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let dst = i.target.as_ref()?;
        let threads = self.pull_targets(dst, cx);
        let mut rows = col()
            .id("pr-link-targets")
            .track_scroll(&dst.scroll)
            .overflow_y_scroll()
            .max_h(px(356.))
            .p(px(8.));
        if threads.is_empty() {
            rows = rows.child(
                small()
                    .text_color(self.dim())
                    .text_center()
                    .py(px(20.))
                    .child("No threads found."),
            );
        }
        let over = self.fg().opacity(0.06);
        for (idx, t) in threads.iter().enumerate() {
            let linked = t
                .linked_pulls
                .iter()
                .any(|p| p.url.eq_ignore_ascii_case(&dst.url));
            let id = t.id;
            rows = rows.child(
                row()
                    .id(("pr-target", idx))
                    .h(px(48.))
                    .flex_none()
                    .gap(px(8.))
                    .rounded(px(8.))
                    .px(px(9.))
                    .cursor_pointer()
                    .hover(move |s| s.bg(over))
                    .when(idx == dst.cursor, |s| s.bg(over))
                    .child(icon("message-square").size(px(16.)).text_color(self.dim()))
                    .child(
                        col()
                            .min_w_0()
                            .flex_1()
                            .child(div().truncate().child(t.title.clone()))
                            .child(
                                small()
                                    .truncate()
                                    .text_color(self.dim())
                                    .child(self.project_name(t.project)),
                            ),
                    )
                    .when_else(
                        linked,
                        |s| {
                            s.opacity(0.6)
                                .cursor_default()
                                .child(icon("check").size(px(14.)))
                                .child(small().text_color(self.dim()).child("Linked"))
                        },
                        |s| {
                            s.on_click(cx.listener(move |this, _, w, cx| {
                                this.choose_pull_target(Some(id), w, cx)
                            }))
                        },
                    ),
            );
        }
        Some(
            col()
                .id("pr-target-overlay")
                .absolute()
                .inset_0()
                .occlude()
                .items_center()
                .justify_center()
                .bg(self.dialog_tint(false, 0x00000090))
                .on_click(cx.listener(|this, _, w, cx| this.choose_pull_target(None, w, cx)))
                .child(
                    col()
                        .id("pr-target-dialog")
                        .occlude()
                        .w(px(448.))
                        .max_w_full()
                        .max_h(relative(0.85))
                        .bg(self.surface())
                        .border_1()
                        .border_color(self.edge())
                        .rounded(px(16.))
                        .shadow_xl()
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .child(
                            row()
                                .h(px(48.))
                                .px(px(16.))
                                .gap(px(6.))
                                .flex_none()
                                .child(icon("search").size(px(16.)))
                                .child(
                                    Input::new(&dst.input)
                                        .appearance(false)
                                        .bordered(false)
                                        .flex_1(),
                                ),
                        )
                        .child(rows),
                ),
        )
    }
}
