//! Scriptable thread commands use the same host and event stream as the
//! desktop. Keep the original interactive "send --wait" entry point separate.
use super::*;
use anyhow::ensure;
use serde_json::{Value, json};
use std::io::Read;

mod display;
use display::{history, info};

#[derive(Debug)]
pub(crate) struct NeedsInput(Id);
impl std::fmt::Display for NeedsInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Thread {} is waiting for an answer. Open it in G3 Code to respond.",
            self.0
        )
    }
}
impl std::error::Error for NeedsInput {}

#[derive(clap::Args)]
pub struct Model {
    /// Provider instance id. Pair with --model.
    #[arg(long, requires = "model")]
    provider: Option<String>,
    #[arg(long, requires = "provider")]
    model: Option<String>,
    /// Repeat for multiple options, such as reasoningEffort=high.
    #[arg(long = "option", requires = "provider", value_name = "ID=VALUE")]
    options: Vec<String>,
}
#[derive(clap::Args)]
pub struct Delivery {
    /// Print the final response. Exit 2 when a question needs an answer.
    #[arg(long)]
    wait: bool,
    /// Emit a single JSON object.
    #[arg(long)]
    json: bool,
}

#[derive(Subcommand)]
pub enum Threads {
    /// List active and settled threads, newest first. Defaults to the current directory.
    List {
        /// Project id or a path inside it.
        #[arg(long)]
        project: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Show the latest messages and thread state.
    Show {
        thread: Id,
        #[arg(long, default_value_t = 10)]
        messages: usize,
        #[arg(long)]
        json: bool,
    },
    /// Show or change an idle thread's model and options.
    Configure {
        thread: Id,
        #[command(flatten)]
        model: Model,
        #[arg(long)]
        json: bool,
    },
    /// Start a conversation in a project and print its id.
    Start {
        /// Project id or a path inside it.
        project: String,
        /// Use - to read from standard input.
        message: String,
        #[arg(long)]
        title: Option<String>,
        /// Use the host's title generator after the message is sent.
        #[arg(long)]
        generate_title: bool,
        /// Create a new Git worktree from HEAD, a branch, a tag or a commit.
        #[arg(long)]
        worktree: Option<String>,
        /// Name the new worktree branch.
        #[arg(long, requires = "worktree")]
        branch: Option<String>,
        #[command(flatten)]
        model: Model,
        #[command(flatten)]
        delivery: Delivery,
    },
    /// Answer a pending question, send a message or queue it after the current turn.
    Send {
        thread: Id,
        /// Use - to read from standard input.
        message: String,
        #[command(flatten)]
        delivery: Delivery,
    },
}

fn input(message: String) -> Result<String> {
    let text = if message == "-" {
        let mut value = String::new();
        std::io::stdin().take(480_001).read_to_string(&mut value)?;
        if value.ends_with('\n') {
            value.pop();
            if value.ends_with('\r') {
                value.pop();
            }
        }
        value
    } else {
        message
    };
    ensure!(fits_message(&text), "Message exceeds 120,000 characters.");
    Ok(text)
}

impl Model {
    fn choose(self, state: &Snapshot, mut base: Selection) -> Result<Selection> {
        let (Some(name), Some(model)) = (self.provider, self.model) else {
            base.resolve_model(&state.providers);
            return Ok(base);
        };
        let p = state
            .providers
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case(&name))
            .context("Unknown provider instance.")?;
        ensure!(p.installed, "The selected provider is not installed.");
        ensure!(
            !model.trim().is_empty() && !model.chars().any(char::is_control),
            "Enter a model id."
        );
        let mut selection = p.selection_for(&model, &base);
        for raw in self.options {
            let (key, value) = raw
                .split_once('=')
                .filter(|(k, v)| !k.trim().is_empty() && !v.is_empty())
                .context("Use --option id=value.")?;
            match key {
                "reasoningEffort" => {
                    let levels = p.efforts_for(&model);
                    ensure!(
                        levels.is_empty() || levels.contains(&value),
                        "Unavailable reasoning effort for this model."
                    );
                    selection.effort = value.into();
                }
                "fast" => selection.fast = value.parse().context("Use fast=true or fast=false.")?,
                "ultrafast" => {
                    selection.ultrafast = value
                        .parse()
                        .context("Use ultrafast=true or ultrafast=false.")?
                }
                "ultracode" => {
                    selection.ultracode = value
                        .parse()
                        .context("Use ultracode=true or ultracode=false.")?
                }
                _ => {
                    selection.model_options.insert(key.into(), value.into());
                }
            }
        }
        Ok(selection)
    }
}

fn project_model(state: &Snapshot, id: Id) -> Selection {
    let mut choice = state
        .options
        .project_setting(Some(id), "thread.model")
        .and_then(|s| serde_json::from_str::<Selection>(s).ok())
        .unwrap_or_else(|| state.options.selection.clone());
    // Model JSON can never imply additional permissions. CLI starts stay supervised.
    choice.permission = Permission::Supervised;
    choice.plan = state.options.selection.plan;
    choice
}

async fn inspect(client: &mut Client, id: Id) -> Result<(Thread, Option<Box<Question>>)> {
    let Event::ThreadState(t, q) = client.call(Request::InspectThread(id)).await? else {
        bail!("The host did not return thread details.")
    };
    Ok((*t, q))
}

impl Threads {
    pub(super) async fn run(self, mut client: Client) -> Result<()> {
        match self {
            Self::List { project, json } => {
                let state = environments::status(&mut client).await?;
                let p = projects::lookup(
                    &state,
                    client.remote,
                    project.as_deref().unwrap_or("."),
                    true,
                )?;
                let mut threads = state
                    .threads
                    .iter()
                    .filter(|t| {
                        t.project == Some(p.id)
                            && !t.side_chat
                            && !t.unsent
                            && t.section != Section::Archived
                    })
                    .collect::<Vec<_>>();
                threads.sort_by_key(|t| std::cmp::Reverse((t.updated, t.created_at_ms)));
                if json {
                    let Event::ThreadActivity(activity) =
                        client.call(Request::ThreadActivity(p.id)).await?
                    else {
                        bail!("The host did not return thread activity.");
                    };
                    let mut records = Vec::with_capacity(threads.len());
                    for t in threads {
                        let Some(a) = activity.get(&t.id) else {
                            continue;
                        };
                        let mut record = info(&state, t);
                        record["createdBy"] = json!(if a.agent_origin { "agent" } else { "user" });
                        record["itemCount"] = json!(a.item_count);
                        record["waitingForInput"] = json!(a.waiting);
                        records.push(record);
                    }
                    println!("{}", serde_json::to_string(&records)?);
                } else {
                    for t in threads {
                        println!("{}  {:<11}  {}", t.id, display::status(t), t.title);
                    }
                }
            }
            Self::Show {
                thread,
                messages,
                json,
            } => display::show(&mut client, thread, messages, json).await?,
            Self::Configure {
                thread,
                model,
                json,
            } => {
                let (t, _) = inspect(&mut client, thread).await?;
                let mut selection = t.selection;
                if model.provider.is_some() {
                    let state = environments::status(&mut client).await?;
                    selection = model.choose(&state, selection)?;
                    client
                        .call(Request::Edit(
                            thread,
                            Edit::ConfigureModel {
                                revision: t.revision,
                                selection: Box::new(selection.clone()),
                            },
                        ))
                        .await?;
                }
                display::configuration(&selection, json);
            }
            Self::Start {
                project,
                message,
                title,
                generate_title,
                worktree,
                branch,
                model,
                delivery,
            } => {
                let text = input(message)?;
                ensure!(!text.trim().is_empty(), "Enter a message.");
                let state = environments::status(&mut client).await?;
                let p = projects::lookup(&state, client.remote, &project, true)?;
                let selection = model.choose(&state, project_model(&state, p.id))?;
                ensure!(
                    state
                        .providers
                        .iter()
                        .any(|p| p.name == selection.provider && p.installed),
                    "Choose an installed provider with --provider and --model."
                );
                let id = Id::new_v4();
                let title = title.or_else(|| {
                    (!generate_title).then(|| {
                        text.trim()
                            .lines()
                            .next()
                            .unwrap_or_default()
                            .split_whitespace()
                            .collect::<Vec<_>>()
                            .join(" ")
                            .chars()
                            .take(120)
                            .collect()
                    })
                });
                let requested = title.is_some() && generate_title;
                client
                    .call(Request::New {
                        id,
                        project: Some(p.id),
                        title,
                        selection: selection.clone(),
                        group: None,
                        planned_worktree: None,
                        checkout_from: None,
                    })
                    .await?;
                if let Some(start) = worktree {
                    create_worktree(&mut client, id, p, start, branch)
                        .await
                        .with_context(|| format!("Check draft {id} before retrying."))?;
                }
                let (key, _) = post(&mut client, id, selection, text).await?;
                // An extra command reply must not consume a fast completion
                // or a question while the CLI is waiting for this turn.
                let result = delivery
                    .finish(&mut client, id, key, DeliveryKind::Started(p.id))
                    .await;
                if requested
                    && let Err(error) = client.call(Request::Edit(id, Edit::RegenerateTitle)).await
                {
                    eprintln!("Message sent. Title generation failed. {error}");
                }
                result?;
            }
            Self::Send {
                thread,
                message,
                delivery,
            } => {
                let text = input(message)?;
                let (t, pending) = inspect(&mut client, thread).await?;
                let (run, kind) = if let Some(q) = pending {
                    // Only answer the request just observed. A simultaneous desktop
                    // response must never cause the message to become a new prompt.
                    ensure!(
                        !q.is_approval() && !matches!(q.input, Some(QuestionInput::Private) | None),
                        "Answer this approval or private request in G3 Code."
                    );
                    let answer = q
                        .choices
                        .iter()
                        .find(|opt| opt.eq_ignore_ascii_case(text.trim()))
                        .cloned()
                        .unwrap_or(text);
                    client.call(Request::Answer(thread, q.id, answer)).await?;
                    (q.turn, DeliveryKind::Answered(q.id))
                } else {
                    ensure!(!text.trim().is_empty(), "Enter a message.");
                    post(&mut client, thread, t.selection, text).await?
                };
                delivery.finish(&mut client, thread, run, kind).await?;
            }
        }
        Ok(())
    }
}

async fn create_worktree(
    client: &mut Client,
    id: Id,
    project: &Project,
    start: String,
    branch: Option<String>,
) -> Result<()> {
    let Event::Workspace(_, WorkspaceResult::Status(status)) = client
        .call(Request::Workspace(id, WorkspaceAction::Status))
        .await?
    else {
        bail!("Could not read the current checkout.");
    };
    let request = WorktreeRequest::Create {
        cwd: project.path.clone(),
        branch: branch.unwrap_or_else(|| format!("g3/{}", &id.simple().to_string()[..8])),
        directory: String::new(),
        from_remote: false,
        base_branch: status.branch,
        allow_revision: true,
        start_ref: (start != "HEAD").then_some(start),
        start_remote: None,
        submodules: project.file_defaults.submodules.unwrap_or_default(),
    };
    match client
        .call(Request::Workspace(id, WorkspaceAction::Worktree(request)))
        .await?
    {
        Event::Workspace(_, WorkspaceResult::Worktree(_)) => Ok(()),
        Event::Workspace(_, WorkspaceResult::WorktreeWarning(_, reason)) => {
            bail!("Worktree created. {reason}")
        }
        _ => bail!("The host did not confirm worktree creation."),
    }
}

async fn post(
    client: &mut Client,
    id: Id,
    selection: Selection,
    text: String,
) -> Result<(Id, DeliveryKind)> {
    match client
        .call(Request::PostMessage {
            thread: id,
            selection,
            text,
        })
        .await?
    {
        Event::Posted {
            environment,
            message,
            queued,
        } => Ok((
            message,
            DeliveryKind::Sent {
                environment,
                queued,
            },
        )),
        _ => bail!("Check thread {id} before retrying."),
    }
}

enum DeliveryKind {
    Started(Id),
    Sent { environment: Id, queued: bool },
    Answered(Id),
}

impl Delivery {
    async fn finish(
        self,
        client: &mut Client,
        id: Id,
        mut run: Id,
        kind: DeliveryKind,
    ) -> Result<()> {
        if !self.wait {
            match kind {
                DeliveryKind::Started(project) if self.json => {
                    println!("{}", json!({"threadId":id,"projectId":project,"runId":run}))
                }
                DeliveryKind::Started(_) => println!("{id}"),
                DeliveryKind::Answered(request) if self.json => println!(
                    "{}",
                    json!({"threadId":id,"requestId":request,"delivery":"answered"})
                ),
                DeliveryKind::Answered(_) => println!("Answered."),
                DeliveryKind::Sent {
                    environment,
                    queued,
                } if self.json => {
                    println!(
                        "{}",
                        json!({"threadId":id,"link":format!("g3code://threads/{environment}/{id}"),
                        "messageId":run,"runId":run,"status":if queued{"queued"}else{"starting"},
                        "delivery":if queued{"queued"}else{"started"}})
                    );
                }
                DeliveryKind::Sent { queued: true, .. } => println!("Queued."),
                _ => println!("Sent."),
            }
            return Ok(());
        }
        if matches!(kind, DeliveryKind::Started(_)) && !self.json {
            eprintln!("Thread {id}");
        }
        let mut queued = matches!(kind, DeliveryKind::Sent { queued: true, .. });
        let interrupted = tokio::signal::ctrl_c();
        tokio::pin!(interrupted);
        let failure = loop {
            let event = tokio::select! {
                _=&mut interrupted=>bail!("Stopped waiting. Check thread {id} for the current turn."),
                r=client.rx.recv()=>r?.event,
            };
            match event {
                Event::Message(m) if m.id == run => {
                    queued = false;
                    if let Some(turn) = m.steered_turn {
                        run = turn;
                    }
                }
                Event::TurnEnded(key, reason) if key == run => break reason,
                Event::Question(q)
                    if q.thread == id
                        && (q.turn == run || queued)
                        && !matches!(kind,DeliveryKind::Answered(previous) if previous==q.id) =>
                {
                    if self.json {
                        println!(
                            "{}",
                            json!({"threadId":id,"runId":q.turn,"status":"waiting","reply":null,"error":null})
                        );
                    }
                    return Err(NeedsInput(id).into());
                }
                Event::Resync(..) => bail!("Live updates were dropped. Check thread {id}."),
                Event::Disconnected(e) => bail!("{e}"),
                _ => {}
            }
        };
        let messages = history(client, id).await?;
        let reply = messages.iter().position(|m| m.id == run).and_then(|first| {
            messages[first + 1..]
                .iter()
                .take_while(|m| !matches!(m.role, Role::User) || m.steered_turn == Some(run))
                .filter(|m| matches!(m.role, Role::Assistant | Role::Plan))
                .map(|m| m.text.as_str())
                .last()
        });
        if self.json {
            println!(
                "{}",
                json!({"threadId":id,"runId":run,"status":if failure.is_some(){"failed"}else{"completed"},"reply":reply,"error":failure})
            );
        } else if let Some(text) = reply {
            println!("{text}");
        }
        if let Some(error) = failure {
            bail!("{error}");
        }
        Ok(())
    }
}
