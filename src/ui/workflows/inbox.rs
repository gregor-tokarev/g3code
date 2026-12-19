use super::*;
const GOLD: u32 = 0xffb700;
const GREEN: u32 = 0x00c894;
const WORKING: u32 = 0x339bff;
const FAILED: u32 = 0xff4655;

fn attempt_label(number: u64) -> String {
    let suffix = match number % 100 {
        11..=13 => "th",
        _ => match number % 10 {
            1 => "st",
            2 => "nd",
            3 => "rd",
            _ => "th",
        },
    };
    format!("{number}{suffix} try")
}

pub(super) fn list_width(width: f32) -> f32 {
    (width * 0.42).clamp(340., 620.)
}

fn working(run: &WorkflowRun) -> Option<&WorkflowStep> {
    run.steps.last().filter(|s| {
        s.kind == "agent" && !s.done && matches!(run.status.as_str(), "waiting" | "running")
    })
}

fn result(step: &WorkflowStep) -> String {
    if step.kind == "agent" {
        display(&step.value["value"])
    } else {
        display(&step.value)
    }
}

fn agent_clock(step: &WorkflowStep, column: bool) -> String {
    if let (Some(start), Some(end)) = (
        step.info["startedMs"].as_i64(),
        step.info["endedMs"].as_i64(),
    ) {
        let ms = end.saturating_sub(start).max(0);
        if column && ms < 9_950 && ms % 1000 != 0 {
            return format!("{:.1}s", ms.max(100) as f64 / 1000.);
        }
        if !column && ms < 1_000 {
            return format!("{}ms", ms.max(1));
        }
        if !column && ms < 10_000 {
            return format!("{}s", ((ms + 50) / 100) as f64 / 10.);
        }
        return chat::elapsed(ms.saturating_add(500) / 1000);
    }
    let end = if step.ended > 0 { step.ended } else { now() };
    let seconds = (end - step.started).max(0);
    chat::elapsed(seconds)
}

fn agent_model(step: &WorkflowStep, thread: Option<&Thread>) -> (String, String) {
    let model = &step.info["model"];
    let provider = model["instanceId"]
        .as_str()
        .or_else(|| thread.map(|t| t.selection.provider.as_str()))
        .unwrap_or("");
    let raw = model["model"]
        .as_str()
        .or_else(|| thread.map(|t| t.selection.model.as_str()))
        .unwrap_or("");
    let name = if raw.starts_with("gpt-") {
        format!("GPT-{}", model_name(raw).replace(' ', "-"))
    } else {
        model_name(raw)
    };
    (provider.to_owned(), name)
}

fn display(value: &Value) -> String {
    if let Some(text) = value.as_str() {
        return text.to_owned();
    }
    if value.is_null() {
        return String::new();
    }
    if let Some(m) = value.as_object() {
        return m
            .iter()
            .map(|(k, v)| format!("{k}    {}", display(v)))
            .collect::<Vec<_>>()
            .join("\n");
    }
    value.to_string()
}

fn status(run: &WorkflowRun) -> &str {
    if working(run).is_some() {
        return "Working";
    }
    if run.asks().is_some() {
        return "Needs you";
    }
    match run.status.as_str() {
        "paused" => "Paused",
        "completed" => "Done",
        "cancelled" => "Cancelled",
        "waiting" => "Waiting",
        "running" => "Running",
        "queued" => "Queued",
        "stopped" => "Stopped",
        "skipped" => "Skipped",
        _ => "Unknown",
    }
}
fn question(page: &Page, run: &WorkflowRun) -> Option<WorkflowStep> {
    if let Some(q) = run.asks() {
        return Some(q.clone());
    }
    if !page.all {
        if let Some((id, q)) = &page.closed_elsewhere
            && *id == run.id
        {
            let mut q = q.clone();
            q.done = true;
            return Some(q);
        }
        return run
            .steps
            .iter()
            .rev()
            .find(|s| {
                s.kind == "ask" && s.done && page.answered.contains(&(run.id, s.name.clone()))
            })
            .cloned();
    }
    None
}
fn links(q: &WorkflowStep) -> impl Iterator<Item = (&str, &str)> {
    q.info["links"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|link| {
            let url = link["url"].as_str()?;
            url.starts_with("https://")
                .then_some((link["label"].as_str()?, url))
        })
}

impl Page {
    pub(super) fn visible(&self, cx: &App) -> Vec<&WorkflowRun> {
        let query = self.filter.read(cx).value().trim().to_lowercase();
        let mut runs = self
            .data
            .runs
            .iter()
            .filter(|r| {
                if r.status == "skipped" {
                    return false;
                }
                let q = question(self, r);
                if !self.all && q.is_none() {
                    return false;
                }
                if let Some(kind) = &self.kind
                    && !self.all
                    && q.as_ref().is_none_or(|q| q.info["label"] != *kind)
                {
                    return false;
                }
                if self.all
                    && self
                        .workflow
                        .as_ref()
                        .is_some_and(|name| r.workflow != *name)
                {
                    return false;
                }
                query.is_empty()
                    || format!(
                        "{} {} {} {} {} {} {}",
                        r.title,
                        r.workflow,
                        r.reason,
                        r.tags.join(" "),
                        r.subject,
                        r.key,
                        q.as_ref().map(|q| q.info.to_string()).unwrap_or_default()
                    )
                    .to_lowercase()
                    .contains(&query)
            })
            .collect::<Vec<_>>();
        if !self.all && !self.newest {
            runs.reverse();
        }
        runs
    }
    fn current<'a>(&self, runs: &[&'a WorkflowRun]) -> Option<&'a WorkflowRun> {
        runs.iter()
            .copied()
            .find(|r| Some(r.id) == self.selected)
            .or_else(|| {
                runs.iter()
                    .copied()
                    .find(|r| self.all || r.asks().is_some())
            })
    }

    // An agent can ask more than one question in the same run. A choice and
    // its reason belong only to the question that was on screen at the time.
    pub(super) fn sync_question(&mut self, w: &mut Window, cx: &mut Context<Workspace>) {
        if self.all
            || self
                .closed_elsewhere
                .as_ref()
                .is_some_and(|(id, _)| Some(*id) != self.selected)
        {
            self.closed_elsewhere = None;
        }
        let visible = self.visible(cx);
        let current = self.current(&visible);
        let key = current.and_then(|run| run.asks().map(|q| (run.id, q.name.clone())));
        if self.selected.is_none() {
            self.selected = current.map(|r| r.id);
        }
        if self.active_question == key {
            return;
        }
        self.picked = None;
        let previous = self.reason.read(cx).value().to_string();
        if let Some(old) = self.active_question.take()
            && !previous.is_empty()
            && self
                .data
                .runs
                .iter()
                .any(|r| r.id == old.0 && r.asks().is_some_and(|q| q.name == old.1))
        {
            self.reasons.insert(old, previous);
        }
        let next = key
            .as_ref()
            .and_then(|k| self.reasons.remove(k))
            .unwrap_or_default();
        self.reason
            .update(cx, |field, cx| field.set_value(next, w, cx));
        self.active_question = key;
    }
}

impl Workspace {
    fn workflow_select(&mut self, id: Id, w: &mut Window, cx: &mut Context<Self>) {
        self.close_workflow_transcript(w, cx);
        let Some(page) = &mut self.workflows else {
            return;
        };
        page.menu = None;
        page.step = None;
        page.picked = None;
        page.focus_row = true;
        page.expanded = false;
        page.mobile_open = true;
        page.selected = Some(id);
        page.sync_question(w, cx);
        self.focus.focus(w, cx);
    }

    fn workflow_answer(
        &mut self,
        id: Id,
        step: &str,
        index: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(page) = &mut self.workflows else {
            return;
        };
        if !page.can_answer
            || page
                .active_question
                .as_ref()
                .is_none_or(|(run, name)| *run != id || name != step)
            || page
                .pending
                .values()
                .any(|c| matches!(c, Command::Signal { .. }))
        {
            return;
        }
        let Some(q) = page
            .data
            .runs
            .iter()
            .find(|r| r.id == id)
            .and_then(WorkflowRun::asks)
            .filter(|q| q.name == step)
        else {
            return;
        };
        let choice = &q.info["choices"][index];
        let Some(value) = choice["value"].as_str() else {
            return;
        };
        let reason = page.reason.read(cx).value().trim().to_owned();
        if choice["requireReason"] == true && reason.is_empty() {
            page.picked = Some(index);
            page.reason.update(cx, |input, cx| input.focus(w, cx));
            return;
        }
        let mut answer = json!({"choice":value});
        if !reason.is_empty() {
            answer["reason"] = json!(reason);
        }
        self.workflow_send(Command::Signal {
            run: id,
            wait: step.into(),
            value: Some(answer),
        });
    }

    pub(super) fn workflow_inbox_key(
        &mut self,
        key: &str,
        primary: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(p) = &mut self.workflows else {
            return false;
        };
        let typing = p.filter.read(cx).focus_handle(cx).is_focused(w);
        if typing || p.reason.read(cx).focus_handle(cx).is_focused(w) {
            if !typing
                && primary
                && key == "enter"
                && let (Some((id, step)), Some(index)) = (p.active_question.clone(), p.picked)
            {
                self.workflow_answer(id, &step, index, w, cx);
                return true;
            }
            if key == "escape" || (typing && matches!(key, "down" | "enter")) {
                self.focus.focus(w, cx);
                p.focus_row = true;
                return true;
            }
            return false;
        }
        let runs = p.visible(cx);
        let current = p.current(&runs);
        let selected = current.map(|r| r.id);
        let q = current.and_then(WorkflowRun::asks).cloned();
        let mut next = None;
        if matches!(key, "j" | "down" | "k" | "up") && !primary {
            let forwards = matches!(key, "j" | "down");
            let start = runs
                .iter()
                .position(|r| Some(r.id) == selected)
                .unwrap_or_default();
            let idx = (0..runs.len()).filter(|&i| p.all || runs[i].asks().is_some());
            next = if forwards {
                idx.filter(|&i| i > start).map(|i| runs[i].id).next()
            } else {
                idx.filter(|&i| i < start).map(|i| runs[i].id).next_back()
            };
        }
        let link = current
            .and_then(|r| r.subject.as_str().or(r.subject["url"].as_str()))
            .filter(|s| s.starts_with("https://"))
            .map(ToOwned::to_owned);
        if let Some(id) = next {
            self.workflow_select(id, w, cx);
            return true;
        }
        match key {
            "escape" if p.menu.take().is_some() || p.picked.take().is_some() => {}
            "escape" if p.step.is_some() && !p.focus_row => {
                p.focus_row = true;
                self.focus.focus(w, cx);
            }
            "escape" if p.expanded => p.expanded = false,
            "escape" if p.mobile_open => p.mobile_open = false,
            "escape" => self.act(Act::InboxBack, w, cx),
            "/" | "f" if key == "/" || primary => {
                p.filter.update(cx, |field, cx| field.focus(w, cx))
            }
            "r" if q.is_some() => p.reason.update(cx, |field, cx| field.focus(w, cx)),
            "o" if selected.is_some() => {
                p.expanded = true;
                p.mobile_open = true;
            }
            "l" if let Some(url) = link => cx.open_url(&url),
            "enter" => {
                if let (Some(id), Some(q), Some(index)) = (selected, q, p.picked) {
                    self.workflow_answer(id, &q.name, index, w, cx);
                }
            }
            _ if !primary
                && p.can_answer
                && let Ok(n) = key.parse::<usize>()
                && n > 0
                && q.as_ref()
                    .is_some_and(|q| q.info["choices"][n - 1].is_object()) =>
            {
                p.picked = Some(n - 1);
                p.focus_row = true;
            }
            _ => return false,
        }
        true
    }

    pub(super) fn workflow_kbd(&self, key: &str) -> Div {
        small()
            .text_color(self.dim())
            .bg(self.over())
            .rounded(px(4.))
            .min_w(px(20.))
            .h(px(20.))
            .line_height(px(20.))
            .px(px(5.))
            .text_center()
            .child(key.to_owned())
    }
    fn workflow_footer(&self, page: &Page, current: Option<&WorkflowRun>, editing: bool) -> Div {
        let mut bar = row()
            .border_t_1()
            .border_color(self.edge())
            .h(px(32.))
            .flex_none()
            .px(px(12.))
            .gap(px(16.));
        let controls =
            if page.step.is_some() && !page.focus_row && page.transcript.is_none() && !editing {
                vec![
                    ("J K", "move"),
                    ("Tab ⇧Tab", "move between controls"),
                    ("Esc", "back to the list"),
                ]
            } else if editing {
                vec![("Esc", "back to the list")]
            } else {
                let mut controls = vec![("J K", "move")];
                if page.transcript.is_some() {
                    controls.push(("O", "read the run"));
                    controls.push(("/", "filter"));
                } else if page.expanded {
                    controls = vec![
                        ("↑ ↓", "scroll"),
                        ("Tab", "its controls"),
                        ("J K", "move"),
                        ("Esc", "back to the decision"),
                    ];
                } else if page.focus_row || (page.all && current.is_some()) {
                    if current.is_some_and(|r| r.asks().is_some()) {
                        controls.extend([
                            ("1–9", "pick a choice"),
                            ("Enter", "confirm"),
                            ("Esc", "cancel"),
                            ("R", "reason"),
                            ("O", "open run"),
                        ]);
                    } else if current.is_some() {
                        controls.push(("O", "read the run"));
                    }
                    controls.push(("/", "filter"));
                }
                controls
            };
        for (keys, text) in controls {
            bar = bar.child(
                row()
                    .gap(px(4.))
                    .children(keys.split(' ').map(|k| self.workflow_kbd(k)))
                    .child(small().text_color(self.dim()).child(text)),
            );
        }
        bar
    }
    fn workflow_filters(&self, page: &Page, w: &Window, cx: &Context<Self>) -> Div {
        let focus = page.filter.read(cx).focus_handle(cx).is_focused(w);
        let mut top = row()
            .flex_none()
            .px(px(8.))
            .py(px(6.))
            .gap(px(6.))
            .border_b_1()
            .border_color(self.edge())
            .child(
                row()
                    .flex_1()
                    .min_w_0()
                    .rounded(px(8.))
                    .bg(self.surface())
                    .border_1()
                    .h(px(28.))
                    .pr(px(5.))
                    .border_color(if focus {
                        rgb(0x3265f5)
                    } else {
                        self.workflow_border()
                    })
                    .child(
                        Input::new(&page.filter)
                            .appearance(false)
                            .bordered(false)
                            .aria_label("Filter runs")
                            .h(px(26.))
                            .min_w_0()
                            .flex_1(),
                    )
                    .when(page.filter.read(cx).value().is_empty(), |d| {
                        d.child(self.workflow_kbd("/"))
                    }),
            );
        let workflows = page
            .data
            .runs
            .iter()
            .map(|r| r.workflow.as_str())
            .collect::<std::collections::BTreeSet<_>>();
        for sort in [false, true] {
            if page.all && (sort || workflows.len() <= 1) {
                continue;
            }
            let name = if sort {
                if page.newest {
                    "Newest first"
                } else {
                    "Oldest first"
                }
            } else if page.all {
                page.workflow.as_deref().unwrap_or("All workflows")
            } else {
                page.kind.as_deref().unwrap_or("All kinds")
            };
            top = top.child(
                self.workflow_button(format!("wf-filter-{sort}"), cx, move |this, _, _| {
                    if let Some(p) = &mut this.workflows {
                        p.menu = if p.menu == Some(sort) {
                            None
                        } else {
                            Some(sort)
                        };
                    }
                })
                .bg(self.surface())
                .border_1()
                .border_color(self.workflow_border())
                .w(px(144.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .child(name.to_owned()),
                )
                .child(icon("chevron-down").size(px(12.))),
            );
        }
        top
    }
    fn workflow_popup(&self, page: &Page, sort: bool, cx: &Context<Self>) -> Div {
        let options = if sort {
            vec!["Oldest first".to_owned(), "Newest first".to_owned()]
        } else {
            let mut options = vec![
                if page.all {
                    "All workflows"
                } else {
                    "All kinds"
                }
                .to_owned(),
            ];
            options.extend(
                page.data
                    .runs
                    .iter()
                    .filter_map(|r| {
                        if page.all {
                            Some(r.workflow.clone())
                        } else {
                            r.asks()
                                .and_then(|q| q.info["label"].as_str().map(ToOwned::to_owned))
                        }
                    })
                    .collect::<std::collections::BTreeSet<_>>(),
            );
            options
        };
        let mut menu = col()
            .id("wf-filter-menu")
            .occlude()
            .absolute()
            .top(px(4.))
            .right(px(if sort || page.all { 4. } else { 154. }))
            .w(px(172.))
            .rounded(px(8.))
            .p(px(4.))
            .border_1()
            .border_color(self.workflow_border())
            .bg(self.surface());
        for (i, option) in options.into_iter().enumerate() {
            let selected = if sort {
                (i == 1) == page.newest
            } else if page.all {
                page.workflow.as_deref() == (i > 0).then_some(option.as_str())
            } else {
                page.kind.as_deref() == (i > 0).then_some(option.as_str())
            };
            let label = option.clone();
            menu = menu.child(
                self.workflow_button(format!("wf-opt-{i}"), cx, move |this, w, cx| {
                    this.close_workflow_transcript(w, cx);
                    if let Some(p) = &mut this.workflows {
                        p.menu = None;
                        if sort {
                            p.newest = i == 1;
                        } else if p.all {
                            p.workflow = (i > 0).then(|| option.clone());
                        } else {
                            p.kind = (i > 0).then(|| option.clone());
                        }
                        p.focus_row = true;
                        p.picked = None;
                        p.sync_question(w, cx);
                        this.focus.focus(w, cx);
                    }
                })
                .justify_start()
                .when(selected, |b| b.bg(self.over()))
                .child(label),
            );
        }
        col()
            .absolute()
            .inset_0()
            .child(
                div()
                    .id("wf-popup-close")
                    .occlude()
                    .size_full()
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(p) = &mut this.workflows {
                            p.menu = None;
                        }
                        cx.notify();
                    })),
            )
            .child(menu)
    }

    fn workflow_run_list(
        &self,
        page: &Page,
        runs: &[&WorkflowRun],
        selected: Option<Id>,
        w: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let mut list = col()
            .id("wf-run-list")
            .overflow_y_scroll()
            .flex_1()
            .min_h_0()
            .py(px(4.));
        if runs.is_empty() {
            list = list.child(
                small()
                    .text_center()
                    .text_color(self.dim())
                    .py(px(28.))
                    .child(if page.all {
                        "No run matches the filter."
                    } else {
                        "Nothing waits on you."
                    }),
            );
        }
        let waiting = runs.iter().filter(|r| r.asks().is_some()).count();
        let answered = page.answered.len();
        for run in runs {
            let q = question(page, run);
            let active = Some(run.id) == selected;
            let answered = q.as_ref().is_some_and(|q| q.done);
            let label = if let Some(q) = &q {
                if page
                    .closed_elsewhere
                    .as_ref()
                    .is_some_and(|(id, _)| *id == run.id)
                {
                    "Closed elsewhere"
                } else if q.done {
                    q.value["choice"].as_str().unwrap_or("Withdrawn")
                } else {
                    q.info["label"].as_str().unwrap_or("Other")
                }
            } else if let Some(agent) = working(run) {
                &agent.name
            } else {
                status(run)
            };
            let id = run.id;
            let mut dots = row().w(px(56.)).gap(px(2.));
            for i in 0..8 {
                let color = if let Some(step) = run.steps.get(i) {
                    if step.done {
                        if run.status == "completed" {
                            rgb(GREEN)
                        } else {
                            self.fg()
                        }
                    } else if run.status == "paused" {
                        rgb(FAILED)
                    } else if working(run).is_some() {
                        rgb(WORKING)
                    } else {
                        rgb(GOLD)
                    }
                } else {
                    self.edge()
                };
                dots = dots.child(
                    div()
                        .size(px(5.))
                        .rounded_full()
                        .bg(color)
                        .when(run.steps.get(i).is_some_and(|s| !s.done), |d| {
                            d.size(px(10.)).border_2().border_color(self.fg())
                        }),
                );
            }
            list = list.child(
                self.workflow_button(format!("wf-row-{id}"), cx, move |this, w, cx| {
                    this.workflow_select(id, w, cx)
                })
                .h(px(32.))
                .rounded_none()
                .gap(px(8.))
                .px(px(10.))
                .font_weight(FontWeight::NORMAL)
                .border_l_2()
                .border_color(if active {
                    rgb(0x3265f5)
                } else {
                    rgb(0x000000).opacity(0.)
                })
                .when(active, |d| d.bg(self.surface()))
                .when(
                    active
                        && page.focus_row
                        && !page.expanded
                        && !page.reason.read(cx).focus_handle(cx).is_focused(w)
                        && !page.filter.read(cx).focus_handle(cx).is_focused(w),
                    |d| d.border_1(),
                )
                .child(
                    icon(if answered { "check" } else { "workflow" })
                        .size(px(14.))
                        .text_color(if answered { rgb(GREEN) } else { self.dim() }),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_ellipsis()
                        .overflow_hidden()
                        .when(answered, |d| d.line_through().text_color(self.dim()))
                        .child(run.title.clone()),
                )
                .child(dots)
                .child(
                    small()
                        .w(px(104.))
                        .text_ellipsis()
                        .overflow_hidden()
                        .text_color(if run.asks().is_some() {
                            rgb(GOLD)
                        } else if run.status == "paused" {
                            rgb(FAILED)
                        } else if working(run).is_some() {
                            self.fg()
                        } else {
                            self.dim()
                        })
                        .child(label.to_owned()),
                )
                .child(
                    small()
                        .w(px(70.))
                        .text_right()
                        .text_color(self.dim())
                        .child(self.relative_time(run.started)),
                ),
            );
        }
        let mut count = if page.all {
            format!(
                "{} run{} · {waiting} waiting on you",
                runs.len(),
                if runs.len() == 1 { "" } else { "s" }
            )
        } else {
            format!("{waiting} waiting")
        };
        if answered > 0 {
            count.push_str(&format!(" · {answered} answered"));
        }
        col()
            .relative()
            .flex_none()
            .h_full()
            .border_r_1()
            .border_color(self.edge())
            .child(self.workflow_filters(page, w, cx))
            .child(list)
            .child(
                small()
                    .flex_none()
                    .border_t_1()
                    .border_color(self.edge())
                    .px(px(12.))
                    .py(px(5.))
                    .text_color(self.dim())
                    .child(count),
            )
            .when_some(page.menu, |d, sort| {
                d.child(self.workflow_popup(page, sort, cx))
            })
    }

    pub(super) fn workflow_inbox(
        &self,
        page: &Page,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let width = unscale_px(w.viewport_size().width) - self.sidebar_space(w);
        let narrow = width < 768.;
        let runs = page.visible(cx);
        let current = page.current(&runs);
        let mut content = row().flex_1().min_h_0().items_stretch();
        if !narrow || !page.mobile_open || current.is_none() {
            content = content.child(
                self.workflow_run_list(page, &runs, current.map(|r| r.id), w, cx)
                    .w(px(if narrow { width } else { list_width(width) })),
            );
        }
        if !narrow || (page.mobile_open && current.is_some()) {
            if page.transcript.is_some() {
                content = content.child(self.workflow_transcript(w, cx));
            } else if let Some(r) = current {
                content = content.child(self.workflow_detail(page, r, narrow, w, cx));
            } else if !page.all {
                let answered = page.answered.len();
                let hidden = page.data.runs.iter().filter(|r| r.asks().is_some()).count();
                let mut message = String::new();
                if answered > 0 {
                    message.push_str(&format!("{answered} answered in this session. "));
                }
                if hidden > 0 {
                    let verb = if hidden == 1 { "waits" } else { "wait" };
                    message.push_str(&format!("{hidden} more {verb} outside this filter."));
                }
                content = content.child(
                    col()
                        .flex_1()
                        .items_center()
                        .justify_center()
                        .p(px(24.))
                        .text_center()
                        .gap(px(8.))
                        .child(icon("check").size(px(24.)).text_color(rgb(GREEN)))
                        .child(div().font_weight(weight()).child(if answered == 0 {
                            "Nothing here waits on you."
                        } else {
                            "Queue clear."
                        }))
                        .child(small().text_color(self.dim()).child(message))
                        .when(hidden > 0, |d| {
                            d.child(
                                self.workflow_button("wf-show-all", cx, |this, w, cx| {
                                    if let Some(p) = &mut this.workflows {
                                        p.kind = None;
                                        p.filter.update(cx, |f, cx| f.set_value("", w, cx));
                                        p.sync_question(w, cx);
                                        this.focus.focus(w, cx);
                                    }
                                })
                                .border_1()
                                .border_color(self.workflow_border())
                                .child("Show all"),
                            )
                        }),
                );
            }
        }
        let typing = page.filter.read(cx).focus_handle(cx).is_focused(w)
            || page.reason.read(cx).focus_handle(cx).is_focused(w);
        col()
            .flex_1()
            .min_h_0()
            .child(content)
            .child(self.workflow_footer(page, current, typing))
    }
}
impl Workspace {
    fn workflow_detail(
        &self,
        page: &Page,
        run: &WorkflowRun,
        narrow: bool,
        w: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let q = question(page, run);
        let mut root = col().flex_1().min_w_0().min_h_0();
        if narrow {
            root = root.child(
                self.workflow_button("wf-list-back", cx, |this, _, _| {
                    if let Some(p) = &mut this.workflows {
                        p.mobile_open = false;
                    }
                })
                .justify_start()
                .child(icon("arrow-left"))
                .child("Back to list"),
            );
        }
        let mut body = col().id("wf-detail").flex_1().min_h_0().overflow_y_scroll();
        if let Some(q) = q.as_ref().filter(|_| !page.expanded) {
            body = body
                .child(
                    row()
                        .flex_none()
                        .items_start()
                        .border_b_1()
                        .border_color(self.edge())
                        .px(px(16.))
                        .py(px(10.))
                        .child(
                            col()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(run.title.clone()),
                                )
                                .child(
                                    row()
                                        .gap(px(8.))
                                        .text_size(px(12.))
                                        .line_height(px(18.))
                                        .child(
                                            q.info["label"].as_str().unwrap_or("Other").to_owned(),
                                        )
                                        .child(
                                            div()
                                                .text_color(self.dim())
                                                .child(run.workflow.clone()),
                                        )
                                        .child(div().text_color(self.dim()).child(format!(
                                            "asked {}",
                                            self.relative_time(q.started)
                                        ))),
                                ),
                        )
                        .child(
                            self.workflow_button("wf-run-open", cx, |this, _, _| {
                                if let Some(p) = &mut this.workflows {
                                    p.expanded = true;
                                }
                            })
                            .child(icon("panels-top-left"))
                            .child("Open run")
                            .child(self.workflow_kbd("O")),
                        ),
                )
                .child(
                    col()
                        .px(px(16.))
                        .py(px(12.))
                        .gap(px(8.))
                        .child(div().font_weight(weight()).child(display(&q.info["title"])))
                        .when(!q.info["data"].is_null(), |d| {
                            d.child(div().child(display(&q.info["data"])))
                        })
                        .children(links(q).enumerate().map(|(i, (label, url))| {
                            let url = url.to_owned();
                            self.workflow_button(format!("wf-link-{i}"), cx, move |_, _, cx| {
                                cx.open_url(&url)
                            })
                            .justify_start()
                            .underline()
                            .child(label.to_owned())
                        })),
                );
            let steps = run.steps.iter().filter(|s| {
                s.done && s.started <= q.started && s.name != q.name && !s.value.is_null()
            });
            if steps.clone().next().is_some() {
                body = body.child(
                    col()
                        .mx(px(16.))
                        .mt(px(4.))
                        .pt(px(12.))
                        .gap(px(6.))
                        .border_t_1()
                        .border_color(self.edge())
                        .child(small().text_color(self.dim()).child("What the run did"))
                        .children(steps.map(|step| {
                            row()
                                .items_start()
                                .gap(px(8.))
                                .child(
                                    small()
                                        .w(px(96.))
                                        .font_weight(weight())
                                        .child(step.name.clone()),
                                )
                                .child(
                                    small()
                                        .flex_1()
                                        .min_w_0()
                                        .text_color(self.dim())
                                        .child(result(step)),
                                )
                        })),
                );
            }
        } else {
            if let Some(q) = &q {
                body =
                    body.child(
                        col()
                            .px(px(20.))
                            .pt(px(18.))
                            .gap(px(6.))
                            .child(
                                self.workflow_button("wf-back", cx, |this, _, _| {
                                    if let Some(p) = &mut this.workflows {
                                        p.expanded = false;
                                    }
                                })
                                .justify_start()
                                .px_0()
                                .child(icon("arrow-left"))
                                .child("Back to decision")
                                .child(self.workflow_kbd("Esc")),
                            )
                            .child(
                                row()
                                    .gap(px(6.))
                                    .child(small().text_color(rgb(GOLD)).child(
                                        q.info["label"].as_str().unwrap_or("Other").to_owned(),
                                    ))
                                    .child(small().text_color(self.dim()).child(format!(
                                        "{} · asked {}",
                                        display(&q.info["title"]),
                                        self.relative_time(q.started)
                                    ))),
                            ),
                    );
            }
            body = body.child(self.workflow_feed(page, run, cx));
        }
        root = root.child(body);
        if let Some(q) = q {
            if page
                .closed_elsewhere
                .as_ref()
                .is_some_and(|(id, _)| *id == run.id)
            {
                root = root.child(
                    div().px(px(16.)).py(px(12.)).bg(self.surface()).text_color(self.dim())
                        .border_t_1().border_color(self.edge())
                        .child("This question was closed somewhere else, so nothing here can answer it. Press J for the next one."),
                );
            } else if q.done {
                root = root.child(
                    row()
                        .gap(px(8.))
                        .p(px(16.))
                        .bg(self.surface())
                        .child(icon("check").text_color(rgb(GREEN)))
                        .child(format!(
                            "Answered {}. The run goes on without you.",
                            display(&q.value["choice"])
                        )),
                );
            } else if page.can_answer {
                root = root.child(self.workflow_choices(page, run.id, &q, w, cx));
            }
        }
        root
    }

    fn workflow_choices(
        &self,
        page: &Page,
        id: Id,
        q: &WorkflowStep,
        w: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let focus = page.reason.read(cx).focus_handle(cx).is_focused(w);
        let mut panel = col()
            .flex_none()
            .p(px(16.))
            .pt(px(12.))
            .gap(px(8.))
            .bg(self.surface())
            .border_t_1()
            .border_color(self.edge());
        let Some(choices) = q.info["choices"].as_array() else {
            return panel;
        };
        for (row_index, pair) in choices.chunks(2).enumerate() {
            let mut controls = row().gap(px(8.)).items_stretch();
            for (index, choice) in pair.iter().enumerate() {
                let n = 2 * row_index + index;
                let step = q.name.clone();
                let picked = page.picked == Some(n);
                let description = choice["description"].as_str().map(ToOwned::to_owned);
                let button = row()
                    .id(format!("wf-answer-{n}"))
                    .flex_1()
                    .gap(px(8.))
                    .min_h(px(38.))
                    .px(px(10.))
                    .py(px(6.))
                    .cursor_pointer()
                    .border_1()
                    .border_color(if picked {
                        rgb(0x3265f5)
                    } else {
                        self.workflow_border()
                    })
                    .rounded(px(8.))
                    .when(picked, |d| d.bg(rgb(0x3265f5).opacity(0.12)))
                    .hover(|d| d.bg(self.over()))
                    .on_click(cx.listener(move |this, _, w, cx| {
                        this.workflow_answer(id, &step, n, w, cx);
                        cx.notify();
                    }))
                    .child(self.workflow_kbd(&(n + 1).to_string()))
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .child(div().font_weight(weight()).child(display(&choice["value"])))
                            .when_some(description, |d, text| {
                                d.child(small().text_color(self.dim()).child(text))
                            }),
                    );
                controls = controls.child(button);
            }
            panel = panel.child(controls);
        }
        panel = panel.child(
            div()
                .h(px(48.))
                .w_full()
                .border_1()
                .border_color(if focus {
                    rgb(0x3265f5)
                } else {
                    self.workflow_border()
                })
                .bg(self.over())
                .rounded(px(8.))
                .child(
                    Textarea::new(&page.reason)
                        .appearance(false)
                        .bordered(false)
                        .aria_label("Reason")
                        .w_full()
                        .h(px(46.))
                        .text_size(px(14.))
                        .line_height(px(20.)),
                ),
        );
        if let Some(choice) = page.picked.and_then(|n| choices.get(n)) {
            panel = panel.child(
                row()
                    .gap(px(6.))
                    .child(small().child(format!("Answer {}? Press", display(&choice["value"]))))
                    .child(self.workflow_kbd("Enter"))
                    .child(small().ml(px(8.)).child("Cancel"))
                    .child(self.workflow_kbd("Esc")),
            );
        } else {
            panel = panel.child(small().text_color(self.dim()).child(if focus {
                "Click a choice, or press Esc and pick with a number."
            } else {
                "Pick with a number, then confirm with Enter, or click a choice."
            }));
        }
        panel
    }

    fn workflow_agent_thread(&self, step: &WorkflowStep) -> Option<&Thread> {
        let id = step.info["threadId"].as_str()?.parse::<Id>().ok()?;
        self.state.threads.iter().find(|t| t.id == id)
    }

    fn workflow_agent_step(
        &self,
        run: &WorkflowRun,
        step: &WorkflowStep,
        index: usize,
        selected: bool,
        cx: &Context<Self>,
    ) -> Div {
        let thread = self.workflow_agent_thread(step);
        let (provider, model) = agent_model(step, thread);
        let key = (run.id, step.name.clone());
        let running = !step.done && working(run).is_some();
        let paused = !step.done && run.status == "paused";
        let state = if paused {
            rgb(FAILED)
        } else if running {
            rgb(WORKING)
        } else {
            self.dim()
        };
        let summary = if step.done {
            result(step)
        } else if paused {
            run.reason
                .split_once(". ")
                .map_or_else(|| run.reason.clone(), |(reason, _)| format!("{reason}."))
        } else {
            model
        };
        let badge = if step.done {
            "circle-check"
        } else if paused {
            "circle-alert"
        } else {
            "circle-dot"
        };
        row()
            .h(px(36.))
            .gap(px(6.))
            .flex_none()
            .child(icon(badge).size(px(18.)).text_color(state))
            .child(
                self.workflow_button(format!("wf-agent-{index}"), cx, move |this, w, cx| {
                    if let Some(p) = &mut this.workflows {
                        p.step = Some(key.clone());
                        p.focus_row = false;
                        this.focus.focus(w, cx);
                    }
                })
                .justify_start()
                .flex_1()
                .min_w_0()
                .px(px(6.))
                .h(px(36.))
                .when(selected, |s| s.bg(self.surface()))
                .when(!provider.is_empty(), |s| {
                    s.child(provider_icon(&provider).size(px(14.)))
                })
                .child(div().truncate().child(step.name.clone()))
                .child(
                    small()
                        .min_w_0()
                        .flex_1()
                        .truncate()
                        .font_weight(FontWeight::NORMAL)
                        .text_color(if paused { state } else { self.dim() })
                        .child(summary),
                )
                .when(running, |s| {
                    s.child(small().text_color(state).child("working"))
                })
                .child(
                    small()
                        .min_w(px(42.))
                        .text_right()
                        .text_color(self.dim())
                        .font_weight(FontWeight::NORMAL)
                        .child(agent_clock(step, true)),
                ),
            )
    }

    fn workflow_agent_detail(
        &self,
        run: &WorkflowRun,
        step: &WorkflowStep,
        cx: &Context<Self>,
    ) -> Div {
        let thread = self.workflow_agent_thread(step);
        let (provider, model) = agent_model(step, thread);
        let id = run.id;
        let step_name = step.name.clone();
        let live = !step.done && working(run).is_some();
        let phase = if live { " · working" } else { "" };
        let time = agent_clock(step, false);
        let attempt = step.info["attempt"].as_u64().unwrap_or(1);
        let tries = if attempt > 1 {
            format!(" · {}", attempt_label(attempt))
        } else {
            String::new()
        };
        col()
            .child(
                row()
                    .gap(px(6.))
                    .h(px(24.))
                    .when(!provider.is_empty(), |r| {
                        r.child(provider_icon(&provider).size(px(14.)))
                    })
                    .when(provider.is_empty(), |r| {
                        r.child(icon("bot").size(px(14.)).text_color(self.dim()))
                    })
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(step.name.clone()),
                    )
                    .when_some(thread.map(|t| t.id), |r, thread| {
                        r.child(
                            self.workflow_button("wf-agent-transcript", cx, move |this, w, cx| {
                                this.show_workflow_transcript(id, &step_name, thread, w, cx)
                            })
                            .px(px(4.))
                            .text_color(self.dim())
                            .child(if live { "Watch live" } else { "Transcript" })
                            .child(icon("arrow-up-right").size(px(14.))),
                        )
                    }),
            )
            .child(
                small()
                    .text_color(self.dim())
                    .child(if provider.is_empty() {
                        time
                    } else {
                        format!("{model}{phase} · {time}{tries}")
                    }),
            )
            .when(step.done, |c| {
                c.child(div().h(px(1.)).bg(self.edge()).my(px(12.)))
                    .child(div().child(result(step)))
            })
            .when(!step.done && !run.reason.is_empty(), |c| {
                c.child(
                    row()
                        .mt(px(12.))
                        .items_start()
                        .gap(px(6.))
                        .child(
                            icon("circle-alert")
                                .size(px(14.))
                                .mt(px(3.))
                                .text_color(rgb(FAILED)),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .text_color(rgb(FAILED))
                                .child(run.reason.clone()),
                        ),
                )
            })
    }

    fn workflow_feed(&self, page: &Page, run: &WorkflowRun, cx: &Context<Self>) -> Div {
        let id = run.id;
        let has_agent = run.steps.iter().any(|step| step.kind == "agent");
        let name = run.title.clone();
        let tint = if run.status == "completed" {
            rgb(GREEN)
        } else if working(run).is_some() {
            rgb(WORKING)
        } else if run.status == "paused" {
            rgb(FAILED)
        } else if run.open() {
            rgb(GOLD)
        } else {
            self.dim()
        };
        let elapsed = if run.status == "paused" {
            String::new()
        } else if run.open() {
            format!("  ·  {} so far", chat::elapsed(now() - run.started))
        } else {
            format!("  ·  took {}", chat::elapsed(run.updated - run.started))
        };
        let mut content = col()
            .px(px(20.))
            .pt(px(if run.asks().is_some() { 10. } else { 20. }))
            .pb(px(24.))
            .child(
                row()
                    .gap(px(8.))
                    .child(title(run.title.clone()).flex_1().min_w_0())
                    .when(working(run).is_some(), |r| {
                        r.child(div().size(px(5.)).rounded_full().bg(tint))
                    })
                    .when(run.status == "completed", |row| {
                        row.child(icon("check").size(px(12.)).text_color(tint))
                    })
                    .child(
                        small()
                            .font_weight(weight())
                            .text_color(tint)
                            .child(status(run).to_owned()),
                    )
                    .when(run.open(), |d| {
                        d.child(
                            self.workflow_button("wf-stop", cx, move |this, _, _| {
                                if let Some(p) = &mut this.workflows {
                                    p.confirm = Some(Confirm::Cancel(id, name.clone()));
                                }
                            })
                            .h(px(24.))
                            .px(px(4.))
                            .text_size(px(12.))
                            .text_color(self.dim())
                            .child(div().size(px(9.)).rounded(px(1.)).bg(self.dim()))
                            .child("Stop"),
                        )
                    }),
            )
            .child(
                row()
                    .mt(px(4.))
                    .gap(px(6.))
                    .child(
                        small()
                            .rounded(px(3.))
                            .text_size(px(9.))
                            .line_height(px(14.))
                            .bg(rgb(0x3b1e58))
                            .text_color(rgb(0xe3caff))
                            .px(px(3.))
                            .child(
                                run.workflow
                                    .chars()
                                    .take(2)
                                    .collect::<String>()
                                    .to_uppercase(),
                            ),
                    )
                    .child(small().text_color(self.dim()).child(format!(
                        "{}  ·  started {}{elapsed}",
                        run.workflow,
                        self.relative_time(run.started)
                    ))),
            )
            .child(div().h(px(if has_agent { 27. } else { 18. })));
        let selected = page
            .step
            .as_ref()
            .filter(|s| s.0 == run.id)
            .and_then(|(_, name)| {
                run.steps
                    .iter()
                    .find(|s| s.kind == "agent" && s.name == *name)
            });
        for (index, step) in run.steps.iter().enumerate() {
            if step.kind == "agent" {
                content = content.child(self.workflow_agent_step(
                    run,
                    step,
                    index,
                    selected.is_some_and(|s| s.name == step.name),
                    cx,
                ));
                continue;
            }
            content = content.child(
                row()
                    .h(px(32.))
                    .gap(px(10.))
                    .child(
                        icon(if step.done {
                            "circle-check"
                        } else {
                            "circle-dot"
                        })
                        .text_color(if step.done { self.dim() } else { tint })
                        .size(px(18.)),
                    )
                    .child(div().font_weight(weight()).child(step.name.clone()))
                    .when(step.kind == "ask" && step.done, |r| {
                        r.child(
                            small()
                                .text_color(self.dim())
                                .child(format!("You said {}", display(&step.value["choice"]))),
                        )
                    })
                    .child(spacer())
                    .when(step.kind == "ask" && !step.done, |r| {
                        r.child(small().text_color(tint).child("Asks you"))
                    })
                    .child(
                        small()
                            .text_right()
                            .text_color(self.dim())
                            .w(px(48.))
                            .child(format!(
                                "{}s",
                                ((if step.done { step.ended } else { now() }) - step.started)
                                    .max(0)
                            )),
                    ),
            );
        }
        let live_rail = run.open() && has_agent;
        if live_rail {
            content = content.child(
                div()
                    .ml(px(9.))
                    .h(px(20.))
                    .border_l_2()
                    .border_dashed()
                    .border_color(self.edge()),
            );
        }
        content = content.child(
            div()
                .h(px(1.))
                .bg(self.edge())
                .mt(px(if live_rail { 14. } else { 18. }))
                .mb(px(18.)),
        );
        if run.status == "paused" {
            let failed = run.steps.last().filter(|s| !s.done);
            let heading =
                failed.map_or_else(|| "Paused".to_owned(), |s| format!("Paused at {}", s.name));
            let tries = failed
                .and_then(|s| s.info["attempt"].as_u64())
                .unwrap_or(run.attempts as u64);
            let tries = if tries > 0 {
                format!("{} · ", attempt_label(tries))
            } else {
                String::new()
            };
            let next = match run.wake {
                Some(time) if time > now() => {
                    format!("tries again by itself in {}", chat::elapsed(time - now()))
                }
                Some(_) => "about to try again by itself".into(),
                None => "waits for you to resume it".into(),
            };
            content = content
                .child(
                    row()
                        .gap(px(8.))
                        .h(px(24.))
                        .child(icon("circle-alert").size(px(14.)).text_color(rgb(FAILED)))
                        .child(title(heading).min_w_0().flex_1().truncate())
                        .child(
                            self.workflow_button_base("wf-resume", cx, move |this, _, _| {
                                this.workflow_send(Command::Resume(id));
                            })
                            .bg(self.scheme_color("accent", rgb(0x346bf1)))
                            .text_color(rgb(0xffffff))
                            .hover(|s| s.bg(rgb(0x477bff)))
                            .child("Resume"),
                        ),
                )
                .child(small().text_color(self.dim()).child(format!(
                    "{tries}{} · {next}",
                    self.relative_time(run.updated)
                )))
                .child(div().my(px(12.)).child(run.reason.clone()));
            if let Some(step) = failed.filter(|s| s.kind == "agent") {
                content = content.child(self.workflow_agent_detail(run, step, cx));
            }
            return content;
        }
        if let Some(step) = selected.or_else(|| working(run)) {
            return content.child(self.workflow_agent_detail(run, step, cx));
        }
        if !run.open() {
            content = content
                .child(
                    row()
                        .gap(px(8.))
                        .child(
                            icon(if run.status == "completed" {
                                "check"
                            } else {
                                "circle-alert"
                            })
                            .text_color(tint),
                        )
                        .child(title(
                            if run.status == "completed" {
                                "Finished"
                            } else {
                                status(run)
                            }
                            .to_owned(),
                        )),
                )
                .child(
                    small()
                        .text_color(self.dim())
                        .child(self.relative_time(run.updated)),
                )
                .child(div().mt(px(14.)).child(if run.reason.is_empty() {
                    display(&run.value)
                } else {
                    run.reason.clone()
                }));
        } else {
            for step in run.steps.iter().filter(|s| s.done && !s.value.is_null()) {
                content = content
                    .child(
                        div()
                            .mb(px(10.))
                            .font_weight(weight())
                            .child(step.name.clone()),
                    )
                    .child(div().mb(px(12.)).child(result(step)));
            }
        }
        content
    }
}
