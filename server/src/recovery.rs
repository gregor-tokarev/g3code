use super::*;

const RESUME: &str = "resume-usage";
const SNOOZE: &str = "snooze-usage";

impl Engine {
    fn usage_setting(&self, key: &str) -> bool {
        self.state
            .options
            .preferences
            .get(key)
            .is_some_and(|v| v == "true")
    }

    // Only a provider-reported blocked run with a future reset can arm a continuation.
    // A stream error, ordinary failure, interruption or low quota notification is insufficient.
    pub(super) fn arm_recovery(&self, t: &mut Thread, reset: Option<i64>) {
        let Some(reset) = reset.filter(|reset| *reset > now()) else {
            return;
        };
        if !matches!(t.section, Section::Active | Section::Pinned) {
            return;
        }
        if self.usage_setting(SNOOZE) {
            t.snooze(Some(reset));
        }
        if self.usage_setting(RESUME)
            && t.queue.is_empty()
            && t.sessions.contains_key(&t.selection.provider)
        {
            t.limit_resume = Some(reset);
        }
    }

    pub(super) fn check_recovery(&mut self) -> Result<()> {
        let time = now();
        let due = self
            .state
            .threads
            .iter()
            .filter_map(|t| {
                let reset = t.limit_resume?;
                (reset <= time || !self.usage_setting(RESUME)).then_some((t.id, reset))
            })
            .collect::<Vec<_>>();
        for (id, reset) in due {
            let mut t = self.thread(id)?.clone();
            let p = &t.selection.provider;
            let enabled = self
                .state
                .options
                .preferences
                .get(&format!("agent.{p}"))
                .is_none_or(|v| v == "true");
            let resume = enabled
                && time >= reset
                && time - reset <= 86400
                && self.usage_setting(RESUME)
                && !t.has_live_provider()
                && t.queue.is_empty()
                && t.sessions.contains_key(p)
                && !matches!(t.section, Section::Archived | Section::Settled)
                && (t.section != Section::Snoozed || t.wake.is_some_and(|wake| wake <= time));
            if resume && self.busy.values().any(|cwd| cwd == &t.cwd) {
                continue;
            }
            t.limit_resume = None;
            if !resume {
                self.save(t, None)?;
                continue;
            }
            // The continuation and the removal of the pending request share one commit.
            let prompt = Prompt {
                readable_threads: Vec::new(),
                agent_origin: true,
                id: Id::new_v4(),
                text: "Continue where you left off.".into(),
                selection: t.selection.clone(),
                files: vec![],
            };
            if let Err(err) = self.launch_turn(t.clone(), prompt) {
                self.save(
                    t,
                    Some(Message::new(
                        id,
                        Role::Notice,
                        format!("Could not resume after the usage limit reset: {err}"),
                    )),
                )?;
            }
        }
        Ok(())
    }
}
