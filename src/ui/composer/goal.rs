use super::*;
use kit::component::tooltip::Tooltip;

fn tokens(number: u64) -> String {
    if number < 1_000 {
        return number.to_string();
    }
    let thousands = (number as f64 / 1000.).round() as u64;
    if thousands < 1_000 {
        return format!("{thousands}k");
    }
    let millions = format!("{:.1}", number as f64 / 1_000_000.);
    format!("{}m", millions.trim_end_matches(".0"))
}

impl Workspace {
    pub(in crate::ui) fn goal_banner(
        &self,
        thread: &api::Thread,
        goal: &ThreadGoal,
        cx: &Context<Self>,
    ) -> Div {
        let title = match goal.status {
            GoalStatus::Active if thread.running => "Pursuing goal",
            GoalStatus::Active => "Goal set",
            GoalStatus::Paused => "Goal paused",
            GoalStatus::Blocked => "Goal blocked",
            GoalStatus::UsageLimited => "Goal hit a usage limit",
            GoalStatus::BudgetLimited => "Goal reached its token budget",
            GoalStatus::Complete => "Goal complete",
        };
        let mut parts = vec![title.to_owned()];
        if goal.tokens_used > 0 {
            let used = tokens(goal.tokens_used);
            parts.push(if let Some(budget) = goal.token_budget {
                format!("{used} / {} tokens", tokens(budget))
            } else {
                format!("{used} tokens")
            });
        }
        if goal.time_used_seconds >= 60 {
            parts.push(chat::elapsed(goal.time_used_seconds as i64));
        }
        if let Some(checks) = goal.checks.filter(|n| *n > 0) {
            parts.push(if checks == 1 {
                "1 check".into()
            } else {
                format!("{checks} checks")
            });
        }
        let codex = self.driver_for(&thread.selection.provider) == "Codex";
        let command = |label: &'static str, text: &'static str| {
            let request = match thread.active_turn {
                Some(turn) if codex => Request::Steer(thread.id, turn, text.into()),
                _ => Request::Send(
                    thread.id,
                    api::Prompt {
                        readable_threads: Vec::new(),
                        agent_origin: false,
                        id: Id::new_v4(),
                        text: text.into(),
                        selection: thread.selection.clone(),
                        files: Vec::new(),
                    },
                ),
            };
            self.button_base(label, Act::Request(request), cx)
                .h(px(24.))
                .px(px(2.))
                .hover(|style| style.underline())
                .child(label)
        };
        let objective = goal.objective.clone();
        let mut line = row()
            .w_full()
            .h(px(32.))
            .px(px(8.))
            .gap(px(6.))
            .text_size(px(12.))
            .text_color(self.dim())
            .child(icon("target").size(px(14.)))
            .child(
                div()
                    .id("goal-objective")
                    .cursor_pointer()
                    .truncate()
                    .text_color(self.fg())
                    .font_weight(weight())
                    .hover(|s| s.underline())
                    .tooltip(move |window, cx| Tooltip::new(objective.clone()).build(window, cx))
                    .child(parts.join(" · ")),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(goal.objective.clone()),
            );
        if codex
            && !thread.running
            && !matches!(goal.status, GoalStatus::Active | GoalStatus::Complete)
        {
            line = line.child(command("Resume", "/goal resume")).child("·");
        }
        line.child(command("Clear", "/goal clear"))
    }
}
