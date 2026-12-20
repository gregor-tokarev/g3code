//! Best-effort product analytics. Only construct events here, from counts and closed labels.
use crate::*;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::VecDeque,
    path::Path,
    time::{Duration, Instant},
};

fn telemetry_enabled() -> bool {
    let flag = |key| std::env::var_os(key).map(|s| s.to_string_lossy().trim().to_ascii_lowercase());
    if flag("DO_NOT_TRACK")
        .is_some_and(|v| !matches!(v.as_str(), "" | "0" | "off" | "no" | "false" | "n"))
    {
        return false;
    }
    let mut explicit = false;
    for key in [
        "G3_TELEMETRY_ENABLED",
        "G3CODE_TELEMETRY_ENABLED",
        "T3CODE_TELEMETRY_ENABLED",
    ] {
        if let Some(value) = flag(key) {
            if !matches!(value.as_str(), "1" | "yes" | "on" | "true" | "y") {
                return false;
            }
            explicit = true;
        }
    }
    explicit
        || ![
            "CI",
            "GITHUB_ACTIONS",
            "GITLAB_CI",
            "CIRCLECI",
            "TRAVIS",
            "BUILDKITE",
            "JENKINS_URL",
            "TEAMCITY_VERSION",
            "TF_BUILD",
            "BITBUCKET_BUILD_NUMBER",
            "CODEBUILD_BUILD_ID",
            "DRONE",
            "APPVEYOR",
        ]
        .iter()
        .any(|k| flag(k).is_some_and(|v| !matches!(v.as_str(), "" | "false" | "0")))
}

fn identity(root: &Path) -> Option<String> {
    let path = root.join("anonymous-id");
    let id = match std::fs::read_to_string(&path) {
        Ok(raw) => Id::parse_str(raw.trim()).ok()?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            use std::io::Write;
            let id = Id::new_v4();
            let mut file = std::fs::File::create_new(path).ok()?;
            writeln!(file, "{id}").ok()?;
            id
        }
        _ => return None,
    };
    Some(format!("{:x}", Sha256::digest(id.as_bytes())))
}

#[derive(Clone, Default)]
pub(crate) struct Analytics(Option<Arc<Delivery>>);
struct Delivery {
    id: String,
    common: Value,
    // None after a connected client opts out. Drop queued events too.
    queue: Mutex<Option<VecDeque<Value>>>,
    sending: tokio::sync::Mutex<()>,
    devices: Mutex<std::collections::HashSet<[u8; 32]>>,
    client: reqwest::Client,
}

const VERSION: &str = env!("CARGO_PKG_VERSION");
const TOKEN: Option<&str> = option_env!("G3_POSTHOG_PROJECT_TOKEN");
const HOST: Option<&str> = option_env!("G3_POSTHOG_HOST");

impl Analytics {
    pub fn start(root: &Path, state: &Snapshot, desktop: bool) -> Self {
        if !telemetry_enabled() || TOKEN.is_none_or(str::is_empty) || HOST.is_none_or(str::is_empty)
        {
            return Self::default();
        }
        let Some(id) = identity(root) else {
            return Self::default();
        };
        let Ok(client) = reqwest::Client::builder()
            .timeout(Duration::from_secs(10))
            .redirect_policy(reqwest::redirect::Policy::none())
            .build()
        else {
            return Self::default();
        };
        let (platform, os) = match std::env::consts::OS {
            "macos" => ("darwin", "macOS"),
            "windows" => ("win32", "Windows"),
            "linux" => ("linux", "Linux"),
            "android" => ("android", "Android"),
            _ => ("other", "other"),
        };
        let arch = match std::env::consts::ARCH {
            "x86_64" => "x64",
            "aarch64" => "arm64",
            a => a,
        };
        let mut common = json!({
            "$process_person_profile":false,"$geoip_disable":true,"$ip":null,
            "installId":id,"platform":platform,"arch":arch,"serverOs":os,"serverArch":arch,
            "serverMode":if desktop {"desktop"} else {"web"},
            "clientType":if desktop {"desktop-app"} else {"cli-web-client"},
            "serverAppVersion":VERSION,"t3CodeVersion":VERSION,
            "telemetryChannel":if cfg!(debug_assertions) {"dev"} else {"stable"}
        });
        if let Ok(name) = std::env::var("WSL_DISTRO_NAME")
            && !name.trim().is_empty()
        {
            let name = name.trim().to_ascii_lowercase();
            let family = [
                "Ubuntu",
                "Debian",
                "Kali",
                "openSUSE",
                "SUSE",
                "OracleLinux",
                "AlmaLinux",
                "RockyLinux",
                "Fedora",
                "Arch",
                "Alpine",
                "NixOS",
                "Pengwin",
                "docker-desktop",
            ]
            .into_iter()
            .find(|f| name.starts_with(&f.to_ascii_lowercase()))
            .unwrap_or("other");
            common["wsl"] = json!(family);
            common["serverWslDistro"] = json!(family);
        }
        let delivery = Arc::new(Delivery {
            id,
            common,
            client,
            devices: Default::default(),
            queue: Mutex::new(Some(VecDeque::new())),
            sending: Default::default(),
        });
        let weak = Arc::downgrade(&delivery);
        tokio::spawn(async move {
            let mut delay = 10;
            loop {
                tokio::time::sleep(Duration::from_secs(delay)).await;
                let Some(delivery) = weak.upgrade() else {
                    break;
                };
                delay = if delivery.flush().await {
                    10
                } else {
                    (delay * 2).min(300)
                };
            }
        });
        let this = Self(Some(delivery));
        this.record(
            "server.boot.heartbeat",
            json!({"projectCount":state.projects.len(),"threadCount":state.threads.len()}),
        );
        this
    }

    pub fn opt_out(&self) {
        if let Some(d) = &self.0 {
            *d.queue.lock().unwrap() = None;
        }
    }

    pub async fn flush(&self) {
        if let Some(d) = &self.0 {
            let _ = tokio::time::timeout(Duration::from_secs(1), d.flush()).await;
        }
    }

    fn record(&self, name: &'static str, mut fields: Value) {
        let Some(d) = &self.0 else { return };
        let mut guard = d.queue.lock().unwrap();
        let Some(queue) = guard.as_mut() else { return };
        if queue.len() >= 1000 {
            queue.pop_front();
        }
        fields.as_object_mut().unwrap().retain(|_, v| !v.is_null());
        fields
            .as_object_mut()
            .unwrap()
            .extend(d.common.as_object().unwrap().clone());
        queue.push_back(json!({"uuid":Id::new_v4(),"event":name,"distinct_id":d.id,
            "timestamp":chrono::Utc::now(),"properties":fields}));
    }
}

impl Delivery {
    async fn flush(&self) -> bool {
        let _lock = self.sending.lock().await;
        loop {
            let batch: Vec<_> = {
                let mut guard = self.queue.lock().unwrap();
                let Some(queue) = guard.as_mut() else {
                    return true;
                };
                let n = queue.len().min(20);
                if n == 0 {
                    return true;
                }
                queue.drain(..n).collect()
            };
            let result = self
                .client
                .post(format!("{}/batch/", HOST.unwrap()))
                .json(&json!({"api_key":TOKEN,"batch":batch}))
                .send()
                .await;
            if result.is_ok_and(|r| {
                r.status().is_success() || matches!(r.status().as_u16(), 400 | 401 | 413)
            }) {
                continue;
            }
            if let Some(queue) = self.queue.lock().unwrap().as_mut() {
                for event in batch.into_iter().rev().take(1000 - queue.len()) {
                    queue.push_front(event);
                }
            }
            return false;
        }
    }
}

fn permission(p: &Permission) -> &'static str {
    match p {
        Permission::Supervised => "approval-required",
        Permission::AcceptEdits => "auto-accept-edits",
        Permission::Auto => "auto",
        Permission::FullAccess => "full-access",
    }
}
fn interaction(s: &Selection) -> &'static str {
    if s.plan { "plan" } else { "default" }
}

fn dimensions(state: &Snapshot, s: &Selection) -> (&'static str, Option<String>) {
    let driver = state
        .providers
        .iter()
        .find(|p| p.name == s.provider)
        .map(Provider::driver_name);
    let provider = match driver {
        Some("Codex") => "codex",
        Some("Claude") => "claudeAgent",
        Some("Pi") => "pi",
        Some("Antigravity") => "antigravity",
        Some("OpenCode") => "opencode",
        Some("Kiro") => "kiro",
        Some("fx") => "fx",
        Some(_) => "acp",
        None => "unknown",
    };
    let model = (!s.model.is_empty()).then(|| {
        let leaf = s.model.rsplit('/').next().unwrap_or_default();
        provider::bundled_providers()
            .iter()
            .flat_map(|p| &p.models)
            .find(|m| *m == &s.model || m.as_str() == leaf)
            .cloned()
            .unwrap_or_else(|| format!("custom:{provider}"))
    });
    (provider, model)
}

pub(crate) struct Turn {
    started: Instant,
    fields: Value,
    segment_started: Option<Instant>,
    segment: Counters,
    total: Counters,
    turns: u64,
    missing: bool,
}

#[derive(Default)]
struct Counters {
    usage: Option<Usage>,
    reasoning: Option<u64>,
}

impl Counters {
    fn add(&mut self, usage: Usage, reasoning: Option<u64>) {
        self.usage.get_or_insert_default().accumulate(usage);
        if let Some(n) = reasoning {
            self.reasoning = Some(self.reasoning.unwrap_or_default().saturating_add(n));
        }
    }

    fn write(&self, fields: &mut Value, complete: bool) {
        fields["usageStatus"] = json!(if self.usage.is_none() {
            "unavailable"
        } else if complete {
            "complete"
        } else {
            "partial"
        });
        if let Some(u) = self.usage {
            // Codex includes cache reads in input. Claude and Pi report them separately.
            let input = if fields["provider"] == "codex" {
                u.input
            } else {
                u.input
                    .saturating_add(u.cached)
                    .saturating_add(u.cache_write)
            };
            fields["inputTokens"] = json!(input);
            fields["outputTokens"] = json!(u.output);
            fields["cachedInputTokens"] = json!(u.cached.min(input));
            fields["cacheCreationTokens"] = json!(u.cache_write);
            fields["reasoningTokens"] = json!(self.reasoning.map(|n| n.min(u.output)));
        }
    }
}

impl Turn {
    pub fn continuation(&mut self) {
        self.segment_started = Some(Instant::now());
    }
    pub fn usage(&mut self, usage: Usage, reasoning: Option<u64>) {
        self.segment.add(usage, reasoning);
    }

    fn new(state: &Snapshot, thread: &Thread, prompt: &Prompt, automatic: bool) -> Self {
        let s = &prompt.selection;
        let (provider, model) = dimensions(state, s);
        let subagent = thread
            .delegation
            .as_ref()
            .is_some_and(|d| d.turn == prompt.id);
        let scheduled = thread.tasks.iter().any(|task| task.prompt.id == prompt.id);
        let effort = match s.effort.as_str() {
            "none" | "minimal" | "low" | "medium" | "high" | "xhigh" | "max" | "ultrathink"
            | "ultracode" | "brutal" => Some(&s.effort),
            _ => None,
        };
        let agent = prompt.agent_origin || subagent;
        let fields = json!({
            "reportVersion":2,"provider":provider,"model":model,"effort":effort,
            "runtimeMode":permission(&s.permission),"interactionMode":interaction(s),
            "serviceTier":if s.ultrafast {"ultrafast"} else if s.fast {"fast"} else {"standard"},
            "scheduled":scheduled,"subagent":subagent,"createdBy":if automatic {"system"} else if agent {"agent"} else {"user"},
            "creationSource":if scheduled || automatic {"server"} else if agent {"mcp"} else {"web"},
        });
        Self {
            started: Instant::now(),
            fields,
            segment_started: Some(Instant::now()),
            segment: Default::default(),
            total: Default::default(),
            missing: false,
            turns: 0,
        }
    }
}

impl Analytics {
    pub fn enabled(&self) -> bool {
        self.0
            .as_ref()
            .is_some_and(|d| d.queue.lock().unwrap().is_some())
    }
    pub fn turn(
        &self,
        state: &Snapshot,
        thread: &Thread,
        prompt: &Prompt,
        automatic: bool,
    ) -> Option<Turn> {
        self.enabled()
            .then(|| Turn::new(state, thread, prompt, automatic))
    }
    // Codex can finish a turn and wait for a goal continuation. During the wait
    // there is no open segment to count again if the run ends or is stopped.
    pub fn segment_finished(&self, turn: &mut Turn, status: &'static str) {
        let Some(started) = turn.segment_started.take() else {
            return;
        };
        let segment = std::mem::take(&mut turn.segment);
        let mut fields = turn.fields.clone();
        segment.write(&mut fields, status == "completed");
        fields["terminalStatus"] = json!(status);
        fields["durationMs"] = json!(started.elapsed().as_millis());
        fields["usageReported"] = json!(segment.usage.is_some());
        fields["usageScope"] = json!("main_agent");
        fields["segment"] = json!(if turn.turns == 0 {
            "initial"
        } else {
            "continuation"
        });
        if fields["subagent"] == true {
            fields["childKind"] = json!("t3");
        }
        self.record("provider.turn.completed", fields);
        turn.turns += 1;
        if let Some(u) = segment.usage {
            turn.total.add(u, segment.reasoning);
        } else {
            turn.missing = true;
        }
    }

    pub fn finished(&self, mut turn: Turn, status: &'static str) {
        self.segment_finished(&mut turn, status);
        let mut fields = turn.fields;
        turn.total
            .write(&mut fields, !turn.missing && status == "completed");
        fields["terminalStatus"] = json!(status);
        fields["durationMs"] = json!(turn.started.elapsed().as_millis());
        fields["requestKind"] = json!(if fields["scheduled"] == true {
            "scheduled"
        } else if fields["subagent"] == true {
            "t3_child"
        } else {
            fields["createdBy"].as_str().unwrap_or("unknown")
        });
        fields["lifecycleObserved"] = json!(true);
        fields["providerTurns"] = json!(turn.turns);
        fields["continuations"] = json!(turn.turns.saturating_sub(1));
        fields["steeringRestarts"] = json!(0);
        self.record("provider.request.completed", fields);
    }

    pub fn delegated(&self, state: &Snapshot, t: &Thread) {
        // A linked child is also mirrored by its parent server. Only the parent owns the task.
        if t.parent.is_none() {
            return;
        }
        let Some(task) = &t.delegation else { return };
        let (caller, caller_model) = state
            .threads
            .iter()
            .find(|p| Some(p.id) == t.parent)
            .map(|p| dimensions(state, &p.selection))
            .unwrap_or(("unknown", None));
        let (target, model) = dimensions(state, &task.selection);
        self.record(
            "mcp.delegated_task.finished",
            json!({
                "status":task.status,"callerProvider":caller,"callerModel":caller_model,
                "targetProvider":target,"targetModel":model,
                "crossProvider":(caller!="unknown" && target!="unknown").then_some(caller!=target),
                "durationSeconds":task.completed_at.map(|end|(end-task.started_at).max(0))
            }),
        );
    }
}

#[derive(Default, Clone, Copy, serde::Serialize, serde::Deserialize)]
pub enum Surface {
    #[default]
    Desktop,
    Cli,
}

#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
pub struct ClientInfo {
    surface: Surface,
    os: ClientOs,
    version: [u16; 3],
    ssh: bool,
    device: Option<[u8; 32]>,
    do_not_track: bool,
}
#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
enum ClientOs {
    Linux,
    Windows,
    #[serde(rename = "macOS")]
    Mac,
    Other,
}

impl ClientInfo {
    pub fn new(desktop: bool, ssh: bool, root: Option<&Path>) -> Self {
        let do_not_track = !telemetry_enabled();
        Self {
            surface: if desktop {
                Surface::Desktop
            } else {
                Surface::Cli
            },
            os: match std::env::consts::OS {
                "linux" => ClientOs::Linux,
                "macos" => ClientOs::Mac,
                "windows" => ClientOs::Windows,
                _ => ClientOs::Other,
            },
            version: [
                env!("CARGO_PKG_VERSION_MAJOR").parse().unwrap(),
                env!("CARGO_PKG_VERSION_MINOR").parse().unwrap(),
                env!("CARGO_PKG_VERSION_PATCH").parse().unwrap(),
            ],
            ssh,
            do_not_track,
            device: if desktop && !do_not_track {
                root.and_then(identity)
                    .map(|id| Sha256::digest(format!("device:{id}")).into())
            } else {
                None
            },
        }
    }
}

impl Analytics {
    pub fn client(&self, info: ClientInfo) {
        if info.do_not_track {
            self.opt_out();
            return;
        }
        if let (Some(d), Some(device)) = (&self.0, info.device) {
            let mut seen = d.devices.lock().unwrap();
            if seen.len() < 1000 && seen.insert(device) {
                self.record("install.owner_observed",json!({"ownerSource":"device","ownerId":format!("{:x}",Sha256::digest(device)),"observedBy":"client"}));
            }
        }
    }
    pub fn command(&self, req: &Request, i: ClientInfo) -> Vec<(&'static str, Value)> {
        if !self.enabled() {
            return vec![];
        }
        let surface = match i.surface {
            Surface::Cli => "cli",
            Surface::Desktop => "desktop",
        };
        let origin = || {
            let mut fields = json!({"surface":surface});

            let [a, b, c] = i.version;
            let version = format!("{a}.{b}.{c}");
            fields["appVersion"] = json!(version);
            fields["clientAppVersion"] = json!(version);
            fields["clientOs"] = json!(i.os);
            fields["clientDeviceType"] = json!("desktop");
            fields["connectionMethod"] = json!(if i.ssh { "ssh" } else { "direct" });
            fields
        };
        let mut events = vec![];
        let mut feature = |name: &'static str, variant: Option<&'static str>| {
            events.push((
                "feature.used",
                json!({"surface":surface,"feature":name,"variant":variant}),
            ));
        };
        match req {
            Request::New {
                project,
                planned_worktree,
                checkout_from,
                ..
            } => {
                let mut fields = origin();
                fields["workspaceStrategy"] = json!(if planned_worktree.is_some() {
                    "worktree"
                } else if checkout_from.is_some() {
                    "existing_worktree"
                } else if project.is_none() {
                    "scratch"
                } else {
                    "root"
                });
                events.push(("client.thread.started", fields));
            }
            Request::Send(..)
            | Request::Steer(..)
            | Request::SubmitDraft(..)
            | Request::SubmitInWorktree(..)
            | Request::Redirect(..) => {
                if matches!(req, Request::SubmitInWorktree(..)) {
                    feature("worktree.create", None);
                }
                events.push(("client.turn.requested", origin()));
            }
            Request::Edit(_, edit) => match edit {
                Edit::Rewind(_) | Edit::RewindWithFiles { .. } => feature(
                    "checkpoint.rollback",
                    Some(
                        if matches!(
                            edit,
                            Edit::RewindWithFiles {
                                rollback_files: true,
                                ..
                            }
                        ) {
                            "with_files"
                        } else {
                            "conversation_only"
                        },
                    ),
                ),
                Edit::Organize(section, _) | Edit::Place { section, .. } => match section {
                    Section::Archived => feature("thread.archive", None),
                    Section::Snoozed => feature("thread.snooze", None),
                    Section::Pinned => feature("thread.pin", None),
                    Section::Settled => feature("thread.settle", None),
                    _ => (),
                },
                Edit::UpdateQueued { .. } => feature("queue.edit", None),
                _ => (),
            },
            Request::Fork(..) => feature("thread.fork", None),
            Request::Interrupt(..) => feature("run.interrupt", None),
            Request::SteerQueued(..) => feature("queue.steer", None),
            Request::Terminal(_, _, TerminalAction::Open { .. }) => feature("terminal.open", None),
            Request::Task(_, TaskAction::Create(..) | TaskAction::Save(_)) => {
                feature("scheduled_task.save", None)
            }
            Request::Task(_, TaskAction::Run(_)) => feature("scheduled_task.run_now", None),
            Request::ImportHistory { .. } | Request::Import { .. } => {
                feature("agent_session.import", None)
            }
            Request::OpenProjectFolder {
                origin: Some(_), ..
            }
            | Request::CreateProject {
                origin: Some(_), ..
            } => feature("project.clone", None),
            Request::CreateProject {
                publish: Some(_), ..
            } => feature("repository.publish", None),
            Request::Workspace(_, action)
            | Request::Repository(_, _, action)
            | Request::ProjectFile(_, _, action) => match action {
                WorkspaceAction::LinkPull(_) => feature("thread.pull_request.link", None),
                WorkspaceAction::ChangePull { action, .. } => feature(
                    "pull_request.action",
                    Some(match action {
                        PullAction::Merge | PullAction::Squash | PullAction::Rebase => "merge",
                        PullAction::Ready => "ready",
                        PullAction::Draft => "draft",
                        PullAction::Close => "close",
                        PullAction::Reopen => "reopen",
                        PullAction::AddLabel(_) => "add-label",
                        PullAction::RemoveLabel(_) => "remove-label",
                        PullAction::RequestReview(_) => "request-review",
                        PullAction::RemoveReviewer(_) => "remove-reviewer",
                    }),
                ),
                WorkspaceAction::Worktree(
                    WorktreeRequest::Create { .. } | WorktreeRequest::Manual(_),
                ) => feature("worktree.create", None),
                WorkspaceAction::Commit(_) | WorkspaceAction::CommitChanges { .. } => {
                    feature("git.stacked_action", Some("commit"))
                }
                WorkspaceAction::Push | WorkspaceAction::PushReviewed(_) => {
                    feature("git.stacked_action", Some("push"))
                }
                WorkspaceAction::NewPullRequest(..) => {
                    feature("git.stacked_action", Some("create_pr"))
                }
                WorkspaceAction::Publish(_) => feature("repository.publish", None),
                _ => (),
            },
            _ => (),
        }
        events
    }

    pub fn accepted(&self, events: Vec<(&'static str, Value)>, reply: &Event) {
        for (name, mut properties) in events {
            // A new project without a checkout can clear the requested worktree plan.
            if name == "client.thread.started"
                && let Event::Thread(thread) = reply
                && properties["workspaceStrategy"] == "worktree"
                && thread.planned_worktree.is_none()
            {
                properties["workspaceStrategy"] = json!("root");
            }
            self.record(name, properties);
        }
    }

    pub fn changed(&self, before: &Selection, after: &Selection) {
        if before.provider != after.provider {
            self.record("feature.used", json!({"feature":"provider.switch"}));
        }
        if before.permission != after.permission {
            self.record("feature.used",json!({"feature":"thread.runtime_mode.set","variant":permission(&after.permission)}));
        }
        if before.plan != after.plan {
            self.record(
                "feature.used",
                json!({"feature":"thread.interaction_mode.set","variant":interaction(after)}),
            );
        }
    }
}

pub enum DesktopFeature {
    Editor(&'static str),
    Preview,
    Device,
    Keybinding,
}

impl Server {
    pub fn desktop_feature(&self, feature: DesktopFeature) {
        let (name, variant) = match feature {
            DesktopFeature::Editor(id) => ("editor.open", Some(id)),
            DesktopFeature::Preview => ("preview.open", None),
            DesktopFeature::Device => ("device.open", None),
            DesktopFeature::Keybinding => ("keybinding.customize", None),
        };
        self.analytics.record(
            "feature.used",
            json!({"feature":name,"variant":variant,"surface":"desktop"}),
        );
    }
}

impl Analytics {
    pub fn login(&self, outcome: Option<(&'static str, Instant)>) {
        let mut fields = json!({"flow":"direct","intent":"default","callbackMode":"server"});
        if let Some((status, start)) = outcome {
            fields["outcome"] = json!(status);
            fields["durationMs"] = json!(start.elapsed().as_millis());
            self.record("chatgpt.auth.completed", fields);
        } else {
            self.record("chatgpt.auth.started", fields);
        }
    }
}

// Capture only labels from the built-in MCP registry. Never serialize arguments, results or errors.
pub(crate) struct ToolCall {
    started: Instant,
    fields: Value,
    target: Option<Id>,
    handoff: bool,
}
impl ToolCall {
    pub fn start(name: &str, args: &Value) -> Option<Self> {
        let tool = match name {
            "delegate_task" => "delegate_task",
            "g3_thread_launch" | "t3_thread_launch" => "t3_thread_launch",
            "g3_thread_send" | "t3_thread_send" => "t3_thread_send",
            "g3_thread_list" | "t3_thread_list" => "t3_thread_list",
            "g3_thread_read" | "t3_thread_read" => "t3_thread_read",
            "g3_thread_wait" | "t3_thread_wait" => "t3_thread_wait",
            "g3_thread_organize" | "t3_thread_organize" => "t3_thread_organize",
            "g3_thread_interrupt" | "t3_thread_interrupt" => "t3_thread_interrupt",
            "g3_project_list" | "t3_project_list" => "t3_project_list",
            "g3_environment_links" | "t3_environment_links" => "t3_environment_links",
            "orchestrator_capabilities"
            | "task_status"
            | "task_cancel"
            | "link_pull_request"
            | "link_pull_requests"
            | "unlink_pull_request"
            | "list_thread_pull_requests" => name,
            _ => return None,
        };
        let mut fields = json!({"tool":tool});
        let handoff = match tool {
            "delegate_task" => {
                fields["mode"] = json!(if args["mode"] == "wait" {
                    "wait"
                } else {
                    "async"
                });
                fields["targetChosen"] = json!(args.get("target").is_some());
                true
            }
            "t3_thread_launch" => {
                fields["workspace"] = json!(if args["scratch"] == true {
                    "scratch"
                } else {
                    "root"
                });
                fields["targetChosen"] = json!(false);
                true
            }
            "t3_thread_send" => true,
            _ => false,
        };
        Some(Self {
            started: Instant::now(),
            fields,
            handoff,
            target: args["threadId"].as_str().and_then(|s| s.parse().ok()),
        })
    }

    pub fn completed(mut self, result: Option<&Value>) -> Option<Self> {
        if result.is_some() && !self.handoff {
            return None;
        }
        let f = &mut self.fields;
        f["durationMs"] = json!(self.started.elapsed().as_millis());
        f["outcome"] = json!(if result.is_some() { "ok" } else { "error" });
        if result.is_none() {
            f["errorCode"] = json!("unknown");
        }
        if let Some(v) = result {
            if v["waitTimedOut"] == true {
                f["waitTimedOut"] = json!(true);
            }
            self.target = self.target.or_else(|| {
                v["taskId"]
                    .as_str()
                    .or(v["threadId"].as_str())?
                    .parse()
                    .ok()
            });
        }
        Some(self)
    }

    pub fn finish(self, engine: &Engine, parent: Option<Id>) {
        let mut fields = self.fields;
        let f = &mut fields;
        let parent = parent.and_then(|id| engine.thread(id).ok());
        let (provider, model) = parent
            .map(|t| dimensions(&engine.state, &t.selection))
            .unwrap_or(("unknown", None));
        f["callerProvider"] = json!(provider);
        f["callerModel"] = json!(model);
        if let Some(t) = parent {
            f["callerOrigin"] = json!(if t
                .tasks
                .iter()
                .any(|task| Some(task.prompt.id) == t.active_turn)
            {
                "scheduler"
            } else if t.delegation.is_some() {
                "agent"
            } else {
                "user"
            });
            let mut depth = 0;
            let mut cursor = t;
            while depth < 5
                && cursor.delegation.is_some()
                && let Some(p) = cursor.parent.and_then(|id| engine.thread(id).ok())
            {
                depth += 1;
                cursor = p;
            }
            f["callerDepth"] = json!(depth);
        }
        if self.handoff
            && let Some(t) = self.target.and_then(|id| engine.thread(id).ok())
        {
            let (target, model) = dimensions(&engine.state, &t.selection);
            f["targetProvider"] = json!(target);
            f["targetModel"] = json!(model);
            f["targetRuntimeMode"] = json!(permission(&t.selection.permission));
            f["targetInteractionMode"] = json!(interaction(&t.selection));
            if target != "unknown" && provider != "unknown" {
                f["crossProvider"] = json!(provider != target);
            }
        }
        engine.analytics.record("mcp.tool.invoked", fields);
    }
}
