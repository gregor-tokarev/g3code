use super::*;
mod preview;
pub(super) use preview::PullPreview;

fn compact_ref(label: &str, limit: usize) -> String {
    if label.chars().count() <= limit {
        return label.to_owned();
    }
    let left = label.chars().take(limit / 2).collect::<String>();
    let right = label
        .chars()
        .rev()
        .take((limit - 1) / 2)
        .collect::<Vec<_>>();
    format!("{left}…{}", right.into_iter().rev().collect::<String>())
}

pub(super) fn indicator(pull: &LinkedPull) -> (&'static str, Rgba) {
    match pull.state.as_str() {
        "MERGED" => ("git-merge", rgb(0xc4b5fd)),
        "CLOSED" => ("git-pull-request-closed", rgb(0xf87171)),
        _ if pull.is_draft => ("git-pull-request-draft", rgb(0x929298)),
        "UNKNOWN" => (PULL_REQUEST_ICON, rgb(0x929298)),
        _ => (PULL_REQUEST_ICON, rgb(0x16b57d)),
    }
}

impl Workspace {
    pub(super) fn has_links(&self) -> bool {
        self.current().is_some_and(|t| !t.linked_pulls.is_empty())
    }

    pub(super) fn link_dialog(&self, id: Id, cx: &Context<Self>) -> Stateful<Div> {
        let input = self.query.read(cx).value();
        let link = LinkedPull::reference(&input, self.status.github.as_deref());
        let pending = self.linking.is_some();
        let enabled = !pending && link.is_ok() && self.selected == Some(id);
        let message = match link {
            Ok((repo, number)) => Some((format!("github.com/{repo} #{number}"), self.dim())),
            Err(err) if !input.is_empty() => Some((err.to_owned(), rgb(0xff4949))),
            _ => None,
        };
        let mut header = col().p(px(24.)).gap(px(8.))
            .child(title("Link pull request").text_size(px(20.)).line_height(px(28.)))
            .child(div().text_color(self.dim()).child("Attach a pull request to this thread by its URL, or by its number for this thread's repository."))
            .child(row().mt(px(8.)).h(px(32.)).min_w_0().rounded(px(8.))
                .border_1().border_color(rgb(0x3265f5)).bg(if self.state.options.light { self.bg() } else { rgb(0x090909) })
                .child(row().size_full().rounded(px(7.)).border(px(3.)).border_color(rgba(0x3265f545))
                    .child(Input::new(&self.query).aria_label("Pull request URL or number").appearance(false).bordered(false).disabled(pending).w_full())))
            .child(self.tool("x", Act::Dismiss, cx).absolute().top(px(10.)).right(px(10.)));
        if let Some((hint, color)) = message {
            header = header.child(small().mt(px(8.)).truncate().text_color(color).child(hint));
        }
        let footer = row()
            .h(px(61.))
            .px(px(24.))
            .gap(px(8.))
            .justify_end()
            .border_t_1()
            .border_color(self.edge())
            .bg(if self.state.options.light {
                self.surface()
            } else {
                rgb(0x060606)
            })
            .child(
                self.border_button("cancel-link", Act::Dismiss, cx)
                    .px(px(8.))
                    .when(!self.state.options.light, |s| s.border_color(rgb(0x303030)))
                    .child("Cancel"),
            )
            .child(
                self.primary("save-link", Act::Submit, cx)
                    .px(px(10.))
                    .when(!enabled, |s| s.opacity(0.6).cursor_default())
                    .child(if pending { "Linking..." } else { "Link" }),
            );
        col()
            .id("pr-link-dialog")
            .relative()
            .max_w_full()
            .w(px(576.))
            .overflow_hidden()
            .rounded(px(16.))
            .border_1()
            .border_color(self.edge())
            .bg(self.bg())
            .shadow_xl()
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(header)
            .child(footer)
    }

    pub(super) fn load_linked_avatars(&mut self, cx: &mut Context<Self>) {
        // Load only the visible thread's GitHub logins, never an arbitrary URL
        // from a repository or a remote server. Keep the cache window-local.
        let authors = self
            .current()
            .into_iter()
            .flat_map(|t| &t.linked_pulls)
            .filter_map(|pr| pr.author["login"].as_str())
            .chain(
                self.pull_preview
                    .iter()
                    .chain(self.inbox.iter().filter_map(|p| p.preview.as_ref()))
                    .filter_map(|p| p.data.as_ref())
                    .filter_map(|data| data["author"]["login"].as_str()),
            )
            .chain(self.inbox.iter().flat_map(|page| {
                page.rows
                    .iter()
                    .filter(|(_, r)| r["state"] == "OPEN")
                    .filter_map(|(_, r)| r["author"]["login"].as_str())
            }))
            .filter(|login| {
                !login.is_empty()
                    && login.len() <= 39
                    && login
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-')
                    && !self.pull_avatars.contains_key(*login)
            })
            .take(12)
            .map(str::to_owned)
            .collect::<HashSet<_>>();
        for author in authors {
            if self.pull_avatars.len() >= 128 {
                break;
            }
            self.pull_avatars.insert(author.clone(), None);
            let url = format!("https://avatars.githubusercontent.com/{author}?s=64");
            let task = cx.background_spawn(async move {
                let output = std::process::Command::new("curl")
                    .args([
                        "-q",
                        "--fail",
                        "--silent",
                        "--max-time",
                        "6",
                        "--max-filesize",
                        "131072",
                        &url,
                    ])
                    .stdin(std::process::Stdio::null())
                    .env_remove("G3_TOKEN")
                    .env_remove("G3_READ_TOKEN")
                    .output()
                    .ok()?;
                if !output.status.success() {
                    return None;
                }
                let format = match image::guess_format(&output.stdout).ok()? {
                    image::ImageFormat::Jpeg => ImageFormat::Jpeg,
                    image::ImageFormat::Png => ImageFormat::Png,
                    _ => return None,
                };
                Some(std::sync::Arc::new(Image::from_bytes(
                    format,
                    output.stdout,
                )))
            });
            cx.spawn(async move |weak, cx| {
                if let Some(image) = task.await {
                    let _ = weak.update(cx, |this, cx| {
                        this.pull_avatars.insert(author, Some(image));
                        cx.notify();
                    });
                }
            })
            .detach();
        }
    }

    pub(super) fn linked_view(
        &mut self,
        focus: &FocusHandle,
        show_focus: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        self.load_linked_avatars(cx);
        let Some(t) = self.current() else {
            return col();
        };
        let link = Act::Menu(Menu::Field(Field::LinkPull(t.id)));
        if t.linked_pulls.is_empty() {
            return col()
                .flex_1()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .p(px(24.))
                .child(icon("link-2").size(px(24.)).text_color(self.dim()).opacity(0.6))
                .child(div().font_weight(weight()).child("No linked pull requests"))
                .child(
                    small()
                        .w(px(240.))
                        .text_center()
                        .line_height(px(16.))
                        .text_color(self.dim())
                        .child("Pull requests the agent opens from this thread land here. Link one yourself from a URL or a number."),
                )
                .child(
                    self.border_button("link-pull", link, cx)
                        .track_focus(focus)
                        .aria_label("Link pull request")
                        .w(px(146.))
                        .px(px(4.))
                        .gap(px(4.))
                        .rounded(px(8.))
                        .when(!self.state.options.light, |s| s.bg(rgb(0x0a0a0a)).border_color(rgb(0x292929)))
                        .when(show_focus, |s| s.focus(|s| s.border_2().border_color(rgb(0x336af6))))
                        .child(icon("plus").size(px(14.)))
                        .child("Link pull request"),
                );
        }
        let mut rows = col()
            .id("linked-items")
            .flex_1()
            .min_h_0()
            .p(px(6.))
            .track_scroll(&self.panel_state.link_scroll)
            .overflow_y_scroll();
        let cursor = self.panel_state.link_cursor.min(t.linked_pulls.len() - 1);
        for (idx, pull) in t.linked_pulls.iter().enumerate() {
            let group = SharedString::from(format!("linked-row-{}", pull.key));
            let anchor = std::rc::Rc::new(std::cell::Cell::new(Point::<Pixels>::default()));
            let bounds = anchor.clone();
            let (glyph, color) = indicator(pull);
            let url = pull.url.clone();
            let menu = Act::Menu(Menu::Pull(t.id, pull.key));
            let button_menu = menu.clone();
            let mono = if cfg!(target_os = "macos") {
                "Menlo"
            } else {
                "Liberation Mono"
            };
            let repo = pull
                .url
                .trim_start_matches("https://github.com/")
                .split("/pull/")
                .next()
                .unwrap_or("");
            let age = chrono::DateTime::parse_from_rfc3339(&pull.updated_at)
                .ok()
                .map(|d| {
                    let hours = (now() - d.timestamp()).max(0) / 3600;
                    if hours < 1 {
                        "<1h ago".into()
                    } else if hours < 24 {
                        format!("{hours}h ago")
                    } else {
                        format!("{}d ago", hours / 24)
                    }
                })
                .unwrap_or_default();
            let info = row()
                .w_full()
                .min_w_0()
                .gap(px(6.))
                .child(
                    div()
                        .text_color(self.dim())
                        .text_size(px(12.))
                        .font_family(mono)
                        .child(format!("#{}", pull.number)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(pull.title.clone()),
                )
                .child(
                    small()
                        .font_family(mono)
                        .text_size(px(11.))
                        .text_color(rgb(0x36d399))
                        .child(format!("+{}", pull.additions)),
                )
                .child(
                    small()
                        .font_family(mono)
                        .text_size(px(11.))
                        .text_color(rgb(0xff6467))
                        .child(format!("-{}", pull.deletions)),
                );
            let author = pull.author["login"].as_str().unwrap_or_default().to_owned();
            let details = row()
                .w_full()
                .min_w_0()
                .gap(px(6.))
                .text_size(px(11.))
                .line_height(px(16.))
                .text_color(self.dim())
                .child(
                    row()
                        .gap(px(3.))
                        .child(
                            row()
                                .size(px(14.))
                                .rounded_full()
                                .bg(self.over())
                                .justify_center()
                                .text_size(px(9.))
                                .text_color(self.fg())
                                .overflow_hidden()
                                .when_else(
                                    self.pull_avatars.get(&author).is_some_and(Option::is_some),
                                    |r| {
                                        r.children(
                                            self.pull_avatars
                                                .get(&author)
                                                .and_then(|a| a.clone())
                                                .map(|a| img(a).size_full().rounded_full()),
                                        )
                                    },
                                    |r| {
                                        r.child(
                                            author
                                                .chars()
                                                .take(1)
                                                .collect::<String>()
                                                .to_uppercase(),
                                        )
                                    },
                                ),
                        )
                        .child(author),
                )
                .child(
                    div()
                        .font_family(mono)
                        .truncate()
                        .max_w(px(110.))
                        .child(compact_ref(repo, 14)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .font_family(mono)
                        .truncate()
                        .child(format!(
                            "{} → {}",
                            compact_ref(&pull.head_ref_name, 28),
                            pull.base_ref_name
                        )),
                )
                .child(
                    div()
                        .group_hover(group.clone(), |s| s.opacity(0.25))
                        .child(age),
                );
            rows = rows.child(
                row()
                    .id(("linked", idx))
                    .group(group.clone())
                    .relative()
                    .pl(px(8.))
                    .pr(px(5.))
                    .h(px(44.))
                    .flex_none()
                    .rounded(px(6.))
                    .gap(px(8.))
                    .hover(|s| s.bg(self.surface()))
                    .cursor_pointer()
                    .child(icon(glyph).size(px(16.)).text_color(color))
                    .child(
                        col()
                            .id(("pull-details", idx))
                            .min_w_0()
                            .line_height(px(18.))
                            .flex_1()
                            .border_1()
                            .border_color(transparent_black())
                            .rounded(px(4.))
                            .when(idx == cursor, |s| {
                                s.track_focus(focus)
                                    .when(show_focus && self.menu.is_none(), |s| {
                                        s.focus(|s| s.border_color(rgb(0x143684)))
                                    })
                            })
                            .child(info)
                            .child(details),
                    )
                    .child(
                        canvas(
                            move |b, _, _| {
                                bounds.set(point(b.right() - px(170.), b.bottom() + px(2.)))
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .inset_0(),
                    )
                    .child(
                        row()
                            .id(("pull-menu", idx))
                            .aria_label(format!("Actions for #{}", pull.number))
                            .cursor_pointer()
                            .justify_center()
                            .rounded(px(5.))
                            .on_click(cx.listener(move |this, _, w, cx| {
                                cx.stop_propagation();
                                this.panel_state.link_cursor = idx;
                                this.act(button_menu.clone(), w, cx);
                                this.menu_anchor = anchor.get();
                            }))
                            .absolute()
                            .bottom(px(2.))
                            .right(px(4.))
                            .p_0()
                            .size(px(20.))
                            .invisible()
                            .when(
                                matches!(self.menu, Some(Menu::Pull(_,key)) if key == pull.key),
                                |s| s.visible().bg(self.surface()),
                            )
                            .group_hover(group, |s| s.visible().bg(self.surface()))
                            .child(icon("ellipsis").size(px(14.))),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, _, w, cx| {
                            this.panel_state.link_cursor = idx;
                            this.act(menu.clone(), w, cx);
                        }),
                    )
                    .on_click(cx.listener(move |this, _, w, cx| {
                        this.act(Act::OpenPull(url.clone()), w, cx)
                    })),
            );
        }
        let open = t.linked_pulls.iter().filter(|p| p.state == "OPEN").count();
        let when = self.relative_time(t.linked_pulls[0].synced);
        col().flex_1().min_h_0().child(rows).child(
            row()
                .h(px(36.))
                .px(px(8.))
                .border_t_1()
                .border_color(self.edge())
                .child(
                    small()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(11.))
                        .truncate()
                        .text_color(self.dim())
                        .child(format!(
                            "{open} open · {} linked · synced {when}",
                            t.linked_pulls.len()
                        )),
                )
                .child(
                    self.button("link-pull", link, cx)
                        .text_size(px(12.))
                        .child(icon("plus").size(px(14.)))
                        .child("Link pull request"),
                ),
        )
    }
}

// The active checkout is a fallback, never an implicit link. Responses from
// an earlier thread or checkout must not override its successor.
pub(super) struct BranchPull {
    thread: Id,
    cwd: PathBuf,
    branch: String,
    repo: String,
    since: std::time::Instant,
    serial: Option<u64>,
    pull: Option<LinkedPull>,
}

impl Workspace {
    fn checkout_pull(&self) -> Option<&BranchPull> {
        let thread = self.current()?;
        self.branch_pull.as_ref().filter(|p| {
            p.thread == thread.id
                && p.cwd == thread.cwd
                && p.branch == self.status.branch
                && Some(&p.repo) == self.status.github.as_ref()
        })
    }

    pub(super) fn discover_branch_pull(&mut self) {
        let Some(t) = self.current() else { return };
        let Some(repo) = &self.status.github else {
            self.branch_pull = None;
            return;
        };
        if self.status.branch.is_empty()
            || !self.offer_github()
            || !self.state.pull_actions
            || self
                .checkout_pull()
                .is_some_and(|p| p.since.elapsed().as_secs() < 90)
        {
            return;
        }
        let (thread, cwd) = (t.id, t.cwd.clone());
        let serial = self
            .client
            .send(Request::Workspace(thread, WorkspaceAction::BranchPull))
            .ok();
        self.branch_pull = Some(BranchPull {
            thread,
            cwd,
            branch: self.status.branch.clone(),
            repo: repo.clone(),
            since: std::time::Instant::now(),
            serial,
            pull: self.checkout_pull().and_then(|p| p.pull.clone()),
        });
    }

    pub(super) fn current_pull(&self) -> Option<&LinkedPull> {
        let links = &self.current()?.linked_pulls;
        links
            .iter()
            .find(|p| p.state == "OPEN" && p.head_ref_name == self.status.branch)
            .or_else(|| links.iter().find(|p| p.state == "OPEN"))
            .or_else(|| links.first())
            .or_else(|| self.checkout_pull()?.pull.as_ref())
    }

    pub(super) fn open_branch_pull(&self) -> Option<&LinkedPull> {
        self.current().and_then(|t| {
            t.linked_pulls
                .iter()
                .chain(self.checkout_pull().and_then(|p| p.pull.as_ref()))
                .find(|p| {
                    p.state == "OPEN"
                        && (p.head_ref_name == self.status.branch
                            || p.review_branch(t.id) == self.status.branch)
                        && self.status.github.as_ref().is_some_and(|repo| {
                            LinkedPull::reference(&p.url, None)
                                .is_ok_and(|(r, _)| r.eq_ignore_ascii_case(repo))
                        })
                })
        })
    }

    pub(super) fn inspect_pull(&mut self, url: String) {
        if !self
            .pull_preview
            .as_ref()
            .is_some_and(|p| p.url.eq_ignore_ascii_case(&url) && p.serial.is_some())
        {
            self.fetch_pull(&url, false);
        }
        if self.panel != Some(Panel::PullRequest) {
            self.open_panel(Panel::PullRequest);
        }
    }
}
