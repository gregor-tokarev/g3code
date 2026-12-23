//! Workflows are trusted server-side programs. Enabling and changing definitions
//! are separate from ordinary preferences, as both can execute arbitrary code.
use super::*;
use anyhow::bail;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fs, io::Write, path::Path, sync::Weak, time::Duration};
mod agents;
mod runner;

const MAX_FILE: usize = 2_000_000;
const MAX_STATE: usize = 32 << 20;
type Shared = Weak<Mutex<Engine>>;

#[derive(Clone, Default, Serialize, Deserialize)]
struct Journal {
    runs: Vec<WorkflowRun>,
    store: BTreeMap<String, Value>,
    ticks: BTreeMap<String, i64>,
}

#[derive(Clone, Deserialize)]
struct Definition {
    name: String,
    version: u32,
    limit: Option<usize>,
    triggers: Vec<Value>,
    delays: Vec<i64>,
}

#[derive(Default)]
struct File {
    details: WorkflowFile,
    loaded: String,
    definitions: Vec<Definition>,
    stamp: String,
    ready: bool,
}

pub(super) struct State {
    directory: PathBuf,
    journal: PathBuf,
    durable: Journal,
    damaged: Option<String>,
    files: BTreeMap<String, File>,
    workers: HashMap<Id, Id>,
    checking: HashMap<String, Id>,
    last_scan: i64,
    problem: Option<String>,
    wake: Arc<tokio::sync::Notify>,
}

fn valid(file: &str) -> bool {
    !file.starts_with('.')
        && file.len() <= 255
        && file
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-._".contains(&c))
        && [".ts", ".mts", ".js", ".mjs"]
            .iter()
            .any(|ext| file.ends_with(ext))
}

pub(super) fn directory(root: &Path) -> PathBuf {
    std::env::var_os("G3_WORKFLOWS")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| root.join("workflows"))
}

fn write(path: &Path, bytes: &[u8], replace: bool) -> Result<()> {
    let mut temp = tempfile::NamedTempFile::new_in(path.parent().context("No parent folder")?)?;
    temp.write_all(bytes)?;
    temp.as_file().sync_all()?;
    if replace {
        temp.persist(path)?;
    } else {
        temp.persist_noclobber(path)?;
    }
    Ok(())
}

impl State {
    #[cfg(unix)]
    pub(crate) fn has_live_work(&self) -> bool {
        !self.workers.is_empty()
            || self.durable.runs.iter().any(|r| {
                matches!(r.status.as_str(), "queued" | "running") || r.open() && r.wake.is_some()
            })
            || self
                .files
                .values()
                .any(|f| f.definitions.iter().any(|d| !d.triggers.is_empty()))
    }

    pub(super) fn new(root: &Path) -> Self {
        let journal = root.join("workflow-runs.json");
        let mut durable = Journal::default();
        let mut damaged = None;
        if journal.exists() {
            match fs::read(&journal)
                .map_err(anyhow::Error::from)
                .and_then(|bytes| Ok(serde_json::from_slice::<Journal>(&bytes)?))
            {
                Ok(data) => durable = data,
                Err(e) => damaged = Some(format!("Cannot read workflow history: {e}")),
            }
        }
        Self {
            directory: directory(root),
            journal,
            durable,
            damaged,
            files: Default::default(),
            workers: Default::default(),
            checking: Default::default(),
            last_scan: 0,
            problem: None,
            wake: Arc::new(tokio::sync::Notify::new()),
        }
    }

    fn ensure_folder(&self) -> Result<()> {
        let mut dir = fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut dir, 0o700);
        dir.recursive(true).create(&self.directory)?;
        ensure!(
            self.directory.canonicalize()? == self.directory,
            "Use a real workflows folder, without symbolic links."
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let dir = self.directory.metadata()?;
            ensure!(
                dir.uid() == nix::unistd::Uid::effective().as_raw() && dir.mode() & 0o022 == 0,
                "Only the server owner can write to the workflows folder."
            );
        }
        Ok(())
    }

    fn read(&self, file: &str) -> Result<Option<String>> {
        ensure!(
            valid(file),
            "Use letters, digits, dashes, dots and underscores, ending with .ts, .mts, .js or .mjs."
        );
        self.ensure_folder()?;
        let path = self.directory.join(file);
        if !path.try_exists()? {
            return Ok(None);
        }
        let info = path.symlink_metadata()?;
        ensure!(
            info.is_file() && info.len() <= MAX_FILE as u64,
            "Expected a regular workflow file up to 2 MB."
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            ensure!(
                info.uid() == nix::unistd::Uid::effective().as_raw() && info.mode() & 0o022 == 0,
                "Only the server owner can write this workflow file."
            );
        }
        Ok(Some(fs::read_to_string(path)?))
    }

    fn change<T>(&mut self, f: impl FnOnce(&mut Journal) -> Result<T>) -> Result<T> {
        if let Some(e) = &self.damaged {
            bail!("{e}");
        }
        let mut data = self.durable.clone();
        let result = f(&mut data)?;
        let bytes = serde_json::to_vec(&data)?;
        ensure!(
            bytes.len() <= MAX_STATE,
            "Workflow history exceeds the 32 MiB limit."
        );
        write(&self.journal, &bytes, true)?;
        self.durable = data;
        Ok(result)
    }
    fn page(&self) -> Event {
        Event::Workflows(Box::new(WorkflowPage {
            path: self.directory.display().to_string(),
            files: self.files.values().map(|f| f.details.clone()).collect(),
            runs: self.durable.runs.iter().rev().cloned().collect(),
            problem: self.damaged.clone().or_else(|| self.problem.clone()),
        }))
    }
    fn lookup(&self, name: &str, version: Option<u32>) -> Option<(&File, &Definition)> {
        self.files
            .values()
            .flat_map(|file| file.definitions.iter().map(move |d| (file, d)))
            .filter(|(_, d)| d.name == name && version.is_none_or(|v| d.version == v))
            .max_by_key(|(_, d)| d.version)
    }
    fn start(&mut self, workflow: String, key: String, payload: Value) -> Result<Value> {
        ensure!(!key.is_empty(), "Give the run a key.");
        if let Some(run) = self
            .durable
            .runs
            .iter()
            .find(|r| r.workflow == workflow && r.key == key)
        {
            return Ok(json!(run));
        }
        let version = self
            .lookup(&workflow, None)
            .with_context(|| format!("No loaded definition for {workflow}. Check Definitions."))?
            .1
            .version;
        let id = Id::new_v4();
        let run = WorkflowRun {
            id,
            title: format!("{workflow} {key}"),
            workflow,
            version,
            key,
            payload,
            started: now(),
            updated: now(),
            status: "queued".into(),
            ..Default::default()
        };
        self.change(|data| {
            let result = json!(run);
            data.runs.push(run);
            Ok(result)
        })
    }

    fn scan(&mut self, inner: &Shared) -> Result<bool> {
        self.ensure_folder()?;
        let files = fs::read_dir(&self.directory)?
            .filter_map(Result::ok)
            .filter_map(|f| f.file_name().into_string().ok())
            .filter(|file| valid(file))
            .collect::<std::collections::BTreeSet<_>>();
        let before = self.files.len();
        self.files.retain(|name, _| files.contains(name));
        self.checking.retain(|name, _| files.contains(name));
        let mut changed = before != self.files.len();
        let mut helpers = Sha256::new();
        for item in ignore::WalkBuilder::new(&self.directory)
            .max_depth(Some(8))
            .git_ignore(false)
            .build()
            .filter_map(Result::ok)
            .filter(|i| i.depth() > 1 && i.file_type().is_some_and(|t| t.is_file()))
            .take(4096)
        {
            if let Ok(metadata) = item.metadata() {
                helpers.update(format!(
                    "{}{:?}",
                    item.path().display(),
                    metadata.modified()
                ));
            }
        }
        let helpers = helpers.finalize();
        for name in files {
            let source = self.read(&name);
            let file = self.files.entry(name.clone()).or_default();
            file.details.file = name.clone();
            let source = match source {
                Ok(Some(s)) => s,
                Ok(None) => continue,
                Err(e) => {
                    let error = Some(e.to_string());
                    changed |= file.details.error != error;
                    file.details.error = error;
                    file.stamp.clear();
                    continue;
                }
            };
            let revision = format!("{:x}", Sha256::digest(source.as_bytes()));
            let stamp = format!("{revision}{helpers:x}");
            if file.stamp == stamp {
                continue;
            }
            file.details.revision = revision;
            file.stamp = stamp;
            file.ready = false;
            changed = true;
            let id = Id::new_v4();
            self.checking.insert(name.clone(), id);
            runner::launch(inner.clone(), id, self.directory.join(name), source, None);
        }
        Ok(changed)
    }
}

impl Journal {
    fn run(&mut self, id: Id) -> Result<&mut WorkflowRun> {
        self.runs
            .iter_mut()
            .find(|r| r.id == id)
            .context("No such workflow run")
    }
    fn signal(&mut self, id: Id, wait: &str, value: Option<Value>) -> Result<()> {
        let run = self.run(id)?;
        ensure!(run.status == "waiting", "This run is no longer waiting.");
        let step = run
            .steps
            .last_mut()
            .filter(|s| !s.done && s.name == wait && matches!(s.kind.as_str(), "ask" | "wait"))
            .context("This question is no longer open.")?;
        if step.kind == "ask"
            && let Some(answer) = &value
        {
            let choice = answer["choice"]
                .as_str()
                .context("An answer needs a choice")?;
            let option = step.info["choices"]
                .as_array()
                .and_then(|items| items.iter().find(|c| c["value"] == choice))
                .context("That choice is no longer available.")?;
            ensure!(
                !option["requireReason"].as_bool().unwrap_or(false)
                    || answer["reason"]
                        .as_str()
                        .is_some_and(|r| !r.trim().is_empty()),
                "Add a reason for this choice."
            );
        }
        step.withdrawn = value.is_none();
        step.value = value.unwrap_or_default();
        if step.kind == "ask" && !step.withdrawn {
            step.value["answeredAt"] = json!(chrono::Utc::now().to_rfc3339());
            step.value["answeredBy"] = json!("You");
        }
        step.done = true;
        step.ended = now();
        run.updated = now();
        run.status = "queued".into();
        run.wake = None;
        Ok(())
    }
}

impl Engine {
    pub(super) fn workflow(&mut self, action: WorkflowRequest) -> Result<Event> {
        use WorkflowRequest::*;
        if let Configure { enabled, keep } = action {
            ensure!(keep <= 10_000, "Use a number from 0 to 10000.");
            let mut options = self.state.options.clone();
            if enabled {
                self.workflows.ensure_folder()?;
            }
            options
                .preferences
                .insert("workflowsEnabled".into(), enabled.to_string());
            options
                .preferences
                .insert("workflowSkippedRunsKept".into(), keep.to_string());
            self.db.options(&options)?;
            self.state.options = options;
            self.emit(Event::Snapshot(self.state.clone()));
            if !enabled {
                self.stop_workflow_agents(None);
                self.workflows.workers.clear();
                self.workflows.checking.clear();
                self.workflows.files.clear();
            }
            self.workflows.last_scan = 0;
            self.workflows.wake.notify_one();
            return Ok(Event::Ok);
        }
        ensure!(
            self.state.options.workflows_enabled(),
            "Turn on Workflows in Settings → Labs on the server."
        );
        let state = &mut self.workflows;
        let result = match action {
            Configure { .. } => unreachable!(),
            List => {
                if state.last_scan == 0 {
                    state.wake.notify_one();
                }
                return Ok(state.page());
            }
            Read(file) => {
                let source = state.read(&file)?.context("This file no longer exists.")?;
                return Ok(Event::WorkflowFile { file, source });
            }
            Save {
                file,
                source,
                previous,
            } => {
                ensure!(
                    source.len() <= MAX_FILE,
                    "Workflow files may not exceed 2 MB."
                );
                ensure!(
                    state.read(&file)? == previous,
                    "This file changed on disk. Review the current version before saving."
                );
                write(
                    &state.directory.join(&file),
                    source.as_bytes(),
                    previous.is_some(),
                )?;
                state.last_scan = 0;
                Event::WorkflowFile { file, source }
            }
            Delete { file, previous } => {
                ensure!(
                    state.read(&file)?.as_ref() == Some(&previous),
                    "This file changed on disk. Reopen it before deleting."
                );
                fs::remove_file(state.directory.join(&file))?;
                state.files.remove(&file);
                state.checking.remove(&file);
                state.page()
            }
            Start {
                workflow,
                key,
                payload,
            } => Event::WorkflowResult(state.start(workflow, key, payload)?),
            Resume(id) => {
                state.change(|data| {
                    let run = data.run(id)?;
                    ensure!(run.status == "paused", "Only paused runs can resume.");
                    run.status = "queued".into();
                    run.wake = None;
                    run.reason.clear();
                    run.updated = now();
                    Ok(())
                })?;
                state.page()
            }
            Cancel(id, reason) => {
                state.change(|data| {
                    let run = data.run(id)?;
                    ensure!(run.open(), "This run has ended.");
                    run.status = "cancelled".into();
                    run.reason = reason;
                    run.updated = now();
                    run.wake = None;
                    Ok(())
                })?;
                state.workers.remove(&id);
                self.stop_workflow_agents(Some(id));
                self.workflows.page()
            }
            Signal { run, wait, value } => {
                state.change(|data| data.signal(run, &wait, value))?;
                state.page()
            }
            Store { key, value } => {
                if let Some(key) = key {
                    state.change(|data| {
                        if let Some(v) = value {
                            data.store.insert(key, v);
                        } else {
                            data.store.remove(&key);
                        }
                        Ok(())
                    })?;
                }
                return Ok(Event::WorkflowResult(json!(state.durable.store)));
            }
        };
        self.workflows.wake.notify_one();
        self.emit(Event::WorkflowChanged);
        Ok(result)
    }
}

pub(super) fn watch(inner: Shared) {
    tokio::spawn(async move {
        let (wake, mut delay) = {
            let Some(server) = inner.upgrade() else { return };
            let engine = server.lock().unwrap();
            let delay = if engine.state.options.workflows_enabled() {
                Duration::from_millis(350)
            } else {
                Duration::from_secs(30)
            };
            (engine.workflows.wake.clone(), delay)
        };
        loop {
            tokio::select! {
                _ = tokio::time::sleep(delay) => {}
                _ = wake.notified() => {}
            }
            let Some(server) = inner.upgrade() else { break };
            let mut engine = server.lock().unwrap();
            if !engine.state.options.workflows_enabled() {
                delay = Duration::from_secs(30);
                continue;
            }
            if !engine.scheduling {
                delay = Duration::from_secs(2);
                continue;
            }
            let old = engine.workflows.problem.take();
            match engine
                .workflow_agent_updates()
                .and_then(|agents| Ok(engine.workflows.pump(&inner)? || agents))
            {
                Ok(changed) => {
                    if changed || old.is_some() {
                        engine.emit(Event::WorkflowChanged);
                    }
                }
                Err(e) => {
                    engine.workflows.problem = Some(e.to_string());
                    if old != engine.workflows.problem {
                        engine.emit(Event::WorkflowChanged);
                    }
                }
            }
            let active = !engine.workflows.workers.is_empty()
                || !engine.workflows.checking.is_empty()
                || engine.workflows.durable.runs.iter().any(WorkflowRun::open);
            delay = if active {
                Duration::from_millis(350)
            } else {
                Duration::from_secs(30)
            };
        }
    });
}
impl State {
    fn pause(&mut self, id: Id, error: String) -> Result<()> {
        let delays = self
            .durable
            .runs
            .iter()
            .find(|r| r.id == id)
            .and_then(|r| self.lookup(&r.workflow, Some(r.version)))
            .map(|(_, def)| def.delays.clone())
            .unwrap_or_default();
        self.change(|data| {
            let run = data.run(id)?;
            run.status = "paused".into();
            run.reason = error;
            run.updated = now();
            run.wake = delays.get(run.attempts).map(|n| now().saturating_add(*n));
            run.attempts += 1;
            Ok(())
        })
    }
}

impl Engine {
    fn workflow_call(&mut self, id: Id, op: &str, msg: &Value) -> Result<Option<Value>> {
        if op == "claim" && msg["kind"] == "agent" {
            return self.workflow_agent(
                id,
                msg["name"].as_str().context("Missing agent step name")?,
                msg,
            );
        }
        let state = &mut self.workflows;
        let key = msg["key"].as_str().unwrap_or_default();
        let name = msg["name"].as_str().unwrap_or_default();
        let keep = self.state.options.workflow_keep();
        match op {
            "start" => {
                let started = state.start(
                    msg["workflow"].as_str().context("No workflow")?.into(),
                    key.into(),
                    msg["payload"].clone(),
                )?;
                state.wake.notify_one();
                return Ok(Some(started));
            }
            "get" => {
                return Ok(Some(
                    json!({"found":state.durable.store.contains_key(key),"value":state.durable.store.get(key)}),
                ));
            }
            "entries" => {
                let prefix = msg["prefix"].as_str().unwrap_or_default();
                return Ok(Some(Value::Array(
                    state
                        .durable
                        .store
                        .iter()
                        .filter(|(k, _)| k.starts_with(prefix))
                        .map(|(k, v)| json!({"key":k,"value":v}))
                        .collect(),
                )));
            }
            _ => {}
        }
        let result = state.change(|data| {
            match op {
                "set" | "remove" | "compare" => {
                    if op == "compare"
                        && json!({"found":data.store.contains_key(key),"value":data.store.get(key)})
                            != msg["row"]
                    {
                        return Ok(Some(Value::Bool(false)));
                    }
                    if let Some(v) = msg.get("value") {
                        data.store.insert(key.into(), v.clone());
                    } else {
                        data.store.remove(key);
                    }
                    return Ok(Some(Value::Bool(true)));
                }
                "signal" => {
                    data.signal(
                        serde_json::from_value(msg["run"].clone())?,
                        msg["wait"].as_str().context("Which wait?")?,
                        msg.get("value").cloned(),
                    )?;
                    return Ok(Some(json!("delivered")));
                }
                _ => {}
            }
            let run = data.run(id)?;
            run.updated = now();
            match op {
                "metadata" => {
                    if let Some(title) = msg["title"].as_str() {
                        run.title = title.chars().take(200).collect();
                    }
                    if let Some(tags) = msg.get("tags") {
                        run.tags = serde_json::from_value(tags.clone())?;
                    }
                    if let Some(subject) = msg.get("subject") {
                        run.subject = subject.clone();
                    }
                }
                "claim" => {
                    let kind = msg["kind"].as_str().context("Step needs a kind.")?;
                    if let Some(previous) = run.steps.iter().find(|s| s.name == name) {
                        ensure!(
                            kind == previous.kind,
                            "Step {name} changed its kind. Restore the original definition."
                        );
                        if previous.done {
                            return Ok(Some(json!(previous)));
                        }
                    } else {
                        run.steps.push(WorkflowStep {
                            name: name.into(),
                            kind: kind.into(),
                            started: now(),
                            info: msg["info"].clone(),
                            ..Default::default()
                        });
                    }
                    if matches!(kind, "ask" | "wait" | "sleep") {
                        run.status = "waiting".into();
                        run.wake = msg["timeout"]
                            .as_i64()
                            .map(|seconds| now().saturating_add(seconds));
                        return Ok(None);
                    }
                    ensure!(kind == "step", "Unsupported step {kind}.");
                    return Ok(Some(json!({"done":false})));
                }
                "checkpoint" => {
                    let step = run
                        .steps
                        .iter_mut()
                        .find(|s| s.name == name)
                        .context("Missing step.")?;
                    step.value = msg["value"].clone();
                    step.done = true;
                    step.ended = now();
                }
                "end" => {
                    let status = msg["status"].as_str().context("No outcome")?;
                    ensure!(
                        matches!(status, "stopped" | "skipped" | "completed"),
                        "Invalid outcome"
                    );
                    run.status = status.into();
                    run.reason = msg["reason"].as_str().unwrap_or_default().to_owned();
                    run.value = msg["value"].clone();
                    if status == "skipped" {
                        let workflow = run.workflow.clone();
                        let drops = data
                            .runs
                            .iter()
                            .rev()
                            .filter(|r| r.status == "skipped" && r.workflow == workflow)
                            .skip(keep)
                            .map(|r| r.id)
                            .collect::<std::collections::HashSet<_>>();
                        data.runs.retain(|r| !drops.contains(&r.id));
                    }
                    return Ok(None);
                }
                _ => bail!("Unknown operation {op}"),
            }
            Ok(Some(Value::Null))
        })?;
        if op == "signal" {
            state.wake.notify_one();
        }
        Ok(result)
    }
}
impl State {
    fn scheduled(&mut self) -> Result<()> {
        use chrono::{Datelike, TimeZone};
        let today = chrono::Local::now();
        let mut triggers = Vec::new();
        for file in self.files.values() {
            for d in &file.definitions {
                if self
                    .lookup(&d.name, None)
                    .is_some_and(|(_, latest)| latest.version != d.version)
                {
                    continue;
                }
                for (i, trigger) in d.triggers.iter().enumerate() {
                    triggers.push((
                        format!("{}:{}:{i}", d.name, d.version),
                        d.name.clone(),
                        trigger.clone(),
                    ));
                }
            }
        }
        for (key, name, trigger) in triggers {
            let last = self.durable.ticks.get(&key).copied();
            let fire = if let Some(interval) = trigger["interval"].as_i64().filter(|n| *n >= 60) {
                if let Some(last) = last {
                    if now() - last < interval {
                        continue;
                    }
                    Some(now())
                } else {
                    None
                }
            } else if let Some(time) = trigger["time"].as_str() {
                if let Some(days) = trigger["weekdays"].as_array()
                    && !days.contains(&json!(today.weekday().num_days_from_sunday()))
                {
                    continue;
                }
                let t = chrono::NaiveTime::parse_from_str(time, "%H:%M")?;
                let Some(local) = chrono::Local
                    .from_local_datetime(&today.date_naive().and_time(t))
                    .earliest()
                else {
                    continue;
                };
                let at = local.timestamp();
                if !(0..600).contains(&(now() - at)) || last.is_some_and(|n| n >= at) {
                    continue;
                }
                Some(at)
            } else {
                continue;
            };
            if let Some(at) = fire {
                let date =
                    chrono::DateTime::from_timestamp(at, 0).context("Invalid scheduled time")?;
                self.start(
                    name,
                    format!("{key}:{at}"),
                    json!({"scheduledAt":date.to_rfc3339()}),
                )?;
            }
            self.change(|data| {
                data.ticks.insert(key, now());
                Ok(())
            })?;
        }
        Ok(())
    }

    fn pump(&mut self, inner: &Shared) -> Result<bool> {
        if self.damaged.is_some() {
            return Ok(false);
        }
        let mut changed = false;
        if self.last_scan != now() {
            self.last_scan = now();
            changed = self.scan(inner)?;
            self.scheduled()?;
        }
        if self
            .durable
            .runs
            .iter()
            .any(|r| r.wake.is_some_and(|at| at <= now()))
        {
            self.change(|data| {
                for run in data
                    .runs
                    .iter_mut()
                    .filter(|r| r.wake.is_some_and(|at| at <= now()))
                {
                    if run.status == "waiting"
                        && let Some(step) = run.steps.last_mut()
                    {
                        step.done = true;
                        step.withdrawn = true;
                        step.ended = now();
                    }
                    run.wake = None;
                    run.status = "queued".into();
                    run.reason.clear();
                    run.updated = now();
                }
                Ok(())
            })?;
            changed = true;
        }
        let starts = self
            .durable
            .runs
            .iter()
            .filter(|r| {
                matches!(r.status.as_str(), "queued" | "running")
                    && !self.workers.contains_key(&r.id)
            })
            .map(|r| r.id)
            .collect::<Vec<_>>();
        for id in starts {
            if self.workers.len() >= 8 {
                break;
            }
            let Some(run) = self.durable.runs.iter().find(|r| r.id == id) else {
                continue;
            };
            let Some((file, definition)) = self.lookup(&run.workflow, Some(run.version)) else {
                if self.checking.is_empty() {
                    self.pause(
                        id,
                        format!(
                            "Restore {} version {} under Definitions.",
                            run.workflow, run.version
                        ),
                    )?;
                    changed = true;
                }
                continue;
            };
            if let Some(limit) = definition.limit
                && run.status == "queued"
                && self
                    .durable
                    .runs
                    .iter()
                    .filter(|r| {
                        r.workflow == run.workflow
                            && matches!(r.status.as_str(), "running" | "waiting")
                    })
                    .count()
                    >= limit.max(1)
            {
                continue;
            }
            let path = self.directory.join(&file.details.file);
            let source = file.loaded.clone();
            let run = self.change(|data| {
                let run = data.run(id)?;
                run.status = "running".into();
                run.reason.clear();
                run.updated = now();
                Ok(run.clone())
            })?;
            let token = Id::new_v4();
            self.workers.insert(id, token);
            runner::launch(inner.clone(), token, path, source, Some(run));
            changed = true;
        }
        Ok(changed)
    }
}
