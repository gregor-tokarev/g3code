use super::*;
use std::collections::HashSet;
use unicode_segmentation::UnicodeSegmentation;

impl ThreadGroup {
    pub fn normalized_name(raw: &str) -> String {
        let text = raw.replace(char::is_control, " ");
        let mut units = 0;
        text.trim()
            .graphemes(true)
            .take_while(|g| {
                units += g.encode_utf16().count();
                units <= 80
            })
            .collect::<String>()
            .trim_end()
            .to_owned()
    }

    pub fn new(title: &str) -> Self {
        let name = Self::normalized_name(title);
        Self {
            id: Id::new_v4(),
            name: if name.is_empty() {
                "Thread group".to_owned()
            } else {
                name
            },
            icon: None,
        }
    }

    pub(super) fn validate(&self) -> Result<()> {
        ensure!(
            !self.id.is_nil()
                && !self.name.is_empty()
                && Self::normalized_name(&self.name) == self.name,
            "Enter a group name up to 80 characters."
        );
        if let Some(icon) = &self.icon {
            let valid = match icon {
                GroupIcon::Lucide(s, _) => {
                    !s.is_empty()
                        && s.len() <= 80
                        && s.bytes()
                            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
                }
                GroupIcon::Emoji(s) => {
                    s.len() <= 128
                        && s.graphemes(true).count() == 1
                        && !s.contains(char::is_control)
                }
                GroupIcon::Monogram(s, _) => {
                    s.len() <= 64
                        && (1..=2).contains(&s.graphemes(true).count())
                        && !s.contains(char::is_control)
                        && !s.trim().is_empty()
                }
            };
            ensure!(valid, "Choose another group icon.");
        }
        Ok(())
    }
}

impl Thread {
    pub fn can_group(&self) -> bool {
        !self.side_chat && self.delegation.is_none() && self.section != Section::Archived
    }

    pub(super) fn join_group(&mut self, group: Option<ThreadGroup>) {
        if self.group.as_ref().map(|g| g.id) != group.as_ref().map(|g| g.id) {
            self.group_order = None;
        }
        self.group = group;
    }

    pub fn group_member_order(&self) -> Vec<u8> {
        self.group_order.clone().unwrap_or_else(|| {
            let time = self
                .created_at_ms
                .unwrap_or_else(|| self.updated.saturating_mul(1000));
            let mut key = time.to_be_bytes().to_vec();
            key.extend_from_slice(self.id.as_bytes());
            key.push(128);
            key
        })
    }
}

impl Engine {
    pub(super) fn place_threads(&mut self, placements: Vec<ThreadPlacement>) -> Result<()> {
        self.check_group(None)?;
        let mut changed = Vec::with_capacity(placements.len());
        let mut seen = HashSet::new();
        let valid = |key: &[u8]| key.len() <= 256 && key.last().is_some_and(|b| *b != 0);
        for p in placements {
            ensure!(seen.insert(p.id), "Select each thread only once.");
            let mut t = self.thread(p.id)?.clone();
            ensure!(
                !t.unsent && t.can_group() && t.group == p.expected && t.section == p.from,
                "The thread moved. Drag it again."
            );
            ensure!(
                matches!(p.section, Section::Active | Section::Pinned)
                    && valid(&p.order)
                    && p.member_order.as_deref().is_none_or(valid)
                    && (p.group.is_some() || p.member_order.is_none()),
                "Invalid sidebar position."
            );
            if let Some(group) = &p.group {
                group.validate()?;
            }
            let joining = t.group.as_ref().map(|g| g.id) != p.group.as_ref().map(|g| g.id);
            if !joining {
                ensure!(
                    t.group == p.group,
                    "The group changed. Drag the thread again."
                );
            }
            t.join_group(p.group);
            t.group_order = p.member_order;
            if p.section == Section::Pinned {
                t.pin_order = Some(p.order);
            } else {
                t.active_order = Some(p.order);
            }
            t.section = p.section;
            t.wake = None;
            t.limit_resume = None;
            t.snoozed_from = None;
            t.settled_at = None;
            if joining {
                self.inherit_group_snooze(&mut t);
            }
            changed.push(t);
        }
        self.db.save_threads(&changed, &[])?;
        for t in changed {
            let id = t.id;
            self.publish(t, None);
            self.clear_woke(id);
        }
        Ok(())
    }

    pub(super) fn check_group(&self, group: Option<&ThreadGroup>) -> Result<()> {
        ensure!(
            self.state.options.thread_groups_enabled(),
            "Turn on Thread groups in Settings → Labs on this machine."
        );
        if let Some(group) = group {
            group.validate()?;
        }
        Ok(())
    }

    // Only the open members of this machine determine whether the group is
    // asleep. No deadline means a deliberate indefinite snooze.
    pub(super) fn inherit_group_snooze(&self, t: &mut Thread) {
        let Some(group) = &t.group else { return };
        if t.unsent
            || t.underlying_section() == Section::Settled
            || self.runs.get(&t.id).is_some_and(|r| r.pending.is_some())
            || !self.state.options.thread_groups_enabled()
        {
            return;
        }
        let mut wake = None;
        for other in &self.state.threads {
            if other.id == t.id
                || other.unsent
                || other.section == Section::Archived
                || other.underlying_section() == Section::Settled
                || other.group.as_ref().map(|g| g.id) != Some(group.id)
            {
                continue;
            }
            if other.section != Section::Snoozed {
                return;
            }
            wake = Some(wake.unwrap_or(i64::MIN).max(other.wake.unwrap_or(i64::MAX)));
        }
        if let Some(deadline) = wake.filter(|time| *time > now()) {
            t.snooze((deadline != i64::MAX).then_some(deadline));
        }
    }

    pub(super) fn set_thread_group(
        &mut self,
        threads: Vec<(Id, Option<ThreadGroup>)>,
        group: Option<ThreadGroup>,
    ) -> Result<()> {
        self.check_group(group.as_ref())?;
        let mut seen = HashSet::new();
        let mut changes = Vec::new();
        for (id, expected) in threads {
            ensure!(seen.insert(id), "Select each thread only once.");
            let mut thread = self.thread(id)?.clone();
            ensure!(
                thread.can_group(),
                "Only unarchived main threads can join a group."
            );
            ensure!(
                thread.group == expected,
                "The group changed. Review its members and try again."
            );
            if expected == group {
                continue;
            }
            let moving = expected.as_ref().map(|g| g.id) != group.as_ref().map(|g| g.id);
            thread.join_group(group.clone());
            if moving {
                self.inherit_group_snooze(&mut thread);
            }
            changes.push(thread);
        }
        self.db.save_threads(&changes, &[])?;
        for thread in changes {
            self.publish(thread, None);
        }
        Ok(())
    }

    pub(super) fn fork_group(&self, source: &mut Thread, fork: &mut Thread) -> bool {
        if !self.state.options.thread_groups_enabled() || !source.can_group() {
            return false;
        }
        let new = source.group.is_none();
        if new {
            source.join_group(Some(ThreadGroup::new(&source.title)));
        }
        fork.join_group(source.group.clone());
        if new
            && source.section == Section::Snoozed
            && source.underlying_section() != Section::Settled
        {
            fork.snooze(source.wake);
        } else {
            self.inherit_group_snooze(fork);
        }
        new
    }
}
