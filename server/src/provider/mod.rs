mod acp;
mod activity;
mod claude;
mod codex;
#[cfg(unix)]
pub(crate) mod host;
mod orchestration;
mod pi;
mod suggestions;
use crate::protocol::*;
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::{
    process::Stdio,
    sync::{Arc, OnceLock},
};
pub(crate) use suggestions::{Pending, Sample};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines},
    process::{ChildStdin, ChildStdout, Command},
    sync::mpsc,
};
use tokio_util::sync::CancellationToken;

const PROVIDERS: &[(&str, &str, &str, &[&str])] = &[
    ("Claude", "claude", "claudeAgent", &[]),
    ("Codex", "codex", "codex", &["app-server", "--stdio"]),
    ("Antigravity", "agy", "antigravity", &["acp"]),
    ("OpenCode", "opencode", "opencode", &["acp"]),
    (
        "Kiro",
        "kiro-cli",
        "kiro",
        &["acp", "--agent-engine=v3", "--auth-method=cli"],
    ),
    ("fx", "fx", "fx", &["acp"]),
    ("Pi", "pi", "pi", &["--mode", "rpc"]),
];

fn bundled_providers() -> &'static [Provider] {
    static BUNDLED: OnceLock<Vec<Provider>> = OnceLock::new();
    BUNDLED.get_or_init(|| {
        // The bundled catalog is derived from T3's provider/model-manifest.json.
        // Include only options the local adapters can actually send.
        #[derive(serde::Deserialize)]
        struct Model {
            id: String,
            label: Option<String>,
            efforts: Option<Vec<String>>,
            default_effort: Option<String>,
        }
        let mut models: std::collections::BTreeMap<String, Vec<Model>> =
            serde_json::from_str(include_str!("models.json")).expect("model manifest");
        PROVIDERS
            .iter()
            .map(|&(name, executable, key, args)| {
                let mut provider = Provider {
                    unconfigured: false,
                    health: Default::default(),
                    arguments: args.iter().map(|v| v.to_string()).collect(),
                    custom: false,
                    driver: None,
                    auth_method: None,
                    name: name.into(),
                    executable: executable.into(),
                    installed: false,
                    ready: false,
                    version: None,
                    efforts: Default::default(),
                    default_efforts: Default::default(),
                    model_labels: Default::default(),
                    controls: Default::default(),
                    effort_descriptions: Default::default(),
                    models: vec![],
                };
                for model in models.remove(key).unwrap_or_default() {
                    if let Some(label) = model.label {
                        provider.model_labels.insert(model.id.clone(), label);
                    }
                    if let Some(levels) = model.efforts {
                        provider.efforts.insert(model.id.clone(), levels);
                    }
                    if let Some(level) = model.default_effort {
                        provider.default_efforts.insert(model.id.clone(), level);
                    }
                    provider.models.push(model.id);
                }
                provider
            })
            .collect()
    })
}

fn assemble_providers(mut custom: Vec<Provider>) -> Vec<Provider> {
    let mut providers = bundled_providers().to_vec();
    // Additional instances inherit the bundled catalog, never the live cache
    // of the account that happened to be active when they were created.
    for instance in &mut custom {
        instance.unconfigured = false;
        if let Some(driver) = instance.driver.as_ref()
            && let Some(base) = providers.iter().find(|p| p.name == *driver)
        {
            instance.models.clone_from(&base.models);
            instance.efforts.clone_from(&base.efforts);
            instance.default_efforts.clone_from(&base.default_efforts);
            instance.model_labels.clone_from(&base.model_labels);
            instance.controls.clear();
            instance.effort_descriptions.clear();
            instance.ready = false;
            instance.version = None;
            instance.health = Default::default();
        }
    }
    providers.extend(custom);
    providers
}

pub fn discover(custom: Vec<Provider>, db: &crate::store::Store) -> Result<Vec<Provider>> {
    let mut providers = assemble_providers(custom);
    for p in &mut providers {
        let runtime = Runtime::load(db, p)?;
        p.unconfigured = !p.custom && !runtime.private;
        p.installed = which::which(&runtime.executable).is_ok();
        if p.installed && p.driver_name() == "Codex" {
            load_codex_catalog(p, &runtime);
        }
    }
    Ok(providers)
}

mod health;
mod runtime;
pub(super) use health::{check_provider, codex_skills};
pub(crate) use runtime::Runtime;

/// Codex prints "codex-cli X.Y.Z", Claude prints "X.Y.Z (Claude Code)".
/// Keep only a numeric release string; never expose arbitrary CLI output.
pub(super) async fn installed_version(runtime: &Runtime) -> Option<String> {
    let output = tokio::time::timeout(
        std::time::Duration::from_secs(4),
        Command::new(&runtime.executable)
            .envs(&runtime.env)
            .arg("--version")
            .env_remove("G3_TOKEN")
            .env_remove("G3_READ_TOKEN")
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .output(),
    )
    .await
    .ok()?
    .ok()?;
    if !output.status.success() {
        return None;
    }
    std::str::from_utf8(&output.stdout)
        .ok()?
        .split_whitespace()
        .find(|s| s.split('.').count() == 3 && s.split('.').all(|n| n.parse::<u32>().is_ok()))
        .map(str::to_owned)
}

// Use only the public model and reasoning metadata. The CLI refreshes this
// cache on its own schedule. Missing caches fall back to the bundled manifest.
pub(super) fn load_codex_catalog(provider: &mut Provider, runtime: &Runtime) -> bool {
    use std::path::PathBuf;
    let Some(home) = runtime
        .env
        .get("CODEX_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("CODEX_HOME").map(PathBuf::from))
        .or_else(|| {
            runtime
                .env
                .get("HOME")
                .map(PathBuf::from)
                .or_else(dirs::home_dir)
                .map(|p| p.join(".codex"))
        })
    else {
        return false;
    };
    let path = home.join("models_cache.json");
    if !path
        .metadata()
        .is_ok_and(|m| m.is_file() && m.len() < 16 * 1024 * 1024)
    {
        return false;
    }
    #[derive(serde::Deserialize)]
    struct Catalog {
        models: Vec<CodexModel>,
    }
    let Some(catalog) = std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Catalog>(&bytes).ok())
    else {
        return false;
    };
    apply_codex_models(provider, catalog.models)
}

// The on-disk cache and app-server list use different spellings for the
// same public metadata. Never retain the full CLI response in a snapshot.
#[derive(serde::Deserialize)]
struct CodexModel {
    #[serde(alias = "model")]
    slug: String,
    visibility: Option<String>,
    #[serde(default)]
    hidden: bool,
    #[serde(alias = "displayName")]
    display_name: Option<String>,
    #[serde(alias = "defaultReasoningEffort")]
    default_reasoning_level: Option<String>,
    #[serde(alias = "additionalSpeedTiers")]
    additional_speed_tiers: Option<Vec<String>>,
    #[serde(alias = "serviceTiers")]
    service_tiers: Option<Vec<Tier>>,
    #[serde(alias = "defaultServiceTier")]
    default_service_tier: Option<String>,
    #[serde(alias = "availableAccessPrograms")]
    available_access_programs: Option<Access>,
    #[serde(default)]
    #[serde(alias = "supportedReasoningEfforts")]
    supported_reasoning_levels: Vec<Reasoning>,
}
#[derive(serde::Deserialize)]
struct Tier {
    id: String,
    description: Option<String>,
}
#[derive(serde::Deserialize)]
struct Access {
    cyber: Option<Vec<String>>,
}
#[derive(serde::Deserialize)]
struct Reasoning {
    #[serde(alias = "reasoningEffort")]
    effort: String,
    description: Option<String>,
}

fn apply_codex_models(provider: &mut Provider, catalog: Vec<CodexModel>) -> bool {
    let mut models = std::collections::HashSet::new();
    let mut entries = catalog
        .into_iter()
        .filter(|m| {
            !m.hidden
                && m.visibility.as_deref().is_none_or(|v| v == "list")
                && !m.slug.is_empty()
                && m.slug != "default"
                && models.insert(m.slug.clone())
        })
        .peekable();
    if entries.peek().is_none() {
        return false;
    }
    provider.models.clear();
    provider.controls.clear();
    provider.model_labels.clear();
    provider.default_efforts.clear();
    provider.efforts.clear();
    provider.effort_descriptions.clear();
    for model in entries {
        if model.service_tiers.is_some()
            || model.additional_speed_tiers.is_some()
            || model.available_access_programs.is_some()
        {
            let fast_description = model
                .service_tiers
                .as_ref()
                .and_then(|list| {
                    list.iter()
                        .find(|tier| matches!(tier.id.as_str(), "priority" | "fast"))
                })
                .and_then(|tier| tier.description.clone());
            let tiers = model
                .service_tiers
                .filter(|list| !list.is_empty())
                .map(|list| list.into_iter().map(|t| t.id).collect::<Vec<_>>())
                .or(model.additional_speed_tiers)
                .unwrap_or_default();
            let standard_access = model
                .available_access_programs
                .and_then(|a| a.cyber)
                .is_some_and(|programs| programs.iter().any(|v| v == "standard"));
            provider.controls.insert(
                model.slug.clone(),
                ModelControls {
                    fast_description,
                    priority: tiers.iter().any(|t| t == "priority"),
                    fast_default: model.default_service_tier.is_some_and(|id| {
                        matches!(id.as_str(), "fast" | "priority") && tiers.contains(&id)
                    }),
                    fast: tiers
                        .iter()
                        .any(|t| matches!(t.as_str(), "fast" | "priority")),
                    ultrafast: tiers.iter().any(|t| t == "ultrafast"),
                    standard_access,
                },
            );
        }
        if model.slug == "gpt-6-astra" {
            provider
                .default_efforts
                .insert(model.slug.clone(), "medium".into());
        } else if let Some(level) = model.default_reasoning_level {
            provider.default_efforts.insert(model.slug.clone(), level);
        }
        if let Some(label) = model.display_name.filter(|label| !label.trim().is_empty()) {
            provider.model_labels.insert(model.slug.clone(), label);
        }
        let descriptions = model
            .supported_reasoning_levels
            .iter()
            .filter_map(|r| Some((r.effort.clone(), r.description.clone()?)))
            .collect();
        provider
            .effort_descriptions
            .insert(model.slug.clone(), descriptions);
        provider.efforts.insert(
            model.slug.clone(),
            model
                .supported_reasoning_levels
                .into_iter()
                .map(|o| o.effort)
                .collect(),
        );
        provider.models.push(model.slug);
    }
    true
}

pub enum Update {
    Orchestration {
        name: String,
        arguments: Value,
        reply: tokio::sync::oneshot::Sender<Result<Value, String>>,
    },
    Baseline(tokio::sync::oneshot::Sender<()>),
    Checkpoint(crate::checkpoints::Patch),
    NativePoint(&'static str, crate::handoff::Point),
    PreparedTask(crate::schedule::PreparedTask),
    Title(Id, Result<String>),
    CreatedPull(Id, std::path::PathBuf, Box<LinkedPull>),
    UsageLimit(Option<i64>),
    UsageBlocked,
    Session(String),
    ExtensionStatus {
        key: String,
        text: String,
    },
    CodexSession(String, tokio::sync::oneshot::Sender<()>),
    Steered(Result<()>),
    ForgetSession,
    PromptCacheExpiry(i64),
    Html(Box<HtmlRender>),
    Part(
        String,
        Role,
        String,
        bool,
        Option<Box<str>>,
        Option<ActivityStatus>,
    ),
    AgentTasks(Vec<AgentTask>),
    Goal(Option<Box<ThreadGoal>>),
    Usage {
        usage: Usage,
        cost_usd: Option<f64>,
        context_window: Option<ContextWindow>,
    },
    Question(Question),
    QuestionExpired(Id),
    Done(Result<()>, Option<Box<Sample>>),
    Background(bool),
    RetryBackground,
    ClaimFollowup(tokio::sync::oneshot::Sender<bool>),
    Parked(Box<Parked>),
    BackgroundStopped,
    RetryFinish,
    Suggestion(Id, Option<String>),
}

pub struct Reply {
    pub id: Id,
    pub text: String,
    pub files: usize,
    pub literal: bool,
}
pub type Replies = mpsc::Sender<Reply>;
pub struct PendingSteer {
    pub text: String,
    pub queued: Option<Id>,
    pub reply: tokio::sync::oneshot::Sender<Result<Event>>,
}

pub struct Run {
    pub baseline: Arc<OnceLock<Arc<crate::checkpoints::Snapshot>>>,
    pub limit_reset: Option<i64>,
    pub blocked: bool,
    pub id: Id,
    pub answers: Replies,
    pub task: tokio::task::JoinHandle<()>,
    pub stop: CancellationToken,
    pub finished: CancellationToken,
    pub checkpoint: Option<crate::checkpoints::Patch>,
    pub native_point: Option<(&'static str, crate::handoff::Point)>,
    pub ending: Option<Ending>,
    pub pending: Option<Question>,
    pub steer: Option<mpsc::Sender<String>>,
    pub steering: Option<PendingSteer>,
    pub pause_queue: bool,
    /// Stop pauses only messages that were already queued at that instant.
    pub paused: std::collections::HashSet<Id>,
    pub replied: bool,
    pub queued: Arc<tokio::sync::Notify>,
    pub dispatching: Option<Id>,
    pub parked: Option<Box<Parked>>,
}

impl Run {
    pub fn followup(&self, thread: &Thread) -> Option<Id> {
        if !thread.background_only
            || !self.replied
            || self.stop.is_cancelled()
            || self.ending.is_some()
        {
            return None;
        }
        thread
            .queue
            .iter()
            .find(|p| !self.paused.contains(&p.id))
            .filter(|p| p.selection == thread.selection)
            .map(|p| p.id)
    }
}

pub struct Ending {
    pub notice: Option<Message>,
    pub resume: bool,
    pub reset: Option<i64>,
    pub attempts: u32,
}

pub fn start(
    provider: (Provider, Runtime),
    thread: Thread,
    prompt: Prompt,
    fallback: Option<String>,
    events: mpsc::Sender<(Id, Update)>,
    data_dir: std::path::PathBuf,
    parked: Option<Box<Parked>>,
) -> Run {
    // Each run has one pending question. Reserve its reply slot before
    // committing the answer so the provider cannot run ahead of storage.
    let (answers, replies) = mpsc::channel(1);
    let id = prompt.id;
    let (steer, steering) = mpsc::channel(1);
    let steer = (provider.0.driver_name() == "Codex").then_some(steer);
    let baseline = Arc::new(OnceLock::new());
    let live = baseline.clone();
    let stop = CancellationToken::new();
    let cancel = stop.clone();
    let queued = Arc::new(tokio::sync::Notify::new());
    let wake = queued.clone();
    let task = tokio::spawn(async move {
        // A status command by itself doesn't edit files. An inherited
        // background command can still write during or after that request.
        let before = match ProviderCommand::for_driver(
            provider.0.driver_name(),
            &prompt.text,
            &prompt.files,
        ) {
            Some(
                ProviderCommand::Compact
                | ProviderCommand::Clear
                | ProviderCommand::Show
                | ProviderCommand::Pause
                | ProviderCommand::Feedback(_),
            ) if parked.is_none() => {
                // A known no-op still covers this turn in a longer rewind.
                if let Ok(cwd) = tokio::fs::canonicalize(&thread.cwd).await {
                    let patch = crate::checkpoints::Patch {
                        branch: crate::workspace::linked_checkout(&cwd).map(|(_, branch)| branch),
                        cwd,
                        ..Default::default()
                    };
                    let _ = events.send((id, Update::Checkpoint(patch))).await;
                }
                None
            }
            _ => tokio::select! {
                _ = cancel.cancelled() => None,
                snapshot = crate::checkpoints::capture(&thread.cwd, &data_dir) => snapshot,
            },
        };
        if let Some(snapshot) = &before {
            let _ = live.set(snapshot.clone());
            // Persist before launching the provider so a server restart can
            // finalize an interrupted turn just like an explicit Stop.
            let (ready, wait) = tokio::sync::oneshot::channel();
            if events.send((id, Update::Baseline(ready))).await.is_err() {
                return;
            }
            if wait.await.is_err() {
                let status = Err(anyhow::anyhow!(
                    "Could not save the workspace before starting the agent."
                ));
                let _ = events.send((id, Update::Done(status, None))).await;
                return;
            }
        }
        let result = execute(
            provider,
            thread,
            prompt,
            fallback,
            TurnChannels {
                replies,
                steering,
                events: events.clone(),
                cancel,
                wake,
            },
            parked,
            before.as_ref(),
        )
        .await;
        if let Some(before) = before
            && let Some(patch) = before.finish().await
        {
            let _ = events.send((id, Update::Checkpoint(patch))).await;
        }
        let (status, sample) = match result {
            Ok(sample) => (Ok(()), sample),
            Err(error) => (Err(error), None),
        };
        let _ = events.send((id, Update::Done(status, sample))).await;
    });
    Run {
        baseline,
        id,
        blocked: false,
        limit_reset: None,
        answers,
        task,
        stop,
        finished: CancellationToken::new(),
        checkpoint: None,
        native_point: None,
        ending: None,
        pending: None,
        steer,
        steering: None,
        pause_queue: false,
        paused: Default::default(),
        replied: false,
        queued,
        dispatching: None,
        parked: None,
    }
}

struct Session {
    fork: Option<crate::handoff::Point>,
    tools: crate::gateway::Session,
    codex_open: bool,
    completed_turn: Option<(String, String)>,
    interrupt: Option<Value>,
    allow_suggestion: bool,
    run_id: Id,
    thread: Thread,
    prompt: Prompt,
    fallback: Option<String>,
    input: ChildStdin,
    lines: Lines<BufReader<ChildStdout>>,
    process: GracefulChild,
    replies: mpsc::Receiver<Reply>,
    events: mpsc::Sender<(Id, Update)>,
}

/// Each prompt gets fresh permissions, answer routing and a checkpoint.
/// Codex keeps its initial MCP connections until the process exits.
pub(crate) struct Parked {
    process: GracefulChild,
    input: ChildStdin,
    lines: Lines<BufReader<ChildStdout>>,
    background: claude::Tasks,
    codex: Option<CodexProcess>,
    errors: tokio::task::JoinHandle<String>,
    selection: Selection,
    program: std::path::PathBuf,
    args: Vec<String>,
    runtime: Runtime,
}

struct CodexProcess {
    terminals: codex::Terminals,
    tools: crate::gateway::Session,
    bridge: Option<orchestration::Bridge>,
}

#[derive(Default)]
struct GracefulChild {
    child: Option<tokio::process::Child>,
    graceful: bool,
    #[cfg(unix)]
    _lease: Option<std::io::PipeWriter>,
    #[cfg(unix)]
    descendants: crate::resources::Descendants,
}

impl Drop for GracefulChild {
    fn drop(&mut self) {
        let Some(mut child) = self.child.take() else {
            return;
        };
        // Runtime shutdown can drop a task in the middle of a graceful
        // interrupt. Keep the original descendant identities until reaped.
        #[cfg(unix)]
        if let Some(pid) = child.id() {
            use nix::sys::signal::Signal;
            self.descendants.capture(pid);
            self.descendants.signal(Signal::SIGKILL);
            signal_group(pid, Signal::SIGKILL);
        }
        let _ = child.start_kill();
    }
}

#[cfg(unix)]
fn signal_group(pid: u32, signal: nix::sys::signal::Signal) {
    if let Ok(id) = i32::try_from(pid)
        && id > 1
    {
        let _ = nix::sys::signal::killpg(nix::unistd::Pid::from_raw(id), signal);
    }
}

impl Session {
    async fn stop(&mut self) {
        use std::time::Duration;
        let Some(pid) = self.process.child.as_ref().and_then(|c| c.id()) else {
            return;
        };
        #[cfg(unix)]
        self.process.descendants.capture(pid);
        if let Some(frame) = self.interrupt.take()
            && matches!(
                tokio::time::timeout(Duration::from_millis(200), self.send(frame)).await,
                Ok(Ok(()))
            )
        {
            // Give the adapter a chance to cancel remote work and flush its
            // session. A blocked or unresponsive adapter cannot block Stop.
            tokio::time::sleep(Duration::from_millis(350)).await;
        }
        #[cfg(unix)]
        {
            use nix::sys::signal::Signal;
            let tree = &mut self.process.descendants;
            // The process group leader is still ours and unreaped throughout.
            tree.capture(pid);
            tree.signal(Signal::SIGTERM);
            signal_group(pid, Signal::SIGTERM);
            let grace = if self.process.graceful { 1500 } else { 350 };
            tokio::time::sleep(Duration::from_millis(grace)).await;
            tree.capture(pid);
            tree.signal(Signal::SIGKILL);
            signal_group(pid, Signal::SIGKILL);
        }
        if let Some(mut child) = self.process.child.take() {
            let _ = child.kill().await;
        }
    }
}

fn copy_environment(base: &std::process::Command, cmd: &mut Command) {
    cmd.current_dir(base.get_current_dir().expect("provider working directory"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (name, value) in base.get_envs() {
        if let Some(value) = value {
            cmd.env(name, value);
        } else {
            cmd.env_remove(name);
        }
    }
}

struct TurnChannels {
    replies: mpsc::Receiver<Reply>,
    steering: mpsc::Receiver<String>,
    events: mpsc::Sender<(Id, Update)>,
    cancel: CancellationToken,
    wake: Arc<tokio::sync::Notify>,
}

async fn execute(
    provider: (Provider, Runtime),
    thread: Thread,
    prompt: Prompt,
    fallback: Option<String>,
    channels: TurnChannels,
    mut parked: Option<Box<Parked>>,
    before: Option<&Arc<crate::checkpoints::Snapshot>>,
) -> Result<Option<Box<Sample>>> {
    let TurnChannels {
        replies,
        steering,
        events,
        cancel,
        wake,
    } = channels;
    if cancel.is_cancelled() {
        return Ok(None);
    }
    let selection = &prompt.selection;
    let (provider, mut runtime) = provider;
    let driver = provider.driver_name().to_owned();
    let name = driver.as_str();
    let exe = runtime.executable.as_str();
    let args = provider.arguments;
    let program = which::which(exe).context("Agent executable no longer available")?;
    let restart = parked.as_ref().is_some_and(|old| {
        let compatible = match (&old.codex, name) {
            (None, "Claude") => true,
            (Some(cx), "Codex") => cx.tools.current(&runtime.gateway),
            _ => false,
        };
        !compatible
            || old.selection != *selection
            || old.program != program
            || old.args != args
            || old.runtime.arguments != runtime.arguments
            || old.runtime.env != runtime.env
            || old.runtime.compact != runtime.compact
    });
    if restart {
        drop(parked.take());
        let _ = events.send((prompt.id, Update::BackgroundStopped)).await;
    }
    let mut command = Command::new(&program);
    crate::workspace::clear_checkout_env(&mut command);
    command.envs(&runtime.env);
    command
        .env_remove("G3_TOKEN")
        .env_remove("G3_READ_TOKEN")
        .args(&args)
        .current_dir(&thread.cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(name != "Pi");
    if name != "Pi" {
        command.args(&runtime.arguments);
    }
    for var in [
        "CODEX_THREAD_ID",
        "CODEX_SESSION_ID",
        "CODEX_TOOL_CALL_ID",
        "G3CODE_THREAD_ID",
        "T3CODE_THREAD_ID",
        "CLAUDECODE",
        "CLAUDE_CODE_ENTRYPOINT",
    ] {
        command.env_remove(var);
    }
    let (mut tools, bridge, mut terminals) = if let Some(cx) =
        parked.as_mut().and_then(|p| p.codex.take())
    {
        runtime.gateway = None;
        (cx.tools, cx.bridge, cx.terminals)
    } else {
        let mut tools = crate::gateway::Session::open(runtime.gateway.take()).await?;
        let bridge = if thread.delegation.is_none() {
            match orchestration::serve(&mut tools).await {
                Ok(bridge) => Some(bridge),
                Err(_) => {
                    // A disabled loopback listener should not prevent ordinary chat.
                    let warning = Update::Part(
                        "subagent-setup".into(),
                        Role::Activity,
                        "Subagents unavailable. Could not open the local tool connection.".into(),
                        false,
                        None,
                        Some(ActivityStatus::Notification),
                    );
                    let _ = events.send((prompt.id, warning)).await;
                    None
                }
            }
        } else {
            None
        };
        (tools, bridge, codex::Terminals::default())
    };
    let mut lease = bridge
        .as_ref()
        .map(|b| b.grant(&prompt, events.clone(), name == "Codex"));
    let mut pi_launch = None;
    if name == "Claude" && parked.is_none() {
        tools.claude(&mut command)?;
        // Preserve explicit system prompt overrides in custom launch arguments.
        if let Some(instructions) = orchestration::instructions(&tools, &thread)
            && !command
                .as_std()
                .get_args()
                .any(|arg| arg.to_string_lossy().starts_with("--append-system-prompt"))
        {
            command.args(["--append-system-prompt", &instructions]);
        }
        claude::configure(&mut command, &thread, selection, runtime.compact);
        if runtime.suggest {
            command.args(["--prompt-suggestions", "true"]);
        }
    } else if name == "Pi" {
        pi_launch = Some(pi::configure(
            &mut command,
            &thread,
            selection,
            &runtime.arguments,
        )?);
        command.args(&runtime.arguments);
    }
    if cancel.is_cancelled() {
        return Ok(None);
    }
    let secret = bridge.as_ref().map(|b| b.secret.clone());
    let reused = parked.is_some();
    let fork = runtime.fork.take();
    #[cfg(unix)]
    let claude_config = tools.claude_config_path();
    let start = |cmd: &mut Command| -> Result<_> {
        #[cfg(unix)]
        let (mut child, lease) = host::spawn(cmd, claude_config.as_deref())?;
        #[cfg(not(unix))]
        let mut child = cmd.spawn().with_context(|| {
            format!(
                "Cannot start {}. Check installation and workspace.",
                program.display()
            )
        })?;
        let stderr = child.stderr.take().unwrap();
        let secret = secret.clone();
        let errors = tokio::spawn(async move {
            let mut lines = BufReader::new(stderr).lines();
            let mut last = String::new();
            while let Ok(Some(line)) = lines.next_line().await {
                if !line.is_empty() && secret.as_ref().is_none_or(|s| !line.contains(s)) {
                    last = line.chars().take(1024).collect();
                }
            }
            last
        });
        let input = child.stdin.take().unwrap();
        let lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let process = GracefulChild {
            child: Some(child),
            graceful: name == "Pi",
            #[cfg(unix)]
            _lease: Some(lease),
            #[cfg(unix)]
            descendants: Default::default(),
        };
        Ok((process, input, lines, errors, claude::Tasks::default()))
    };
    let (process, input, lines, mut errors, mut background) = if let Some(old) = parked {
        (
            old.process,
            old.input,
            old.lines,
            old.errors,
            old.background,
        )
    } else if name == "Claude"
        && let Some(point) = fork
    {
        start(&mut claude::fork_command(&command, point))?
    } else {
        start(&mut command)?
    };
    let mut session = Session {
        fork,
        tools,
        codex_open: false,
        completed_turn: None,
        interrupt: match name {
            "Claude" => Some(
                json!({"type":"control_request","request_id":Id::new_v4(),"request":{"subtype":"interrupt"}}),
            ),
            "Pi" => Some(json!({"type":"abort","id":"g3-stop"})),
            _ => None,
        },
        allow_suggestion: runtime.suggest,
        run_id: prompt.id,
        thread,
        prompt,
        fallback,
        replies,
        events,
        input,
        lines,
        process,
    };
    if runtime.shortened {
        session.notice(crate::handoff::SHORTENED).await?;
    }
    if restart {
        session
            .notice("Background work stopped because the agent or tool settings changed.")
            .await?;
    }
    let drive = async {
        match name {
            "Codex" => {
                let controls = provider.controls.get(&session.prompt.selection.model);
                codex::run(&mut session, steering, controls, &mut terminals).await?;
                drop(lease.take());
                terminals
                    .finish(&mut session, runtime.unattended, before, &wake)
                    .await
            }
            "Claude" => loop {
                match claude::run(
                    &mut session,
                    &runtime,
                    &mut background,
                    wake.clone(),
                    reused,
                    before,
                )
                .await?
                {
                    claude::Outcome::Finished => break Ok(()),
                    claude::Outcome::MissingFork => {
                        session.stop().await;
                        session.use_transcript().await?;
                        (
                            session.process,
                            session.input,
                            session.lines,
                            errors,
                            background,
                        ) = start(&mut command)?;
                        session.interrupt = Some(
                            json!({"type":"control_request","request_id":Id::new_v4(),"request":{"subtype":"interrupt"}}),
                        );
                    }
                }
            },
            "Pi" => {
                let forgot = pi_launch.as_ref().is_some_and(|l| l.forgot_session);
                pi::run(&mut session, forgot, runtime.pi_command.take()).await
            }
            _ => acp::run(&mut session, provider.auth_method.as_deref()).await,
        }
    };
    let result = tokio::select! {
        biased;
        _ = cancel.cancelled() => {
            drop(lease.take());
            session.stop().await;
            return Ok(None);
        }
        outcome = drive => outcome,
    };
    drop(lease);
    if result.is_ok() && !background.handoff && !background.is_empty() {
        // A scheduled task, workflow or delegated child has no user to
        // manage an indefinite server after its reply has been delivered.
        session.stop().await;
        session.emit(Update::BackgroundStopped).await?;
        session
            .notice("Background commands stopped when this automated run finished.")
            .await?;
        return Ok(None);
    }
    if result.is_ok() && (background.handoff || terminals.handoff) {
        let id = session.run_id;
        let parked = Parked {
            process: session.process,
            input: session.input,
            lines: session.lines,
            selection: session.prompt.selection,
            program,
            args,
            runtime,
            errors,
            background,
            codex: terminals.handoff.then_some(CodexProcess {
                terminals,
                tools: session.tools,
                bridge,
            }),
        };
        let _ = session
            .events
            .send((id, Update::Parked(Box::new(parked))))
            .await;
        return Ok(None);
    }
    if session.allow_suggestion
        && result.is_ok()
        && (name == "Claude" || session.completed_turn.is_some())
    {
        return Ok(Some(Box::new(Sample::new(session))));
    }
    let opening_codex = name == "Codex" && !session.codex_open;
    // Preserve the exit code for an adapter which failed before the opening
    // handshake. All other failed turns need the same cleanup as Stop.
    if result.is_err() && !opening_codex {
        session.stop().await;
    }
    let mut child = std::mem::take(&mut session.process);
    drop(session);
    let exit = if let Some(wait) = child.child.as_mut() {
        match tokio::time::timeout(
            std::time::Duration::from_millis(if name == "Pi" { 1000 } else { 500 }),
            wait.wait(),
        )
        .await
        {
            Ok(Ok(status)) => status.code(),
            Ok(Err(_)) => None,
            Err(_) => None,
        }
    } else {
        None
    };
    drop(child);
    drop(pi_launch);
    if let Err(e) = result {
        if e.to_string() == "Turn interrupted" {
            return Err(e);
        }
        if opening_codex
            && e.downcast_ref::<std::io::Error>().is_some_and(|error| {
                matches!(
                    error.kind(),
                    std::io::ErrorKind::UnexpectedEof | std::io::ErrorKind::BrokenPipe
                )
            })
            && let Some(code) = exit
        {
            // The provider may print account details or secrets on stderr.
            // Keep the actual exit status in history instead of that text.
            bail!(
                "The provider session could not be opened: the provider process exited with code {code}. Check the server logs for the provider's output, then retry the turn."
            );
        }
        if !runtime.private
            && !reused
            && let Ok(Ok(last)) =
                tokio::time::timeout(std::time::Duration::from_millis(100), errors).await
            && !last.is_empty()
        {
            return Err(e.context(format!("{name}: {last}")));
        }
        return Err(e);
    }
    Ok(None)
}

// Only successful tool completions may attach a PR. A URL quoted by the
// assistant, or printed by another command in a shell pipeline, is not a link.
fn pull_creations(command: &str) -> usize {
    let Some(args) = shlex::split(command.trim()) else {
        return 0;
    };
    let script = match args.as_slice() {
        [shell, option, script]
            if matches!(shell.rsplit('/').next(), Some("sh" | "zsh" | "bash"))
                && matches!(option.as_str(), "-lc" | "-c") =>
        {
            script.as_str()
        }
        _ => command,
    };
    // Split only real shell separators. A quoted multiline body can contain
    // arbitrary examples, including 'gh pr create' and command separators.
    let mut quote = None;
    let mut escaped = false;
    let mut start = 0;
    let mut count = 0;
    for (i, c) in script
        .char_indices()
        .chain(std::iter::once((script.len(), '\n')))
    {
        if escaped {
            escaped = false;
            continue;
        }
        if c == '\\' && quote != Some('\'') {
            escaped = true;
            continue;
        }
        if let Some(q) = quote {
            if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '\'' | '"' | '`' => quote = Some(c),
            ';' | '|' | '&' | '\n' => {
                let part = &script[start..i];
                start = i + 1;
                let Some(words) = shlex::split(part) else {
                    return 0;
                };
                let mut words = words
                    .iter()
                    .map(String::as_str)
                    .skip_while(|w| w.contains('=') || *w == "env");
                if words.next().and_then(|s| s.rsplit('/').next()) == Some("gh")
                    && words.next() == Some("pr")
                {
                    match words.next() {
                        Some("create") if !words.any(|w| w.starts_with("--dry-run")) => count += 1,
                        Some("view" | "list" | "status" | "create") => return 0,
                        _ => {}
                    }
                } else if part.contains("/pull/") || part.contains("<<") {
                    return 0;
                }
            }
            _ => {}
        }
    }
    count
}

impl Session {
    async fn record_point(&self, driver: &'static str, session: &str, through: &str) -> Result<()> {
        if let (Ok(session), Ok(through)) = (session.parse(), through.parse()) {
            self.emit(Update::NativePoint(
                driver,
                crate::handoff::Point { session, through },
            ))
            .await?;
        }
        Ok(())
    }

    async fn use_transcript(&mut self) -> Result<()> {
        self.fork = None;
        self.prompt.text = self
            .fallback
            .take()
            .context("No transcript is available at this point")?;
        self.notice(crate::handoff::SHORTENED).await
    }

    async fn set_goal(&mut self, next: Option<Box<ThreadGoal>>) -> Result<()> {
        if next != self.thread.goal {
            self.emit(Update::Goal(next.clone())).await?;
            self.thread.goal = next;
        }
        Ok(())
    }

    async fn created_pulls(&self, command: &str, output: &str) {
        let count = pull_creations(command);
        if count == 0 {
            return;
        }
        let mut links = std::collections::BTreeMap::new();
        for url in output.lines().map(str::trim) {
            if let Ok((repo, n)) = LinkedPull::reference(url, None)
                && url == format!("https://github.com/{repo}/pull/{n}")
            {
                links.insert(url.to_ascii_lowercase(), LinkedPull::pending(&repo, n));
                if links.len() > count {
                    return;
                }
            }
        }
        for pull in links.into_values() {
            let _ = self
                .emit(Update::CreatedPull(
                    self.thread.id,
                    self.thread.cwd.clone(),
                    Box::new(pull),
                ))
                .await;
        }
    }
    fn previous(&self) -> Option<&str> {
        self.thread
            .sessions
            .get(&self.prompt.selection.provider)
            .map(String::as_str)
    }
    fn text(&self) -> String {
        let mut text = self.prompt.text.clone();
        for path in &self.prompt.files {
            let kind = if path.is_dir() { "folder" } else { "file" };
            text.push_str(&format!("\nAttached {kind}: {}", path.display()));
        }
        if self.prompt.selection.plan
            && !matches!(self.prompt.selection.provider.as_str(), "Claude" | "Codex")
        {
            text.insert_str(
                0,
                "Create a plan only. Do not modify any files or run mutating commands.\n\n",
            );
        }
        text
    }
    async fn send(&mut self, value: Value) -> Result<()> {
        let mut bytes = serde_json::to_vec(&value)?;
        bytes.push(b'\n');
        self.input.write_all(&bytes).await?;
        self.input.flush().await?;
        Ok(())
    }
    async fn call(&mut self, id: u64, method: &str, params: Value) -> Result<()> {
        self.send(json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}))
            .await
    }
    async fn next(&mut self) -> Result<Value> {
        let value = self.read_frame().await?;
        Self::check_frame(value)
    }
    async fn read_frame(&mut self) -> Result<Value> {
        Self::read_json(&mut self.lines).await
    }
    async fn read_json(lines: &mut Lines<BufReader<ChildStdout>>) -> Result<Value> {
        let line = lines.next_line().await?.ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "Agent exited before finishing the turn",
            )
        })?;
        serde_json::from_str(&line).context("Invalid agent response")
    }
    fn check_frame(value: Value) -> Result<Value> {
        if !value["error"].is_null() {
            bail!(
                "{}",
                value["error"]["message"]
                    .as_str()
                    .unwrap_or("Provider request failed")
            );
        }
        Ok(value)
    }
    async fn emit(&self, event: Update) -> Result<()> {
        self.events
            .send((self.run_id, event))
            .await
            .map_err(|_| anyhow::anyhow!("Server closed"))
    }
    // A wake can be stale if the user edited or removed the prompt. Only
    // leave the live stream once the engine has reserved a real follow-up.
    async fn claim_followup(&self) -> Result<bool> {
        let (reply, claimed) = tokio::sync::oneshot::channel();
        self.emit(Update::ClaimFollowup(reply)).await?;
        claimed
            .await
            .context("The turn ended before the next message could be sent")
    }
    async fn part(&self, key: &str, role: Role, text: &str, append: bool) -> Result<()> {
        if !text.is_empty() {
            let status = matches!(role, Role::Activity).then_some(ActivityStatus::Notification);
            self.emit(Update::Part(
                key.into(),
                role,
                text.into(),
                append,
                None,
                status,
            ))
            .await?;
        }
        Ok(())
    }
    async fn tool(
        &self,
        key: &str,
        status: ActivityStatus,
        text: &str,
        approval: Option<Box<str>>,
    ) -> Result<()> {
        let key = if key.is_empty() {
            Id::new_v4().to_string()
        } else {
            format!("tool:{key}")
        };
        self.emit(Update::Part(
            key,
            Role::Activity,
            format!("{}{text}", status.prefix()),
            false,
            approval,
            Some(status),
        ))
        .await
    }
    async fn activity(&self, text: &str) -> Result<()> {
        self.part(&Id::new_v4().to_string(), Role::Activity, text, false)
            .await
    }
    // Context loss and access decisions must stay visible even when the
    // desktop folds completed work or hides tool activity.
    async fn notice(&self, text: &str) -> Result<()> {
        self.part(&Id::new_v4().to_string(), Role::Notice, text, false)
            .await
    }
    async fn ask(&mut self, prompt: String, choices: Vec<String>) -> Result<String> {
        self.ask_with(prompt, choices, QuestionInput::Choice)
            .await
            .map(|reply| reply.text)
    }

    async fn ask_options(&mut self, question: &Value, remaining: &mut usize) -> Result<String> {
        let prompt = question["question"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Choose an answer.")
            .to_owned();
        let (choices, descriptions) = question["options"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|option| {
                let label = option["label"].as_str().filter(|l| !l.trim().is_empty())?;
                Some((label.to_owned(), s(&option["description"]).to_owned()))
            })
            .unzip();
        let input = if question["isSecret"] == true {
            QuestionInput::Private
        } else {
            QuestionInput::Text(QuestionForm {
                remaining: *remaining,
                descriptions,
                multiple: question["multiSelect"] == true,
                header: s(&question["header"]).to_owned(),
                ..Default::default()
            })
        };
        let reply = self.ask_with(prompt, choices, input).await?;
        *remaining = remaining.saturating_sub(reply.files);
        Ok(reply.text)
    }

    async fn ask_with(
        &mut self,
        prompt: String,
        choices: Vec<String>,
        input: QuestionInput,
    ) -> Result<Reply> {
        let id = Id::new_v4();
        self.emit(Update::Question(Question {
            deadline: None,
            turn: self.run_id,
            id,
            thread: self.thread.id,
            prompt,
            literal_text: matches!(input, QuestionInput::Private) && !choices.is_empty(),
            choices,
            input: Some(input),
        }))
        .await?;
        // While a form or approval is open the adapter is not reading stdout.
        // Watch the child directly so a crash cannot leave a phantom request.
        // Both waits are cancel safe. Keep unread protocol frames in order.
        let child = self
            .process
            .child
            .as_mut()
            .context("No active provider process")?;
        loop {
            let reply = tokio::select! {
                biased;
                status = child.wait() => {
                    self.replies.close();
                    let status = status.context("Could not wait for the provider")?;
                    bail!("The provider exited while waiting for an answer ({status}). Retry the turn.");
                }
                reply = self.replies.recv() => reply.context("Question cancelled")?,
            };
            if reply.id == id {
                return Ok(reply);
            }
        }
    }
}

fn s(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}
fn n(v: &Value) -> u64 {
    v.as_u64().unwrap_or(0)
}
