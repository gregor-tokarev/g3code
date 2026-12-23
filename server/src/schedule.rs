use crate::*;
use chrono::{Datelike, Days, Local, NaiveTime, TimeZone};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum TaskMode {
    #[default]
    Continue,
    FreshSession,
    NewThread,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum TaskWorkspace {
    #[default]
    Root,
    Worktree {
        base: String,
        from_remote: bool,
    },
    Checkout(PathBuf),
}

pub(super) struct PreparedTask {
    key: Id,
    revision: u64,
    time: i64,
    next: Option<i64>,
    path: Result<PathBuf>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TaskDefinition {
    pub existing: Option<(Id, u64)>,
    pub create_thread: bool,
    pub project: Option<Id>,
    pub title: String,
    pub prompt: Prompt,
    pub schedule: Schedule,
    pub enabled: bool,
    pub mode: TaskMode,
    #[serde(default)]
    pub workspace: TaskWorkspace,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ScheduledTask {
    pub id: Id,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub revision: u64,
    #[serde(default)]
    pub mode: TaskMode,
    #[serde(default)]
    pub workspace: TaskWorkspace,
    pub prompt: Prompt,
    pub schedule: Schedule,
    pub next: Option<i64>,
    pub last: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_success: Option<bool>,
    pub error: Option<String>,
}

impl ScheduledTask {
    pub fn label(&self) -> String {
        if self.title.is_empty() {
            prompt_label(self.prompt.text.trim().lines().next().unwrap_or_default())
        } else {
            self.title.clone()
        }
    }

    fn begin_run(&mut self, time: i64) -> Prompt {
        self.revision += 1;
        self.prompt.id = Id::new_v4();
        self.last = Some(time);
        self.last_success = None;
        self.error = None;
        self.prompt.clone()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case", tag = "type")]
pub enum Schedule {
    Once {
        #[serde(rename = "runAt")]
        run_at: String,
    },
    Interval {
        #[serde(rename = "everyMs")]
        every_ms: u64,
    },
    FixedTime {
        #[serde(rename = "timeOfDay")]
        time_of_day: String,
        #[serde(default)]
        weekdays: Vec<u32>,
    },
}

impl Schedule {
    pub fn after(&self, now: i64) -> Result<Option<i64>> {
        match self {
            Self::Once { run_at } => {
                let t = chrono::DateTime::parse_from_rfc3339(run_at)?.timestamp();
                Ok((t > now).then_some(t))
            }
            Self::Interval { every_ms } => {
                ensure!(
                    (60_000..=315_360_000_000).contains(every_ms),
                    "Interval must be between one minute and ten years"
                );
                Ok(Some(now + every_ms.div_ceil(1000) as i64))
            }
            Self::FixedTime {
                time_of_day,
                weekdays,
            } => {
                let time = NaiveTime::parse_from_str(time_of_day, "%H:%M").context("Use HH:MM")?;
                ensure!(
                    weekdays.iter().all(|&d| d <= 6),
                    "Weekday must be 0 through 6"
                );
                let date = Local
                    .timestamp_opt(now, 0)
                    .single()
                    .context("Invalid local time")?
                    .date_naive();
                for i in 0..=14 {
                    let day = date + Days::new(i);
                    if !weekdays.is_empty()
                        && !weekdays.contains(&day.weekday().num_days_from_sunday())
                    {
                        continue;
                    }
                    if let Some(at) = Local.from_local_datetime(&day.and_time(time)).earliest()
                        && at.timestamp() > now
                    {
                        return Ok(Some(at.timestamp()));
                    }
                }
                anyhow::bail!("No matching local time")
            }
        }
    }
}

impl Engine {
    fn save_task(&mut self, id: Id, form: TaskDefinition) -> Result<()> {
        let title = form.title.trim();
        ensure!(
            !title.is_empty() && title.chars().count() <= 160 && !title.contains(char::is_control),
            "Enter a task name of 1 to 160 characters"
        );
        ensure!(!form.prompt.text.trim().is_empty(), "Enter a prompt");
        match &form.workspace {
            TaskWorkspace::Checkout(path) => ensure!(
                form.project.is_some() && path.is_absolute(),
                "Choose a project and enter an absolute checkout path."
            ),
            TaskWorkspace::Worktree { base, .. } => ensure!(
                !base.is_empty() && !base.starts_with('-') && !base.chars().any(char::is_control),
                "Choose a base branch."
            ),
            TaskWorkspace::Root => {}
        }
        let mut t = if form.create_thread {
            ensure!(
                form.existing.is_none() && self.thread(id).is_err(),
                "Thread already exists"
            );
            Thread {
                id,
                project: form.project,
                cwd: self.cwd(form.project, id)?,
                title: title.to_owned(),
                selection: form.prompt.selection.clone(),
                updated: now(),
                unsent: true,
                ..Default::default()
            }
        } else {
            let thread = self.thread(id)?;
            ensure!(
                thread.project == form.project,
                "The thread's project changed"
            );
            thread.clone()
        };
        self.validate(&t, &form.prompt)?;
        let at = form.schedule.after(now())?;
        ensure!(!form.enabled || at.is_some(), "Choose a future time");
        let next = if form.enabled { at } else { None };
        if let Some((key, revision)) = form.existing {
            let task = t
                .tasks
                .iter_mut()
                .find(|task| task.id == key)
                .context("Task no longer exists")?;
            ensure!(
                task.revision == revision,
                "This task changed. Reopen it to edit the current version."
            );
            ensure!(
                t.active_turn != Some(task.prompt.id),
                "Wait for this task to finish"
            );
            if task.schedule != form.schedule || task.next.is_some() != form.enabled {
                task.next = next;
            }
            task.title = title.to_owned();
            task.prompt = Prompt {
                id: task.prompt.id,
                ..form.prompt
            };
            task.mode = form.mode;
            task.workspace = form.workspace;
            task.schedule = form.schedule;
            task.error = None;
            task.revision += 1;
        } else {
            t.tasks.push(ScheduledTask {
                id: Id::new_v4(),
                title: title.to_owned(),
                revision: 0,
                mode: form.mode,
                workspace: form.workspace,
                prompt: Prompt {
                    id: Id::new_v4(),
                    ..form.prompt
                },
                schedule: form.schedule,
                next,
                last: None,
                last_success: None,
                error: None,
            });
        }
        self.save(t, None)
    }

    fn launch_task(&mut self, thread: Thread, index: usize, time: i64) -> Result<()> {
        let task = &thread.tasks[index];
        // As in T3, an already bound conversation keeps its current workspace.
        // Scratch runs already get independent folders and need no Git operations.
        if (thread.unsent || task.mode == TaskMode::NewThread)
            && thread.project.is_some()
            && !matches!(task.workspace, TaskWorkspace::Root)
        {
            self.validate(&thread, &task.prompt)?;
            let id = thread.id;
            let repo = self.cwd(thread.project, id)?;
            let home = self.root.clone();
            let workspace = task.workspace.clone();
            let directory = self
                .state
                .options
                .preferences
                .get("worktree-directory")
                .cloned()
                .unwrap_or_default();
            let (key, revision, next) = (task.id, task.revision, task.next);
            let updates = self.updates.clone();
            self.busy.insert(id, thread.cwd.clone());
            tokio::spawn(async move {
                let path = tokio::task::spawn_blocking(move || {
                    workspace::scheduled_workspace(&repo, &home, workspace, directory)
                })
                .await
                .context("Preparing the task checkout failed")
                .and_then(|r| r);
                let prepared = PreparedTask {
                    key,
                    revision,
                    time,
                    next,
                    path,
                };
                let _ = updates.send((id, Update::PreparedTask(prepared))).await;
            });
            return Ok(());
        }
        self.launch_prepared(thread, index, time, None)
    }

    pub(super) fn finish_scheduled_workspace(
        &mut self,
        id: Id,
        prepared: PreparedTask,
    ) -> Result<()> {
        let cwd = self.busy.remove(&id);
        let mut owner = self.thread(id)?.clone();
        ensure!(
            cwd.as_ref() == Some(&owner.cwd),
            "The task checkout changed while preparing a run."
        );
        let Some(index) = owner
            .tasks
            .iter()
            .position(|task| task.id == prepared.key && task.revision == prepared.revision)
        else {
            return Ok(());
        };
        if owner.section == Section::Archived {
            return Ok(());
        }
        owner.tasks[index].next = prepared.next;
        let result = prepared.path.and_then(|path| {
            ensure!(
                (!owner.has_live_provider()
                    || owner.background_only && owner.tasks[index].mode == TaskMode::NewThread)
                    && owner.queue.is_empty(),
                "Finish the current turn and queue first."
            );
            self.launch_prepared(owner.clone(), index, prepared.time, Some(path))
        });
        if let Err(err) = result {
            let task = &mut owner.tasks[index];
            task.next = None;
            task.last = Some(prepared.time);
            task.last_success = Some(false);
            task.revision += 1;
            task.error = Some(err.to_string());
            self.save(
                owner,
                Some(Message::new(
                    id,
                    Role::Error,
                    format!("Scheduled task paused. {err}"),
                )),
            )?;
        }
        Ok(())
    }

    fn launch_prepared(
        &mut self,
        mut thread: Thread,
        index: usize,
        time: i64,
        checkout: Option<PathBuf>,
    ) -> Result<()> {
        let mode = thread.tasks[index].mode;
        let mut prompt = thread.tasks[index].begin_run(time);
        if mode != TaskMode::NewThread && !thread.unsent {
            // A bound run follows the conversation's live model. A later manual
            // switch to a more permissive mode must never elevate a saved task.
            prompt.selection = Selection {
                permission: prompt.selection.permission,
                plan: prompt.selection.plan,
                ..thread.selection.clone()
            };
        }
        if thread.background_only && mode == TaskMode::Continue {
            // A scheduled continuation can use the same live process only
            // with unchanged permissions. enqueue validates the selection.
            self.enqueue(thread, prompt)
        } else if mode == TaskMode::NewThread && !thread.unsent {
            // Keep just one owner for the schedule. Transfer ownership in the same
            // transaction as the first message so a restart cannot replay the run.
            let task = thread.tasks.remove(index);
            let id = Id::new_v4();
            let next = Thread {
                id,
                project: thread.project,
                cwd: match checkout {
                    Some(path) => path,
                    None => self.cwd(thread.project, id)?,
                },
                title: task.label(),
                tasks: vec![task],
                selection: prompt.selection.clone(),
                ..Default::default()
            };
            self.start_turn(next, prompt, Some(thread), true, None, None)
        } else {
            if let Some(path) = checkout
                && thread.cwd != path
            {
                self.terminals.close_thread(thread.id);
                thread.cwd = path;
                thread.clear_sessions();
            }
            self.start_turn(thread, prompt, None, mode != TaskMode::Continue, None, None)
        }
    }

    pub(super) fn change_schedule(&mut self, id: Id, action: TaskAction) -> Result<()> {
        ensure!(
            !self.busy.contains_key(&id),
            "Wait for the checkout operation to finish."
        );
        if let TaskAction::Save(form) = action {
            return self.save_task(id, *form);
        }
        let mut t = self.thread(id)?.clone();
        match action {
            TaskAction::Save(_) => unreachable!(),
            TaskAction::Run(key) => {
                ensure!(
                    !t.has_live_provider() && t.queue.is_empty(),
                    "Finish the current turn and queue first"
                );
                let index = t
                    .tasks
                    .iter()
                    .position(|t| t.id == key)
                    .context("Unknown task")?;
                // Manual runs leave the next scheduled occurrence untouched.
                return self.launch_task(t, index, now());
            }
            TaskAction::Create(schedule, prompt) => {
                ensure!(!prompt.text.trim().is_empty(), "Enter a prompt");
                ensure!(
                    t.section != Section::Archived,
                    "Unarchive this thread first"
                );
                self.validate(&t, &prompt)?;
                if t.draft == prompt.text && t.draft_files == prompt.files {
                    t.draft.clear();
                    t.draft_files.clear();
                }
                let next = schedule.after(now())?.context("Choose a future time")?;
                t.tasks.push(ScheduledTask {
                    id: Id::new_v4(),
                    title: String::new(),
                    mode: TaskMode::Continue,
                    workspace: TaskWorkspace::Root,
                    revision: 0,
                    prompt,
                    schedule: *schedule,
                    next: Some(next),
                    last: None,
                    last_success: None,
                    error: None,
                });
            }
            TaskAction::Remove(key) => t.tasks.retain(|task| task.id != key),
            TaskAction::Pause(key, pause) => {
                let task = t
                    .tasks
                    .iter_mut()
                    .find(|t| t.id == key)
                    .context("Unknown task")?;
                task.next = if pause {
                    None
                } else {
                    Some(
                        task.schedule
                            .after(now())?
                            .context("This one-time schedule is in the past")?,
                    )
                };
                task.error = None;
                task.revision += 1;
            }
        }
        self.save(t, None)
    }

    pub(super) fn run_due(&mut self) -> Result<()> {
        let time = now();
        let due: Vec<_> = self
            .state
            .threads
            .iter()
            .filter(|t| !t.running && t.section != Section::Archived && t.queue.is_empty())
            .filter_map(|t| {
                t.tasks
                    .iter()
                    .position(|task| {
                        task.next.is_some_and(|at| at <= time)
                            && (!t.background_only
                                || task.mode == TaskMode::NewThread
                                || task.mode == TaskMode::Continue
                                    && task.prompt.selection.permission == t.selection.permission
                                    && task.prompt.selection.plan == t.selection.plan)
                    })
                    .map(|i| (t.id, i))
            })
            .collect();
        for (id, index) in due {
            let mut t = self.thread(id)?.clone();
            if self.busy.values().any(|p| p == &t.cwd) {
                continue;
            }
            let task = &mut t.tasks[index];
            task.next = task.schedule.after(time)?;
            // Save the advanced schedule in the same transaction as its message.
            // An interrupted launch can be inspected, never silently replayed.
            if let Err(err) = self.launch_task(t, index, time) {
                let mut failed = self.thread(id)?.clone();
                failed.tasks[index].revision += 1;
                failed.tasks[index].next = None;
                failed.tasks[index].last = Some(time);
                failed.tasks[index].last_success = Some(false);
                failed.tasks[index].error = Some(err.to_string());
                self.save(
                    failed,
                    Some(Message::new(
                        id,
                        Role::Error,
                        format!("Scheduled task paused. {err}"),
                    )),
                )?;
            }
        }
        Ok(())
    }
}
