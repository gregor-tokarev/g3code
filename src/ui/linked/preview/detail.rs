use super::*;

fn check_state(v: &Value) -> (&'static str, u32) {
    match v["conclusion"].as_str().or_else(|| v["state"].as_str()) {
        Some("SUCCESS") => ("circle-check", 0x16b57d),
        Some("SKIPPED" | "NEUTRAL") => ("circle-minus", 0x929298),
        Some("ERROR" | "FAILURE" | "CANCELLED" | "TIMED_OUT" | "ACTION_REQUIRED") => {
            ("circle-x", 0xf54652)
        }
        _ => ("clock", 0xefaa34),
    }
}

impl Workspace {
    pub(in crate::ui) fn pr_status(&self, v: &Value) -> (&'static str, Rgba) {
        match v["state"].as_str() {
            Some("MERGED") => ("git-merge", rgb(0x9866db)),
            Some("CLOSED") => ("git-pull-request-closed", self.pr_red()),
            _ if v["isDraft"] == true => ("git-pull-request-draft", self.dim()),
            _ => (PULL_REQUEST_ICON, self.pr_green()),
        }
    }
    pub(in crate::ui) fn pr_green(&self) -> Rgba {
        rgb(if self.state.options.light {
            0x008754
        } else {
            0x00d697
        })
    }
    pub(in crate::ui) fn pr_red(&self) -> Rgba {
        rgb(if self.state.options.light {
            0xe71926
        } else {
            0xff6467
        })
    }
    pub(in crate::ui) fn pr_line(&self) -> Rgba {
        self.fg().opacity(0.065)
    }

    pub(in crate::ui) fn pr_time(&self, text: &str) -> String {
        chrono::DateTime::parse_from_rfc3339(text)
            .map(|t| self.relative_time(t.timestamp()))
            .unwrap_or_default()
    }
    pub(in crate::ui) fn pr_avatar(&self, author: &str, size: f32) -> Div {
        row()
            .size(px(size))
            .flex_none()
            .rounded_full()
            .overflow_hidden()
            .bg(self.over())
            .justify_center()
            .text_size(px(size * 0.57))
            .text_color(self.fg())
            .when_else(
                self.pull_avatars.get(author).is_some_and(Option::is_some),
                |r| {
                    r.children(
                        self.pull_avatars
                            .get(author)
                            .and_then(|a| a.clone())
                            .map(|a| img(a).size_full().rounded_full()),
                    )
                },
                |r| r.child(author.chars().take(1).collect::<String>().to_uppercase()),
            )
    }

    fn pr_button_base(
        &self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
    ) -> Stateful<Div> {
        let label = label.into();
        row()
            .id(id)
            .aria_label(label.clone())
            .cursor_pointer()
            .flex_none()
            .justify_center()
            .gap(px(4.))
            .h(px(24.))
            .rounded(px(7.))
            .text_color(self.dim())
            .text_size(px(12.))
            .line_height(px(16.))
            .tooltip(move |w, cx| Tooltip::new(label.clone()).build(w, cx))
    }

    pub(super) fn pr_button(
        &self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
    ) -> Stateful<Div> {
        let over = self.over();
        self.pr_button_base(id, label).hover(move |r| r.bg(over))
    }

    pub(in crate::ui) fn pull_detail_view(
        &self,
        p: &PullPreview,
        inbox: bool,
        cx: &Context<Self>,
    ) -> Div {
        let root = col()
            .relative()
            .size_full()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .text_color(self.fg())
            .text_size(px(14.));
        let mut root = root.child(self.pr_header(p, inbox, cx));
        if let Some(error) = &p.error {
            root = root.child(
                small()
                    .p(px(16.))
                    .text_color(self.pr_red())
                    .child(error.clone()),
            );
        }
        if let Some(data) = &p.data {
            let tab = if p.tab == "Guide" && !self.pref_on("source.guides", false) {
                "Summary"
            } else {
                p.tab
            };
            root = root.child(self.pr_tabs(p, data, tab, inbox, cx));
            if tab == "Code" {
                root = root.child(self.pr_code(p, inbox, cx));
            } else {
                let content = match tab {
                    "Timeline" => self.pr_timeline(p, data, inbox, cx),
                    "Guide" => self.review_guide(p, inbox, cx),
                    _ => self.pr_summary(p, data, inbox, cx),
                };
                root = root.child(
                    col()
                        .id(SharedString::from(format!("pr-{}-{tab}", p.url)))
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .child(content.flex_none()),
                );
            }
        } else if p.serial.is_some() {
            root = root.child(
                small()
                    .p(px(16.))
                    .text_color(self.dim())
                    .child("Loading pull request…"),
            );
        }
        if let Some(popup) = &p.controls.popup {
            root = root.child(self.pr_popup(p, popup, inbox, cx));
        }
        root
    }

    fn pr_header(&self, p: &PullPreview, inbox: bool, cx: &Context<Self>) -> Div {
        let (repo, n) = LinkedPull::reference(&p.url, None).unwrap_or_default();
        let url = p.url.clone();
        let data = p.data.as_ref().unwrap_or(&Value::Null);
        let color = self.pr_status(data).1;
        let mut top = row()
            .h(px(24.))
            .w_full()
            .gap(px(4.))
            .child(
                self.pr_button("pr-link", "Open on GitHub")
                    .flex_initial()
                    .min_w_0()
                    .gap(px(3.))
                    .child(div().min_w_0().truncate().font_weight(weight()).child(repo))
                    .child(div().flex_none().text_color(color).child(format!("#{n}")))
                    .child(icon("external-link").size(px(10.)).text_color(color))
                    .on_click(cx.listener(move |_, _, _, cx| cx.open_url(&url))),
            )
            .child(spacer());
        if p.controls.mutation.is_some() || p.serial.is_some() && p.data.is_some() {
            top = top.child(icon("loader").size(px(13.)).text_color(self.dim()));
        }
        if inbox {
            let n = self
                .state
                .threads
                .iter()
                .filter(|t| {
                    t.linked_pulls
                        .iter()
                        .any(|q| q.url.eq_ignore_ascii_case(&p.url))
                })
                .count();
            if n > 0 {
                top = top.child(
                    self.pr_button("pr-threads", "Linked threads")
                        .px(px(5.))
                        .child(icon("message-square").size(px(14.)).text_color(self.dim()))
                        .child(n.to_string())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.set_pr_popup(true, Some(Popup::Threads), cx)
                        })),
                );
            }
        }
        if data["state"] == "OPEN" && self.can_change_pull(p) {
            let project = if inbox {
                self.inbox.as_ref().and_then(|i| {
                    i.rows
                        .iter()
                        .find(|(_, v)| v["url"] == p.url)
                        .map(|(id, _)| *id)
                })
            } else {
                self.current().and_then(|t| t.project)
            };
            let action = if data["isDraft"] == true {
                PullAction::Ready
            } else {
                self.default_merge_action(project)
            };
            let label = match &action {
                PullAction::Ready => "Ready for review",
                PullAction::Squash => "Squash and merge",
                PullAction::Rebase => "Rebase and merge",
                _ => "Merge",
            };
            let blocked = !matches!(action, PullAction::Ready) && data["mergeable"] == "CONFLICTING";
            top = top.child(
                self.pr_button_base(
                    "pr-merge",
                    if blocked {
                        "Resolve conflicts on GitHub"
                    } else {
                        action.label()
                    },
                )
                .bg(rgb(0x1c4fe3))
                .when(!blocked, |s| s.hover(|s| s.bg(rgb(0x1742c2))))
                .text_color(rgb(0xffffff))
                .px(px(8.))
                .font_weight(weight())
                .child(icon("git-merge").size(px(13.)).text_color(rgb(0xffffff)))
                .child(label)
                .when_else(
                    blocked,
                    |s| s.opacity(0.5).cursor_default(),
                    |s| {
                        s.on_click(cx.listener(move |this, _, _, cx| {
                            this.set_pr_popup(inbox, Some(Popup::Confirm(action.clone())), cx)
                        }))
                    },
                ),
            );
        } else if !data.is_null() && data["state"] != "OPEN" {
            top = top.child(
                small()
                    .text_color(color)
                    .child(if data["state"] == "MERGED" {
                        "Merged"
                    } else {
                        "Closed"
                    }),
            );
        }
        if inbox
            && self.state.pull_actions
            && self.state.client_scopes.is_none()
            && data["headRefOid"].is_string()
        {
            top = top.child(
                self.pr_button("pr-checkout", "Check out")
                    .border_1()
                    .border_color(self.edge())
                    .px(px(8.))
                    .font_weight(weight())
                    .text_color(self.fg())
                    .child(icon("git-branch").size(px(14.)).text_color(self.dim()))
                    .child(if self.pr_checkout.is_some() {
                        "Checking out…"
                    } else {
                        "Check out"
                    })
                    .child(icon("chevron-down").size(px(12.)).text_color(self.dim()))
                    .when(self.pr_checkout.is_none(), |s| {
                        s.on_click(cx.listener(|this, _, _, cx| {
                            this.set_pr_popup(true, Some(Popup::Checkout), cx)
                        }))
                    }),
            );
        }
        top = top.child(
            self.pr_button("pr-actions", "Pull request actions")
                .w(px(24.))
                .child(icon("ellipsis").size(px(16.)).text_color(self.dim()))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.set_pr_popup(inbox, Some(Popup::Actions), cx)
                })),
        );

        let mut header = col()
            .flex_none()
            .px(px(16.))
            .pt(px(2.))
            .pb(px(17.))
            .gap(px(6.))
            .border_b_1()
            .border_color(self.pr_line())
            .child(top);
        if p.data.is_none() {
            return header;
        }
        let author = field(&data["author"], "login");
        let cmd = format!("gh pr checkout {n}");
        let link = p.url.clone();
        let stats = row()
            .flex_none()
            .gap(px(5.))
            .text_color(self.dim())
            .child(icon("file-diff").size(px(13.)).text_color(self.dim()))
            .child(format!(
                "{} files",
                data["changedFiles"]
                    .as_u64()
                    .unwrap_or(items(data, "files").len() as u64)
            ))
            .child(
                row()
                    .gap(px(4.))
                    .ml(px(2.))
                    .font_family("monospace")
                    .child(
                        div()
                            .text_color(self.pr_green())
                            .child(format!("+{}", data["additions"])),
                    )
                    .child(
                        div()
                            .text_color(self.pr_red())
                            .child(format!("-{}", data["deletions"])),
                    ),
            );
        header = header
            .child(title(field(data, "title")).line_height(px(22.)))
            .child(
                row()
                    .h(px(24.))
                    .gap(px(6.))
                    .text_size(px(12.))
                    .text_color(self.dim())
                    .child(self.pr_avatar(&author, 16.))
                    .child(
                        div()
                            .font_weight(weight())
                            .text_color(self.fg())
                            .min_w_0()
                            .truncate()
                            .child(author),
                    )
                    .child("·")
                    .child(div().min_w_0().truncate().child(format!(
                        "updated {}",
                        self.pr_time(&field(data, "updatedAt"))
                    )))
                    .child(spacer())
                    .child(
                        self.pr_button("copy-checkout", "Copy checkout command")
                            .font_family("monospace")
                            .px(px(4.))
                            .child(cmd.clone())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(cmd.clone()));
                                this.temporary_notice("Copied checkout command".into(), cx);
                            })),
                    ),
            )
            .child(
                row()
                    .mt(px(11.))
                    .h(px(18.))
                    .gap(px(8.))
                    .text_size(px(12.))
                    .text_color(self.dim())
                    .child(
                        row()
                            .id("pr-branches")
                            .gap(px(6.))
                            .min_w_0()
                            .font_family("monospace")
                            .opacity(0.8)
                            .child(div().truncate().child(field(data, "baseRefName")))
                            .child(icon("arrow-left").size(px(14.)).text_color(self.dim()))
                            .child(div().min_w_0().truncate().child(field(data, "headRefName"))),
                    )
                    .child(spacer())
                    .child(
                        self.pr_button("pr-file-count", "Show changes")
                            .child(stats)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if this.preview(inbox).is_some_and(|p| p.url == link) {
                                    this.pr_tab("Code", inbox, cx);
                                }
                            })),
                    ),
            );
        header
    }

    fn pr_tab(&mut self, tab: &'static str, inbox: bool, cx: &mut Context<Self>) {
        if let Some(p) = self.preview_mut(inbox) {
            p.tab = tab;
            p.controls.popup = None;
        }
        if tab == "Code" {
            self.load_pull_diff(inbox);
        }
        cx.notify();
    }

    fn pr_sort(&self, p: &PullPreview, inbox: bool, cx: &Context<Self>) -> Stateful<Div> {
        self.pr_button("pr-sort", "Change sort order")
            .px(px(6.))
            .font_weight(weight())
            .child(icon("arrow-down-up").size(px(12.)).text_color(self.dim()))
            .child(if p.controls.oldest {
                "Oldest first"
            } else {
                "Newest first"
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(p) = this.preview_mut(inbox) {
                    p.controls.oldest ^= true;
                }
                cx.notify();
            }))
    }

    fn pr_tabs(
        &self,
        p: &PullPreview,
        data: &Value,
        current: &str,
        inbox: bool,
        cx: &Context<Self>,
    ) -> Div {
        let mut tabs = row()
            .h(px(28.))
            .p(px(2.))
            .rounded(px(8.))
            .bg(self.fg().opacity(0.065))
            .flex_none();
        for tab in ["Summary", "Timeline", "Code"]
            .into_iter()
            .chain(self.pref_on("source.guides", false).then_some("Guide"))
        {
            let active = tab == current;
            let fg = self.fg();
            tabs = tabs.child(
                row()
                    .id(tab)
                    .aria_label(tab)
                    .h(px(24.))
                    .px(px(11.5))
                    .rounded(px(6.))
                    .text_size(px(14.))
                    .line_height(px(20.))
                    .font_weight(weight())
                    .cursor_pointer()
                    .text_color(if active { fg } else { self.dim() })
                    .hover(move |s| s.text_color(fg))
                    .when(active, |s| s.bg(self.bg()).shadow_sm())
                    .child(tab)
                    .on_click(cx.listener(move |this, _, _, cx| this.pr_tab(tab, inbox, cx))),
            );
        }
        let mut bar = row()
            .h(px(45.))
            .flex_none()
            .w_full()
            .px(px(16.))
            .gap(px(6.))
            .border_b_1()
            .border_color(self.pr_line())
            .child(tabs)
            .child(spacer())
            .text_size(px(11.))
            .text_color(self.dim());
        if current == "Summary" {
            let checks = items(data, "statusCheckRollup");
            let mut status = ("circle-dot", self.dim(), "No checks reported".to_owned());
            if !checks.is_empty() {
                let fail = checks
                    .iter()
                    .filter(|c| check_state(c).0 == "circle-x")
                    .count();
                let pending = checks
                    .iter()
                    .filter(|c| check_state(c).0 == "clock")
                    .count();
                status = if fail > 0 {
                    ("circle-x", self.pr_red(), format!("{fail} failed"))
                } else if pending > 0 {
                    ("clock", rgb(0xefaa34), format!("{pending} pending"))
                } else {
                    ("circle-check", self.pr_green(), "Checks passed".into())
                };
            }
            bar = bar.child(
                self.pr_button("checks-status", "Show checks")
                    .flex_initial()
                    .min_w_0()
                    .child(icon(status.0).size(px(14.)).text_color(status.1))
                    .child(div().min_w_0().truncate().child(status.2))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(p) = this.preview_mut(inbox) {
                            p.checks ^= true;
                        }
                        cx.notify();
                    })),
            );
        } else if current == "Timeline" {
            bar = bar
                .child(icon("message-square").size(px(12.)).text_color(self.dim()))
                .child(items(data, "comments").len().to_string())
                .child("·")
                .child(
                    icon("git-commit-horizontal")
                        .size(px(12.))
                        .text_color(self.dim()),
                )
                .child(items(data, "commits").len().to_string())
                .child(self.pr_sort(p, inbox, cx));
        }
        bar
    }

    fn pr_summary(&self, p: &PullPreview, data: &Value, inbox: bool, cx: &Context<Self>) -> Div {
        let mut body = col()
            .px(px(16.))
            .pt(px(6.))
            .pb(px(22.))
            .text_size(px(12.))
            .text_color(self.dim());
        for (labels, name, glyph, add) in [
            (false, "Reviewers", "users", "user-plus"),
            (true, "Labels", "tag", "tag"),
        ] {
            let names = items(data, if labels { "labels" } else { "reviewRequests" })
                .iter()
                .filter_map(|r| r["login"].as_str().or_else(|| r["name"].as_str()))
                .collect::<Vec<_>>();
            let mut line = row().min_h(px(32.)).gap(px(6.)).child(
                row()
                    .gap(px(6.))
                    .w(px(98.))
                    .flex_none()
                    .child(icon(glyph).size(px(14.)).text_color(self.dim()))
                    .child(name),
            );
            line = line.child(
                div()
                    .min_w_0()
                    .when(!names.is_empty(), |s| s.text_color(self.fg()))
                    .child(if names.is_empty() {
                        "None".into()
                    } else {
                        names.join(", ")
                    }),
            );
            if self.can_change_pull(p) {
                line = line.child(
                    self.pr_button(
                        name,
                        if labels {
                            "Edit labels"
                        } else {
                            "Edit reviewers"
                        },
                    )
                    .w(px(22.))
                    .child(icon(add).size(px(14.)).text_color(self.dim()))
                    .on_click(cx.listener(move |this, _, w, cx| {
                        this.edit_pr_metadata(inbox, labels, w, cx)
                    })),
                );
            }
            body = body.child(line);
        }
        let section = |label: &'static str, text: String, open: bool| {
            self.pr_button(label, label)
                .font_weight(weight())
                .gap(px(6.))
                .child(text)
                .child(
                    icon(if open {
                        "chevron-down"
                    } else {
                        "chevron-right"
                    })
                    .size(px(12.))
                    .text_color(self.dim()),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(p) = this.preview_mut(inbox) {
                        match label {
                            "Description" => p.controls.description_hidden ^= true,
                            "Comments" => p.controls.comments_hidden ^= true,
                            _ => p.checks ^= true,
                        }
                    }
                    cx.notify();
                }))
        };
        body = body.child(row().mt(px(8.)).child(section(
            "Description",
            "Description".into(),
            !p.controls.description_hidden,
        )));
        if !p.controls.description_hidden {
            let text = field(data, "body");
            body = body.child(
                col()
                    .mt(px(8.))
                    .mb(px(8.))
                    .text_color(self.fg().opacity(0.9))
                    .text_size(px(14.))
                    .line_height(px(22.))
                    .when_else(
                        text.trim().is_empty(),
                        |s| {
                            s.child(
                                small()
                                    .text_color(self.dim())
                                    .child("No description provided."),
                            )
                        },
                        |s| {
                            s.child(
                                TextView::markdown(
                                    SharedString::from(format!("pr-desc-{}", p.url)),
                                    text,
                                )
                                .selectable(true),
                            )
                        },
                    ),
            );
        }
        body = body.child(
            row()
                .mt(px(16.))
                .child(section("Checks", "Checks".into(), p.checks)),
        );
        if p.checks {
            let checks = items(data, "statusCheckRollup");
            if checks.is_empty() {
                body = body.child(div().py(px(10.)).child("No checks reported"));
            }
            for (i, v) in checks.iter().enumerate() {
                let (glyph, color) = check_state(v);
                let url = v["detailsUrl"]
                    .as_str()
                    .or_else(|| v["targetUrl"].as_str())
                    .filter(|url| url.starts_with("https://"))
                    .map(str::to_owned);
                let name = v["name"]
                    .as_str()
                    .or_else(|| v["context"].as_str())
                    .unwrap_or("Check")
                    .to_owned();
                let over = self.over();
                body = body.child(
                    row()
                        .id(("pr-check", i))
                        .py(px(6.))
                        .gap(px(6.))
                        .child(icon(glyph).size(px(14.)).text_color(rgb(color)))
                        .child(div().text_color(self.fg()).child(name))
                        .when_some(url, |s, url| {
                            s.cursor_pointer()
                                .hover(move |s| s.bg(over))
                                .child(icon("arrow-up-right").size(px(12.)))
                                .on_click(cx.listener(move |_, _, _, cx| cx.open_url(&url)))
                        }),
                );
            }
        }
        let mut comments = ["comments", "reviews"]
            .into_iter()
            .flat_map(|kind| items(data, kind).iter().map(move |c| (kind, c)))
            .filter(|(kind, c)| *kind == "comments" || !field(c, "body").trim().is_empty())
            .collect::<Vec<_>>();
        let date = |v: &Value| {
            field(
                v,
                if v["submittedAt"].is_string() {
                    "submittedAt"
                } else {
                    "createdAt"
                },
            )
        };
        comments.sort_by_cached_key(|(_, v)| date(v));
        if !p.controls.oldest {
            comments.reverse();
        }
        body = body.child(
            row()
                .mt(px(16.))
                .gap(px(6.))
                .child(section(
                    "Comments",
                    format!("Comments ({})", comments.len()),
                    !p.controls.comments_hidden,
                ))
                .child(spacer())
                .child(
                    self.pr_button("pr-filter", "Filter comments")
                        .px(px(4.))
                        .font_weight(weight())
                        .child(icon("list-filter").size(px(12.)).text_color(self.dim()))
                        .child(p.controls.filter.unwrap_or("Filter"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.set_pr_popup(inbox, Some(Popup::Filter), cx)
                        })),
                )
                .child(self.pr_sort(p, inbox, cx)),
        );
        if !p.controls.comments_hidden {
            comments.retain(|(kind, _)| match p.controls.filter {
                Some("Reviews") => *kind == "reviews",
                Some("Comments") => *kind == "comments",
                _ => true,
            });
            if comments.is_empty() {
                body = body.child(div().mt(px(16.)).child(if p.controls.filter.is_some() {
                    "No matching comments."
                } else {
                    "No comments yet."
                }));
            }
            for (i, (_, v)) in comments.iter().enumerate() {
                let author = field(&v["author"], "login");
                body = body.child(
                    col()
                        .gap(px(6.))
                        .py(px(12.))
                        .child(
                            row()
                                .gap(px(6.))
                                .child(self.pr_avatar(&author, 18.))
                                .child(
                                    div()
                                        .text_color(self.fg())
                                        .font_weight(weight())
                                        .child(author),
                                )
                                .child(self.pr_time(&date(v))),
                        )
                        .child(
                            div().text_size(px(14.)).text_color(self.fg()).child(
                                TextView::markdown(("pr-comment", i), field(v, "body"))
                                    .selectable(true),
                            ),
                        ),
                );
            }
        }
        body
    }

    fn pr_timeline(&self, p: &PullPreview, data: &Value, inbox: bool, cx: &Context<Self>) -> Div {
        let mut events = vec![(field(data, "createdAt"), "opened", data)];
        for (kind, key) in [
            ("commits", "committedDate"),
            ("comments", "createdAt"),
            ("reviews", "submittedAt"),
        ] {
            for v in items(data, kind) {
                events.push((field(v, key), kind, v));
            }
        }
        if data["mergedAt"].is_string() {
            events.push((field(data, "mergedAt"), "merged", data));
        } else if data["closedAt"].is_string() {
            events.push((field(data, "closedAt"), "closed", data));
        }
        events.sort_by(|a, b| a.0.cmp(&b.0));
        if !p.controls.oldest {
            events.reverse();
        }
        let len = events.len();
        let mut body = col()
            .px(px(24.))
            .pt(px(10.))
            .text_size(px(12.))
            .text_color(self.fg());
        for (i, (date, kind, v)) in events.into_iter().enumerate() {
            let mut line = row()
                .id(("pr-event", i))
                .relative()
                .items_start()
                .py(px(14.))
                .gap(px(18.))
                .min_h(px(66.));
            let mut rail = col()
                .relative()
                .w(px(28.))
                .flex_none()
                .items_center()
                .pt(px(4.));
            let mut text = col().min_w_0().flex_1().gap(px(2.));
            let mut meta = row().gap(px(8.)).text_size(px(11.)).text_color(self.dim());
            if i + 1 < len {
                line = line.child(
                    div()
                        .absolute()
                        .top(px(49.))
                        .bottom(-px(10.))
                        .left(px(13.))
                        .w(px(1.))
                        .bg(self.pr_line()),
                );
            }
            if kind == "commits" {
                let sha = field(v, "oid");
                let login = field(&v["authors"][0], "login");
                rail = rail.child(self.pr_avatar(&login, 28.));
                text = text.child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(field(v, "messageHeadline")),
                );
                meta = meta.child(
                    div()
                        .font_family("monospace")
                        .child(sha.chars().take(7).collect::<String>()),
                );
                let over = self.over();
                line = line
                    .cursor_pointer()
                    .rounded(px(8.))
                    .hover(move |s| s.bg(over))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.select_pr_commit(inbox, Some(sha.clone()), cx)
                    }));
            } else {
                let (glyph, label) = match kind {
                    "opened" => (PULL_REQUEST_ICON, "Pull request opened".to_owned()),
                    "merged" => ("git-merge", "Pull request merged".into()),
                    "closed" => ("git-pull-request-closed", "Pull request closed".into()),
                    "reviews" => (
                        "clipboard-check",
                        format!(
                            "{}  {}",
                            field(&v["author"], "login"),
                            field(v, "state").replace('_', " ").to_lowercase()
                        ),
                    ),
                    _ => (
                        "message-square",
                        format!("{}  commented", field(&v["author"], "login")),
                    ),
                };
                rail = rail.child(icon(glyph).size(px(14.)).mt(px(7.)).text_color(self.dim()));
                text = text.child(div().font_weight(FontWeight::SEMIBOLD).child(
                    if kind == "opened" {
                        format!("{}  {label}", field(&data["author"], "login"))
                    } else {
                        label
                    },
                ));
            }
            text = text.child(meta.child(self.pr_time(&date)));
            if matches!(kind, "reviews" | "comments") && !field(v, "body").is_empty() {
                text = text.child(
                    TextView::markdown(("event-text", i), field(v, "body")).selectable(true),
                );
            }
            line = line.child(rail).child(text);
            if kind == "commits" && items(data, "commits").len() == 1 {
                line = line.child(
                    row()
                        .mt(px(9.))
                        .gap(px(4.))
                        .font_family("monospace")
                        .text_size(px(10.))
                        .child(
                            div()
                                .text_color(self.pr_green())
                                .child(format!("+{}", data["additions"])),
                        )
                        .child(
                            div()
                                .text_color(self.pr_red())
                                .child(format!("-{}", data["deletions"])),
                        ),
                );
            }
            body = body.child(line);
        }
        body
    }
}
