use super::*;

const BLOCKS: &[(&str, &str)] = &[
    ("environment", "Environment and worktree"),
    ("openIn", "Open in editor"),
    ("scripts", "Project scripts"),
    ("branch", "Branch and pull request"),
    ("git", "Git actions"),
    ("servers", "Servers"),
    ("automations", "Automations"),
    ("relationships", "Lineage and side chats"),
    ("tasks", "Agent tasks"),
    ("usage", "Usage limits"),
    ("context", "Context window"),
    ("machineLoad", "Machine load"),
];

fn section(block: &'static str) -> &'static str {
    match block {
        "environment" | "openIn" | "scripts" => "workspace",
        "branch" | "git" => "versionControl",
        _ => block,
    }
}

#[derive(Clone, Copy)]
struct Moving {
    key: &'static str,
    label: &'static str,
    bg: Rgba,
    fg: Rgba,
    edge: Rgba,
}

impl Render for Moving {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        row()
            .h(px(32.))
            .px(px(10.))
            .rounded(px(8.))
            .gap(px(8.))
            .shadow_md()
            .bg(self.bg)
            .border_1()
            .border_color(self.edge)
            .text_color(self.fg)
            .text_size(px(13.))
            .child(icon("grip-vertical").size(px(12.)))
            .child(self.label)
    }
}

impl Workspace {
    pub(super) fn detail_order(&self) -> Vec<&'static str> {
        let mut order = Vec::new();
        for key in self.preference("details.order", "").split(',') {
            if let Some(&(id, _)) = BLOCKS.iter().find(|&&(id, _)| id == key)
                && !order.contains(&id)
            {
                order.push(id);
            }
        }
        let mut next = 0;
        for &(id, _) in BLOCKS {
            if let Some(pos) = order.iter().position(|&k| k == id) {
                next = pos;
            } else {
                order.insert(next, id);
            }
            next += 1;
        }
        order
    }

    pub(super) fn move_detail(&mut self, from: &'static str, to: &'static str) {
        if from == to {
            return;
        }
        let mut order = self.detail_order();
        let Some(dest) = order.iter().position(|&k| k == to) else {
            return;
        };
        order.retain(|&k| k != from);
        order.insert(dest, from);
        let preferences = &mut self.state.options.preferences;
        if order.iter().copied().eq(BLOCKS.iter().map(|&(id, _)| id)) {
            preferences.remove("details.order");
        } else {
            preferences.insert("details.order".into(), order.join(","));
        }
        self.save_settings();
    }

    pub(super) fn ordered_details(
        &self,
        blocks: Vec<(&'static str, Div)>,
        focused: bool,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let mut blocks: HashMap<_, _> = blocks.into_iter().collect();
        let mut rows = Vec::new();
        let mut previous = None;
        let kb = &self.panel_state.details.keyboard;
        let order = self.detail_order();
        let dragged = match (kb.current(), kb.moving_to) {
            (Some(Stop::Grip(from)), Some(target)) => Some((from, target)),
            _ => None,
        };
        for &key in &order {
            let mut content = blocks.remove(key);
            // The Git actions and the change summary move together, including when one is hidden.
            if key == "git"
                && let Some(changes) = blocks.remove("changes")
            {
                content = Some(content.unwrap_or_else(col).child(changes));
            }
            let Some(content) = content else { continue };
            let group = section(key);
            if previous.is_some_and(|id| id != group) {
                rows.push(
                    div()
                        .flex_none()
                        .mx(px(-8.))
                        .mt(px(10.))
                        .mb(px(8.))
                        .h(px(1.))
                        .bg(self.edge())
                        .into_any_element(),
                );
            }
            previous = Some(group);
            let hover = self.over();
            let accent = self.scheme_color("accent", rgb(0x3265f5));
            let label = match key {
                "git" if !self.detail_enabled("gitActions") => "Changes",
                "relationships" if !self.detail_enabled("lineage") => "Side chats",
                "relationships" if !self.detail_enabled("sideChats") => "Lineage",
                _ => BLOCKS
                    .iter()
                    .find(|(k, _)| *k == key)
                    .map_or(key, |(_, label)| *label),
            };
            let drag_payload = Moving {
                key,
                label,
                bg: self.surface(),
                fg: self.fg(),
                edge: self.edge(),
            };
            let grip = row()
                .id(format!("move-{key}"))
                .absolute()
                .left_0()
                .top_0()
                .bottom_0()
                .w(px(12.))
                .justify_center()
                .cursor(CursorStyle::OpenHand)
                .aria_label(format!("Move {label}"))
                .text_color(self.dim().opacity(0.72))
                .opacity(0.)
                .group_hover("detail-block", |s| s.opacity(1.))
                .when(focused && kb.highlighted(Stop::Grip(key)), |s| {
                    s.opacity(1.)
                        .border_2()
                        .border_color(accent)
                        .rounded(px(4.))
                })
                .when(dragged.is_some_and(|(from, _)| from == key), |s| {
                    s.opacity(0.35)
                })
                .child(icon("grip-vertical").size(px(10.)))
                .on_drag(drag_payload, |drag, _, _, cx| cx.new(|_| *drag));
            let order_for_drag = order.clone();
            rows.push(
                col()
                    .mx(px(-8.))
                    .px(px(8.))
                    .child(
                        content.when(dragged.is_some_and(|(from, _)| from == key), |s| {
                            s.opacity(0.4)
                        }),
                    )
                    .id(format!("block-{key}"))
                    .relative()
                    .flex_none()
                    .group("detail-block")
                    .drag_over::<Moving>(move |s, drag, _, _| {
                        if drag.key != key {
                            let after = order_for_drag.iter().position(|v| *v == drag.key)
                                < order_for_drag.iter().position(|v| *v == key);
                            if after {
                                s.bg(hover).border_b_2().border_color(accent)
                            } else {
                                s.bg(hover).border_t_2().border_color(accent)
                            }
                        } else {
                            s
                        }
                    })
                    .on_drop(cx.listener(move |this, drag: &Moving, _, cx| {
                        this.move_detail(drag.key, key);
                        cx.notify();
                        cx.stop_propagation();
                    }))
                    .child(grip)
                    .when_some(
                        dragged.filter(|(_, target)| *target == key),
                        |s, (from, target)| {
                            let after = order.iter().position(|v| *v == from)
                                < order.iter().position(|v| *v == target);
                            let drag_label = match from {
                                "git" if !self.detail_enabled("gitActions") => "Changes",
                                "relationships" if !self.detail_enabled("lineage") => "Side chats",
                                "relationships" if !self.detail_enabled("sideChats") => "Lineage",
                                _ => BLOCKS
                                    .iter()
                                    .find(|(k, _)| *k == from)
                                    .map_or(from, |(_, title)| *title),
                            };
                            s.when(from != target, |s| {
                                s.child(
                                    div()
                                        .absolute()
                                        .left(px(8.))
                                        .right(px(8.))
                                        .h(px(2.))
                                        .bg(accent)
                                        .when(after, |s| s.bottom_0())
                                        .when(!after, |s| s.top_0()),
                                )
                            })
                            .child(
                                row()
                                    .absolute()
                                    .left(px(8.))
                                    .top_0()
                                    .px(px(10.))
                                    .gap(px(8.))
                                    .h(px(32.))
                                    .rounded(px(8.))
                                    .bg(self.surface())
                                    .border_1()
                                    .border_color(self.edge())
                                    .shadow_lg()
                                    .child(icon("grip-vertical").size(px(12.)))
                                    .child(drag_label),
                            )
                        },
                    )
                    .into_any_element(),
            );
        }
        rows
    }

    pub(super) fn detail_relationships(&self) -> (bool, Vec<(Id, bool)>) {
        let Some(thread) = self.current() else {
            return (false, Vec::new());
        };
        let mut subagents = false;
        let mut rows = Vec::new();
        for (side, key) in [(false, "lineage"), (true, "sideChats")] {
            if !self.detail_enabled(key) {
                continue;
            }
            let mut first = true;
            for item in self.state.threads.iter().filter(|t| {
                t.section != Section::Archived
                    && (Some(t.id) == thread.parent && !side
                        || t.parent == Some(thread.id)
                            && (t.side_chat && t.delegation.is_none()) == side)
            }) {
                if first && !side && self.has_subagents() {
                    subagents = true;
                }
                first = false;
                let parent = Some(item.id) == thread.parent;
                let agent = !parent && item.delegation.is_some();
                rows.push((item.id, side || agent));
            }
        }
        (subagents, rows)
    }

    pub(super) fn relationships_row(&self, cx: &Context<Self>) -> Option<Div> {
        let thread = self.current()?;
        let kb = &self.panel_state.details.keyboard;
        let mut body = col();
        let mut empty = true;
        for (side, key, title) in [
            (false, "lineage", "Lineage"),
            (true, "sideChats", "Side chats"),
        ] {
            if !self.detail_enabled(key) {
                continue;
            }
            let mut first = true;
            for item in self.state.threads.iter().filter(|t| {
                t.section != Section::Archived
                    && (Some(t.id) == thread.parent && !side
                        || t.parent == Some(thread.id)
                            && (t.side_chat && t.delegation.is_none()) == side)
            }) {
                if first {
                    body = body.child(
                        row()
                            .h(px(32.))
                            .px(px(10.))
                            .text_size(px(11.))
                            .text_color(self.dim())
                            .child(title)
                            .when(!side && self.has_subagents(), |s| {
                                s.child(spacer()).child(
                                    row()
                                        .id("detail-subagents")
                                        .relative()
                                        .tab_index(0)
                                        .aria_label("Open subagents in panel")
                                        .cursor_pointer()
                                        .size(px(24.))
                                        .justify_center()
                                        .rounded(px(6.))
                                        .hover(|s| s.bg(self.over()).text_color(self.fg()))
                                        .focus_visible(|s| s.shadow(self.inset_focus_ring(1.)))
                                        .when(kb.highlighted(Stop::Subagents), |s| {
                                            s.child(self.detail_ring(0., false))
                                        })
                                        .child(icon("panel-right").size(px(14.)))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.detail_action(
                                                Act::Panel(Panel::Agents),
                                                window,
                                                cx,
                                            );
                                        })),
                                )
                            }),
                    );
                    first = false;
                    empty = false;
                }
                let id = item.id;
                let parent = Some(id) == thread.parent;
                let agent = !parent && item.delegation.is_some();
                let glyph = if parent {
                    "arrow-up-left"
                } else if agent {
                    "bot"
                } else if side {
                    "messages-square"
                } else {
                    "git-fork"
                };
                let title = if item.side_chat && item.unsent {
                    self.draft_preview(item)
                        .unwrap_or_else(|| "Side chat".into())
                } else {
                    item.title.clone()
                };
                let over = self.over();
                body = body.child(
                    row()
                        .id(format!("relation-{id}"))
                        .relative()
                        .when(kb.highlighted(Stop::Relation(id)), |s| {
                            s.child(self.detail_ring(0., false))
                        })
                        .cursor_pointer()
                        .h(px(32.))
                        .px(px(10.))
                        .gap(px(9.))
                        .rounded(px(8.))
                        .hover(move |s| s.bg(over))
                        .child(icon(glyph).text_color(self.dim()))
                        .child(div().flex_1().truncate().child(title))
                        .when(parent, |s| {
                            s.child(small().text_color(self.dim()).child("Parent"))
                        })
                        .when(!parent, |s| {
                            let status = if agent {
                                self.subagent_state(item).0
                            } else if self.questions.contains_key(&id) {
                                "Input needed"
                            } else if item.running {
                                "Running"
                            } else if item.side_chat && !item.unsent {
                                "Done"
                            } else {
                                "Idle"
                            };
                            s.child(
                                small()
                                    .text_size(px(11.))
                                    .text_color(self.dim())
                                    .child(status),
                            )
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.detail_action(
                                if side || agent {
                                    Act::ShowSide(id)
                                } else {
                                    Act::Open(id)
                                },
                                window,
                                cx,
                            )
                        }))
                        .when(side || agent, |s| {
                            s.on_mouse_up(
                                MouseButton::Middle,
                                cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.panel_state.details = Default::default();
                                    this.open_alternate_side(id, window, cx);
                                }),
                            )
                        }),
                );
            }
        }
        (!empty).then_some(body)
    }

    // Only offer explicit loopback addresses printed by this thread's visible
    // terminal screens. No port probing, remote forwarding or automatic opens.
    pub(in crate::ui::panels) fn terminal_servers(&self) -> std::collections::BTreeSet<String> {
        static LOCAL: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
            regex::Regex::new(
                r"\b(https?)://(localhost|127\.0\.0\.1|\[::1\]|0\.0\.0\.0):([0-9]{1,5})\b",
            )
            .unwrap()
        });
        let mut urls = std::collections::BTreeSet::new();
        for term in self
            .consoles
            .iter()
            .filter(|c| Some(c.thread) == self.selected)
        {
            let screen = term.parser.screen();
            for m in LOCAL.captures_iter(&screen.contents()) {
                if let Ok(port) = m[3].parse::<u16>()
                    && port != 0
                {
                    let host = if &m[2] == "0.0.0.0" {
                        "localhost"
                    } else {
                        &m[2]
                    };
                    urls.insert(format!("{}://{host}:{port}", &m[1]));
                }
            }
        }
        urls
    }

    pub(super) fn server_rows(&self) -> Option<Div> {
        if !self.detail_enabled("servers") {
            return None;
        }
        let urls = self.terminal_servers();
        if urls.is_empty() {
            return None;
        }
        let mut body = col().child(
            row()
                .px(px(10.))
                .h(px(32.))
                .text_size(px(11.))
                .text_color(self.dim())
                .child("Servers"),
        );
        for (index, url) in urls.into_iter().take(4).enumerate() {
            let remote = self.client.remote;
            let hover = self.over();
            body = body.child(
                row()
                    .id(("server", index))
                    .relative()
                    .when(
                        self.panel_state
                            .details
                            .keyboard
                            .highlighted(Stop::Server(index)),
                        |s| s.child(self.detail_ring(0., false)),
                    )
                    .gap(px(9.))
                    .px(px(10.))
                    .h(px(32.))
                    .cursor_pointer()
                    .rounded(px(8.))
                    .hover(move |s| s.bg(hover))
                    .child(icon("globe").text_color(self.dim()))
                    .child(div().truncate().flex_1().child(url.clone()))
                    .child(
                        icon(if remote { "copy" } else { "external-link" })
                            .size(px(14.))
                            .text_color(self.dim()),
                    )
                    .tooltip(|w, cx| {
                        Tooltip::new("Address from terminal output. The server may have stopped.")
                            .build(w, cx)
                    })
                    .on_click(move |_, _, cx| {
                        if remote {
                            cx.write_to_clipboard(ClipboardItem::new_string(url.clone()))
                        } else {
                            cx.open_url(&url)
                        }
                    }),
            );
        }
        Some(body)
    }
}
