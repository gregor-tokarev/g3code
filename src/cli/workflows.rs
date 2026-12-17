use super::*;
use serde_json::{Value, json};

fn parse_json(input: &str) -> Result<Value, String> {
    serde_json::from_str(input).map_err(|error| error.to_string())
}

#[derive(Subcommand)]
pub enum Workflow {
    Start {
        workflow: String,
        #[arg(long, default_value = "{}", value_parser = parse_json)]
        input: Value,
        #[arg(long)]
        key: String,
    },
    List {
        #[arg(long)]
        status: Option<String>,
        #[arg(long)]
        tag: Option<String>,
        #[arg(long)]
        subject: Option<String>,
    },
    Questions {
        #[arg(long)]
        kind: Option<String>,
    },
    Show {
        run: Id,
    },
    Resume {
        run: Id,
    },
    Cancel {
        run: Id,
        #[arg(long, default_value = "Cancelled")]
        reason: String,
    },
    Signal {
        #[arg(value_parser = parse_json)]
        value: Value,
        #[arg(long)]
        run: Id,
        #[arg(long)]
        wait: String,
    },
    Withdraw {
        #[arg(long)]
        run: Id,
        #[arg(long)]
        wait: String,
    },
    Store {
        #[command(subcommand)]
        action: StoreCommand,
    },
}
#[derive(Subcommand)]
pub enum StoreCommand {
    List,
    Set {
        key: String,
        #[arg(value_parser = parse_json)]
        value: Value,
    },
    Delete {
        key: String,
    },
}

impl Workflow {
    fn request(&self) -> Request {
        use WorkflowRequest as R;
        Request::Workflow(match self {
            Self::Start {
                workflow,
                input,
                key,
            } => R::Start {
                workflow: workflow.clone(),
                payload: input.clone(),
                key: key.clone(),
            },
            Self::Resume { run } => R::Resume(*run),
            Self::Cancel { run, reason } => R::Cancel(*run, reason.clone()),
            Self::Signal { value, run, wait } => R::Signal {
                run: *run,
                wait: wait.clone(),
                value: Some(value.clone()),
            },
            Self::Withdraw { run, wait } => R::Signal {
                run: *run,
                wait: wait.clone(),
                value: None,
            },
            Self::Store { action } => {
                let (key, value) = match action {
                    StoreCommand::List => (None, None),
                    StoreCommand::Set { key, value } => (Some(key.clone()), Some(value.clone())),
                    StoreCommand::Delete { key } => (Some(key.clone()), None),
                };
                R::Store { key, value }
            }
            _ => R::List,
        })
    }
    fn print(&self, event: Event) -> Result<()> {
        let value = match event {
            Event::WorkflowResult(value) => value,
            Event::Workflows(page) => match self {
                Self::List {
                    status,
                    tag,
                    subject,
                } => {
                    let runs = page
                        .runs
                        .iter()
                        .filter(|r| {
                            status.as_ref().is_none_or(|s| r.status == *s)
                                && tag.as_ref().is_none_or(|tag| r.tags.contains(tag))
                                && subject.as_ref().is_none_or(|s| {
                                    r.subject == *s
                                        || r.subject["url"] == *s
                                        || r.subject["threadId"] == *s
                                })
                        })
                        .collect::<Vec<_>>();
                    json!(runs)
                }
                Self::Questions { kind } => Value::Array(
                    page.runs
                        .iter()
                        .filter_map(|r| {
                            let q = r.asks()?;
                            kind.as_ref()
                                .is_none_or(|k| q.info["kind"] == *k)
                                .then(|| json!({"run":r.id,"wait":q.name,"question":q.info}))
                        })
                        .collect(),
                ),
                Self::Show { run }
                | Self::Resume { run }
                | Self::Cancel { run, .. }
                | Self::Signal { run, .. }
                | Self::Withdraw { run, .. } => json!(
                    page.runs
                        .iter()
                        .find(|r| r.id == *run)
                        .context("No such workflow run")?
                ),
                _ => bail!("Unexpected workflow reply"),
            },
            Event::Error(message) => bail!("{message}"),
            _ => bail!("Unexpected workflow reply"),
        };
        println!("{}", serde_json::to_string_pretty(&value)?);
        Ok(())
    }
    pub(super) async fn remote(self, mut client: Client) -> Result<()> {
        self.print(client.call(self.request()).await?)
    }
}
