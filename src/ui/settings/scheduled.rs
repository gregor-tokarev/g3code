use super::thread_defaults::{ModelMenu, ModelTarget};
use super::*;
use chrono::{Local, NaiveDateTime, NaiveTime, TimeZone};
mod dialog;
mod keyboard;
mod list;
mod time;
pub(super) use time::Clock;

#[derive(Clone, Copy, PartialEq)]
enum Timing {
    Fixed,
    Once,
    Interval,
}

#[derive(Clone, Copy, PartialEq)]
enum Field {
    Machine,
    Destination,
    Thread,
    Project,
    Workspace,
    Base,
}

#[derive(Clone, Copy, PartialEq)]
enum WorkspaceMode {
    Worktree,
    Root,
    Checkout,
}

pub(super) struct Editor {
    owner: Id,
    existing: Option<(Id, u64)>,
    thread: Option<Id>,
    project: Option<Id>,
    mode: TaskMode,
    workspace: WorkspaceMode,
    base: String,
    branch_search: Entity<InputState>,
    available: Vec<String>,
    current_branch: Option<String>,
    branch_request: Option<u64>,
    checkout: Entity<InputState>,
    from_remote: bool,
    name: Entity<InputState>,
    search: Entity<InputState>,
    prompt: Entity<TextareaState>,
    size: components::TextareaSize,
    focus: keyboard::Controls,
    files: Vec<PathBuf>,
    selection: Selection,
    model_anchor: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
    chosen_model: bool,
    timing: Timing,
    time: Entity<InputState>,
    clock: Option<time::Clock>,
    twenty_four: bool,
    minutes: Entity<InputState>,
    date: Entity<InputState>,
    days: [bool; 7],
    enabled: bool,
    menu: Option<(Field, usize)>,
    scroll: ScrollHandle,
    choices: ScrollHandle,
    error: Option<String>,
    saving: Option<u64>,
}

impl Editor {
    fn definition(&self, selection: Selection, cx: &App) -> anyhow::Result<TaskDefinition> {
        let title = self.name.read(cx).value().trim().to_owned();
        let text = self.prompt.read(cx).value().trim().to_owned();
        anyhow::ensure!(
            !title.is_empty() && !text.is_empty(),
            "Add a name and prompt."
        );
        let schedule = match self.timing {
            Timing::Fixed => {
                let value = self.time.read(cx).value();
                let time = time::parse_time(&value)
                    .ok_or_else(|| anyhow::anyhow!("Use a time like 09:00 or 3:30 PM."))?;
                let weekdays: Vec<u32> = self
                    .days
                    .iter()
                    .enumerate()
                    .filter_map(|(i, &on)| on.then_some(i as u32))
                    .collect();
                anyhow::ensure!(!weekdays.is_empty(), "Choose at least one day.");
                Schedule::FixedTime {
                    time_of_day: time.format("%H:%M").to_string(),
                    weekdays,
                }
            }
            Timing::Once => {
                let date = self.date.read(cx).value();
                let local = time::parse_date(&date)
                    .ok_or_else(|| anyhow::anyhow!("Pick a date and time."))?;
                let time = Local.from_local_datetime(&local).single().ok_or_else(|| {
                    anyhow::anyhow!("Choose a time outside the daylight saving change.")
                })?;
                Schedule::Once {
                    run_at: time.to_rfc3339(),
                }
            }
            Timing::Interval => {
                let mins = self
                    .minutes
                    .read(cx)
                    .value()
                    .trim()
                    .parse::<f64>()
                    .unwrap_or_default();
                anyhow::ensure!(
                    (1.0..=5256000.0).contains(&mins),
                    "Choose an interval of 1 to 5,256,000 minutes."
                );
                Schedule::Interval {
                    every_ms: (mins * 60_000.).round() as u64,
                }
            }
        };
        anyhow::ensure!(
            !self.enabled || schedule.after(now())?.is_some(),
            "Choose a future time."
        );
        let workspace = if self.thread.is_some() && self.existing.is_none() {
            // Attaching to a conversation never relocates its files, even before its first turn.
            TaskWorkspace::Root
        } else {
            match self.workspace {
                WorkspaceMode::Root => TaskWorkspace::Root,
                WorkspaceMode::Worktree => {
                    let base = self.base.trim().to_owned();
                    anyhow::ensure!(!base.is_empty(), "Choose a base branch.");
                    TaskWorkspace::Worktree {
                        base,
                        from_remote: self.from_remote,
                    }
                }
                WorkspaceMode::Checkout => {
                    let path = PathBuf::from(self.checkout.read(cx).value().trim());
                    anyhow::ensure!(
                        self.project.is_some() && path.is_absolute(),
                        "Choose a project and enter an absolute checkout path."
                    );
                    TaskWorkspace::Checkout(path)
                }
            }
        };
        Ok(TaskDefinition {
            workspace,
            existing: self.existing,
            create_thread: self.thread.is_none() && self.existing.is_none(),
            project: self.project,
            title,
            prompt: api::Prompt {
                readable_threads: Vec::new(),
                agent_origin: false,
                id: Id::new_v4(),
                text,
                files: self.files.clone(),
                selection,
            },
            mode: self.mode,
            schedule,
            enabled: self.enabled,
        })
    }
}

impl Workspace {
    pub(in crate::ui) fn scheduled_model_button(&self) -> Option<&FocusHandle> {
        self.preferences
            .schedule
            .as_ref()
            .map(|form| &form.focus.model)
    }

    pub(super) fn scheduled_traits_button(&self) -> Option<&FocusHandle> {
        self.preferences
            .schedule
            .as_ref()
            .map(|form| &form.focus.traits)
    }

    fn task_selection(&self, form: &Editor) -> Selection {
        if let Some(thread) = form.thread
            && let Some(t) = self.state.threads.iter().find(|t| t.id == thread)
        {
            let mut selection = t.selection.clone();
            selection.permission = form.selection.permission.clone();
            selection.plan = form.selection.plan;
            selection.resolve_model(&self.state.providers);
            selection
        } else {
            form.selection.clone()
        }
    }

    pub(super) fn save_schedule_model(&mut self, model: Selection) {
        if let Some(f) = self.preferences.schedule.as_mut()
            && f.saving.is_none()
        {
            f.selection = model;
            f.chosen_model = true;
        }
    }

    fn task_default_base(&self, project: Option<Id>) -> String {
        if project.is_some() && self.current().is_some_and(|t| t.project == project) {
            for name in ["main", "master"] {
                if self.branches.iter().any(|branch| branch.name == name) {
                    return name.to_owned();
                }
            }
            if !self.status.branch.is_empty() {
                return self.status.branch.clone();
            }
        }
        "main".into()
    }

    fn edit_task(&mut self, old: Option<(Id, Id)>, w: &mut Window, cx: &mut Context<Self>) {
        self.edit_task_with(old, None, w, cx);
    }

    fn edit_task_template(
        &mut self,
        title: &'static str,
        prompt_text: &'static str,
        timing: Timing,
        time_hhmm: &'static str,
        days: [bool; 7],
        interval_minutes: &'static str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit_task_with(
            None,
            Some((
                title,
                prompt_text,
                timing,
                time_hhmm,
                days,
                interval_minutes,
            )),
            w,
            cx,
        );
    }

    fn edit_task_with(
        &mut self,
        old: Option<(Id, Id)>,
        template: Option<(
            &'static str,
            &'static str,
            Timing,
            &'static str,
            [bool; 7],
            &'static str,
        )>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let existing = old.and_then(|(owner, key)| {
            let t = self.state.threads.iter().find(|t| t.id == owner)?;
            let task = t.tasks.iter().find(|x| x.id == key)?;
            Some((t, task))
        });
        if old.is_some() && existing.is_none() {
            self.toast = Some("Task no longer exists".into());
            return;
        }
        let project = existing.map(|(t, _)| t.project).unwrap_or_else(|| {
            self.preferences
                .scope
                .filter(|id| !self.project_archived(*id))
                .or_else(|| self.active_projects().first().map(|p| p.id))
                .filter(|id| !id.is_nil())
        });
        let task = existing.map(|(_, task)| task);
        let selection = self.scheduled_model(project);
        let mut selection = task.map_or(selection, |task| task.prompt.selection.clone());
        selection.resolve_model(&self.state.providers);
        let mut time = template
            .map(|t| t.3.to_owned())
            .unwrap_or_else(|| "09:00".to_owned());
        let mut minutes = template
            .map(|t| t.5.to_owned())
            .unwrap_or_else(|| "15".to_owned());
        // Only a new task starts on weekdays. An existing schedule with
        // no weekday filter carries all seven days into fixed-time mode.
        let mut days = if task.is_some() {
            [true; 7]
        } else if let Some(t) = template {
            t.4
        } else {
            [false, true, true, true, true, true, false]
        };
        let mut date = Local
            .timestamp_opt((now() / 3600 + 1) * 3600, 0)
            .single()
            .unwrap_or_else(Local::now);
        let timing = match task.map(|task| &task.schedule) {
            Some(Schedule::Once { run_at }) => {
                if let Ok(v) = chrono::DateTime::parse_from_rfc3339(run_at) {
                    date = v.with_timezone(&Local);
                }
                Timing::Once
            }
            Some(Schedule::Interval { every_ms }) => {
                minutes = (*every_ms as f64 / 60000.).to_string();
                Timing::Interval
            }
            Some(Schedule::FixedTime {
                time_of_day,
                weekdays,
            }) => {
                time = time_of_day.clone();
                days =
                    std::array::from_fn(|i| weekdays.is_empty() || weekdays.contains(&(i as u32)));
                Timing::Fixed
            }
            None => template.map_or(Timing::Fixed, |t| t.2),
        };
        let twenty_four = self.uses_24_hour_clock();
        if !twenty_four && let Ok(v) = NaiveTime::parse_from_str(&time, "%H:%M") {
            time = v.format("%I:%M %p").to_string();
        }
        let default_base = self.task_default_base(project);
        let (workspace, base, from_remote, checkout) = match task.map(|task| &task.workspace) {
            Some(TaskWorkspace::Root) => (WorkspaceMode::Root, default_base, true, String::new()),
            Some(TaskWorkspace::Checkout(path)) => (
                WorkspaceMode::Checkout,
                default_base,
                true,
                path.display().to_string(),
            ),
            Some(TaskWorkspace::Worktree { base, from_remote }) => (
                WorkspaceMode::Worktree,
                base.clone(),
                *from_remote,
                String::new(),
            ),
            None => (WorkspaceMode::Worktree, default_base, true, String::new()),
        };
        let mut input = |label: &'static str, value: String| {
            cx.new(|cx| {
                InputState::new(w, cx)
                    .placeholder(label)
                    .default_value(value)
            })
        };
        let name = input(
            "e.g. Check for Sentry issues",
            task.map(ScheduledTask::label)
                .or_else(|| template.map(|t| t.0.to_owned()))
                .unwrap_or_default(),
        );
        let branch_search = input("Search refs...", String::new());
        let checkout = input("/path/to/checkout", checkout);
        let time = input("09:00", time);
        let date = input(
            if twenty_four {
                "YYYY-MM-DD HH:MM"
            } else {
                "mm/dd/yyyy, --:-- --"
            },
            date.format(if twenty_four {
                "%Y-%m-%d %H:%M"
            } else {
                "%m/%d/%Y, %I:%M %p"
            })
            .to_string(),
        );
        let minutes = input("15", minutes);
        let search = input("Search all threads...", String::new());
        for field in [&time, &date, &minutes, &name, &checkout] {
            let is_minutes = field == &minutes;
            cx.subscribe(field, move |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change)
                    && let Some(f) = &mut this.preferences.schedule
                    && (f.error.take().is_some() || is_minutes)
                {
                    cx.notify();
                }
            })
            .detach();
        }
        for filter in [&search, &branch_search] {
            cx.subscribe(filter, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change)
                    && let Some(f) = &mut this.preferences.schedule
                    && let Some((Field::Thread | Field::Base, cursor)) = &mut f.menu
                {
                    *cursor = 0;
                    f.choices.scroll_to_top_of_item(0);
                    cx.notify();
                }
            })
            .detach();
        }
        let prompt = cx.new(|cx| {
            TextareaState::new(w, cx)
                .submit_on_enter(false)
                .placeholder("What should the agent do each time this runs?")
                .default_value(
                    task.map(|t| api::readable_reviews(&t.prompt.text))
                        .or_else(|| template.map(|t| t.1.to_owned()))
                        .unwrap_or_default(),
                )
        });
        cx.subscribe(&prompt, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change)
                && let Some(f) = &mut this.preferences.schedule
                && f.error.take().is_some()
            {
                cx.notify();
            }
        })
        .detach();
        let owner = old.map_or_else(Id::new_v4, |v| v.0);
        self.preferences.schedule = Some(Editor {
            owner,
            thread: existing
                .filter(|(t, task)| !t.unsent && task.mode != TaskMode::NewThread)
                .map(|(t, _)| t.id),
            existing: task.map(|v| (v.id, v.revision)),
            project,
            mode: task.map_or(TaskMode::NewThread, |t| t.mode),
            workspace,
            base,
            branch_search,
            available: Vec::new(),
            current_branch: None,
            branch_request: None,
            from_remote,
            checkout,
            name,
            search,
            prompt,
            size: components::TextareaSize::new(72.),
            focus: keyboard::Controls::new(cx),
            files: task.map(|t| t.prompt.files.clone()).unwrap_or_default(),
            selection,
            model_anchor: Default::default(),
            chosen_model: task.is_some(),
            timing,
            time,
            clock: None,
            twenty_four,
            date,
            minutes,
            days,
            enabled: task.is_none_or(|t| t.next.is_some()),
            menu: None,
            scroll: ScrollHandle::new(),
            choices: ScrollHandle::new(),
            error: None,
            saving: None,
        });
        self.preferences.task_menu = None;
        self.preferences.dialog = Some(Dialog::Scheduled);
        let form = self.preferences.schedule.as_ref().unwrap();
        if form.existing.is_some() {
            form.scroll.scroll_to_item(1);
            form.name.update(cx, |input, cx| {
                input.focus(w, cx);
                let end = input.value().len();
                input.set_selected_range(end..end, cx);
            });
        } else {
            form.focus.select(Field::Machine).focus(w, cx);
        }
        self.load_scheduled_branches(cx);
    }

    fn load_scheduled_branches(&mut self, cx: &mut Context<Self>) {
        let Some(f) = &mut self.preferences.schedule else {
            return;
        };
        let Some(project) = f.project else {
            return;
        };
        if let Some(t) = self
            .state
            .threads
            .iter()
            .find(|t| t.project == Some(project))
        {
            f.branch_request = self
                .client
                .send(Request::Workspace(t.id, WorkspaceAction::Branches))
                .ok();
            return;
        }
        if self.client.remote {
            return;
        }
        let Some(path) = self
            .state
            .projects
            .iter()
            .find(|p| p.id == project)
            .map(|p| p.path.clone())
        else {
            return;
        };
        cx.spawn(async move |weak, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { list_local_branches(&path) })
                .await;
            if let Some((branches, current)) = result {
                let _ = weak.update(cx, |this, cx| {
                    if let Some(f) = this
                        .preferences
                        .schedule
                        .as_mut()
                        .filter(|f| f.project == Some(project))
                    {
                        if f.existing.is_none()
                            && f.base == "main"
                            && !branches.is_empty()
                            && !branches.contains(&f.base)
                        {
                            if let Some(branch) = current.as_ref().filter(|b| !b.is_empty()) {
                                f.base = branch.clone();
                            } else {
                                f.base = branches[0].clone();
                            }
                        }
                        f.available = branches;
                        f.current_branch = current;
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    fn save_schedule(&mut self, cx: &Context<Self>) {
        let Some(form) = self.preferences.schedule.as_ref() else {
            return;
        };
        if form.saving.is_some() {
            return;
        }
        let owner = form.thread.unwrap_or(form.owner);
        let result = form
            .definition(self.task_selection(form), cx)
            .and_then(|data| {
                if data.create_thread {
                    anyhow::ensure!(
                        self.picker_providers()
                            .iter()
                            .any(|p| p.name == data.prompt.selection.provider),
                        "Choose an available model before creating this task."
                    );
                }
                self.client
                    .send(Request::Task(owner, TaskAction::Save(Box::new(data))))
            });
        let form = self.preferences.schedule.as_mut().unwrap();
        form.menu = None;
        match result {
            Ok(serial) => {
                form.saving = Some(serial);
                form.error = None;
            }
            Err(err) => form.error = Some(err.to_string()),
        }
    }

    pub(in crate::ui) fn schedule_response(&mut self, serial: Option<u64>, event: &api::Event) {
        let Some(form) = self.preferences.schedule.as_mut() else {
            return;
        };
        if serial.is_some() && serial == form.branch_request {
            form.branch_request = None;
            if let api::Event::Workspace(_, WorkspaceResult::Branches(branches)) = event {
                form.available = branches.iter().map(|b| b.name.clone()).collect();
            }
            return;
        }
        if form.saving.is_none() {
            return;
        }
        if matches!(event, api::Event::Disconnected(_)) {
            form.error = Some("Disconnected. Check Scheduled tasks before trying again.".into());
            form.saving = None;
        } else if serial == form.saving {
            form.saving = None;
            if let api::Event::Error(err) = event {
                form.error = Some(err.clone());
            } else {
                self.preferences.schedule = None;
                if self.preferences.dialog == Some(Dialog::Scheduled) {
                    self.preferences.dialog = None;
                }
            }
        }
    }

    fn close_schedule(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self
            .preferences
            .schedule
            .as_ref()
            .is_none_or(|f| f.saving.is_none())
        {
            self.preferences.dialog = None;
            self.preferences.schedule = None;
            self.preferences
                .new_task
                .get()
                .unwrap_or(&self.focus)
                .focus(w, cx);
        }
    }
}

fn list_local_branches(path: &std::path::Path) -> Option<(Vec<String>, Option<String>)> {
    if !path.is_dir() {
        return None;
    }
    let git = |args: &[&str]| -> Option<String> {
        let output = std::process::Command::new("git")
            .current_dir(path)
            .args(args)
            .env_remove("G3_TOKEN")
            .env_remove("G3_READ_TOKEN")
            .stdin(std::process::Stdio::null())
            .output()
            .ok()?;
        output
            .status
            .success()
            .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
    };
    let refs = git(&[
        "for-each-ref",
        "--sort=-committerdate",
        "--format=%(refname)%00%(symref)",
        "refs/heads/",
        "refs/remotes/",
    ])?;
    let remotes = git(&["remote"]).unwrap_or_default();
    let current = git(&["branch", "--show-current"])
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty());
    let mut locals = Vec::new();
    let mut local_set = HashSet::new();
    let mut remote_entries = Vec::new();
    for line in refs.lines() {
        let Some((name, symref)) = line.split_once('\0') else {
            continue;
        };
        if !symref.is_empty() {
            continue;
        }
        if let Some(branch) = name.strip_prefix("refs/heads/") {
            local_set.insert(branch.to_owned());
            locals.push(branch.to_owned());
        } else if let Some(branch) = name.strip_prefix("refs/remotes/") {
            remote_entries.push(branch.to_owned());
        }
    }
    for name in remote_entries {
        let Some((remote, short)) = remotes
            .lines()
            .filter_map(|remote| Some((remote, name.strip_prefix(remote)?.strip_prefix('/')?)))
            .max_by_key(|(remote, _)| remote.len())
        else {
            continue;
        };
        if short == "HEAD"
            || local_set.contains(&name)
            || (remote == "origin" && local_set.contains(short))
        {
            continue;
        }
        locals.push(name);
    }
    Some((locals, current))
}
