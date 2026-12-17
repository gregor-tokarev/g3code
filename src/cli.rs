use crate::client::Client;
use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use g3_server::*;
use std::path::PathBuf;
mod workflows;

#[derive(Parser)]
#[command(version, about = "Native desktop client and CLI for G3 Code")]
pub struct Args {
    #[arg(long, env = "G3_HOME", global = true)]
    pub base_dir: Option<PathBuf>,
    #[arg(long, env = "G3_URL", global = true)]
    pub connect: Option<String>,
    #[command(subcommand)]
    pub command: Option<Command>,
    /// Open a project folder or a copied g3code://threads/ link in the desktop app.
    pub path: Option<PathBuf>,
}

#[derive(Subcommand)]
pub enum Command {
    /// Manage durable TypeScript workflows on a running server.
    Workflow {
        #[command(subcommand)]
        action: workflows::Workflow,
    },
    /// List installed agents, projects and conversations.
    Status,
    /// Add a workspace folder.
    Project { path: PathBuf },
    /// Import a Codex, Claude or Pi JSONL transcript as a new conversation.
    Import {
        path: PathBuf,
        #[arg(long)]
        project: Option<Id>,
    },
    /// Show a conversation.
    Show { id: Id },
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
        Command::Workflow { action } => return action.remote(client).await,
        Command::Status => Request::Snapshot,
        Command::Project { path } => Request::AddProject(if client.remote {
            path
        } else {
            path.canonicalize()?
        }),
        Command::Import { path, project } => Request::Import {
            id: Id::new_v4(),
            project,
            path: if client.remote {
                path
            } else {
                path.canonicalize()?
            },
        },
        Command::Show { id } => Request::History(id),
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
            let mut waiting = None;
            let mut answering = None;
            let mut other_client_answered = false;
            let (answers, mut input) = tokio::sync::mpsc::unbounded_channel();
            loop {
                // Keep receiving turn completions even while another client can
                // answer or interrupt the question printed on this terminal.
                let reply = tokio::select! {
                    reply = client.rx.recv() => reply?,
                    Some((question, line)) = input.recv() => {
                        if waiting == Some(question) {
                            waiting = None;
                            let line: std::io::Result<String> = line;
                            let answer = line?.trim().to_owned();
                            if answer.is_empty() { bail!("No answer provided. Check thread {id}."); }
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
                        if waiting == Some(q.id) || answering.is_some() {
                            continue;
                        }
                        waiting = Some(q.id);
                        eprintln!("{}\n{}", q.prompt, q.choices.join(" / "));
                        let tx = answers.clone();
                        std::thread::spawn(move || {
                            let mut line = String::new();
                            let result = std::io::stdin().read_line(&mut line).map(|_| line);
                            let _ = tx.send((q.id, result));
                        });
                    }
                    Event::Answered(_, key) if waiting == Some(key) => {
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
