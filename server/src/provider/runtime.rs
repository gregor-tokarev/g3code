//! Server-local process configuration. Values are never attached to snapshots.
use super::*;
use crate::store::Store;
use anyhow::ensure;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub(crate) struct Runtime {
    pub fork: Option<crate::handoff::Point>,
    pub shortened: bool,
    pub gateway: Option<crate::gateway::Prepared>,
    pub executable: String,
    pub env: BTreeMap<String, String>,
    pub arguments: Vec<String>,
    pub private: bool,
    pub compact: Option<u32>,
    pub ask_resume: bool,
    pub suggest: bool,
    pub unattended: bool,
    /// Original slash input plus whether the discovery cache knew this command.
    pub pi_command: Option<(String, bool)>,
}

fn expand(value: &str) -> Result<String> {
    let path = if let Some(relative) = value.strip_prefix("~/") {
        dirs::home_dir()
            .context("Missing home directory")?
            .join(relative)
    } else {
        PathBuf::from(value)
    };
    ensure!(
        path.is_absolute(),
        "Use an absolute path or a path starting with ~/."
    );
    Ok(path.to_string_lossy().into_owned())
}

impl Runtime {
    pub fn load(db: &Store, p: &Provider) -> Result<Self> {
        Self::new(
            p,
            db.provider_runtime(&p.name)?,
            db.provider_variables(&p.name)?,
        )
    }
    fn new(
        p: &Provider,
        fields: BTreeMap<String, String>,
        mut env: BTreeMap<String, String>,
    ) -> Result<Self> {
        let private = !env.is_empty() || !fields.is_empty();
        let executable = match fields.get("binary") {
            Some(value) if value.contains('/') => expand(value)?,
            Some(value) => value.clone(),
            None => p.executable.clone(),
        };
        let arguments = fields
            .get("args")
            .map(|a| shlex::split(a).context("Close the quotes in the launch arguments."))
            .transpose()?
            .unwrap_or_default();
        if let Some(home) = fields.get("home") {
            let key = match p.driver_name() {
                "Codex" => "CODEX_HOME",
                "Claude" => "CLAUDE_CONFIG_DIR",
                "Pi" => "PI_CODING_AGENT_DIR",
                _ => bail!("This provider has no home directory setting."),
            };
            env.insert(key.into(), expand(home)?);
        }
        if let Some(shadow) = fields.get("shadow") {
            ensure!(p.driver_name() == "Codex", "Shadow homes require Codex.");
            let shadow = expand(shadow)?;
            env.insert("CODEX_HOME".into(), shadow);
        }
        let compact = if let Some(value) = fields.get("compact") {
            let size = value.parse::<u32>().context("Enter a token count.")?;
            ensure!(
                p.driver_name() == "Claude" && (100_000..=1_000_000).contains(&size),
                "Enter 100,000 to 1,000,000 tokens."
            );
            Some(size)
        } else {
            None
        };
        Ok(Self {
            fork: None,
            shortened: false,
            gateway: None,
            env,
            executable,
            arguments,
            private,
            compact,
            ask_resume: true,
            suggest: false,
            unattended: false,
            pi_command: None,
        })
    }
    pub fn save(db: &Store, p: &Provider, key: String, value: String) -> Result<()> {
        ensure!(
            matches!(
                key.as_str(),
                "binary" | "home" | "shadow" | "args" | "compact"
            ),
            "Unknown runtime field."
        );
        let value = value.trim();
        ensure!(
            !value.contains('\0') && value.len() <= 8192,
            "Invalid runtime value."
        );
        let mut fields = db.provider_runtime(&p.name)?;
        if value.is_empty() {
            fields.remove(&key);
        } else {
            fields.insert(key.clone(), value.to_string());
        }
        let env = db.provider_variables(&p.name)?;
        let runtime = Self::new(p, fields.clone(), env.clone())?;
        if fields.contains_key("binary") {
            which::which(&runtime.executable)
                .context("Could not find this executable on the provider's machine.")?;
        }
        if fields.contains_key("shadow") {
            // Keep credentials and caches independent. Never replace existing
            // files or link authentication data from the shared home.
            let shared = fields
                .get("home")
                .map(|v| expand(v).map(PathBuf::from))
                .transpose()?
                .or_else(|| env.get("CODEX_HOME").map(PathBuf::from))
                .or_else(|| std::env::var_os("CODEX_HOME").map(PathBuf::from))
                .or_else(|| dirs::home_dir().map(|h| h.join(".codex")))
                .context("Missing Codex home")?;
            let shadow = Path::new(&runtime.env["CODEX_HOME"]);
            prepare_shadow(&shared, shadow)?;
        }
        db.save_provider_runtime(&p.name, &fields)
    }
}

fn prepare_shadow(shared: &Path, shadow: &Path) -> Result<()> {
    use std::fs;
    ensure!(
        shared.is_absolute() && shared.is_dir(),
        "Choose an existing shared Codex home first."
    );
    let shared = shared.canonicalize()?;
    // Validate both the parent and destination before creating any links.
    let parent = shadow
        .parent()
        .context("Choose a private directory for the shadow home.")?;
    let target = parent.canonicalize()?.join(
        shadow
            .file_name()
            .context("Choose a shadow home directory.")?,
    );
    ensure!(
        !target.starts_with(&shared) && !shared.starts_with(&target),
        "Choose a separate shadow home outside the shared Codex home."
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt, symlink};
        if !target.try_exists()? {
            fs::DirBuilder::new().mode(0o700).create(&target)?;
        }
        let stat = target.symlink_metadata()?;
        ensure!(
            stat.is_dir() && stat.permissions().mode() & 0o077 == 0,
            "Use a private directory for the shadow home."
        );
        for name in ["auth.json", "auth.lock", "models_cache.json"] {
            ensure!(
                !target.join(name).is_symlink(),
                "Use a shadow home without linked credentials or model caches."
            );
        }
        let mut links = Vec::new();
        for name in [
            "sessions",
            "archived_sessions",
            "sqlite",
            "shell_snapshots",
            "worktrees",
            "skills",
            "plugins",
            "cache",
            "logs",
            "mcp-oauth-locks",
            "thread-writer-locks",
            "config.toml",
            "rules",
            "AGENTS.md",
        ] {
            let dest = target.join(name);
            let source = shared.join(name);
            if dest.is_symlink() {
                ensure!(
                    fs::read_link(&dest)? == source,
                    "Shadow home already refers to another Codex home."
                );
            } else if source.try_exists()? {
                ensure!(
                    !dest.try_exists()?,
                    "Choose an empty shadow directory. A local entry conflicts with shared state."
                );
                links.push((source, dest));
            }
        }
        for (source, dest) in links {
            symlink(source, dest)?;
        }
    }
    #[cfg(not(unix))]
    bail!("Shadow homes require a supported system.");
    Ok(())
}
