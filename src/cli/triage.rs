//! This path must still work if the desktop, server or database cannot start.
use super::*;
use anyhow::ensure;
use g3_server::triage::{PLAYBOOK, playbook};
use std::{
    fs,
    io::{self, IsTerminal, Write},
    path::Path,
};

#[derive(clap::Args)]
pub struct Triage {
    /// Choose a local interactive CLI. With multiple installed, ask in the terminal.
    #[arg(long, value_enum)]
    agent: Option<Agent>,
    /// Override the agent's default model.
    #[arg(long)]
    model: Option<String>,
    /// Print the playbook without creating a session or launching an agent.
    #[arg(long,conflicts_with_all=["agent","model"])]
    print: bool,
}

#[derive(Clone, Copy, clap::ValueEnum, PartialEq)]
enum Agent {
    Claude,
    Codex,
    Antigravity,
}

impl Agent {
    fn command(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Antigravity => "agy",
        }
    }
    fn name(self) -> &'static str {
        if self == Self::Antigravity {
            "antigravity"
        } else {
            self.command()
        }
    }

    // Resolve PATH before changing to the private session directory.
    fn resolve(self) -> Option<PathBuf> {
        std::env::split_paths(&g3_server::shell_path())
            .filter(|p| p.is_absolute())
            .map(|p| p.join(self.command()))
            .find(|p| {
                let Ok(meta) = p.metadata() else {
                    return false;
                };
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    if meta.permissions().mode() & 0o111 == 0 {
                        return false;
                    }
                }
                meta.is_file()
            })
    }
}

fn choose(installed: &[(Agent, PathBuf)]) -> Result<Option<&(Agent, PathBuf)>> {
    match installed {
        [] => return Ok(None),
        [only] => return Ok(Some(only)),
        _ => {}
    }
    ensure!(
        io::stdin().is_terminal(),
        "Choose a CLI with --agent claude, --agent codex or --agent antigravity."
    );
    for (i, (agent, _)) in installed.iter().enumerate() {
        println!("  [{}] {}", i + 1, agent.name());
    }
    loop {
        print!("Choose an agent or press Enter to cancel. ");
        io::stdout().flush()?;
        let mut input = String::new();
        io::stdin().read_line(&mut input)?;
        let input = input.trim();
        if input.is_empty() {
            return Ok(None);
        }
        if let Some((_, choice)) = installed.iter().enumerate().find(|(i, (agent, _))| {
            input == (*i + 1).to_string() || input.eq_ignore_ascii_case(agent.name())
        }) {
            return Ok(Some(choice));
        }
    }
}

impl Triage {
    pub(crate) fn run(&self, base: &Path) -> Result<()> {
        if self.print {
            print!("{}", playbook());
            return Ok(());
        }
        let supported = [Agent::Claude, Agent::Codex, Agent::Antigravity];
        let installed = supported
            .into_iter()
            .filter(|agent| self.agent.is_none_or(|a| a == *agent))
            .filter_map(|agent| Some((agent, agent.resolve()?)))
            .collect::<Vec<_>>();
        if let Some(agent) = self.agent
            && installed.is_empty()
        {
            bail!(
                "{} was not found on PATH. Run g3code triage --print to read the playbook.",
                agent.command()
            );
        }
        let Some((agent, path)) = choose(&installed)? else {
            if installed.is_empty() {
                eprintln!(
                    "No supported local agent found. Copy this playbook into your coding agent."
                );
                print!("{}", playbook());
            }
            return Ok(());
        };
        let mut process = std::process::Command::new(path);
        if let Some(model) = &self.model {
            ensure!(
                !model.trim().is_empty()
                    && !model.starts_with('-')
                    && !model.chars().any(char::is_control),
                "Invalid model name."
            );
            process.arg("--model").arg(model);
        }
        if *agent == Agent::Antigravity {
            process.arg("--prompt-interactive");
        }
        let root = base.join("triage");
        let mut dirs = fs::DirBuilder::new();
        let mut file = fs::OpenOptions::new();
        let mut session = tempfile::Builder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
            dirs.mode(0o700);
            file.mode(0o600);
            session.permissions(fs::Permissions::from_mode(0o700));
        }
        dirs.recursive(true).create(&root)?;
        ensure!(
            root.symlink_metadata()?.is_dir(),
            "Invalid triage directory."
        );
        let directory = session.prefix("session-").tempdir_in(&root)?;
        file.write(true)
            .create_new(true)
            .open(directory.path().join(PLAYBOOK))?
            .write_all(playbook().as_bytes())?;
        let directory = directory.keep();
        println!(
            "Starting {} with {}",
            agent.name(),
            directory.join(PLAYBOOK).display()
        );
        let result = process
            .current_dir(&directory)
            .env_remove("G3_TOKEN")
            .env_remove("G3_READ_TOKEN")
            .arg(format!(
                "Read {PLAYBOOK} in this folder and follow it. Ask me what went wrong first."
            ))
            .status()
            .with_context(|| format!("Could not start {}", agent.command()))?;
        ensure!(
            result.success(),
            "{} ended with {result}. The playbook is in {}.",
            agent.command(),
            directory.display()
        );
        Ok(())
    }
}
