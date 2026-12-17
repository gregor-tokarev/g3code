use super::*;
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

// A managed folder inside another checkout would inherit that checkout's
// branch, changes and checkpoints. Ask Git so worktrees and discovery
// boundaries (including GIT_CEILING_DIRECTORIES) behave like the CLI.
pub(super) fn workspace_root(base: &std::path::Path) -> Option<PathBuf> {
    let probe = std::process::Command::new("git")
        .args(["rev-parse", "--is-inside-work-tree"])
        .current_dir(base)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env("LC_ALL", "C")
        .output();
    let available = match probe {
        Ok(result) if result.status.success() => result.stdout.starts_with(b"false"),
        Ok(result) => String::from_utf8_lossy(&result.stderr).contains("not a git repository"),
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
    };
    available.then(|| base.join("scratch"))
}

impl Snapshot {
    /// A lone draft can still point at the shared scratch root. Only a
    /// dedicated descendant may be promoted, on both the desktop and server.
    pub fn can_promote_thread(&self, thread: &Thread) -> bool {
        use crate::transport::pairing::Scope;
        let Some(root) = self.scratch_workspace_root.as_ref() else {
            return false;
        };
        thread.project.is_none()
            && !thread.unsent
            && !thread.side_chat
            && thread.cwd != *root
            && thread.cwd.starts_with(root)
            && !self.projects.iter().any(|p| p.path == thread.cwd)
            && !self
                .threads
                .iter()
                .any(|other| other.id != thread.id && !other.side_chat && other.cwd == thread.cwd)
            && self.client_scopes.as_ref().is_none_or(|scopes| {
                [Scope::Operate, Scope::Write, Scope::Git]
                    .iter()
                    .all(|s| scopes.contains(s))
            })
    }
}

impl Engine {
    pub(super) fn scratch_root(&self) -> Result<&std::path::Path> {
        self.state.scratch_workspace_root.as_deref().context(
            "Scratch workspaces are unavailable. Choose a project or use a data directory outside a Git checkout."
        )
    }
    // The unsent scratch composer browses the shared list of prior conversations.
    // Allocate a private working directory before a shell or provider can run.
    pub(super) fn draft_cwd(&self, project: Option<Id>, id: Id) -> Result<PathBuf> {
        if project.is_some() {
            return self.cwd(project, id);
        }
        let root = self.scratch_root()?.to_owned();
        std::fs::create_dir_all(&root)?;
        ensure!(root.canonicalize()? == root, "Invalid scratch folder");
        Ok(root)
    }

    pub(super) fn scratch_draft(&self, thread: &Thread) -> bool {
        thread.project.is_none() && thread.cwd == self.root.join("scratch")
    }

    pub(super) fn scratch_folder(&self, id: Id, text: &str) -> Result<PathBuf> {
        let root = self.draft_cwd(None, id)?;
        let mut slug = prompt_label(text)
            .nfd()
            .filter(|c| !is_combining_mark(*c))
            .collect::<String>()
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|word| !word.is_empty())
            .take(5)
            .collect::<Vec<_>>()
            .join("-")
            .to_ascii_lowercase();
        slug.truncate(48);
        let date = chrono::Utc::now().date_naive().to_string();
        let prefix = format!("{date}-{slug}");
        let id = id.simple().to_string();
        for suffix in [&id[24..], id.as_str(), &Id::new_v4().simple().to_string()] {
            let path = root.join(format!("{}-{suffix}", prefix.trim_end_matches('-')));
            match std::fs::create_dir(&path) {
                Ok(()) => return Ok(path),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e.into()),
            }
        }
        anyhow::bail!("Could not allocate a new scratch folder")
    }
}
