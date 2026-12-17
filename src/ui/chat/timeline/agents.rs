//! A delegate owns a real thread. Its card stays attached to the prompt
//! which launched it, even after a later turn has begun in either thread.
use super::*;

#[derive(Clone, Copy)]
pub(super) struct Agent<'a> {
    child: &'a api::Thread,
    task: &'a api::Delegation,
}

impl<'a> Agent<'a> {
    fn new(child: &'a api::Thread) -> Option<Self> {
        Some(Self {
            child,
            task: child.delegation.as_ref()?,
        })
    }

    fn elapsed(self) -> String {
        elapsed(self.task.completed_at.unwrap_or_else(api::now) - self.task.started_at)
    }

    fn active(self) -> bool {
        self.child.running && self.task.status == DelegationStatus::Running
    }

    fn title(self) -> String {
        let title = self.child.title.trim();
        let title = match title.split_once(':') {
            Some((prefix, title)) if prefix.eq_ignore_ascii_case("Subagent") => title.trim(),
            _ => title,
        };
        if title.is_empty() {
            return "Subagent".into();
        }
        if title.starts_with("/root/")
            && let Some(name) = title.trim_end_matches('/').rsplit('/').next()
        {
            return name
                .split(|c: char| c == '_' || c.is_whitespace())
                .filter_map(|word| {
                    let mut letters = word.chars();
                    Some(format!(
                        "{}{}",
                        letters.next()?.to_uppercase(),
                        letters.as_str()
                    ))
                })
                .collect::<Vec<_>>()
                .join(" ");
        }
        title.replace(['\n', '\r'], " ")
    }
}

#[derive(Default)]
pub(super) struct Agents<'a> {
    pub(super) launches: HashMap<Id, Vec<Agent<'a>>>,
    pub(super) notifications: HashMap<Id, Agent<'a>>,
}

fn counts(statuses: impl Iterator<Item = DelegationStatus>) -> String {
    let mut totals = [0; 4];
    for status in statuses {
        totals[match status {
            DelegationStatus::Running => 0,
            DelegationStatus::Completed => 1,
            DelegationStatus::Failed => 2,
            DelegationStatus::Cancelled => 3,
        }] += 1;
    }
    totals
        .into_iter()
        .zip(["working", "done", "failed", "stopped"])
        .filter(|(n, _)| *n != 0)
        .map(|(n, label)| format!("{n} {label}"))
        .collect::<Vec<_>>()
        .join(" · ")
}

#[derive(Clone, Copy)]
enum Place {
    Timeline,
    Notification(i64),
    Panel,
}

impl Workspace {
    pub(in crate::ui) fn linked_task_notice(
        &self,
        thread: &api::Thread,
        remote: &api::RemoteTask,
        cx: &Context<Self>,
    ) -> Div {
        let host = &remote.name;
        let text = if remote.question.is_some() {
            format!("Open this thread on {host} to respond.")
        } else {
            format!("Open this thread on {host} for the full conversation.")
        };
        row()
            .w_full()
            .p(px(12.))
            .gap(px(8.))
            .text_size(px(12.))
            .text_color(self.dim())
            .child(div().min_w_0().flex_1().child(text))
            .when(thread.running, |r| {
                r.child(
                    self.border_button(
                        "stop-remote",
                        Act::Request(Request::Interrupt(thread.id)),
                        cx,
                    )
                    .child("Stop"),
                )
            })
    }

    fn delegates(&self, parent: Id) -> impl Iterator<Item = Agent<'_>> {
        self.state
            .threads
            .iter()
            .filter(move |t| t.parent == Some(parent) && t.side_chat)
            .filter_map(Agent::new)
    }

    pub(in crate::ui) fn has_subagents(&self) -> bool {
        self.selected
            .is_some_and(|id| self.delegates(id).next().is_some())
    }

    pub(super) fn turn_agents(&self, parent: Id) -> Agents<'_> {
        let mut by_turn = Agents::default();
        for agent in self.delegates(parent) {
            by_turn
                .launches
                .entry(agent.task.parent_turn)
                .or_default()
                .push(agent);
            if let Some(notification) = agent.task.notification {
                by_turn.notifications.insert(notification, agent);
            }
        }
        for group in by_turn.launches.values_mut() {
            group.sort_by_key(|agent| (agent.task.started_at, agent.task.turn));
        }
        by_turn
    }

    pub(in crate::ui) fn subagent_state(&self, t: &api::Thread) -> (&'static str, Rgba) {
        if let Some(q) = self
            .questions
            .get(&t.id)
            .or_else(|| t.delegation.as_ref()?.remote.as_ref()?.question.as_ref())
        {
            return if inline_approval(q) {
                (
                    "Needs approval",
                    rgb(if self.state.options.light {
                        0xbc6900
                    } else {
                        0xffb900
                    }),
                )
            } else {
                ("Needs input", self.scheme_color("accent", rgb(0x346bf1)))
            };
        }
        self.task_state(if t.running {
            DelegationStatus::Running
        } else {
            t.delegation
                .as_ref()
                .map_or(DelegationStatus::Cancelled, |d| d.status)
        })
    }

    fn task_state(&self, state: DelegationStatus) -> (&'static str, Rgba) {
        match state {
            DelegationStatus::Running => (
                "Running",
                rgb(if self.state.options.light {
                    0x155dfc
                } else {
                    0x51a2ff
                }),
            ),
            DelegationStatus::Failed => ("Failed", self.scheme_color("destructive", rgb(0xfb2c36))),
            DelegationStatus::Completed => (
                "Completed",
                rgb(if self.state.options.light {
                    0x008236
                } else {
                    0x05df72
                }),
            ),
            DelegationStatus::Cancelled => ("Stopped", self.dim().opacity(0.65)),
        }
    }

    pub(in crate::ui) fn subagent_avatar(&self, selection: &Selection, dot: Option<Rgba>) -> Div {
        let provider = &selection.provider;
        row()
            .relative()
            .size(px(24.))
            .rounded_full()
            .flex_none()
            .justify_center()
            .border_1()
            .border_color(self.edge().opacity(0.7))
            .bg(self.over())
            .child(self.provider_badge(
                provider,
                provider_icon(self.driver_for(provider)).size(px(14.)),
            ))
            .when_some(dot, |s, color| {
                s.child(
                    div()
                        .absolute()
                        .right(px(-3.))
                        .when(self.provider_color(provider).is_some(), |d| d.top(px(-3.)))
                        .when(self.provider_color(provider).is_none(), |d| {
                            d.bottom(px(-3.))
                        })
                        .size(px(12.))
                        .rounded_full()
                        .border_2()
                        .border_color(self.bg())
                        .bg(color),
                )
            })
    }

    fn subagent_card(&self, agent: Agent<'_>, place: Place, cx: &Context<Self>) -> Stateful<Div> {
        let child = agent.child;
        let id = child.id;
        let task = agent.task;
        let panel = matches!(place, Place::Panel);
        let scope = match place {
            Place::Panel => "panel",
            Place::Timeline => "timeline",
            Place::Notification(_) => "notice",
        };
        // A later user turn can be running in this conversation while the
        // notification in its parent still refers to the completed task.
        let live = panel || agent.active();
        let (mut label, color) = if live {
            self.subagent_state(child)
        } else {
            self.task_state(task.status)
        };
        if matches!(place, Place::Notification(_)) && label == "Completed" {
            label = "Finished";
        }
        let title = agent.title();
        let selection = if panel {
            &child.selection
        } else {
            &task.selection
        };
        let model = self.model_title(selection);
        let question = self
            .questions
            .get(&id)
            .or_else(|| task.remote.as_ref()?.question.as_ref())
            .filter(|_| live);
        let detail = if let Some(question) = question {
            question
                .prompt
                .split_whitespace()
                .take(38)
                .collect::<Vec<_>>()
                .join(" ")
        } else if live && child.running {
            String::new()
        } else {
            task.result
                .as_deref()
                .map(citation::reply_summary)
                .unwrap_or_default()
        };
        let mut location = Vec::new();
        if let Some(remote) = &task.remote {
            let name = if remote.name.is_empty() {
                remote.environment_id.to_string()
            } else {
                remote.name.clone()
            };
            location.push(if question.is_some() {
                format!("Respond on {name}")
            } else {
                format!("Remote · {name}")
            });
        }
        if let Some(branch) = &task.branch {
            location.push(format!("Worktree · {branch}"));
        }
        let location = location.join("  ·  ");
        let mut hint = format!("{title}\n{} · {model} · {label}", selection.provider);
        let mut aria = format!("Open {title} · {model} · {label}");
        if !location.is_empty() {
            hint.push_str(&format!("\n{location}"));
            aria.push_str(&format!(" · {location}"));
        }
        if let Some(path) = &task.worktree_path {
            hint.push_str(&format!("\n{}", path.display()));
        }
        let trailing = !panel && !detail.is_empty() && label != "Completed";
        let detail_color = if label == "Failed" { color } else { self.dim() };
        let mut heading = row().min_w_0().gap(px(6.)).child(
            div()
                .min_w_0()
                .truncate()
                .font_weight(weight())
                .when(panel, |s| s.text_size(px(14.)))
                .child(title),
        );
        let mut meta = row()
            .min_w_0()
            .gap(px(6.))
            .text_size(px(11.))
            .line_height(px(18.))
            .text_color(self.dim());
        if panel {
            if self.side_tab_open(id) {
                heading = heading.child(
                    div()
                        .size(px(6.))
                        .flex_none()
                        .rounded_full()
                        .bg(self.scheme_color("accent", rgb(0x346bf1)).opacity(0.7)),
                );
            }
            let mut timing = row()
                .gap(px(4.))
                .text_size(px(11.))
                .text_color(self.dim())
                .flex_none();
            if child.running || label == "Failed" || question.is_some() {
                timing = timing.child(div().text_color(color).child(label));
            }
            if !child.running || agent.active() {
                timing = timing
                    .when(child.running || label == "Failed", |s| s.child("·"))
                    .child(agent.elapsed());
            }
            heading = heading.child(spacer()).child(timing);
            meta = meta.child(div().truncate().max_w(relative(0.65)).child(model));
            if !detail.is_empty() {
                meta = meta.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(detail_color)
                        .child(format!("· {detail}")),
                );
            }
            if !child.running {
                meta = meta
                    .child(spacer())
                    .child(div().flex_none().child(self.relative_time(child.updated)));
            }
        } else {
            meta = meta.child(div().min_w_0().truncate().text_color(detail_color).child(
                if detail.is_empty() {
                    label.to_owned()
                } else {
                    detail
                },
            ));
        }
        row()
            .id(format!("agent-{scope}-{id}"))
            .group("subagent")
            .aria_label(aria)
            .min_w_0()
            .when(panel, |s| s.flex_1())
            .when(!panel, |s| s.w_full().flex_none())
            .px(px(8.))
            .py(px(6.))
            .gap(px(10.))
            .text_size(px(12.))
            .line_height(px(16.))
            .rounded(px(6.))
            .cursor_pointer()
            .tab_index(0)
            .focus_visible(|s| s.shadow(self.inset_focus_ring(1.)))
            .hover(|s| s.bg(self.over().opacity(0.6)))
            .tooltip(move |w, cx| Tooltip::new(hint.clone()).build(w, cx))
            .child(self.subagent_avatar(selection, Some(color)))
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .child(heading)
                    .when(!location.is_empty(), |s| {
                        s.child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(px(11.))
                                .text_color(self.dim())
                                .child(location),
                        )
                    })
                    .child(meta),
            )
            .when(trailing, |s| {
                s.child(
                    div()
                        .flex_none()
                        .text_color(if question.is_some() {
                            color
                        } else {
                            detail_color
                        })
                        .child(label),
                )
            })
            .map(|s| match place {
                Place::Notification(at) => s.child(self.timestamp_label("subagent", id, at)),
                Place::Panel => s,
                Place::Timeline => s.child(
                    div()
                        .flex_none()
                        .text_color(self.dim())
                        .child(agent.elapsed()),
                ),
            })
            .when(!panel, |s| {
                s.child(
                    icon("chevron-right")
                        .size(px(14.))
                        .text_color(self.dim().opacity(0.6))
                        .group_hover("subagent", |s| s.text_color(self.fg())),
                )
            })
            .on_click(cx.listener(move |this, _, w, cx| {
                cx.stop_propagation();
                this.activate(Act::ShowSide(id), w, cx);
            }))
            .on_mouse_up(
                MouseButton::Middle,
                cx.listener(move |this, _, w, cx| {
                    cx.stop_propagation();
                    this.open_alternate_side(id, w, cx);
                }),
            )
    }

    pub(super) fn subagent_notification(
        &self,
        agent: Agent<'_>,
        at: i64,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        self.subagent_card(agent, Place::Notification(at), cx)
    }

    pub(super) fn subagent_group(&self, agents: &[Agent<'_>], cx: &Context<Self>) -> Div {
        let mut group = col().flex_none().w_full().min_w_0().mt(px(8.));
        if let [agent] = agents {
            return group.child(self.subagent_card(*agent, Place::Timeline, cx));
        }
        let Some(first) = agents.first() else {
            return group;
        };
        let key = format!("agents-{}", first.task.parent_turn);
        let expanded = self.folded.contains(&key);
        let active = agents.iter().any(|a| a.active());
        let end = agents
            .iter()
            .map(|a| a.task.completed_at.unwrap_or_else(api::now))
            .max()
            .unwrap_or_default();
        let avatars = row()
            .flex_none()
            .children(agents.iter().take(3).enumerate().map(|(i, a)| {
                self.subagent_avatar(&a.task.selection, None)
                    .when(i > 0, |s| s.ml(px(-6.)))
            }))
            .when(agents.len() > 3, |r| {
                r.child(
                    row()
                        .ml(px(-6.))
                        .justify_center()
                        .size(px(24.))
                        .rounded_full()
                        .bg(self.over())
                        .text_size(px(10.))
                        .child(format!("+{}", agents.len() - 3)),
                )
            });
        let label = format!("{} subagents", agents.len());
        let status = if agents.iter().any(|a| {
            a.active()
                && (self.questions.contains_key(&a.child.id)
                    || a.task.remote.as_ref().is_some_and(|r| r.question.is_some()))
        }) {
            "Input needed".to_owned()
        } else {
            counts(agents.iter().map(|a| a.task.status))
        };
        group = group.child(
            self.work_toggle(key.clone(), Act::Fold(key), expanded, cx)
                .aria_label(label.clone())
                .w_full()
                .py(px(8.))
                .pl(px(8.))
                .pr(px(13.))
                .gap(px(10.))
                .when(!active && !expanded, |s| {
                    s.opacity(0.55).hover(|s| s.opacity(1.))
                })
                .text_size(px(12.))
                .line_height(px(16.))
                .child(avatars)
                .child(
                    col()
                        .min_w_0()
                        .flex_1()
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(self.fg())
                                .child(label),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_size(px(10.))
                                .when(active, |s| {
                                    s.text_color(self.scheme_color("accent", rgb(0x346bf1)))
                                })
                                .child(status),
                        ),
                )
                .child(elapsed(end - first.task.started_at))
                .child(
                    icon(if expanded {
                        "chevron-up"
                    } else {
                        "chevron-down"
                    })
                    .size(px(14.)),
                ),
        );
        if expanded {
            group = group.child(
                col()
                    .my(px(4.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(self.edge().opacity(0.6))
                    .bg(self.surface().opacity(0.3))
                    .p(px(4.))
                    .children(
                        agents
                            .iter()
                            .map(|a| self.subagent_card(*a, Place::Timeline, cx)),
                    ),
            );
        }
        group
    }

    pub(in crate::ui) fn subagent_panel(&self, focus: &FocusHandle, cx: &Context<Self>) -> Div {
        let Some(id) = self.selected else {
            return div();
        };
        let mut agents: Vec<_> = self.delegates(id).collect();
        if agents.is_empty() {
            return col()
                .flex_1()
                .items_center()
                .justify_center()
                .text_color(self.dim())
                .child("No subagents yet");
        }
        agents.sort_by_key(|a| {
            (
                !a.child.running,
                std::cmp::Reverse(a.task.started_at),
                a.task.turn,
            )
        });
        let noun = if agents.len() == 1 {
            "subagent"
        } else {
            "subagents"
        };
        let summary = counts(agents.iter().map(|a| {
            if a.child.running {
                DelegationStatus::Running
            } else {
                a.task.status
            }
        }));
        let footer = format!("{summary} · {} {noun}", agents.len());
        let mut body = col()
            .id(format!("agent-list-{id}"))
            .track_focus(focus)
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p(px(6.));
        for agent in agents {
            let child = agent.child.id;
            body = body.child(
                row()
                    .w_full()
                    .min_w_0()
                    .flex_none()
                    .child(self.subagent_card(agent, Place::Panel, cx))
                    .when(agent.child.running, |r| {
                        r.child(
                            self.button(
                                format!("agent-stop-{child}"),
                                Act::Request(Request::Interrupt(child)),
                                cx,
                            )
                            .size(px(24.))
                            .p_0()
                            .tab_index(0)
                            .focus_visible(|s| s.shadow(self.inset_focus_ring(1.)))
                            .aria_label(format!("Stop subagent {}", agent.title()))
                            .tooltip(|w, cx| Tooltip::new("Stop subagent").build(w, cx))
                            .child(
                                div()
                                    .size(px(12.))
                                    .rounded(px(2.))
                                    .bg(self.scheme_color("destructive", rgb(0xfb2c36))),
                            ),
                        )
                    })
                    .child(
                        self.button(format!("agent-main-{child}"), Act::Open(child), cx)
                            .size(px(24.))
                            .p_0()
                            .tab_index(0)
                            .focus_visible(|s| s.shadow(self.inset_focus_ring(1.)))
                            .aria_label("Open in main view")
                            .tooltip(|w, cx| Tooltip::new("Open in main view").build(w, cx))
                            .child(icon("arrow-up-right").size(px(14.)).text_color(self.dim())),
                    ),
            );
        }
        col().min_h_0().flex_1().child(body).child(
            div()
                .border_t_1()
                .border_color(self.edge().opacity(0.6))
                .px(px(10.))
                .py(px(6.))
                .text_size(px(11.))
                .text_color(self.dim())
                .child(footer),
        )
    }
}
