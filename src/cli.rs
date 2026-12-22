use crate::client::Client;
use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use g3_server::*;
use std::path::PathBuf;
mod environments;
mod projects;
mod question;
mod threads;
mod triage;
mod usage;
mod workflows;
use question::PromptInput;
pub(crate) use threads::NeedsInput;

#[derive(Parser)]
#[command(version, about = "Native desktop client and CLI for G3 Code")]
pub struct Args {
    #[arg(long, env = "G3_HOME", global = true)]
    pub base_dir: Option<PathBuf>,
    #[arg(long, env = "G3_URL", global = true)]
    pub connect: Option<String>,
    #[command(subcommand)]
    pub command: Option<Command>,
    /// Open a project folder, thread link or shared prompt for review in the desktop app.
    pub path: Option<PathBuf>,
}

#[derive(Subcommand)]
pub enum Command {
    /// Show recorded usage or cached quota windows in JSON.
    #[command(subcommand)]
    Usage(usage::Report),
    /// Investigate a G3 Code problem with a local coding agent.
    Triage(triage::Triage),
    /// Print one single-use loopback pairing link for the running local host.
    Pair(environments::Pair),
    /// Manage one-time pairing invitations and client sessions on this host.
    #[command(subcommand)]
    Auth(environments::Auth),
    /// Manage this host's name and its links to other G3 machines.
    Environment {
        #[command(subcommand)]
        action: environments::Environment,
    },
    /// Manage durable TypeScript workflows on a running server.
    Workflow {
        #[command(subcommand)]
        action: workflows::Workflow,
    },
    /// List installed agents, projects and conversations.
    Status,
    /// Add a workspace folder, or manage an existing project.
    Project(projects::Projects),
    /// Start, read and continue conversations on a running host.
    #[command(subcommand)]
    Thread(threads::Threads),
    /// Import a Codex, Claude or Pi JSONL transcript, including Codex .jsonl.zst archives.
    Import {
        path: PathBuf,
        #[arg(long)]
        project: Option<Id>,
    },
    /// Show a conversation.
    Show {
        id: Id,
        /// Read visible messages from a directly linked environment.
        #[arg(long)]
        environment: Option<Id>,
        /// Request a bounded page of messages (1 to 50).
        #[arg(long,value_parser=clap::value_parser!(u8).range(1..=50))]
        limit: Option<u8>,
        /// Continue at the beforePosition from a previous page.
        #[arg(long)]
        before: Option<i64>,
    },
    /// Find a conversation by title or message.
    Search { text: String },
    /// Start a conversation, or continue one with --thread.
    Send {
        message: String,
        #[arg(long, conflicts_with = "thread")]
        project: Option<Id>,
        #[arg(long)]
        thread: Option<Id>,
        #[arg(long)]
        provider: Option<String>,
        #[arg(long)]
        model: Option<String>,
        #[arg(long)]
        plan: bool,
        #[arg(long)]
        wait: bool,
    },
    /// Interrupt an active turn.
    Stop { id: Id },
    /// Send an individual JSON protocol command.
    Rpc { command: String },
}

pub async fn run(mut client: Client, command: Command) -> Result<()> {
    let mut through = None;
    let req = match command {
        Command::Usage(report) => return report.run(client).await,
        Command::Triage(_) => bail!("Run triage on the affected machine."),
        Command::Pair(pair) => return pair.run(client).await,
        Command::Auth(auth) => return auth.run(client).await,
        Command::Environment { action } => return action.run(client).await,
        Command::Workflow { action } => return action.remote(client).await,
        Command::Status => Request::Snapshot,
        Command::Project(project) => return project.run(client).await,
        Command::Thread(thread) => return thread.run(client).await,
        Command::Import { path, project } => Request::Import {
            id: Id::new_v4(),
            project,
            path: if client.remote {
                path
            } else {
                path.canonicalize()?
            },
        },
        Command::Show {
            id,
            environment: None,
            limit: None,
            before: None,
        } => Request::History(id),
        Command::Show {
            id,
            environment,
            limit,
            before,
        } => Request::Link(LinkRequest::ReadThread(ThreadRead {
            thread_id: id,
            environment_id: environment,
            limit,
            before_position: before,
        })),
        Command::Search { text } => Request::Search(text),
        Command::Stop { id } => Request::Interrupt(id),
        Command::Rpc { command } => serde_json::from_str(&command)?,
        Command::Send {
            message,
            project,
            thread,
            provider,
            model,
            plan,
            wait,
        } => {
            let Event::Snapshot(state) = client.call(Request::Snapshot).await? else {
                bail!("No workspace snapshot");
            };
            let mut selection = if let Some(id) = thread {
                state
                    .threads
                    .iter()
                    .find(|t| t.id == id)
                    .context("Unknown thread")?
                    .selection
                    .clone()
            } else {
                state.options.selection
            };
            if let Some(provider) = provider {
                selection.provider = state
                    .providers
                    .iter()
                    .find(|p| p.name.eq_ignore_ascii_case(&provider))
                    .context("Unknown provider")?
                    .name
                    .clone();
                selection.model.clear();
            }
            if let Some(model) = model {
                selection.model = model;
            }
            selection.plan |= plan;
            let id = thread.unwrap_or_else(Id::new_v4);
            if thread.is_none() {
                client
                    .call(Request::New {
                        title: None,
                        group: None,
                        planned_worktree: None,
                        checkout_from: None,
                        id,
                        project,
                        selection: selection.clone(),
                    })
                    .await?;
            }
            let reply = client
                .call(Request::Send(
                    id,
                    Prompt {
                        readable_threads: Vec::new(),
                        agent_origin: true,
                        id: Id::new_v4(),
                        text: message,
                        selection,
                        files: vec![],
                    },
                ))
                .await?;
            eprintln!("Thread {id}");
            if client.local.is_none() && !wait {
                return Ok(());
            }
            let mut accepted = match reply {
                Event::Accepted(key) => key,
                Event::QueuedBehindQuestion(key, _) => bail!(
                    "Message {key} is queued. An earlier turn needs input in thread {id}. Answer it there before continuing."
                ),
                _ => bail!("Unexpected send response. Check thread {id} before retrying."),
            };
            through = Some(accepted);
            let mut waiting: Option<PromptInput> = None;
            let mut answering = None;
            let mut other_client_answered = false;
            let (answers, mut input) = tokio::sync::mpsc::unbounded_channel();
            let interrupted = tokio::signal::ctrl_c();
            tokio::pin!(interrupted);
            loop {
                // Keep receiving turn completions even while another client can
                // answer or interrupt the question printed on this terminal.
                let reply = tokio::select! {
                    _ = &mut interrupted=>bail!("Stopped waiting. Check thread {id} for the current turn."),
                    reply = client.rx.recv() => reply?,
                    Some((question, line)) = input.recv() => {
                        if waiting.as_ref().is_some_and(|p|p.id==question) {
                            waiting = None;
                            let line: std::io::Result<String> = line;
                            let answer = line.with_context(||format!("Check thread {id} to continue."))?;
                            answering = Some(client.send(Request::Answer(id, question, answer))?);
                        }
                        continue;
                    }
                };
                match reply.event {
                    // A desktop can promote this queued message to a follow-up.
                    // Its answers and completion then belong to the active turn.
                    Event::Message(m) if m.id == accepted && m.steered_turn.is_some() => {
                        accepted = m.steered_turn.unwrap();
                        through = Some(accepted);
                    }
                    Event::TurnEnded(key, reason) if key == accepted => {
                        if let Some(message) = reason {
                            bail!("{message}");
                        }
                        break;
                    }
                    Event::Question(q) if q.thread == id => {
                        if q.turn != accepted && !q.turn.is_nil() {
                            bail!(
                                "Message {accepted} is queued. An earlier turn needs input in thread {id}. Answer it there before continuing."
                            );
                        }
                        if other_client_answered {
                            bail!(
                                "Another client answered the previous question. Continue answering there in thread {id}."
                            );
                        }
                        if waiting.as_ref().is_some_and(|p| p.id == q.id) || answering.is_some() {
                            continue;
                        }
                        if waiting.is_some() {
                            bail!("The question changed. Check thread {id} to continue.");
                        }
                        waiting = Some(PromptInput::show(&q)?);
                        let tx = answers.clone();
                        std::thread::spawn(move || {
                            let result = PromptInput::read(&q);
                            let _ = tx.send((q.id, result));
                        });
                    }
                    Event::Answered(_, key) | Event::QuestionExpired(_, key)
                        if waiting.as_ref().is_some_and(|p| p.id == key) =>
                    {
                        // A blocking console read cannot be reassigned to a new approval.
                        other_client_answered = true;
                        waiting = None;
                    }
                    Event::Resync(..) => bail!(
                        "Live updates were dropped. Check thread {id} for its current status."
                    ),
                    Event::Disconnected(e) => bail!("{e}"),
                    Event::Error(e) if answering.is_some() && reply.serial == answering => {
                        bail!("{e}")
                    }
                    _ if reply.serial.is_some() && reply.serial == answering => answering = None,
                    _ => {}
                }
            }
            Request::History(id)
        }
    };
    let mut result = client.call(req).await?;
    if let Some(turn) = through
        && let Event::History(_, messages) = &mut result
        && let Some(start) = messages.iter().position(|m| m.id == turn)
        && let Some(length) = messages[start + 1..]
            .iter()
            .position(|m| matches!(m.role, Role::User) && m.steered_turn != Some(turn))
    {
        messages.truncate(start + 1 + length);
    }
    println!("{}", serde_json::to_string_pretty(&result)?);
    if let Event::History(_, messages) = result
        && let Some(m) = messages.last()
        && matches!(m.role, Role::Error)
    {
        bail!("{}", m.text);
    }
    Ok(())
}
