//! Keep the original "project PATH" form alongside the project commands.
use super::*;
use anyhow::ensure;
use std::path::Path;

#[derive(clap::Args)]
#[command(
    subcommand_precedence_over_arg = true,
    args_conflicts_with_subcommands = true,
    arg_required_else_help = true
)]
pub struct Projects {
    /// Shorthand for adding a workspace, printing the protocol response.
    path: Option<PathBuf>,
    #[command(subcommand)]
    action: Option<Action>,
}

#[derive(Subcommand)]
enum Action {
    /// Add a workspace root and optionally track external folders.
    Add {
        path: PathBuf,
        #[arg(long)]
        title: Option<String>,
        #[arg(long)]
        track: Vec<PathBuf>,
    },
    /// Rename the project by id or workspace root.
    Rename { project: String, title: String },
    /// Remove a project from G3. Files in the project folder stay in place.
    Remove {
        project: String,
        /// Also delete the project's conversations, including drafts.
        #[arg(long)]
        force: bool,
    },
}

fn host_path(remote: bool, path: &Path) -> Result<PathBuf> {
    if remote {
        ensure!(
            path.is_absolute(),
            "Use an absolute path on the remote host."
        );
        return Ok(path.to_owned());
    }
    path.canonicalize()
        .with_context(|| format!("Cannot find {}", path.display()))
}

pub(super) fn lookup<'a>(
    state: &'a Snapshot,
    remote: bool,
    query: &str,
    allow_child: bool,
) -> Result<&'a Project> {
    if let Ok(id) = query.parse::<Id>() {
        return state
            .projects
            .iter()
            .find(|p| p.id == id)
            .context("Unknown project id.");
    }
    let path = Path::new(query);
    let path = host_path(remote, path).or_else(|error| {
        // A removed or unmounted workspace can still be renamed or unregistered.
        if !allow_child && path.is_absolute() {
            Ok(path.to_owned())
        } else {
            Err(error)
        }
    })?;
    state
        .projects
        .iter()
        .filter(|p| p.path == path || allow_child && path.starts_with(&p.path))
        .max_by_key(|p| p.path.components().count())
        .with_context(|| format!("No registered project for {}.", path.display()))
}

impl Projects {
    pub(super) async fn run(self, mut client: Client) -> Result<()> {
        let Some(action) = self.action else {
            let path = self.path.context("Provide a path or project command.")?;
            let event = client
                .call(Request::AddProject(host_path(client.remote, &path)?))
                .await?;
            println!("{}", serde_json::to_string_pretty(&event)?);
            return Ok(());
        };
        match action {
            Action::Add { path, title, track } => {
                let root = host_path(client.remote, &path)?;
                let folders = track
                    .iter()
                    .map(|p| host_path(client.remote, p))
                    .collect::<Result<Vec<_>>>()?;
                if let Some(title) = &title {
                    ensure!(!title.trim().is_empty(), "Enter a project name.");
                }
                let Event::Project(mut project) = client.call(Request::AddProject(root)).await?
                else {
                    bail!("The host did not return a project.");
                };
                if let Some(name) = title {
                    client
                        .call(Request::RenameProject(project.id, name.clone()))
                        .await?;
                    project.name = name;
                }
                for folder in folders {
                    client
                        .call(Request::TrackFolder {
                            project: project.id,
                            path: folder.display().to_string(),
                            add: true,
                        })
                        .await
                        .with_context(|| {
                            format!(
                                "Project {} added. Could not track {}.",
                                project.id,
                                folder.display()
                            )
                        })?;
                }
                println!(
                    "Added project {} ({}) at {}.",
                    project.id,
                    project.name,
                    project.path.display()
                );
            }
            Action::Rename { project, title } => {
                let state = environments::status(&mut client).await?;
                let p = lookup(&state, client.remote, &project, false)?;
                client
                    .call(Request::RenameProject(p.id, title.clone()))
                    .await?;
                println!("Renamed project {} to {title}.", p.id);
            }
            Action::Remove { project, force } => {
                let state = environments::status(&mut client).await?;
                let p = lookup(&state, client.remote, &project, false)?;
                let request = if force {
                    Request::RemoveProjectAndThreads(vec![
                        state.project_removal(p.id).context("Project changed.")?,
                    ])
                } else {
                    Request::RemoveProject(p.id)
                };
                client.call(request).await?;
                println!("Removed project {} ({}).", p.id, p.name);
            }
        }
        Ok(())
    }
}
